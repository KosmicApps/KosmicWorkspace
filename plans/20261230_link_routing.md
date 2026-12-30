# Open links in the app they belong to

Status: built on 30 Dec 2026; Kirk's hand checks are still to do.

## Context
A Jira link clicked in Slack opens in the browser. Kirk wants it to open in CosmicWorkspace's
Jira, and Slack links to open in its Slack. This is the link routing planned for Phase 2.

Today a page's new-window links stay in the app if they are its own, and otherwise go to the
browser (`links::popup`). Links from outside already find the right app (`links::external`).

## Approach
### 1. Between apps
- A clicked link goes to the app in the **same profile** whose hosts match, and that app comes
  to the front. This works for every service: Jira, Slack, Meet, Calendar, Gmail and WhatsApp.
- The app's own links stay in it, as now. Links no app in the profile has go to the browser. So
  does a Jira link for a different site from the one that was added.
- Only real clicks count, so a page can't switch apps by itself.
- Same-tab links are covered too, not only those that ask for a new window
  (CEF's `on_before_browse`). Only for clicks on the app's own pages, never for redirects or
  sign-in pages, so sign-ins aren't interrupted.
- If the target app is in a call, the link opens in the browser and a notice says why.
- The link replaces what the target app was showing. If that has unsaved changes, the page's own
  "Leave this page?" question appears first.

### 2. Slack message links
- Links such as `acme.slack.com/archives/…` lead to Slack's "Launching…" page, which then calls
  `slack://…`. Catch that call inside the app and load the matching web address instead, with
  the existing `links::slack_web_url`.
- **To check first, with Kirk:** what that page sends for a link to one message, and whether it
  lands on the message or only its channel.

### 3. Slack links from other programs
- A Slack link clicked in the browser reaches us the same way: the "Launching…" page calls
  `slack://`, which the desktop hands to the app registered for it. Today that is the old Dock.
- Add "Open Slack links from other programs" to settings, under General. Turning it on registers
  CosmicWorkspace; turning it off gives the links back to the app that had them before.
- It needs the installed app (`just install`), so it is greyed out until then, like autostart.

## Out of scope
- Jira and other `https` links clicked in other programs: the desktop sends all of those to the
  default browser. `cosmic-workspace <link>` does open them.
- Opening links in another profile, a setting to prefer the browser, and removing tracking
  parameters.
- Email (`mailto:`) links, which still go to the default mail app.

## Acceptance criteria
- [ ] A Jira link in Slack opens that ticket in Jira here; a Slack link in Jira or Gmail opens in
      Slack here.
- [ ] Other links still open in the browser; signing in to each service still works.
- [ ] A link to an app in a call doesn't disturb the call.
- [ ] With the setting on, a Slack link clicked in the browser opens here; off restores the old
      Dock.
- [ ] Unit tests cover the routing rules. Scripted runs use a local server and isolated folders,
      and never change the real `slack://` registration.
- [ ] Kirk confirms by hand with real Slack and Jira links.

## As built (30 Dec 2026)
- `links::popup` and `links::navigation` decide; `WebView` asks the app through `Options::claim`
  before a page is replaced, and `Dock::follow` acts on the answer.
- Same-tab links to sites no app has still load in place, as before: they can be company sign-in
  pages.
- A same-tab link from a page with unsaved changes asks "Leave this page?" even though the page
  stays. Chromium asks before we hear about the link.
- **Registration:** `xdg-mime` skips desktop entries whose command is quoted, like the old Dock's,
  and falls back to any app declaring the scheme. So our entry has an unquoted command and doesn't
  declare `slack://`; the setting alone decides.

**Checked automatically:** `just check`, all four web view checks (`shell-check` now covers claimed
links), and a scripted run with a local server: ticket, Slack message, Meet, browser, app in a
call, and the setting on and off.

## Check by hand
- [ ] Click a Jira ticket in Slack, and a Slack link in Jira or Gmail.
- [ ] A link to one Slack message: does it land on the message, or only the channel?
- [ ] `just install`, turn on the setting, click a Slack link in the browser; turn it off again.
