//! KosmicWorkspace: web apps side by side in one COSMIC window.
//!
//! `kosmic-workspace` starts it or raises the running one; `kosmic-workspace <url>` also opens an `https://` or
//! `slack://` link in the app it belongs to. Extra Chromium switches can be passed in
//! `KOSMIC_WORKSPACE_CEF_FLAGS`.

mod downloads;
mod icons;
mod instance;
#[cfg(feature = "script")]
mod script;
mod settings;
mod shell;
mod slack_links;
mod store;
mod view;

use std::path::PathBuf;
use std::process::ExitCode;

use cosmic::app::Settings;
use cosmic::iced::Size;
use dock_web::engine;

pub const APP_ID: &str = "com.kosmicapps.Workspace";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "kosmic_workspace=info,dock_core=info,dock_web=info".into()),
        )
        .init();

    // CEF runs this same program for its helper processes, with `--type=…`.
    let helper = std::env::args().any(|a| a.starts_with("--type="));
    let link = std::env::args().skip(1).find(|a| !a.starts_with('-'));

    let Some(root) = data_dir() else { return fail("couldn't find the home folder") };
    // Scripted runs change settings and load stand-in pages: never on someone's real folders.
    #[cfg(feature = "script")]
    if !helper && std::env::var_os("KOSMIC_WORKSPACE_SCRIPT").is_some() && !script::is_isolated() {
        return fail("scripts need XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_STATE_HOME set to full paths in a temporary folder");
    }
    // Two copies can't share the profiles, so settle who runs before CEF starts.
    let _lock = if helper {
        None
    } else {
        match instance::claim(&root, link.as_deref()) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => return fail(&e),
        }
    };

    let store = (!helper).then(|| {
        let mut store = store::Store::open();
        store.remove_deleted(&root);
        store
    });

    let switches: Vec<String> = std::env::var("KOSMIC_WORKSPACE_CEF_FLAGS")
        .unwrap_or_default()
        .split_whitespace()
        .map(|s| s.trim_start_matches('-').to_string())
        .collect();
    let config = engine::Config {
        dark: !helper && cosmic::theme::system_preference().theme_type.is_dark(),
        root_cache: root.clone(),
        extra_switches: engine::default_switches(&switches, engine::is_wayland()),
        verbose: std::env::var_os("KOSMIC_WORKSPACE_CEF_VERBOSE").is_some(),
    };
    match engine::start(&config) {
        Ok(engine::Startup::Helper(code)) => return ExitCode::from(code as u8),
        Ok(engine::Startup::Browser) => {}
        Err(e) => return fail(&e),
    }

    let Some(store) = store else { return fail("a helper process didn't finish") };
    let size = Size::new(store.state.width, store.state.height);
    let settings = Settings::default().size(size).size_limits(cosmic::iced::Limits::NONE.min_width(480.0).min_height(360.0));
    let result = cosmic::app::run_single_instance::<shell::Dock>(settings, shell::Flags { root, store, link });

    // Normally `Dock` shuts CEF down and exits as it's dropped. This is for when the
    // window never opened.
    engine::shutdown();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("kosmic-workspace: {message}");
    ExitCode::FAILURE
}

/// Where profiles (sign-ins, cookies, site storage) live. Not in the cache folder, so
/// clearing caches doesn't sign anyone out.
fn data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|h| h.join(".local/share")))
        .map(|p| p.join("kosmic-workspace"))
}
