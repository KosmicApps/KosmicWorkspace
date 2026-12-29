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

# Run Dock from the source tree: `just run`, or `just run https://meet.google.com/…`
run *args:
    cargo run -p dock --release -- {{args}}

# Install for this user: the program, a launcher that knows where CEF is, and a menu
# entry. Needs `just cef` first. Doesn't change which app opens slack:// links.
install:
    cargo build -p dock --release
    install -Dm755 target/release/dock ~/.local/lib/cosmic-ext-dock/dock
    mkdir -p ~/.local/bin ~/.local/share/applications
    sed "s|@CEF_PATH@|{{CEF_PATH}}|; s|@HOME@|$HOME|" data/dock.sh > ~/.local/bin/cosmic-ext-dock
    chmod 755 ~/.local/bin/cosmic-ext-dock
    install -Dm644 data/dock.svg ~/.local/share/icons/hicolor/scalable/apps/dev.kirkdiamond.Dock.svg
    sed "s|@HOME@|$HOME|" data/dev.kirkdiamond.Dock.desktop > ~/.local/share/applications/dev.kirkdiamond.Dock.desktop
    desktop-file-validate ~/.local/share/applications/dev.kirkdiamond.Dock.desktop
    update-desktop-database -q ~/.local/share/applications || true

# Open slack:// links (from Slack's "Launching…" page) in Dock.
slack-links:
    xdg-mime default dev.kirkdiamond.Dock.desktop x-scheme-handler/slack

# Remove what `just install` added. Sign-ins in ~/.local/share/cosmic-ext-dock stay.
uninstall:
    rm -f ~/.local/lib/cosmic-ext-dock/dock ~/.local/bin/cosmic-ext-dock
    rm -f ~/.local/share/applications/dev.kirkdiamond.Dock.desktop ~/.config/autostart/dev.kirkdiamond.Dock.desktop
    rm -f ~/.local/share/icons/hicolor/scalable/apps/dev.kirkdiamond.Dock.svg

# Phase 0 spike. Extra Chromium switches: DOCK_CEF_FLAGS="ozone-platform=x11 …"
spike *args:
    cargo run -p dock-spike --release -- {{args}}
