//! What the window looks like.

use cosmic::cosmic_theme::Density;
use cosmic::iced::keyboard::key::Named;
use cosmic::iced::keyboard::Key;
use cosmic::iced::widget::{opaque, stack};
use cosmic::iced::{Alignment, Background, Border, Color, Length, mouse};
use cosmic::widget::menu::key_bind::{KeyBind, Modifier};
use cosmic::widget::{self, button, container, dropdown, icon, menu, text, text_input, tooltip};
use cosmic::{Element, theme};
use dock_core::apps::{self, App, Service};
use dock_core::unread::Unread;
use dock_web::{DialogKind, PageDialog, ShareKind, WebView, widget::web_view};
use url::Url;

use crate::settings;
use crate::shell::{Dock, Message, Slot, is_shortcut};

const SIDEBAR: f32 = 64.0;
/// Space to the right of the page, on top of the 8 px COSMIC adds itself.
const GAP: u16 = 8;
const TILE: f32 = 32.0;
/// Room for an icon with its unread count over the corner.
const ICON_BOX: f32 = 44.0;
/// Longest dialog text shown, so its buttons stay on screen.
const MESSAGE_LIMIT: usize = 600;

pub fn window(dock: &Dock) -> Element<'_, Message> {
    let mut sidebar = widget::column::with_capacity(dock.slots.len()).spacing(8).align_x(Alignment::Center);
    for (n, (i, slot)) in dock.sidebar().enumerate() {
        sidebar = sidebar.push(app_button(n, i, slot, dock.settings.is_none() && Some(i) == dock.active));
    }
    let front = match (&dock.settings, dock.current()) {
        (Some(page), _) => settings::view(dock, page),
        (None, Some(slot)) => page(dock, slot),
        (None, None) => empty(dock),
    };
    widget::row::with_capacity(2)
        .push(widget::scrollable(sidebar.width(SIDEBAR)).width(SIDEBAR).height(Length::Fill))
        .push(
            widget::column::with_capacity(2)
                .push(container(front).padding([0, GAP, 0, 0]).width(Length::Fill).height(Length::Fill))
                .push(status_bar(dock)),
        )
        .into()
}

/// The strip below the page.
fn status_bar(dock: &Dock) -> Element<'_, Message> {
    let store = &dock.store;
    let names: Vec<String> = store.profiles.iter().map(|p| p.name.clone()).collect();
    let profile = store.profiles.iter().position(|p| p.id == store.state.profile);
    let cog = button::icon(icon::from_name("emblem-system-symbolic"))
        .selected(dock.settings.is_some())
        .on_press(Message::ToggleSettings);
    // For the app in front.
    let app = dock.active.filter(|_| dock.settings.is_none()).and_then(|i| Some((i, dock.slots.get(i)?)));
    let home = button::icon(icon::from_name("go-home-symbolic"))
        .on_press_maybe(app.filter(|(_, s)| s.can_go_home()).map(|(i, _)| Message::GoHome(i)));
    let sleep = button::icon(icon::from_name("weather-clear-night-symbolic"))
        .on_press_maybe(app.filter(|(_, s)| s.can_sleep()).map(|(i, _)| Message::Sleep(i)));
    let mut bar = widget::row::with_capacity(dock.slots.len() + 5)
        .spacing(4)
        .align_y(Alignment::Center)
        .push((names.len() > 1).then(|| dropdown(names, profile, Message::Profile)));
    let elsewhere = dock.unread_elsewhere();
    if !elsewhere.is_empty() {
        let dot = container(filled(10.0, 10.0, 5.0, |t| t.cosmic().accent_color().into())).padding([4, 6]);
        bar = bar.push(tooltip(dot, text::body(format!("Unread in {}", elsewhere.join(", "))), tooltip::Position::Top));
    }
    for (i, slot) in dock.slots.iter().enumerate().filter(|(_, s)| s.media.camera || s.media.mic) {
        bar = bar.push(media_indicator(i, slot, dock.full_name(slot)));
    }
    let saving = dock.saving.borrow().names();
    let bar = bar
        .push(match saving.as_slice() {
            [] => None,
            [one] => Some(format!("Downloading {}", shortened(one, 40))),
            all => Some(format!("Downloading {} files", all.len())),
        }.map(|t| container(text::body(t)).padding([0, 10])))
        .push(widget::space::horizontal())
        .push(tooltip(home, text::body(HOME), tooltip::Position::Top))
        .push(tooltip(sleep, text::body(SLEEP), tooltip::Position::Top))
        .push(tooltip(cog, text::body("Settings"), tooltip::Position::Top));
    container(bar)
        .padding([0, GAP, 0, 0])
        .width(Length::Fill)
        .center_y(Length::Fixed(bar_height(dock.is_maximized()).into()))
        .into()
}

/// Says an app is using the microphone or camera. A click goes to the app.
fn media_indicator(i: usize, slot: &Slot, name: String) -> Element<'_, Message> {
    let used = match (slot.media.mic, slot.media.camera) {
        (true, true) => "microphone and camera",
        (true, false) => "microphone",
        _ => "camera",
    };
    let symbol = |name: &'static str| {
        icon::from_name(name).size(16).icon().class(theme::Svg::custom(|t| widget::svg::Style {
            color: Some(t.cosmic().accent_text_color().into()),
        }))
    };
    let row = widget::row::with_capacity(3)
        .spacing(6)
        .align_y(Alignment::Center)
        .push(slot.media.mic.then(|| symbol("audio-input-microphone-symbolic")))
        .push(slot.media.camera.then(|| symbol("camera-web-symbolic")))
        .push(text::body(name.clone()));
    let button = button::custom(row).padding([4, 10]).class(theme::Button::Text).on_press(Message::Activate(i));
    tooltip(button, text::body(format!("{name} is using your {used}")), tooltip::Position::Top).into()
}

/// The status bar is as tall as COSMIC's title bar, so the page sits evenly between the
/// two. Heights are from libcosmic's `header_bar`,
/// which leaves out the window's 1 px border unless it's maximised.
fn bar_height(maximized: bool) -> u16 {
    let height = match cosmic::config::header_size() {
        Density::Compact => 40,
        Density::Standard | Density::Spacious => 48,
    };
    if maximized { height } else { height - 1 }
}

/// What's in an icon's right-click menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IconMenu {
    GoHome(usize),
    Sleep(usize),
}

const HOME: &str = "Go to home page";
const SLEEP: &str = "Sleep";

impl menu::Action for IconMenu {
    type Message = Message;

    fn message(&self) -> Message {
        match *self {
            Self::GoHome(i) => Message::GoHome(i),
            Self::Sleep(i) => Message::Sleep(i),
        }
    }
}

/// `n` is its place in the sidebar and `i` in `slots`.
fn app_button(n: usize, i: usize, slot: &Slot, active: bool) -> Element<'_, Message> {
    // Faded until it's loaded.
    let alpha = if slot.view.is_some() { 1.0 } else { 0.5 };
    // Waiting for an answer.
    let dot = (!active && slot.is_asking()).then(|| {
        container(filled(10.0, 10.0, 5.0, |t| t.cosmic().accent_color().into()))
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .width(ICON_BOX)
            .height(ICON_BOX)
    });
    let icon = container(tile(&slot.app, slot.icon.as_ref(), alpha)).center(ICON_BOX);
    let pill = unread_pill(slot.unread()).map(|pill| container(pill).align_x(Alignment::End).width(ICON_BOX).height(ICON_BOX));
    let button = button::custom(stack![icon].push(pill).push(dot))
        .padding(2)
        .class(theme::Button::Icon)
        .selected(active)
        .on_press(Message::Activate(i));
    let marker: Element<'_, Message> = if active {
        filled(4.0, 24.0, 2.0, |t| t.cosmic().accent_color().into())
    } else {
        widget::space::horizontal().width(4.0).into()
    };
    let mut tip = if n < 9 { format!("{} (Ctrl+{})", slot.app.name, n + 1) } else { slot.app.name.clone() };
    if slot.asleep {
        tip.push_str(", asleep");
    }
    match slot.unread() {
        Unread::None => {}
        Unread::Some => tip.push_str(", unread"),
        Unread::Count(n) => tip.push_str(&format!(", {n} unread")),
    }
    let item = |label, action, enabled| if enabled { menu::Item::Button(label, None, action) } else { menu::Item::ButtonDisabled(label, None, action) };
    let items = vec![item(HOME, IconMenu::GoHome(i), slot.can_go_home()), item(SLEEP, IconMenu::Sleep(i), slot.can_sleep())];
    let keys = active.then(|| (KeyBind { modifiers: vec![Modifier::Alt], key: Key::Named(Named::Home) }, IconMenu::GoHome(i)));
    let button = tooltip(button, text::body(tip), tooltip::Position::Right);
    let button = widget::context_menu(button, Some(menu::items(&keys.into_iter().collect(), items)));
    widget::row::with_capacity(3)
        .width(SIDEBAR)
        .align_y(Alignment::Center)
        .push(marker)
        .push(container(button).center_x(Length::Fill))
        .push(widget::space::horizontal().width(4.0))
        .into()
}

/// How much is unread, or a dot if there's no telling. The ring keeps it apart from the icon.
fn unread_pill<'a>(unread: Unread) -> Option<Element<'a, Message>> {
    let ring = |theme: &cosmic::Theme, radius: f32| Border {
        color: theme.cosmic().background(false).base.into(),
        width: 2.0,
        radius: radius.into(),
    };
    let style = move |radius: f32| {
        theme::Container::custom(move |theme| container::Style {
            background: Some(Background::Color(theme.cosmic().accent_color().into())),
            text_color: Some(theme.cosmic().on_accent_color().into()),
            border: ring(theme, radius),
            ..Default::default()
        })
    };
    let pill: Element<'_, Message> = match unread {
        Unread::None => return None,
        Unread::Some => container(widget::space::horizontal()).width(14).height(14).class(style(7.0)).into(),
        Unread::Count(_) => {
            let label = text::body(unread.label()).size(11).line_height(cosmic::iced::core::text::LineHeight::Absolute(14.0.into()));
            // Round for one digit, and wider for more.
            container(container(label).padding([0, 3])).center_y(20).padding([0, 3]).class(style(10.0)).into()
        }
    };
    Some(pill)
}

/// An app's icon: the service's own, or the website's (`own`) if it has been seen.
pub fn tile<'a>(app: &App, own: Option<&widget::image::Handle>, alpha: f32) -> Element<'a, Message> {
    match (apps::service(&app.url), own) {
        (Some(service), _) => service_icon(service, alpha),
        (None, Some(icon)) => widget::image(icon.clone()).width(TILE).height(TILE).border_radius([6.0; 4]).opacity(alpha).into(),
        (None, None) => letter_tile(app, alpha),
    }
}

fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.into() } else { text.chars().take(most - 1).chain(['…']).collect() }
}

/// The service's own logo, in its own colours. Sources are in `icons/README.md`.
pub fn service_icon<'a>(service: Service, alpha: f32) -> Element<'a, Message> {
    let svg: &'static [u8] = match service {
        Service::Slack => include_bytes!("../icons/slack.svg"),
        Service::Gmail => include_bytes!("../icons/gmail.svg"),
        Service::Calendar => include_bytes!("../icons/calendar.svg"),
        Service::WhatsApp => include_bytes!("../icons/whatsapp.svg"),
        Service::Meet => include_bytes!("../icons/meet.svg"),
        Service::Jira => include_bytes!("../icons/jira.svg"),
        Service::Teams => include_bytes!("../icons/teams.svg"),
        Service::Discord => include_bytes!("../icons/discord.svg"),
        Service::Telegram => include_bytes!("../icons/telegram.svg"),
        Service::Drive => include_bytes!("../icons/drive.svg"),
        Service::GoogleChat => include_bytes!("../icons/google-chat.svg"),
        Service::Outlook => include_bytes!("../icons/outlook.svg"),
        Service::Confluence => include_bytes!("../icons/confluence.svg"),
        // GitHub has one for each background.
        Service::GitHub if theme::active().cosmic().is_dark => include_bytes!("../icons/github-dark.svg"),
        Service::GitHub => include_bytes!("../icons/github.svg"),
        Service::Linear => include_bytes!("../icons/linear.svg"),
        Service::Notion => include_bytes!("../icons/notion.svg"),
    };
    widget::svg(widget::svg::Handle::from_memory(svg)).width(TILE).height(TILE).opacity(alpha).into()
}

/// Stands in for apps without a built-in icon.
fn letter_tile<'a>(app: &App, alpha: f32) -> Element<'a, Message> {
    let [r, g, b] = apps::rgb(&app.color).unwrap_or([0x60, 0x60, 0x60]);
    let color = Color::from_rgba8(r, g, b, alpha);
    let letter = app.name.chars().next().unwrap_or('?').to_uppercase().to_string();
    container(text::heading(letter).class(theme::Text::Color(Color::WHITE)))
        .center_x(TILE)
        .center_y(TILE)
        .class(theme::Container::custom(move |theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: theme.cosmic().corner_radii.radius_s.into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}

fn filled<'a>(width: f32, height: f32, radius: f32, color: fn(&cosmic::Theme) -> Color) -> Element<'a, Message> {
    container(widget::space::horizontal())
        .width(width)
        .height(height)
        .class(theme::Container::custom(move |theme| container::Style {
            background: Some(Background::Color(color(theme))),
            border: Border { radius: radius.into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}

/// The same rounding COSMIC gives windows.
pub fn page_radius() -> f32 {
    let radius = theme::active().cosmic().corner_radii.radius_s[0];
    if radius < 4.0 { radius } else { radius + 4.0 }
}

/// What a profile without apps shows.
fn empty(dock: &Dock) -> Element<'_, Message> {
    let name = dock.store.profile(&dock.store.state.profile).map_or("This profile", |p| &p.name);
    let hint = widget::column::with_capacity(2)
        .spacing(16)
        .align_x(Alignment::Center)
        .push(text::title4(format!("{name} has no services yet")))
        .push(button::suggested("Add a service").on_press(Message::ToggleSettings));
    let card = container(hint).center(Length::Fill).class(rounded(page_radius(), |t| t.cosmic().primary(false).base.into()));
    stack![card].push(dock.notice.as_ref().map(|n| notice(n))).width(Length::Fill).height(Length::Fill).into()
}

/// What an app that was put to sleep shows until it's woken.
fn asleep<'a>(dock: &Dock, slot: &'a Slot) -> Element<'a, Message> {
    widget::column::with_capacity(3)
        .spacing(16)
        .align_x(Alignment::Center)
        .push(tile(&slot.app, slot.icon.as_ref(), 0.5))
        .push(text::title4(format!("{} is asleep", slot.app.name)))
        .push(button::suggested("Wake").on_press_maybe(dock.active.map(Message::Activate)))
        .into()
}

fn page<'a>(dock: &'a Dock, slot: &'a Slot) -> Element<'a, Message> {
    let view = slot.view.as_ref();
    let radius = page_radius();
    let (cursor, caret) = view.map_or((mouse::Interaction::Idle, None), |v| (v.cursor(), v.ime_caret()));
    let web = web_view(view.map(WebView::surface), cursor, caret, Message::Input)
        .radius(radius)
        .focused(dock.page_has_keyboard())
        .reserve_keys(is_shortcut);

    if slot.asleep {
        let card = container(asleep(dock, slot)).center(Length::Fill).class(rounded(radius, |t| t.cosmic().primary(false).base.into()));
        return stack![card].push(dock.notice.as_ref().map(|n| notice(n))).width(Length::Fill).height(Length::Fill).into();
    }
    let painted = view.is_some_and(|v| v.frames_painted() > 0);
    let loading = (!painted).then(|| {
        container(text::body(format!("Opening {}…", slot.app.name)))
            .center(Length::Fill)
            .class(rounded(radius, |t| t.cosmic().primary(false).base.into()))
    });
    let question = if slot.share.is_some() {
        Some(share_dialog(&slot.app.name))
    } else {
        slot.front().and_then(WebView::dialog).map(|d| page_dialog(d, &dock.answer, dock.answer_id.clone()))
    };
    let question = question.map(|dialog| {
        opaque(
            container(dialog)
                .center(Length::Fill)
                .padding(16)
                .class(rounded(radius, |_| Color::from_rgba(0.0, 0.0, 0.0, 0.5))),
        )
    });
    stack![]
        .push(loading)
        .push(web)
        .push(dock.find.as_ref().map(|text| find_bar(dock, text)))
        .push(slot.popup.as_ref().map(|popup| popup_window(dock, popup, radius)))
        .push(dock.notice.as_ref().map(|n| notice(n)))
        .push(question)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// A window the page opened, over the page. Its address is there because people type
/// passwords in these.
fn popup_window<'a>(dock: &'a Dock, popup: &'a WebView, radius: f32) -> Element<'a, Message> {
    let host = Url::parse(&popup.address()).ok().and_then(|u| {
        let host = u.host_str()?.to_string();
        Some(if u.scheme() == "https" { host } else { format!("{host} (not secure)") })
    });
    let (width, height) = popup.size();
    let bar = widget::row::with_capacity(2)
        .align_y(Alignment::Center)
        .push(container(text::heading(host.unwrap_or_else(|| "Opening…".into()))).padding([0, 8]).width(Length::Fill))
        .push(button::icon(icon::from_name("window-close-symbolic")).on_press(Message::PopupClose));
    let web = web_view(Some(popup.surface()), popup.cursor(), popup.ime_caret(), Message::PopupInput)
        .radius(radius)
        .focused(dock.page_has_keyboard())
        .reserve_keys(is_shortcut);
    let window = widget::column::with_capacity(2)
        .spacing(8)
        .width(width as f32)
        .push(bar)
        .push(container(web).width(width as f32).height(height as f32));
    let window = opaque(container(window).padding(8).class(theme::Container::Dialog(false)));
    opaque(
        container(widget::scrollable(window))
            .center(Length::Fill)
            .class(rounded(radius, |_| Color::from_rgba(0.0, 0.0, 0.0, 0.5))),
    )
}

pub fn rounded<'a>(radius: f32, color: fn(&cosmic::Theme) -> Color) -> theme::Container<'a> {
    theme::Container::custom(move |theme| container::Style {
        background: Some(Background::Color(color(theme))),
        border: Border { radius: radius.into(), ..Default::default() },
        ..Default::default()
    })
}

fn find_bar<'a>(dock: &'a Dock, text: &'a str) -> Element<'a, Message> {
    let result = dock.current().and_then(|s| s.view.as_ref()).and_then(WebView::find_result).filter(|_| !text.is_empty());
    let count = result.map_or(String::new(), |r| format!("{} of {}", r.current, r.total));
    let small = |name: &'static str, message| button::icon(icon::from_name(name)).on_press(message);
    let bar = widget::row::with_capacity(5)
        .spacing(4)
        .align_y(Alignment::Center)
        .push(
            text_input("Find in page", text)
                .id(dock.find_id.clone())
                .on_input(Message::Find)
                .on_submit(|_| Message::FindNext { forward: true })
                .width(220),
        )
        .push(text::caption(count).width(64).align_x(Alignment::Center))
        .push(small("go-up-symbolic", Message::FindNext { forward: false }))
        .push(small("go-down-symbolic", Message::FindNext { forward: true }))
        .push(small("window-close-symbolic", Message::FindClose));
    let bar = opaque(container(bar).padding(8).class(theme::Container::Dialog(false)));
    container(bar).align_x(Alignment::End).width(Length::Fill).padding(12).into()
}

pub fn notice(message: &str) -> Element<'_, Message> {
    let row = widget::row::with_capacity(2)
        .spacing(12)
        .align_y(Alignment::Center)
        .push(text::body(message))
        .push(button::text("Dismiss").on_press(Message::DismissNotice));
    let card = opaque(container(row).padding(12).max_width(560).class(theme::Container::Dialog(false)));
    container(card).align_x(Alignment::Center).align_y(Alignment::End).width(Length::Fill).height(Length::Fill).padding(16).into()
}

fn share_dialog(name: &str) -> Element<'_, Message> {
    widget::dialog()
        .title(format!("Share your screen with {name}?"))
        .body("COSMIC asks which one next.")
        .primary_action(button::suggested("Entire screen").on_press(Message::Share(Some(ShareKind::Screen))))
        .secondary_action(button::standard("A window").on_press(Message::Share(Some(ShareKind::Window))))
        .tertiary_action(button::text("Cancel").on_press(Message::Share(None)))
        .into()
}

fn page_dialog<'a>(dialog: PageDialog, answer: &'a str, answer_id: widget::Id) -> Element<'a, Message> {
    let PageDialog { kind, origin, message } = dialog;
    let host = Url::parse(&origin).ok().and_then(|u| u.host_str().map(String::from));
    let says = format!("{} says", host.as_deref().unwrap_or("This page"));
    let mut body: String = message.chars().take(MESSAGE_LIMIT).collect();
    if body.len() < message.len() {
        body.push('…');
    }
    let yes = |label: &'static str| button::suggested(label).on_press(Message::DialogDone(true));
    let no = |label: &'static str| button::standard(label).on_press(Message::DialogDone(false));
    match kind {
        DialogKind::Alert => widget::dialog().title(says).body(body).primary_action(yes("OK")),
        DialogKind::Confirm => {
            widget::dialog().title(says).body(body).primary_action(yes("OK")).secondary_action(no("Cancel"))
        }
        DialogKind::Prompt(_) => widget::dialog()
            .title(says)
            .body(body)
            .control(
                text_input("", answer)
                    .id(answer_id)
                    .on_input(Message::Answer)
                    .on_submit(|_| Message::DialogDone(true)),
            )
            .primary_action(yes("OK"))
            .secondary_action(no("Cancel")),
        DialogKind::Leave { reload } => {
            let (title, go) = if reload { ("Reload this page?", "Reload") } else { ("Leave this page?", "Leave") };
            widget::dialog()
                .title(title)
                .body("Changes you made may not be saved.")
                .primary_action(yes(go))
                .secondary_action(no("Stay"))
        }
    }
    .into()
}

#[cfg(test)]
mod tests {
    use cosmic::iced::advanced::clipboard;
    use cosmic::iced::advanced::renderer::Headless;
    use cosmic::iced::{Event, Point, Size};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};

    use super::*;

    /// Right-clicks an icon, then clicks at `then`, and returns what that asks for.
    fn right_click(slot: &Slot, then: Point) -> Vec<Message> {
        let new = cosmic::Renderer::new(cosmic::font::default(), 14.0.into(), Some("tiny-skia"));
        let mut renderer = cosmic::iced::futures::executor::block_on(new).expect("a software renderer");
        let mut messages = Vec::new();
        let mut cache = Cache::new();
        let icon = Point::new(32.0, 20.0);
        for (at, button) in [(icon, mouse::Button::Right), (then, mouse::Button::Left)] {
            for event in [
                Event::Mouse(mouse::Event::CursorMoved { position: at }),
                Event::Mouse(mouse::Event::ButtonPressed(button)),
                Event::Mouse(mouse::Event::ButtonReleased(button)),
                Event::Window(cosmic::iced::window::Event::RedrawRequested(std::time::Instant::now())),
            ] {
                let size = Size::new(600.0, 400.0);
                let mut ui = UserInterface::build(app_button(0, 3, slot, true), size, cache, &mut renderer);
                let cursor = mouse::Cursor::Available(at);
                let _ = ui.update(&[event], cursor, &mut renderer, &mut clipboard::Null, &mut messages);
                cache = ui.into_cache();
            }
            let mut ui = UserInterface::build(app_button(0, 3, slot, true), Size::new(600.0, 400.0), cache, &mut renderer);
            let style = cosmic::iced::advanced::renderer::Style::default();
            let redraw = Event::Window(cosmic::iced::window::Event::RedrawRequested(std::time::Instant::now()));
            let _ = ui.update(&[redraw], mouse::Cursor::Available(at), &mut renderer, &mut clipboard::Null, &mut messages);
            ui.draw(&mut renderer, &theme::active(), &style, mouse::Cursor::Available(at));
            cache = ui.into_cache();
            if let Ok(to) = std::env::var("MENU_SHOT") {
                let rgba = renderer.screenshot(Size::new(600, 400), 1.0, Color::BLACK);
                let mut ppm = b"P6 600 400 255\n".to_vec();
                ppm.extend(rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
                std::fs::write(format!("{to}-{button:?}-{}.ppm", slot.media.mic), ppm).unwrap();
            }
        }
        messages
    }

    #[test]
    fn right_clicking_an_icon_offers_the_home_page_and_sleep() {
        let mut slot = Slot::new(Service::Drive.app("").unwrap(), "work".into());
        let item = Point::new(100.0, 45.0);
        let asked = right_click(&slot, item);
        assert!(matches!(asked.as_slice(), [Message::GoHome(3)]), "{asked:?}");
        // There's no page to close, so it's there but does nothing.
        assert!(!slot.can_sleep());
        assert!(right_click(&slot, Point::new(100.0, 80.0)).is_empty());
        assert!(right_click(&slot, Point::new(500.0, 350.0)).is_empty(), "clicking elsewhere closes it");
        slot.media.mic = true;
        assert!(right_click(&slot, item).is_empty(), "not during a call");
    }
}
