//! Where downloads go, and showing them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use dock_core::downloads::{free_path, safe_name};

use crate::shell::open_in_browser;

/// The user's Downloads folder.
pub fn usual_folder() -> PathBuf {
    let folder = dirs::download_dir().or_else(|| std::env::home_dir().map(|h| h.join("Downloads"))).unwrap_or_else(std::env::temp_dir);
    // Scripted runs leave the real one alone.
    #[cfg(feature = "script")]
    if std::env::var_os("KOSMIC_WORKSPACE_SCRIPT").is_some() && !folder.starts_with(std::env::temp_dir()) {
        return std::env::temp_dir().join("kosmic-workspace-script-downloads");
    }
    folder
}

/// A folder as people write it, e.g. `~/Downloads`.
pub fn describe(folder: &Path) -> String {
    match std::env::home_dir().and_then(|h| folder.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "your home folder".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// Decides where files go, and knows which are on their way.
pub struct Saving {
    /// The folder chosen in the settings, if any.
    pub chosen: Option<PathBuf>,
    running: BTreeSet<PathBuf>,
    /// Files saved in the usual folder as the chosen one wasn't there.
    elsewhere: BTreeSet<PathBuf>,
}

impl Saving {
    pub fn new(chosen: Option<PathBuf>) -> Self {
        Self { chosen, running: BTreeSet::new(), elsewhere: BTreeSet::new() }
    }

    /// The path for a file whose website suggested this name. Never one that's in use.
    pub fn save_as(&mut self, suggested: &str) -> PathBuf {
        let chosen = self.chosen.as_ref().filter(|f| f.is_dir());
        let folder = chosen.cloned().unwrap_or_else(usual_folder);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            tracing::warn!("[download] {}: {e}", folder.display());
        }
        // Also counts links that lead nowhere.
        let taken = |p: &Path| p.symlink_metadata().is_ok() || self.running.contains(p);
        let path = free_path(&folder, &safe_name(suggested), taken);
        if chosen.is_none() && self.chosen.is_some() {
            self.elsewhere.insert(path.clone());
        }
        self.running.insert(path.clone());
        path
    }

    /// Forgets a file that's done. Returns the chosen folder if that was missing.
    pub fn finished(&mut self, path: &Path) -> Option<PathBuf> {
        self.running.remove(path);
        self.elsewhere.remove(path).then(|| self.chosen.clone()).flatten()
    }

    /// The files on their way.
    pub fn names(&self) -> Vec<String> {
        self.running.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
    }
}

/// Shows a file in the file manager, or its folder if the file manager can't do that. Never
/// opens the file.
pub async fn show(path: PathBuf) {
    let Ok(url) = url::Url::from_file_path(&path) else { return };
    if let Err(e) = show_in_file_manager(url.as_str()).await {
        tracing::info!("[download] opening the folder instead: {e}");
        if let Some(folder) = path.parent() {
            open_in_browser(folder.display().to_string()).await;
        }
    }
}

async fn show_in_file_manager(url: &str) -> zbus::Result<()> {
    let name = "org.freedesktop.FileManager1";
    let bus = zbus::Connection::session().await?;
    bus.call_method(Some(name), "/org/freedesktop/FileManager1", Some(name), "ShowItems", &(vec![url], "")).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_never_replace_each_other() {
        let folder = std::env::temp_dir().join(format!("kosmic-workspace-downloads-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "mine").unwrap();
        let mut saving = Saving::new(Some(folder.clone()));
        let first = saving.save_as("../a.txt");
        assert_eq!(first, folder.join("a (1).txt"));
        assert_eq!(saving.save_as("a.txt"), folder.join("a (2).txt"), "the first is on its way");
        assert_eq!(saving.names(), ["a (1).txt", "a (2).txt"]);
        assert_eq!(saving.finished(&first), None);
        assert_eq!(saving.save_as("a.txt"), first);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
