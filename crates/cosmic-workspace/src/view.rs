//! What the window looks like.

use cosmic::cosmic_theme::Density;
use cosmic::iced::widget::{opaque, stack};
use cosmic::iced::{Alignment, Background, Border, Color, Length, mouse};
use cosmic::widget::{self, button, container, dropdown, icon, text, text_input, tooltip};
use cosmic::{Element, theme};
use dock_core::apps::{self, App, Service};
use dock_web::{DialogKind, PageDialog, ShareKind, WebView, widget::web_view};
use url::Url;

use crate::settings;
use crate::shell::{Dock, Message, Slot, is_shortcut};

const SIDEBAR: f32 = 64.0;
/// Space to the right of the page, on top of the 8 px COSMIC adds itself.
const GAP: u16 = 8;
const TILE: f32 = 32.0;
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
    let mut bar = widget::row::with_capacity(dock.slots.len() + 3)
        .spacing(4)
        .align_y(Alignment::Center)
        .push((names.len() > 1).then(|| dropdown(names, profile, Message::Profile)));
    for (i, slot) in dock.slots.iter().enumerate().filter(|(_, s)| s.media.camera || s.media.mic) {
        bar = bar.push(media_indicator(i, slot, dock.full_name(slot)));
    }
    let bar = bar
        .push(widget::space::horizontal())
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

/// `n` is its place in the sidebar and `i` in `slots`.
fn app_button(n: usize, i: usize, slot: &Slot, active: bool) -> Element<'_, Message> {
    // Faded until it's loaded.
    let alpha = if slot.view.is_some() { 1.0 } else { 0.5 };
    // The corner is where badges go. For now it says an app is waiting for an answer.
    let dot = (!active && slot.is_asking()).then(|| {
        container(filled(10.0, 10.0, 5.0, |t| t.cosmic().accent_color().into()))
            .align_x(Alignment::End)
            .width(TILE)
    });
    let button = button::custom(stack![tile(&slot.app, alpha)].push(dot))
        .padding(8)
        .class(theme::Button::Icon)
        .selected(active)
        .on_press(Message::Activate(i));
    let marker: Element<'_, Message> = if active {
        filled(4.0, 24.0, 2.0, |t| t.cosmic().accent_color().into())
    } else {
        widget::space::horizontal().width(4.0).into()
    };
    let tip = if n < 9 { format!("{} (Ctrl+{})", slot.app.name, n + 1) } else { slot.app.name.clone() };
    widget::row::with_capacity(3)
        .width(SIDEBAR)
        .align_y(Alignment::Center)
        .push(marker)
        .push(container(tooltip(button, text::body(tip), tooltip::Position::Right)).center_x(Length::Fill))
        .push(widget::space::horizontal().width(4.0))
        .into()
}

/// An app's icon.
pub fn tile<'a>(app: &App, alpha: f32) -> Element<'a, Message> {
    match apps::service(&app.url) {
        Some(service) => service_icon(service, alpha),
        None => letter_tile(app, alpha),
    }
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

fn page<'a>(dock: &'a Dock, slot: &'a Slot) -> Element<'a, Message> {
    let view = slot.view.as_ref();
    let radius = page_radius();
    let (cursor, caret) = view.map_or((mouse::Interaction::Idle, None), |v| (v.cursor(), v.ime_caret()));
    let web = web_view(view.map(WebView::surface), cursor, caret, Message::Input)
        .radius(radius)
        .focused(dock.page_has_keyboard())
        .reserve_keys(is_shortcut);

    let painted = view.is_some_and(|v| v.frames_painted() > 0);
    let loading = (!painted).then(|| {
        container(text::body(format!("Opening {}…", slot.app.name)))
            .center(Length::Fill)
            .class(rounded(radius, |t| t.cosmic().primary(false).base.into()))
    });
    let question = if slot.share.is_some() {
        Some(share_dialog(&slot.app.name))
    } else {
        view.and_then(WebView::dialog).map(|d| page_dialog(d, &dock.answer, dock.answer_id.clone()))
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
        .push(dock.notice.as_ref().map(|n| notice(n)))
        .push(question)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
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
