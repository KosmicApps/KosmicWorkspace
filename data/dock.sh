#!/bin/sh
# Starts Dock with CEF's libraries. Installed by `just install`.
export CEF_PATH="@CEF_PATH@"
export LD_LIBRARY_PATH="$CEF_PATH"
export DOCK_LAUNCHER="@HOME@/.local/bin/cosmic-ext-dock"
exec "@HOME@/.local/lib/cosmic-ext-dock/dock" "$@"
