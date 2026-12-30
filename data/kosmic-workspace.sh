#!/bin/sh
# Starts KosmicWorkspace with its own copy of CEF, the browser engine.
export CEF_PATH="@CEF_PATH@"
export LD_LIBRARY_PATH="$CEF_PATH"
export KOSMIC_WORKSPACE_LAUNCHER="@LAUNCHER@"
exec "@PROGRAM@" "$@"
