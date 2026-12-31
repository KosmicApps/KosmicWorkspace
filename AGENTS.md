# Working on KosmicWorkspace

Web apps side by side in one window, for the COSMIC desktop. Rust, libcosmic, and Chromium through
CEF, drawn off-screen. `README.md` says what it does and how to build it. This repo is public: keep
personal details, real accounts and private addresses out of code, plans and commits.

## Where things are
- `crates/dock-core`: the rules, without UI or browser code, so they can be unit tested. Services,
  profiles, links, unread counts, shortcuts, sleep. **Put new logic here if it can go here.**
- `crates/dock-web`: one off-screen browser (`WebView`), and what its page asks for (`WebEvent`).
  Scripts put into pages are in `src/shims`.
- `crates/kosmic-workspace`: the app. `shell.rs` holds state and messages, `view.rs` the window,
  `settings.rs` the settings page, `store.rs` what's saved.
- `crates/dock-spike`: the first experiment, kept for trying Chromium switches.
- "Dock" in names is what the app was first called. Leave those names alone.

## Commands
- `just cef`: downloads CEF. Once, about 1.6 GB.
- `just check`: clippy with warnings as errors, and the unit tests. Run it before saying you're done.
- End-to-end checks, without a window, real sites or real devices. Run those your change touches:
  - `just shell-check`: dialogs, find, links, downloads, badges, sign-in windows, closing.
  - `just media-check`: camera, microphone, screen sharing, sound and calls.
  - `just camera-check`: camera video plays.
  - `just clipboard-check`: copy and paste, without touching the real clipboard.
- `just run`: opens the app with the user's **real** sign-ins. Leave that to them.
- Use `just`, or set `CEF_PATH` and `LD_LIBRARY_PATH` as the `justfile` does.

There's no `cargo fmt` check, and the code isn't formatted with it. Match what's around you.

## Safety in automated runs
Runs of the app by an agent are scripted (`--features script`; the steps are in
`crates/kosmic-workspace/src/script.rs`) and use local pages.
- Set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` to **full paths** in a temporary
  folder. Relative paths are ignored, so the real folders are used: that once wiped real sign-ins.
- Never use real accounts, sites, cameras, microphones or the clipboard, or take pictures of the
  desktop. The script's `shot` only shows the app's own window.
- Use a private D-Bus session, and put a stand-in `xdg-open` and `notify-send` first in `PATH`, or
  links and notifications reach the real desktop.
- Without a keyring, pages hang unless Chromium gets `password-store=basic`. Only ever use that with
  temporary folders.
- Send every address to a local server: pass `proxy-server=` and `ignore-certificate-errors` in
  `KOSMIC_WORKSPACE_CEF_FLAGS`, with a small proxy that connects everything to it. The flags are split
  at spaces, so `host-resolver-rules` can't be used.
- A private D-Bus session starts its own desktop portal, which outlives the app. Stop that too.
- Stop only the processes you started.

## Easy to get wrong
- Profiles and apps are saved in the user's settings. A new field on `App` needs a serde default and
  a test that older settings still load. Never change an app's `id` or `session`: zoom, icons and
  sign-ins are kept by them.
- Slots come and go while the app runs. A message that arrives later, such as a clicked
  notification, must name the app by id and not by position.
- `Slot::view` is `None` until an app is first opened, and again while it sleeps.
- CEF runs its callbacks inside `engine::pump`, on the main thread. Don't hold a borrow of `Shared`
  while calling into CEF, as it may call straight back.
- Most page scripts run in the top frame only; `busy.js` runs in every frame. None of them see
  workers, so notifications from a service worker don't arrive.
- Two copies can't share a profile folder. `instance.rs` settles that before CEF starts.
- The `cef` version is in both `Cargo.toml` and the `justfile`.

## Plans
- Larger work starts with a short plan in `plans/YYYYMMDD_topic.md`, approved before building and
  committed with the work.
- It says what the user will see, what's left out, and how we'll know it works, naming the tests.
- Record decisions and failed attempts in it as they happen, with the evidence.
- Read the related plans first. They hold findings about CEF, Wayland and the services.

## Style
- Text in the app is short and plain, in British English, and says what will happen: "Needed for calls
  and voice messages. Reloads the app."
- Comments say why, in a sentence. Tests are named after what they prove.
- Use COSMIC's own widgets, theme colours and symbolic icons, and check light and dark.
- When a feature changes what users see, update `README.md`.
- Commit, push, tag or release only when asked. A pushed tag publishes a release.
