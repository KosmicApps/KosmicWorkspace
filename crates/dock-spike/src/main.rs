//! Phase 0 spike: one libcosmic window showing web pages through off-screen CEF.
//!
//! Run with `just spike` (sets `CEF_PATH`/`LD_LIBRARY_PATH`). Extra Chromium switches
//! can be passed in `KOSMIC_WORKSPACE_CEF_FLAGS`, e.g. `KOSMIC_WORKSPACE_CEF_FLAGS="ozone-platform=x11"`.
//!
//! Debugging aids: `DOCK_SPIKE_DUMP=frame.ppm` saves the page's frame 5 s after start,
//! and `DOCK_SPIKE_EVAL='js'` runs a script in the page at that moment.
//! `DOCK_SPIKE_PROFILE=name` uses a separate profile (cookies, sign-ins).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::app::{Core, Settings};
use cosmic::iced::{self, Length, Subscription, mouse};
use cosmic::widget::{self, button, text, text_input};
use cosmic::{Application, Element, Task};
use dock_web::{InputEvent, Options, ShareKind, WebEvent, WebView, engine, widget::web_view};

const TEST_PAGE: &str = include_str!("test-page.html");
const LOG_LINES: usize = 6;

/// Run in the current page by the "Diagnose media" button; results are console lines
/// starting with `[dock-diag]`, which the spike logs.
const DIAGNOSE_JS: &str = r#"(async () => {
  const log = (m) => console.log('[dock-diag] ' + m);
  try {
    log('origin ' + location.origin + ' secure=' + isSecureContext + ' frames=' + window.frames.length);
    for (const name of ['camera', 'microphone']) {
      try { log('permission ' + name + '=' + (await navigator.permissions.query({ name })).state); }
      catch (e) { log('permission ' + name + ' query failed: ' + e); }
    }
    const devices = await navigator.mediaDevices.enumerateDevices();
    log('devices ' + devices.length + ': ' + devices.map((d) => d.kind + '[' + (d.label || 'no label') + ']' + (d.deviceId ? '' : '(no id)')).join(', '));
    const keys = Object.keys(localStorage).filter((k) => /device|camera|video|audio|mic/i.test(k));
    log('saved-device keys: ' + (keys.join(', ') || 'none'));
    for (const c of [{ video: true }, { audio: true }]) {
      try {
        const s = await navigator.mediaDevices.getUserMedia(c);
        log('getUserMedia ' + JSON.stringify(c) + ' OK: ' + s.getTracks().map((t) => t.kind + ':' + t.label + ':' + t.readyState).join(', '));
        s.getTracks().forEach((t) => t.stop());
      } catch (e) { log('getUserMedia ' + JSON.stringify(c) + ' FAILED: ' + e.name + ': ' + e.message); }
    }
  } catch (e) { log('diagnose failed: ' + e); }
})();"#;

/// Sites given camera, microphone and notifications up front (Phase 2 makes this a
/// per-app setting).
const TRUSTED_SITES: &[&str] =
    &["https://meet.google.com", "https://app.slack.com", "https://web.whatsapp.com", "https://mail.google.com"];

const PRESETS: &[(&str, &str)] = &[
    ("WhatsApp", "https://web.whatsapp.com"),
    ("Google sign-in", "https://accounts.google.com"),
    ("Gmail", "https://mail.google.com"),
    ("Meet", "https://meet.google.com"),
    ("Slack", "https://app.slack.com/client"),
];

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "dock_spike=info,dock_web=info".into()),
        )
        .init();

    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("dock-spike");
    let user_switches: Vec<String> = std::env::var("KOSMIC_WORKSPACE_CEF_FLAGS")
        .unwrap_or_default()
        .split_whitespace()
        .map(|s| s.trim_start_matches('-').to_string())
        .collect();
    let extra_switches = engine::default_switches(&user_switches, engine::is_wayland());
    tracing::info!("[spike] chromium switches: {}", extra_switches.join(" "));
    let config = engine::Config {
        dark: false,
        root_cache: root.clone(),
        extra_switches,
        verbose: std::env::var_os("KOSMIC_WORKSPACE_CEF_VERBOSE").is_some(),
    };
    match engine::start(&config) {
        Ok(engine::Startup::Helper(code)) => std::process::exit(code),
        Ok(engine::Startup::Browser) => {}
        Err(e) => {
            eprintln!("dock-spike: {e}");
            std::process::exit(1);
        }
    }

    let test_page = root.join("test-page.html");
    if let Err(e) = std::fs::write(&test_page, TEST_PAGE) {
        eprintln!("dock-spike: couldn't write {}: {e}", test_page.display());
    }
    let flags = Flags {
        start_url: std::env::args()
            .skip(1)
            .find(|a| !a.starts_with('-'))
            .unwrap_or_else(|| format!("file://{}", test_page.display())),
        test_url: format!("file://{}", test_page.display()),
        // Chrome requires profiles to be direct children of the root cache folder.
        // DOCK_SPIKE_PROFILE picks another one (automated runs use a signed-out one).
        profile: root.join(format!(
            "profile-{}",
            std::env::var("DOCK_SPIKE_PROFILE").unwrap_or_else(|_| "default".into())
        )),
    };

    let settings = Settings::default().size(iced::Size::new(1200.0, 860.0));
    let result = cosmic::app::run::<Spike>(settings, flags);

    // The window is gone and the browser asked to close; let CEF finish, then stop.
    for _ in 0..50 {
        engine::pump();
        std::thread::sleep(Duration::from_millis(10));
    }
    engine::shutdown();
    if let Err(e) = result {
        eprintln!("dock-spike: {e}");
        std::process::exit(1);
    }
}

struct Flags {
    start_url: String,
    test_url: String,
    profile: PathBuf,
}

#[derive(Debug, Clone)]
enum Message {
    Pump,
    Input(InputEvent),
    Url(String),
    Go,
    Open(String),
    Back,
    Forward,
    Reload,
    Zoom(f64),
    OsScale(f32),
    NotificationClicked(String),
    Diagnose,
    /// Answer to the page's screen-share request.
    Share(Option<ShareKind>),
    Nothing,
}

struct Spike {
    core: Core,
    flags: Flags,
    view: Option<WebView>,
    url: String,
    title: String,
    zoom: f64,
    os_scale: f32,
    log: VecDeque<String>,
    fps: f64,
    fps_since: Instant,
    fps_frames: u64,
    started: Instant,
    dumped: bool,
    scale_known: bool,
    uploads_seen: u64,
    sites_allowed: bool,
    /// Screen-share request waiting for the user to pick screen or window.
    share_request: Option<String>,
}

impl Spike {
    fn scale(&self) -> f32 {
        self.os_scale * self.core.scale_factor()
    }

    fn log(&mut self, line: String) {
        tracing::info!("{line}");
        self.log.push_back(line);
        while self.log.len() > LOG_LINES {
            self.log.pop_front();
        }
    }

    fn handle(&mut self, event: WebEvent) -> Task<cosmic::Action<Message>> {
        match event {
            WebEvent::Badge(_) | WebEvent::Icon { .. } | WebEvent::Download(_) => {}
            WebEvent::TitleChanged(t) => {
                self.log(format!("[title] {t}"));
                self.title = t.clone();
                return self.retitle(format!("{t} — Dock spike"));
            }
            WebEvent::AddressChanged(u) => {
                self.log(format!("[address] {u}"));
                self.url = u;
            }
            WebEvent::LoadingChanged(loading) => tracing::debug!("[loading] {loading}"),
            WebEvent::OpenRequested { url, user_gesture } => {
                self.log(format!("[popup] {url} (gesture: {user_gesture}) → loading in place"));
                if let Some(v) = &self.view {
                    v.load_url(&url);
                }
            }
            WebEvent::Notification { id, title, body, .. } => {
                self.log(format!("[notification] {title}: {body}"));
                return Task::perform(show_notification(id, title, body), |clicked| {
                    cosmic::Action::App(clicked.map_or(Message::Nothing, Message::NotificationClicked))
                });
            }
            WebEvent::Claimed(_) => {}
            WebEvent::PermissionGranted { origin, what } => self.log(format!("[permission] {origin}: {what}")),
            WebEvent::MediaAccess(used) => self.log(format!("[media] {used:?}")),
            WebEvent::ShareRequested { id } => {
                self.log("[share] page asked to share: choose screen or window".into());
                // A newer request replaces an unanswered one, which is cancelled.
                if let (Some(old), Some(v)) = (self.share_request.replace(id), &self.view) {
                    v.share_chosen(&old, None);
                }
            }
            WebEvent::Copied(data) => {
                self.log(format!("[clipboard] copied {data:?} to the system"));
                return iced::clipboard::write_data(data);
            }
            WebEvent::Console(line) => {
                let lower = line.to_lowercase();
                if line.contains("[dock-diag]") {
                    tracing::info!("{}", line.split_once("[dock-diag] ").map_or(line.as_str(), |(_, m)| m));
                } else if ["getusermedia", "notfounderror", "notreadableerror", "overconstrained", "notallowederror", "mediadevices", "camera", "microphone"]
                    .iter()
                    .any(|k| lower.contains(k))
                {
                    tracing::info!("[console] {line}");
                } else {
                    tracing::debug!("[console] {line}");
                }
            }
        }
        Task::none()
    }

    fn retitle(&mut self, title: String) -> Task<cosmic::Action<Message>> {
        match self.core.main_window_id() {
            Some(id) => cosmic::ApplicationExt::set_window_title(self, title, id),
            None => Task::none(),
        }
    }
}

/// Shows a desktop notification and waits for it to be clicked or closed.
async fn show_notification(id: String, title: String, body: String) -> Option<String> {
    let out = tokio::process::Command::new("notify-send")
        .args(["--app-name=Dock spike", "--action=default=Open", "--wait", "--", &title, &body])
        .output()
        .await
        .ok()?;
    (String::from_utf8_lossy(&out.stdout).trim() == "default").then_some(id)
}

impl Application for Spike {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;

    const APP_ID: &'static str = "com.kosmicapps.WorkspaceSpike";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Flags) -> (Self, Task<cosmic::Action<Message>>) {
        let task = match core.main_window_id() {
            Some(id) => iced::window::scale_factor(id).map(|f| cosmic::Action::App(Message::OsScale(f))),
            None => Task::none(),
        };
        let spike = Self {
            core,
            url: flags.start_url.clone(),
            flags,
            view: None,
            title: String::new(),
            zoom: 0.0,
            os_scale: 1.0,
            log: VecDeque::new(),
            fps: 0.0,
            fps_since: Instant::now(),
            fps_frames: 0,
            started: Instant::now(),
            dumped: false,
            scale_known: false,
            uploads_seen: 0,
            sites_allowed: false,
            share_request: None,
        };
        (spike, task)
    }

    fn update(&mut self, message: Message) -> Task<cosmic::Action<Message>> {
        match message {
            Message::Pump => {
                engine::pump();
                // Wait for the window's scale so the first frame is already sharp.
                if self.view.is_none() && self.scale_known && engine::is_ready() {
                    let scale = self.scale();
                    self.view = WebView::new(Options {
                        url: &self.flags.start_url,
                        profile: Some(&self.flags.profile),
                        size: (1024, 700),
                        scale,
                        hidden: false,
                        // Grants everything, to see what sites ask for.
                        allow_media: Rc::new(|_| true),
                        claim: Rc::new(|_| false),
                        popup: Rc::new(|_, _| false),
                        save_as: Rc::new(|_| std::path::PathBuf::new()),
                        icon: false,
                        dark: false,
                    });
                    let ok = self.view.is_some();
                    self.log(format!("[spike] browser requested: {ok} (scale {scale})"));
                    if !ok {
                        // Don't retry every tick.
                        self.scale_known = false;
                    }
                }
                let Some(view) = &self.view else { return Task::none() };
                if !self.sites_allowed && view.is_created() {
                    // DOCK_SPIKE_ALLOW="https://a https://b" replaces the list (empty: none).
                    let sites: Vec<String> = match std::env::var("DOCK_SPIKE_ALLOW") {
                        Ok(list) => list.split_whitespace().map(String::from).collect(),
                        Err(_) => TRUSTED_SITES.iter().map(|s| s.to_string()).collect(),
                    };
                    self.sites_allowed = sites.iter().all(|site| view.allow_site(site, true));
                    let ok = self.sites_allowed;
                    self.log(format!("[permission] camera/mic/notifications allowed for {} sites: {ok}", TRUSTED_SITES.len()));
                }
                let Some(view) = &self.view else { return Task::none() };
                // DOCK_SPIKE_DUMP=file.ppm saves the frame 5 s in, for checking rendering
                // without screenshots.
                if !self.dumped && self.fps_frames > 0 && self.started.elapsed() > Duration::from_secs(5) {
                    self.dumped = true;
                    // DOCK_SPIKE_EVAL runs a script in the page at the same moment.
                    if let Ok(js) = std::env::var("DOCK_SPIKE_EVAL") {
                        view.execute_js(&js);
                    }
                    if let (Some(path), Some((width, height, bgra))) =
                        (std::env::var_os("DOCK_SPIKE_DUMP"), view.snapshot())
                    {
                        let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
                        ppm.extend(bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]));
                        let _ = std::fs::write(path, ppm);
                    }
                }
                let painted = view.frames_painted();
                let elapsed = self.fps_since.elapsed();
                if elapsed >= Duration::from_secs(1) {
                    self.fps = (painted - self.fps_frames) as f64 / elapsed.as_secs_f64();
                    self.fps_frames = painted;
                    self.fps_since = Instant::now();
                    let uploaded = dock_web::frames_uploaded();
                    tracing::debug!(
                        "[fps] {:.1} painted, {:.1} shown",
                        self.fps,
                        (uploaded - self.uploads_seen) as f64 / elapsed.as_secs_f64()
                    );
                    self.uploads_seen = uploaded;
                }
                let events = view.take_events();
                return Task::batch(events.into_iter().map(|e| self.handle(e)).collect::<Vec<_>>());
            }
            Message::Input(event) => {
                if let Some(v) = &self.view {
                    v.input(event);
                }
            }
            Message::Url(url) => self.url = url,
            Message::Go => {
                let url = if self.url.contains("://") { self.url.clone() } else { format!("https://{}", self.url) };
                return self.update(Message::Open(url));
            }
            Message::Open(url) => {
                self.url = url.clone();
                if let Some(v) = &self.view {
                    v.load_url(&url);
                }
            }
            Message::Back => self.view.iter().for_each(WebView::go_back),
            Message::Forward => self.view.iter().for_each(WebView::go_forward),
            Message::Reload => self.view.iter().for_each(WebView::reload),
            Message::Zoom(delta) => {
                self.zoom = if delta == 0.0 { 0.0 } else { self.zoom + delta };
                if let Some(v) = &self.view {
                    v.set_zoom_level(self.zoom);
                }
            }
            Message::OsScale(f) => {
                self.os_scale = f;
                self.scale_known = true;
                let scale = self.scale();
                self.log(format!("[spike] scale {scale}"));
                if let Some(v) = &self.view {
                    v.set_scale(scale);
                }
            }
            Message::NotificationClicked(id) => {
                self.log(format!("[notification] clicked {id}"));
                if let Some(v) = &self.view {
                    v.notification_clicked(&id);
                }
                if let Some(win) = self.core.main_window_id() {
                    return iced::window::gain_focus(win);
                }
            }
            Message::Share(kind) => {
                if let Some(id) = self.share_request.take() {
                    self.log(format!("[share] chose {kind:?}"));
                    if let Some(v) = &self.view {
                        v.share_chosen(&id, kind);
                    }
                }
            }
            Message::Diagnose => {
                self.log("[diag] running media checks in the page; see the terminal".into());
                if let Some(v) = &self.view {
                    v.execute_js(DIAGNOSE_JS);
                }
            }
            Message::Nothing => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            // Drives CEF. 8 ms ≈ 120 Hz, so 60 fps pages aren't held back by the pump.
            iced::time::every(Duration::from_millis(8)).map(|_| Message::Pump),
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(iced::window::Event::Rescaled(f)) => Some(Message::OsScale(f)),
                _ => None,
            }),
        ])
    }

    fn view(&self) -> Element<'_, Message> {
        let mut toolbar = widget::row::with_capacity(16)
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .push(button::standard("←").on_press(Message::Back))
            .push(button::standard("→").on_press(Message::Forward))
            .push(button::standard("⟳").on_press(Message::Reload))
            .push(
                text_input::text_input("URL", &self.url)
                    .on_input(Message::Url)
                    .on_submit(|_| Message::Go)
                    .width(Length::Fill),
            )
            .push(button::standard("Tests").on_press(Message::Open(self.flags.test_url.clone())));
        for (name, url) in PRESETS {
            toolbar = toolbar.push(button::standard(*name).on_press(Message::Open((*url).to_string())));
        }
        toolbar = toolbar
            .push(button::standard("Diagnose media").on_press(Message::Diagnose))
            .push(button::standard("−").on_press(Message::Zoom(-0.5)))
            .push(button::standard("0").on_press(Message::Zoom(0.0)))
            .push(button::standard("+").on_press(Message::Zoom(0.5)));

        let (cursor, caret) = self
            .view
            .as_ref()
            .map_or((mouse::Interaction::Idle, None), |v| (v.cursor(), v.ime_caret()));
        let page = web_view(self.view.as_ref().map(WebView::surface), cursor, caret, Message::Input);

        let status = format!("{:.0} fps painted · scale {} · {}", self.fps, self.scale(), self.title);
        let mut log = widget::column::with_capacity(LOG_LINES + 1).push(text::body(status));
        for line in &self.log {
            log = log.push(text::caption(line.as_str()));
        }

        widget::column::with_capacity(4)
            .spacing(8)
            .padding(8)
            .push(toolbar)
            .push_maybe(self.share_request.as_ref().map(|_| {
                widget::row::with_capacity(4)
                    .spacing(8)
                    .align_y(iced::Alignment::Center)
                    .push(text::heading("Share your screen:"))
                    .push(button::suggested("Entire screen").on_press(Message::Share(Some(ShareKind::Screen))))
                    .push(button::suggested("A window").on_press(Message::Share(Some(ShareKind::Window))))
                    .push(button::standard("Cancel").on_press(Message::Share(None)))
            }))
            .push(widget::container(page).width(Length::Fill).height(Length::Fill))
            .push(log)
            .into()
    }
}
