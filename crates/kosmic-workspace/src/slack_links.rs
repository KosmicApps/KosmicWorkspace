//! Which program the desktop hands `slack://` links to, through `xdg-mime`.

use crate::APP_ID;
use crate::shell::command;

const SCHEME: &str = "x-scheme-handler/slack";

/// The desktop entry that opens them now, such as `dock.desktop`. `None` if there's none.
pub async fn current() -> Option<String> {
    let out = command("xdg-mime").args(["query", "default", SCHEME]).output().await.ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Hands them to `entry`, and returns who has them afterwards.
pub async fn give_to(entry: String) -> Option<String> {
    if let Err(e) = command("xdg-mime").args(["default", &entry, SCHEME]).status().await {
        tracing::warn!("[link] xdg-mime: {e}");
    }
    current().await
}

pub fn ours() -> String {
    format!("{APP_ID}.desktop")
}
