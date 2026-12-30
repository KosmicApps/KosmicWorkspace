# CEF binaries: run `just cef` once (downloads ~1.6 GB to ~/.local/share/cef).
export CEF_PATH := env("CEF_PATH", env("HOME") / ".local/share/cef")
export LD_LIBRARY_PATH := CEF_PATH + ":" + env("LD_LIBRARY_PATH", "")

default: check

# Download and unpack the CEF version the `cef` crate expects.
cef:
    cargo install --locked export-cef-dir@158.1.1
    export-cef-dir --force {{CEF_PATH}}

check:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# End-to-end clipboard bridge check: no window, never touches the real clipboard.
clipboard-check:
    cargo run -p dock-web --release --example clipboard_check

# Dialogs, find, permissions, background views and pumping: no window, no real sites.
shell-check:
    cargo run -p dock-web --release --example shell_check

# Checks that camera video plays, with Chromium's fake camera. No window.
camera-check:
    cargo run -p dock-web --release --example camera_check

# Checks the camera, mic and screen-share indicators, with fake devices. No window.
media-check:
    cargo run -p dock-web --release --example media_check

# Run KosmicWorkspace from the source tree: `just run`, or `just run https://meet.google.com/…`
run *args:
    cargo run -p kosmic-workspace --release -- {{args}}

# Install for this user: the program, a launcher that knows where CEF is, and a menu
# entry. Needs `just cef` first. Doesn't change which app opens slack:// links.
install:
    cargo build -p kosmic-workspace --release
    install -Dm755 target/release/kosmic-workspace ~/.local/lib/kosmic-workspace/kosmic-workspace
    mkdir -p ~/.local/bin ~/.local/share/applications
    sed "s|@CEF_PATH@|{{CEF_PATH}}|; s|@HOME@|$HOME|" data/kosmic-workspace.sh > ~/.local/bin/kosmic-workspace
    chmod 755 ~/.local/bin/kosmic-workspace
    install -Dm644 data/kosmic-workspace.svg ~/.local/share/icons/hicolor/scalable/apps/com.kosmicapps.Workspace.svg
    sed "s|@HOME@|$HOME|" data/com.kosmicapps.Workspace.desktop > ~/.local/share/applications/com.kosmicapps.Workspace.desktop
    desktop-file-validate ~/.local/share/applications/com.kosmicapps.Workspace.desktop
    update-desktop-database -q ~/.local/share/applications || true

# Open slack:// links (from Slack's "Launching…" page) in KosmicWorkspace.
slack-links:
    xdg-mime default com.kosmicapps.Workspace.desktop x-scheme-handler/slack

# Remove what `just install` added. Sign-ins in ~/.local/share/kosmic-workspace stay.
uninstall:
    rm -f ~/.local/lib/kosmic-workspace/kosmic-workspace ~/.local/bin/kosmic-workspace
    rm -f ~/.local/share/applications/com.kosmicapps.Workspace.desktop ~/.config/autostart/com.kosmicapps.Workspace.desktop
    rm -f ~/.local/share/icons/hicolor/scalable/apps/com.kosmicapps.Workspace.svg

# Phase 0 spike. Extra Chromium switches: KOSMIC_WORKSPACE_CEF_FLAGS="ozone-platform=x11 …"
spike *args:
    cargo run -p dock-spike --release -- {{args}}
