//! The few DevTools commands needed to click visible elements in Everdo's window.

use std::net::TcpStream;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};
use ureq::Agent;

const TIMEOUT: Duration = Duration::from_secs(15);

// Both finders return the element's centre, or null while it is hidden or covered by a dialog.
macro_rules! finder {
    ($find:literal) => {
        concat!(
            "(argument => {",
            $find,
            "if (!e || !e.getClientRects().length) return null;
            const b = e.getBoundingClientRect(), x = b.x + b.width / 2, y = b.y + b.height / 2;
            const top = document.elementFromPoint(x, y);
            return top && (e.contains(top) || top.contains(e)) ? [x, y] : null; })"
        )
    };
}
pub const FIND_SELECTOR: &str = finder!("const e = document.querySelector(argument);");
pub const FIND_TEXT: &str = finder!(
    "const e = [...document.querySelectorAll('button, a, li, div, span')]
        .filter(e => e.textContent.trim() === argument && e.getClientRects().length).pop();"
);

pub struct DevToolsPage {
    socket: WebSocket<TcpStream>,
    last_id: u64,
}

impl DevToolsPage {
    pub fn open(devtools_url: &str) -> Result<Self> {
        Self::connect(devtools_url).context("Cannot reach Everdo's window")
    }

    fn connect(devtools_url: &str) -> Result<Self> {
        let agent: Agent = Agent::config_builder().timeout_global(Some(TIMEOUT)).build().into();
        let pages: Vec<Value> =
            agent.get(format!("{devtools_url}/json/list")).call()?.body_mut().read_json()?;
        let is_window =
            |page: &&Value| page["url"].as_str().is_some_and(|url| url.ends_with("/index.html"));
        let window = pages.iter().find(is_window).context("its page is not loaded")?;
        let url = window["webSocketDebuggerUrl"].as_str().context("it is already debugged")?;
        let address = url.trim_start_matches("ws://").split('/').next().unwrap_or_default();
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let (socket, _) = tungstenite::client(url, stream)?;
        Ok(Self { socket, last_id: 0 })
    }

    /// Evaluates `finder(argument)` in the page.
    pub fn find(&mut self, finder: &str, argument: &str) -> Result<Option<(f64, f64)>> {
        let expression = format!("{finder}({})", json!(argument));
        let params = json!({ "expression": expression, "returnByValue": true });
        let mut reply = self.send("Runtime.evaluate", params)?;
        // Without a match the value is null or, after an error in the page, missing.
        Ok(serde_json::from_value(reply["result"]["value"].take())?)
    }

    pub fn click(&mut self, finder: &str, argument: &str) -> Result<()> {
        let position = self.find(finder, argument)?;
        let (x, y) = position.with_context(|| format!("'{argument}' is not clickable"))?;
        for event in ["mousePressed", "mouseReleased"] {
            let params =
                json!({ "type": event, "x": x, "y": y, "button": "left", "clickCount": 1 });
            self.send("Input.dispatchMouseEvent", params)?;
        }
        Ok(())
    }

    pub fn press_escape(&mut self) -> Result<()> {
        for event in ["keyDown", "keyUp"] {
            let key = json!({
                "type": event, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27
            });
            self.send("Input.dispatchKeyEvent", key)?;
        }
        Ok(())
    }

    /// Commands run one at a time, and no DevTools events are enabled: the next message replies.
    fn send(&mut self, method: &str, params: Value) -> Result<Value> {
        self.last_id += 1;
        let command = json!({ "id": self.last_id, "method": method, "params": params });
        let mut reply = self.exchange(command).context("Lost contact with Everdo's window")?;
        if reply["id"] != self.last_id || !reply["error"].is_null() {
            let reason = reply["error"]["message"].as_str().unwrap_or("unexpected reply");
            bail!("{method} failed: {reason}");
        }
        Ok(reply["result"].take())
    }

    fn exchange(&mut self, command: Value) -> Result<Value> {
        self.socket.send(Message::text(command.to_string()))?;
        loop {
            match self.socket.read()? {
                Message::Text(reply) => return Ok(serde_json::from_str(&reply)?),
                Message::Close(_) => bail!("the connection was closed"),
                _ => {}
            }
        }
    }
}

impl Drop for DevToolsPage {
    fn drop(&mut self) {
        // The page may be gone already, and then there is nothing left to close.
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}
