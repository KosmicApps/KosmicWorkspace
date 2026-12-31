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
        self.apps.iter().any(|a| !a.custom && apps::service(&a.url) == Some(service))
    }

    /// Services it doesn't have yet.
    pub fn missing(&self) -> Vec<Service> {
        Service::ALL.into_iter().filter(|s| !self.has(*s)).collect()
    }

    /// The Atlassian site its Jira or Confluence uses, as the other one's is the same.
    pub fn atlassian_site(&self) -> Option<String> {
        let mut own = self.apps.iter().filter(|a| a.url.contains(".atlassian.net"));
        own.find_map(|a| apps::atlassian_site(&a.url))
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
    app.id = free(profile.own_name(&app.id), |id| all(profiles).any(|a| a.id == id));
    let id = app.id.clone();
    profiles[at].apps.push(app);
    Some(id)
}

/// Adds any website to the profile at `at`, with a sign-in of its own. `None` if the address
/// is wrong. `deleted` are sessions waiting to be removed from disk. Returns the new app's id.
pub fn add_website(profiles: &mut [Profile], at: usize, address: &str, name: &str, deleted: &[String]) -> Option<String> {
    let profile = profiles.get(at)?;
    let mut app = apps::website(address, name)?;
    let taken = |id: &str| all(profiles).any(|a| a.id == id || a.session == id) || deleted.iter().any(|d| d == id);
    app.id = free(profile.own_name(&app.id), taken);
    app.session = app.id.clone();
    let id = app.id.clone();
    profiles[at].apps.push(app);
    Some(id)
}

/// Moves an app one place up or down in its profile. Whether it moved.
pub fn shift(profile: &mut Profile, app: &str, up: bool) -> bool {
    let Some(i) = profile.apps.iter().position(|a| a.id == app) else { return false };
    let to = if up { i.checked_sub(1) } else { Some(i + 1).filter(|i| *i < profile.apps.len()) };
    if let Some(to) = to {
        profile.apps.swap(i, to);
    }
    to.is_some()
}

fn all(profiles: &[Profile]) -> impl Iterator<Item = &App> {
    profiles.iter().flat_map(|p| &p.apps)
}

/// `base`, or else `base-2`, `base-3`…
fn free(base: String, taken: impl Fn(&str) -> bool) -> String {
    let mut n = 1;
    let mut id = base.clone();
    while taken(&id) {
        n += 1;
        id = format!("{base}-{n}");
    }
    id
}

/// Removes the profile at `at` and returns the sessions nobody uses any more, including
/// those of services removed from it earlier. The last profile stays.
pub fn delete(profiles: &mut Vec<Profile>, at: usize) -> Vec<String> {
    if profiles.len() < 2 || at >= profiles.len() {
        return Vec::new();
    }
    let gone = profiles.remove(at);
    let mut sessions: Vec<String> = Service::ALL.iter().map(|s| gone.own_name(s.session())).collect();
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

    /// As written by 0.2.0.
    #[test]
    fn settings_without_auto_sleep_still_load() {
        let saved = ron::to_string(&work()).unwrap();
        let old = saved.replace("auto_sleep:false,", "");
        assert_ne!(old, saved);
        assert_eq!(ron::from_str::<Vec<Profile>>(&old).unwrap(), work());
    }

    #[test]
    fn a_service_added_back_finds_its_sign_in() {
        let mut all = work();
        all[0].apps.retain(|a| a.id != "slack");
        let missing = all[0].missing();
        assert!(missing.contains(&Service::Slack) && missing.contains(&Service::Jira) && !missing.contains(&Service::Gmail));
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
        assert_eq!(gone, Service::ALL.map(|s| format!("personal-{}", s.session())).into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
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
        assert_eq!(gone, Service::ALL.map(Service::session).into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
        let left = unused(&work(), gone);
        assert!(left.contains(&"atlassian".to_string()) && left.iter().all(|s| !["google", "slack", "whatsapp"].contains(&s.as_str())));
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

    #[test]
    fn websites_have_their_own_sign_ins() {
        let mut all = work();
        add(&mut all, &[]);
        let add = |all: &mut Vec<Profile>, at, deleted: &[String]| add_website(all, at, "https://www.example.com/a", " ", deleted);
        assert_eq!(add(&mut all, 0, &[]).as_deref(), Some("site-example-com"));
        assert_eq!(add(&mut all, 0, &[]).as_deref(), Some("site-example-com-2"));
        assert_eq!(add(&mut all, 1, &["personal-site-example-com".into()]).as_deref(), Some("personal-site-example-com-2"));
        assert_eq!(add_website(&mut all, 0, "me@example.com", "", &[]), None);
        assert_eq!(problems(&all), Vec::<String>::new());
        let gone = delete(&mut all, 1);
        assert!(gone.contains(&"personal-site-example-com-2".to_string()) && gone.contains(&"personal-microsoft".to_string()));
    }

    #[test]
    fn a_website_doesnt_count_as_the_service() {
        let mut all = work();
        add_website(&mut all, 0, "github.com", "Second GitHub", &[]).unwrap();
        assert!(all[0].missing().contains(&Service::GitHub));
        assert_eq!(add_service(&mut all, 0, Service::GitHub, "").as_deref(), Some("github"));
    }

    #[test]
    fn apps_move_one_place() {
        let mut p = work().remove(0);
        let ids = |p: &Profile| p.apps.iter().take(3).map(|a| a.id.clone()).collect::<Vec<_>>();
        assert!(shift(&mut p, "gmail", true));
        assert_eq!(ids(&p), ["gmail", "slack", "calendar"]);
        assert!(!shift(&mut p, "gmail", true) && !shift(&mut p, "meet", false) && !shift(&mut p, "nope", false));
    }

    #[test]
    fn atlassian_services_share_a_site() {
        let mut all = work();
        assert_eq!(all[0].atlassian_site(), None);
        add_service(&mut all, 0, Service::Jira, "acme").unwrap();
        assert_eq!(all[0].atlassian_site().as_deref(), Some("acme"));
    }
}
