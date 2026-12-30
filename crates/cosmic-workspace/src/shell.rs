//! The window: which app is in front, and what its pages ask for.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cosmic::app::{Core, CosmicFlags};
use cosmic::dbus_activation::{self, Details};
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{self, Subscription, event, window};
use cosmic::widget::{self, text_input};
use cosmic::{Application, ApplicationExt, Element};
use dock_core::apps::{self, App};
use dock_core::links::{self, Popup};
use dock_core::shortcuts::{self, Action, Mods};
use dock_web::{DialogKind, InputEvent, MediaUse, Options, ShareKind, WebEvent, WebView, engine};
use url::Url;

use crate::instance;
use crate::store::Store;

/// How long a passing notice stays up.
const NOTICE: Duration = Duration::from_secs(8);
const SAVE_DELAY: Duration = Duration::from_secs(1);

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
    Activate(usize),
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
    NotificationClicked { app: usize, id: String },
    DismissNotice,
    /// The notice with this number has been up long enough.
    NoticeOver(u32),
    Nothing,
    #[cfg(feature = "script")]
    Script(crate::script::Step),
}

/// The window's name, shown with the active app's.
const TITLE: &str = "CosmicWorkspace";

/// One app in the sidebar.
pub struct Slot {
    pub app: App,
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
}

impl Slot {
    /// Waiting for the user to answer something.
    pub fn is_asking(&self) -> bool {
        self.share.is_some() || self.view.as_ref().is_some_and(WebView::has_dialog)
    }
}

pub struct Dock {
    core: Core,
    root: PathBuf,
    store: Store,
    pub slots: Vec<Slot>,
    pub active: usize,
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
}

impl Dock {
    pub fn current(&self) -> &Slot {
        &self.slots[self.active]
    }

    fn view(&self) -> Option<&WebView> {
        self.current().view.as_ref()
    }

    pub fn page_has_keyboard(&self) -> bool {
        self.page_focused && !self.current().is_asking()
    }

    fn scale(&self) -> f32 {
        self.os_scale.unwrap_or(1.0) * self.core.scale_factor()
    }

    pub fn is_maximized(&self) -> bool {
        self.core.window.is_maximized
    }

    /// Tells the active page whether it has the keyboard.
    fn sync_focus(&self) {
        if let Some(v) = self.view() {
            v.input(InputEvent::Focus(self.window_focused && self.page_has_keyboard()));
        }
    }

    fn pump(&mut self) -> Task {
        engine::pump();
        self.open_views();
        let mut tasks = Vec::new();
        for i in 0..self.slots.len() {
            self.set_up(i);
            let events = self.slots[i].view.as_ref().map(WebView::take_events).unwrap_or_default();
            tasks.extend(events.into_iter().map(|e| self.handle(i, e)));
        }
        let asking = self.current().is_asking();
        if asking != self.was_asking {
            tasks.push(self.asking_changed(asking));
        }
        if self.changed.is_some_and(|t| t.elapsed() > SAVE_DELAY) {
            self.save();
        }
        Task::batch(tasks)
    }

    /// Opens browsers one at a time, the active app's first.
    fn open_views(&mut self) {
        let (Some(size), Some(_), true) = (self.page_size, self.os_scale, engine::is_ready()) else { return };
        if self.slots.iter().any(|s| s.view.as_ref().is_some_and(|v| !v.is_created())) {
            return;
        }
        let waiting = |i: &usize| self.slots[*i].wanted && self.slots[*i].view.is_none();
        let Some(i) = std::iter::once(self.active).chain(0..self.slots.len()).find(waiting) else { return };
        let scale = self.scale();
        let all: Rc<[App]> = self.slots.iter().map(|s| s.app.clone()).collect();
        let slot = &mut self.slots[i];
        // Chrome requires profiles to be directly inside the root folder.
        let profile = self.root.join(format!("profile-{}", slot.app.profile));
        let link = slot.link.take();
        slot.view = WebView::new(Options {
            url: link.as_deref().unwrap_or(&slot.app.url),
            profile: Some(&profile),
            size,
            scale,
            hidden: i != self.active,
            allow_media: Rc::new(move |origin| apps::may_use_media(&all, origin)),
        });
        if slot.view.is_none() {
            // Not again on every pump.
            slot.wanted = false;
            self.notice = Some(format!("{} couldn't be opened. Restart CosmicWorkspace to try again.", self.slots[i].app.name));
        }
        if i == self.active {
            self.sync_focus();
        }
    }

    /// Once a browser exists: permissions and zoom.
    fn set_up(&mut self, i: usize) {
        let slot = &mut self.slots[i];
        let Some(view) = slot.view.as_ref().filter(|v| !slot.ready && v.is_created()) else { return };
        slot.ready = true;
        if let Ok(url) = Url::parse(&slot.app.url) {
            view.allow_site(&url.origin().ascii_serialization(), slot.app.media);
        }
        // A link that arrived in the meantime.
        if let Some(link) = slot.link.take() {
            view.load_url(&link);
        }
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
            WebEvent::TitleChanged(_) => {}
            WebEvent::AddressChanged(_) => {}
            // Chromium keeps zoom per site, so moving to another site resets it.
            WebEvent::LoadingChanged(_) => self.apply_zoom(i),
            WebEvent::OpenRequested { url, user_gesture } => match links::popup(&url, &slot.app, user_gesture) {
                Popup::InPlace(url) => {
                    if let Some(v) = &slot.view {
                        v.load_url(&url);
                    }
                }
                Popup::Browser(url) => return Task::perform(open_in_browser(url), |()| Message::Nothing.into()),
                Popup::Ignore => tracing::info!("[popup] {name}: ignored a pop-up"),
            },
            WebEvent::Notification { id, title, body, .. } => {
                return Task::perform(show_notification(title, body), move |clicked| {
                    if clicked { Message::NotificationClicked { app: i, id: id.clone() } } else { Message::Nothing }.into()
                });
            }
            WebEvent::PermissionGranted { origin, what } => tracing::info!("[permission] {name}: {origin} {what}"),
            WebEvent::MediaAccess(used) => slot.media = used,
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

    /// A question from the active page appeared or went away.
    fn asking_changed(&mut self, asking: bool) -> Task {
        self.was_asking = asking;
        self.sync_focus();
        self.answer.clear();
        match self.view().and_then(WebView::dialog).map(|d| d.kind) {
            Some(DialogKind::Prompt(default)) => {
                self.answer = default;
                let id = self.answer_id.clone();
                text_input::focus(id.clone()).chain(text_input::select_all(id))
            }
            _ => Task::none(),
        }
    }

    fn activate(&mut self, i: usize) -> Task {
        if i >= self.slots.len() {
            return Task::none();
        }
        if i != self.active {
            self.close_find();
            if let Some(old) = self.view() {
                old.input(InputEvent::Focus(false));
                old.set_hidden(true);
            }
            self.active = i;
            self.store.state.active = self.slots[i].app.id.clone();
            self.touch();
        }
        self.slots[i].wanted = true;
        if let Some(view) = &self.slots[i].view {
            // Background views miss resizes.
            if let Some((width, height)) = self.page_size {
                view.input(InputEvent::Resized { width, height });
            }
            view.set_hidden(false);
        }
        self.page_focused = true;
        self.sync_focus();
        let asking = self.current().is_asking();
        Task::batch([self.asking_changed(asking), self.retitle()])
    }

    pub fn title(&self) -> String {
        format!("{TITLE} - {}", self.current().app.name)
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
            Action::Switch(i) => return self.activate(i),
            Action::Next | Action::Previous => {
                let loaded: Vec<bool> = self.slots.iter().map(|s| s.wanted).collect();
                if let Some(i) = apps::next_eligible(self.active, action == Action::Next, &loaded) {
                    return self.activate(i);
                }
            }
            Action::Quit => {
                self.save();
                return iced::exit();
            }
            // The page is frozen until its question is answered.
            _ if self.current().is_asking() => {}
            Action::Reload => self.view().into_iter().for_each(WebView::reload),
            Action::Home => {
                if let Some(v) = self.view() {
                    v.load_url(&self.current().app.url);
                }
            }
            Action::ZoomIn => self.zoom(|z| z + 0.5),
            Action::ZoomOut => self.zoom(|z| z - 0.5),
            Action::ZoomReset => self.zoom(|_| 0.0),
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
        let id = self.current().app.id.clone();
        let level = self.store.state.zoom.entry(id).or_default();
        *level = change(*level).clamp(-5.0, 6.0);
        self.apply_zoom(self.active);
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
        if let Some(v) = self.view() {
            let prompt = v.dialog().is_some_and(|d| matches!(d.kind, DialogKind::Prompt(_)));
            v.answer_dialog(ok, (ok && prompt).then_some(answer.as_str()));
        }
        self.after_answer();
    }

    fn after_answer(&mut self) {
        self.was_asking = self.current().is_asking();
        self.page_focused = self.find.is_none();
        self.sync_focus();
    }

    /// Opens a link from outside in the app it belongs to.
    fn open_link(&mut self, raw: &str) -> Task {
        let list: Vec<App> = self.slots.iter().map(|s| s.app.clone()).collect();
        let Some((i, url)) = links::external(raw, &list) else {
            return self.show_notice("None of your apps can open that link.".into());
        };
        let slot = &mut self.slots[i];
        let mut told = Task::none();
        if slot.media.any() {
            let notice = format!("{} is in a call, so the link wasn't opened.", slot.app.name);
            told = self.show_notice(notice);
        } else {
            match &slot.view {
                Some(v) if v.is_created() => v.load_url(&url),
                _ => slot.link = Some(url),
            }
        }
        Task::batch([told, self.activate(i)])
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
        self.store.save();
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        let v = self.view();
        format!(
            "active={} size={:?} keyboard={} find={:?}/{:?} dialog={:?} notice={:?} asking={:?} loaded={:?}",
            self.current().app.id,
            self.page_size,
            self.page_has_keyboard(),
            self.find,
            v.and_then(WebView::find_result),
            v.and_then(WebView::dialog),
            self.notice,
            self.slots.iter().map(Slot::is_asking).collect::<Vec<_>>(),
            self.slots.iter().map(|s| s.view.is_some()).collect::<Vec<_>>(),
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
        let slots: Vec<Slot> = store
            .apps
            .iter()
            .map(|app| Slot {
                app: app.clone(),
                view: None,
                wanted: !app.on_demand,
                link: None,
                ready: false,
                media: MediaUse::default(),
                share: None,
            })
            .collect();
        let active = slots.iter().position(|s| s.app.id == store.state.active).unwrap_or(0);
        let maximized = store.state.maximized;
        let mut dock = Self {
            core,
            root,
            notice: store.problem.clone(),
            notices: 0,
            store,
            slots,
            active,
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
        };
        let mut tasks = vec![dock.activate(active)];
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
            Message::Pump => return self.pump(),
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
            Message::Activate(i) => return self.activate(i),
            Message::Shortcut(action) => return self.shortcut(action),
            Message::Escape => {
                if self.current().share.is_some() {
                    return self.update(Message::Share(None));
                } else if self.current().is_asking() {
                    self.answer_dialog(false);
                } else if !self.page_focused {
                    self.close_find();
                }
            }
            Message::Enter => {
                if self.current().share.is_none() && self.current().is_asking() {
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
                for v in self.slots.iter().filter_map(|s| s.view.as_ref()) {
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
                let slot = &mut self.slots[self.active];
                if let (Some(id), Some(v)) = (slot.share.take(), &slot.view) {
                    v.share_chosen(&id, kind);
                }
                self.after_answer();
            }
            Message::NotificationClicked { app, id } => {
                if let Some(v) = &self.slots[app].view {
                    v.notification_clicked(&id);
                }
                let raise = self.core.main_window_id().map_or_else(Task::none, window::gain_focus);
                return Task::batch([self.activate(app), raise]);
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
fn command(program: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.env_remove("LD_LIBRARY_PATH").env_remove("CEF_PATH").env_remove("COSMIC_WORKSPACE_LAUNCHER");
    command
}

async fn open_in_browser(url: String) {
    if let Err(e) = command("xdg-open").arg(&url).status().await {
        tracing::warn!("[link] xdg-open: {e}");
    }
}

/// Shows a desktop notification and waits. Returns whether it was clicked.
async fn show_notification(title: String, body: String) -> bool {
    let out = command("notify-send")
        .args(["--app-name=CosmicWorkspace", "--action=default=Open", "--wait", "--", &title, &body])
        .output()
        .await;
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "default")
}
