#!/bin/sh
# Starts CosmicWorkspace with CEF's libraries. Installed by `just install`.
export CEF_PATH="@CEF_PATH@"
export LD_LIBRARY_PATH="$CEF_PATH"
export COSMIC_WORKSPACE_LAUNCHER="@HOME@/.local/bin/cosmic-workspace"
exec "@HOME@/.local/lib/cosmic-workspace/cosmic-workspace" "$@"
