//! The window: which app is in front, and what its pages ask for.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::app::{Core, CosmicFlags};
use cosmic::dbus_activation::{self, Details};
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{self, Subscription, event, window};
use cosmic::widget::{self, image, text_input};
use cosmic::{Application, ApplicationExt, Element};
use dock_core::apps::{self, App};
use dock_core::links::{self, Route};
use dock_core::shortcuts::{self, Action, Mods};
use dock_core::sleep::{self, Doing, Idle};
use dock_core::unread::{self, Unread};
use dock_web::{Close, DialogKind, Download, DownloadState, InputEvent, MediaUse, Navigation, Options, ShareKind, WebEvent, WebView, engine};

use crate::downloads::{self, Saving};
use crate::icons;
use crate::instance;
use crate::settings::{self, Page};
use crate::slack_links;
use crate::store::{self, Store};

/// How long a passing notice stays up.
const NOTICE: Duration = Duration::from_secs(8);
const SAVE_DELAY: Duration = Duration::from_secs(1);
/// How often to look for apps to put to sleep.
const SLEEP_CHECK: Duration = Duration::from_secs(1);
/// How long a page that's put to sleep by hand has to answer. One that hangs is closed then.
const CLOSE_PATIENCE: Duration = Duration::from_secs(5);

type Task = cosmic::Task<cosmic::Action<Message>>;

pub struct Flags {
    pub root: PathBuf,
    pub store: Store,
    pub link: Option<String>,
}

impl CosmicFlags for Flags {
    type SubCommand = String;
    type Args = Vec<String>;
}

#[derive(Debug, Clone)]
pub enum Message {
    /// CEF has work to do.
    Pump,
    Input(InputEvent),
    /// For the window a page opened.
    PopupInput(InputEvent),
    PopupClose,
    /// The app at this position in `slots`.
    Activate(usize),
    /// Bring the app at this place back to its first page.
    GoHome(usize),
    /// Close the page of the app at this place until it's used again.
    Sleep(usize),
    /// The profile at this position in the settings.
    Profile(usize),
    ToggleSettings,
    Settings(settings::Change),
    /// The desktop entry that opens `slack://` links.
    SlackLinks(Option<String>),
    Shortcut(Action),
    Escape,
    /// Enter, when no text field took it.
    Enter,
    WindowFocus(bool),
    OsScale(f32),
    Find(String),
    FindNext { forward: bool },
    FindClose,
    /// What's typed into a page's `prompt()`.
    Answer(String),
    DialogDone(bool),
    Share(Option<ShareKind>),
    NotificationClicked { app: String, id: String },
    /// Show this downloaded file in the file manager.
    ShowFile(PathBuf),
    DismissNotice,
    /// The notice with this number has been up long enough.
    NoticeOver(u32),
    Nothing,
    #[cfg(feature = "script")]
    Script(crate::script::Step),
}

/// The window's name, shown with the active app's.
const TITLE: &str = "KosmicWorkspace";

/// One app. Those of every profile are there, but the sidebar shows the current profile's.
pub struct Slot {
    pub app: App,
    /// Id of its profile.
    pub profile: String,
    pub view: Option<WebView>,
    /// Load as soon as possible.
    wanted: bool,
    /// Where to start, if not the app's own page.
    link: Option<String>,
    /// First-time set-up of the browser is done.
    ready: bool,
    /// The camera, microphone and screen, as the page uses them now.
    pub media: MediaUse,
    /// A screen-share request waiting for an answer.
    pub share: Option<String>,
    /// A small window its page opened, such as a sign-in.
    pub popup: Option<WebView>,
    /// What the page and its window use, which `media` puts together.
    page_media: MediaUse,
    popup_media: MediaUse,
    address: String,
    /// What's unread, by the page's title and by the badge it set.
    title: Unread,
    badge: Unread,
    /// The website's own icon, and how wide the one from this page is.
    pub icon: Option<image::Handle>,
    icon_width: u32,
    /// Put to sleep, and not used since.
    pub asleep: bool,
    /// Going to sleep, once its page agrees, since this moment.
    closing: Option<(Close, Instant)>,
    idle: Idle,
}

impl Slot {
    pub fn new(app: App, profile: String) -> Self {
        Self {
            app,
            profile,
            view: None,
            wanted: false,
            link: None,
            ready: false,
            media: MediaUse::default(),
            share: None,
            popup: None,
            page_media: MediaUse::default(),
            popup_media: MediaUse::default(),
            address: String::new(),
            title: Unread::None,
            badge: Unread::None,
            icon: None,
            icon_width: 0,
            asleep: false,
            closing: None,
            idle: Idle::new(Instant::now()),
        }
    }

    fn views(&self) -> impl Iterator<Item = &WebView> {
        [&self.view, &self.popup].into_iter().flatten()
    }

    /// In a call, as far as we can tell, even with the microphone and camera off.
    fn in_call(&self) -> bool {
        self.media.any() || self.views().any(|v| v.busy().call)
    }

    /// Whether it can be put to sleep by hand.
    pub fn can_sleep(&self) -> bool {
        self.view.is_some() && !self.is_asking() && !self.in_call() && !self.views().any(WebView::is_downloading)
    }

    /// Whether it's doing something that keeps it from going to sleep by itself.
    fn is_busy(&self) -> bool {
        self.popup.is_some() || !self.can_sleep() || self.views().any(|v| v.busy().sound)
    }

    /// Whether "Go to home page" would work. During a call it would hang up.
    pub fn can_go_home(&self) -> bool {
        !self.media.any() && !self.is_asking()
    }

    /// What to show on its icon.
    pub fn unread(&self) -> Unread {
        match (self.app.unread, self.badge.any()) {
            (false, _) => Unread::None,
            (true, true) => self.badge,
            (true, false) => self.title,
        }
    }

    /// The page to talk to: its window if there is one, or else the page itself.
    pub fn front(&self) -> Option<&WebView> {
        self.popup.as_ref().or(self.view.as_ref())
    }

    fn media_changed(&mut self) {
        let (a, b) = (self.page_media, self.popup_media);
        self.media = MediaUse { camera: a.camera || b.camera, mic: a.mic || b.mic, screen: a.screen || b.screen };
    }

    /// Lets the page use the camera, microphone and screen, or not, as the app is set.
    fn allow(&self) {
        for origin in self.app.origins() {
            if let Some(view) = &self.view {
                view.allow_site(&origin, self.app.media);
            }
        }
    }

    fn start_sleep(&mut self, how: Close) {
        if let Some(view) = &self.view {
            view.ask_to_close(how);
            self.closing = Some((how, Instant::now()));
        }
    }

    /// Lets go of its page. What only the page knew goes too.
    fn fall_asleep(&mut self) {
        (self.view, self.popup, self.share, self.closing) = (None, None, None, None);
        (self.page_media, self.popup_media) = (MediaUse::default(), MediaUse::default());
        self.media_changed();
        (self.title, self.badge) = (Unread::None, Unread::None);
        self.link = sleep::wake_on(&self.app, &self.address);
        (self.wanted, self.ready, self.asleep) = (false, false, true);
    }

    /// Waiting for the user to answer something.
    pub fn is_asking(&self) -> bool {
        self.share.is_some() || self.front().is_some_and(WebView::has_dialog)
    }
}

pub struct Dock {
    core: Core,
    root: PathBuf,
    pub store: Store,
    pub slots: Vec<Slot>,
    /// Position in `slots`. `None` in a profile with no apps.
    pub active: Option<usize>,
    /// The settings page, while it's open in place of the web page.
    pub settings: Option<Page>,
    /// Every app and its profile, for the pages' permission checks.
    allowed: Rc<RefCell<Vec<(String, App)>>>,
    pub saving: Rc<RefCell<Saving>>,
    /// Whether the desktop is dark, as pages were last told.
    dark: bool,
    /// Whether keys go to the page rather than the app's own fields.
    page_focused: bool,
    window_focused: bool,
    os_scale: Option<f32>,
    page_size: Option<(u32, u32)>,
    window_size: Option<(f32, f32)>,
    /// The find bar's text while it's open.
    pub find: Option<String>,
    pub find_id: widget::Id,
    pub answer: String,
    pub answer_id: widget::Id,
    /// The active app was asking something at the last pump.
    was_asking: bool,
    pub notice: Option<String>,
    notices: u32,
    changed: Option<Instant>,
    /// The profiles have changes to save.
    profiles_changed: bool,
    sleep_checked: Instant,
}

impl Dock {
    pub fn current(&self) -> Option<&Slot> {
        self.active.and_then(|i| self.slots.get(i))
    }

    fn view(&self) -> Option<&WebView> {
        self.current()?.view.as_ref()
    }

    /// The page in front is waiting for an answer.
    fn is_asking(&self) -> bool {
        self.settings.is_none() && self.current().is_some_and(Slot::is_asking)
    }

    pub fn page_has_keyboard(&self) -> bool {
        self.page_focused && self.settings.is_none() && !self.is_asking()
    }

    /// The apps of the profile in front, with their positions in `slots`.
    pub fn sidebar(&self) -> impl Iterator<Item = (usize, &Slot)> {
        self.slots.iter().enumerate().filter(|(_, s)| s.profile == self.store.state.profile)
    }

    /// An app's name, with its profile's if that isn't the one in front.
    pub fn full_name(&self, slot: &Slot) -> String {
        match self.store.profile(&slot.profile) {
            Some(p) if p.id != self.store.state.profile => format!("{} · {}", slot.app.name, p.name),
            _ => slot.app.name.clone(),
        }
    }

    fn scale(&self) -> f32 {
        self.os_scale.unwrap_or(1.0) * self.core.scale_factor()
    }

    pub fn is_maximized(&self) -> bool {
        self.core.window.is_maximized
    }

    /// Tells the active page, or the window it opened, whether it has the keyboard.
    fn sync_focus(&self) {
        let Some(slot) = self.current() else { return };
        let focused = self.window_focused && self.page_has_keyboard();
        if let (Some(v), true) = (&slot.view, slot.popup.is_some()) {
            v.input(InputEvent::Focus(false));
        }
        if let Some(v) = slot.front() {
            v.input(InputEvent::Focus(focused));
        }
    }

    /// The profiles other than the one in front with something unread, by name.
    pub fn unread_elsewhere(&self) -> Vec<&str> {
        let unread = |id: &str| self.slots.iter().any(|s| s.profile == id && s.unread().any());
        let others = self.store.profiles.iter().filter(|p| p.id != self.store.state.profile);
        others.filter(|p| unread(&p.id)).map(|p| p.name.as_str()).collect()
    }

    fn pump(&mut self) -> Task {
        engine::pump();
        self.open_views();
        let mut tasks = Vec::new();
        for i in 0..self.slots.len() {
            self.set_up(i);
            let events = self.slots[i].view.as_ref().map(WebView::take_events).unwrap_or_default();
            tasks.extend(events.into_iter().map(|e| self.handle(i, e)));
            tasks.push(self.pump_popup(i));
            tasks.push(self.pump_sleep(i));
        }
        if self.sleep_checked.elapsed() >= SLEEP_CHECK {
            self.auto_sleep();
        }
        let asking = self.is_asking();
        if asking != self.was_asking {
            tasks.push(self.asking_changed(asking));
        }
        if self.changed.is_some_and(|t| t.elapsed() > SAVE_DELAY) {
            self.save();
        }
        Task::batch(tasks)
    }

    /// Follows the window that the page at `i` opened, if any.
    fn pump_popup(&mut self, i: usize) -> Task {
        if let Some(popup) = self.slots[i].view.as_ref().and_then(WebView::take_popup) {
            popup.set_hidden(Some(i) != self.active || self.settings.is_some());
            self.slots[i].popup = Some(popup);
            if Some(i) == self.active {
                self.close_find();
            }
        }
        let Some(popup) = &self.slots[i].popup else { return Task::none() };
        let mut tasks = Vec::new();
        let mut done = popup.is_closed();
        for event in popup.take_events() {
            let slot = &mut self.slots[i];
            let Some(popup) = &slot.popup else { break };
            match event {
                WebEvent::OpenRequested { url, user_gesture } => {
                    let allowed = self.allowed.borrow();
                    let route = links::popup(&url, &slot.app, profile_apps(&allowed, &slot.profile), user_gesture);
                    drop(allowed);
                    match route {
                        Route::InPlace(url) => popup.load_url(&url),
                        route => tasks.push(self.follow(i, route)),
                    }
                }
                WebEvent::MediaAccess(used) => {
                    slot.popup_media = used;
                    slot.media_changed();
                }
                WebEvent::ShareRequested { id } => popup.share_chosen(&id, None),
                WebEvent::Download(d) => {
                    // A window that was only opened to start a download.
                    done |= d.state != DownloadState::Running && matches!(popup.address().as_str(), "" | "about:blank");
                    tasks.push(self.downloaded(d));
                }
                WebEvent::Copied(data) => tasks.push(iced::clipboard::write_data(data)),
                WebEvent::Console(line) => tracing::debug!("[console] {} (window): {line}", slot.app.name),
                _ => {}
            }
        }
        if done {
            self.close_popup(i);
        }
        Task::batch(tasks)
    }

    fn close_popup(&mut self, i: usize) {
        let slot = &mut self.slots[i];
        slot.popup = None;
        slot.popup_media = MediaUse::default();
        slot.media_changed();
        if Some(i) == self.active {
            self.page_focused = true;
            self.sync_focus();
        }
    }

    /// Puts apps to sleep that are set to and haven't been used for a while.
    fn auto_sleep(&mut self) {
        let now = Instant::now();
        self.sleep_checked = now;
        let after = sleep_after();
        for (i, slot) in self.slots.iter_mut().enumerate().filter(|(_, s)| s.app.auto_sleep) {
            let doing = Doing { in_front: Some(i) == self.active, busy: slot.is_busy() };
            if slot.idle.is_over(&slot.app, doing, now, after) && slot.closing.is_none() {
                slot.start_sleep(Close::Quietly);
            }
        }
    }

    /// Follows a page that was asked to close.
    fn pump_sleep(&mut self, i: usize) -> Task {
        let slot = &mut self.slots[i];
        let (Some((how, since)), Some(view)) = (slot.closing, &slot.view) else { return Task::none() };
        let hangs = how == Close::Asking && !view.has_dialog() && since.elapsed() > CLOSE_PATIENCE;
        if view.is_closed() || hangs {
            return self.fall_asleep(i, how);
        }
        if !view.is_closing() {
            // It has unsaved changes, so it stays. Not asked again for a while.
            slot.closing = None;
            slot.idle.restart(Instant::now());
        } else if view.has_dialog() && self.active != Some(i) {
            // It has a question for the user.
            return self.activate(i);
        }
        Task::none()
    }

    fn fall_asleep(&mut self, i: usize, how: Close) -> Task {
        if Some(i) == self.active {
            self.close_find();
        }
        let slot = &mut self.slots[i];
        tracing::info!("[sleep] {} is asleep", slot.app.name);
        slot.fall_asleep();
        if Some(i) != self.active {
            return Task::none();
        }
        // Brought to the front just as it was closing.
        if how == Close::Quietly {
            return self.activate(i);
        }
        let asking = self.is_asking();
        self.asking_changed(asking)
    }

    /// Opens browsers one at a time, the active app's first.
    fn open_views(&mut self) {
        let (Some(size), Some(_), true) = (self.page_size, self.os_scale, engine::is_ready()) else { return };
        if self.slots.iter().any(|s| s.view.as_ref().is_some_and(|v| !v.is_created())) {
            return;
        }
        let waiting = |i: &usize| self.slots[*i].wanted && self.slots[*i].view.is_none();
        let Some(i) = self.active.into_iter().chain(0..self.slots.len()).find(waiting) else { return };
        let scale = self.scale();
        let (allowed, claims, windows) = (self.allowed.clone(), self.allowed.clone(), self.allowed.clone());
        let saving = self.saving.clone();
        let slot = &mut self.slots[i];
        let folder = store::session_folder(&self.root, &slot.app.session);
        let profile = slot.profile.clone();
        let (id, opener) = (slot.app.id.clone(), slot.app.id.clone());
        let link = slot.link.take();
        slot.view = WebView::new(Options {
            url: link.as_deref().unwrap_or(&slot.app.url),
            profile: Some(&folder),
            size,
            scale,
            hidden: Some(i) != self.active || self.settings.is_some(),
            allow_media: Rc::new(move |origin| {
                let allowed = allowed.borrow();
                apps::may_use_media(allowed.iter().filter(|(p, _)| *p == profile).map(|(_, a)| a), origin)
            }),
            claim: Rc::new(move |n| navigation(&claims.borrow(), &id, n).is_some()),
            popup: Rc::new(move |url, clicked| {
                let all = windows.borrow();
                let found = all.iter().find(|(_, a)| a.id == opener);
                found.is_some_and(|(profile, app)| links::window(url, app, profile_apps(&all, profile), clicked))
            }),
            save_as: Rc::new(move |name| saving.borrow_mut().save_as(name)),
            icon: apps::service(&slot.app.url).is_none(),
            dark: self.dark,
        });
        if slot.view.is_none() {
            // Not again on every pump.
            slot.wanted = false;
            self.notice = Some(format!("{} couldn't be opened. Restart KosmicWorkspace to try again.", self.slots[i].app.name));
        }
        if Some(i) == self.active {
            self.sync_focus();
        }
    }

    /// Once a browser exists: permissions and zoom.
    fn set_up(&mut self, i: usize) {
        let slot = &mut self.slots[i];
        let Some(view) = slot.view.as_ref().filter(|v| !slot.ready && v.is_created()) else { return };
        slot.ready = true;
        // A link that arrived in the meantime.
        if let Some(link) = slot.link.take() {
            view.load_url(&link);
        }
        slot.allow();
        self.apply_zoom(i);
    }

    fn apply_zoom(&self, i: usize) {
        let slot = &self.slots[i];
        if let Some(view) = &slot.view {
            view.set_zoom_level(self.store.state.zoom.get(&slot.app.id).copied().unwrap_or(0.0));
        }
    }

    fn handle(&mut self, i: usize, event: WebEvent) -> Task {
        let slot = &mut self.slots[i];
        let name = &slot.app.name;
        match event {
            WebEvent::TitleChanged(title) => {
                if let Some(now) = unread::from_title(apps::service(&slot.app.url), &title, &slot.address) {
                    slot.title = now;
                }
            }
            WebEvent::Badge(badge) => slot.badge = unread::from_badge(&badge),
            WebEvent::AddressChanged(address) => slot.address = address,
            WebEvent::Icon { png, width } => {
                if width > slot.icon_width
                    && let Some(icon) = icons::decode(&png)
                {
                    (slot.icon, slot.icon_width) = (Some(icon), width);
                    icons::save(&self.root, &slot.app.id, &png);
                }
            }
            WebEvent::Download(d) => return self.downloaded(d),
            // Chromium keeps zoom per site, so moving to another site resets it.
            WebEvent::LoadingChanged(_) => self.apply_zoom(i),
            WebEvent::OpenRequested { url, user_gesture } => {
                let allowed = self.allowed.borrow();
                let route = links::popup(&url, &slot.app, profile_apps(&allowed, &slot.profile), user_gesture);
                drop(allowed);
                return self.follow(i, route);
            }
            WebEvent::Claimed(n) => {
                let route = navigation(&self.allowed.borrow(), &slot.app.id, &n);
                return self.follow(i, route.unwrap_or(Route::Ignore));
            }
            WebEvent::Notification { .. } if !self.store.notifications || !slot.app.notifications => {}
            WebEvent::Notification { id, title, body, .. } => {
                let app = slot.app.id.clone();
                let title = match self.store.profile(&slot.profile) {
                    Some(p) if self.store.profiles.len() > 1 => format!("{title} · {}", p.name),
                    _ => title,
                };
                return Task::perform(show_notification(title, body), move |clicked| {
                    if clicked { Message::NotificationClicked { app: app.clone(), id: id.clone() } } else { Message::Nothing }.into()
                });
            }
            WebEvent::PermissionGranted { origin, what } => tracing::info!("[permission] {name}: {origin} {what}"),
            WebEvent::MediaAccess(used) => {
                slot.page_media = used;
                slot.media_changed();
            }
            WebEvent::ShareRequested { id } => {
                // A newer request replaces an unanswered one, which is cancelled.
                let refused = if slot.app.media { slot.share.replace(id) } else { Some(id) };
                if let (Some(id), Some(v)) = (refused, &slot.view) {
                    v.share_chosen(&id, None);
                }
            }
            WebEvent::Copied(data) => return iced::clipboard::write_data(data),
            WebEvent::Console(line) => tracing::debug!("[console] {name}: {line}"),
        }
        Task::none()
    }

    fn downloaded(&mut self, d: Download) -> Task {
        if d.state == DownloadState::Running {
            return Task::none();
        }
        let elsewhere = self.saving.borrow_mut().finished(&d.path);
        let name = d.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match d.state {
            DownloadState::Done => {
                let folder = d.path.parent().map(downloads::describe).unwrap_or_default();
                let told = match elsewhere {
                    Some(missing) => format!("{} wasn't there, so it's in {folder}.", downloads::describe(&missing)),
                    None => format!("It's in {folder}."),
                };
                if !self.store.notifications {
                    return self.show_notice(format!("Downloaded {name}. {told}"));
                }
                Task::perform(show_notification(format!("Downloaded {name}"), told), move |clicked| {
                    if clicked { Message::ShowFile(d.path.clone()) } else { Message::Nothing }.into()
                })
            }
            DownloadState::Failed => self.show_notice(format!("{name} couldn't be downloaded.")),
            DownloadState::Cancelled | DownloadState::Running => Task::none(),
        }
    }

    /// Does what was decided about a link in the app at `i`.
    fn follow(&mut self, i: usize, route: Route) -> Task {
        let browser = |url| Task::perform(open_in_browser(url), |()| Message::Nothing.into());
        match route {
            Route::InPlace(url) => {
                if let Some(v) = &self.slots[i].view {
                    v.load_url(&url);
                }
            }
            Route::App { id, url } => {
                let Some(to) = self.slots.iter().position(|s| s.app.id == id) else { return browser(url) };
                if self.slots[to].media.any() {
                    let notice = format!("{} is in a call, so the link opened in your browser.", self.slots[to].app.name);
                    return Task::batch([self.show_notice(notice), browser(url)]);
                }
                return self.load_in(to, url);
            }
            Route::Browser(url) => return browser(url),
            Route::Ignore => tracing::info!("[link] {}: ignored a link the user didn't click", self.slots[i].app.name),
        }
        Task::none()
    }

    /// Opens `url` in the app at `i` and brings it to the front.
    fn load_in(&mut self, i: usize, url: String) -> Task {
        let slot = &mut self.slots[i];
        match &slot.view {
            Some(v) if v.is_created() => v.load_url(&url),
            _ => slot.link = Some(url),
        }
        self.activate(i)
    }

    /// A question from the active page appeared or went away.
    fn asking_changed(&mut self, asking: bool) -> Task {
        self.was_asking = asking;
        self.sync_focus();
        self.answer.clear();
        match self.current().and_then(Slot::front).and_then(WebView::dialog).map(|d| d.kind) {
            Some(DialogKind::Prompt(default)) => {
                self.answer = default;
                let id = self.answer_id.clone();
                text_input::focus(id.clone()).chain(text_input::select_all(id))
            }
            _ => Task::none(),
        }
    }

    /// Puts the current page in the background.
    fn hide_page(&mut self) {
        self.close_find();
        for old in self.current().into_iter().flat_map(|s| [&s.view, &s.popup]).flatten() {
            old.input(InputEvent::Focus(false));
            old.set_hidden(true);
        }
    }

    /// Brings the current page to the front, unless the settings are.
    fn show_page(&mut self) -> Task {
        if self.settings.is_none()
            && let Some(view) = self.view()
        {
            // Background views miss resizes.
            if let Some((width, height)) = self.page_size {
                view.input(InputEvent::Resized { width, height });
            }
            view.set_hidden(false);
        }
        if self.settings.is_none()
            && let Some(popup) = self.current().and_then(|s| s.popup.as_ref())
        {
            popup.set_hidden(false);
        }
        self.page_focused = true;
        self.sync_focus();
        let asking = self.is_asking();
        Task::batch([self.asking_changed(asking), self.retitle()])
    }

    fn activate(&mut self, i: usize) -> Task {
        if i >= self.slots.len() {
            return Task::none();
        }
        if self.active != Some(i) {
            self.hide_page();
        }
        self.settings = None;
        self.set_active(i);
        self.show_page()
    }

    /// Shows the app at `i` at the page it starts with.
    fn go_home(&mut self, i: usize) -> Task {
        let shown = self.activate(i);
        // A page that's waiting for an answer, or on a call, stays.
        if let Some(slot) = self.slots.get_mut(i)
            && slot.can_go_home()
        {
            slot.link = None;
            if slot.popup.is_some() {
                self.close_popup(i);
            }
            if let Some(view) = &self.slots[i].view {
                view.load_url(&self.slots[i].app.url);
            }
        }
        shown
    }

    /// Passes a change between light and dark on to the pages.
    fn sync_dark(&mut self) {
        let dark = cosmic::theme::is_dark();
        if std::mem::replace(&mut self.dark, dark) != dark {
            self.slots.iter().flat_map(|s| [&s.view, &s.popup]).flatten().for_each(|v| v.set_dark(dark));
        }
    }

    /// Makes the app at `i` and its profile the current ones, without showing it.
    fn set_active(&mut self, i: usize) {
        let slot = &mut self.slots[i];
        (slot.wanted, slot.asleep) = (true, false);
        slot.idle.restart(Instant::now());
        let (profile, app) = (slot.profile.clone(), slot.app.id.clone());
        // The profile's other apps load the first time it comes to the front.
        for other in self.slots.iter_mut().filter(|s| s.profile == profile && !s.app.on_demand && !s.asleep && !s.wanted) {
            other.wanted = true;
            other.idle.restart(Instant::now());
        }
        self.active = Some(i);
        self.store.state.fronts.insert(profile.clone(), app);
        self.store.state.profile = profile;
        self.touch();
    }

    /// The app to show in a profile: the one that was in front last, or else the first.
    fn front(&self, profile: &str) -> Option<usize> {
        let last = self.store.state.fronts.get(profile);
        let mut apps = self.slots.iter().enumerate().filter(|(_, s)| s.profile == profile);
        let first = apps.clone().next();
        apps.find(|(_, s)| Some(&s.app.id) == last).or(first).map(|(i, _)| i)
    }

    fn switch_profile(&mut self, id: &str) -> Task {
        if let Some(i) = self.front(id) {
            return self.activate(i);
        }
        self.hide_page();
        self.settings = None;
        self.active = None;
        self.store.state.profile = id.to_string();
        self.touch();
        self.retitle()
    }

    fn toggle_settings(&mut self) -> Task {
        if self.settings.take().is_some() {
            return self.show_page();
        }
        self.hide_page();
        self.settings = self.store.profile(&self.store.state.profile).map(Page::new);
        self.sync_focus();
        let asking = self.is_asking();
        let slack = Task::perform(slack_links::current(), |now| Message::SlackLinks(now).into());
        Task::batch([self.asking_changed(asking), self.retitle(), slack])
    }

    /// Brings `slots` in line with the profiles in the store. Apps that are gone close.
    pub fn sync_profiles(&mut self) {
        let front = self.current().map(|s| s.app.id.clone());
        let mut old = std::mem::take(&mut self.slots);
        for profile in &self.store.profiles {
            for app in &profile.apps {
                let slot = match old.iter().position(|s| s.app.id == app.id) {
                    Some(i) => Slot { app: app.clone(), ..old.swap_remove(i) },
                    None => {
                        let mut slot = Slot::new(app.clone(), profile.id.clone());
                        slot.icon = icons::load(&self.root, &app.id);
                        slot.wanted = profile.id == self.store.state.profile && !app.on_demand;
                        slot
                    }
                };
                self.slots.push(slot);
            }
        }
        for gone in old {
            icons::remove(&self.root, &gone.app.id);
        }
        *self.allowed.borrow_mut() = self.slots.iter().map(|s| (s.profile.clone(), s.app.clone())).collect();

        let state = &mut self.store.state;
        state.fronts.retain(|id, _| self.store.profiles.iter().any(|p| p.id == *id));
        state.zoom.retain(|id, _| self.slots.iter().any(|s| s.app.id == *id));
        if !self.store.profiles.iter().any(|p| p.id == state.profile) {
            state.profile = self.store.profiles[0].id.clone();
        }
        let profile = state.profile.clone();
        self.active = self.slots.iter().position(|s| Some(&s.app.id) == front.as_ref() && s.profile == profile);
        if self.active.is_none()
            && let Some(i) = self.front(&profile)
        {
            self.set_active(i);
        }
        self.touch();
    }

    /// Saves changes to the profiles a moment later.
    pub fn profiles_changed(&mut self) {
        self.profiles_changed = true;
        self.touch();
    }

    /// Applies a change to whether the app may use the camera, microphone and screen.
    pub fn media_allowed(&mut self, app: &str) {
        let Some(slot) = self.slots.iter_mut().find(|s| s.app.id == app) else { return };
        if let Some(view) = &slot.view {
            if let Some(id) = slot.share.take() {
                view.share_chosen(&id, None);
            }
            slot.allow();
            view.reload();
        }
    }

    pub fn title(&self) -> String {
        match (&self.settings, self.current()) {
            (Some(_), _) => format!("{TITLE} - Settings"),
            (None, Some(slot)) => format!("{TITLE} - {}", slot.app.name),
            (None, None) => TITLE.into(),
        }
    }

    fn retitle(&mut self) -> Task {
        let title = self.title();
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    fn shortcut(&mut self, action: Action) -> Task {
        match action {
            Action::Switch(n) => {
                let found = self.sidebar().nth(n).map(|(i, _)| i);
                return found.map_or_else(Task::none, |i| self.activate(i));
            }
            Action::Next | Action::Previous => {
                let (apps, loaded): (Vec<usize>, Vec<bool>) = self.sidebar().map(|(i, s)| (i, s.wanted)).unzip();
                let at = apps.iter().position(|i| Some(*i) == self.active).unwrap_or(0);
                if let Some(next) = apps::next_eligible(at, action == Action::Next, &loaded) {
                    return self.activate(apps[next]);
                }
            }
            Action::Quit => {
                self.save();
                return iced::exit();
            }
            // The rest are about the page, which isn't in front.
            _ if self.settings.is_some() => {}
            // The page is frozen until its question is answered.
            _ if self.is_asking() => {}
            // So is it while a window it opened is in front.
            _ if self.current().is_some_and(|s| s.popup.is_some()) => {}
            Action::Reload => self.view().into_iter().for_each(WebView::reload),
            Action::Home => return self.active.map_or_else(Task::none, |i| self.go_home(i)),
            Action::ZoomIn => self.zoom(|z| z + 0.5),
            Action::ZoomOut => self.zoom(|z| z - 0.5),
            Action::ZoomReset => self.zoom(|_| 0.0),
            Action::Find if self.view().is_none() => {}
            Action::Find => {
                self.find.get_or_insert_default();
                self.page_focused = false;
                self.sync_focus();
                let id = self.find_id.clone();
                return text_input::focus(id.clone()).chain(text_input::select_all(id));
            }
        }
        Task::none()
    }

    fn zoom(&mut self, change: impl Fn(f64) -> f64) {
        let Some(i) = self.active else { return };
        let id = self.slots[i].app.id.clone();
        let level = self.store.state.zoom.entry(id).or_default();
        *level = change(*level).clamp(-5.0, 6.0);
        self.apply_zoom(i);
        self.touch();
    }

    fn close_find(&mut self) {
        if self.find.take().is_some()
            && let Some(v) = self.view()
        {
            v.stop_find();
        }
        self.page_focused = true;
        self.sync_focus();
    }

    fn answer_dialog(&mut self, ok: bool) {
        let answer = std::mem::take(&mut self.answer);
        if let Some(v) = self.current().and_then(Slot::front) {
            let prompt = v.dialog().is_some_and(|d| matches!(d.kind, DialogKind::Prompt(_)));
            v.answer_dialog(ok, (ok && prompt).then_some(answer.as_str()));
        }
        self.after_answer();
    }

    fn after_answer(&mut self) {
        self.was_asking = self.is_asking();
        self.page_focused = self.find.is_none();
        self.sync_focus();
    }

    /// Opens a link from outside in the app it belongs to.
    pub fn open_link(&mut self, raw: &str) -> Task {
        // The profile in front comes first.
        let mut order: Vec<usize> = (0..self.slots.len()).collect();
        order.sort_by_key(|i| self.slots[*i].profile != self.store.state.profile);
        let list: Vec<App> = order.iter().map(|i| self.slots[*i].app.clone()).collect();
        let Some((i, url)) = links::external(raw, &list) else {
            return self.show_notice("None of your apps can open that link.".into());
        };
        let i = order[i];
        if self.slots[i].media.any() {
            let notice = format!("{} is in a call, so the link wasn't opened.", self.slots[i].app.name);
            return Task::batch([self.show_notice(notice), self.activate(i)]);
        }
        self.load_in(i, url)
    }

    fn show_notice(&mut self, notice: String) -> Task {
        self.notice = Some(notice);
        self.notices += 1;
        let n = self.notices;
        Task::perform(tokio::time::sleep(NOTICE), move |()| Message::NoticeOver(n).into())
    }

    fn touch(&mut self) {
        self.changed = Some(Instant::now());
    }

    fn save(&mut self) {
        self.changed = None;
        self.store.state.maximized = self.core.window.is_maximized;
        // Keep the size to go back to.
        if let (Some((width, height)), false) = (self.window_size, self.core.window.is_maximized) {
            (self.store.state.width, self.store.state.height) = (width, height);
        }
        if std::mem::take(&mut self.profiles_changed) {
            self.store.save_profiles();
        }
        self.store.save();
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        let v = self.view();
        format!(
            "at={:?} unread={:?} elsewhere={:?} popup={:?} order={:?} saving={:?} profile={} active={:?} settings={} title={:?} media={:?} size={:?} keyboard={} find={:?}/{:?} dialog={:?} notice={:?} asking={:?} loaded={:?} asleep={:?}",
            v.map(WebView::address),
            self.slots.iter().filter(|s| s.unread().any()).map(|s| (&s.app.id, s.unread())).collect::<Vec<_>>(),
            self.unread_elsewhere(),
            self.current().and_then(|s| s.popup.as_ref()).map(|p| (p.address(), p.size())),
            self.sidebar().map(|(_, s)| (&s.app.id, s.icon.is_some())).collect::<Vec<_>>(),
            self.saving.borrow().names(),
            self.store.state.profile,
            self.current().map(|s| &s.app.id),
            self.settings.is_some(),
            self.title(),
            self.slots.iter().filter(|s| s.media.any()).map(|s| (self.full_name(s), s.media)).collect::<Vec<_>>(),
            self.page_size,
            self.page_has_keyboard(),
            self.find,
            v.and_then(WebView::find_result),
            v.and_then(WebView::dialog),
            self.notice,
            self.slots.iter().map(Slot::is_asking).collect::<Vec<_>>(),
            self.slots.iter().filter(|s| s.view.is_some()).map(|s| &s.app.id).collect::<Vec<_>>(),
            self.slots.iter().filter(|s| s.asleep).map(|s| (&s.app.id, s.link.as_deref().unwrap_or("home"))).collect::<Vec<_>>(),
        )
    }

    #[cfg(feature = "script")]
    pub fn run_js(&self, js: &str) {
        if let Some(v) = self.view() {
            v.execute_js(js);
        }
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.save();
        if std::thread::panicking() {
            return;
        }
        // Finish here, while the Wayland connection is still open. iced never stops its
        // Wayland thread, so once the event loop closes the connection that thread can
        // crash the program, possibly before the profiles are saved.
        self.slots.clear();
        dock_web::engine::shutdown();
        std::process::exit(0);
    }
}

impl Application for Dock {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;

    const APP_ID: &'static str = crate::APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Flags) -> (Self, Task) {
        let Flags { root, store, link } = flags;
        let maximized = store.state.maximized;
        let saving = Rc::new(RefCell::new(Saving::new(store.downloads.clone())));
        let mut dock = Self {
            core,
            root,
            notice: store.problem.clone(),
            notices: 0,
            store,
            slots: Vec::new(),
            active: None,
            settings: None,
            allowed: Rc::default(),
            saving,
            dark: cosmic::theme::is_dark(),
            page_focused: true,
            window_focused: true,
            os_scale: None,
            page_size: None,
            window_size: None,
            find: None,
            find_id: widget::Id::unique(),
            answer: String::new(),
            answer_id: widget::Id::unique(),
            was_asking: false,
            changed: None,
            profiles_changed: false,
            sleep_checked: Instant::now(),
        };
        dock.sync_profiles();
        let mut tasks = vec![dock.show_page()];
        if let Some(id) = dock.core.main_window_id() {
            tasks.push(window::scale_factor(id).map(|f| Message::OsScale(f).into()));
            if maximized {
                tasks.push(window::maximize(id, true));
            }
        }
        if let Some(link) = link {
            tasks.push(dock.open_link(&link));
        }
        (dock, Task::batch(tasks))
    }

    /// The title in the window's header. It shows on screen, but pictures taken by the
    /// `script` feature leave it out.
    fn header_center(&self) -> Vec<cosmic::Element<'_, Message>> {
        vec![widget::text::heading(self.title()).wrapping(Wrapping::None).into()]
    }

    fn on_window_resize(&mut self, _id: window::Id, width: f32, height: f32) {
        self.window_size = Some((width, height));
        self.touch();
    }

    fn dbus_activation(&mut self, message: dbus_activation::Message) -> Task {
        let link = match message.msg {
            Details::Activate => None,
            Details::ActivateAction { action, args } if action == instance::OPEN => args.into_iter().next(),
            Details::ActivateAction { .. } => None,
            Details::Open { url } => url.first().map(ToString::to_string),
        };
        let open = link.map_or_else(Task::none, |l| self.open_link(&l));
        let raise = self.core.main_window_id().map_or_else(Task::none, window::gain_focus);
        Task::batch([open, raise])
    }

    fn update(&mut self, message: Message) -> Task {
        match message {
            Message::Pump => {
                self.sync_dark();
                return self.pump();
            }
            Message::Input(InputEvent::Focus(clicked)) => {
                // A click outside the page only takes the keyboard if a field can use it.
                self.page_focused = clicked || self.find.is_none();
                self.sync_focus();
            }
            Message::Input(event) => {
                if let InputEvent::Resized { width, height } = event {
                    self.page_size = Some((width, height));
                }
                if let Some(v) = self.view() {
                    v.input(event);
                }
            }
            Message::PopupInput(event) => {
                // Its size is fixed, and clicking beside it changes nothing.
                if let Some(popup) = self.current().and_then(|s| s.popup.as_ref())
                    && !matches!(event, InputEvent::Resized { .. } | InputEvent::Focus(_))
                {
                    popup.input(event);
                }
            }
            Message::PopupClose => {
                if let Some(i) = self.active {
                    self.close_popup(i);
                }
            }
            Message::ShowFile(path) => return Task::perform(downloads::show(path), |()| Message::Nothing.into()),
            Message::Activate(i) => return self.activate(i),
            Message::GoHome(i) => return self.go_home(i),
            Message::Sleep(i) => {
                if let Some(slot) = self.slots.get_mut(i).filter(|s| s.can_sleep()) {
                    slot.start_sleep(Close::Asking);
                }
            }
            Message::Profile(i) => {
                if let Some(id) = self.store.profiles.get(i).map(|p| p.id.clone()) {
                    return self.switch_profile(&id);
                }
            }
            Message::ToggleSettings => return self.toggle_settings(),
            Message::Settings(change) => return settings::update(self, change),
            Message::SlackLinks(now) => {
                if let Some(page) = &mut self.settings {
                    page.slack_links = Some(now);
                }
            }
            Message::Shortcut(action) => return self.shortcut(action),
            Message::Escape => {
                if let Some(page) = &mut self.settings {
                    if page.deleting {
                        page.deleting = false;
                        return Task::none();
                    }
                    return self.toggle_settings();
                }
                if self.current().is_some_and(|s| s.share.is_some()) {
                    return self.update(Message::Share(None));
                } else if self.is_asking() {
                    self.answer_dialog(false);
                } else if !self.page_focused {
                    self.close_find();
                }
            }
            Message::Enter => {
                if self.is_asking() && self.current().is_some_and(|s| s.share.is_none()) {
                    self.answer_dialog(true);
                }
            }
            Message::WindowFocus(focused) => {
                self.window_focused = focused;
                self.sync_focus();
            }
            Message::OsScale(scale) => {
                self.os_scale = Some(scale);
                let scale = self.scale();
                for v in self.slots.iter().flat_map(|s| [&s.view, &s.popup]).flatten() {
                    v.set_scale(scale);
                }
            }
            Message::Find(text) => {
                if let Some(v) = self.view() {
                    v.find(&text, true, false);
                }
                self.find = Some(text);
            }
            Message::FindNext { forward } => {
                if let (Some(text), Some(v)) = (&self.find, self.view()) {
                    v.find(text, forward, true);
                }
            }
            Message::FindClose => self.close_find(),
            Message::Answer(text) => self.answer = text,
            Message::DialogDone(ok) => self.answer_dialog(ok),
            Message::Share(kind) => {
                if let Some(slot) = self.active.and_then(|i| self.slots.get_mut(i))
                    && let (Some(id), Some(v)) = (slot.share.take(), &slot.view)
                {
                    v.share_chosen(&id, kind);
                }
                self.after_answer();
            }
            Message::NotificationClicked { app, id } => {
                let Some(i) = self.slots.iter().position(|s| s.app.id == app) else { return Task::none() };
                if let Some(v) = &self.slots[i].view {
                    v.notification_clicked(&id);
                }
                let raise = self.core.main_window_id().map_or_else(Task::none, window::gain_focus);
                return Task::batch([self.activate(i), raise]);
            }
            Message::DismissNotice => self.notice = None,
            Message::NoticeOver(n) => {
                if n == self.notices {
                    self.notice = None;
                }
            }
            Message::Nothing => {}
            #[cfg(feature = "script")]
            Message::Script(step) => return crate::script::run(self, step),
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run(engine::pump_requests).map(|()| Message::Pump),
            event::listen_with(listen),
            #[cfg(feature = "script")]
            Subscription::run(crate::script::steps).map(Message::Script),
        ])
    }

    fn view(&self) -> Element<'_, Message> {
        crate::view::window(self)
    }
}

/// How long apps are left alone before they go to sleep. Scripted runs can shorten it.
fn sleep_after() -> Duration {
    #[cfg(feature = "script")]
    if let Some(ms) = std::env::var("KOSMIC_WORKSPACE_SLEEP_AFTER").ok().and_then(|ms| ms.parse().ok()) {
        return Duration::from_millis(ms);
    }
    sleep::AFTER
}

/// The apps of one profile, which may hand each other links.
fn profile_apps<'a>(all: &'a [(String, App)], profile: &'a str) -> impl Iterator<Item = &'a App> {
    all.iter().filter(move |(p, _)| p == profile).map(|(_, a)| a)
}

/// What to do when a page of the app `id` is going somewhere else, if anything.
fn navigation(all: &[(String, App)], id: &str, n: &Navigation) -> Option<Route> {
    let (profile, app) = all.iter().find(|(_, a)| a.id == id)?;
    links::navigation(&n.from, &n.to, app, profile_apps(all, profile), n.clicked)
}

fn listen(event: iced::Event, status: event::Status, _: window::Id) -> Option<Message> {
    match event {
        iced::Event::Window(window::Event::Rescaled(f)) => Some(Message::OsScale(f)),
        iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocus(true)),
        iced::Event::Window(window::Event::Unfocused) => Some(Message::WindowFocus(false)),
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Escape),
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Enter), .. })
            if status == event::Status::Ignored =>
        {
            Some(Message::Enter)
        }
        iced::Event::Keyboard(ref key) => {
            let repeat = matches!(key, keyboard::Event::KeyPressed { repeat: true, .. });
            shortcut(key)
                .filter(|a| !repeat || matches!(a, Action::Next | Action::Previous | Action::ZoomIn | Action::ZoomOut))
                .map(Message::Shortcut)
        }
        _ => None,
    }
}

fn shortcut(event: &keyboard::Event) -> Option<Action> {
    let keyboard::Event::KeyPressed { key, modifiers: m, .. } = event else { return None };
    let key = match key {
        Key::Character(c) => c.as_str(),
        Key::Named(Named::Tab) => "Tab",
        _ => return None,
    };
    shortcuts::action(key, Mods { control: m.control(), shift: m.shift(), alt: m.alt(), logo: m.logo() })
}

/// Keys the page never sees.
pub fn is_shortcut(event: &keyboard::Event) -> bool {
    shortcut(event).is_some()
}

/// Other programs must not pick up CEF's own copies of system libraries.
pub fn command(program: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.env_remove("LD_LIBRARY_PATH").env_remove("CEF_PATH").env_remove("KOSMIC_WORKSPACE_LAUNCHER");
    command
}

pub async fn open_in_browser(url: String) {
    if let Err(e) = command("xdg-open").arg(&url).status().await {
        tracing::warn!("[link] xdg-open: {e}");
    }
}

/// Shows a desktop notification and waits. Returns whether it was clicked.
async fn show_notification(title: String, body: String) -> bool {
    let out = command("notify-send")
        .args(["--app-name=KosmicWorkspace", "--action=default=Open", "--wait", "--", &title, &body])
        .output()
        .await;
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "default")
}
