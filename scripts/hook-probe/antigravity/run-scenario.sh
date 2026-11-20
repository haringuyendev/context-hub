#!/bin/sh
# Run one `agy -p` turn against the fake local Gemini model, entirely inside the sandbox profile.
# Usage: run-scenario.sh <temp-dir> <scenario.json> <prompt> [extra agy args...]
# <temp-dir> holds home/ (temporary HOME, prepared by the caller), repo/ (dummy git repo), out/ (hook + MCP records),
# llm/ (requests the fake model received). The fake model listens on 127.0.0.1 only; nothing else is reachable.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
t=$(cd "$1" && pwd -P)
scenario=$2
prompt=$3
shift 3
# guard, before anything is deleted: a temp dir outside the real home that make-fixture.ts created
real=$(cd "$HOME" && pwd -P)
case "$t" in
  /tmp/*|/private/tmp/*|/var/folders/*|/private/var/folders/*) ;;
  *) echo "refusing: $t is not under a temporary directory" >&2; exit 2 ;;
esac
case "$t" in
  "$real"|"$real"/*) echo "refusing: $t is inside the real home" >&2; exit 2 ;;
esac
[ -f "$t/.agy-probe-root" ] || { echo "refusing: $t has no .agy-probe-root (run make-fixture.ts first)" >&2; exit 2; }
rm -rf "$t/out" "$t/llm"
mkdir -p "$t/out" "$t/llm"
sed "s#__T__#$t#g" "$scenario" >"$t/scenario.json"
scenario="$t/scenario.json"
port=18931
"$here/sbx.sh" "$t/home" "$(command -v bun)" "$here/fake-gemini.ts" "$t/llm" "$scenario" "$port" >"$t/fake.log" 2>&1 &
srv=$!
i=0
while [ ! -s "$t/llm/port.txt" ] && [ "$i" -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
cd "$t/repo"
# optional: STDIN_FILE feeds agy's stdin (for --input-format stream-json); otherwise stdin is closed
if [ -n "${STDIN_FILE:-}" ]; then exec 0<"$STDIN_FILE"; else exec 0</dev/null; fi
set +e
"$here/sbx.sh" "$t/home" env GEMINI_API_KEY=dummy-not-a-key GOOGLE_GEMINI_BASE_URL="http://127.0.0.1:$port" PROBE_OUT="$t/out" \
  "${AGY:-agy}" --settings '{"modelProvider":"gemini"}' --print-timeout 60s "$@" -p "$prompt"
code=$?
set -e
kill "$srv" 2>/dev/null || true
wait "$srv" 2>/dev/null || true
echo "agy exit=$code"
