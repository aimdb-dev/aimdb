#!/bin/sh
# Complete a directory of CLI archives into the install assets of a release:
# dist's installer, sha256.sum and the filled-in install.sh.
#
#   scripts/assemble-release.sh TAG DIR
#
# DIR must hold aimdb-cli-TARGET.tar.gz (scripts/build-cli-archive.sh) for
# every target in dist-workspace.toml. Needs `dist` on PATH.
set -eu

[ $# -eq 2 ] || { echo "usage: $0 TAG DIR" >&2; exit 2; }
tag=$1
dir=$(cd "$2" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# dist's installer may pick any of these; each needs its archive.
targets=$(sed -n '/^targets = \[/,/^\]/s/^ *"\([^"]*\)",*$/\1/p' dist-workspace.toml)
[ -n "$targets" ] || { echo "no targets in dist-workspace.toml" >&2; exit 1; }
for target in $targets; do
    [ -f "$dir/aimdb-cli-$target.tar.gz" ] || { echo "missing aimdb-cli-$target.tar.gz in $dir" >&2; exit 1; }
done

# dist picks packages by tag. aimdb-cli has its own version, so it is named
# through its package tag; the installer still downloads from $tag (install.sh
# points it at the checked archive).
cli_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' tools/aimdb-cli/Cargo.toml | head -n 1)
# A CLI release tag must name this version (a -rc.N suffix is allowed).
case $tag in
aimdb-cli-v*)
    tag_version=${tag#aimdb-cli-v}
    [ "${tag_version%%-*}" = "$cli_version" ] || { echo "tag $tag does not match aimdb-cli $cli_version in tools/aimdb-cli/Cargo.toml" >&2; exit 1; }
    ;;
esac
dist build --tag "aimdb-cli-v$cli_version" --artifacts=global >/dev/null
cp target/distrib/aimdb-cli-installer.sh "$dir/"

(cd "$dir" && if command -v sha256sum >/dev/null 2>&1; then sha256sum aimdb-cli-*.tar.gz; else shasum -a 256 aimdb-cli-*.tar.gz; fi >sha256.sum)
scripts/fill-install-sh.sh "$tag" "$dir" "$dir/install.sh"
