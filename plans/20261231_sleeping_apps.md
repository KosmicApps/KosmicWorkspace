# Sleeping apps, and an AGENTS.md

**Goal:** free the memory of apps you aren't using. A sleeping app is as it was before its first click: its page is closed, its sign-in is kept, and a click loads it again.

## What you'll see
- **Right-click an icon** for "Sleep", below "Go to home page".
- **Status bar:** Home and Sleep buttons just before the settings cog, for the app in front. They're greyed out when they can't be used.
- **Sleeping the app in front** stays on it and shows "Slack is asleep" with a **Wake** button. Other apps aren't opened, so nothing in them is marked as read.
- **A sleeping icon** is faded, with no unread count, and its tooltip says "asleep". Ctrl+Tab skips it. A click, Ctrl+number or a link to it wakes it.
- **It wakes on the page you were on** if that page belongs to the app, and otherwise on its home page.
- **Settings:** each service gets "Sleep when not in use", off by default: "Frees memory after 3 minutes in the background. While asleep it can't show notifications or unread counts, so leave this off for apps you need to hear from."

## Rules
- **Auto-sleep** counts 3 minutes since the app was last in front, in any profile. The app in front never auto-sleeps. An app that loads with its profile and isn't opened counts from when it loaded.
- **Auto-sleep waits** while the app is in a call, playing sound, downloading, showing a sign-in window or question, or has unsaved changes. It tries again later and never interrupts you with a question.
- **Sleeping by hand** is unavailable during a call or download. If the page has unsaved changes, the usual "leave this page?" question comes first, with the app brought to the front.
- Sleep isn't remembered after a restart: "Open with the profile" decides what loads.

## Build order
1. **AGENTS.md** (details below), so the rest follows it.
2. **Sleep and wake** (`kosmic-workspace/src/shell.rs`). `Slot` gains an asleep state and the time it was last in front. Sleeping drops its page and window, and clears its media use and unread count. Today `set_active` marks every app in the profile as wanted on each switch, so it must leave sleeping ones alone.
3. **Unsaved changes** (`dock-web`). Closing is forced today, which skips the page's own check. Add a close that asks the page first, and reports if it objects.
4. **Menu, buttons, icon and sleeping page** (`view.rs`).
5. **Is it busy?** (`dock-web`). Calls with the mic or camera on are already known. Add sound, and calls joined with both off, through a page script like `media_use.js`.
6. **Auto-sleep.** The decision goes in a new `dock-core/src/sleep.rs`, without UI, so it can be tested. `App` gains `auto_sleep`, which defaults to off so that old settings files still load.
7. **README**, and memory measured before and after sleeping.

## AGENTS.md
Short, for any coding agent, and suitable for a public repo. A one-line `CLAUDE.md` points to it.
- What each crate is for, and where new code belongs: logic without UI goes in `dock-core`.
- Commands: `just check`, the four end-to-end checks and what each covers, and scripted runs.
- **Safety:** automated runs stay signed out, use full `XDG_*` paths in the temporary folder and local pages, and never touch real profiles, the camera or the clipboard. Relative paths once wiped real sign-ins.
- Things that catch people out: `App` fields need a serde default, ids never change, slots come and go so delayed messages use ids, page scripts only cover the top frame, and one program at a time can use a profile folder.
- Plans: `plans/YYYYMMDD_topic.md`, approved before building, committed with the work, with tests, decisions and failed attempts.
- Wording in the app: plain and short, as it is now. Commit, push and release only when asked.

## Risks
- **Sound and silent calls:** CEF has no simple "is it playing?" check, and page scripts don't see embedded frames. I'll test this first within step 5. If a service can't be covered, its setting will say so.
- **Memory saved** varies, as Chromium can share a process between pages. I'll report what I measure on local pages; real services will differ.
- **Clicking an old notification** from an app that has since gone to sleep wakes it, but can't jump to the message.

## Not included
A release, a choice of times, memory limits, a live memory view, a keyboard shortcut for Sleep, and remembering sleep after a restart.

## Acceptance criteria
- [x] Sleep works from the menu and the status bar, for apps in front and in the background, and ends the page's browser.
- [x] A sleeping app stays asleep while you switch between other apps and profiles.
- [x] Waking returns to the right page, still signed in. (Checked with stored data on local pages, not real sign-ins.)
- [x] Auto-sleep follows every rule above, and is off for existing and new services.
- [x] The memory freed is measured and recorded here.
- [x] `AGENTS.md` and `CLAUDE.md` exist, and every command and path in them works.
- Tests that must pass:
  - [x] `dock-core/src/sleep.rs` (new): `sleeps_after_three_minutes`, `never_in_front`, `off_unless_chosen`, `waits_while_busy`, `wakes_on_its_own_pages_only`
  - [x] `dock-core/src/profiles.rs` (new): `settings_without_auto_sleep_still_load`
  - [x] `just shell-check`, with new cases: a page without unsaved changes closes when asked, one with them objects and stays usable, and storage survives closing and reopening
  - [x] `just media-check`, with new cases: sound starting and stopping, and a call connection without mic or camera
  - [x] Existing: `just check`, `just clipboard-check`, `just camera-check`
  - [x] Scripted runs of the app on local pages, with a shortened wait: sleep and wake, front and background, switching profiles, a link to a sleeping app, and auto-sleep on and off
- [x] By hand: how the buttons, icon and sleeping page look in light and dark; a real Meet call with the mic and camera off, left in the background for over 3 minutes with auto-sleep on.

## Decisions & history
- 2026-12-31: Inactive means not in front, rather than no typing or clicking, so what you're looking at never disappears.
- 2026-12-31: Sleeping the app in front stays on it. The original Dock moved to the next app, which could mark its messages as read.
- 2026-12-31: The unread count is cleared, as an old number could be wrong.
- 2026-12-31: Wakes on the last page, not always the home page. Home and Sleep both go in the status bar.
- 2026-12-31: Auto-sleep is its own setting. In Dock it came with loading on first click, after 5 minutes.

### As built (2026-12-31)
- Built as planned. All checks pass: 46 + 18 + 3 unit tests, shell (50), media (29), clipboard (13), camera, and scripted runs of the app.
- **Memory:** on local pages holding 100 MB of data each, sleeping an app freed 75 to 120 MB, and its page's process ended each time. After an app's first download, about 50 MB more stays in the main process until the app is restarted. That's Chromium's own and not the page.
- **Sound and silent calls** are found by `busy.js`, which runs in every frame, embedded ones included. It misses sound from an AudioWorklet and calls that don't use WebRTC. Added websites are the likeliest to do either, so leave auto-sleep off for those. CEF's own audio callback wasn't used: from its interface it's for capturing sound, not for asking whether there is any.
- **The 3 minutes start again** when a call, sound or download ends, and when auto-sleep is turned on, so an app doesn't vanish the moment a call is over.
- **Bringing an app to the front always wakes it,** also by switching to a profile where it was last in front. Only sleeping the app in front leaves it asleep on screen.
- Sleep is also unavailable while a page waits for an answer. A page that hangs is closed after 5 seconds when put to sleep by hand.
- "Go to home page" is now greyed out while a page waits for an answer. Before, it could be clicked and did nothing.
- **Scripted runs:** `host-resolver-rules` can't be passed, as the app splits its Chromium flags at spaces. A local proxy works.
- 2026-12-31: The maintainer did the checks by hand and found no problems.
- 2026-12-31: Released as 0.2.1. All install tests passed, and it's on GitHub and `packages.kosmicapps.com`.
