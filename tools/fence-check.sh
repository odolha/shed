#!/usr/bin/env bash
# Checks Shed's fence for AI tabs against the Claude Code installed here:
# a fenced Claude Code tries to read and write a sibling project (file
# tools, shell commands, a way out of the sandbox) and to work in its own,
# then again with the sibling granted for reading; prints what happened.
#
#     tools/fence-check.sh          # offline: a made-up home folder under /tmp and a
#                                   # stand-in API on localhost; no account, no API calls
#     tools/fence-check.sh --real   # the real Claude, with your account (a few small
#                                   # requests, model $CLAUDE_MODEL or haiku), in a folder
#                                   # it makes in your home folder and deletes after
#
# Options: --keep keeps the folders. SHED=… and CLAUDE=… pick the programs
# (default: those on the PATH). Shell commands are sandboxed only where
# Claude Code's sandbox runs: on Linux it needs bubblewrap and socat.
set -euo pipefail
exec python3 -I "$(dirname "$0")/fence-check/check.py" "$@"
