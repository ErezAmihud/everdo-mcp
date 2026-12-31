//! Runs Everdo's own "Import Data as JSON" menu command in a headless instance.
//!
//! Import is the only documented way to edit existing items. It has no command-line or HTTP
//! equivalent, so the menu is clicked through Chromium's DevTools port and the native GTK file
//! dialog is answered with xdotool. Each step waits for its visible effect instead of sleeping,
//! and callers confirm the outcome in the database.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::devtools::{DevToolsPage, FIND_SELECTOR, FIND_TEXT};
use crate::log::log;
use crate::service::JsonImporter;

const DIALOG_TITLE: &str = "Import Everdo Json";
const MENU_BUTTON: &str = "#settings";
const MENU_ENTRY: &str = "Import Data as JSON";
const SKIP_SYNC_OFFER: &str = "Continue without sync";
const ATTEMPTS: u32 = 3;
// Generous, because it only delays failures and slow computers need it.
const TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);
const GTK_SETTLE: Duration = Duration::from_millis(300);

pub struct HeadlessImporter {
    pub devtools_url: String,
    pub document_path: PathBuf,
    /// The program that answers the file dialog.
    pub xdotool: OsString,
}

impl JsonImporter for HeadlessImporter {
    fn run(
        &self,
        build: &dyn Fn() -> Result<Value>,
        confirm: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        // Everdo may read the file after its dialog closes, so keep it until then.
        let outcome = self.import(build).and_then(|()| confirm());
        if self.document_path.exists() {
            fs::remove_file(&self.document_path).context("Cannot remove the import file")?;
        }
        outcome
    }
}

impl HeadlessImporter {
    fn import(&self, build: &dyn Fn() -> Result<Value>) -> Result<()> {
        let mut attempt = 1;
        loop {
            // Retrying is safe: imports are upserts keyed by id.
            let Err(error) = self.attempt(build) else { return Ok(()) };
            log(&format!("Import attempt {attempt}/{ATTEMPTS} failed: {error:#}"));
            if attempt == ATTEMPTS {
                return Err(error);
            }
            attempt += 1;
        }
    }

    fn attempt(&self, build: &dyn Fn() -> Result<Value>) -> Result<()> {
        self.close_leftover_dialog()?;
        self.open_dialog()?;
        sleep(GTK_SETTLE);
        // "/" makes GTK swap in its path field and drops keys typed meanwhile, so the path is
        // only typed once that field has had time to appear.
        self.type_keys(&["key", "slash"])?;
        sleep(GTK_SETTLE);
        self.type_keys(&["key", "ctrl+a"])?;
        self.type_keys(&["type", "--delay", "12", &self.document_path.to_string_lossy()])?;
        sleep(GTK_SETTLE);
        self.write_document(&build()?).context("Cannot write the import file")?;
        self.type_keys(&["key", "Return"])?;
        wait_until("Everdo to accept the file", || Ok(!self.dialog_is_open()?))
    }

    fn open_dialog(&self) -> Result<()> {
        let mut page = DevToolsPage::open(&self.devtools_url)?;
        reach_main_window(&mut page)?;
        page.click(FIND_SELECTOR, MENU_BUTTON)?;
        wait_until("the main menu to open", || Ok(page.find(FIND_TEXT, MENU_ENTRY)?.is_some()))?;
        page.click(FIND_TEXT, MENU_ENTRY)?;
        wait_until("the import dialog to open", || self.dialog_is_open())
    }

    fn write_document(&self, document: &Value) -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        options.open(&self.document_path)?.write_all(document.to_string().as_bytes())?;
        Ok(())
    }

    fn close_leftover_dialog(&self) -> Result<()> {
        wait_until("a leftover import dialog to close", || {
            if !self.dialog_is_open()? {
                return Ok(true);
            }
            self.type_keys(&["key", "Escape"])?;
            sleep(GTK_SETTLE);
            Ok(false)
        })
    }

    fn dialog_is_open(&self) -> Result<bool> {
        // xdotool exits with 1 when nothing matches, so the exit code is not checked.
        let found = self.run_xdotool(&["search", "--onlyvisible", "--name", DIALOG_TITLE])?;
        Ok(!found.stdout.trim_ascii().is_empty())
    }

    fn type_keys(&self, arguments: &[&str]) -> Result<()> {
        let Output { status, stderr, .. } = self.run_xdotool(arguments)?;
        if !status.success() {
            let reason = String::from_utf8_lossy(&stderr);
            bail!("xdotool {} failed: {}", arguments[0], reason.trim());
        }
        Ok(())
    }

    fn run_xdotool(&self, arguments: &[&str]) -> Result<Output> {
        Command::new(&self.xdotool).args(arguments).output().context("Cannot run xdotool")
    }
}

/// Dismisses first-run offers and stray dialogs until the menu button is clickable.
pub fn reach_main_window(page: &mut DevToolsPage) -> Result<()> {
    wait_until("Everdo's main window", || {
        let menu_is_open = page.find(FIND_TEXT, MENU_ENTRY)?.is_some();
        if !menu_is_open && page.find(FIND_SELECTOR, MENU_BUTTON)?.is_some() {
            return Ok(true);
        }
        if page.find(FIND_TEXT, SKIP_SYNC_OFFER)?.is_some() {
            page.click(FIND_TEXT, SKIP_SYNC_OFFER)?;
        } else {
            page.press_escape()?;
        }
        sleep(GTK_SETTLE);
        Ok(false)
    })
}

fn wait_until(description: &str, mut condition: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition()? {
        if Instant::now() >= deadline {
            bail!("Timed out waiting for {description}");
        }
        sleep(POLL);
    }
    Ok(())
}
