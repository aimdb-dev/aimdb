#!/bin/sh
# Install the aimdb CLI, plus the Rust toolchain `aimdb run` builds fleets with.
#
#   curl -fsSL https://aimdb.dev/install | sh
#   curl -fsSL https://aimdb.dev/install | sh -s -- --yes
#
# Source: https://github.com/aimdb-dev/aimdb/blob/main/scripts/install.sh
# Everything installs under $HOME: no sudo. Nothing runs until the last line,
# so a download cut off partway does nothing.
set -u

# Filled in by the release workflow (scripts/fill-install-sh.sh).
RUST_VERSION="@RUST_VERSION@"
AIMDB_VERSION="@AIMDB_VERSION@"
# sha256 of each CLI archive in this release, one "HASH  FILE" per line.
CHECKSUMS="@CHECKSUMS@"

REPO_URL="https://github.com/aimdb-dev/aimdb"
FLEET_URL="https://github.com/lxsaah/talk-to-your-fleet"
# The official rustup installer: where https://sh.rustup.rs redirects to.
RUSTUP_INIT_URL="https://static.rust-lang.org/rustup/rustup-init.sh"

say() { printf 'aimdb-install: %s\n' "$*"; }
warn() { printf 'aimdb-install: warning: %s\n' "$*" >&2; }
die() { printf 'aimdb-install: error: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }
fetch() { curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"; }

usage() {
    cat <<EOF
Install the aimdb CLI ($AIMDB_VERSION) and Rust $RUST_VERSION.

Usage: install.sh [-y|--yes] [--no-rust]

  -y, --yes    Answer yes to every question (CI, containers)
  --no-rust    Install only the CLI; leave Rust alone
  -h, --help   Show this help
EOF
}

# The script itself may arrive on stdin (curl | sh): read answers from the terminal.
has_tty() { (: </dev/tty) 2>/dev/null; }

ask_yes() {
    [ "$YES" = 1 ] && return 0
    printf '%s [Y/n] ' "$1" >/dev/tty
    read -r _answer </dev/tty || return 1
    case "$_answer" in "" | y | Y | yes | Yes | YES) return 0 ;; *) return 1 ;; esac
}

install_rustup() {
    say "installing rustup with Rust $RUST_VERSION (~/.rustup, ~/.cargo)"
    fetch "$RUSTUP_INIT_URL" "$TMP/rustup-init.sh" || { warn "could not download rustup"; return 1; }
    sh "$TMP/rustup-init.sh" -y --profile minimal --default-toolchain "$RUST_VERSION" </dev/null ||
        { warn "rustup failed; install Rust $RUST_VERSION from https://rustup.rs"; return 1; }
    # shellcheck disable=SC1091
    . "$CARGO_DIR/env"
}

ensure_rust() {
    if ! has rustup && [ -f "$CARGO_DIR/env" ]; then
        # shellcheck disable=SC1091
        . "$CARGO_DIR/env"
    fi
    if has rustup; then
        say "adding Rust $RUST_VERSION (your default toolchain stays as it is)"
        rustup toolchain install "$RUST_VERSION" --profile minimal --no-self-update </dev/null ||
            warn "rustup could not install Rust $RUST_VERSION; run: rustup toolchain install $RUST_VERSION"
    elif has cargo; then
        warn "found $(cargo --version 2>/dev/null || echo cargo) without rustup."
        warn "aimdb run needs Rust $RUST_VERSION; get rustup from https://rustup.rs"
    elif [ "$YES" = 1 ] || has_tty; then
        if ask_yes "Rust $RUST_VERSION is missing. Install it via rustup (~/.rustup, ~/.cargo)?"; then
            install_rustup
        else
            say "skipping Rust; aimdb run needs Rust $RUST_VERSION to build fleets"
        fi
    else
        say "Rust $RUST_VERSION is missing and there is no terminal to ask; skipping it."
        say "To install it too, re-run with: curl -fsSL https://aimdb.dev/install | sh -s -- --yes"
    fi
}

check_linker() {
    has cc && return 0
    warn "no C linker (cc) found; Rust needs one to build fleets. Install it with:"
    if [ "$OS" = Darwin ]; then
        warn "  xcode-select --install"
    elif has apt-get; then
        warn "  sudo apt-get install -y build-essential"
    elif has dnf; then
        warn "  sudo dnf install -y gcc"
    else
        warn "  your package manager's gcc or clang package"
    fi
}

cli_target() {
    case "$OS" in
        Darwin)
            # Under Rosetta uname -m says x86_64; prefer the native build.
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then _arch=aarch64; else _arch=x86_64; fi
            echo "$_arch-apple-darwin" ;;
        Linux)
            if ldd --version 2>&1 | grep -qi musl; then
                die "musl-based Linux (e.g. Alpine) is not supported yet"
            fi
            _arch="$(uname -m)"
            # A 64-bit kernel can run a 32-bit userland (Raspberry Pi OS):
            # go by the userland, which is what has to run the binary.
            if [ "$_arch" = aarch64 ] || [ "$_arch" = arm64 ]; then
                [ "$(getconf LONG_BIT 2>/dev/null)" = 32 ] && _arch=armv7l
            fi
            case "$_arch" in
                x86_64 | amd64) echo x86_64-unknown-linux-gnu ;;
                aarch64 | arm64) echo aarch64-unknown-linux-gnu ;;
                armv7* | armv8*)
                    [ -e /lib/ld-linux-armhf.so.3 ] ||
                        die "32-bit ARM needs a hard-float (armhf) system"
                    grep -Eq '^Features.*(neon|asimd)' /proc/cpuinfo 2>/dev/null ||
                        die "32-bit ARM needs a CPU with NEON (Raspberry Pi 2 or later)"
                    echo armv7-unknown-linux-gnueabihf ;;
                *) die "no aimdb CLI build for $_arch Linux yet (ARMv6 boards such as the Pi Zero included)" ;;
            esac ;;
    esac
}

sha256() {
    if has sha256sum; then sha256sum "$1"
    elif has shasum; then shasum -a 256 "$1"
    elif has openssl; then openssl dgst -sha256 -r "$1"
    else die "need sha256sum, shasum or openssl to check the download"
    fi | awk '{print $1}'
}

install_cli() {
    # Every asset comes from this script's own release, never from "latest".
    _base="${AIMDB_DOWNLOAD_URL:-$REPO_URL/releases/download/$AIMDB_VERSION}"
    _target="$(cli_target)" || exit 1
    _archive="aimdb-cli-$_target.tar.gz"
    _want="$(printf '%s\n' "$CHECKSUMS" | awk -v f="$_archive" '$2 == f {print $1}')"
    [ -n "$_want" ] || die "release $AIMDB_VERSION has no aimdb CLI for $_target"

    say "installing the aimdb CLI $AIMDB_VERSION ($_target)"
    mkdir -p "$TMP/dist"
    for _file in aimdb-cli-installer.sh "dist/$_archive"; do
        fetch "$_base/${_file#dist/}" "$TMP/$_file" || die "could not download $_base/${_file#dist/}"
    done
    _got="$(sha256 "$TMP/dist/$_archive")"
    [ "$_got" = "$_want" ] || die "checksum mismatch for $_archive (want $_want, got $_got)"

    # The dist installer unpacks the checked archive and puts aimdb on PATH.
    AIMDB_CLI_DOWNLOAD_URL="file://$TMP/dist" sh "$TMP/aimdb-cli-installer.sh" --quiet </dev/null ||
        die "the aimdb CLI did not install"
    "$CARGO_DIR/bin/aimdb" --version >/dev/null 2>&1 ||
        die "installed $CARGO_DIR/bin/aimdb, but it does not run"
}

main() {
    YES=0
    NO_RUST=0
    for _arg in "$@"; do
        case "$_arg" in
            -y | --yes) YES=1 ;;
            --no-rust) NO_RUST=1 ;;
            -h | --help) usage; exit 0 ;;
            *) usage >&2; die "unknown option: $_arg" ;;
        esac
    done
    case "$RUST_VERSION$AIMDB_VERSION$CHECKSUMS" in
        *@*) die "this is the unreleased template; use https://aimdb.dev/install" ;;
    esac

    OS="$(uname -s)"
    case "$OS" in
        Linux | Darwin) ;;
        *) die "only Linux and macOS are supported for now (found $OS)" ;;
    esac
    has curl || die "curl is required"
    [ -n "${HOME:-}" ] || die "HOME is not set"
    CARGO_DIR="${CARGO_HOME:-$HOME/.cargo}"
    # Sourcing ~/.cargo/env below changes our PATH, not the caller's shell.
    case ":$PATH:" in *":$CARGO_DIR/bin:"*) ON_PATH=1 ;; *) ON_PATH=0 ;; esac
    TMP="$(mktemp -d)" || die "could not create a temporary directory"
    trap 'rm -rf "$TMP"' EXIT
    trap 'exit 1' HUP INT TERM

    if [ "$NO_RUST" = 1 ]; then
        say "--no-rust: leaving Rust alone"
    else
        ensure_rust
        check_linker
    fi
    install_cli

    say "done: $("$CARGO_DIR/bin/aimdb" --version)"
    if [ "$ON_PATH" = 0 ]; then
        say "to use aimdb in this shell, run: . \"$CARGO_DIR/env\""
    fi
    say "next: aimdb run --git $FLEET_URL"
}

main "$@"
