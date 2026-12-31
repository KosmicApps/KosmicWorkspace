//! The settings page, shown in place of the web page.

use std::path::PathBuf;

use cosmic::dialog::file_chooser;
use cosmic::iced::{Alignment, Length};
use cosmic::iced::widget::{opaque, stack};
use cosmic::widget::{self, button, container, dropdown, icon, settings, text, text_input, toggler};
use cosmic::{Element, Task};
use dock_core::apps::{self, App, Asks, Group, Service};
use dock_core::profiles::{self, Profile};

use crate::downloads;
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
    /// What's typed to find a service, and for a website to add.
    search: String,
    address: String,
    website: String,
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
            site: profile.atlassian_site().unwrap_or_default(),
            search: String::new(),
            address: String::new(),
            website: String::new(),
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
    Unread,
    AutoSleep,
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
    Search(String),
    /// Adds a service. The text is what it [`asks`](Service::asks).
    Add(Service, String),
    Address(String),
    Website(String),
    AddWebsite,
    /// One place up or down in the sidebar.
    Move { app: String, up: bool },
    ChooseDownloads,
    /// `None` is the usual folder.
    Downloads(Option<PathBuf>),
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
    let mut nowhere = String::new();
    let typed = match &change {
        Change::Site(_) => &mut page.site,
        Change::Search(_) => &mut page.search,
        Change::Address(_) => &mut page.address,
        Change::Website(_) => &mut page.website,
        _ => &mut nowhere,
    };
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
        Change::Site(text) | Change::Search(text) | Change::Address(text) | Change::Website(text) => {
            *typed = text;
            return Task::none();
        }
        Change::ChooseDownloads => {
            let now = dock.store.downloads.clone().unwrap_or_else(downloads::usual_folder);
            return Task::perform(choose_folder(now), |folder| match folder {
                Some(folder) => send(Change::Downloads(Some(folder))).into(),
                None => Message::Nothing.into(),
            });
        }
        Change::Downloads(folder) => {
            let folder = folder.filter(|f| f.is_absolute() && *f != downloads::usual_folder());
            dock.saving.borrow_mut().chosen.clone_from(&folder);
            dock.store.set_downloads(folder);
            return Task::none();
        }
        Change::Move { app, up } => {
            if !profiles::shift(&mut list[at], &app, up) {
                return Task::none();
            }
            dock.sync_profiles();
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
                Flag::Unread => found.unread = on,
                Flag::AutoSleep => found.auto_sleep = on,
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
            let gone: Vec<App> = list[at].apps.extract_if(.., |a| a.id == app).collect();
            // Services are added back by name and find their sign-in again. A website isn't.
            let websites = gone.into_iter().filter(|a| a.custom).map(|a| a.session).collect();
            dock.store.state.deleted.extend(profiles::unused(list, websites));
            dock.sync_profiles();
        }
        Change::Add(service, site) => {
            if profiles::add_service(list, at, service, &site).is_none() {
                return Task::none();
            }
            page.site = list[at].atlassian_site().unwrap_or_default();
            dock.sync_profiles();
        }
        Change::AddWebsite => {
            if profiles::add_website(list, at, &page.address, &page.website, &dock.store.state.deleted).is_none() {
                return Task::none();
            }
            page.address.clear();
            page.website.clear();
            dock.sync_profiles();
        }
        Change::OpenFolder => {}
    }
    dock.profiles_changed();
    Task::none()
}

/// What scrolls.
pub static PAGE: std::sync::LazyLock<widget::Id> = std::sync::LazyLock::new(widget::Id::unique);

/// Asks for a folder, starting at `now`. `None` if the user changed their mind.
async fn choose_folder(now: PathBuf) -> Option<PathBuf> {
    let mut dialog = file_chooser::open::Dialog::new().title("Download folder");
    if now.is_dir() {
        dialog = dialog.directory(now);
    }
    match dialog.open_folder().await {
        Ok(chosen) => chosen.url().to_file_path().ok(),
        Err(file_chooser::Error::Cancelled) => None,
        Err(e) => {
            tracing::warn!("[download] choosing a folder: {e}");
            None
        }
    }
}

fn send(change: Change) -> Message {
    Message::Settings(change)
}

pub fn view<'a>(dock: &'a Dock, page: &'a Page) -> Element<'a, Message> {
    let store = &dock.store;
    let Some(profile) = store.profile(&page.profile) else { return widget::space::horizontal().into() };
    let content = widget::column::with_capacity(8)
        .spacing(24)
        .max_width(WIDTH)
        .push(text::title2("Settings"))
        .push(store.problem.as_ref().map(|p| text::body(format!("{p}. Fix it and restart to change settings here."))))
        .push(general(store, page))
        .push(profile_section(dock, page, profile))
        .push(services(dock, page, profile))
        .push(more_services(page, profile, store.editable()))
        .push(add_website(page, store.editable()))
        .push(about());
    let content = container(content).padding([24, 32]).center_x(Length::Fill);
    let radius = page_radius();
    let content = container(widget::scrollable(content).id(PAGE.clone()).width(Length::Fill).height(Length::Fill))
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
        .add(download_folder(store))
        .into()
}

fn download_folder(store: &Store) -> Element<'_, Message> {
    let folder = store.downloads.clone().unwrap_or_else(downloads::usual_folder);
    let shown = downloads::describe(&folder);
    let about = match &store.downloads {
        Some(chosen) if !chosen.is_dir() => format!("{shown} isn't there, so files go to {}.", downloads::describe(&downloads::usual_folder())),
        _ => shown,
    };
    let on = |change| store.editable().then(|| send(change));
    let buttons = widget::row::with_capacity(2)
        .spacing(8)
        .push(store.downloads.is_some().then(|| button::text("Reset").on_press_maybe(on(Change::Downloads(None)))))
        .push(button::standard("Change…").on_press_maybe(on(Change::ChooseDownloads)));
    settings::item::builder("Download folder").description(about).control(buttons).into()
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
            .push(tile(app, dock.slots.iter().find(|s| s.app.id == app.id).and_then(|s| s.icon.as_ref()), 1.0))
            .push(text::body(app.name.as_str()).width(Length::Fill))
            .push(icon::from_name(arrow).size(16).icon());
        section = section.add(widget::list::button(title).on_press(send(Change::Unfold(app.id.clone()))));
        if unfolded {
            section = section.add(options(dock, profile, app));
        }
    }
    section.into()
}

/// One app's own settings.
fn options<'a>(dock: &'a Dock, profile: &'a Profile, app: &'a App) -> Element<'a, Message> {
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
    let remove = match (busy, app.custom) {
        (true, _) => "Can't be removed during a call.",
        (false, true) => "Also signs you out of it.",
        (false, false) => "Its sign-in is kept in case you add it back.",
    };
    let at = profile.apps.iter().position(|a| a.id == app.id).unwrap_or_default();
    let shift = |name: &'static str, up: bool, free: bool| {
        let change = Change::Move { app: app.id.clone(), up };
        button::icon(icon::from_name(name)).on_press_maybe((editable && free).then(|| send(change)))
    };
    let position = widget::row::with_capacity(2)
        .spacing(4)
        .push(shift("go-up-symbolic", true, at > 0))
        .push(shift("go-down-symbolic", false, at + 1 < profile.apps.len()));
    let sleep = "Frees memory after 3 minutes in the background. While asleep it can't show notifications or unread counts, \
                 so leave this off for apps you need to hear from.";
    widget::column::with_capacity(7)
        .spacing(16)
        .padding([4, 0, 8, 44])
        .push(switch("Open with the profile", "Otherwise it opens the first time you click it.", !app.on_demand, Flag::AtStart, true))
        .push(switch("Notifications", "Show this app's desktop notifications.", app.notifications, Flag::Notifications, true))
        .push(switch("Unread count", "Show it on the icon, if the app says how much is unread.", app.unread, Flag::Unread, true))
        .push(switch("Sleep when not in use", sleep, app.auto_sleep, Flag::AutoSleep, true))
        .push(switch("Camera, microphone and screen sharing", media, app.media, Flag::Media, !busy))
        .push(settings::item::builder("Position").description("Its place in the sidebar, and its Ctrl+number.").control(position))
        .push(
            settings::item::builder("Remove from this profile").description(remove).control(
                button::destructive("Remove")
                    .on_press_maybe((editable && !busy).then(|| send(Change::Remove(app.id.clone())))),
            ),
        )
        .into()
}

/// The services the profile doesn't have yet, by group.
fn more_services<'a>(page: &'a Page, profile: &Profile, editable: bool) -> Option<Element<'a, Message>> {
    let missing = profile.missing();
    if missing.is_empty() {
        return None;
    }
    let search = widget::search_input("Find a service", &page.search)
        .on_input(|s| send(Change::Search(s)))
        .on_clear(send(Change::Search(String::new())))
        .width(260);
    let heading = widget::row::with_capacity(2)
        .align_y(Alignment::Center)
        .push(text::title4("Add a service").width(Length::Fill))
        .push(search);
    let wanted = page.search.trim().to_lowercase();
    let found: Vec<Service> = missing.into_iter().filter(|s| s.name().to_lowercase().contains(&wanted)).collect();
    let mut all = widget::column::with_capacity(Group::ALL.len() + 1).spacing(16).push(heading);
    if found.is_empty() {
        all = all.push(text::body("No service by that name. You can add it as a website below."));
    }
    for group in Group::ALL {
        let mut services = found.iter().filter(|s| s.group() == group).peekable();
        if services.peek().is_none() {
            continue;
        }
        let section = settings::section().title(group.name());
        all = all.push(services.fold(section, |section, s| section.add(service_item(page, *s, editable))));
    }
    Some(all.into())
}

fn service_item<'a>(page: &'a Page, service: Service, editable: bool) -> Element<'a, Message> {
    let mut control = widget::row::with_capacity(3).spacing(8).align_y(Alignment::Center);
    let add = |site: &str| (editable && service.app(site).is_some()).then(|| send(Change::Add(service, site.into())));
    match service.asks() {
        Asks::Nothing => control = control.push(button::standard("Add").on_press_maybe(add(""))),
        Asks::Account => {
            control = control
                .push(button::standard("Add for work or school").on_press_maybe(add(apps::WORK)))
                .push(button::standard("Add personal").on_press_maybe(add(apps::PERSONAL)));
        }
        Asks::Site => {
            let mut site = text_input("yoursite", &page.site).width(180);
            if editable {
                site = site.on_input(|s| send(Change::Site(s)));
            }
            if let Some(add) = add(&page.site) {
                site = site.on_submit(move |_| add.clone());
            }
            control = control
                .push(site)
                .push(text::body(".atlassian.net"))
                .push(button::standard("Add").on_press_maybe(add(&page.site)));
        }
    }
    settings::item::builder(service.name()).icon(service_icon(service, 1.0)).control(control).into()
}

fn add_website<'a>(page: &'a Page, editable: bool) -> Element<'a, Message> {
    let ready = editable && apps::website(&page.address, &page.website).is_some();
    let field = |hint: &'static str, text: &'a str, change: fn(String) -> Change| {
        let mut field = text_input(hint, text).width(260);
        if editable {
            field = field.on_input(move |s| send(change(s)));
        }
        if ready {
            field = field.on_submit(|_| send(Change::AddWebsite));
        }
        field
    };
    settings::section()
        .title("Add a website")
        .add(settings::item("Address", field("example.com", &page.address, Change::Address)))
        .add(settings::item("Name", field("Optional", &page.website, Change::Website)))
        .add(
            settings::item::builder("Any website, with a sign-in of its own")
                .description("It can't use your camera or microphone unless you allow it afterwards.")
                .control(button::standard("Add").on_press_maybe(ready.then(|| send(Change::AddWebsite)))),
        )
        .into()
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
