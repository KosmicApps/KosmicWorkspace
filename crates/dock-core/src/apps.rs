//! The list of web apps in the sidebar.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::links;

/// One web app. Stored in the config file, so new fields need a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    /// Short unique name used in saved state: lower-case letters, digits and dashes.
    pub id: String,
    pub name: String,
    pub url: String,
    /// Browser profile. Apps with the same profile share sign-ins.
    pub profile: String,
    /// Hosts that belong to this app: `host` or `*.host`, optionally with a path.
    pub hosts: Vec<String>,
    /// May use the camera, microphone and screen sharing.
    #[serde(default)]
    pub media: bool,
    /// Load on first use instead of at start-up.
    #[serde(default)]
    pub on_demand: bool,
    /// Icon colour as `#rrggbb`.
    #[serde(default)]
    pub color: String,
}

/// Written to the config file on first run.
pub fn defaults() -> Vec<App> {
    let app = |id: &str, name: &str, url: &str, profile: &str, hosts: &[&str], color: &str| App {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        profile: profile.into(),
        hosts: hosts.iter().map(|h| h.to_string()).collect(),
        media: false,
        on_demand: false,
        color: color.into(),
    };
    vec![
        App {
            media: true,
            ..app("slack", "Slack", "https://app.slack.com/client", "slack", &["slack.com", "*.slack.com"], "#611f69")
        },
        app("gmail", "Gmail", "https://mail.google.com/mail/", "google", &["mail.google.com"], "#c5372c"),
        app("calendar", "Calendar", "https://calendar.google.com/calendar/r", "google", &["calendar.google.com"], "#1a66d0"),
        app("whatsapp", "WhatsApp", "https://web.whatsapp.com/", "whatsapp", &["web.whatsapp.com"], "#127a45"),
        App {
            media: true,
            on_demand: true,
            ..app("meet", "Meet", "https://meet.google.com/", "google", &["meet.google.com"], "#00796b")
        },
    ]
}

/// Problems with a list of apps, in words the user can act on. Empty when it's fine.
pub fn problems(apps: &[App]) -> Vec<String> {
    let mut out = Vec::new();
    if apps.is_empty() {
        out.push("there are no apps in the list".to_string());
    }
    let mut ids = HashSet::new();
    for app in apps {
        let name = if app.name.is_empty() { &app.id } else { &app.name };
        if !is_slug(&app.id) {
            out.push(format!("{name}: id must use only a–z, 0–9 and dashes"));
        } else if !ids.insert(&app.id) {
            out.push(format!("{name}: id \"{}\" is used twice", app.id));
        }
        if app.name.is_empty() {
            out.push(format!("{name}: name is empty"));
        }
        if !is_slug(&app.profile) {
            out.push(format!("{name}: profile must use only a–z, 0–9 and dashes"));
        }
        if !Url::parse(&app.url).is_ok_and(|u| u.scheme() == "https") {
            out.push(format!("{name}: url must be a full https:// address"));
        }
    }
    out
}

fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether a page at `origin` may use the camera, microphone and screen sharing.
pub fn may_use_media(apps: &[App], origin: &str) -> bool {
    Url::parse(origin).is_ok_and(|url| {
        url.scheme() == "https" && apps.iter().any(|a| a.media && links::matches_any(&url, &a.hosts))
    })
}

/// The next eligible index from `current`, wrapping round; `None` if there's no other.
pub fn next_eligible(current: usize, forward: bool, eligible: &[bool]) -> Option<usize> {
    let n = eligible.len();
    (1..n).map(|step| (current + if forward { step } else { n - step }) % n).find(|i| eligible[*i])
}

/// A service whose official icon is built in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Slack,
    Gmail,
    Calendar,
    WhatsApp,
    Meet,
}

/// The well-known service at a web address, whatever the app is called in the list.
pub fn service(url: &str) -> Option<Service> {
    let url = Url::parse(url).ok()?;
    [
        ("slack.com", Service::Slack),
        ("*.slack.com", Service::Slack),
        ("mail.google.com", Service::Gmail),
        ("calendar.google.com", Service::Calendar),
        ("web.whatsapp.com", Service::WhatsApp),
        ("meet.google.com", Service::Meet),
    ]
    .into_iter()
    .find_map(|(host, service)| links::matches(&url, host).then_some(service))
}

/// Parses `#rrggbb`.
pub fn rgb(color: &str) -> Option<[u8; 3]> {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_google_apps_share_a_profile() {
        let apps = defaults();
        assert_eq!(problems(&apps), Vec::<String>::new());
        let google = apps.iter().filter(|a| a.profile == "google").count();
        assert_eq!(google, 3);
        assert!(apps.iter().all(|a| rgb(&a.color).is_some()));
    }

    #[test]
    fn reports_problems_by_name() {
        let mut apps = defaults();
        apps[1].url = "http://mail.google.com".into();
        apps[2].id = "slack".into();
        apps[3].profile = "../x".into();
        assert_eq!(problems(&apps), [
            "Gmail: url must be a full https:// address",
            "Calendar: id \"slack\" is used twice",
            "WhatsApp: profile must use only a–z, 0–9 and dashes",
        ]);
        assert_eq!(problems(&[]).len(), 1);
    }

    #[test]
    fn only_media_apps_get_the_camera() {
        let apps = defaults();
        assert!(may_use_media(&apps, "https://meet.google.com/"));
        assert!(may_use_media(&apps, "https://app.slack.com"));
        assert!(!may_use_media(&apps, "https://mail.google.com/"));
        assert!(!may_use_media(&apps, "https://meet.google.com.evil.example/"));
        assert!(!may_use_media(&apps, "http://meet.google.com/"));
        assert!(!may_use_media(&apps, ""));
    }

    #[test]
    fn services_are_known_by_address() {
        let found: Vec<_> = defaults().iter().map(|a| service(&a.url)).collect();
        let all = [Service::Slack, Service::Gmail, Service::Calendar, Service::WhatsApp, Service::Meet];
        assert_eq!(found, all.map(Some));
        assert_eq!(service("https://acme.slack.com/"), Some(Service::Slack));
        assert_eq!(service("https://mail.google.com/mail/u/1/"), Some(Service::Gmail));
        assert_eq!(service("https://drive.google.com/"), None);
        assert_eq!(service("https://notslack.com/"), None);
        assert_eq!(service("https://meet.google.com.evil.example/"), None);
        assert_eq!(service(""), None);
    }

    #[test]
    fn cycling_skips_and_wraps() {
        assert_eq!(next_eligible(0, true, &[true, false, true]), Some(2));
        assert_eq!(next_eligible(2, true, &[true, false, true]), Some(0));
        assert_eq!(next_eligible(0, false, &[true, true, false]), Some(1));
        assert_eq!(next_eligible(0, true, &[true, false]), None);
        assert_eq!(next_eligible(0, true, &[true]), None);
    }

    #[test]
    fn colours() {
        assert_eq!(rgb("#ff0080"), Some([255, 0, 128]));
        assert_eq!(rgb("red"), None);
        assert_eq!(rgb("#ggg000"), None);
    }
}
