# Status bar, profiles, Jira and a first settings page

Status: built on 30 Dec 2026; Kirk's hand checks are still to do.

## Context
The band below the page is empty and reserved for status indicators. Kirk wants it to become
a status bar, starting with a camera/mic indicator and a settings cog. Jira joins the
services, and a first settings page replaces editing the config file for common changes.

Kirk also wants profiles, such as Work and Personal, each with its own services and
sign-ins, and a way to switch between them.

## Approach
Four steps, each runnable, one commit or more each.

### 1. Status bar and camera/mic indicator
- The band keeps its height. Status goes on the left, the cog on the right (step 4).
- While any app uses the mic or camera, show an icon for each and the app's name, for
  example "[mic] [camera] Meet". It covers background apps and other profiles ("Meet · Work"),
  one entry per app. Clicking an entry switches to that app. Nothing shows when neither is in use.
- Chromium already reports this (`WebEvent::MediaAccess`); today it only sets `in_call`.
  Store mic and camera separately in `Slot`.
- It means "this app has the device open". Muting inside Meet or Slack usually keeps the mic
  open, so the mic icon stays. The tooltip says "in use", not "live".
- **To check first:** Chromium may count screen sharing as video. If so, tell the two apart,
  so that sharing a screen never shows as the camera.
- An app that is closed, reloaded or crashes must not leave its indicator behind.

### 2. Profiles
- A profile has a name and its own list of services. The sidebar, Ctrl+1…9 and Ctrl+Tab cover
  the current profile only. Each profile remembers which app was in front.
- **Sign-ins:** the Google services in one profile share a sign-in; nothing is shared between
  profiles. So Work and Personal can each have Gmail, on different accounts.
- **Switching:** a button with the profile's name at the left end of the status bar opens a
  menu of profiles. It is hidden while there is only one.
- **In the background:** a profile's apps load the first time you switch to it, then keep
  running, so calls and notifications continue. The cost is memory: two full profiles use
  roughly twice as much. Sleeping idle apps is Phase 4–5 work (idea 12).
- Notifications name the profile when there is more than one; clicking one switches to it.
- Links from outside open in the current profile if it has a matching app, otherwise in the
  first profile that does.
- **Existing set-up:** today's five apps become the first profile, "Work" (can be renamed),
  using the same sign-in folders, so nobody has to sign in again. The old `apps` file is left
  as it was.

### 3. Jira
- New `Service::Jira`, matched on `*.atlassian.net`, with the icon from Atlassian's own
  `@atlaskit/logo` package, listed in the icons README like the others.
- Every Jira has its own address, so adding it asks for the site name (`yoursite` in
  `yoursite.atlassian.net`) and opens `/jira`.
- It has its own sign-in store in each profile. Google sign-in works there but is separate
  from Gmail's. Atlassian's sign-in pages (`id.atlassian.com`) stay inside the app.
- Confluence links on the same site also open in the Jira app, as they share its address.

### 4. Settings page
The cog opens a page in the rounded frame, in place of the web app, using COSMIC's own
settings widgets. The cog again, Escape, or picking any app closes it. Web apps and calls
carry on behind it. Changes apply at once and are saved with `cosmic-config`.

**General**
- Start when I log in. Only works for the installed app, so it is greyed out with a note
  under `just run`.
- Desktop notifications, on or off for all apps.

**Profiles**
- Add, rename and delete. Deleting asks first, then removes that profile's sign-ins from disk
  at the next start. The last profile can't be deleted.

**Services in the chosen profile**
- "Add service" lists Slack, Gmail, Calendar, Meet, WhatsApp and Jira, each once per profile.
- Remove closes the app but keeps its sign-in in case you add it back.
- A new profile starts empty. An empty profile shows an "Add a service" button in place of
  the web page.
- For each: open at start-up or on first click; notifications; camera, microphone and screen
  sharing. Changing that last one reloads the app, so it is locked during a call. It also
  makes WhatsApp voice messages possible.

**About:** version, and a button that opens the settings folder.

### Code notes
- A new `profiles` setting holds the profiles and their apps, built from `apps` on first run.
  `App` gains `notifications`. App ids stay unique across profiles, as zoom is saved by id.
- `App.profile` already names a sign-in folder; it is renamed in code to avoid confusion.
- If the settings file has a mistake, the page is read-only, so the file is never overwritten.
- Slots can now come and go while running, so delayed messages such as a clicked
  notification must name the app by id, not by position.
- Turning camera/mic off must also clear the permission saved in the browser profile
  (`allow_site` only ever grants it).

## Out of scope
- Adding any website, reordering, or the same service twice in one profile (Phase 4 picker).
- Muting a whole profile, or by schedule (idea 11), and a shortcut for switching profiles.
- Opening Jira links from Slack or Gmail in the Jira app: that's Phase 2 link routing. Until
  then they open in the browser.
- Mute buttons in the status bar, and a screen-sharing indicator.
- A Ctrl+, shortcut: Slack uses it for its own preferences.

## Acceptance criteria
- [ ] The indicator appears and clears with the mic and camera, separately, for active and
      background apps; screen sharing alone doesn't light the camera.
- [ ] Jira can be added from settings, shows its icon, and stays signed in after a restart.
- [ ] Gmail in two profiles stays signed in to two different accounts after a restart.
- [ ] A call in one profile continues, with its indicator showing, while another is in front.
- [ ] Every setting works without a restart and is still set after one.
- [ ] The current config file and sign-ins work unchanged.
- [ ] A call continues while settings is open.
- [ ] Unit tests cover the Jira address, site-name checks and turning the old `apps` file into a profile;
      `just check` and `just shell-check` pass. Automated runs stay signed out and use
      Chromium's fake camera and mic.
- [ ] Kirk confirms by hand: a real Meet call, Jira sign-in, switching profiles, and how the bar and page look.

## As built (30 Dec 2026)
- **Screen sharing:** Chromium does report it as video. A page shim (`media_use.js`) watches the
  page's own tracks to tell them apart. If it can't tell, for example for a share started inside
  an embedded frame, the camera shows. Sharing has no indicator of its own.
- **Calls:** an app using the mic, camera or screen can't be removed, have its media setting
  changed, or have its profile deleted.
- **Settings files:** `profiles`, `autostart`, `notifications`. `App.profile` is now `session`.
- "Open at start-up" is called "Open with the profile", as that is when it happens.
- Profiles, Jira and settings went in as one commit, as none can be used without the others.

**Checked automatically:** `just check`, `just media-check` (new), `just shell-check`,
`just clipboard-check`, `just camera-check`, and scripted runs of the real app against a local
server: old app list turned into Work, a call carrying on behind settings and another profile,
separate storage per profile, restart, and deletion.

**A mistake to avoid:** some scripted runs got relative `XDG_*` folders, which are ignored, so
they used Kirk's real folders. With `password-store=basic` that emptied the Slack and Google
cookies. Scripts now refuse to start unless those folders are full paths in the temporary folder.

## Check by hand
- [ ] Sign in to Slack and Google again (see above); check WhatsApp is still linked.
- [ ] A real Meet call: mic and camera show and clear, also from another app and with settings
      open; sharing the screen with the camera off doesn't light the camera.
- [ ] Add a Personal profile with Gmail on another account; switch, restart, both signed in.
- [ ] Add Jira and sign in, including through Google if you use that; restart.
- [ ] Notifications off for one app; click a notification from the other profile.
- [ ] How the status bar, profile menu and settings page look, on light and dark themes.
