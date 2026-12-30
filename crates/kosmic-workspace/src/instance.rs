//! One KosmicWorkspace at a time: a second launch hands its link to the first and exits.

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use zbus::Connection;
use zbus::Variant;

use crate::APP_ID;

/// The action name for opening a link in the running KosmicWorkspace.
pub const OPEN: &str = "open";
/// How long the first instance may take to start listening.
const PATIENCE: Duration = Duration::from_secs(10);

/// Becomes the running KosmicWorkspace, holding the returned lock until exit, or passes `link` to
/// the one that already runs (`None`).
pub fn claim(root: &Path, link: Option<&str>) -> Result<Option<File>, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let path = root.join("kosmic-workspace.lock");
    let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => {
            zbus::block_on(activate(link)).map_err(|e| format!("KosmicWorkspace is already running but didn't answer: {e}"))?;
            Ok(None)
        }
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

async fn activate(link: Option<&str>) -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let path = format!("/{}", APP_ID.replace('.', "/"));
    let started = Instant::now();
    loop {
        // Lets the compositor raise the window on this launch's behalf.
        let mut data: HashMap<&str, Variant<'_>> = HashMap::new();
        if let Ok(token) = std::env::var("XDG_ACTIVATION_TOKEN") {
            data.insert("activation-token", token.into());
        }
        let to = (Some(APP_ID), path.as_str(), Some("org.freedesktop.DbusActivation"));
        let sent = match link {
            Some(link) => bus.call_method(to.0, to.1, to.2, "ActivateAction", &(OPEN, vec![link], data)).await,
            None => bus.call_method(to.0, to.1, to.2, "Activate", &(data,)).await,
        };
        match sent {
            Ok(_) => return Ok(()),
            // It may still be starting.
            Err(_) if started.elapsed() < PATIENCE => tokio::time::sleep(Duration::from_millis(100)).await,
            Err(e) => return Err(e),
        }
    }
}
