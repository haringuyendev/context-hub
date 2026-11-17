#!/bin/sh
# Hook time-limit measurement, exactly as it was run for the contract.
# Usage: timeout.sh <temp-dir made by make-fixture.ts, probe plugin already installed in <temp-dir>/home> <seconds|none>
#   seconds : "timeout" written into the global hook (the 2 s run)
#   none    : no timeout written, so agy's default applies (the run that showed the cut at ~30 s)
# The global hook (home/.gemini/config/hooks.json) is a PreInvocation hook running `probe.ts Slow`, which writes a
# tick file every 500 ms into out/ (PROBE_SLOW_TICKS ticks). The last tick present tells where the process was killed.
# The default-timeout run needs 80 ticks (40 s) and a print timeout above 30 s; run-scenario.sh passes 60 s.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
t=$1
limit=$2
bun "$here/make-config-hooks.ts" "$t" "$limit"
PROBE_SLOW_TICKS=80 "$here/run-scenario.sh" "$t" "$here/scenarios/plain.json" "hi" || true
ls "$t/out" | grep '^Slow-tick-' | sort -t- -k3 -n | tail -1
