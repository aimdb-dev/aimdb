#!/usr/bin/env bash
# Needs the Android NDK, cargo-ndk, and:
#   rustup target add aarch64-linux-android x86_64-linux-android
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$PWD/android/aimdb-mobile/build
cargo ndk -t arm64-v8a -t x86_64 -P 26 -o "$OUT/jniLibs" build --release -p aimdb-mobile
# Bindings are read from a host build, whose symbols are not stripped.
cargo build -p aimdb-mobile --features bindgen
HOST=${CARGO_TARGET_DIR:-$PWD/target}/debug
LIB=$HOST/libaimdb_mobile.so
[ -e "$LIB" ] || LIB=$HOST/libaimdb_mobile.dylib
"$HOST/uniffi-bindgen" generate --language kotlin --no-format --out-dir "$OUT/uniffi" "$LIB"
