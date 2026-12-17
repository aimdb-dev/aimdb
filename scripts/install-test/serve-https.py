#!/usr/bin/env python3
"""Serve a directory of release assets over HTTPS, for testing install.sh.

    serve-https.py DIR CERT_DIR [PORT]

install.sh only downloads over HTTPS, so its tests need an HTTPS server
standing in for the GitHub Release. This one makes a throwaway certificate
for localhost in CERT_DIR and writes CERT_DIR/ca-bundle.pem: the system CA
bundle plus that certificate. Point CURL_CA_BUNDLE at it, so curl trusts the
test server and the real rustup hosts alike.
"""
import functools
import http.server
import os
import ssl
import subprocess
import sys

SYSTEM_BUNDLES = [
    os.environ.get("CURL_CA_BUNDLE", ""),
    "/etc/ssl/certs/ca-certificates.crt",  # Debian, Ubuntu
    "/etc/pki/tls/certs/ca-bundle.crt",  # Fedora
    "/etc/ssl/cert.pem",  # macOS
]


def main() -> None:
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    root, cert_dir = sys.argv[1], sys.argv[2]
    port = int(sys.argv[3]) if len(sys.argv) == 4 else 8443
    os.makedirs(cert_dir, exist_ok=True)
    cert = os.path.join(cert_dir, "cert.pem")
    key = os.path.join(cert_dir, "key.pem")
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
         "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
         "-keyout", key, "-out", cert],
        check=True, capture_output=True,
    )
    system = next((b for b in SYSTEM_BUNDLES if b and os.path.isfile(b)), None)
    with open(os.path.join(cert_dir, "ca-bundle.pem"), "w") as out:
        if system:
            with open(system) as f:
                out.write(f.read())
        with open(cert) as f:
            out.write(f.read())

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=root)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
    server.socket = ctx.wrap_socket(server.socket, server_side=True)
    print(f"serving {root} at https://localhost:{port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
