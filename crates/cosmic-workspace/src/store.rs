//! Settings and saved state, both through `cosmic-config`.
//!
//! Settings are in `~/.config/cosmic/dev.kirkdiamond.CosmicWorkspace/v1/`: `apps` lists the web
//! apps and `autostart` is `true` or `false`. Changes apply at the next start.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cosmic::cosmic_config::{Config, ConfigGet, ConfigSet, Error};
use dock_core::apps::{self, App};
use serde::{Deserialize, Serialize};

use crate::APP_ID;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    /// Id of the app in front.
    pub active: String,
    /// Chromium zoom level per app id; 0 is 100%.
    pub zoom: BTreeMap<String, f64>,
}

impl Default for State {
    fn default() -> Self {
        Self { width: 1400.0, height: 900.0, maximized: false, active: String::new(), zoom: BTreeMap::new() }
    }
}

pub struct Store {
    pub apps: Vec<App>,
    pub state: State,
    /// What's wrong with the settings, to show the user.
    pub problem: Option<String>,
    saved: State,
    state_file: Option<Config>,
}

impl Store {
    pub fn open() -> Self {
        let mut problem = None;
        let mut list = apps::defaults();
        match Config::new(APP_ID, VERSION) {
            Ok(config) => {
                match config.get::<Vec<App>>("apps") {
                    Ok(found) => match apps::problems(&found).as_slice() {
                        [] => list = found,
                        problems => problem = Some(problems.join("; ")),
                    },
                    // First run: write the list out so there's something to edit.
                    Err(Error::NotFound | Error::NoConfigDirectory) => {
                        if let Err(e) = config.set("apps", &list) {
                            tracing::warn!("[config] couldn't write the app list: {e}");
                        }
                    }
                    Err(Error::GetKey(_, e)) if e.kind() == std::io::ErrorKind::NotFound => {
                        let _ = config.set("apps", &list);
                    }
                    Err(e) => problem = Some(e.to_string()),
                }
                sync_autostart(config.get("autostart").unwrap_or(false));
            }
            Err(e) => problem = Some(e.to_string()),
        }
        let problem = problem.map(|p| format!("The app list has a mistake, so CosmicWorkspace is using its defaults: {p}"));
        if let Some(p) = &problem {
            tracing::warn!("[config] {p}");
        }

        let state_file = Config::new_state(APP_ID, VERSION).ok();
        let state: State = state_file.as_ref().and_then(|c| c.get("shell").ok()).unwrap_or_default();
        Self { apps: list, saved: state.clone(), state, problem, state_file }
    }

    /// Writes the state if it changed.
    pub fn save(&mut self) {
        if self.state == self.saved {
            return;
        }
        if let Some(file) = &self.state_file
            && let Err(e) = file.set("shell", &self.state)
        {
            tracing::warn!("[state] couldn't save: {e}");
        }
        self.saved = self.state.clone();
    }
}

/// Adds or removes the app's autostart entry. `COSMIC_WORKSPACE_LAUNCHER` is set by the installed
/// launcher, which knows where CEF is; without it there's nothing safe to start.
fn sync_autostart(enabled: bool) {
    let Some(config) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
    else {
        return;
    };
    let file = config.join("autostart").join(format!("{APP_ID}.desktop"));
    let result = match (enabled, std::env::var("COSMIC_WORKSPACE_LAUNCHER")) {
        (false, _) if !file.exists() => Ok(()),
        (false, _) => std::fs::remove_file(&file),
        (true, Ok(launcher)) => std::fs::create_dir_all(config.join("autostart"))
            .and_then(|()| std::fs::write(&file, autostart_entry(&launcher))),
        (true, Err(_)) => {
            tracing::warn!("[autostart] only works for the installed app (`just install`)");
            Ok(())
        }
    };
    if let Err(e) = result {
        tracing::warn!("[autostart] {}: {e}", file.display());
    }
}

fn autostart_entry(launcher: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName=CosmicWorkspace\nExec=\"{launcher}\"\nIcon={APP_ID}\n")
}
