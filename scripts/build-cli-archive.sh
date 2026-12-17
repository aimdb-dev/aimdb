#!/bin/sh
# Build the prebuilt aimdb CLI archive for one target, laid out the way dist's
# installer expects it (dist-workspace.toml lists the targets).
#
#   scripts/build-cli-archive.sh TARGET OUTDIR
#
# Writes OUTDIR/aimdb-cli-TARGET.tar.gz and its .sha256. The archive holds one
# directory, aimdb-cli-TARGET/, with the aimdb binary, LICENSE, README.md and
# CHANGELOG.md, as `dist build` would make it.
#
# Linux targets are built with cargo-zigbuild against glibc $GLIBC_FLOOR, so
# one binary runs on old and new distributions alike (Debian 10, Ubuntu 20.04,
# Raspberry Pi OS Buster and later) whatever machine builds it. dist itself
# cannot pin the glibc version (it rejects "armv7-unknown-linux-gnueabihf.2.28"),
# and without a pin a cross-built armv7 binary needs glibc 2.34.
# Needs: `pip3 install cargo-zigbuild` for Linux targets, the Rust target added.
set -eu

[ $# -eq 2 ] || { echo "usage: $0 TARGET OUTDIR" >&2; exit 2; }
target=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

GLIBC_FLOOR=2.28
# transport-tcp so fleets on TCP are reachable out of the box.
features=transport-tcp

case "$target" in
    *-linux-gnu*)
        cargo zigbuild --locked --profile dist -p aimdb-cli --features "$features" \
            --target "$target.$GLIBC_FLOOR" ;;
    *-apple-darwin)
        cargo build --locked --profile dist -p aimdb-cli --features "$features" --target "$target" ;;
    *) echo "no CLI archive for $target" >&2; exit 1 ;;
esac

name="aimdb-cli-$target"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
cp "target/$target/dist/aimdb" LICENSE tools/aimdb-cli/README.md tools/aimdb-cli/CHANGELOG.md "$stage/$name/"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && if command -v sha256sum >/dev/null 2>&1; then sha256sum -b "$name.tar.gz"; else shasum -a 256 -b "$name.tar.gz"; fi >"$name.tar.gz.sha256")
echo "wrote $out/$name.tar.gz"
