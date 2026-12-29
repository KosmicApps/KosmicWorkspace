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

# Phase 0 spike. Extra Chromium switches: DOCK_CEF_FLAGS="ozone-platform=x11 …"
spike *args:
    cargo run -p dock-spike --release -- {{args}}
