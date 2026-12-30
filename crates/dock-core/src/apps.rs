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
    /// Where its sign-in is kept. Apps with the same session share sign-ins.
    #[serde(alias = "profile")]
    pub session: String,
    /// Hosts that belong to this app: `host` or `*.host`, optionally with a path.
    pub hosts: Vec<String>,
    /// May use the camera, microphone and screen sharing.
    #[serde(default)]
    pub media: bool,
    /// Load on first use instead of at start-up.
    #[serde(default)]
    pub on_demand: bool,
    /// Show the app's desktop notifications.
    #[serde(default = "yes")]
    pub notifications: bool,
    /// Icon colour as `#rrggbb`.
    #[serde(default)]
    pub color: String,
}

fn yes() -> bool {
    true
}

/// The apps of a new installation.
pub fn defaults() -> Vec<App> {
    [Service::Slack, Service::Gmail, Service::Calendar, Service::WhatsApp, Service::Meet]
        .into_iter()
        .filter_map(|s| s.app(""))
        .collect()
}

/// Problems with a list of apps, in words the user can act on. Empty when it's fine.
pub fn problems(apps: &[App]) -> Vec<String> {
    let mut out = Vec::new();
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
        if !is_slug(&app.session) {
            out.push(format!("{name}: session must use only a–z, 0–9 and dashes"));
        }
        if !Url::parse(&app.url).is_ok_and(|u| u.scheme() == "https") {
            out.push(format!("{name}: url must be a full https:// address"));
        }
    }
    out
}

pub fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether a page at `origin` may use the camera, microphone and screen sharing.
pub fn may_use_media<'a>(apps: impl IntoIterator<Item = &'a App>, origin: &str) -> bool {
    Url::parse(origin).is_ok_and(|url| {
        url.scheme() == "https" && apps.into_iter().any(|a| a.media && links::matches_any(&url, &a.hosts))
    })
}

/// The next eligible index from `current`, wrapping round; `None` if there's no other.
pub fn next_eligible(current: usize, forward: bool, eligible: &[bool]) -> Option<usize> {
    let n = eligible.len();
    (1..n).map(|step| (current + if forward { step } else { n - step }) % n).find(|i| eligible[*i])
}

/// A service that can be added by name, with its official icon built in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Slack,
    Gmail,
    Calendar,
    Meet,
    WhatsApp,
    Jira,
}

impl Service {
    pub const ALL: [Self; 6] = [Self::Slack, Self::Gmail, Self::Calendar, Self::Meet, Self::WhatsApp, Self::Jira];

    pub fn name(self) -> &'static str {
        match self {
            Self::Slack => "Slack",
            Self::Gmail => "Gmail",
            Self::Calendar => "Calendar",
            Self::Meet => "Meet",
            Self::WhatsApp => "WhatsApp",
            Self::Jira => "Jira",
        }
    }

    /// Every customer has their own address, so adding it takes a site name.
    pub fn needs_site(self) -> bool {
        self == Self::Jira
    }

    /// Its app, as it's first added. `site` is what the user typed as their site, for
    /// services that need one; `None` if it can't be a site.
    pub fn app(self, site: &str) -> Option<App> {
        let site = if self.needs_site() { jira_site(site)? } else { String::new() };
        let (url, session, hosts, color): (_, _, &[&str], _) = match self {
            Self::Slack => ("https://app.slack.com/client", "slack", &["slack.com", "*.slack.com"], "#611f69"),
            Self::Gmail => ("https://mail.google.com/mail/", "google", &["mail.google.com"], "#c5372c"),
            Self::Calendar => ("https://calendar.google.com/calendar/r", "google", &["calendar.google.com"], "#1a66d0"),
            Self::Meet => ("https://meet.google.com/", "google", &["meet.google.com"], "#00796b"),
            Self::WhatsApp => ("https://web.whatsapp.com/", "whatsapp", &["web.whatsapp.com"], "#127a45"),
            Self::Jira => ("", "atlassian", &[], "#1868db"),
        };
        let mut app = App {
            id: self.name().to_lowercase(),
            name: self.name().into(),
            url: url.into(),
            session: session.into(),
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
            media: matches!(self, Self::Slack | Self::Meet),
            on_demand: self == Self::Meet,
            notifications: true,
            color: color.into(),
        };
        if self == Self::Jira {
            app.url = format!("https://{site}.atlassian.net/jira");
            app.hosts = vec![format!("{site}.atlassian.net")];
        }
        Some(app)
    }
}

/// The site name in what the user typed: `acme`, `acme.atlassian.net` or any address there.
fn jira_site(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    let host = typed.trim_start_matches("https://").trim_start_matches("http://").split('/').next()?;
    let site = host.strip_suffix(".atlassian.net").unwrap_or(host);
    (is_slug(site) && !site.starts_with('-') && !site.ends_with('-')).then(|| site.to_string())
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
        ("*.atlassian.net", Service::Jira),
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
    fn defaults_are_valid_and_google_apps_share_a_sign_in() {
        let apps = defaults();
        assert_eq!(problems(&apps), Vec::<String>::new());
        let google = apps.iter().filter(|a| a.session == "google").count();
        assert_eq!(google, 3);
        assert!(apps.iter().all(|a| rgb(&a.color).is_some()));
    }

    #[test]
    fn reports_problems_by_name() {
        let mut apps = defaults();
        apps[1].url = "http://mail.google.com".into();
        apps[2].id = "slack".into();
        apps[3].session = "../x".into();
        assert_eq!(problems(&apps), [
            "Gmail: url must be a full https:// address",
            "Calendar: id \"slack\" is used twice",
            "WhatsApp: session must use only a–z, 0–9 and dashes",
        ]);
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
        assert!(Service::ALL.iter().all(|s| service(&s.app("acme").unwrap().url) == Some(*s)));
    }

    #[test]
    fn jira_sites_come_in_many_forms() {
        for typed in ["acme", " Acme ", "acme.atlassian.net", "https://acme.atlassian.net/jira/your-work?x=1"] {
            let app = Service::Jira.app(typed).unwrap();
            assert_eq!(app.url, "https://acme.atlassian.net/jira", "{typed}");
            assert_eq!(app.hosts, ["acme.atlassian.net"]);
        }
        for typed in ["", "  ", "acme.example.com", "a b", "-acme", "acme@evil.example/", "acme.atlassian.net.evil.example"] {
            assert_eq!(Service::Jira.app(typed), None, "{typed}");
        }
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
