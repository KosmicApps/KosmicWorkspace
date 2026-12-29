//! Drives the app for automated checks (`--features script`). `COSMIC_WORKSPACE_SCRIPT` holds
//! steps separated by `;`, each waiting first: `1500 shot /tmp/a.ppm; 200 key 2`.
//! Pictures are of the app's own window only.

use std::time::Duration;

use cosmic::app::Core;
use cosmic::iced::futures::{Stream, StreamExt, stream};
use cosmic::iced::window;
use cosmic::{Application, Task};
use dock_core::shortcuts::{self, Mods};

use crate::shell::{Dock, Message};

#[derive(Debug, Clone)]
pub enum Step {
    /// Ctrl plus this key; `shift+` in front adds Shift.
    Key(String),
    Send(Message2),
    Js(String),
    Shot(String),
    State(String),
}

#[derive(Debug, Clone)]
pub enum Message2 {
    Escape,
    Enter,
    Type(String),
}

pub fn steps() -> impl Stream<Item = Step> {
    let script = std::env::var("COSMIC_WORKSPACE_SCRIPT").unwrap_or_default();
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
        "enter" => Step::Send(Message2::Enter),
        "type" => Step::Send(Message2::Type(rest)),
        _ => {
            eprintln!("script: unknown step {s:?}");
            return None;
        }
    };
    Some((ms, step))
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
        Step::Send(Message2::Enter) => dock.update(Message::Enter),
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
