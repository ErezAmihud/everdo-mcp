use std::collections::HashMap;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::fake_everdo::assert_fails;

fn provision(directory: &Path, env: &[(&str, &str)]) -> Result<Value> {
    let env: HashMap<&str, &str> = env.iter().copied().collect();
    everdo_mcp::provision::provision(directory, |name| env.get(name).map(|v| v.to_string()))?;
    Ok(serde_json::from_str(&fs::read_to_string(directory.join("config.json"))?)?)
}

#[test]
fn server_mode_listens_for_other_computers() {
    let config = provision(tempdir().unwrap().path(), &[("EVERDO_API_KEY", "abc123")]).unwrap();
    let server = json!({ "host": "0.0.0.0", "port": 11111, "key": "abc123" });
    let expected =
        json!({ "sync": { "mode": "master" }, "api": { "enable": true, "server": server } });
    assert_eq!(config, expected);
}

#[test]
fn client_mode_joins_an_existing_server() {
    let env = [
        ("EVERDO_API_KEY", "abc123"),
        ("EVERDO_SYNC_MODE", "client"),
        ("EVERDO_SERVER_HOST", "desktop"),
        ("EVERDO_SERVER_KEY", "xyz789"),
    ];
    let config = provision(tempdir().unwrap().path(), &env).unwrap();
    let server = json!({ "host": "desktop", "port": 11111, "key": "xyz789" });
    assert_eq!(config["sync"], json!({ "mode": "slave", "server": server }));
    assert_eq!(config["api"]["server"]["host"], "localhost");
}

#[test]
fn other_settings_survive_and_the_file_becomes_private() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("config.json");
    fs::write(&path, r#"{"archiveDays": 30, "sync": {"mode": "none"}}"#).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    let config = provision(directory.path(), &[("EVERDO_API_KEY", "abc123")]).unwrap();
    assert_eq!(config["archiveDays"], 30);
    assert_eq!(config["sync"]["mode"], "master");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
}

#[test]
fn bad_settings_are_explained() {
    let key = ("EVERDO_API_KEY", "abc123");
    let client = [key, ("EVERDO_SYNC_MODE", "client")];
    let host = ("EVERDO_SERVER_HOST", "desktop");
    let cases: [(&[_], _); 5] = [
        (&[], "EVERDO_API_KEY"),
        (&[("EVERDO_API_KEY", "not-alnum!")], "alphanumeric"),
        (&[key, ("EVERDO_SYNC_MODE", "cloud")], "EVERDO_SYNC_MODE"),
        (&client, "EVERDO_SERVER_HOST"),
        (&[client[0], client[1], host, ("EVERDO_SERVER_PORT", "x")], "EVERDO_SERVER_PORT"),
    ];
    for (env, reason) in cases {
        let directory = tempdir().unwrap();
        assert_fails(provision(directory.path(), env), reason);
        assert!(!directory.path().join("config.json").exists());
    }
}
