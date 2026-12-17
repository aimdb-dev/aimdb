#!/bin/sh
# Fill in the placeholders of scripts/install.sh for one release.
#
#   scripts/fill-install-sh.sh TAG DISTRIB_DIR OUTPUT
#
# TAG          the GitHub Release the script installs from, e.g. v3.1.0
# DISTRIB_DIR  directory holding the dist-built aimdb-cli-*.tar.gz archives
# OUTPUT       where to write the filled-in script
#
# The Rust version comes from rust-toolchain.toml, so the script asks for the
# compiler this release was built and tested with.
set -eu

[ $# -eq 3 ] || { echo "usage: $0 TAG DISTRIB_DIR OUTPUT" >&2; exit 2; }
tag=$1 distrib=$2 out=$3
root=$(cd "$(dirname "$0")/.." && pwd)

rust=$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' "$root/rust-toolchain.toml")
[ -n "$rust" ] || { echo "no [toolchain] channel in rust-toolchain.toml" >&2; exit 1; }

checksums=$(cd "$distrib" && for f in aimdb-cli-*.tar.gz; do
    [ -f "$f" ] || { echo "no aimdb-cli-*.tar.gz in $distrib" >&2; exit 1; }
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$f"; else shasum -a 256 "$f"; fi
done | awk '{print $1 "  " $2}')

awk -v rust="$rust" -v tag="$tag" -v sums="$checksums" '
    { gsub(/@RUST_VERSION@/, rust); gsub(/@AIMDB_VERSION@/, tag) }
    /^CHECKSUMS="@CHECKSUMS@"$/ { print "CHECKSUMS=\"" sums "\""; next }
    { print }
' "$root/scripts/install.sh" >"$out"

if grep -q '@[A-Z_]*@' "$out"; then
    echo "unfilled placeholder left in $out" >&2
    exit 1
fi
chmod +x "$out"
echo "wrote $out: Rust $rust, release $tag, $(printf '%s\n' "$checksums" | wc -l | tr -d ' ') archive(s)"
