//! Talks to the server with the official client, over a pipe instead of stdio.

use std::sync::Arc;
use std::thread::{JoinHandle, sleep, spawn};
use std::time::Duration;

use everdo_mcp::server::EverdoServer;
use rmcp::model::{CallToolRequestParams, CallToolResult, Tool};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream, duplex};

use crate::fake_everdo::{FakeEverdo, assert_includes};

type Client = RunningService<RoleClient, ()>;

/// Runs the server like the program does: on its own thread and runtime.
fn start(everdo: &Arc<FakeEverdo>) -> (DuplexStream, JoinHandle<()>) {
    let (near, far) = duplex(1 << 20);
    let server = EverdoServer::new(everdo.service(), "server".into());
    (near, spawn(move || server.serve_client(|| far).unwrap()))
}

async fn connect(everdo: &Arc<FakeEverdo>) -> Client {
    ().serve(start(everdo).0).await.unwrap()
}

async fn call(client: &Client, name: &'static str, arguments: Value) -> CallToolResult {
    let arguments = arguments.as_object().unwrap().clone();
    client.call_tool(CallToolRequestParams::new(name).with_arguments(arguments)).await.unwrap()
}

#[tokio::test]
async fn the_official_client_can_list_and_call_tools() {
    let everdo = FakeEverdo::new();
    let client = connect(&everdo).await;
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.sort();
    let expected = [
        "capture",
        "complete_items",
        "create_items",
        "get_item",
        "list_items",
        "list_tags",
        "sync_status",
        "trash_items",
        "update_items",
    ];
    assert_eq!(names, expected);
    let tool = |name| -> &Tool { tools.iter().find(|tool| tool.name == name).unwrap() };
    let hints = |name| tool(name).annotations.clone().unwrap();
    assert_eq!(hints("list_items").read_only_hint, Some(true));
    assert_eq!(hints("trash_items").destructive_hint, Some(true));
    assert_eq!(tool("list_items").input_schema.get("required"), None);
    assert_eq!(tool("get_item").input_schema["required"], json!(["id"]));
    let instructions = client.peer_info().unwrap().instructions.clone().unwrap();
    assert!(instructions.contains("capture"));

    let items = json!([{ "title": "קניות", "list": "next" }]);
    let created = call(&client, "create_items", json!({ "items": items })).await;
    assert_includes(created.structured_content.unwrap(), json!({ "result": items }));
    let listed = call(&client, "list_items", json!({ "view": "next" })).await;
    let content = listed.structured_content.unwrap();
    assert_eq!(listed.content[0].as_text().unwrap().text, content.to_string());
    assert_includes(content, json!({ "total": 1, "items": items }));
}

#[tokio::test]
async fn schemas_describe_the_validation_without_references() {
    let everdo = FakeEverdo::new();
    let client = connect(&everdo).await;
    let tools = client.list_all_tools().await.unwrap();
    for tool in &tools {
        assert_eq!(tool.input_schema["additionalProperties"], false, "{}", tool.name);
        assert!(!json!(tool).to_string().contains("$ref"), "{}", tool.name);
    }
    let create = tools.iter().find(|tool| tool.name == "create_items").unwrap();
    let items = &create.input_schema["properties"]["items"];
    let expected = json!({
        "minItems": 1,
        "items": {
            "additionalProperties": false,
            "required": ["title"],
            "properties": {
                "title": { "type": "string", "minLength": 1, "maxLength": 255 },
                "time_minutes": { "minimum": 1 },
                "due_date": { "description": "YYYY-MM-DD" },
            },
        },
    });
    assert_includes(items.clone(), expected);
}

#[tokio::test]
async fn bad_calls_are_explained_to_the_model() {
    let everdo = FakeEverdo::new();
    let client = connect(&everdo).await;
    for (name, arguments, reason) in [
        ("get_item", json!({ "id": "FFFFFFFF" }), "No item with id"),
        ("get_item", json!({}), "id"),
        ("list_items", json!({ "view": "nonsense" }), "nonsense"),
        ("list_items", json!({ "viewer": "next" }), "viewer"),
        ("list_items", json!({ "limit": 501 }), "limit"),
        ("create_items", json!({ "items": [] }), "items"),
        ("create_items", json!({ "items": [{ "title": "x", "colour": "red" }] }), "colour"),
        ("create_items", json!({ "items": [{ "title": "ש".repeat(256) }] }), "items[0].title"),
        ("create_items", json!({ "items": [{ "title": "x", "time_minutes": 0 }] }), "time_minutes"),
        ("update_items", json!({ "updates": [{ "id": "A1", "colour": "red" }] }), "colour"),
        ("trash_items", json!({ "ids": [] }), "ids"),
    ] {
        let result = call(&client, name, arguments).await;
        assert_eq!(result.is_error, Some(true), "{name}");
        let text = &result.content[0].as_text().unwrap().text;
        assert!(text.contains(reason), "{name}: '{text}' does not mention '{reason}'");
    }
    let longest = json!({ "items": [{ "title": "ש".repeat(255) }] });
    assert_eq!(call(&client, "create_items", longest).await.is_error, Some(false));
}

#[tokio::test]
async fn a_slow_write_does_not_block_other_requests() {
    let everdo = FakeEverdo::new();
    everdo.before_build(|_| sleep(Duration::from_millis(300)));
    let client = connect(&everdo).await;
    let write = call(&client, "create_items", json!({ "items": [{ "title": "x" }] }));
    let read = async {
        call(&client, "list_tags", json!({})).await;
        everdo.import_count()
    };
    let (_, imports_during_read) = tokio::join!(write, read);
    assert_eq!((imports_during_read, everdo.import_count()), (0, 1));
}

#[tokio::test]
async fn a_write_finishes_even_if_the_client_leaves() {
    // Stopping halfway would leave Everdo's import dialog open.
    let everdo = FakeEverdo::new();
    everdo.before_build(|_| sleep(Duration::from_millis(300)));
    let (mut pipe, server) = start(&everdo);
    let client = json!({ "name": "test", "version": "1" });
    let hello = json!({
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client
    });
    let write = json!({ "name": "create_items", "arguments": { "items": [{ "title": "x" }] } });
    for message in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": write }),
    ] {
        pipe.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }
    sleep(Duration::from_millis(100));
    drop(pipe);
    server.join().unwrap();
    assert_eq!(everdo.import_count(), 1);
}
