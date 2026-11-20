#!/bin/sh
# Run a command inside probe-env.sb with HOME pointing at a temporary directory.
# Usage: sbx.sh <temp-home> <command> [args...]
# Refuses to run unless <temp-home> is a directory under a temp root (/tmp, /private/tmp, /var/folders) whose parent
# carries the .agy-probe-root marker written by make-fixture.ts, and never inside the real home.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
th=$(cd "$1" && pwd -P)
shift
real=$(cd "$HOME" && pwd -P)
case "$th" in
  "$real"|"$real"/*) echo "refusing: temp home is inside the real home" >&2; exit 2 ;;
esac
case "$th" in
  /tmp/*|/private/tmp/*|/var/folders/*|/private/var/folders/*) ;;
  *) echo "refusing: temp home is not under a temporary directory" >&2; exit 2 ;;
esac
[ -f "$(dirname "$th")/.agy-probe-root" ] || { echo "refusing: no .agy-probe-root next to the temp home (run make-fixture.ts first)" >&2; exit 2; }
exec env AGY_PROBE_TEMP_HOME="$th" HOME="$th" TMPDIR="$th/tmp" XDG_CONFIG_HOME="$th/.config" \
  sandbox-exec \
  -D "H_GEMINI=$real/.gemini" -D "H_ANTIGRAVITY=$real/.antigravity" -D "H_CODEX=$real/.codex" \
  -D "H_AGENTS=$real/.agents" -D "H_CTXHUB=$real/.ctxhub" -D "H_CTXCFG=$real/.config/ctxhub" \
  -D "H_KEYCHAINS=$real/Library/Keychains" \
  -f "$here/probe-env.sb" "$@"
