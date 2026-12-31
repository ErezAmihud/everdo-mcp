//! MCP tools. Thin wrappers: behaviour lives in `service`.

use std::sync::Arc;

use anyhow::{Context, Result};
use garde::Validate;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::IntoTransport;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use crate::log::log;
use crate::model::{ItemUpdate, ListQuery, NewItem};
use crate::service::EverdoService;

const INSTRUCTIONS: &str =
    "Manages the user's Everdo GTD lists. Changes sync to their other computers
within seconds, and edits made there show up here. Use `capture` for quick inbox items. Other
writes take about 3 seconds per call however many items they carry, so batch them.";

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct GetItem {
    id: String,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct Capture {
    title: String,
    note: Option<String>,
    #[serde(default)]
    focused: bool,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct CreateItems {
    #[garde(length(min = 1), dive)]
    #[schemars(length(min = 1))]
    items: Vec<NewItem>,
    /// Create unknown tags and contacts instead of failing
    #[serde(default)]
    create_missing_tags: bool,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct UpdateItems {
    #[garde(length(min = 1), dive)]
    #[schemars(length(min = 1))]
    updates: Vec<ItemUpdate>,
    /// Create unknown tags and contacts instead of failing
    #[serde(default)]
    create_missing_tags: bool,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct CompleteItems {
    /// Item ids or unambiguous prefixes
    #[garde(length(min = 1))]
    #[schemars(length(min = 1))]
    ids: Vec<String>,
    #[serde(default = "yes")]
    completed: bool,
}

#[derive(Deserialize, JsonSchema, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct TrashItems {
    /// Item ids or unambiguous prefixes
    #[garde(length(min = 1))]
    #[schemars(length(min = 1))]
    ids: Vec<String>,
}

fn yes() -> bool {
    true
}

type Run = Box<dyn Fn(&EverdoService, Value) -> Result<Value> + Send + Sync>;

struct Entry {
    tool: Tool,
    run: Run,
}

fn entry<Input, Output>(
    name: &'static str,
    annotations: ToolAnnotations,
    description: &'static str,
    run: impl Fn(&EverdoService, Input) -> Result<Output> + Send + Sync + 'static,
) -> Entry
where
    Input: DeserializeOwned + JsonSchema + Validate<Context = ()>,
    Output: Serialize,
{
    let run = move |service: &EverdoService, arguments: Value| {
        let input: Input = serde_json::from_value(arguments).context("Invalid arguments")?;
        input.validate().context("Invalid arguments")?;
        let value = serde_json::to_value(run(service, input)?)?;
        // Not every client accepts a list as structuredContent, so lists are wrapped.
        Ok(if value.is_array() { json!({ "result": value }) } else { value })
    };
    let tool = Tool::new(name, description, schema::<Input>()).with_annotations(annotations);
    Entry { tool, run: Box::new(run) }
}

fn schema<Input: JsonSchema>() -> JsonObject {
    // Not every client resolves references.
    let settings =
        SchemaSettings::draft2020_12().with(|settings| settings.inline_subschemas = true);
    let mut schema = settings.into_generator().into_root_schema_for::<Input>();
    schema.remove("title");
    std::mem::take(schema.ensure_object())
}

fn entries(sync_mode: String) -> Vec<Entry> {
    let local = ToolAnnotations::new().open_world(false);
    let read = local.clone().read_only(true);
    let add = local.clone().read_only(false).destructive(false);
    let edit = local.read_only(false).destructive(true).idempotent(true);
    vec![
        entry(
            "list_items",
            read.clone(),
            "List items in a view. \"next\" matches Everdo's Next list; \"all\" is every open item.",
            |service, query: ListQuery| service.list_items(&query),
        ),
        entry(
            "get_item",
            read.clone(),
            "Get one item with its full note and, for projects and notebooks, its children.",
            |service, input: GetItem| service.get(&input.id),
        ),
        entry(
            "list_tags",
            read.clone(),
            "List all areas, labels and contacts.",
            |service, _: NoInput| service.tags(),
        ),
        entry(
            "sync_status",
            read,
            "Tell when Everdo last synced with another computer.",
            move |service, _: NoInput| {
                let seconds = service.seconds_since_last_sync()?;
                Ok(json!({ "mode": sync_mode, "seconds_since_last_sync": seconds }))
            },
        ),
        entry(
            "capture",
            add.clone(),
            "Quickly add an action to the inbox.",
            |service, input: Capture| {
                service.capture(&input.title, input.note.as_deref(), input.focused)
            },
        ),
        entry(
            "create_items",
            add,
            "Create actions, projects, notebooks or notes. Actions default to the inbox.",
            |service, input: CreateItems| service.create(&input.items, input.create_missing_tags),
        ),
        entry(
            "update_items",
            edit.clone(),
            "Edit or move items. Omitted fields stay unchanged; use `clear` to empty fields.",
            |service, input: UpdateItems| service.update(&input.updates, input.create_missing_tags),
        ),
        entry(
            "complete_items",
            edit.clone(),
            "Mark items done, or reopen them with completed=false.",
            |service, input: CompleteItems| service.set_completed(&input.ids, input.completed),
        ),
        entry(
            "trash_items",
            edit,
            "Move items to Everdo's trash. Restore with update_items by setting `list`.",
            |service, input: TrashItems| service.trash(&input.ids),
        ),
    ]
}

pub struct EverdoServer {
    service: Arc<EverdoService>,
    entries: Arc<Vec<Entry>>,
}

impl EverdoServer {
    pub fn new(service: EverdoService, sync_mode: String) -> Self {
        Self { service: Arc::new(service), entries: Arc::new(entries(sync_mode)) }
    }

    /// Serves one client until it leaves, and then finishes any write that is still running:
    /// stopping halfway would leave Everdo's import dialog open.
    pub fn serve_client<T, E, A>(self, connect: impl FnOnce() -> T) -> Result<()>
    where
        T: IntoTransport<RoleServer, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        // Dropping the runtime waits for the blocking tasks, which are the tool calls.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build()?;
        runtime.block_on(async {
            self.serve(connect()).await?.waiting().await?;
            Ok(())
        })
    }
}

impl ServerHandler for EverdoServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("everdo", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self.entries.iter().map(|entry| entry.tool.clone());
        Ok(ListToolsResult::with_all_items(tools.collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name;
        let index = self.entries.iter().position(|entry| entry.tool.name == name);
        let index = index
            .ok_or_else(|| ErrorData::invalid_params(format!("Unknown tool '{name}'"), None))?;
        let (service, entries) = (self.service.clone(), self.entries.clone());
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        // On its own thread, so that a slow write does not block other requests.
        let outcome = spawn_blocking(move || (entries[index].run)(&service, arguments)).await;
        let result = match outcome.context("The tool crashed").flatten() {
            Ok(value) => CallToolResult::structured(value),
            Err(error) => {
                log(&format!("{name} failed: {error:#}"));
                CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))])
            }
        };
        Ok(result.into())
    }
}
