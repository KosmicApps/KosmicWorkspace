//! Where links go. Phase 1 covers links given to Dock from outside and pages'
//! pop-ups; full routing between apps is Phase 2.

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
    apps.iter().position(|a| matches_any(&url, &a.hosts)).map(|i| (i, target))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Popup {
    /// Load it in the app that asked.
    InPlace(String),
    /// Open it in the default browser (or mail app).
    Browser(String),
    Ignore,
}

/// What to do when a page opens a new window. `clicked` is whether the user's own
/// click or key press caused it.
pub fn popup(raw: &str, app: &App, clicked: bool) -> Popup {
    let target = unwrap(raw);
    let Ok(url) = Url::parse(&target) else { return Popup::Ignore };
    match url.scheme() {
        "http" | "https" if matches_any(&url, &app.hosts) || matches_any(&url, SIGN_IN_HOSTS) => Popup::InPlace(target),
        // Pages can't open the browser by themselves.
        "http" | "https" | "mailto" if clicked => Popup::Browser(target),
        _ => Popup::Ignore,
    }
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
    fn popups() {
        let gmail = &defaults()[1];
        let own = "https://mail.google.com/mail/?view=cm";
        assert_eq!(popup(own, gmail, false), Popup::InPlace(own.into()));
        let sign_in = "https://accounts.google.com/x";
        assert_eq!(popup(sign_in, gmail, false), Popup::InPlace(sign_in.into()));
        assert_eq!(
            popup("https://www.google.com/url?q=https://example.com/", gmail, true),
            Popup::Browser("https://example.com/".into())
        );
        assert_eq!(popup("mailto:a@example.com", gmail, true), Popup::Browser("mailto:a@example.com".into()));
        assert_eq!(popup("https://example.com/", gmail, false), Popup::Ignore);
        assert_eq!(popup("file:///etc/passwd", gmail, true), Popup::Ignore);
        assert_eq!(popup("about:blank", gmail, true), Popup::Ignore);
        assert_eq!(popup("", gmail, true), Popup::Ignore);
    }
}
