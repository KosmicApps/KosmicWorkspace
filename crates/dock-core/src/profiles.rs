//! Profiles, such as Work and Personal: each has its own apps and sign-ins.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::apps::{self, App, Service, is_slug};

/// The profile made from a set-up older than profiles. Its sessions and apps keep the
/// short names they had, so its sign-ins still work.
const FIRST: &str = "work";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Unique and never changed, unlike the name. Same letters as an app's id.
    pub id: String,
    pub name: String,
    pub apps: Vec<App>,
}

impl Profile {
    /// The profile of a new installation, or of one from before profiles.
    pub fn first(apps: Vec<App>) -> Self {
        Self { id: FIRST.into(), name: "Work".into(), apps }
    }

    pub fn has(&self, service: Service) -> bool {
        self.apps.iter().any(|a| apps::service(&a.url) == Some(service))
    }

    /// Services it doesn't have yet.
    pub fn missing(&self) -> Vec<Service> {
        Service::ALL.into_iter().filter(|s| !self.has(*s)).collect()
    }

    fn own_name(&self, name: &str) -> String {
        if self.id == FIRST { name.into() } else { format!("{}-{name}", self.id) }
    }
}

/// Problems with the profiles, in words the user can act on. Empty when they're fine.
pub fn problems(profiles: &[Profile]) -> Vec<String> {
    let mut out = Vec::new();
    if profiles.is_empty() {
        out.push("there are no profiles".to_string());
    }
    let mut ids = HashSet::new();
    for p in profiles {
        if !is_slug(&p.id) {
            out.push(format!("profile {}: id must use only a–z, 0–9 and dashes", p.name));
        } else if !ids.insert(&p.id) {
            out.push(format!("profile {}: id \"{}\" is used twice", p.name, p.id));
        }
    }
    // Ids are unique across profiles too, as saved state goes by them.
    let all: Vec<App> = profiles.iter().flat_map(|p| p.apps.iter().cloned()).collect();
    out.extend(apps::problems(&all));
    out
}

/// Adds an empty profile and returns its position. `deleted` are sessions waiting to be
/// removed from disk, which the new profile must not pick up.
pub fn add(profiles: &mut Vec<Profile>, deleted: &[String]) -> usize {
    let name = std::iter::once("Personal".to_string())
        .chain((2..).map(|n| format!("Profile {n}")))
        .find(|n| profiles.iter().all(|p| p.name != *n))
        .unwrap_or_default();
    let base = name.to_lowercase().replace(' ', "-");
    let taken = |id: &str| {
        let prefix = format!("{id}-");
        profiles.iter().any(|p| p.id == id)
            || profiles.iter().flat_map(|p| &p.apps).any(|a| a.session.starts_with(&prefix) || a.id.starts_with(&prefix))
            || deleted.iter().any(|s| s.starts_with(&prefix))
    };
    let id = std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !taken(id))
        .unwrap_or(base);
    profiles.push(Profile { id, name, apps: Vec::new() });
    profiles.len() - 1
}

/// Adds `service` to the profile at `at`. `None` if it's there already or `site` is wrong.
/// Returns the new app's id.
pub fn add_service(profiles: &mut [Profile], at: usize, service: Service, site: &str) -> Option<String> {
    let profile = profiles.get(at).filter(|p| !p.has(service))?;
    let mut app = service.app(site)?;
    app.session = profile.own_name(&app.session);
    let base = profile.own_name(&app.id);
    let used = |id: &str| profiles.iter().flat_map(|p| &p.apps).any(|a| a.id == id);
    app.id = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|id| !used(id))?;
    let id = app.id.clone();
    profiles[at].apps.push(app);
    Some(id)
}

/// Removes the profile at `at` and returns the sessions nobody uses any more, including
/// those of services removed from it earlier. The last profile stays.
pub fn delete(profiles: &mut Vec<Profile>, at: usize) -> Vec<String> {
    if profiles.len() < 2 || at >= profiles.len() {
        return Vec::new();
    }
    let gone = profiles.remove(at);
    let mut sessions: Vec<String> = Service::ALL.iter().filter_map(|s| s.app("x")).map(|a| gone.own_name(&a.session)).collect();
    sessions.extend(gone.apps.iter().map(|a| a.session.clone()));
    sessions.sort();
    sessions.dedup();
    unused(profiles, sessions)
}

/// Those of `sessions` that no app uses.
pub fn unused(profiles: &[Profile], mut sessions: Vec<String>) -> Vec<String> {
    sessions.retain(|s| profiles.iter().flat_map(|p| &p.apps).all(|a| a.session != *s));
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> Vec<Profile> {
        vec![Profile::first(apps::defaults())]
    }

    fn session(p: &Profile, service: Service) -> &str {
        p.apps.iter().find(|a| apps::service(&a.url) == Some(service)).map_or("", |a| &a.session)
    }

    #[test]
    fn profiles_keep_their_sign_ins_apart() {
        let mut all = work();
        let at = add(&mut all, &[]);
        assert_eq!((all[at].id.as_str(), all[at].name.as_str()), ("personal", "Personal"));
        for service in Service::ALL {
            assert!(add_service(&mut all, at, service, "acme").is_some());
            assert_eq!(add_service(&mut all, at, service, "acme"), None, "twice");
        }
        assert_eq!(problems(&all), Vec::<String>::new());
        assert!(all[at].missing().is_empty());
        assert_eq!(session(&all[0], Service::Gmail), "google");
        assert_eq!(session(&all[at], Service::Gmail), "personal-google");
        assert_eq!(session(&all[at], Service::Meet), "personal-google");
        assert!(all[0].apps.iter().all(|a| all[at].apps.iter().all(|b| a.session != b.session)));
    }

    /// The settings file from before profiles, as written on 29 Dec 2026.
    #[test]
    fn an_old_app_list_keeps_its_sign_ins() {
        let old = r##"[
            (id: "gmail", name: "Gmail", url: "https://mail.google.com/mail/", profile: "google",
             hosts: ["mail.google.com"], media: false, on_demand: false, color: "#c5372c"),
        ]"##;
        let apps: Vec<App> = ron::from_str(old).unwrap();
        assert_eq!(apps, [Service::Gmail.app("").unwrap()]);
        let profiles = vec![Profile::first(apps)];
        assert_eq!(problems(&profiles), Vec::<String>::new());
        let saved = ron::to_string(&profiles).unwrap();
        assert_eq!(ron::from_str::<Vec<Profile>>(&saved).unwrap(), profiles);
    }

    #[test]
    fn a_service_added_back_finds_its_sign_in() {
        let mut all = work();
        all[0].apps.retain(|a| a.id != "slack");
        assert_eq!(all[0].missing(), [Service::Slack, Service::Jira]);
        assert_eq!(add_service(&mut all, 0, Service::Slack, "").as_deref(), Some("slack"));
        assert_eq!(session(&all[0], Service::Slack), "slack");
        assert_eq!(add_service(&mut all, 0, Service::Jira, "not a site"), None);
    }

    #[test]
    fn deleting_names_only_unused_sessions() {
        let mut all = work();
        assert!(delete(&mut all, 0).is_empty(), "the last one stays");
        let at = add(&mut all, &[]);
        add_service(&mut all, at, Service::Gmail, "");
        // By hand in the settings file: shares Work's Slack.
        let shared = App { id: "shared".into(), ..all[0].apps[0].clone() };
        all[at].apps.push(shared);
        let gone = delete(&mut all, at);
        assert_eq!(gone, ["personal-atlassian", "personal-google", "personal-slack", "personal-whatsapp"]);
        assert_eq!(all, work());
        // Not handed to a new profile while they're still on disk.
        let at = add(&mut all, &gone);
        assert_eq!(all[at].id, "personal-2");
    }

    #[test]
    fn deleting_work_leaves_its_names_unused() {
        let mut all = work();
        add(&mut all, &[]);
        let gone = delete(&mut all, 0);
        assert_eq!(gone, ["atlassian", "google", "slack", "whatsapp"]);
        assert_eq!(unused(&work(), gone), ["atlassian"]);
    }

    #[test]
    fn names_and_ids_are_not_reused() {
        let mut all = work();
        for want in ["personal", "profile-2", "profile-3"] {
            let at = add(&mut all, &[]);
            assert_eq!(all[at].id, want);
        }
        all[1].name = "Home".into();
        let at = add(&mut all, &[]);
        assert_eq!((all[at].id.as_str(), all[at].name.as_str()), ("personal-2", "Personal"));
    }

    #[test]
    fn reports_problems() {
        assert_eq!(problems(&[]), ["there are no profiles"]);
        let mut all = work();
        all.push(Profile { id: "work".into(), name: "Copy".into(), apps: vec![all[0].apps[0].clone()] });
        assert_eq!(problems(&all), ["profile Copy: id \"work\" is used twice", "Slack: id \"slack\" is used twice"]);
    }
}
