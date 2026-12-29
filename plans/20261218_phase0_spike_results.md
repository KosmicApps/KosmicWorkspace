# Phase 0 spike: CEF off-screen in libcosmic — results

## What was built
- `crates/dock-web`: CEF 158 (Chromium 158) via the `cef` crate, rendered off-screen. The app pumps CEF from its update loop on the main thread, so every CEF callback runs on the main thread and only records state. Frames go into a persistent GPU texture per view (`surface.rs`, an iced wgpu custom primitive). Only changed regions are uploaded, in Chromium's own BGRA format, and an open dropdown is written on top.
- `widget::web_view`: draws the frame and forwards mouse (move, buttons, click counts, wheel, drag outside the view), keyboard (Windows key codes and XKB codes, layout-aware letters, CHAR events for text) and IME (preedit and commit) to CEF. The mouse pointer follows the page's cursor.
- Notification shim (renderer process, V8): replaces `window.Notification` and `permissions.query('notifications')`, sends to the browser process, and clicks fire the page's own `onclick`.
- Permissions: everything granted and logged (spike only). Popups are loaded in place. JS dialogs are suppressed.
- `crates/dock-spike`: a window with a URL bar, presets (WhatsApp, Google sign-in, Gmail, Meet, Slack), a local test page, zoom, and a status/log area. Notifications go out through `notify-send --wait`; clicking one fires the page's handler and asks for window focus.

## Verified so far (automated runs)
- CEF starts inside the libcosmic process and its helper processes run from the same binary. It paints into the window and the test page renders correctly.
- The notification shim is installed before page scripts: the page reports `Notification.permission === "granted"`.
- HiDPI works with the headless Ozone backend: a frame at 1.5× is 1763 px wide for a 1175 px view.
- Idle cost with one page: about 6% of one core (almost all of it the 8 ms pump timer in the app process) and about 350 MB PSS across all processes.

## Findings and decisions
0. **Don't draw frames as iced images.** The first version made a new `image::Handle` per frame. iced uploads new images to the GPU in a background worker and draws nothing until that finishes, so every repaint flashed (very visible on hover and scroll). Fixed with the persistent-texture primitive. Under constant animation and scrolling, CEF paints 60 fps and about 57 reach the GPU. The rest land in the same redraw tick, and pacing redraws to CEF's frames would recover them.
1. **Ozone backend: use `headless`.** Chromium's Wayland backend ignores the scale we give off-screen browsers, so pages render at 1× and are stretched (blurry). `headless` and `x11` both honour it. `headless` is the default; override with `DOCK_CEF_FLAGS="ozone-platform=x11"`.
   - Consequence, confirmed by hand (24 Dec): with `headless`, the clipboard is private to the app. Copy and paste work within the test page, but nothing crosses to or from other apps. `crates/dock-web/src/clipboard.rs` now bridges it (finding 14).
2. **Profiles must sit directly inside the root cache folder**, e.g. `<root>/profile-work`, not `<root>/profiles/work`. Chrome rejects deeper ones.
3. **Create browsers asynchronously.** A new profile's request context loads in the background, so `create_browser_sync` fails until it's ready. `WebView` now uses async creation and keeps the browser from `on_after_created`.
4. **`Notification` must be defined non-configurable.** Chrome installs secure-context interfaces after `OnContextCreated`, which replaced a normal definition.
5. **COSMIC has no GlobalShortcuts portal** (`org.freedesktop.portal.GlobalShortcuts` is missing). Idea 5 falls back to COSMIC custom shortcuts that run `dock activate <id>`.
6. **Meet needs the "Google Chrome" client-hint brand.** With only "Chromium", Meet's call setup was rejected by Chromium 158's WebRTC (Opus payload type 111 "codec collision") and calls stayed black. `brand.rs` adds the brand to `Sec-CH-UA` headers and `navigator.userAgentData`. The collision lines still print, but only as warnings.
7. **Store camera/mic grants as content settings.** Otherwise `permissions.query` says "prompt" and Meet waits for Chrome's permission bubble, which never comes.
8. Meet works (18 Dec): you joined a call with the C920 camera and mic. Meet opens and closes the camera several times while joining, which is normal. Two harmless-looking `compound_image_backing ... kMemory` GPU errors appeared once video started.
9. Tests must never use the real camera or mic, or kill the spike while they stream. A test run did both just before the C920 dropped off USB and needed replugging. Automated runs use `--use-fake-device-for-media-stream` and the `DOCK_SPIKE_PROFILE=automation` profile.
10. **Screen sharing needs two things on Wayland.** (a) `enable-features=WebRTCPipeWireCapturer`, otherwise WebRTC uses the X11 capturer and shares nothing. (b) `engine::pump` must also run GLib's default main context. WebRTC's portal client uses GDBus callbacks that only fire there, and with CEF's external message pump nothing ran them, so the share started with no picker and every frame failed. Both verified: the portal session starts and waits on COSMIC's picker.
11. **Choosing screen or window.** CEF turns every `getDisplayMedia` into `screen:-1:0`, so COSMIC's picker only lists monitors. `shims/display_media.js` replaces `getDisplayMedia`: it asks Dock (process message `dock.share`, `WebEvent::ShareRequested`), the user picks "Entire screen" or "A window", and the shim requests a `screen:-1:0` or `window:-1:0` desktop source, which CEF passes through to the portal. Cancel rejects with `NotAllowedError`. System audio is not shared, since it would feed the call's own audio back in. The patch retries on the next task because `MediaDevices`, like `Notification`, arrives after `OnContextCreated`.
12. **Known gap:** while a portal picker is open, quitting the spike waits until the picker closes.
13. Cookies currently live in `~/.cache/dock-spike/`. The real app should keep profiles in `~/.local/share` so a cache clean doesn't sign you out.
14. **Clipboard bridge** (24 Dec, plan: `20261224_clipboard_bridge.md`). Chromium's private clipboard is shared by all profiles, so a hidden helper page syncs it with the system one and pages keep real, trusted paste events.
   - The helper needs its own `https` origin (answered by a CEF resource handler): CEF ignores clipboard permission for `file://`. It also needs focus, which doesn't blur the visible page.
   - Chromium's `clipboardchange` event reports every copy, including pages' own Copy buttons, so no shim is needed.
   - Input typed during a paste is held until it loads. Pasting what Dock itself copied skips the load, which keeps sites' private formats.
   - `just clipboard-check` covers this without a window or the real clipboard: 13 checks pass; text takes about 30–40 ms, a 4K image about 100 ms to paste and 480 ms to copy.

## Still to check by hand (needs you at the keyboard)
Run `just spike` (first time: `just cef` if `~/.local/share/cef` is missing). Report what fails.
- [x] Test page 1: typing, accents, emoji, an IME if you use one; Enter and Tab; Ctrl+A/C/V within the page; **copy in the page then paste in another app, and the other way round**; Shift+arrows; double/triple click.
  - 24 Dec: copy/paste within the page works; to and from other apps **fails** both ways (finding 1). Fixed by the bridge (finding 14) and confirmed by hand. Accents, emoji and the rest of typing: OK, from memory of earlier use.
- [x] Clipboard bridge (24 Dec, "all seems perfect"): text both ways with another app, Ctrl+X; a COSMIC screenshot into the dashed box; "Copy text" and "Copy image" pasted elsewhere; bold text into LibreOffice.
- [ ] Test page 2: hand cursor on hover; the `<select>` dropdown opens and is clickable; scrolling (wheel and touchpad); the two popup links load in place.
  - 24 Dec: hover cursor OK. The rest is not reported yet.
- [ ] Test page 3: "Show a notification" shows a COSMIC notification; clicking it logs "notification clicked" and brings the window forward.
  - 24 Dec: reported OK; click-through not separately confirmed.
- [x] Test page 5: the file input opens a file dialog (24 Dec). `alert()` shows nothing, as expected: the spike suppresses JS dialogs.
- [x] Test page 4: camera + mic preview (diagnostics OK); **Share screen opens the COSMIC portal picker and shows the shared screen**.
- [ ] WhatsApp preset: loads past "browser not supported", the QR code shows, and linking works.
  - 24 Dec: put off by choice, to test later. Not tested yet.
- [ ] Google sign-in preset: a Workspace account and a personal account. Watch for "This browser or app may not be secure".
  - 24 Dec: sign-in OK, and the session survived restarts of the spike. Not yet confirmed whether both account types were tried.
  - 29 Dec: confirmed with a Workspace account. A personal account is assumed to work and gets checked when one is added.
- [x] Meet preset: join a test call with camera and mic.
- [x] Meet: video is smooth; sharing a screen works.
- [x] Meet: sharing a single window, via the spike's screen-or-window bar (18 Dec).
- [ ] Resize the window and move it to another monitor with a different scale: the page stays sharp and the right size.
- [x] Watch `fps painted` while scrolling a long page: is it smooth? (24 Dec: smooth.)

## Gate
**Decision (24 Dec 2026): go.** Screen sharing, Google sign-in and scrolling all work off-screen, and the clipboard is bridged. Carried into Phase 1 as open checks: WhatsApp, the second Google account type, a second monitor with a different scale, the dropdown, the popup links, and clicking a notification.

Go if the hand checks pass, or fail only on things with a known fix (clipboard bridge, popups, dialogs). Stop and re-plan if screen share or Google sign-in can't work off-screen, or scrolling isn't smooth enough after moving frames to the GPU.

## Known gaps (expected, not failures)
- Frames are still copied once on the CPU and uploaded (dirty regions only). The zero-copy path (`accelerated_osr`, dmabuf import into the same texture slot) comes after the gate, behind a check that CEF and libcosmic agree on the wgpu version.
- The pump runs every 8 ms even when idle. Next step: use `on_schedule_message_pump_work` to pump only when CEF asks.
- The file chooser opens (24 Dec), but picking a file and uploading it is not checked yet.
- No context menu, downloads, find, or JS dialogs yet: those are Phase 1 and 2.
