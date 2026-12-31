//! One off-screen browser and the state its CEF callbacks fill in.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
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
    /// The page was going to another address, which [`Options::claim`] took. It stays
    /// where it is; the app decides what happens.
    Claimed(Navigation),
    /// The page showed a notification. Pass `id` to [`WebView::notification_clicked`]
    /// when the user clicks it.
    Notification { id: String, title: String, body: String, icon: String, tag: String },
    /// A permission was asked for and granted. `what` describes it.
    PermissionGranted { origin: String, what: String },
    /// The page started or stopped using the camera, microphone or screen.
    MediaAccess(MediaUse),
    Console(String),
    /// The page asked to share the screen. Ask the user what to share and answer
    /// with [`WebView::share_chosen`]; the page waits until then.
    ShareRequested { id: String },
    /// The user copied something in the page. Put it on the system clipboard, e.g.
    /// with `cosmic::iced::clipboard::write_data`.
    Copied(ClipboardData),
    /// The page set the badge an installed web app would show: a number, `dot`, or empty
    /// for none. A new page starts by clearing it.
    Badge(String),
    /// A picture for the site, as PNG, and its width. A page can have several.
    Icon { png: Vec<u8>, width: u32 },
    Download(Download),
}

/// News of a file being downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// Unique among one view's downloads.
    pub id: u32,
    pub path: PathBuf,
    pub state: DownloadState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Running,
    Done,
    Cancelled,
    Failed,
}

/// A page being replaced by another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigation {
    /// The page's address now, and the one it's going to.
    pub from: String,
    pub to: String,
    /// Whether the user's click or key press caused it.
    pub clicked: bool,
}

/// What a page is using now. Muting usually keeps the microphone in use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaUse {
    pub camera: bool,
    pub mic: bool,
    pub screen: bool,
}

impl MediaUse {
    pub fn any(self) -> bool {
        self.camera || self.mic || self.screen
    }
}

/// What a page is doing that shouldn't be cut short, besides what [`MediaUse`] says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Busy {
    pub sound: bool,
    /// A call, even with the microphone and camera off.
    pub call: bool,
}

/// How a page is asked to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// If it has unsaved changes, the user is asked, as when leaving it.
    Asking,
    /// If it has unsaved changes it stays, and nobody is asked.
    Quietly,
}

/// Where [`MediaUse`] comes from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MediaSources {
    /// From Chromium, which counts a shared screen as video.
    pub video: bool,
    pub mic: bool,
    /// From the page's own tracks (`media_use.js`).
    pub page_camera: bool,
    pub page_screen: bool,
}

impl MediaSources {
    /// Chromium has the last word on whether anything is on. The page is only believed
    /// when it says the video is a screen and nothing else.
    fn in_use(self) -> MediaUse {
        MediaUse {
            camera: self.video && (self.page_camera || !self.page_screen),
            mic: self.mic,
            screen: self.video && self.page_screen,
        }
    }
}

/// A dialog the page is waiting on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDialog {
    pub kind: DialogKind,
    /// The page that asked, e.g. `https://example.com/`. Empty for `Leave`.
    pub origin: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    /// `prompt()`, with its suggested answer.
    Prompt(String),
    /// The page may lose changes if it's left.
    Leave { reload: bool },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FindResult {
    /// The highlighted match, from 1 (0 if none).
    pub current: u32,
    pub total: u32,
}

/// How to open a [`WebView`].
pub struct Options<'a> {
    pub url: &'a str,
    /// Folder for cookies and storage, directly inside the engine's root cache (Chrome
    /// rejects deeper ones). Views with the same folder share sign-ins; `None` keeps
    /// everything in memory.
    pub profile: Option<&'a Path>,
    /// Logical pixels.
    pub size: (u32, u32),
    pub scale: f32,
    /// Start in the background, without painting.
    pub hidden: bool,
    /// Whether a page (given its origin) may use the camera, microphone and screen.
    pub allow_media: Rc<dyn Fn(&str) -> bool>,
    /// Whether the app handles a navigation itself; see [`WebEvent::Claimed`]. Asked about
    /// links to pages, not redirects or forms, and about any address that isn't a web page.
    pub claim: Claim,
    /// Whether a small window the page opens, given its address and whether the user's click
    /// caused it, is shown. The app gets it from [`WebView::take_popup`]. Otherwise it's a
    /// [`WebEvent::OpenRequested`].
    pub popup: PopupRule,
    /// Where to save a file, given the name the website suggested.
    pub save_as: SaveAs,
    /// Send [`WebEvent::Icon`].
    pub icon: bool,
    /// Whether pages that follow the system should be dark.
    pub dark: bool,
}

impl<'a> Options<'a> {
    /// A page that may do nothing special and keeps nothing.
    pub fn new(url: &'a str) -> Self {
        Self {
            url,
            profile: None,
            size: (400, 300),
            scale: 1.0,
            hidden: false,
            allow_media: Rc::new(|_| false),
            claim: Rc::new(|_| false),
            popup: Rc::new(|_, _| false),
            save_as: Rc::new(|_| PathBuf::new()),
            icon: false,
            dark: false,
        }
    }
}

pub type Claim = Rc<dyn Fn(&Navigation) -> bool>;
pub type PopupRule = Rc<dyn Fn(&str, bool) -> bool>;
pub type SaveAs = Rc<dyn Fn(&str) -> PathBuf>;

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
    pub hidden: bool,
    pub focused: bool,
    pub dark: bool,
    /// The first page, if it has to wait for the browser to be set up.
    pub first: Option<String>,
    pub setting_up: Option<Registration>,
    pub allow_media: Rc<dyn Fn(&str) -> bool>,
    pub claim: Claim,
    pub popup_rule: PopupRule,
    pub save_as: SaveAs,
    pub icon: bool,
    /// Files being downloaded, by CEF's id.
    pub downloads: HashMap<u32, PathBuf>,
    /// A window the page opened, until the app takes it.
    pub popup: Option<WebView>,
    /// The state of the latest window the page opened.
    pub popup_state: Option<SharedRef>,
    /// The browser is gone, e.g. because the page closed its window.
    pub closed: bool,
    pub media: MediaSources,
    /// The frames that are busy, by CEF's id. Some may be gone.
    pub busy: HashMap<String, Busy>,
    /// Asked to close, and hasn't yet.
    pub closing: Option<Close>,
    pub dialog: Option<(PageDialog, JsdialogCallback)>,
    pub find: Option<FindResult>,
    /// A search that hasn't selected its first match yet, and its direction.
    pub find_first: Option<(String, bool)>,
    /// Asked to close before the browser existed.
    pub close_when_created: bool,
    /// Input waiting for a paste to load; the first entry is the paste key.
    pub held: Option<VecDeque<InputEvent>>,
}

impl Shared {
    /// Applies `change` and reports what's in use if that made a difference.
    pub fn media_changed(&mut self, change: impl FnOnce(&mut MediaSources)) {
        let before = self.media.in_use();
        change(&mut self.media);
        let now = self.media.in_use();
        if now != before {
            self.events.push(WebEvent::MediaAccess(now));
        }
    }
}

pub(crate) type SharedRef = Rc<RefCell<Shared>>;

thread_local! {
    /// Browsers asked for and not closed yet.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn open_browsers() -> usize {
    OPEN.get()
}

pub(crate) fn browser_opened() {
    OPEN.set(OPEN.get() + 1);
}

pub(crate) fn browser_closed() {
    OPEN.set(OPEN.get().saturating_sub(1));
}

pub struct WebView {
    shared: SharedRef,
    surface: Surface,
}

impl WebView {
    /// Starts creating a browser showing `url`. It appears a moment later; until then
    /// navigation and most input are ignored.
    pub fn new(options: Options) -> Option<Self> {
        crate::clipboard::start();
        Self::create(options, None)
    }

    /// The clipboard bridge's hidden browser, in its own in-memory profile.
    pub(crate) fn clipboard_helper(url: &str, mail: MailRef) -> Option<Self> {
        let options = Options { size: (16, 16), ..Options::new(url) };
        Self::create(options, Some(mail))
    }

    fn create(options: Options, helper: Option<MailRef>) -> Option<Self> {
        let Options { url, profile, size: (width, height), scale, hidden, allow_media, claim, popup, save_as, icon, dark } = options;
        let late = dark != crate::engine::started_dark();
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
            hidden,
            focused: false,
            dark,
            first: late.then(|| url.to_string()),
            setting_up: None,
            allow_media,
            claim,
            popup_rule: popup,
            save_as,
            icon,
            downloads: HashMap::new(),
            popup: None,
            popup_state: None,
            closed: false,
            media: MediaSources::default(),
            busy: HashMap::new(),
            closing: None,
            dialog: None,
            find: None,
            find_first: None,
            close_when_created: false,
            held: None,
        }));

        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            ..Default::default()
        };
        let settings = browser_settings(if helper.is_some() { 1 } else { 60 });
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
            Some(&CefString::from(if late { "about:blank" } else { url })),
            Some(&settings),
            None,
            context.as_mut(),
        );
        if started == 1 {
            browser_opened();
        }
        let surface = Surface::new(shared.borrow().frame.clone());
        (started == 1).then_some(Self { shared, surface })
    }

    /// The view for a window that the page of `opener` is opening. CEF makes its browser.
    pub(crate) fn popup_of(opener: &SharedRef, size: (u32, u32)) -> Self {
        let shared = {
            let s = opener.borrow();
            Shared {
                width: size.0,
                height: size.1,
                scale: s.scale,
                frame: SharedFrame::default(),
                popup_rect: None,
                cursor: Interaction::Idle,
                ime_caret: None,
                events: Vec::new(),
                frames_painted: 0,
                browser: None,
                hidden: false,
                focused: false,
                dark: s.dark,
                first: None,
                setting_up: None,
                allow_media: s.allow_media.clone(),
                // It may go wherever the sign-in leads.
                claim: Rc::new(|_| false),
                popup_rule: Rc::new(|_, _| false),
                save_as: s.save_as.clone(),
                icon: false,
                downloads: HashMap::new(),
                popup: None,
                popup_state: None,
                closed: false,
                media: MediaSources::default(),
                busy: HashMap::new(),
                closing: None,
                dialog: None,
                find: None,
                find_first: None,
                close_when_created: false,
                held: None,
            }
        };
        let shared = Rc::new(RefCell::new(shared));
        let surface = Surface::new(shared.borrow().frame.clone());
        Self { shared, surface }
    }

    pub(crate) fn shared(&self) -> SharedRef {
        self.shared.clone()
    }

    /// A small window the page opened since last asked, such as a sign-in. Show it over the
    /// page until it [`is_closed`](Self::is_closed); dropping it closes it.
    pub fn take_popup(&self) -> Option<WebView> {
        self.shared.borrow_mut().popup.take()
    }

    /// Whether the browser has gone, e.g. as the page closed its own window.
    pub fn is_closed(&self) -> bool {
        self.shared.borrow().closed
    }

    /// Logical pixels.
    pub fn size(&self) -> (u32, u32) {
        let s = self.shared.borrow();
        (s.width, s.height)
    }

    /// The address of the page now, empty until there is one.
    pub fn address(&self) -> String {
        let frame = self.browser().and_then(|b| b.main_frame());
        frame.map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default()
    }

    fn browser(&self) -> Option<Browser> {
        self.shared.borrow().browser.clone()
    }

    fn host(&self) -> Option<BrowserHost> {
        host(&self.shared)
    }

    /// Records notification permission, and with `media` camera and microphone too, as
    /// allowed for `origin` (e.g. `https://meet.google.com`), so the page's permission
    /// checks say "granted". Sites like Meet otherwise wait for Chrome's own permission bubble,
    /// which an embedded browser never shows. Without `media`, forgets
    /// that those two were allowed. Call once [`is_created`](Self::is_created).
    pub fn allow_site(&self, origin: &str, media: bool) -> bool {
        let Some(context) = self.host().and_then(|h| h.request_context()) else { return false };
        let url = CefString::from(origin);
        let media = if media { ContentSettingValues::ALLOW } else { ContentSettingValues::DEFAULT };
        for (kind, value) in [
            (ContentSettingTypes::NOTIFICATIONS, ContentSettingValues::ALLOW),
            (ContentSettingTypes::MEDIASTREAM_CAMERA, media),
            (ContentSettingTypes::MEDIASTREAM_MIC, media),
        ] {
            context.set_content_setting(Some(&url), Some(&url), kind, value);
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

    /// Tells pages that follow the system whether it's dark, at once.
    pub fn set_dark(&self, dark: bool) {
        self.shared.borrow_mut().dark = dark;
        if let Some(host) = self.host() {
            emulate(&host, dark);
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

    /// Stops painting while the view is in the background. The page keeps running.
    pub fn set_hidden(&self, hidden: bool) {
        let changed = std::mem::replace(&mut self.shared.borrow_mut().hidden, hidden) != hidden;
        if changed && let Some(host) = self.host() {
            host.was_hidden(hidden as _);
            if !hidden {
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }

    /// The dialog the page is waiting on, if any. Answer with
    /// [`answer_dialog`](Self::answer_dialog).
    pub fn dialog(&self) -> Option<PageDialog> {
        self.shared.borrow().dialog.as_ref().map(|(dialog, _)| dialog.clone())
    }

    pub fn has_dialog(&self) -> bool {
        self.shared.borrow().dialog.is_some()
    }

    /// `text` is the answer to a `prompt()`.
    pub fn answer_dialog(&self, ok: bool, text: Option<&str>) {
        let dialog = {
            let mut s = self.shared.borrow_mut();
            let dialog = s.dialog.take();
            if !ok && matches!(&dialog, Some((d, _)) if matches!(d.kind, DialogKind::Leave { .. })) {
                s.closing = None;
            }
            dialog
        };
        if let Some((_, callback)) = dialog {
            callback.cont(ok as _, text.map(CefString::from).as_ref());
        }
    }

    /// Highlights `text` in the page. `again` moves on from the current match of the
    /// same text. Results arrive in [`find_result`](Self::find_result).
    pub fn find(&self, text: &str, forward: bool, again: bool) {
        if text.is_empty() {
            self.stop_find();
        } else if let Some(host) = self.host() {
            self.shared.borrow_mut().find_first = (!again).then(|| (text.to_string(), forward));
            host.find(Some(&CefString::from(text)), forward as _, 0, again as _);
        }
    }

    pub fn stop_find(&self) {
        {
            let mut s = self.shared.borrow_mut();
            s.find = None;
            s.find_first = None;
        }
        if let Some(host) = self.host() {
            host.stop_finding(1);
        }
    }

    pub fn find_result(&self) -> Option<FindResult> {
        self.shared.borrow().find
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

    /// What its page is doing, embedded ones included.
    pub fn busy(&self) -> Busy {
        let frames = self.shared.borrow().busy.clone();
        let Some(browser) = self.browser().filter(|_| !frames.is_empty()) else { return Busy::default() };
        let mut all = Busy::default();
        for (id, busy) in frames {
            // A frame that was taken out doesn't say it stopped.
            if browser.frame_by_identifier(Some(&CefString::from(id.as_str()))).is_some() {
                all = Busy { sound: all.sound || busy.sound, call: all.call || busy.call };
            } else {
                self.shared.borrow_mut().busy.remove(&id);
            }
        }
        all
    }

    pub fn is_downloading(&self) -> bool {
        !self.shared.borrow().downloads.is_empty()
    }

    /// Closes the page unless it has unsaved changes. It [`is_closing`](Self::is_closing) until
    /// it [`is_closed`](Self::is_closed), or stays. Dropping the view closes it regardless.
    pub fn ask_to_close(&self, how: Close) {
        if let Some(host) = self.host() {
            self.shared.borrow_mut().closing = Some(how);
            host.close_browser(0);
        }
    }

    pub fn is_closing(&self) -> bool {
        self.shared.borrow().closing.is_some()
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

pub(crate) fn browser_settings(frame_rate: i32) -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: frame_rate,
        // Opaque white until the page paints, rather than transparent.
        background_color: 0xFFFF_FFFF,
        ..Default::default()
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
            let size = (width.max(1), height.max(1));
            if size == (s.width, s.height) {
                return;
            }
            (s.width, s.height) = size;
        }
        if let Some(host) = host(shared) {
            host.was_resized();
        }
        return;
    }
    if let InputEvent::Focus(focused) = event {
        shared.borrow_mut().focused = focused;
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

/// Overrides what the engine was started with. The browser keeps to it on every page.
pub(crate) fn emulate(host: &BrowserHost, dark: bool) {
    let media = r#"{"features":[{"name":"prefers-color-scheme","value":"VALUE"}]}"#;
    let params = media.replace("VALUE", if dark { "dark" } else { "light" });
    let mut params = cef::parse_json(Some(&CefString::from(params.as_str())), Default::default()).and_then(|v| v.dictionary());
    host.execute_dev_tools_method(0, Some(&CefString::from("Emulation.setEmulatedMedia")), params.as_mut());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubt_means_the_camera() {
        let used = |video, page_camera, page_screen| {
            let m = MediaSources { video, mic: false, page_camera, page_screen }.in_use();
            (m.camera, m.screen)
        };
        assert_eq!(used(true, false, false), (true, false));
        assert_eq!(used(true, true, false), (true, false));
        assert_eq!(used(true, false, true), (false, true));
        assert_eq!(used(true, true, true), (true, true));
        assert_eq!(used(false, true, true), (false, false));
    }
}
