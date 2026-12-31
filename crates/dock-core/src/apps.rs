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
    /// Show how much is unread on its icon.
    #[serde(default = "yes")]
    pub unread: bool,
    /// Close its page after a while in the background, to free memory.
    #[serde(default)]
    pub auto_sleep: bool,
    /// A website the user typed in, rather than one of [`Service::ALL`].
    #[serde(default)]
    pub custom: bool,
    /// Icon colour as `#rrggbb`.
    #[serde(default)]
    pub color: String,
}

impl App {
    /// The origins its own pages come from, as far as they're known by name.
    pub fn origins(&self) -> Vec<String> {
        let own = Url::parse(&self.url).ok().map(|u| u.origin().ascii_serialization());
        let named = self.hosts.iter().filter(|h| !h.contains(['*', '/'])).map(|h| format!("https://{h}"));
        let mut all: Vec<String> = own.into_iter().chain(named).collect();
        all.sort();
        all.dedup();
        all
    }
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
    Teams,
    Discord,
    Telegram,
    WhatsApp,
    Gmail,
    Calendar,
    Meet,
    Drive,
    GoogleChat,
    Outlook,
    Jira,
    Confluence,
    GitHub,
    Linear,
    Notion,
}

/// How services are grouped when choosing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Chat,
    Google,
    Email,
    Work,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Chat, Self::Google, Self::Email, Self::Work];

    pub fn name(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Google => "Google",
            Self::Email => "Email",
            Self::Work => "Work",
        }
    }
}

/// What has to be said when adding a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Nothing,
    /// The customer's own name at `atlassian.net`.
    Site,
    /// Whether it's for a work or a personal account, which have different addresses.
    Account,
}

/// The answers to [`Asks::Account`], as `site`.
pub const WORK: &str = "work";
pub const PERSONAL: &str = "personal";

struct Info {
    name: &'static str,
    /// The app's id. Saved, so it never changes.
    id: &'static str,
    group: Group,
    /// `{site}` stands for the customer's name.
    url: &'static str,
    session: &'static str,
    /// Pages that belong to it; see [`App::hosts`].
    hosts: &'static [&'static str],
    color: &'static str,
    media: bool,
    on_demand: bool,
}

impl Service {
    pub const ALL: [Self; 16] = [
        Self::Slack,
        Self::Teams,
        Self::Discord,
        Self::Telegram,
        Self::WhatsApp,
        Self::Gmail,
        Self::Calendar,
        Self::Meet,
        Self::Drive,
        Self::GoogleChat,
        Self::Outlook,
        Self::Jira,
        Self::Confluence,
        Self::GitHub,
        Self::Linear,
        Self::Notion,
    ];

    #[rustfmt::skip]
    fn info(self) -> Info {
        let info = |name, id, group, url, session, hosts, color| {
            Info { name, id, group, url, session, hosts, color, media: false, on_demand: false }
        };
        use Group::{Chat, Email, Google, Work};
        match self {
            Self::Slack => Info { media: true, ..info("Slack", "slack", Chat, "https://app.slack.com/client", "slack",
                &["slack.com", "*.slack.com"], "#611f69") },
            Self::Teams => Info { media: true, ..info("Teams", "teams", Chat, "https://teams.microsoft.com/v2/", "microsoft",
                &["teams.microsoft.com", "teams.cloud.microsoft", "teams.live.com"], "#4d55bd") },
            Self::Discord => Info { media: true, ..info("Discord", "discord", Chat, "https://discord.com/channels/@me", "discord",
                &["discord.com"], "#5865f2") },
            Self::Telegram => Info { media: true, ..info("Telegram", "telegram", Chat, "https://web.telegram.org/a/", "telegram",
                &["web.telegram.org"], "#279ad1") },
            Self::WhatsApp => info("WhatsApp", "whatsapp", Chat, "https://web.whatsapp.com/", "whatsapp",
                &["web.whatsapp.com"], "#127a45"),
            Self::Gmail => info("Gmail", "gmail", Google, "https://mail.google.com/mail/", "google",
                &["mail.google.com"], "#c5372c"),
            Self::Calendar => info("Calendar", "calendar", Google, "https://calendar.google.com/calendar/r", "google",
                &["calendar.google.com"], "#1a66d0"),
            Self::Meet => Info { media: true, on_demand: true, ..info("Meet", "meet", Google, "https://meet.google.com/", "google",
                &["meet.google.com"], "#00796b") },
            Self::Drive => Info { on_demand: true, ..info("Drive", "drive", Google, "https://drive.google.com/", "google",
                &["drive.google.com", "docs.google.com", "sheets.google.com", "slides.google.com", "drive.usercontent.google.com"], "#1a73e8") },
            Self::GoogleChat => Info { media: true, ..info("Google Chat", "google-chat", Google, "https://chat.google.com/", "google",
                &["chat.google.com", "mail.google.com/chat"], "#00893e") },
            Self::Outlook => info("Outlook", "outlook", Email, "https://outlook.office.com/mail/", "microsoft",
                &["outlook.office.com", "outlook.office365.com", "outlook.cloud.microsoft", "outlook.live.com"], "#0f6cbd"),
            Self::Jira => info("Jira", "jira", Work, "https://{site}.atlassian.net/jira", "atlassian",
                &["{site}.atlassian.net"], "#1868db"),
            Self::Confluence => Info { on_demand: true, ..info("Confluence", "confluence", Work, "https://{site}.atlassian.net/wiki", "atlassian",
                &["{site}.atlassian.net/wiki"], "#1868db") },
            Self::GitHub => Info { on_demand: true, ..info("GitHub", "github", Work, "https://github.com/", "github",
                &["github.com", "gist.github.com"], "#24292e") },
            Self::Linear => info("Linear", "linear", Work, "https://linear.app/login", "linear",
                &["linear.app"], "#5e6ad2"),
            Self::Notion => Info { on_demand: true, ..info("Notion", "notion", Work, "https://app.notion.com/login", "notion",
                &["app.notion.com", "www.notion.so", "notion.so"], "#37352f") },
        }
    }

    pub fn name(self) -> &'static str {
        self.info().name
    }

    pub fn group(self) -> Group {
        self.info().group
    }

    /// The sign-in it uses, before any profile's prefix.
    pub fn session(self) -> &'static str {
        self.info().session
    }

    pub fn asks(self) -> Asks {
        match self {
            Self::Jira | Self::Confluence => Asks::Site,
            Self::Teams | Self::Outlook => Asks::Account,
            _ => Asks::Nothing,
        }
    }

    /// Its app, as it's first added. `site` is the answer to what it [`asks`](Self::asks);
    /// `None` if it can't be one.
    pub fn app(self, site: &str) -> Option<App> {
        let info = self.info();
        let site = if self.asks() == Asks::Site { atlassian_site(site)? } else { site.to_string() };
        let url = match (self, site.as_str()) {
            (Self::Teams, PERSONAL) => "https://teams.live.com/v2/",
            (Self::Outlook, PERSONAL) => "https://outlook.live.com/mail/",
            _ => info.url,
        };
        let fill = |s: &str| s.replace("{site}", &site);
        Some(App {
            id: info.id.into(),
            name: info.name.into(),
            url: fill(url),
            session: info.session.into(),
            hosts: info.hosts.iter().map(|h| fill(h)).collect(),
            media: info.media,
            on_demand: info.on_demand,
            notifications: true,
            unread: true,
            auto_sleep: false,
            custom: false,
            color: info.color.into(),
        })
    }
}

/// The site name in what the user typed: `acme`, `acme.atlassian.net` or any address there.
pub fn atlassian_site(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    let host = typed.trim_start_matches("https://").trim_start_matches("http://").split('/').next()?;
    let site = host.strip_suffix(".atlassian.net").unwrap_or(host);
    (is_slug(site) && !site.starts_with('-') && !site.ends_with('-')).then(|| site.to_string())
}

/// The well-known service at a web address, whatever the app is called in the list.
pub fn service(url: &str) -> Option<Service> {
    let url = Url::parse(url).ok()?;
    let rank = |s: Service| {
        let hosts: Vec<String> = s.info().hosts.iter().map(|h| h.replace("{site}", "*")).collect();
        links::rank(&url, &hosts)
    };
    Service::ALL.into_iter().filter_map(|s| Some((rank(s)?, s))).max_by_key(|(rank, _)| *rank).map(|(_, s)| s)
}

/// Any website, from what the user typed as its address and name. `None` if the address
/// can't be one. Its id and session still have to be made unique.
pub fn website(address: &str, name: &str) -> Option<App> {
    let address = address.trim();
    let address = match address.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") => rest,
        Some(_) => return None,
        None => address,
    };
    let url = Url::parse(&format!("https://{address}")).ok()?;
    let host = url.host_str()?.to_string();
    // An `@` is nearly always an email address, and passwords don't belong in settings.
    if !url.username().is_empty() || url.password().is_some() || !(host.contains('.') || host == "localhost") {
        return None;
    }
    let base = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let slug: String = base.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let id = format!("site-{}", slug.trim_matches('-'));
    let name = match name.trim() {
        "" => base.clone(),
        name => name.to_string(),
    };
    // An address in numbers has no subdomains.
    let mut hosts = vec![base.clone()];
    if url.domain().is_some() {
        hosts.push(format!("*.{base}"));
    }
    Some(App {
        session: id.clone(),
        id,
        color: color_for(&base).into(),
        name,
        url: url.into(),
        hosts,
        media: false,
        on_demand: false,
        notifications: true,
        unread: true,
        auto_sleep: false,
        custom: true,
    })
}

/// A colour for the letter of a website without an icon, the same every time.
fn color_for(name: &str) -> &'static str {
    const COLORS: [&str; 8] = ["#1a66d0", "#127a45", "#a33b12", "#6b3fa0", "#00707a", "#9c2a5b", "#5a6200", "#37536b"];
    COLORS[name.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into())) % COLORS.len()]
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
        assert_eq!(service("https://acme.atlassian.net/wiki/spaces/X"), Some(Service::Confluence));
        assert_eq!(service("https://acme.atlassian.net/browse/A-1"), Some(Service::Jira));
        assert_eq!(service("https://photos.google.com/"), None);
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
    fn every_service_is_sound() {
        let apps: Vec<App> = Service::ALL.iter().map(|s| s.app("acme").unwrap()).collect();
        assert_eq!(problems(&apps), Vec::<String>::new());
        for (service, app) in Service::ALL.iter().zip(&apps) {
            let url = Url::parse(&app.url).unwrap();
            assert!(links::matches_any(&url, &app.hosts), "{service:?} doesn't own its first page");
            assert!(rgb(&app.color).is_some(), "{service:?}");
            assert_eq!(may_use_media(&apps, &url.origin().ascii_serialization()), app.media, "{service:?}");
            // A link to a service opens in that service, whatever else there is.
            assert_eq!(links::external(&app.url, &apps).map(|(i, _)| &apps[i].id), Some(&app.id));
        }
        let session = |s: Service| s.app("acme").unwrap().session;
        assert_eq!(session(Service::Drive), session(Service::Gmail));
        assert_eq!(session(Service::Confluence), session(Service::Jira));
        assert_eq!(session(Service::Teams), session(Service::Outlook));
    }

    #[test]
    fn microsoft_accounts_have_their_own_addresses() {
        for service in [Service::Teams, Service::Outlook] {
            let [work, personal] = [WORK, PERSONAL].map(|kind| service.app(kind).unwrap());
            assert_ne!(work.url, personal.url);
            assert_eq!((work.hosts, work.session), (personal.hosts, personal.session));
        }
    }

    #[test]
    fn websites() {
        let app = website(" www.Example.com/start?x=1 ", "").unwrap();
        assert_eq!((app.url.as_str(), app.name.as_str(), app.id.as_str()), ("https://www.example.com/start?x=1", "example.com", "site-example-com"));
        assert_eq!(app.hosts, ["example.com", "*.example.com"]);
        assert!(app.custom && !app.media);
        assert_eq!(website("http://example.com", " Mine ").unwrap().url, "https://example.com/");
        assert_eq!(website("https://10.0.0.5:8443/", "NAS").unwrap().hosts, ["10.0.0.5"]);
        assert_eq!(problems(&[app, website("https://bücher.example", "").unwrap()]), Vec::<String>::new());
        for bad in ["", "  ", "example", "ftp://example.com", "file:///etc/passwd", "javascript:alert(1)", "me@example.com", "https://a:b@example.com", "a b.com"] {
            assert_eq!(website(bad, ""), None, "{bad:?}");
        }
    }

    #[test]
    fn older_settings_still_load() {
        let old = r##"(id:"jira",name:"Jira",url:"https://acme.atlassian.net/jira",session:"atlassian",hosts:["acme.atlassian.net"],color:"#1868db")"##;
        let app: App = ron::from_str(old).unwrap();
        assert_eq!((app.unread, app.custom, app.notifications), (true, false, true));
    }

    #[test]
    fn origins_cover_every_named_host() {
        let teams = Service::Teams.app(WORK).unwrap();
        assert_eq!(teams.origins(), ["https://teams.cloud.microsoft", "https://teams.live.com", "https://teams.microsoft.com"]);
        assert_eq!(website("https://a.example:8443/x", "").unwrap().origins(), ["https://a.example", "https://a.example:8443"]);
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
