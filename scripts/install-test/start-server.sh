#!/bin/sh
# Serve a release directory over HTTPS in the background and wait until it
# answers. Writes certs/ca-bundle.pem in the current directory.
#
#   scripts/install-test/start-server.sh RELEASE_DIR
set -eu
[ $# -eq 1 ] || { echo "usage: $0 RELEASE_DIR" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
python3 "$here/serve-https.py" "$1" certs 8443 >server.log 2>&1 &
for _ in $(seq 30); do
    if [ -f certs/ca-bundle.pem ] &&
        curl -fsS --cacert certs/ca-bundle.pem -o /dev/null https://localhost:8443/install.sh; then
        exit 0
    fi
    sleep 1
done
echo "the test server did not come up" >&2
cat server.log >&2
exit 1
