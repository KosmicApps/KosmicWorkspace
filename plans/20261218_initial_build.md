# Initial build: a COSMIC-native web-app dock on CEF

## Context
`~/Code/dock` is a friend's Electron app that hosts web apps (Slack, Gmail, Calendar, WhatsApp, Meet) behind an icon sidebar, with badges, notifications, link routing, sleeping and pop-outs. This rebuilds it from scratch in Rust with libcosmic and CEF (Chromium Embedded Framework), keeps its best behaviour, and adds ideas 1–15. Working name: `cosmic-ext-dock` (binary `dock`); rename before any release. Branch: `initial`.

## Approach
Cargo workspace, built in phases. One commit per logical change; each phase ends runnable. Phase 0 is a go/no-go gate.

**Crates**
- `dock-core`: pure logic, no CEF or UI. Link routing, redirect unwrapping, tracking-parameter removal, badge parsers, permissions, shortcuts, gestures, recipes, focus schedules. Port Dock's vitest cases as Rust tests.
- `dock-web`: CEF wrapper (`cef` crate from tauri-apps/cef-rs). Helper subprocess, off-screen rendering into an iced/wgpu texture, input and IME forwarding, injected scripts, handlers for title, popups, navigation, permissions, downloads, context menu and find.
- `dock`: the libcosmic app. Sidebar, app views, settings, quick switcher, notification inbox, D-Bus service.
- `dock-applet`: COSMIC panel applet, talking to `dock` over D-Bus.

**Phase 0: CEF spike (gate)**
- One libcosmic window showing WhatsApp Web through off-screen CEF, with typing, IME, scrolling, copy and paste, and HiDPI.
- Check Google sign-in, a Meet call with camera and mic, and Wayland screen share through the PipeWire portal.
- If off-screen rendering can't do calls or screen share well enough, stop and re-plan: fall back to separate web windows managed by a COSMIC shell.

**Phase 1: shell**
- Sidebar with icons and badges, switching, Ctrl+1…9, Ctrl+Tab, Ctrl+R, zoom, find bar (Ctrl+F), Ctrl+W, size and active app saved.
- One CEF request context per profile (each with its own cache folder). Chrome user agent; Dock's Google sign-in trick.
- Single instance over D-Bus; `dock <url>` and the `slack://` handler; autostart.
- Clipboard bridge for text, formatted text and images (`plans/20261224_clipboard_bridge.md`).
- JS dialogs: `alert()`, `confirm()` and `prompt()`, which the spike suppresses.

**Phase 2: web integration**
- Badges from page titles; favicons cached, with icon overrides.
- Notifications: an injected `Notification` shim sends to freedesktop notifications with a click action that raises the app and runs the page's own handler.
- Link routing from `dock-core` hooked into navigation and popup handlers, including mailto, cross-app links and fallback during calls.
- Permissions per app (media only for media hosts), downloads to ~/Downloads with a notification, spellcheck, a native context menu, mouse gestures, Meet headset-mute sync.

**Phase 3: COSMIC integration (ideas 1–5)**
1. Panel applet: total unread, a popup with each app's badge and last notification, click to jump.
2. COSMIC theme and accent throughout; native header bar and context drawers.
3. All settings in `cosmic-config` (applied live), state kept separately; settings page in a context drawer.
4. Do Not Disturb through COSMIC's notification settings while screen sharing; an "In a call" indicator in the applet.
5. Super+N shortcuts that work from anywhere, via the GlobalShortcuts portal if COSMIC offers it, otherwise COSMIC custom shortcuts that run `dock activate <id>`.

**Phase 4: apps and accounts (ideas 6–8)**
6. Recipes: built-in RON files (about 20 apps: Slack, Gmail, Calendar, Meet, WhatsApp, Teams, Discord, Telegram, Messenger, Outlook, Linear, Notion, GitHub and so on), plus user recipes in the config folder; add from a picker.
7. Profiles: any recipe can be added several times, each with its own profile; profiles are named and shared on purpose.
8. `cosmic-ext-accounts` behind a feature flag: label profiles with their signed-in account; option to send mailto to CosmicMail.

**Phase 5: features (ideas 9–15)**
9. Quick switcher (Ctrl+K): fuzzy search across apps and recent notifications.
10. Notification inbox: kept on disk, grouped by app, click to open, clear all.
11. Focus schedules per app (e.g. work apps muted after 18:00 and at weekends); muted apps keep badges but don't notify.
12. Smarter sleeping: Dock's call-aware sleep plus a per-app memory limit, and a live memory view in settings and the applet.
13. User CSS/JS per app from the config folder, applied on load and reloaded when edited.
14. Tracker blocking with Brave's `adblock` crate and EasyPrivacy, in the resource request handler; on by default, with an allow list per app.
15. Pop-out windows that move a running app (no reload), with "Send to workspace/monitor" through COSMIC's toplevel and workspace protocols.

## Risks to check early
- Off-screen rendering performance and IME under Wayland; screen share from off-screen CEF.
- CEF has no web notifications support, so the shim misses service-worker notifications (same as Dock).
- Mapping CEF renderer processes to apps for memory figures (idea 12).
- Whether COSMIC lets an app request global shortcuts (idea 5) and move windows to workspaces (idea 15).
- CEF adds about 200 MB to the package; packaging (Flatpak/deb/rpm) is a later plan.

## Out of scope
- Releases, packaging and a website. Sync, accounts in the cloud, telemetry. macOS and Windows.

## Acceptance criteria
- [x] Phase 0 gate passed and written up in `plans/`.
- [ ] Everything Dock does works here: badges, click-through notifications, routing, sign-in, calls with screen share, sleep, pop-outs.
- [ ] Ideas 1–15 each work as described above.
- [ ] `cargo test` passes, including the ported Dock routing and badge cases; `cargo clippy` is clean.
