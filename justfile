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

# Run CosmicWorkspace from the source tree: `just run`, or `just run https://meet.google.com/…`
run *args:
    cargo run -p cosmic-workspace --release -- {{args}}

# Install for this user: the program, a launcher that knows where CEF is, and a menu
# entry. Needs `just cef` first. Doesn't change which app opens slack:// links.
install:
    cargo build -p cosmic-workspace --release
    install -Dm755 target/release/cosmic-workspace ~/.local/lib/cosmic-workspace/cosmic-workspace
    mkdir -p ~/.local/bin ~/.local/share/applications
    sed "s|@CEF_PATH@|{{CEF_PATH}}|; s|@HOME@|$HOME|" data/cosmic-workspace.sh > ~/.local/bin/cosmic-workspace
    chmod 755 ~/.local/bin/cosmic-workspace
    install -Dm644 data/cosmic-workspace.svg ~/.local/share/icons/hicolor/scalable/apps/dev.kirkdiamond.CosmicWorkspace.svg
    sed "s|@HOME@|$HOME|" data/dev.kirkdiamond.CosmicWorkspace.desktop > ~/.local/share/applications/dev.kirkdiamond.CosmicWorkspace.desktop
    desktop-file-validate ~/.local/share/applications/dev.kirkdiamond.CosmicWorkspace.desktop
    update-desktop-database -q ~/.local/share/applications || true

# Open slack:// links (from Slack's "Launching…" page) in CosmicWorkspace.
slack-links:
    xdg-mime default dev.kirkdiamond.CosmicWorkspace.desktop x-scheme-handler/slack

# Remove what `just install` added. Sign-ins in ~/.local/share/cosmic-workspace stay.
uninstall:
    rm -f ~/.local/lib/cosmic-workspace/cosmic-workspace ~/.local/bin/cosmic-workspace
    rm -f ~/.local/share/applications/dev.kirkdiamond.CosmicWorkspace.desktop ~/.config/autostart/dev.kirkdiamond.CosmicWorkspace.desktop
    rm -f ~/.local/share/icons/hicolor/scalable/apps/dev.kirkdiamond.CosmicWorkspace.svg

# Phase 0 spike. Extra Chromium switches: COSMIC_WORKSPACE_CEF_FLAGS="ozone-platform=x11 …"
spike *args:
    cargo run -p dock-spike --release -- {{args}}
