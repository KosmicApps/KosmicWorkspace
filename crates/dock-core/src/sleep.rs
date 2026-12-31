//! When an app goes to sleep by itself, and where it wakes up.

use std::time::{Duration, Instant};

use url::Url;

use crate::apps::App;
use crate::links;

/// How long an app is left alone before it goes to sleep.
pub const AFTER: Duration = Duration::from_secs(3 * 60);

/// What an app is doing at the moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Doing {
    pub in_front: bool,
    /// In a call, playing sound, downloading, or waiting for the user.
    pub busy: bool,
}

/// Since when an app hasn't been used.
#[derive(Debug, Clone, Copy)]
pub struct Idle {
    since: Instant,
}

impl Idle {
    pub fn new(now: Instant) -> Self {
        Self { since: now }
    }

    /// Starts counting again.
    pub fn restart(&mut self, now: Instant) {
        self.since = now;
    }

    /// Whether `app` should go to sleep now. Ask every so often, as whatever keeps it awake
    /// also starts the count again.
    pub fn is_over(&mut self, app: &App, doing: Doing, now: Instant, after: Duration) -> bool {
        if !app.auto_sleep || doing.in_front || doing.busy {
            self.since = now;
            return false;
        }
        now.duration_since(self.since) >= after
    }
}

/// The page to wake up on, given the one that was open. `None` is the app's home page.
pub fn wake_on(app: &App, address: &str) -> Option<String> {
    let url = Url::parse(address).ok().filter(|u| u.scheme() == "https")?;
    (links::matches_any(&url, &app.hosts) && !links::is_sign_in(&url)).then(|| address.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::Service;

    const FRONT: Doing = Doing { in_front: true, busy: false };
    const BUSY: Doing = Doing { in_front: false, busy: true };

    fn sleeper() -> App {
        App { auto_sleep: true, ..Service::Jira.app("acme").unwrap() }
    }

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn sleeps_after_three_minutes() {
        let start = Instant::now();
        let mut idle = Idle::new(start);
        assert!(!idle.is_over(&sleeper(), Doing::default(), at(start, 179), AFTER));
        assert!(idle.is_over(&sleeper(), Doing::default(), at(start, 180), AFTER));
    }

    #[test]
    fn never_in_front() {
        let start = Instant::now();
        let mut idle = Idle::new(start);
        assert!(!idle.is_over(&sleeper(), FRONT, at(start, 9000), AFTER));
        assert!(!idle.is_over(&sleeper(), Doing::default(), at(start, 9179), AFTER), "counts from when it was last in front");
        assert!(idle.is_over(&sleeper(), Doing::default(), at(start, 9180), AFTER));
    }

    #[test]
    fn off_unless_chosen() {
        let start = Instant::now();
        let mut idle = Idle::new(start);
        for service in Service::ALL {
            let app = service.app("acme").unwrap();
            assert!(!idle.is_over(&app, Doing::default(), at(start, 9000), AFTER), "{service:?}");
        }
        assert!(!idle.is_over(&sleeper(), Doing::default(), at(start, 9001), AFTER), "counts from when it was chosen");
    }

    #[test]
    fn waits_while_busy() {
        let start = Instant::now();
        let mut idle = Idle::new(start);
        assert!(!idle.is_over(&sleeper(), BUSY, at(start, 200), AFTER));
        assert!(!idle.is_over(&sleeper(), Doing::default(), at(start, 379), AFTER), "a call that just ended");
        assert!(idle.is_over(&sleeper(), Doing::default(), at(start, 380), AFTER));
    }

    #[test]
    fn wakes_on_its_own_pages_only() {
        let page = "https://acme.atlassian.net/browse/A-1?x=1";
        assert_eq!(wake_on(&sleeper(), page).as_deref(), Some(page));
        for elsewhere in ["", "about:blank", "https://id.atlassian.com/login", "https://other.atlassian.net/browse/A-1", "http://acme.atlassian.net/"] {
            assert_eq!(wake_on(&sleeper(), elsewhere), None, "{elsewhere}");
        }
        assert_eq!(wake_on(&Service::GitHub.app("").unwrap(), "https://github.com/login"), None);
    }
}
