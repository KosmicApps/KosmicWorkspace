//! One off-screen browser and the state its CEF callbacks fill in.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;

use cef::*;
use cosmic::iced::{Rectangle, mouse::Interaction};

use crate::clipboard::{self, ClipboardData, MailRef, Paste};
use crate::handlers;
use crate::input::{InputEvent, KeyInput, MouseButton};
use crate::surface::{SharedFrame, Surface};

/// Something a page did that the app may want to act on.
#[derive(Debug, Clone)]
pub enum WebEvent {
    TitleChanged(String),
    AddressChanged(String),
    LoadingChanged(bool),
    /// The page asked to open a new window (`window.open`, `target=_blank`). It was
    /// not opened; the app decides where the URL goes.
    OpenRequested { url: String, user_gesture: bool },
    /// The page showed a notification. Pass `id` to [`WebView::notification_clicked`]
    /// when the user clicks it.
    Notification { id: String, title: String, body: String, icon: String, tag: String },
    /// A permission was asked for and granted. `what` describes it.
    PermissionGranted { origin: String, what: String },
    /// Camera/microphone access started or stopped.
    MediaAccess { video: bool, audio: bool },
    Console(String),
    /// The page asked to share the screen. Ask the user what to share and answer
    /// with [`WebView::share_chosen`]; the page waits until then.
    ShareRequested { id: String },
    /// The user copied something in the page. Put it on the system clipboard, e.g.
    /// with `cosmic::iced::clipboard::write_data`.
    Copied(ClipboardData),
}

/// What the user chose to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareKind {
    Screen,
    Window,
}

/// State shared between a [`WebView`] and its CEF handlers.
pub(crate) struct Shared {
    /// View size in logical pixels.
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// Latest painted frame, read by the GPU when the widget draws.
    pub frame: SharedFrame,
    /// Popup widget (e.g. an open `<select>`), in logical pixels within the view.
    pub popup_rect: Option<cef::Rect>,
    pub cursor: Interaction,
    /// Caret bounds of an IME composition, logical pixels.
    pub ime_caret: Option<Rectangle>,
    pub events: Vec<WebEvent>,
    pub frames_painted: u64,
    /// Set by `on_after_created`: browsers are created asynchronously, because a new
    /// profile's request context loads in the background.
    pub browser: Option<Browser>,
    /// Asked to close before the browser existed.
    pub close_when_created: bool,
    /// Input waiting for a paste to load; the first entry is the paste key.
    pub held: Option<VecDeque<InputEvent>>,
}

pub(crate) type SharedRef = Rc<RefCell<Shared>>;

pub struct WebView {
    shared: SharedRef,
    surface: Surface,
}

impl WebView {
    /// Starts creating a browser showing `url`. It appears a moment later; until then
    /// input and navigation are ignored. `profile` is the folder for this browser's
    /// cookies and storage, directly inside the engine's root cache (Chrome rejects
    /// deeper ones); `None` means in-memory only.
    pub fn new(url: &str, profile: Option<&Path>, width: u32, height: u32, scale: f32) -> Option<Self> {
        crate::clipboard::start();
        Self::create(url, profile, width, height, scale, None)
    }

    /// The clipboard bridge's hidden browser, in its own in-memory profile.
    pub(crate) fn clipboard_helper(url: &str, mail: MailRef) -> Option<Self> {
        Self::create(url, None, 16, 16, 1.0, Some(mail))
    }

    fn create(
        url: &str,
        profile: Option<&Path>,
        width: u32,
        height: u32,
        scale: f32,
        helper: Option<MailRef>,
    ) -> Option<Self> {
        let shared = Rc::new(RefCell::new(Shared {
            width: width.max(1),
            height: height.max(1),
            scale,
            frame: SharedFrame::default(),
            popup_rect: None,
            cursor: Interaction::Idle,
            ime_caret: None,
            events: Vec::new(),
            frames_painted: 0,
            browser: None,
            close_when_created: false,
            held: None,
        }));

        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: if helper.is_some() { 1 } else { 60 },
            // Opaque white until the page paints, rather than transparent.
            background_color: 0xFFFF_FFFF,
            ..Default::default()
        };
        if let Some(dir) = profile {
            // CEF refuses to create a profile whose folder doesn't exist.
            let _ = std::fs::create_dir_all(dir);
        }
        let context_settings = RequestContextSettings {
            cache_path: profile.map(crate::engine::path).unwrap_or_default(),
            persist_session_cookies: 1,
            ..Default::default()
        };
        let mut context = request_context_create_context(Some(&context_settings), None);
        let mut client = handlers::client(shared.clone(), helper);
        let started = browser_host_create_browser(
            Some(&window_info),
            Some(&mut client),
            Some(&CefString::from(url)),
            Some(&settings),
            None,
            context.as_mut(),
        );
        let surface = Surface::new(shared.borrow().frame.clone());
        (started == 1).then_some(Self { shared, surface })
    }

    fn browser(&self) -> Option<Browser> {
        self.shared.borrow().browser.clone()
    }

    fn host(&self) -> Option<BrowserHost> {
        host(&self.shared)
    }

    /// Records camera, microphone and notification permission as allowed for
    /// `origin` (e.g. `https://meet.google.com`), so the page's permission checks say
    /// "granted". Sites like Meet otherwise wait for Chrome's own permission bubble,
    /// which an embedded browser never shows. Call once [`is_created`](Self::is_created).
    pub fn allow_site(&self, origin: &str) -> bool {
        let Some(context) = self.host().and_then(|h| h.request_context()) else { return false };
        let url = CefString::from(origin);
        for kind in [
            ContentSettingTypes::MEDIASTREAM_CAMERA,
            ContentSettingTypes::MEDIASTREAM_MIC,
            ContentSettingTypes::NOTIFICATIONS,
        ] {
            context.set_content_setting(Some(&url), Some(&url), kind, ContentSettingValues::ALLOW);
        }
        true
    }

    /// Lets `origin` read and write Chromium's clipboard without a click or prompt.
    pub(crate) fn allow_clipboard(&self, origin: &str) -> bool {
        let Some(context) = self.host().and_then(|h| h.request_context()) else { return false };
        let url = CefString::from(origin);
        let kind = ContentSettingTypes::CLIPBOARD_READ_WRITE;
        context.set_content_setting(Some(&url), Some(&url), kind, ContentSettingValues::ALLOW);
        true
    }

    /// Whether the browser exists yet.
    pub fn is_created(&self) -> bool {
        self.shared.borrow().browser.is_some()
    }

    /// What [`widget::web_view`](crate::widget::web_view) draws.
    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    /// Bumped each time the page paints; the app should redraw when it changes.
    pub fn frame_generation(&self) -> u64 {
        self.shared.borrow().frame.lock().map_or(0, |f| f.generation())
    }

    /// The current frame as (width, height, BGRA pixels), for debugging.
    pub fn snapshot(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.shared.borrow().frame.lock().ok()?.snapshot()
    }

    pub fn take_events(&self) -> Vec<WebEvent> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }

    pub fn cursor(&self) -> Interaction {
        self.shared.borrow().cursor
    }

    pub fn ime_caret(&self) -> Option<Rectangle> {
        self.shared.borrow().ime_caret
    }

    pub fn frames_painted(&self) -> u64 {
        self.shared.borrow().frames_painted
    }

    pub fn set_scale(&self, scale: f32) {
        let changed = {
            let mut s = self.shared.borrow_mut();
            let changed = (s.scale - scale).abs() > f32::EPSILON;
            s.scale = scale;
            changed
        };
        if changed && let Some(host) = self.host() {
            host.notify_screen_info_changed();
            host.was_resized();
            host.invalidate(PaintElementType::VIEW);
        }
    }

    pub fn load_url(&self, url: &str) {
        if let Some(frame) = self.browser().and_then(|b| b.main_frame()) {
            frame.load_url(Some(&CefString::from(url)));
        }
    }

    pub fn reload(&self) {
        if let Some(b) = self.browser() {
            b.reload();
        }
    }

    pub fn go_back(&self) {
        if let Some(b) = self.browser() {
            b.go_back();
        }
    }

    pub fn go_forward(&self) {
        if let Some(b) = self.browser() {
            b.go_forward();
        }
    }

    pub fn set_zoom_level(&self, level: f64) {
        if let Some(host) = self.host() {
            host.set_zoom_level(level);
        }
    }

    pub fn execute_js(&self, code: &str) {
        if let Some(frame) = self.browser().and_then(|b| b.main_frame()) {
            frame.execute_java_script(Some(&CefString::from(code)), Some(&CefString::from("dock://app")), 1);
        }
    }

    /// Fires the `click` event on the page's notification `id`.
    pub fn notification_clicked(&self, id: &str) {
        // `id` came from the page as a number; only digits go back into script.
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            self.execute_js(&format!("window.__dockNotificationClick && window.__dockNotificationClick({id})"));
        }
    }

    /// Answers a [`WebEvent::ShareRequested`]: `None` means cancelled. COSMIC's
    /// picker then asks which screen or window.
    pub fn share_chosen(&self, id: &str, kind: Option<ShareKind>) {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return;
        }
        let kind = match kind {
            Some(ShareKind::Screen) => "screen",
            Some(ShareKind::Window) => "window",
            None => "",
        };
        self.execute_js(&format!("window.__dockShareChosen && window.__dockShareChosen({id}, '{kind}')"));
    }

    pub fn close(&self) {
        match self.host() {
            Some(host) => host.close_browser(1),
            None => self.shared.borrow_mut().close_when_created = true,
        }
    }

    pub fn input(&self, event: InputEvent) {
        dispatch(&self.shared, event);
    }
}

fn host(shared: &SharedRef) -> Option<BrowserHost> {
    let browser = shared.borrow().browser.clone();
    browser?.host()
}

fn dispatch(shared: &SharedRef, event: InputEvent) {
    if let InputEvent::Resized { width, height } = event {
        {
            let mut s = shared.borrow_mut();
            s.width = width.max(1);
            s.height = height.max(1);
        }
        if let Some(host) = host(shared) {
            host.was_resized();
        }
        return;
    }
    // Keep the order: Enter typed right after Ctrl+V must wait for the paste.
    if let Some(held) = &mut shared.borrow_mut().held {
        held.push_back(event);
        return;
    }
    let Some(host) = host(shared) else { return };
    match &event {
        InputEvent::Key(key) if key.pressed => clipboard::gesture(shared, Some(key)),
        InputEvent::MouseButton { .. } => clipboard::gesture(shared, None),
        _ => {}
    }
    match event {
        InputEvent::Resized { .. } => unreachable!("handled above"),
        InputEvent::Focus(focused) => host.set_focus(focused as _),
        InputEvent::MouseMove { x, y, modifiers } => {
            host.send_mouse_move_event(Some(&MouseEvent { x, y, modifiers }), 0);
        }
        InputEvent::MouseLeave { modifiers } => {
            host.send_mouse_move_event(Some(&MouseEvent { x: -1, y: -1, modifiers }), 1);
        }
        InputEvent::MouseButton { button, pressed, x, y, click_count, modifiers } => {
            let kind = match button {
                MouseButton::Left => MouseButtonType::LEFT,
                MouseButton::Middle => MouseButtonType::MIDDLE,
                MouseButton::Right => MouseButtonType::RIGHT,
                MouseButton::Back => MouseButtonType::BACK,
                MouseButton::Forward => MouseButtonType::FORWARD,
            };
            host.send_mouse_click_event(Some(&MouseEvent { x, y, modifiers }), kind, (!pressed) as _, click_count);
        }
        InputEvent::Wheel { dx, dy, x, y, modifiers } => {
            host.send_mouse_wheel_event(Some(&MouseEvent { x, y, modifiers }), dx, dy);
        }
        InputEvent::Key(key) => send_key(&host, &key),
        InputEvent::Paste { key, data } => match clipboard::paste(shared, data) {
            Paste::Now => send_key(&host, &key),
            Paste::Wait => shared.borrow_mut().held = Some(VecDeque::from([InputEvent::Key(key)])),
            Paste::Drop => {}
        },
        InputEvent::ImePreedit { text, cursor } => {
            if text.is_empty() {
                host.ime_cancel_composition();
                return;
            }
            // CEF wants UTF-16 offsets; iced gives byte offsets.
            let utf16 = |byte: usize| text[..byte.min(text.len())].encode_utf16().count() as u32;
            let selection = cursor.map(|r| cef::Range { from: utf16(r.start), to: utf16(r.end) });
            host.ime_set_composition(Some(&CefString::from(text.as_str())), None, None, selection.as_ref());
        }
        InputEvent::ImeCommit(text) => {
            host.ime_commit_text(Some(&CefString::from(text.as_str())), None, 0);
        }
    }
}

/// Ends the hold started by a paste: sends the paste key if its content loaded (`ok`),
/// then everything typed meanwhile, which may include another paste.
pub(crate) fn release(shared: &SharedRef, ok: bool) {
    let Some(mut held) = shared.borrow_mut().held.take() else { return };
    let key = held.pop_front();
    if ok && let Some(key) = key {
        dispatch(shared, key);
    }
    for event in held {
        dispatch(shared, event);
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.close();
    }
}

fn send_key(host: &BrowserHost, key: &KeyInput) {
    let mut event = KeyEvent {
        size: std::mem::size_of::<sys::cef_key_event_t>(),
        type_: if key.pressed { KeyEventType::RAWKEYDOWN } else { KeyEventType::KEYUP },
        modifiers: key.modifiers,
        windows_key_code: key.windows_key_code,
        native_key_code: key.native_key_code,
        ..Default::default()
    };
    host.send_key_event(Some(&event));
    if let Some(text) = &key.text {
        event.type_ = KeyEventType::CHAR;
        for unit in text.encode_utf16() {
            event.character = unit;
            event.unmodified_character = unit;
            event.windows_key_code = unit as i32;
            host.send_key_event(Some(&event));
        }
    }
}
