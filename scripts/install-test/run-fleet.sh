#!/bin/sh
# The end-to-end check: `aimdb run` a fleet and wait until its hub answers.
#
#   scripts/install-test/run-fleet.sh [GIT_URL] [TIMEOUT_SECONDS]
#
# Needs aimdb, git and cargo on PATH. The fleet prints its endpoints
# (hub=unix:///…) and then reads commands from stdin, quitting at end of
# input, so stdin is held open for as long as the check runs.
set -u

url=${1:-https://github.com/lxsaah/talk-to-your-fleet}
timeout=${2:-1800}
log=$(mktemp)

tail -f /dev/null | aimdb run --git "$url" --yes >"$log" 2>&1 &
fleet=$!
stop() { pkill -P $$ 2>/dev/null; kill "$fleet" 2>/dev/null; }

waited=0
while [ "$waited" -lt "$timeout" ]; do
    hub=$(sed -n 's/^hub=//p' "$log" | head -n 1)
    if [ -n "$hub" ] && aimdb --connect "$hub" record list >/dev/null 2>&1; then
        sed -n '/^Talk to Your Fleet/,$p' "$log"
        echo "--- the hub answers at $hub:"
        aimdb --connect "$hub" record list
        stop
        exit 0
    fi
    if ! kill -0 "$fleet" 2>/dev/null; then
        echo "the fleet exited before its hub answered:" >&2
        tail -n 100 "$log" >&2
        exit 1
    fi
    sleep 5
    waited=$((waited + 5))
done
echo "the hub did not answer within ${timeout}s:" >&2
tail -n 100 "$log" >&2
stop
exit 1
