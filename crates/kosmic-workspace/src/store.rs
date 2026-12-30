//! Settings and saved state, both through `cosmic-config`.
//!
//! Settings are in `~/.config/cosmic/com.kosmicapps.Workspace/v1/`: `profiles` lists
//! the profiles and their web apps, `autostart` and `notifications` are `true` or `false`, and
//! `downloads` is a folder, if it isn't the usual one.
//! The settings page changes them; edits by hand apply at the next start. `apps` is the list
//! from before profiles: it's read once, to make the first one, and then left alone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cosmic::cosmic_config::{Config, ConfigGet, ConfigSet, Error};
use dock_core::apps::{self, App};
use dock_core::profiles::{self, Profile};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::APP_ID;

const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    /// Id of the profile in front.
    pub profile: String,
    /// Id of the app in front in each profile, by the profile's id.
    pub fronts: BTreeMap<String, String>,
    /// Id of the app in front, from before profiles.
    #[serde(skip_serializing)]
    pub active: String,
    /// Chromium zoom level per app id; 0 is 100%.
    pub zoom: BTreeMap<String, f64>,
    /// The desktop entry that had `slack://` links before this app, to give them back to.
    pub slack_before: String,
    /// Sessions of deleted profiles, removed from disk at the next start.
    pub deleted: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            width: 1400.0,
            height: 900.0,
            maximized: false,
            profile: String::new(),
            fronts: BTreeMap::new(),
            active: String::new(),
            zoom: BTreeMap::new(),
            slack_before: String::new(),
            deleted: Vec::new(),
        }
    }
}

pub struct Store {
    /// Never empty.
    pub profiles: Vec<Profile>,
    pub autostart: bool,
    /// Whether any app may show desktop notifications.
    pub notifications: bool,
    /// Where downloads go, if not the usual folder.
    pub downloads: Option<PathBuf>,
    pub state: State,
    /// What's wrong with the settings, to show the user. They aren't written until it's
    /// fixed, so nothing in the file is lost.
    pub problem: Option<String>,
    saved: State,
    settings: Option<Config>,
    state_file: Option<Config>,
}

/// `None` if the setting isn't there.
fn read<T: DeserializeOwned>(config: &Config, key: &str) -> Result<Option<T>, String> {
    match config.get(key) {
        Ok(value) => Ok(Some(value)),
        Err(Error::NotFound | Error::NoConfigDirectory) => Ok(None),
        Err(Error::GetKey(_, e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{key}: {e}")),
    }
}

/// The profiles in the settings, and whether they still have to be written there.
fn load(config: &Config) -> Result<(Vec<Profile>, bool), String> {
    if let Some(found) = read::<Vec<Profile>>(config, "profiles")? {
        let problems = profiles::problems(&found);
        return if problems.is_empty() { Ok((found, false)) } else { Err(problems.join("; ")) };
    }
    let Some(old) = read::<Vec<App>>(config, "apps")? else { return Ok((fresh(), true)) };
    let problems = apps::problems(&old);
    if problems.is_empty() { Ok((vec![Profile::first(old)], true)) } else { Err(problems.join("; ")) }
}

fn fresh() -> Vec<Profile> {
    vec![Profile::first(apps::defaults())]
}

impl Store {
    pub fn open() -> Self {
        let settings = Config::new(APP_ID, VERSION).map_err(|e| e.to_string());
        let loaded = settings.as_ref().map_err(Clone::clone).and_then(load);
        let (profiles, new, problem) = match loaded {
            Ok((profiles, new)) => (profiles, new, None),
            Err(e) => (fresh(), false, Some(format!("The settings file has a mistake, so KosmicWorkspace is using its defaults: {e}"))),
        };
        if let Some(p) = &problem {
            tracing::warn!("[config] {p}");
        }
        let settings = settings.ok();
        let flag = |key, default| settings.as_ref().and_then(|c| c.get(key).ok()).unwrap_or(default);
        let (autostart, notifications) = (flag("autostart", false), flag("notifications", true));
        let folder: Option<PathBuf> = settings.as_ref().and_then(|c| c.get("downloads").ok()).unwrap_or_default();
        let downloads = folder.filter(|f| f.is_absolute());
        sync_autostart(autostart, false);

        let state_file = Config::new_state(APP_ID, VERSION).ok();
        let mut state: State = state_file.as_ref().and_then(|c| c.get("shell").ok()).unwrap_or_default();
        let saved = state.clone();
        if !profiles.iter().any(|p| p.id == state.profile) {
            state.profile = profiles[0].id.clone();
        }
        if !state.active.is_empty() {
            state.fronts.entry(profiles[0].id.clone()).or_insert(std::mem::take(&mut state.active));
        }
        let store = Self { profiles, autostart, notifications, downloads, state, problem, saved, settings, state_file };
        if new {
            store.save_profiles();
        }
        store
    }

    pub fn editable(&self) -> bool {
        self.problem.is_none()
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    fn set<T: Serialize>(&self, key: &str, value: T) {
        if let Some(config) = self.settings.as_ref().filter(|_| self.editable())
            && let Err(e) = config.set(key, value)
        {
            tracing::warn!("[config] couldn't save {key}: {e}");
        }
    }

    pub fn save_profiles(&self) {
        self.set("profiles", &self.profiles);
    }

    pub fn set_autostart(&mut self, on: bool) {
        self.autostart = on;
        self.set("autostart", on);
        sync_autostart(on, true);
    }

    pub fn set_notifications(&mut self, on: bool) {
        self.notifications = on;
        self.set("notifications", on);
    }

    pub fn set_downloads(&mut self, folder: Option<PathBuf>) {
        self.set("downloads", &folder);
        self.downloads = folder;
    }

    /// Where the settings are, to show in the file manager.
    pub fn folder() -> Option<PathBuf> {
        config_dir().map(|c| c.join("cosmic").join(APP_ID).join(format!("v{VERSION}")))
    }

    /// Removes the sign-ins of profiles deleted last time. Only before CEF starts, while
    /// nothing uses them.
    pub fn remove_deleted(&mut self, root: &Path) {
        if self.state.deleted.is_empty() || !self.editable() {
            return;
        }
        let gone = profiles::unused(&self.profiles, std::mem::take(&mut self.state.deleted));
        for session in gone.into_iter().filter(|s| apps::is_slug(s)) {
            let folder = session_folder(root, &session);
            match std::fs::remove_dir_all(&folder) {
                Ok(()) => tracing::info!("[profile] removed the sign-in {session}"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!("[profile] {}: {e}", folder.display());
                    self.state.deleted.push(session);
                }
            }
        }
        self.save();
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

/// Chrome requires these to be directly inside the root folder.
pub fn session_folder(root: &Path, session: &str) -> PathBuf {
    root.join(format!("profile-{session}"))
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".config")))
}

/// The installed app's launcher, which knows where CEF is. `None` when running from the
/// source tree.
fn launcher() -> Option<String> {
    std::env::var("KOSMIC_WORKSPACE_LAUNCHER").ok()
}

/// Whether this is the installed app. Only it has a desktop entry that can be given links.
pub fn is_installed() -> bool {
    launcher().is_some()
}

/// Adds or removes the app's autostart entry. From the source tree it starts this same
/// build, but leaves an entry that's already there alone at start-up (`changed` is false):
/// it may be the installed app's.
fn sync_autostart(enabled: bool, changed: bool) {
    let Some(config) = config_dir() else { return };
    let file = config.join("autostart").join(format!("{APP_ID}.desktop"));
    let result = if !enabled {
        if file.exists() { std::fs::remove_file(&file) } else { Ok(()) }
    } else if !changed && !is_installed() && file.exists() {
        Ok(())
    } else {
        let command = match launcher() {
            Some(launcher) => vec![launcher],
            None => this_build(),
        };
        std::fs::create_dir_all(config.join("autostart"))
            .and_then(|()| std::fs::write(&file, autostart_entry(&command)))
    };
    if let Err(e) = result {
        tracing::warn!("[autostart] {}: {e}", file.display());
    }
}

/// Runs this program with the CEF libraries it's using now.
fn this_build() -> Vec<String> {
    let set = |name: &str| std::env::var(name).ok().map(|value| format!("{name}={value}"));
    let program = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let variables = [set("CEF_PATH"), set("LD_LIBRARY_PATH")].into_iter().flatten();
    std::iter::once("env".to_string()).chain(variables).chain([program]).collect()
}

fn autostart_entry(command: &[String]) -> String {
    let exec: Vec<String> = command.iter().map(|arg| quoted(arg)).collect();
    format!("[Desktop Entry]\nType=Application\nName=KosmicWorkspace\nExec={}\nIcon={APP_ID}\n", exec.join(" "))
}

/// An argument as the desktop entry format wants it.
fn quoted(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            // Once for the quotes, and once more as every value in the file is unescaped.
            '"' | '`' | '$' => out.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_commands_are_quoted() {
        let entry = autostart_entry(&["env".into(), "CEF_PATH=/a b/100%".into(), "/x/kosmic-workspace".into()]);
        assert!(entry.contains("\nExec=\"env\" \"CEF_PATH=/a b/100%%\" \"/x/kosmic-workspace\"\n"), "{entry}");
        assert_eq!(quoted("a$b"), r#""a\\$b""#);
        assert_eq!(quoted(r"a\b"), r#""a\\\\b""#);
    }
}
