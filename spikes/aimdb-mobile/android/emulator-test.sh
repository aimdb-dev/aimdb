#!/usr/bin/env bash
# Project 1's acceptance test on a running emulator, with broker and hub on the
# host. Needs adb, an installed debug APK, and built testhub binaries.
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET=${CARGO_TARGET_DIR:-$PWD/target}/debug
APP=dev.aimdb.sample
OUT=${OUT:-$(mktemp -d)}; mkdir -p "$OUT"
BROKER= HUB=
finish() {
  adb logcat -d >"$OUT/logcat.txt" 2>&1 || true
  adb shell cmd battery reset || true
  kill $BROKER $HUB 2>/dev/null || true
}
trap finish EXIT
fail() { echo "FAIL: $*"; cat "$OUT/hub.out"; adb logcat -d | grep -E "AndroidRuntime|aimdb|$APP" | tail -40; exit 1; }
wait_for() { for _ in $(seq 60); do "$@" && return; sleep 1; done; return 1; }

broker_up()   { "$TARGET/testbroker" 1883 >"$OUT/broker.log" 2>&1 & BROKER=$!; sleep 1; }
broker_down() { kill "$BROKER"; wait "$BROKER" 2>/dev/null || true; }
launch()      { adb shell am start -W -n $APP/.MainActivity >/dev/null; sleep 3; }
hub_events()  { grep -c . "$OUT/hub.out" || true; }
hub_has()     { [ "$(hub_events)" -ge "$1" ]; }
outbox()      { adb shell run-as $APP cat files/outbox.jsonl; }
stored()      { outbox | grep -q '"put"'; }
on_screen()   { adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1; adb shell cat /sdcard/ui.xml | grep -q "$1"; }

broker_up
"$TARGET/testhub" mqtt://127.0.0.1:1883 >"$OUT/hub.out" 2>"$OUT/hub.err" & HUB=$!
adb shell cmd battery reset
adb shell cmd battery set ac 1
launch

echo "1. charger off and on, seen on screen and by the hub"
adb shell cmd battery unplug
wait_for hub_has 1 || fail "no event after unplugging"
adb shell cmd battery set ac 1
wait_for hub_has 2 || fail "no event after plugging in"
wait_for on_screen EXTERNAL_POWER_RESTORED || fail "the Flow did not reach the screen"

echo "2. offline, record, kill the app, restart, reconnect"
adb shell am force-stop $APP
launch                       # compacts the outbox, so only new events remain
broker_down
adb shell cmd battery unplug
wait_for stored || fail "event was not stored"
LINE=$(outbox | grep '"put"' | tail -1)
ID=$(sed -E 's/.*"event_id":"([^"]+)".*/\1/' <<<"$LINE")
AT=$(sed -E 's/.*"observed_at_ms":([0-9]+).*/\1/' <<<"$LINE")
adb shell am force-stop $APP
sleep 5
launch
broker_up
arrived() { grep -q "\"event_id\":\"$ID\".*\"observed_at_ms\":$AT" "$OUT/hub.out"; }
wait_for arrived || fail "hub lacks $ID at $AT"

echo "PASS: $(hub_events) events, offline event $ID kept its time $AT"
