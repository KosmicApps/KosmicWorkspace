# Phase 1: the Dock shell

**Goal:** turn the spike into an app you can use every day: several web apps in one COSMIC window, with a sidebar, shortcuts and saved sign-ins.

**Look**
- The web page sits in a rounded frame, with a small gap between it and the window edges and sidebar. Its radius comes from your COSMIC theme.
- Corners are cut and smoothed on the GPU where the page is drawn, so they stay clean while scrolling, resizing and playing video. Clicks on the cut corners don't reach the page.
- The sidebar is 64 px wide, with app icons, a marker on the active app and space for badges.

## Steps (one commit or more each, runnable throughout)
1. **App and config.** Add `dock-core` (shortcuts, config checks, tests) and `dock` (the app). Apps are listed in `cosmic-config`; window size, active app and zoom are saved separately. Keep the spike for testing.
2. **Rounded web frame.** Do this early so you can judge it before the rest is built around it.
3. **Sidebar and switching.** Background apps stay loaded but stop painting. Meet loads on first click. Use bundled or generic icons until favicons arrive in Phase 2.
4. **Profiles.** Apps sharing a profile share sign-ins. Data moves from `~/.cache` to `~/.local/share`, so clearing the cache can't sign you out.
5. **Shortcuts.** Ctrl+1…9, Ctrl+Tab, Ctrl+R, zoom, Ctrl+F with a find bar, Ctrl+W (back to the app's home page) and Ctrl+Q. Dock handles these before the page sees them.
6. **Page dialogs.** `alert()`, `confirm()`, `prompt()` and "leave this page?", drawn in COSMIC style over the page that asked. A background app's dialog waits until you switch to it.
7. **Single instance, links and autostart.** A second launch raises the first window. `dock <url>` and `slack://` links open in the right app. Autostart is off by default. The instance check must run before CEF starts, because two copies can't share a profile folder.
8. **Lower idle cost.** Run CEF when it asks instead of every 8 ms, with a slow fallback timer. The spike used about 6% of a core with one page, so measure again with five.

## Temporary until Phase 2
- Pop-up links: sign-in and same-site links load in place; others open in your browser. Full link routing, badge counts, favicons, downloads and the right-click menu come in Phase 2.
- Camera and mic are allowed only for Meet and Slack, not every site as in the spike.

## Checks
- **Automated:** unit tests, clippy and the clipboard check, using the signed-out profile, local test pages and no real camera or mic.
- **By hand, new:** corners on light and dark pages, every shortcut, dialogs, restart with sign-ins kept, a call that continues while you use another app.
- **By hand, carried over:** WhatsApp, a second monitor with a different scale, dropdowns, pop-up links, clicking a notification. Workspace sign-in is confirmed; a personal account is assumed fine and gets checked when you add one.

## Decisions (Kirk, 29 Dec 2026)
- **Starting apps:** Slack, Gmail, Calendar, WhatsApp and Meet, with the Google apps sharing one profile. Until the Phase 4 picker, adding an app means editing the config file.
- **Closing the window** quits, as in the original Dock. Revisit with the panel applet (Phase 3).
- **Sign-ins:** sign in once more in the new app; the spike's profile isn't copied.
