# CEF binaries: run `just cef` once (downloads ~1.6 GB to ~/.local/share/cef).
export CEF_PATH := env("CEF_PATH", env("HOME") / ".local/share/cef")
export LD_LIBRARY_PATH := CEF_PATH + ":" + env("LD_LIBRARY_PATH", "")

default: check

# Download and unpack the CEF version the `cef` crate expects.
cef:
    # The same version as `cef` in Cargo.toml.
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
    sed "s|@CEF_PATH@|{{CEF_PATH}}|; s|@LAUNCHER@|$HOME/.local/bin/kosmic-workspace|; s|@PROGRAM@|$HOME/.local/lib/kosmic-workspace/kosmic-workspace|" data/kosmic-workspace.sh > ~/.local/bin/kosmic-workspace
    chmod 755 ~/.local/bin/kosmic-workspace
    install -Dm644 data/kosmic-workspace.svg ~/.local/share/icons/hicolor/scalable/apps/com.kosmicapps.Workspace.svg
    sed "s|@LAUNCHER@|$HOME/.local/bin/kosmic-workspace|" data/com.kosmicapps.Workspace.desktop > ~/.local/share/applications/com.kosmicapps.Workspace.desktop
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

# Put the files for the packages in target/pkg: the program, a stripped copy of CEF, and
# the launcher, menu entry and apt source file with their final paths.
stage:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -p kosmic-workspace --release --locked
    pkg=target/pkg lib=target/pkg/lib
    rm -rf "$pkg"
    mkdir -p "$lib/locales"
    install -m755 target/release/kosmic-workspace "$lib/kosmic-workspace"
    # Not chrome-sandbox: it's only for systems without user namespaces, and needs setuid root.
    cp "{{CEF_PATH}}"/{libcef.so,libvk_swiftshader.so,libvulkan.so.1,vk_swiftshader_icd.json,icudtl.dat,v8_context_snapshot.bin} "{{CEF_PATH}}"/*.pak "$lib/"
    cp "{{CEF_PATH}}"/locales/*.pak "$lib/locales/"
    cp "{{CEF_PATH}}/CREDITS.html" "$pkg/"
    chmod u+w "$lib"/*.so*
    strip --strip-unneeded "$lib/kosmic-workspace" "$lib"/*.so*
    sed 's|@CEF_PATH@|/usr/lib/kosmic-workspace|; s|@LAUNCHER@|/usr/bin/kosmic-workspace|; s|@PROGRAM@|/usr/lib/kosmic-workspace/kosmic-workspace|' data/kosmic-workspace.sh > "$pkg/launcher"
    sed 's|@LAUNCHER@|/usr/bin/kosmic-workspace|' data/com.kosmicapps.Workspace.desktop > "$pkg/com.kosmicapps.Workspace.desktop"
    packaging/apt-source.sh packaging/kosmicapps.asc > "$pkg/kosmicapps.sources"

# Build a .deb in dist. Needs `just stage` first, and `cargo install cargo-deb`.
deb:
    mkdir -p dist
    cargo deb -p kosmic-workspace --no-build --no-strip --output dist/

# Build an .rpm in dist. Needs `just stage` first, and `cargo install cargo-generate-rpm`.
rpm:
    mkdir -p dist
    cargo generate-rpm -p crates/kosmic-workspace --payload-compress zstd --output dist/
