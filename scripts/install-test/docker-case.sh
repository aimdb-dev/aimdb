#!/bin/sh
# Run one run-case.sh case in a fresh container, against the server that
# start-server.sh runs. Call it from the repository root.
#
#   scripts/install-test/docker-case.sh IMAGE CASE [PLATFORM] [EXTRA_PACKAGES]
#
# PLATFORM is a docker platform such as linux/arm/v7 (empty: the host's). The
# container gets no terminal, as under CI or Docker for real.
set -eu
[ $# -ge 2 ] || { echo "usage: $0 IMAGE CASE [PLATFORM] [EXTRA_PACKAGES]" >&2; exit 2; }
image=$1 case_name=$2 platform=${3:-} packages=${4:-}

set -- --rm --network host -v "$PWD:/w" -w /w \
    -e AIMDB_DOWNLOAD_URL=https://localhost:8443 \
    -e CURL_CA_BUNDLE=/w/certs/ca-bundle.pem \
    -e "PACKAGES=$packages" -e "CASE=$case_name"
[ -z "$platform" ] || set -- "$@" --platform "$platform"

# shellcheck disable=SC2016 # expanded inside the container
docker run "$@" "$image" sh -c '
    set -e
    if command -v apt-get >/dev/null; then
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
            curl ca-certificates $PACKAGES >/dev/null
    elif command -v dnf >/dev/null; then
        dnf install -y -q --allowerasing curl tar gzip $PACKAGES >/dev/null
    fi
    uname -m
    sh scripts/install-test/run-case.sh "$CASE" release-assets/install.sh'
