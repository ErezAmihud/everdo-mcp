//! Client for Everdo's documented HTTP API: https://everdo.net/docs/advanced/api/

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use ureq::Agent;
use ureq::tls::TlsConfig;

use crate::service::Inbox;

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct EverdoApi {
    base_url: String,
    key: String,
}

impl EverdoApi {
    pub fn new(base_url: String, key: String) -> Self {
        Self { base_url, key }
    }

    /// Succeeds when the API answers with the configured key.
    pub fn check(&self) -> Result<()> {
        let url = format!("{}/time", self.base_url);
        self.explain(agent().get(url).query("key", &self.key).call())?;
        Ok(())
    }

    fn explain<T>(&self, result: Result<T, ureq::Error>) -> Result<T> {
        result.map_err(|error| match error {
            ureq::Error::StatusCode(status) => {
                anyhow!("Everdo's API refused the request: HTTP {status}")
            }
            _ => anyhow!("Everdo's API at {} did not answer: {error}", self.base_url),
        })
    }
}

impl Inbox for EverdoApi {
    fn add(&self, title: &str, note: Option<&str>, focused: bool) -> Result<String> {
        let url = format!("{}/api/items", self.base_url);
        let item = json!({ "title": title, "note": note, "isFocused": focused });
        let response = agent().post(url).query("key", &self.key).send_json(item);
        let created: Value = self.explain(self.explain(response)?.body_mut().read_json())?;
        let id = created["id"].as_str();
        Ok(id.context("Everdo's API did not return the new item's id")?.to_uppercase())
    }
}

/// Created per request: sessions rarely make one, and TLS settings take memory.
fn agent() -> Agent {
    // Everdo generates a self-signed certificate; its own docs use `curl -k`. This is only
    // acceptable because we talk to Everdo over loopback.
    let tls = TlsConfig::builder().disable_verification(true).build();
    Agent::config_builder().tls_config(tls).timeout_global(Some(TIMEOUT)).build().new_agent()
}
