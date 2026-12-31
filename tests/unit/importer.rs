use std::cell::RefCell;
use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::thread::spawn;

use everdo_mcp::importer::HeadlessImporter;
use everdo_mcp::service::JsonImporter;
use serde_json::{Value, json};
use tempfile::tempdir;
use tungstenite::Message;

/// "dialog" exists while the import dialog is open; Return closes it, like in Everdo.
const XDOTOOL: &str = r#"#!/bin/sh
cd "$(dirname "$0")"
case "$1 $2" in
  search*) [ -e dialog ] && echo 1 ;;
  "key Return") rm dialog ;;
esac"#;

/// Everdo's DevTools port, for one import. Returns its address.
fn serve_devtools(dialog: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let pages = json!([
        { "url": "file:///everdo/index.html", "webSocketDebuggerUrl": format!("ws://{address}/") }
    ])
    .to_string();
    spawn(move || {
        let (mut http, _) = listener.accept().unwrap();
        let _ = http.read(&mut [0; 4096]).unwrap();
        let length = pages.len();
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n");
        write!(http, "{head}\r\n{pages}").unwrap();

        let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
        let mut menu_is_open = false;
        while let Ok(Message::Text(command)) = socket.read() {
            let command: Value = serde_json::from_str(&command).unwrap();
            let params = &command["params"];
            if params["type"] == "mouseReleased" {
                if menu_is_open {
                    fs::write(&dialog, "").unwrap();
                }
                menu_is_open = true;
            }
            let expression = params["expression"].as_str().unwrap_or_default();
            let is_visible = menu_is_open || expression.contains("#settings");
            let value = if is_visible { json!([1, 1.5]) } else { Value::Null };
            let reply = json!({ "id": command["id"], "result": { "result": { "value": value } } });
            socket.send(Message::text(reply.to_string())).unwrap();
        }
    });
    address
}

#[test]
fn the_document_outlives_the_dialog_until_the_write_is_confirmed() {
    let directory = tempdir().unwrap();
    let path = |name| directory.path().join(name);
    fs::write(path("xdotool"), XDOTOOL).unwrap();
    fs::set_permissions(path("xdotool"), Permissions::from_mode(0o755)).unwrap();
    let importer = HeadlessImporter {
        devtools_url: format!("http://{}", serve_devtools(path("dialog"))),
        document_path: path("import.json"),
        xdotool: path("xdotool").into(),
    };

    let document = json!({ "items": [{ "id": "A1" }], "tags": [] });
    let seen = RefCell::new(None);
    let confirm = || {
        assert!(!path("dialog").exists());
        let mode = fs::metadata(path("import.json"))?.permissions().mode();
        assert_eq!(mode & 0o077, 0);
        *seen.borrow_mut() = Some(serde_json::from_str(&fs::read_to_string(path("import.json"))?)?);
        Ok(())
    };
    importer.run(&|| Ok(document.clone()), &confirm).unwrap();
    assert_eq!(seen.into_inner(), Some(document));
    assert!(!path("import.json").exists());
}
