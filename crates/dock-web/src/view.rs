//! One off-screen browser and the state its CEF callbacks fill in.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use cef::*;
use cosmic::iced::{Rectangle, mouse::Interaction, widget::image};

use crate::handlers;
use crate::input::{InputEvent, KeyInput, MouseButton};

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
}

/// Pixels of a painted element, RGBA, in physical pixels.
pub(crate) struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// State shared between a [`WebView`] and its CEF handlers.
pub(crate) struct Shared {
    /// View size in logical pixels.
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub view: Option<Pixels>,
    /// Popup widget (e.g. an open `<select>`), in logical pixels within the view.
    pub popup_rect: Option<cef::Rect>,
    pub popup: Option<Pixels>,
    pub dirty: bool,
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
}

pub(crate) type SharedRef = Rc<RefCell<Shared>>;

pub struct WebView {
    shared: SharedRef,
}

impl WebView {
    /// Starts creating a browser showing `url`. It appears a moment later; until then
    /// input and navigation are ignored. `profile` is the folder for this browser's
    /// cookies and storage, directly inside the engine's root cache (Chrome rejects
    /// deeper ones); `None` means in-memory only.
    pub fn new(url: &str, profile: Option<&Path>, width: u32, height: u32, scale: f32) -> Option<Self> {
        let shared = Rc::new(RefCell::new(Shared {
            width: width.max(1),
            height: height.max(1),
            scale,
            view: None,
            popup_rect: None,
            popup: None,
            dirty: false,
            cursor: Interaction::Idle,
            ime_caret: None,
            events: Vec::new(),
            frames_painted: 0,
            browser: None,
            close_when_created: false,
        }));

        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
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
        let mut client = handlers::client(shared.clone());
        let started = browser_host_create_browser(
            Some(&window_info),
            Some(&mut client),
            Some(&CefString::from(url)),
            Some(&settings),
            None,
            context.as_mut(),
        );
        (started == 1).then_some(Self { shared })
    }

    fn browser(&self) -> Option<Browser> {
        self.shared.borrow().browser.clone()
    }

    fn host(&self) -> Option<BrowserHost> {
        self.browser()?.host()
    }

    /// Whether the browser exists yet.
    pub fn is_created(&self) -> bool {
        self.shared.borrow().browser.is_some()
    }

    /// A new frame to draw, if the page painted since the last call.
    pub fn take_frame(&self) -> Option<image::Handle> {
        let mut s = self.shared.borrow_mut();
        if !s.dirty {
            return None;
        }
        s.dirty = false;
        let view = s.view.as_ref()?;
        let mut rgba = view.rgba.clone();
        if let (Some(rect), Some(popup)) = (s.popup_rect.clone(), s.popup.as_ref()) {
            blit(&mut rgba, view.width, view.height, popup, rect, s.scale);
        }
        Some(image::Handle::from_rgba(view.width, view.height, rgba))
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

    pub fn close(&self) {
        match self.host() {
            Some(host) => host.close_browser(1),
            None => self.shared.borrow_mut().close_when_created = true,
        }
    }

    pub fn input(&self, event: InputEvent) {
        if let InputEvent::Resized { width, height } = event {
            {
                let mut s = self.shared.borrow_mut();
                s.width = width.max(1);
                s.height = height.max(1);
            }
            if let Some(host) = self.host() {
                host.was_resized();
            }
            return;
        }
        let Some(host) = self.host() else { return };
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

/// Copies `popup` onto `view` at `rect` (logical pixels).
fn blit(view: &mut [u8], vw: u32, vh: u32, popup: &Pixels, rect: cef::Rect, scale: f32) {
    let x0 = (rect.x as f32 * scale).round() as i64;
    let y0 = (rect.y as f32 * scale).round() as i64;
    for row in 0..popup.height as i64 {
        let y = y0 + row;
        if y < 0 || y >= vh as i64 {
            continue;
        }
        let start = x0.max(0);
        let end = (x0 + popup.width as i64).min(vw as i64);
        if start >= end {
            continue;
        }
        let src = ((row * popup.width as i64 + (start - x0)) * 4) as usize;
        let dst = ((y * vw as i64 + start) * 4) as usize;
        let len = ((end - start) * 4) as usize;
        view[dst..dst + len].copy_from_slice(&popup.rgba[src..src + len]);
    }
}
