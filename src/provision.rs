//! Writes the companion's sync and API settings into Everdo's documented config.json.

use std::fs::{self, OpenOptions, Permissions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value, json};

use crate::log::log;

const DEFAULT_PORT: u16 = 11111;

/// `env` looks up a setting and treats an empty one as missing.
pub fn provision(data_dir: &Path, env: impl Fn(&str) -> Option<String>) -> Result<()> {
    let required = |name: &str| env(name).with_context(|| format!("{name} is not set"));
    let key = |name: &str| {
        let value = required(name)?;
        // https://everdo.net/docs/sync/network/ - other characters break connections.
        if !value.chars().all(|c| c.is_ascii_alphanumeric()) {
            bail!("{name} must be alphanumeric");
        }
        Ok(value)
    };

    let mode = env("EVERDO_SYNC_MODE").unwrap_or_else(|| "server".into());
    // Everdo's own names for the modes its settings screen calls Server, Client and None.
    let sync = match mode.as_str() {
        "server" => json!({ "mode": "master" }),
        "none" => json!({ "mode": "none" }),
        "client" => json!({
            "mode": "slave",
            "server": {
                "host": required("EVERDO_SERVER_HOST")?,
                "port": port(env("EVERDO_SERVER_PORT"))?,
                "key": key("EVERDO_SERVER_KEY")?,
            },
        }),
        _ => bail!("EVERDO_SYNC_MODE must be one of server, client, none, not '{mode}'"),
    };
    let api = json!({
        "enable": true,
        "server": {
            // Inside the container; compose.yaml decides which host address publishes it.
            "host": if mode == "server" { "0.0.0.0" } else { "localhost" },
            "port": DEFAULT_PORT,
            "key": key("EVERDO_API_KEY")?,
        },
    });

    let path = data_dir.join("config.json");
    update(&path, [("sync", sync), ("api", api)])
        .with_context(|| format!("Cannot update {}", path.display()))?;
    log(&format!("Configured Everdo as sync {mode} in {}", data_dir.display()));
    Ok(())
}

fn port(value: Option<String>) -> Result<u16> {
    let Some(value) = value else { return Ok(DEFAULT_PORT) };
    value.parse().with_context(|| format!("EVERDO_SERVER_PORT must be a number, not '{value}'"))
}

/// Everdo keeps its other settings in the same file.
fn update(path: &Path, settings: [(&str, Value); 2]) -> Result<()> {
    let mut config: Map<String, Value> = Map::new();
    if path.exists() {
        fs::set_permissions(path, Permissions::from_mode(0o600))?;
        config = serde_json::from_str(&fs::read_to_string(path)?)?;
    }
    config.extend(settings.map(|(name, value)| (name.to_owned(), value)));
    let file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    let formatter = PrettyFormatter::with_indent(b"    ");
    config.serialize(&mut Serializer::with_formatter(file, formatter))?;
    Ok(())
}
