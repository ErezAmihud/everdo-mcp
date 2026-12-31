use chrono::{SecondsFormat, Utc};

/// stdout carries the MCP protocol, so logs go to stderr.
pub fn log(message: &str) {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    eprintln!("{now} {message}");
}
