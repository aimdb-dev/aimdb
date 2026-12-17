#!/bin/sh
# Run one row of install.sh's behavior table and check the outcome.
#
#   run-case.sh CASE FILLED_INSTALL_SH
#
# Point AIMDB_DOWNLOAD_URL at the release assets under test (serve-https.py
# serves a local dist build) and CURL_CA_BUNDLE at a bundle that trusts it.
# Each case runs in a fresh $HOME with a system-only PATH, so a toolchain on
# the machine running the tests stays out of it. Run it without a terminal
# on stdin, as CI does: the no-terminal cases rely on that.
#
# Cases: no-rust-yes no-rust-no-tty rustup-newer-default distro-cargo no-cc
#        no-rust-flag bad-checksum template unsupported-os arm64-kernel-32bit-userland
set -u

[ $# -eq 2 ] || { echo "usage: $0 CASE FILLED_INSTALL_SH" >&2; exit 2; }
case_name=$1
script=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
template=$(cd "$(dirname "$0")/.." && pwd)/install.sh
rust=$(sed -n 's/^RUST_VERSION="\(.*\)"$/\1/p' "$script")

HOME=$(mktemp -d)
export HOME
unset CARGO_HOME RUSTUP_HOME
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export PATH
out="$HOME/install.log"
# Away from any rust-toolchain.toml, which would make rustup install that.
cd "$HOME" || exit 1

fail() { echo "FAIL [$case_name]: $*" >&2; echo "--- install.sh output ---" >&2; cat "$out" >&2 2>/dev/null; exit 1; }
pass() { echo "PASS [$case_name]"; exit 0; }
skip() { echo "SKIP [$case_name]: $*"; exit 0; }
# Run install.sh with stdin not a terminal, recording its output and status.
run() { sh "$script" "$@" </dev/null >"$out" 2>&1; status=$?; cat "$out"; }
expect_ok() { [ "$status" -eq 0 ] || fail "install.sh exited $status"; }
expect_output() { grep -qe "$1" "$out" || fail "output lacks: $1"; }
expect_cli() { "$HOME/.cargo/bin/aimdb" --version >/dev/null 2>&1 || fail "aimdb CLI does not run"; }
expect_no_rustup() { [ ! -e "$HOME/.rustup" ] || fail "rustup was installed"; }
rustup_stable() {
    if ! curl --proto '=https' --tlsv1.2 -fsSL -o "$HOME/rustup-init.sh" \
        https://static.rust-lang.org/rustup/rustup-init.sh; then
        fail "could not download rustup"
    fi
    sh "$HOME/rustup-init.sh" -y --profile minimal --default-toolchain stable --no-modify-path \
        </dev/null >/dev/null 2>&1 || fail "could not preinstall rustup"
}

case "$case_name" in
    no-rust-yes)
        run --yes
        expect_ok
        expect_cli
        "$HOME/.cargo/bin/rustc" "+$rust" --version || fail "rustc +$rust does not run"
        pass ;;
    no-rust-no-tty)
        command -v cargo >/dev/null && skip "cargo is on the system PATH"
        run
        expect_ok
        expect_cli
        expect_output "sh -s -- --yes"
        expect_no_rustup
        pass ;;
    rustup-newer-default)
        rustup_stable
        PATH="$HOME/.cargo/bin:$PATH"
        before=$(rustup default)
        run
        expect_ok
        expect_cli
        rustup toolchain list | grep -q "^$rust" || fail "toolchain $rust not installed"
        [ "$(rustup default)" = "$before" ] || fail "default toolchain changed: $before -> $(rustup default)"
        if grep -q "Y/n" "$out"; then fail "asked a question though rustup was installed"; fi
        pass ;;
    distro-cargo)
        command -v cargo >/dev/null || skip "no distro cargo on the system PATH"
        run
        expect_ok
        expect_cli
        expect_output "without rustup"
        expect_no_rustup
        pass ;;
    no-cc)
        command -v cc >/dev/null && skip "cc is installed"
        run
        expect_ok
        expect_cli
        expect_output "no C linker"
        expect_output "build-essential\|dnf install\|xcode-select"
        pass ;;
    no-rust-flag)
        run --no-rust
        expect_ok
        expect_cli
        expect_no_rustup
        if grep -q "no C linker" "$out"; then fail "checked the linker under --no-rust"; fi
        pass ;;
    bad-checksum)
        zeros=0000000000000000000000000000000000000000000000000000000000000000
        sed "s/[0-9a-f]\{64\}/$zeros/g" \
            "$script" >"$HOME/tampered.sh"
        script="$HOME/tampered.sh"
        run --no-rust
        [ "$status" -ne 0 ] || fail "install.sh accepted a wrong checksum"
        expect_output "checksum mismatch"
        [ ! -e "$HOME/.cargo/bin/aimdb" ] || fail "aimdb was installed despite the mismatch"
        pass ;;
    template)
        script=$template
        run --no-rust
        [ "$status" -ne 0 ] || fail "the unfilled template ran"
        expect_output "template"
        pass ;;
    unsupported-os)
        mkdir "$HOME/shim"
        printf '#!/bin/sh\necho FreeBSD\n' >"$HOME/shim/uname"
        chmod +x "$HOME/shim/uname"
        PATH="$HOME/shim:$PATH"
        run
        [ "$status" -ne 0 ] || fail "install.sh ran on FreeBSD"
        expect_output "only Linux and macOS are supported for now"
        pass ;;
    arm64-kernel-32bit-userland)
        # Raspberry Pi OS 32-bit on a 64-bit kernel: uname -m says aarch64,
        # but only 32-bit binaries run. Fake the kernel in an armhf userland.
        [ "$(getconf LONG_BIT)" = 32 ] || skip "not a 32-bit userland"
        case "$(uname -m)" in arm*) ;; *) skip "not an ARM machine" ;; esac
        real_uname=$(command -v uname)
        mkdir "$HOME/shim"
        # shellcheck disable=SC2016 # $1 and $@ belong to the shim
        printf '#!/bin/sh\nif [ "$1" = -m ]; then echo aarch64; else exec %s "$@"; fi\n' "$real_uname" >"$HOME/shim/uname"
        chmod +x "$HOME/shim/uname"
        PATH="$HOME/shim:$PATH"
        [ "$(uname -m)" = aarch64 ] || fail "the uname shim is not in effect"
        run --no-rust
        expect_ok
        expect_cli
        expect_output "armv7-unknown-linux-gnueabihf"
        pass ;;
    *) echo "unknown case: $case_name" >&2; exit 2 ;;
esac
