//! Drives the app for automated checks (`--features script`). `KOSMIC_WORKSPACE_SCRIPT` holds
//! steps separated by `;`, each waiting first: `1500 shot /tmp/a.ppm; 200 key 2`.
//! Pictures are of the app's own window only.

use std::time::Duration;

use cosmic::app::Core;
use cosmic::iced::futures::{Stream, StreamExt, stream};
use cosmic::iced::widget::scrollable;
use cosmic::iced::window;
use cosmic::{Application, Task};
use dock_core::apps::Service;
use dock_core::shortcuts::{self, Mods};
use dock_web::InputEvent;
use dock_web::input::MouseButton;

use crate::settings::{Change, Flag};
use crate::shell::{Dock, Message};

#[derive(Debug, Clone)]
pub enum Step {
    /// Ctrl plus this key; `shift+` in front adds Shift.
    Key(String),
    Send(Message2),
    Js(String),
    /// How far down the settings page to be, from 0 to 1.
    Scroll(f32),
    Shot(String),
    State(String),
}

#[derive(Debug, Clone)]
pub enum Message2 {
    Escape,
    ClosePopup,
    /// "Go to home page" in this app's right-click menu.
    GoHome(usize),
    /// "Sleep" in that menu.
    Sleep(usize),
    /// A click on this app's icon.
    Open(usize),
    Enter,
    Type(String),
    ToggleSettings,
    Profile(usize),
    /// A click at this place in the page.
    Click(i32, i32),
    /// A link from another program.
    Link(String),
    Settings(Change),
}

/// Whether settings, sign-ins and state are all kept in a temporary folder. A relative path
/// doesn't count: it's ignored, and the real folders would be used.
pub fn is_isolated() -> bool {
    ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"].iter().all(|name| {
        std::env::var_os(name).is_some_and(|dir| std::path::Path::new(&dir).starts_with(std::env::temp_dir()))
    })
}

pub fn steps() -> impl Stream<Item = Step> {
    let script = std::env::var("KOSMIC_WORKSPACE_SCRIPT").unwrap_or_default();
    let steps: Vec<(u64, Step)> = script.split(';').filter_map(|s| parse(s.trim())).collect();
    stream::iter(steps)
        .then(|(ms, step)| async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            step
        })
        .chain(stream::pending())
}

fn parse(s: &str) -> Option<(u64, Step)> {
    let mut parts = s.splitn(3, ' ');
    let ms = parts.next()?.parse().ok()?;
    let (verb, rest) = (parts.next()?, parts.next().unwrap_or_default().to_string());
    let step = match verb {
        "key" => Step::Key(rest),
        "js" => Step::Js(rest),
        "shot" => Step::Shot(rest),
        "state" => Step::State(rest),
        "escape" => Step::Send(Message2::Escape),
        "home" => Step::Send(Message2::GoHome(rest.parse().ok()?)),
        "sleep" => Step::Send(Message2::Sleep(rest.parse().ok()?)),
        "open" => Step::Send(Message2::Open(rest.parse().ok()?)),
        "scroll" => Step::Scroll(rest.parse().ok()?),
        "close-popup" => Step::Send(Message2::ClosePopup),
        "enter" => Step::Send(Message2::Enter),
        "settings" => Step::Send(Message2::ToggleSettings),
        "profile" => Step::Send(Message2::Profile(rest.parse().ok()?)),
        "click" => {
            let (x, y) = rest.split_once(' ')?;
            Step::Send(Message2::Click(x.parse().ok()?, y.parse().ok()?))
        }
        "link" => Step::Send(Message2::Link(rest)),
        "change" => Step::Send(Message2::Settings(change(&rest)?)),
        "type" => Step::Send(Message2::Type(rest)),
        _ => {
            eprintln!("script: unknown step {s:?}");
            return None;
        }
    };
    Some((ms, step))
}

/// A change on the settings page: `add jira=acme`, `media slack on`, `rename Home`…
fn change(s: &str) -> Option<Change> {
    let (verb, rest) = s.split_once(' ').unwrap_or((s, ""));
    let flag = |flag| {
        let (app, on) = rest.split_once(' ')?;
        Some(Change::Set { app: app.into(), flag, on: on == "on" })
    };
    Some(match verb {
        "new" => Change::NewProfile,
        "autostart" => Change::Autostart(rest == "on"),
        "pick" => Change::Pick(rest.parse().ok()?),
        "rename" => Change::Rename(rest.into()),
        "ask" => Change::AskDelete(true),
        "delete" => Change::Delete,
        "unfold" => Change::Unfold(rest.into()),
        "slack-links" => Change::SlackLinks(rest == "on"),
        "remove" => Change::Remove(rest.into()),
        "site" => Change::Site(rest.into()),
        "search" => Change::Search(rest.into()),
        // `add github`, `add jira=acme` or `add teams=personal`.
        "add" => {
            let (name, site) = rest.split_once('=').unwrap_or((rest, ""));
            Change::Add(Service::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name))?, site.into())
        }
        "address" => Change::Address(rest.into()),
        "website" => Change::Website(rest.into()),
        "add-website" => Change::AddWebsite,
        "up" => Change::Move { app: rest.into(), up: true },
        "down" => Change::Move { app: rest.into(), up: false },
        "downloads" => Change::Downloads((!rest.is_empty()).then(|| rest.into())),
        "sleep" => flag(Flag::AutoSleep)?,
        "unread" => flag(Flag::Unread)?,
        "media" => flag(Flag::Media)?,
        "start" => flag(Flag::AtStart)?,
        "notify" => flag(Flag::Notifications)?,
        "notifications" => Change::Notifications(rest == "on"),
        _ => return None,
    })
}

pub fn run(dock: &mut Dock, step: Step) -> Task<cosmic::Action<Message>> {
    match step {
        Step::Key(key) => {
            let (key, shift) = key.strip_prefix("shift+").map_or((key.as_str(), false), |k| (k, true));
            match shortcuts::action(key, Mods { control: true, shift, ..Mods::default() }) {
                Some(action) => dock.update(Message::Shortcut(action)),
                None => Task::none(),
            }
        }
        Step::Send(Message2::Escape) => dock.update(Message::Escape),
        Step::Send(Message2::ClosePopup) => dock.update(Message::PopupClose),
        Step::Scroll(y) => {
            let to = scrollable::RelativeOffset { x: None, y: Some(y) };
            scrollable::snap_to(crate::settings::PAGE.clone(), to)
        }
        Step::Send(Message2::GoHome(i)) => dock.update(Message::GoHome(i)),
        Step::Send(Message2::Sleep(i)) => dock.update(Message::Sleep(i)),
        Step::Send(Message2::Open(i)) => dock.update(Message::Activate(i)),
        Step::Send(Message2::Enter) => dock.update(Message::Enter),
        Step::Send(Message2::ToggleSettings) => dock.update(Message::ToggleSettings),
        Step::Send(Message2::Profile(i)) => dock.update(Message::Profile(i)),
        Step::Send(Message2::Click(x, y)) => Task::batch([true, false].map(|pressed| {
            let button = MouseButton::Left;
            dock.update(Message::Input(InputEvent::MouseButton { button, pressed, x, y, click_count: 1, modifiers: 0 }))
        })),
        Step::Send(Message2::Link(url)) => dock.open_link(&url),
        Step::Send(Message2::Settings(change)) => dock.update(Message::Settings(change)),
        Step::Send(Message2::Type(text)) => {
            let message = if dock.find.is_some() { Message::Find(text) } else { Message::Answer(text) };
            dock.update(message)
        }
        Step::Js(js) => {
            dock.run_js(&js);
            Task::none()
        }
        Step::State(label) => {
            println!("STATE {label}: {}", dock.describe());
            Task::none()
        }
        Step::Shot(path) => {
            let id = Core::main_window_id(dock.core()).unwrap_or(window::Id::RESERVED);
            window::screenshot(id).map(move |shot| {
                let mut ppm = format!("P6 {} {} 255\n", shot.size.width, shot.size.height).into_bytes();
                ppm.extend(shot.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]));
                if let Err(e) = std::fs::write(&path, ppm) {
                    eprintln!("script: {path}: {e}");
                }
                Message::Nothing.into()
            })
        }
    }
}
