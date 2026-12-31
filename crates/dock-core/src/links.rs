//! Where links go: to the app they belong to, or to the browser.

use url::Url;

use crate::apps::App;

/// Sign-in pages, which have to stay in the app that opened them.
const SIGN_IN_HOSTS: &[&str] = &[
    "accounts.google.com",
    "accounts.youtube.com",
    "*.google.com/accounts",
    "myaccount.google.com",
    "gds.google.com",
    "id.atlassian.com",
    "auth.atlassian.com",
    "login.microsoftonline.com",
    "login.microsoft.com",
    "login.live.com",
    "account.live.com",
    "appleid.apple.com",
    "github.com/login",
];

/// Matches `host` or `*.host` (subdomains only), optionally followed by a path
/// prefix, e.g. `*.google.com/accounts`.
pub fn matches(url: &Url, pattern: &str) -> bool {
    let (host_pattern, path) = match pattern.find('/') {
        Some(i) => pattern.split_at(i),
        None => (pattern, ""),
    };
    let Some(host) = url.host_str() else { return false };
    let host_pattern = host_pattern.to_lowercase();
    let host_ok = match host_pattern.strip_prefix('*') {
        Some(suffix) if suffix.starts_with('.') => host.ends_with(suffix),
        _ => host == host_pattern,
    };
    let path = path.trim_end_matches('/');
    host_ok && (path.is_empty() || url.path().strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

pub fn matches_any<S: AsRef<str>>(url: &Url, patterns: &[S]) -> bool {
    patterns.iter().any(|p| matches(url, p.as_ref()))
}

/// How closely the best of `patterns` matches: a longer path beats a shorter one, and a
/// host by name beats a wildcard. `None` if none match.
pub fn rank<S: AsRef<str>>(url: &Url, patterns: &[S]) -> Option<(usize, bool)> {
    let rank = |p: &str| (p.find('/').map_or(0, |i| p[i..].trim_end_matches('/').len()), !p.starts_with('*'));
    patterns.iter().map(AsRef::as_ref).filter(|p| matches(url, p)).map(rank).max()
}

/// Strips Google's and Slack's redirect wrappers, repeatedly in case they nest.
pub fn unwrap(raw: &str) -> String {
    let mut current = raw.to_string();
    for _ in 0..5 {
        let Ok(url) = Url::parse(&current) else { break };
        let param = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        let inner = match (url.host_str(), url.path()) {
            (Some("www.google.com" | "google.com"), "/url") => param("q").or_else(|| param("url")),
            (Some("slack-redir.net"), "/link") => param("url"),
            _ => None,
        };
        match inner {
            Some(inner) if Url::parse(&inner).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "mailto")) => {
                current = inner;
            }
            _ => break,
        }
    }
    current
}

/// Converts a `slack://` deep link into Slack's web address. `None` if it isn't one
/// or doesn't say which workspace.
pub fn slack_web_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok().filter(|u| u.scheme() == "slack")?;
    let param = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    let id = |name: &str| param(name).filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric()));
    let base = format!("https://app.slack.com/client/{}", id("team")?);
    let Some(target) = id("id").filter(|_| matches!(url.host_str(), Some("channel" | "user"))) else {
        return Some(base);
    };
    let is_timestamp = |t: &String| {
        t.split_once('.').is_some_and(|(a, b)| [a, b].iter().all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())))
    };
    Some(match param("thread_ts").filter(is_timestamp) {
        Some(thread) => format!("{base}/{target}/thread/{target}-{thread}"),
        None => format!("{base}/{target}"),
    })
}

/// Picks the app for a link given to Dock from outside: its position in `apps` and
/// the address to load. `None` if no app has that host.
pub fn external(raw: &str, apps: &[App]) -> Option<(usize, String)> {
    let target = slack_web_url(raw).unwrap_or_else(|| unwrap(raw));
    let url = Url::parse(&target).ok().filter(|u| u.scheme() == "https")?;
    // The first of equally good ones.
    let best = apps.iter().enumerate().filter_map(|(i, a)| Some((rank(&url, &a.hosts)?, i)));
    best.max_by_key(|(rank, i)| (*rank, std::cmp::Reverse(*i))).map(|(_, i)| (i, target))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Load it in the app that asked.
    InPlace(String),
    /// Open it in the app with this id.
    App { id: String, url: String },
    /// Open it in the default browser (or mail app).
    Browser(String),
    Ignore,
}

/// The one of `others` that `url` belongs to, unless it's just as much `app`'s own. Jira and
/// Confluence share an address, for one, and only the path tells them apart.
fn owner<'a>(url: &Url, app: &App, others: impl IntoIterator<Item = &'a App>) -> Option<&'a App> {
    if url.scheme() != "https" {
        return None;
    }
    let mut best = None;
    let mut rank_to_beat = rank(url, &app.hosts);
    for other in others.into_iter().filter(|o| o.id != app.id) {
        let rank = rank(url, &other.hosts);
        if rank > rank_to_beat {
            (best, rank_to_beat) = (Some(other), rank);
        }
    }
    best
}

pub(crate) fn is_sign_in(url: &Url) -> bool {
    matches_any(url, SIGN_IN_HOSTS)
}

/// What to do when a page of `app` opens a new window. `clicked` is whether the user's own
/// click or key press caused it. `others` are the apps it may hand links to.
pub fn popup<'a>(raw: &str, app: &App, others: impl IntoIterator<Item = &'a App>, clicked: bool) -> Route {
    let target = slack_web_url(raw).unwrap_or_else(|| unwrap(raw));
    let Ok(url) = Url::parse(&target) else { return Route::Ignore };
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return Route::Ignore;
    }
    if is_sign_in(&url) {
        return Route::InPlace(target);
    }
    // Pages can't open other apps or the browser by themselves.
    match owner(&url, app, others).filter(|_| clicked) {
        Some(other) => Route::App { id: other.id.clone(), url: target },
        None if matches_any(&url, &app.hosts) => Route::InPlace(target),
        None if clicked => Route::Browser(target),
        None => Route::Ignore,
    }
}

/// Whether a small window a page of `app` opens, such as "Continue with Google", is shown
/// over the page. The two talk to each other, which a page opened any other way can't do.
pub fn window<'a>(raw: &str, app: &App, others: impl IntoIterator<Item = &'a App>, clicked: bool) -> bool {
    // Many open it empty and fill in the address afterwards.
    let blank = raw.is_empty() || raw == "about:blank";
    // Calls open windows too, and fall back to the page, where their controls work.
    let own = Url::parse(raw).is_ok_and(|u| matches_any(&u, &app.hosts));
    if app.media && !app.custom && (blank || own) {
        return false;
    }
    clicked && (blank || matches!(popup(raw, app, others, clicked), Route::InPlace(u) | Route::Browser(u) if u.starts_with("http")))
}

/// What to do when a page of `app` at `from` is about to be replaced by `raw`. `None` lets
/// it happen. Sign-ins hop between many hosts, so only clicks on the app's own pages can
/// lead to another app, and other addresses load in place.
pub fn navigation<'a>(
    from: &str,
    raw: &str,
    app: &App,
    others: impl IntoIterator<Item = &'a App>,
    clicked: bool,
) -> Option<Route> {
    let own = |url: &str| Url::parse(url).is_ok_and(|u| matches_any(&u, &app.hosts));
    // Slack's "Launching…" page calls the desktop app without a click.
    if let Some(target) = slack_web_url(raw).filter(|t| own(from) && own(t)) {
        return Some(Route::InPlace(target));
    }
    if raw.starts_with("slack:") && !clicked {
        return Some(Route::Ignore);
    }
    if !clicked || !own(from) {
        return None;
    }
    let target = slack_web_url(raw).unwrap_or_else(|| unwrap(raw));
    let url = Url::parse(&target).ok()?;
    if is_sign_in(&url) {
        return None;
    }
    owner(&url, app, others).map(|o| Route::App { id: o.id.clone(), url: target })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::defaults;

    fn m(url: &str, pattern: &str) -> bool {
        matches(&Url::parse(url).unwrap(), pattern)
    }

    #[test]
    fn patterns() {
        assert!(m("https://slack.com/x", "slack.com"));
        assert!(!m("https://app.slack.com/", "slack.com"));
        assert!(m("https://app.slack.com/", "*.slack.com"));
        assert!(!m("https://slack.com/", "*.slack.com"));
        assert!(!m("https://evilslack.com/", "*.slack.com"));
        assert!(m("https://www.google.com/accounts/x", "*.google.com/accounts"));
        assert!(!m("https://www.google.com/accountsx", "*.google.com/accounts"));
    }

    #[test]
    fn unwraps_redirectors() {
        assert_eq!(unwrap("https://www.google.com/url?q=https://example.com/a%3Fb%3D1&sa=D"), "https://example.com/a?b=1");
        assert_eq!(unwrap("https://slack-redir.net/link?url=https%3A%2F%2Fexample.com"), "https://example.com");
        let script = "https://www.google.com/url?q=javascript:alert(1)";
        assert_eq!(unwrap(script), script);
        let other = "https://example.com/url?q=https://x.com";
        assert_eq!(unwrap(other), other);
    }

    #[test]
    fn slack_links() {
        let web = |s| slack_web_url(s);
        let base = "https://app.slack.com/client/T012";
        assert_eq!(web("slack://channel?team=T012&id=C345"), Some(format!("{base}/C345")));
        assert_eq!(
            web("slack://channel?team=T012&id=C345&thread_ts=1700000000.123456"),
            Some(format!("{base}/C345/thread/C345-1700000000.123456"))
        );
        assert_eq!(web("slack://user?team=T012&id=U678"), Some(format!("{base}/U678")));
        assert_eq!(web("slack://open?team=T012"), Some(base.into()));
        assert_eq!(web("slack://channel?team=T012&id=../x"), Some(base.into()));
        assert_eq!(web("slack://open"), None);
        assert_eq!(web("https://app.slack.com/client"), None);
    }

    #[test]
    fn external_links_find_their_app() {
        let apps = defaults();
        assert_eq!(external("slack://channel?team=T1&id=C2", &apps), Some((0, "https://app.slack.com/client/T1/C2".into())));
        assert_eq!(external("https://meet.google.com/abc", &apps), Some((4, "https://meet.google.com/abc".into())));
        assert_eq!(external("https://example.com/", &apps), None);
        assert_eq!(external("http://app.slack.com/", &apps), None);
        assert_eq!(external("--some-switch", &apps), None);
    }

    #[test]
    fn jira_and_confluence_share_an_address() {
        use crate::apps::Service;
        let [jira, wiki] = [Service::Jira, Service::Confluence].map(|s| s.app("acme").unwrap());
        let apps = [jira.clone(), wiki.clone()];
        let (ticket, page) = ("https://acme.atlassian.net/browse/A-1", "https://acme.atlassian.net/wiki/spaces/X");
        let to = |id: &str, url: &str| Route::App { id: id.into(), url: url.into() };
        assert_eq!(popup(page, &jira, &apps, true), to("confluence", page));
        assert_eq!(popup(ticket, &wiki, &apps, true), to("jira", ticket));
        assert_eq!(popup(ticket, &jira, &apps, true), Route::InPlace(ticket.into()));
        assert_eq!(navigation(ticket, page, &jira, &apps, true), Some(to("confluence", page)));
        assert_eq!(navigation(page, ticket, &wiki, &apps, true), Some(to("jira", ticket)));
        // On its own, Jira keeps them.
        assert_eq!(navigation(ticket, page, &jira, &apps[..1], true), None);
        for (i, url) in [ticket, page].into_iter().enumerate() {
            assert_eq!(external(url, &apps).map(|(i, _)| i), Some(i));
        }
    }

    #[test]
    fn small_windows() {
        let apps = defaults();
        let slack = &apps[0];
        let small = |url, clicked| window(url, slack, &apps, clicked);
        assert!(!small("about:blank", true) && !small("https://app.slack.com/huddle", true), "calls stay in the page");
        assert!(window("about:blank", &apps[1], &apps, true) && window("", &apps[1], &apps, true));
        assert!(small("https://accounts.google.com/o/oauth2/auth", true));
        assert!(small("https://login.acme.example/sso", true));
        assert!(!small("https://accounts.google.com/o/oauth2/auth", false));
        assert!(!small("https://meet.google.com/abc", true), "another app has it");
        assert!(!small("mailto:a@example.com", true) && !small("javascript:alert(1)", true));
    }

    #[test]
    fn popups() {
        let apps = defaults();
        let gmail = &apps[1];
        let own = "https://mail.google.com/mail/?view=cm";
        assert_eq!(popup(own, gmail, &apps, false), Route::InPlace(own.into()));
        let sign_in = "https://accounts.google.com/x";
        assert_eq!(popup(sign_in, gmail, &apps, false), Route::InPlace(sign_in.into()));
        assert_eq!(
            popup("https://www.google.com/url?q=https://example.com/", gmail, &apps, true),
            Route::Browser("https://example.com/".into())
        );
        assert_eq!(popup("mailto:a@example.com", gmail, &apps, true), Route::Browser("mailto:a@example.com".into()));
        assert_eq!(popup("https://example.com/", gmail, &apps, false), Route::Ignore);
        assert_eq!(popup("file:///etc/passwd", gmail, &apps, true), Route::Ignore);
        assert_eq!(popup("about:blank", gmail, &apps, true), Route::Ignore);
        assert_eq!(popup("", gmail, &apps, true), Route::Ignore);
    }

    fn to(id: &str, url: &str) -> Route {
        Route::App { id: id.into(), url: url.into() }
    }

    #[test]
    fn clicked_links_go_to_their_app() {
        let mut apps = defaults();
        apps.push(crate::apps::Service::Jira.app("acme").unwrap());
        let slack = &apps[0];
        let ticket = "https://acme.atlassian.net/browse/AB-1";
        assert_eq!(popup(ticket, slack, &apps, true), to("jira", ticket));
        let wrapped = "https://slack-redir.net/link?url=https%3A%2F%2Facme.atlassian.net%2Fbrowse%2FAB-1";
        assert_eq!(popup(wrapped, slack, &apps, true), to("jira", ticket));
        assert_eq!(popup(ticket, slack, &apps, false), Route::Ignore);
        let elsewhere = "https://other.atlassian.net/browse/AB-1";
        assert_eq!(popup(elsewhere, slack, &apps, true), Route::Browser(elsewhere.into()));
        // Only what it's offered: apps of other profiles aren't.
        assert_eq!(popup(ticket, slack, &apps[..2], true), Route::Browser(ticket.into()));
        let message = "https://acme.slack.com/archives/C1/p1700000000123456";
        assert_eq!(popup(message, &apps[5], &apps, true), to("slack", message));
        assert_eq!(popup("slack://open?team=T1", &apps[5], &apps, true), to("slack", "https://app.slack.com/client/T1"));
    }

    #[test]
    fn same_tab_links() {
        let mut apps = defaults();
        apps.push(crate::apps::Service::Jira.app("acme").unwrap());
        let (slack, jira) = (&apps[0], &apps[5]);
        let page = "https://acme.atlassian.net/browse/AB-1";
        let message = "https://acme.slack.com/archives/C1/p1700000000123456";
        assert_eq!(navigation(page, message, jira, &apps, true), Some(to("slack", message)));
        assert_eq!(navigation(page, message, jira, &apps, false), None);
        assert_eq!(navigation(page, "https://acme.atlassian.net/jira", jira, &apps, true), None);
        assert_eq!(navigation(page, "https://sso.example.com/", jira, &apps, true), None);
        assert_eq!(navigation(page, "https://id.atlassian.com/login", jira, &apps, true), None);
        // Signing in with Google mustn't end up in Gmail.
        assert_eq!(navigation("https://accounts.google.com/x", "https://mail.google.com/", jira, &apps, true), None);

        // Slack's "Launching…" page.
        let web = "https://app.slack.com/client/T1/C1";
        let call = "slack://channel?team=T1&id=C1";
        assert_eq!(navigation(message, call, slack, &apps, false), Some(Route::InPlace(web.into())));
        assert_eq!(navigation(page, call, jira, &apps, true), Some(to("slack", web)));
        assert_eq!(navigation(page, call, jira, &apps, false), Some(Route::Ignore));
        assert_eq!(navigation(message, "slack://open", slack, &apps, false), Some(Route::Ignore));
    }
}
