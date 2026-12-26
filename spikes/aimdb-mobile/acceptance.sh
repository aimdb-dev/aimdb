#!/usr/bin/env bash
# Project 1's acceptance test on the JVM: same Rust library, same Kotlin, no
# emulator. Needs kotlinc, a JDK, and the jna and kotlinx-coroutines-core jars.
#   KOTLINC=... JNA_JAR=... COROUTINES_JAR=... ./acceptance.sh
set -euo pipefail
cd "$(dirname "$0")"
: "${KOTLINC:=kotlinc}" "${JNA_JAR:?}" "${COROUTINES_JAR:?}"
TARGET=${CARGO_TARGET_DIR:-$PWD/target}/debug
WORK=$(mktemp -d); PORT=${PORT:-18831}; URL=mqtt://127.0.0.1:$PORT
BROKER= HUB=
trap 'kill $BROKER $HUB 2>/dev/null || true' EXIT

cargo build -q -p testhub
cargo build -q -p aimdb-mobile --features bindgen
"$TARGET/uniffi-bindgen" generate --language kotlin --no-format \
  --out-dir "$WORK/gen" "$TARGET/libaimdb_mobile.so"
CP=$JNA_JAR:$COROUTINES_JAR
"$KOTLINC" -nowarn -cp "$CP" -d "$WORK/smoke.jar" -include-runtime \
  "$WORK"/gen kotlin/lib kotlin/smoke

broker_up()   { "$TARGET/testbroker" "$PORT" >"$WORK/broker.log" 2>&1 & BROKER=$!; sleep 0.5; }
broker_down() { kill "$BROKER"; wait "$BROKER" 2>/dev/null || true; }
smoke()       { java -Djna.library.path="$TARGET" -cp "$WORK/smoke.jar:$CP" SmokeKt "$1" "$URL" "$WORK/$2"; }
fail()        { echo "FAIL: $*"; echo "hub saw:"; cat "$WORK/hub.out"; exit 1; }

broker_up
"$TARGET/testhub" "$URL" >"$WORK/hub.out" 2>"$WORK/hub.err" & HUB=$!
sleep 1

echo "1. observe two changes, cancel, no further callback"
smoke observe a.jsonl || fail observe

echo "2. broker down, record, process killed, restart, reconnect"
broker_down
read -r _ ID AT < <(smoke record b.jsonl | grep recorded)
smoke drain b.jsonl & DRAIN=$!
sleep 3
broker_up
wait $DRAIN || fail "event $ID was never acknowledged"
grep -q "\"event_id\":\"$ID\".*\"observed_at_ms\":$AT" "$WORK/hub.out" || fail "hub lacks $ID at $AT"

echo "3. broker restarts while app and hub keep running"
mkfifo "$WORK/in"
smoke live c.jsonl <"$WORK/in" >"$WORK/live.out" 2>&1 & LIVE=$!
exec 9>"$WORK/in"
until grep -q READY "$WORK/live.out"; do sleep 0.1; kill -0 $LIVE || fail live; done
broker_down; echo >&9
until grep -q RECORDED "$WORK/live.out"; do sleep 0.1; done
broker_up; echo >&9
wait $LIVE || fail "nothing delivered after a live reconnect"

[ "$(sort "$WORK/hub.out" | uniq -d | wc -l)" = 0 ] || fail "hub accepted a duplicate"
echo "PASS: $(wc -l <"$WORK/hub.out") events, $(wc -l <"$WORK/hub.err") duplicates ignored"
