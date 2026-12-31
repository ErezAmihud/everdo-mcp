//! Entry point: `everdo-mcp [serve | provision | healthcheck]`.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use everdo_mcp::api::EverdoApi;
use everdo_mcp::database::EverdoDatabase;
use everdo_mcp::importer::HeadlessImporter;
use everdo_mcp::log::log;
use everdo_mcp::provision::provision;
use everdo_mcp::server::EverdoServer;
use everdo_mcp::service::{CONFIRM_TIMEOUT, EverdoService, system_clock};
use rmcp::transport::stdio;

fn main() -> ExitCode {
    let command = env::args().nth(1).unwrap_or_else(|| "serve".into());
    let outcome = match command.as_str() {
        "serve" => serve(),
        "provision" => provision(&data_dir(), setting),
        "healthcheck" => api().and_then(|api| api.check()),
        _ => Err(anyhow!("Unknown command; use serve, provision, healthcheck")),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&format!("everdo-mcp {command} failed: {error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<()> {
    let work_dir = PathBuf::from(setting_or("EVERDO_WORK_DIR", "/tmp"));
    let service = EverdoService {
        database: EverdoDatabase::new(data_dir().join("db")),
        importer: Box::new(HeadlessImporter {
            devtools_url: setting_or("EVERDO_DEVTOOLS_URL", "http://127.0.0.1:9222"),
            document_path: work_dir.join("everdo-import.json"),
            xdotool: "xdotool".into(),
        }),
        inbox: Box::new(api()?),
        lock_path: work_dir.join("everdo-mcp.lock"),
        clock: system_clock,
        confirm_timeout: CONFIRM_TIMEOUT,
    };
    EverdoServer::new(service, setting_or("EVERDO_SYNC_MODE", "server")).serve_client(stdio)
}

fn api() -> Result<EverdoApi> {
    let key = setting("EVERDO_API_KEY").context("EVERDO_API_KEY is not set")?;
    Ok(EverdoApi::new(setting_or("EVERDO_API_URL", "https://localhost:11111"), key))
}

fn data_dir() -> PathBuf {
    setting_or("EVERDO_DATA_DIR", "/data").into()
}

/// An empty setting counts as missing: .env files often list settings without a value.
fn setting(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn setting_or(name: &str, default: &str) -> String {
    setting(name).unwrap_or_else(|| default.into())
}
