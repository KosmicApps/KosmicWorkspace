//! Starting, pumping and stopping CEF.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cef::{CefString, ImplCommandLine, args::Args};
use cosmic::iced::futures::{Stream, stream};
use tokio::sync::Notify;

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

static STARTED_DARK: AtomicBool = AtomicBool::new(false);

/// What [`Config::dark`] was.
pub(crate) fn started_dark() -> bool {
    STARTED_DARK.load(Ordering::SeqCst)
}

pub struct Config {
    /// Root folder for all profiles' caches and cookies.
    pub root_cache: PathBuf,
    /// Extra Chromium switches, e.g. `ozone-platform=wayland` (no leading dashes).
    pub extra_switches: Vec<String>,
    /// Whether pages that follow the system start dark. Views can differ later, but this
    /// one is there from a page's first moment.
    pub dark: bool,
    /// Log level for CEF's own logging to stderr.
    pub verbose: bool,
}

/// The Chromium switches Dock needs, followed by `user` switches (no leading dashes).
///
/// - `ozone-platform=headless`: the Wayland backend ignores the scale given to
///   off-screen browsers, so pages render at 1x and look blurry on HiDPI.
/// - `enable-features=WebRTCPipeWireCapturer` on Wayland: without it WebRTC uses the
///   X11 screen capturer, so screen sharing captures nothing and the portal picker
///   never opens. `enable-features` values from `user` are merged in, not replaced.
pub fn default_switches(user: &[String], wayland: bool) -> Vec<String> {
    let mut features: Vec<String> = Vec::new();
    if wayland {
        features.push("WebRTCPipeWireCapturer".into());
    }
    let mut out = Vec::new();
    for switch in user {
        match switch.strip_prefix("enable-features=") {
            Some(list) => {
                for f in list.split(',').filter(|f| !f.is_empty()) {
                    if !features.iter().any(|x| x == f) {
                        features.push(f.to_string());
                    }
                }
            }
            None => out.push(switch.clone()),
        }
    }
    if !out.iter().any(|s| s.starts_with("ozone-platform")) {
        out.insert(0, "ozone-platform=headless".into());
    }
    if !features.is_empty() {
        out.push(format!("enable-features={}", features.join(",")));
    }
    out
}

/// Whether this is a Wayland session.
pub fn is_wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Starts CEF. Call this first thing in `main`, before any other threads or windows.
pub fn start(config: &Config) -> Result<Startup, String> {
    // Check the CEF headers we were built against match the loaded libcef.
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);

    let args = Args::new();
    let cmd = args.as_cmd_line().ok_or("couldn't read the command line")?;
    let is_browser = cmd.has_switch(Some(&CefString::from("type"))) != 1;

    let mut switches = config.extra_switches.clone();
    if config.dark {
        // Off-screen browsers don't look at the desktop's setting themselves.
        switches.push("force-dark-mode".into());
        STARTED_DARK.store(true, Ordering::SeqCst);
    }
    let mut app = renderer::app(switches, config.verbose);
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

/// Longest time between pumps, for work CEF doesn't announce (GLib's, for example).
const IDLE: Duration = Duration::from_millis(100);
/// Shortest time between pumps, so a busy page can't flood the app with them.
const BUSY: Duration = Duration::from_millis(4);

/// When CEF next wants to run, if it has said.
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
static WAKE: Notify = Notify::const_new();
/// A pump was asked for and hasn't run yet.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Asks for a pump after `delay`, replacing any earlier request. Any thread.
pub(crate) fn schedule(delay: Duration) {
    *NEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + delay.min(IDLE));
    WAKE.notify_one();
}

/// Yields each time the app should call [`pump`]: when CEF has work, and now and then
/// while idle. Needs a Tokio runtime. Use one at a time.
pub fn pump_requests() -> impl Stream<Item = ()> {
    stream::unfold(Instant::now(), |last| async move {
        loop {
            let waiting = ASKED.load(Ordering::SeqCst) && last.elapsed() < Duration::from_secs(1);
            let next = *NEXT.lock().unwrap_or_else(|e| e.into_inner());
            let due = if waiting { last + Duration::from_secs(1) } else { next.unwrap_or(last + IDLE).max(last + BUSY) };
            tokio::select! {
                () = tokio::time::sleep_until(due.into()) => break,
                () = WAKE.notified() => {}
            }
        }
        *NEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        ASKED.store(true, Ordering::SeqCst);
        Some(((), Instant::now()))
    })
}

/// Runs pending CEF work, on the main thread. Call it whenever [`pump_requests`] says,
/// or every few milliseconds.
pub fn pump() {
    // Cleared first: work CEF announces from here on needs another pump.
    if ASKED.swap(false, Ordering::SeqCst) {
        WAKE.notify_one();
    }
    cef::do_message_loop_work();
    // Chrome's own loop also runs GLib's default context; with an external pump nobody
    // does, so GLib callbacks inside Chromium never fire. WebRTC's screen-share portal
    // (xdg-desktop-portal over GDBus) waits on them, so without this a share starts but
    // the portal picker never opens and every frame fails.
    for _ in 0..16 {
        // SAFETY: called on the main thread with the default context; non-blocking.
        if unsafe { glib::g_main_context_iteration(std::ptr::null_mut(), 0) } == 0 {
            break;
        }
    }
    crate::clipboard::poll();
}

mod glib {
    #[link(name = "glib-2.0")]
    unsafe extern "C" {
        pub fn g_main_context_iteration(context: *mut std::ffi::c_void, may_block: i32) -> i32;
    }
}

/// Whether CEF has finished starting, so [`WebView`](crate::WebView)s can be created.
pub fn is_ready() -> bool {
    renderer::READY.load(std::sync::atomic::Ordering::SeqCst)
}

/// Closes CEF, after waiting for browsers that were dropped or closed to finish.
pub fn shutdown() {
    crate::clipboard::stop();
    let deadline = Instant::now() + Duration::from_secs(3);
    while crate::view::open_browsers() > 0 && Instant::now() < deadline {
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    let left = crate::view::open_browsers();
    if left > 0 {
        tracing::warn!("[cef] {left} browsers didn't close in time");
    }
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

#[cfg(test)]
mod tests {
    use super::default_switches;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn defaults_on_wayland() {
        assert_eq!(
            default_switches(&[], true),
            s(&["ozone-platform=headless", "enable-features=WebRTCPipeWireCapturer"])
        );
        assert_eq!(default_switches(&[], false), s(&["ozone-platform=headless"]));
    }

    #[test]
    fn user_features_are_merged_and_ozone_can_be_overridden() {
        assert_eq!(
            default_switches(&s(&["ozone-platform=x11", "enable-features=Foo,WebRTCPipeWireCapturer", "v=1"]), true),
            s(&["ozone-platform=x11", "v=1", "enable-features=WebRTCPipeWireCapturer,Foo"])
        );
    }
}
