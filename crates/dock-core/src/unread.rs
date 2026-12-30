//! How much is unread, from what pages say about themselves: their title, or the badge they
//! ask for as an installed web app.

use url::Url;

use crate::apps::Service;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Unread {
    #[default]
    None,
    /// Something, but not how much.
    Some,
    Count(u32),
}

impl Unread {
    fn count(n: u32) -> Self {
        if n == 0 { Self::None } else { Self::Count(n) }
    }

    pub fn any(self) -> bool {
        self != Self::None
    }

    /// What fits on an icon. Empty for a plain dot.
    pub fn label(self) -> String {
        match self {
            Self::Count(n) if n > 99 => "99+".into(),
            Self::Count(n) => n.to_string(),
            _ => String::new(),
        }
    }
}

/// What `navigator.setAppBadge` was given: a number, or nothing for a dot.
pub fn from_badge(badge: &str) -> Unread {
    match badge {
        "" => Unread::None,
        "dot" => Unread::Some,
        n => n.parse().map_or(Unread::None, Unread::count),
    }
}

/// What the title of the page at `address` says. `None` if it says nothing either way, so
/// the last answer still stands.
pub fn from_title(service: Option<Service>, title: &str, address: &str) -> Option<Unread> {
    let title = title.trim();
    match service {
        Some(Service::Gmail) => {
            // "Inbox (12) - me@example.com - Gmail". The word depends on the language, and
            // other folders and messages have titles like it, so go by the address.
            let url = Url::parse(address).ok()?;
            let folder = url.fragment().unwrap_or("inbox");
            (title.contains(" - ") && matches!(folder, "" | "inbox")).then_some(())?;
            Some(Unread::count(last_number(title.split(" - ").next()?).unwrap_or(0)))
        }
        Some(Service::Slack) => {
            // "* general (Channel) - Acme - 2 new items - Slack"; "!" is for mentions.
            let items = title.split(" - ").find_map(|part| part.strip_suffix(" new items").or(part.strip_suffix(" new item")));
            if let Some(n) = items.and_then(|n| n.trim().parse().ok()) {
                return Some(Unread::count(n));
            }
            Some(if title.starts_with("* ") || title.starts_with("! ") { Unread::Some } else { leading(title) })
        }
        _ => Some(leading(title)),
    }
}

/// "(3) Chat", "(99+) Chat" or "• Chat".
fn leading(title: &str) -> Unread {
    if title.starts_with(['•', '●']) {
        return Unread::Some;
    }
    let number = title.strip_prefix('(').and_then(|t| t.split_once(')')).and_then(|(n, _)| number(n));
    number.map_or(Unread::None, Unread::count)
}

/// The number in brackets at the end: "Inbox (1,234)".
fn last_number(text: &str) -> Option<u32> {
    let (_, n) = text.trim().strip_suffix(')')?.rsplit_once('(')?;
    number(n)
}

/// A number as people write it: "3", "99+", "1,234" or "1.234".
fn number(text: &str) -> Option<u32> {
    let text = text.trim().trim_end_matches('+');
    if !text.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let grouped = |c: char| matches!(c, ',' | '.' | ' ' | '\u{a0}' | '\u{202f}' | '\'' | '’');
    text.chars().filter(|c| !grouped(*c)).collect::<String>().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        let any = |t| from_title(None, t, "https://example.com/");
        assert_eq!(any("(3) WhatsApp"), Some(Unread::Count(3)));
        assert_eq!(any("(99+) Chat | Microsoft Teams"), Some(Unread::Count(99)));
        assert_eq!(any("• Discord | #general"), Some(Unread::Some));
        assert_eq!(any("(0) Chat"), Some(Unread::None));
        for plain in ["WhatsApp", "(draft) Plan", "Sales (3)", ""] {
            assert_eq!(any(plain), Some(Unread::None), "{plain}");
        }
    }

    #[test]
    fn gmail_counts_only_the_inbox() {
        let gmail = |t, at: &str| from_title(Some(Service::Gmail), t, &format!("https://mail.google.com/mail/u/0/{at}"));
        assert_eq!(gmail("Inbox (12) - me@example.com - Gmail", "#inbox"), Some(Unread::Count(12)));
        assert_eq!(gmail("Posteingang (1.234) - me@example.com - Gmail", ""), Some(Unread::Count(1234)));
        assert_eq!(gmail("Inbox - me@example.com - Gmail", "#inbox"), Some(Unread::None));
        assert_eq!(gmail("Plans (2) - me@example.com - Gmail", "#label/Plans"), None);
        assert_eq!(gmail("Order (7) - me@example.com - Gmail", "#inbox/FMfcgz"), None);
        assert_eq!(gmail("Gmail", "#inbox"), None);
    }

    #[test]
    fn slack_has_marks_and_counts() {
        let slack = |t| from_title(Some(Service::Slack), t, "https://app.slack.com/client/T1/C1").unwrap();
        assert_eq!(slack("general (Channel) - Acme - Slack"), Unread::None);
        assert_eq!(slack("general (Channel) - Acme - 2 new items - Slack"), Unread::Count(2));
        assert_eq!(slack("general (Channel) - Acme - 1 new item - Slack"), Unread::Count(1));
        assert_eq!(slack("* general - Acme - Slack"), Unread::Some);
        assert_eq!(slack("! general - Acme - Slack"), Unread::Some);
    }

    #[test]
    fn badges_and_labels() {
        assert_eq!([from_badge("4"), from_badge("dot"), from_badge("0"), from_badge("")], [Unread::Count(4), Unread::Some, Unread::None, Unread::None]);
        assert_eq!([Unread::Count(99), Unread::Count(100), Unread::Some].map(Unread::label), ["99", "99+", ""]);
    }
}
