#!/bin/sh
# Starts KosmicWorkspace with CEF's libraries. Installed by `just install`.
export CEF_PATH="@CEF_PATH@"
export LD_LIBRARY_PATH="$CEF_PATH"
export KOSMIC_WORKSPACE_LAUNCHER="@HOME@/.local/bin/kosmic-workspace"
exec "@HOME@/.local/lib/kosmic-workspace/kosmic-workspace" "$@"
