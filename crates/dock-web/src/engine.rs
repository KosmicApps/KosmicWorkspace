//! Starting, pumping and stopping CEF.

use std::path::{Path, PathBuf};

use cef::{CefString, ImplCommandLine, args::Args};

use crate::renderer;

/// What [`start`] did.
pub enum Startup {
    /// This process was a CEF helper (renderer, GPU, utility…) and has finished.
    /// Exit with this code straight away.
    Helper(i32),
    /// This is the browser process and CEF is ready. Create the UI, call [`pump`]
    /// regularly and [`shutdown`] before exiting.
    Browser,
}

pub struct Config {
    /// Root folder for all profiles' caches and cookies.
    pub root_cache: PathBuf,
    /// Extra Chromium switches, e.g. `ozone-platform=wayland` (no leading dashes).
    pub extra_switches: Vec<String>,
    /// Log level for CEF's own logging to stderr.
    pub verbose: bool,
}

/// Starts CEF. Call this first thing in `main`, before any other threads or windows.
pub fn start(config: &Config) -> Result<Startup, String> {
    // Check the CEF headers we were built against match the loaded libcef.
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);

    let args = Args::new();
    let cmd = args.as_cmd_line().ok_or("couldn't read the command line")?;
    let is_browser = cmd.has_switch(Some(&CefString::from("type"))) != 1;

    let mut app = renderer::app(config.extra_switches.clone());
    let code = cef::execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if !is_browser {
        return Ok(Startup::Helper(code));
    }
    if code != -1 {
        return Err(format!("CEF helper start-up returned {code} in the browser process"));
    }

    std::fs::create_dir_all(&config.root_cache).map_err(|e| format!("{}: {e}", config.root_cache.display()))?;
    let cef_dir = cef_dir();
    let settings = cef::Settings {
        windowless_rendering_enabled: 1,
        // We call `pump` from the app's update loop, on the main thread.
        external_message_pump: 1,
        root_cache_path: path(&config.root_cache),
        resources_dir_path: path(&cef_dir),
        locales_dir_path: path(&cef_dir.join("locales")),
        log_severity: if config.verbose { cef::LogSeverity::INFO } else { cef::LogSeverity::WARNING },
        persist_session_cookies: 1,
        ..Default::default()
    };
    if cef::initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
        return Err("CEF failed to initialise (see stderr)".into());
    }
    Ok(Startup::Browser)
}

/// Runs pending CEF work. Call often (every few ms) from the main thread.
pub fn pump() {
    cef::do_message_loop_work();
}

/// Whether CEF has finished starting, so [`WebView`](crate::WebView)s can be created.
pub fn is_ready() -> bool {
    renderer::READY.load(std::sync::atomic::Ordering::SeqCst)
}

/// Closes CEF. Every browser must have been closed first.
pub fn shutdown() {
    cef::shutdown();
}

/// Where libcef's resources (`icudtl.dat`, `*.pak`, `locales/`) are: `$CEF_PATH` if
/// set, otherwise next to the executable.
pub fn cef_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("CEF_PATH") {
        return PathBuf::from(p);
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

pub(crate) fn path(p: &Path) -> CefString {
    CefString::from(p.to_string_lossy().as_ref())
}
