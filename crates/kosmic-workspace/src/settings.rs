//! The settings page, shown in place of the web page.

use cosmic::iced::{Alignment, Length};
use cosmic::iced::widget::{opaque, stack};
use cosmic::widget::{self, button, container, dropdown, icon, settings, text, text_input, toggler};
use cosmic::{Element, Task};
use dock_core::apps::{App, Service};
use dock_core::profiles::{self, Profile};

use crate::slack_links;
use crate::shell::{Dock, Message, open_in_browser};
use crate::store::{self, Store};
use crate::view::{notice, page_radius, rounded, service_icon, tile};

/// The app's own icon.
const ICON: &[u8] = include_bytes!("../../../data/kosmic-workspace.svg");
/// Widest the settings get.
const WIDTH: f32 = 720.0;

/// What the open page is showing.
pub struct Page {
    /// Id of the profile being changed, which needn't be the one in front.
    profile: String,
    /// The profile's name as typed, which may be blank for a moment.
    name: String,
    name_id: widget::Id,
    /// The site typed for a service that needs one.
    site: String,
    /// The app whose options are unfolded.
    unfolded: Option<String>,
    /// Who opens `slack://` links, once known.
    pub slack_links: Option<Option<String>>,
    /// Asking whether to delete the profile.
    pub deleting: bool,
}

impl Page {
    pub fn new(profile: &Profile) -> Self {
        Self {
            profile: profile.id.clone(),
            name: profile.name.clone(),
            name_id: widget::Id::unique(),
            site: String::new(),
            unfolded: None,
            slack_links: None,
            deleting: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    AtStart,
    Notifications,
    Media,
}

#[derive(Debug, Clone)]
pub enum Change {
    Autostart(bool),
    Notifications(bool),
    /// Open Slack links from other programs here.
    SlackLinks(bool),
    /// Work on the profile at this position.
    Pick(usize),
    NewProfile,
    Rename(String),
    AskDelete(bool),
    Delete,
    Unfold(String),
    Set { app: String, flag: Flag, on: bool },
    Remove(String),
    Site(String),
    Add(Service),
    OpenFolder,
}

pub fn update(dock: &mut Dock, change: Change) -> Task<cosmic::Action<Message>> {
    let Some(page) = &mut dock.settings else { return Task::none() };
    if let Change::OpenFolder = change {
        let folder = Store::folder().map(|f| f.display().to_string());
        return folder.map_or_else(Task::none, |f| Task::perform(open_in_browser(f), |()| Message::Nothing.into()));
    }
    // Nothing can be saved, so nothing changes.
    if !dock.store.editable() {
        return Task::none();
    }
    let in_use = |id: &str| dock.slots.iter().any(|s| (s.app.id == id || s.profile == id) && s.media.any());
    let list = &mut dock.store.profiles;
    let Some(at) = list.iter().position(|p| p.id == page.profile) else { return Task::none() };
    match change {
        Change::Autostart(on) => {
            dock.store.set_autostart(on);
            return Task::none();
        }
        Change::Notifications(on) => {
            dock.store.set_notifications(on);
            return Task::none();
        }
        Change::SlackLinks(on) => {
            let Some(now) = page.slack_links.take() else { return Task::none() };
            if on && now.as_ref() != Some(&slack_links::ours()) {
                dock.store.state.slack_before = now.unwrap_or_default();
                dock.store.save();
            }
            let to = if on { slack_links::ours() } else { dock.store.state.slack_before.clone() };
            return Task::perform(slack_links::give_to(to), |now| Message::SlackLinks(now).into());
        }
        Change::Pick(i) => {
            if let Some(profile) = list.get(i) {
                let slack_links = page.slack_links.take();
                *page = Page { slack_links, ..Page::new(profile) };
            }
            return Task::none();
        }
        Change::AskDelete(ask) => {
            page.deleting = ask;
            return Task::none();
        }
        Change::Unfold(app) => {
            page.unfolded = (page.unfolded.as_ref() != Some(&app)).then_some(app);
            return Task::none();
        }
        Change::Site(site) => {
            page.site = site;
            return Task::none();
        }
        Change::NewProfile => {
            let i = profiles::add(list, &dock.store.state.deleted);
            *page = Page { slack_links: page.slack_links.take(), ..Page::new(&list[i]) };
            let id = page.name_id.clone();
            dock.profiles_changed();
            return text_input::focus(id.clone()).chain(text_input::select_all(id));
        }
        Change::Rename(name) => {
            if !name.trim().is_empty() {
                list[at].name = name.trim().to_string();
            }
            page.name = name;
        }
        Change::Delete => {
            page.deleting = false;
            if in_use(&page.profile) {
                return Task::none();
            }
            dock.store.state.deleted.extend(profiles::delete(list, at));
            *page = Page { slack_links: page.slack_links.take(), ..Page::new(&list[0]) };
            dock.sync_profiles();
        }
        Change::Set { app, flag, on } => {
            if flag == Flag::Media && in_use(&app) {
                return Task::none();
            }
            let Some(found) = list[at].apps.iter_mut().find(|a| a.id == app) else { return Task::none() };
            match flag {
                Flag::AtStart => found.on_demand = !on,
                Flag::Notifications => found.notifications = on,
                Flag::Media => found.media = on,
            }
            dock.sync_profiles();
            if flag == Flag::Media {
                dock.media_allowed(&app);
            }
        }
        Change::Remove(app) => {
            if in_use(&app) {
                return Task::none();
            }
            list[at].apps.retain(|a| a.id != app);
            dock.sync_profiles();
        }
        Change::Add(service) => {
            if profiles::add_service(list, at, service, &page.site).is_none() {
                return Task::none();
            }
            if service.needs_site() {
                page.site.clear();
            }
            dock.sync_profiles();
        }
        Change::OpenFolder => {}
    }
    dock.profiles_changed();
    Task::none()
}

fn send(change: Change) -> Message {
    Message::Settings(change)
}

pub fn view<'a>(dock: &'a Dock, page: &'a Page) -> Element<'a, Message> {
    let store = &dock.store;
    let Some(profile) = store.profile(&page.profile) else { return widget::space::horizontal().into() };
    let content = widget::column::with_capacity(7)
        .spacing(24)
        .max_width(WIDTH)
        .push(text::title2("Settings"))
        .push(store.problem.as_ref().map(|p| text::body(format!("{p}. Fix it and restart to change settings here."))))
        .push(general(store, page))
        .push(profile_section(dock, page, profile))
        .push(services(dock, page, profile))
        .push(more_services(page, profile, store.editable()))
        .push(about());
    let content = container(content).padding([24, 32]).center_x(Length::Fill);
    let radius = page_radius();
    let content = container(widget::scrollable(content).width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .class(rounded(radius, |t| t.cosmic().primary(false).base.into()));
    let question = page.deleting.then(|| {
        opaque(
            container(delete_dialog(&profile.name))
                .center(Length::Fill)
                .padding(16)
                .class(rounded(radius, |_| cosmic::iced::Color::from_rgba(0.0, 0.0, 0.0, 0.5))),
        )
    });
    stack![content].push(dock.notice.as_ref().map(|n| notice(n))).push(question).width(Length::Fill).height(Length::Fill).into()
}

fn general<'a>(store: &'a Store, page: &'a Page) -> Element<'a, Message> {
    let installed = store::is_installed();
    let ours = slack_links::ours();
    let slack_on = page.slack_links.as_ref().is_some_and(|now| now.as_ref() == Some(&ours));
    let before = &store.state.slack_before;
    let (slack_about, slack_free) = match (installed, slack_on) {
        (false, _) => ("Available in the installed app.", false),
        (true, true) if before.is_empty() => ("There's no other app to give them back to.", false),
        (true, true) => ("Turning this off gives them back to the app that had them before.", true),
        (true, false) => ("Takes them over from the app that opens them now.", true),
    };
    let slack_free = slack_free && page.slack_links.is_some() && store.editable();
    settings::section()
        .title("General")
        .add(
            settings::item::builder("Launch on login")
                .description("Open KosmicWorkspace when you log in to your computer.")
                .toggler_maybe(store.autostart, store.editable().then_some(|on| send(Change::Autostart(on)))),
        )
        .add(
            settings::item::builder("Open Slack links from other programs")
                .description(slack_about)
                .toggler_maybe(slack_on, slack_free.then_some(|on| send(Change::SlackLinks(on)))),
        )
        .add(
            settings::item::builder("Desktop notifications")
                .description("From any app. Each one can also be turned off below.")
                .toggler_maybe(store.notifications, store.editable().then_some(|on| send(Change::Notifications(on)))),
        )
        .into()
}

fn profile_section<'a>(dock: &'a Dock, page: &'a Page, profile: &'a Profile) -> Element<'a, Message> {
    let list = &dock.store.profiles;
    let editable = dock.store.editable();
    let names: Vec<String> = list.iter().map(|p| p.name.clone()).collect();
    let at = list.iter().position(|p| p.id == profile.id);
    let busy = dock.slots.iter().any(|s| s.profile == profile.id && s.media.any());
    let delete = settings::item::builder("Delete this profile");
    let delete = match (list.len() > 1, busy) {
        (false, _) => delete.description("The last profile can't be deleted."),
        (true, true) => delete.description("One of its apps is in a call."),
        (true, false) => delete.description("Also signs you out of its services."),
    };
    let may_delete = editable && list.len() > 1 && !busy;
    let picker = widget::row::with_capacity(2)
        .spacing(8)
        .align_y(Alignment::Center)
        .push(dropdown(names, at, |i| send(Change::Pick(i))))
        .push(button::standard("New profile").on_press_maybe(editable.then(|| send(Change::NewProfile))));
    let mut name = text_input("Name", &page.name).id(page.name_id.clone()).width(260);
    if editable {
        name = name.on_input(|n| send(Change::Rename(n)));
    }
    settings::section()
        .title("Profiles")
        .add(
            settings::item::builder("Profile")
                .description("Each has its own services and sign-ins. Switch between them in the status bar.")
                .control(picker),
        )
        .add(settings::item("Name", name))
        .add(delete.control(button::destructive("Delete…").on_press_maybe(may_delete.then(|| send(Change::AskDelete(true))))))
        .into()
}

fn services<'a>(dock: &'a Dock, page: &'a Page, profile: &'a Profile) -> Element<'a, Message> {
    let mut section = settings::section().title(format!("Services in {}", profile.name));
    if profile.apps.is_empty() {
        section = section.add(text::body("None yet. Add some below."));
    }
    for app in &profile.apps {
        let unfolded = page.unfolded.as_ref() == Some(&app.id);
        let arrow = if unfolded { "go-up-symbolic" } else { "go-down-symbolic" };
        let title = widget::row::with_capacity(3)
            .spacing(12)
            .align_y(Alignment::Center)
            .push(tile(app, 1.0))
            .push(text::body(app.name.as_str()).width(Length::Fill))
            .push(icon::from_name(arrow).size(16).icon());
        section = section.add(widget::list::button(title).on_press(send(Change::Unfold(app.id.clone()))));
        if unfolded {
            section = section.add(options(dock, app));
        }
    }
    section.into()
}

/// One app's own settings.
fn options<'a>(dock: &'a Dock, app: &'a App) -> Element<'a, Message> {
    let editable = dock.store.editable();
    let busy = dock.slots.iter().any(|s| s.app.id == app.id && s.media.any());
    let switch = |title: &'static str, about: &'static str, on: bool, flag: Flag, enabled: bool| {
        let id = app.id.clone();
        let change = move |on| send(Change::Set { app: id.clone(), flag, on });
        settings::item::builder(title)
            .description(about)
            .control(toggler(on).on_toggle_maybe((editable && enabled).then_some(change)))
    };
    let media = if busy { "Can't be changed during a call." } else { "Needed for calls and voice messages. Reloads the app." };
    let remove = if busy { "Can't be removed during a call." } else { "Its sign-in is kept in case you add it back." };
    widget::column::with_capacity(4)
        .spacing(16)
        .padding([4, 0, 8, 44])
        .push(switch("Open with the profile", "Otherwise it opens the first time you click it.", !app.on_demand, Flag::AtStart, true))
        .push(switch("Notifications", "Show this app's desktop notifications.", app.notifications, Flag::Notifications, true))
        .push(switch("Camera, microphone and screen sharing", media, app.media, Flag::Media, !busy))
        .push(
            settings::item::builder("Remove from this profile").description(remove).control(
                button::destructive("Remove")
                    .on_press_maybe((editable && !busy).then(|| send(Change::Remove(app.id.clone())))),
            ),
        )
        .into()
}

fn more_services<'a>(page: &'a Page, profile: &Profile, editable: bool) -> Option<Element<'a, Message>> {
    let missing = profile.missing();
    if missing.is_empty() {
        return None;
    }
    let mut section = settings::section().title("Add a service");
    for service in missing {
        let ready = editable && service.app(&page.site).is_some();
        let add = ready.then(|| send(Change::Add(service)));
        let mut control = widget::row::with_capacity(3).spacing(8).align_y(Alignment::Center);
        if service.needs_site() {
            let mut site = text_input("yoursite", &page.site).width(180);
            if editable {
                site = site.on_input(|s| send(Change::Site(s)));
            }
            if let Some(add) = add.clone() {
                site = site.on_submit(move |_| add.clone());
            }
            control = control.push(site).push(text::body(".atlassian.net"));
        }
        let control = control.push(button::standard("Add").on_press_maybe(add));
        section = section.add(settings::item::builder(service.name()).icon(service_icon(service, 1.0)).control(control));
    }
    Some(section.into())
}

fn about<'a>() -> Element<'a, Message> {
    settings::section()
        .title("About")
        .add(
            settings::item::builder("KosmicWorkspace")
                .description(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .icon(widget::svg(widget::svg::Handle::from_memory(ICON)).width(48).height(48))
                .control(widget::space::horizontal().width(0)),
        )
        .add(settings::item("Settings folder", button::standard("Open").on_press(send(Change::OpenFolder))))
        .into()
}

fn delete_dialog(name: &str) -> Element<'_, Message> {
    widget::dialog()
        .title(format!("Delete {name}?"))
        .body("Its apps close now. Their sign-ins are removed from this computer the next time KosmicWorkspace starts.")
        .primary_action(button::destructive("Delete").on_press(send(Change::Delete)))
        .secondary_action(button::standard("Cancel").on_press(send(Change::AskDelete(false))))
        .into()
}
