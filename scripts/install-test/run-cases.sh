#!/bin/sh
# Run several run-case.sh cases against the server that start-server.sh runs,
# each in a fresh container or, without --image, on this machine. Every case
# runs even if one fails; the summary lists the failures. Call it from the
# repository root.
#
#   scripts/install-test/run-cases.sh [--image IMAGE [--platform PLATFORM]] CASE[:PACKAGES]...
#
# PACKAGES (comma-separated) are installed in the container before that case,
# e.g. distro-cargo:cargo. PLATFORM is a docker platform such as linux/arm/v7.
# Containers get no terminal, as under CI or Docker for real.
set -u

image='' platform=''
while [ $# -gt 0 ]; do
    case "$1" in
        --image) image=$2; shift 2 ;;
        --platform) platform=$2; shift 2 ;;
        *) break ;;
    esac
done
[ $# -ge 1 ] || { echo "usage: $0 [--image IMAGE [--platform PLATFORM]] CASE[:PACKAGES]..." >&2; exit 2; }

# shellcheck disable=SC2016 # expanded inside the container
in_container='
    set -e
    if command -v apt-get >/dev/null; then
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
            curl ca-certificates $PACKAGES >/dev/null
    elif command -v dnf >/dev/null; then
        dnf install -y -q --allowerasing curl tar gzip $PACKAGES >/dev/null
    fi
    sh scripts/install-test/run-case.sh "$CASE" release-assets/install.sh'

specs="$*"
failed=''
# The list is expanded once, so reusing "$@" for docker's arguments is safe.
for spec in $specs; do
    case_name=${spec%%:*}
    packages=''
    [ "$spec" = "$case_name" ] || packages=$(echo "${spec#*:}" | tr ',' ' ')
    echo "::group::$case_name${image:+ ($image${platform:+, $platform})}"
    if [ -n "$image" ]; then
        set -- --rm --network host -v "$PWD:/w" -w /w \
            -e AIMDB_DOWNLOAD_URL=https://localhost:8443 \
            -e CURL_CA_BUNDLE=/w/certs/ca-bundle.pem \
            -e "PACKAGES=$packages" -e "CASE=$case_name"
        [ -z "$platform" ] || set -- "$@" --platform "$platform"
        docker run "$@" "$image" sh -c "$in_container"
    else
        AIMDB_DOWNLOAD_URL=https://localhost:8443 CURL_CA_BUNDLE="$PWD/certs/ca-bundle.pem" \
            sh scripts/install-test/run-case.sh "$case_name" release-assets/install.sh </dev/null
    fi
    status=$?
    echo "::endgroup::"
    if [ "$status" -ne 0 ]; then
        echo "::error::$case_name failed${image:+ in $image}${platform:+ ($platform)}"
        failed="$failed $case_name"
    fi
done

if [ -n "$failed" ]; then
    echo "failed:$failed" >&2
    exit 1
fi
echo "all cases passed: $specs"
