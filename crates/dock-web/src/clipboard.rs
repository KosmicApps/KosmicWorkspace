//! Clipboard bridge between web pages and the desktop.
//!
//! With headless Ozone, Chromium keeps a private clipboard that all its browsers
//! share. A hidden helper page, owned by Dock, copies between that and the system
//! clipboard, so pages keep Chromium's own copy and paste (and real paste events):
//!
//! - Paste: the widget reads the system clipboard and sends [`InputEvent::Paste`].
//!   The view holds its input, the helper loads the data, then the key goes to the
//!   page. If loading fails the key is dropped, so stale content is never pasted.
//! - Copy: the helper hears Chromium's `clipboardchange`, sends back the contents and
//!   the last used view reports [`WebEvent::Copied`].
//!
//! The helper lives at an address only its own browser can reach (see [`respond`]),
//! in its own in-memory profile, so web apps can't use or see any of this.
//!
//! [`InputEvent::Paste`]: crate::InputEvent::Paste

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cosmic::iced::advanced::Clipboard;
use cosmic::iced::advanced::clipboard::Kind;
use cosmic::iced::clipboard::mime::AsMimeTypes;

use crate::input::{KeyInput, flags};
use crate::view::{Shared, SharedRef, WebEvent, WebView};

pub(crate) const HELPER_ORIGIN: &str = "https://dock-clipboard.invalid";
const HELPER_PAGE: &str = include_str!("shims/clipboard_helper.html");

/// Largest single item (text, HTML or image) carried across.
pub const MAX_BYTES: usize = 20 * 1024 * 1024;
/// A copy only reaches the system clipboard this soon after a click or key press, like
/// Chrome's own user-activation rule.
const GESTURE: Duration = Duration::from_secs(5);
/// How long after Ctrl+C a page may take to copy before Ctrl+V trusts the system
/// clipboard again.
const COPYING: Duration = Duration::from_millis(300);
const TEXT_TIMEOUT: Duration = Duration::from_secs(2);
const IMAGE_TIMEOUT: Duration = Duration::from_secs(8);

const TEXT_MIMES: &[&str] = &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const HTML_MIME: &str = "text/html";
const PNG_MIME: &str = "image/png";
/// In order of preference. The helper turns the others into PNG.
const IMAGE_MIMES: &[&str] = &[PNG_MIME, "image/webp", "image/jpeg", "image/bmp", "image/gif"];

#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub mime: String,
    pub bytes: Arc<Vec<u8>>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} B", self.mime, self.bytes.len())
    }
}

/// What is on a clipboard, in the formats Dock carries across.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ClipboardData {
    pub text: Option<String>,
    pub html: Option<String>,
    pub image: Option<Image>,
}

/// Sizes only: clipboards hold passwords, and events get logged.
impl fmt::Debug for ClipboardData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(t) = &self.text {
            parts.push(format!("text {} B", t.len()));
        }
        if let Some(h) = &self.html {
            parts.push(format!("html {} B", h.len()));
        }
        if let Some(i) = &self.image {
            parts.push(format!("{i:?}"));
        }
        write!(f, "[{}]", if parts.is_empty() { "nothing usable".into() } else { parts.join(", ") })
    }
}

impl ClipboardData {
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.html.is_none() && self.image.is_none()
    }

    /// Reads the system clipboard. Blocks until the app that owns it answers.
    pub fn read(clipboard: &dyn Clipboard) -> Self {
        let started = Instant::now();
        let data = Self::read_with(|mimes| {
            clipboard.read_data(Kind::Standard, mimes.iter().map(|m| m.to_string()).collect())
        });
        let took = started.elapsed();
        if took > Duration::from_millis(50) {
            tracing::info!("[clipboard] reading {data:?} from the system took {} ms", took.as_millis());
        }
        data
    }

    /// `read` returns the first of the given formats that is offered.
    fn read_with(read: impl Fn(&[&str]) -> Option<(Vec<u8>, String)>) -> Self {
        let get = |mimes: &[&str]| {
            read(mimes).filter(|(bytes, mime)| !bytes.is_empty() && fits(mime, bytes.len()))
        };
        Self {
            text: get(TEXT_MIMES).map(|(b, _)| decode(&b)),
            html: get(&[HTML_MIME]).map(|(b, _)| decode(&b)),
            image: get(IMAGE_MIMES).map(|(b, mime)| Image { mime, bytes: Arc::new(b) }),
        }
    }

    /// The kinds present, as the helper names them.
    fn kinds(&self) -> Vec<&'static str> {
        [("text", self.text.is_some()), ("html", self.html.is_some()), ("image", self.image.is_some())]
            .into_iter()
            .filter_map(|(kind, present)| present.then_some(kind))
            .collect()
    }

    fn get(&self, kind: &str) -> Option<(&str, &[u8])> {
        match kind {
            "text" => self.text.as_ref().map(|t| ("text/plain", t.as_bytes())),
            "html" => self.html.as_ref().map(|h| (HTML_MIME, h.as_bytes())),
            "image" => self.image.as_ref().map(|i| (i.mime.as_str(), i.bytes.as_slice())),
            _ => None,
        }
    }

    fn set(&mut self, kind: &str, bytes: Vec<u8>) {
        if bytes.is_empty() || !fits(kind, bytes.len()) {
            return;
        }
        match kind {
            "text" => self.text = Some(decode(&bytes)),
            "html" => self.html = Some(decode(&bytes)),
            "image" => self.image = Some(Image { mime: PNG_MIME.into(), bytes: Arc::new(bytes) }),
            _ => {}
        }
    }
}

fn fits(what: &str, len: usize) -> bool {
    if len > MAX_BYTES {
        tracing::warn!("[clipboard] skipped {what}: {} MB is over the {} MB limit", len >> 20, MAX_BYTES >> 20);
    }
    len <= MAX_BYTES
}

/// UTF-8, or UTF-16 with a byte-order mark (some apps' HTML). Drops trailing NULs.
fn decode(bytes: &[u8]) -> String {
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.trim_end_matches('\0').to_string()
}

impl AsMimeTypes for ClipboardData {
    fn available(&self) -> Cow<'static, [String]> {
        let mut out: Vec<String> = Vec::new();
        if self.text.is_some() {
            out.extend(TEXT_MIMES.iter().map(|m| m.to_string()));
        }
        if self.html.is_some() {
            out.push(HTML_MIME.into());
        }
        if let Some(i) = &self.image {
            out.push(i.mime.clone());
        }
        Cow::Owned(out)
    }

    fn as_bytes(&self, mime: &str) -> Option<Cow<'static, [u8]>> {
        let bytes = match mime {
            m if TEXT_MIMES.contains(&m) => self.text.as_ref()?.as_bytes().to_vec(),
            HTML_MIME => self.html.as_ref()?.as_bytes().to_vec(),
            m => self.image.as_ref().filter(|i| i.mime == m)?.bytes.to_vec(),
        };
        Some(Cow::Owned(bytes))
    }
}

/// Ctrl+V, Ctrl+Shift+V or Shift+Insert being pressed.
pub(crate) fn is_paste(key: &KeyInput) -> bool {
    let mods = key.modifiers & (flags::CONTROL | flags::SHIFT | flags::ALT | flags::COMMAND);
    key.pressed
        && match key.windows_key_code {
            0x56 => mods & !flags::SHIFT == flags::CONTROL,
            0x2D => mods == flags::SHIFT,
            _ => false,
        }
}

/// Ctrl+C, Ctrl+X, Ctrl+Insert or Shift+Delete being pressed.
fn is_copy(key: &KeyInput) -> bool {
    let mods = key.modifiers & (flags::CONTROL | flags::SHIFT | flags::ALT | flags::COMMAND);
    key.pressed
        && match key.windows_key_code {
            0x43 | 0x58 | 0x2D => mods == flags::CONTROL,
            0x2E => mods == flags::SHIFT,
            _ => false,
        }
}

/// Requests between the helper page and the bridge. CEF answers them on its IO thread.
#[derive(Default)]
pub(crate) struct Mail {
    /// What the current load job offers the helper.
    outgoing: Option<(u64, ClipboardData)>,
    /// What the current read job has sent back so far.
    incoming: Option<(u64, ClipboardData)>,
    /// Finished job and its error, if any.
    done: Vec<(u64, Option<String>)>,
    /// A page changed Chromium's clipboard.
    changed: bool,
    /// The helper page has (re)loaded.
    ready: bool,
}

pub(crate) type MailRef = Arc<Mutex<Mail>>;

/// Answers a request from the helper browser: (status, MIME type, body).
pub(crate) fn respond(mail: &MailRef, url: &str, body: Vec<u8>) -> (i32, String, Vec<u8>) {
    let ok = || (200, "text/plain".to_string(), Vec::new());
    let missing = (404, "text/plain".to_string(), Vec::new());
    let Some(path) = url.strip_prefix(HELPER_ORIGIN) else { return missing };
    let Ok(mut mail) = mail.lock() else { return missing };
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let id = parts.get(1).and_then(|id| id.parse::<u64>().ok());
    match (parts[0], id, parts.get(2)) {
        ("", ..) => return (200, "text/html".into(), HELPER_PAGE.as_bytes().to_vec()),
        ("ready", ..) => mail.ready = true,
        ("changed", ..) => mail.changed = true,
        ("in", Some(id), Some(kind)) => {
            return match &mail.outgoing {
                Some((job, data)) if *job == id => {
                    data.get(kind).map_or(missing, |(mime, bytes)| (200, mime.to_string(), bytes.to_vec()))
                }
                _ => missing,
            };
        }
        ("out", Some(id), Some(kind)) => match &mut mail.incoming {
            Some((job, data)) if *job == id => data.set(kind, body),
            _ => return missing,
        },
        ("done", Some(id), _) => {
            let error = (!body.is_empty()).then(|| String::from_utf8_lossy(&body).into_owned());
            mail.done.push((id, error));
        }
        _ => return missing,
    }
    ok()
}

enum Work {
    /// Put this on Chromium's clipboard, then let the view carry on.
    Load(ClipboardData, Weak<RefCell<Shared>>),
    /// Send Chromium's clipboard to the system.
    Read,
}

struct Job {
    id: u64,
    work: Work,
    deadline: Instant,
    started: bool,
}

struct Bridge {
    helper: WebView,
    mail: MailRef,
    allowed: bool,
    ready: bool,
    next_id: u64,
    job: Option<Job>,
    /// Loads waiting for the current job.
    waiting: std::collections::VecDeque<Work>,
    /// What both clipboards last held. Pasting it again needs no load, which keeps
    /// formats only Chromium knows (Slack's and Google Docs' own, for example).
    synced: Option<ClipboardData>,
    /// Last click or key press, and in which view.
    gesture: Option<(Instant, Weak<RefCell<Shared>>)>,
    copy_key: Option<Instant>,
}

thread_local! {
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
}

/// Starts the helper browser, once.
pub(crate) fn start() {
    if BRIDGE.with_borrow(Option::is_some) {
        return;
    }
    let mail = MailRef::default();
    let Some(helper) = WebView::clipboard_helper(&format!("{HELPER_ORIGIN}/"), mail.clone()) else {
        tracing::warn!("[clipboard] couldn't start the helper; copy and paste stay inside Dock");
        return;
    };
    BRIDGE.set(Some(Bridge {
        helper,
        mail,
        allowed: false,
        ready: false,
        next_id: 1,
        job: None,
        waiting: Default::default(),
        synced: None,
        gesture: None,
        copy_key: None,
    }));
}

/// Closes the helper browser. `pump` runs CEF until it has gone.
pub(crate) fn stop(pump: impl Fn()) {
    let Some(bridge) = BRIDGE.take() else { return };
    bridge.helper.close();
    let deadline = Instant::now() + Duration::from_secs(2);
    while bridge.helper.is_created() && Instant::now() < deadline {
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Notes a click or key press, which allows the page to copy for a moment.
pub(crate) fn gesture(view: &SharedRef, key: Option<&KeyInput>) {
    BRIDGE.with_borrow_mut(|b| {
        let Some(b) = b else { return };
        let now = Instant::now();
        b.gesture = Some((now, Rc::downgrade(view)));
        if key.is_some_and(is_copy) {
            b.copy_key = Some(now);
        }
    });
}

pub(crate) enum Paste {
    /// Chromium's clipboard is already right: send the key now.
    Now,
    /// Hold input until [`crate::view::release`] is called.
    Wait,
    Drop,
}

pub(crate) fn paste(view: &SharedRef, data: ClipboardData) -> Paste {
    BRIDGE.with_borrow_mut(|b| {
        let Some(b) = b else { return Paste::Now };
        // Just copied here and still on its way out: Chromium has the newer content.
        let copying = b.copy_key.is_some_and(|t| t.elapsed() < COPYING)
            || matches!(&b.job, Some(Job { work: Work::Read, .. }))
            || b.mail.lock().is_ok_and(|m| m.changed);
        if copying || b.synced.as_ref() == Some(&data) {
            return Paste::Now;
        }
        if data.is_empty() {
            tracing::info!("[clipboard] nothing to paste: no text or image on the system clipboard");
            return Paste::Drop;
        }
        b.waiting.push_back(Work::Load(data, Rc::downgrade(view)));
        Paste::Wait
    })
}

/// Moves jobs along. Called after each CEF pump.
pub(crate) fn poll() {
    // Views are released after the borrow ends: they may start another paste.
    let finished = BRIDGE.with_borrow_mut(|b| b.as_mut().and_then(Bridge::poll));
    if let Some((view, ok)) = finished
        && let Some(view) = view.upgrade()
    {
        crate::view::release(&view, ok);
    }
}

impl Bridge {
    fn poll(&mut self) -> Option<(Weak<RefCell<Shared>>, bool)> {
        self.helper.take_events();
        if !self.allowed && self.helper.is_created() {
            self.allowed = self.helper.allow_clipboard(HELPER_ORIGIN);
            // The async clipboard API needs a focused page. Each off-screen browser has
            // its own focus, so this doesn't take it from the visible one.
            self.helper.input(crate::InputEvent::Focus(true));
        }
        let (done, changed) = {
            let mut mail = self.mail.lock().ok()?;
            if std::mem::take(&mut mail.ready) {
                self.ready = true;
            }
            let idle = self.job.is_none() && self.ready;
            (std::mem::take(&mut mail.done), idle && std::mem::take(&mut mail.changed))
        };

        let mut finished = None;
        if let Some(job) = &self.job {
            let result = done.into_iter().find(|(id, _)| *id == job.id).map(|(_, error)| error);
            let result = result.or_else(|| (Instant::now() > job.deadline).then(|| Some("timed out".into())));
            if let Some(error) = result {
                finished = self.finish(error);
            }
        }

        if self.job.is_none() {
            // Copies first: a paste queued after one should see it.
            let work = if changed && self.gesture.as_ref().is_some_and(|(t, _)| t.elapsed() < GESTURE) {
                Some(Work::Read)
            } else {
                if changed {
                    tracing::info!("[clipboard] ignored a copy made without a recent click or key press");
                }
                self.waiting.pop_front()
            };
            if let Some(work) = work {
                let timeout = match &work {
                    Work::Load(data, _) if data.image.is_none() => TEXT_TIMEOUT,
                    _ => IMAGE_TIMEOUT,
                };
                self.job = Some(Job { id: self.next_id, work, deadline: Instant::now() + timeout, started: false });
                self.next_id += 1;
            }
        }
        self.start_job();
        finished
    }

    fn start_job(&mut self) {
        let (true, Some(job)) = (self.ready, &mut self.job) else { return };
        if std::mem::replace(&mut job.started, true) {
            return;
        }
        let Ok(mut mail) = self.mail.lock() else { return };
        let id = job.id;
        let js = match &job.work {
            Work::Load(data, _) => {
                mail.outgoing = Some((id, data.clone()));
                let kinds: Vec<String> = data.kinds().iter().map(|k| format!("'{k}'")).collect();
                format!("dockLoad({id}, [{}])", kinds.join(","))
            }
            Work::Read => {
                mail.incoming = Some((id, ClipboardData::default()));
                format!("dockRead({id})")
            }
        };
        drop(mail);
        self.helper.execute_js(&js);
    }

    fn finish(&mut self, error: Option<String>) -> Option<(Weak<RefCell<Shared>>, bool)> {
        let job = self.job.take()?;
        let read = {
            let mut mail = self.mail.lock().ok()?;
            mail.outgoing = None;
            mail.incoming.take()
        };
        if let Some(error) = &error {
            let what = if matches!(job.work, Work::Read) { "copy" } else { "paste" };
            tracing::warn!("[clipboard] {what} failed: {error}");
            if job.started && error == "timed out" {
                // The helper may be stuck or have crashed.
                self.ready = false;
                self.helper.reload();
            }
        }
        match job.work {
            Work::Load(data, view) => {
                // A failed load may still have changed Chromium's clipboard.
                self.synced = error.is_none().then_some(data);
                Some((view, error.is_none()))
            }
            Work::Read => {
                let data = read.map(|(_, data)| data).filter(|d| error.is_none() && !d.is_empty())?;
                if self.synced.as_ref() != Some(&data)
                    && let Some(view) = self.gesture.as_ref().and_then(|(_, v)| v.upgrade())
                {
                    view.borrow_mut().events.push(WebEvent::Copied(data.clone()));
                    self.synced = Some(data);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: i32, modifiers: u32) -> KeyInput {
        KeyInput { pressed: true, windows_key_code: code, native_key_code: 0, text: None, modifiers }
    }

    fn offer(formats: &[(&str, &[u8])]) -> ClipboardData {
        ClipboardData::read_with(|mimes| {
            mimes.iter().find_map(|m| formats.iter().find(|(f, _)| f == m).map(|(f, b)| (b.to_vec(), f.to_string())))
        })
    }

    #[test]
    fn prefers_utf8_text_and_png() {
        let d = offer(&[
            ("text/plain", b"plain"),
            ("text/plain;charset=utf-8", "é".as_bytes()),
            ("image/jpeg", b"jpeg"),
            ("image/png", b"png"),
        ]);
        assert_eq!(d.text.as_deref(), Some("é"));
        assert_eq!(d.image.unwrap().mime, "image/png");
        assert_eq!(d.html, None);
    }

    #[test]
    fn other_images_are_kept_for_conversion_and_files_are_not_text() {
        assert_eq!(offer(&[("image/bmp", b"BM")]).image.unwrap().mime, "image/bmp");
        assert!(offer(&[("text/uri-list", b"file:///a")]).is_empty());
    }

    #[test]
    fn too_big_items_are_skipped_but_the_rest_is_kept() {
        let big = vec![0; MAX_BYTES + 1];
        let d = offer(&[("text/plain", b"caption"), ("image/png", &big)]);
        assert_eq!(d.text.as_deref(), Some("caption"));
        assert_eq!(d.image, None);
    }

    #[test]
    fn decodes_utf16_html_and_trailing_nul() {
        assert_eq!(decode(&[0xFF, 0xFE, b'<', 0, b'b', 0]), "<b");
        assert_eq!(decode(b"abc\0"), "abc");
    }

    #[test]
    fn offers_what_it_holds() {
        let d = offer(&[("text/plain", b"a"), ("text/html", b"<b>a</b>"), ("image/png", b"png")]);
        assert_eq!(d.available().len(), 5);
        assert_eq!(d.as_bytes("UTF8_STRING").as_deref(), Some(&b"a"[..]));
        assert_eq!(d.as_bytes("text/html").as_deref(), Some(&b"<b>a</b>"[..]));
        assert_eq!(d.as_bytes("image/png").as_deref(), Some(&b"png"[..]));
        assert_eq!(d.as_bytes("image/jpeg"), None);
    }

    #[test]
    fn debug_never_shows_contents() {
        assert_eq!(format!("{:?}", offer(&[("text/plain", b"hunter2")])), "[text 7 B]");
    }

    #[test]
    fn paste_and_copy_keys() {
        let (c, s, a) = (flags::CONTROL, flags::SHIFT, flags::ALT);
        assert!(is_paste(&key(0x56, c)) && is_paste(&key(0x56, c | s)) && is_paste(&key(0x2D, s)));
        assert!(!is_paste(&key(0x56, 0)) && !is_paste(&key(0x56, c | a)) && !is_paste(&key(0x43, c)));
        assert!(is_copy(&key(0x43, c)) && is_copy(&key(0x58, c)) && is_copy(&key(0x2D, c)));
        assert!(!is_copy(&key(0x56, c)) && !is_copy(&KeyInput { pressed: false, ..key(0x43, c) }));
    }

    #[test]
    fn helper_only_gets_the_current_job() {
        let mail = MailRef::default();
        mail.lock().unwrap().outgoing = Some((7, offer(&[("text/plain", b"hi")])));
        let get = |path: &str| respond(&mail, &format!("{HELPER_ORIGIN}{path}"), Vec::new());
        assert_eq!(get("/in/7/text"), (200, "text/plain".into(), b"hi".to_vec()));
        assert_eq!(get("/in/6/text").0, 404);
        assert_eq!(get("/in/7/image").0, 404);
        assert_eq!(respond(&mail, "https://example.com/in/7/text", Vec::new()).0, 404);
    }
}
