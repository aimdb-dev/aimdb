# 065 — Install script (aimdb.dev/install)

**Status:** ✅ Implemented in the aimdb repo (`scripts/install.sh`, `scripts/build-cli-archive.sh`, `dist-workspace.toml`, `.github/workflows/release.yml`, `.github/workflows/install-script.yml`). The aimdb-site redirects, the talk-to-your-fleet README and the demo page are separate changes. See [Implementation notes](#implementation-notes) for where the code departs from this draft.

**Original draft:** Dec 17, 2026.

## Summary

`curl -fsSL https://aimdb.dev/install | sh` installs a prebuilt `aimdb` CLI in seconds, and installs Rust 1.98 through rustup if the visitor doesn’t have it. The script’s source lives in the aimdb repo at `scripts/install.sh`. Each release publishes it as a release asset. aimdb.dev/install only redirects to it.

Today the demo’s way out to a local fleet takes `rustup toolchain install 1.98` plus `cargo install --git … aimdb-cli`. That compiles the CLI from source and takes several minutes before the visitor sees anything. The install script reduces it to one command, so the last step of the demo can be:

```sh
curl -fsSL https://aimdb.dev/install | sh
aimdb run --git https://github.com/lxsaah/talk-to-your-fleet
aimdb mcp install --claude-code
```

## Goals and non-goals

**Goals**

- One command from the demo page to a working `aimdb` CLI on Linux and macOS.
- Rust 1.98 installed when it’s missing, because `aimdb run --git` builds fleets from source.
- No sudo, no Docker, no account, no surprise changes: the script asks before installing a toolchain.
- Works without prompts in CI and containers (`--yes`).
- Each AimDB release ships a matching script, so the CLI and the Rust version it expects always agree.

**Non-goals**

- Windows. A PowerShell installer can come later through the same `dist` setup.
- Installing a system C linker (Xcode CLT, `build-essential`). That needs sudo, so the script only detects it and tells the user what to run.
- Prebuilt fleet binaries for `aimdb run`. That’s a separate change. Once it ships, Rust becomes optional and `--no-rust` becomes the default path.

## User flow

A visitor at the last step of the aimdb.dev demo goes through this:

1. Copies the install command from the demo page. Next to it, the page links to the script’s source on GitHub.
2. The script checks the platform (Linux or macOS) and that `curl` is available.
3. If Rust 1.98 is missing, it asks: “Install it via rustup (\~/.rustup, \~/.cargo)? \[Y/n\]”. If they answer yes, it runs the official rustup installer with `--profile minimal`.
4. It checks for a C linker. If there’s none, it prints the exact command for that OS and keeps going.
5. It downloads the prebuilt `aimdb` binary for that platform, checks its checksum and puts it on PATH.
6. It prints the next command: `aimdb run --git https://github.com/lxsaah/talk-to-your-fleet`.

A visitor who already has rustup sees no question. The script only adds the 1.98 toolchain and leaves their default toolchain alone.

## Architecture

The system has two parts, and each one does a single job. The wrapper (`install.sh`) handles the Rust toolchain. The `dist`-generated installer handles the AimDB binary. Both are assets of the same GitHub Release, so they can’t get out of step.


The release is the source of truth: aimdb.dev only redirects to it, and the wrapper only downloads from its own tag. rustup runs only when Rust 1.98 is missing.

## Behavior and flags

The script never fails because of a missing toolchain or linker. It installs the CLI anyway and says what’s still missing.

| Machine state | What the script does |
| --- | --- |
| rustup installed | Runs `rustup toolchain install 1.98 --profile minimal`. Doesn’t ask, and doesn’t change the default toolchain. |
| rustup on disk but not on PATH | Sources `~/.cargo/env`, then handles it like the row above. |
| No Rust, terminal available | Asks, then runs `sh.rustup.rs` with `-y --profile minimal --default-toolchain 1.98`. |
| No Rust, no terminal (CI, Docker) | Skips Rust and tells the user to re-run with `--yes`. |
| `cargo` without rustup (distro package) | Warns that 1.98 is needed and links to rustup. Doesn’t install a second Rust. |
| No C linker (`cc`) | Prints `xcode-select --install` (macOS) or the apt/dnf command (Linux). Keeps going. |
| Windows, BSD, other | Stops with “only Linux and macOS are supported for now”. |

| Flag | Effect |
| --- | --- |
| `-y`, `--yes` | Answers yes to every question. For CI and for a copy button that counts as consent. |
| `--no-rust` | Installs only the CLI. Becomes the default once fleets ship prebuilt. |

The user passes flags through `sh`: `curl -fsSL https://aimdb.dev/install | sh -s -- --yes`. Under `curl | sh` the script itself arrives on stdin, so questions are read from `/dev/tty`.

## Where it lives

**Decision: the source lives in the aimdb repo, not in aimdb-site.** The script is part of the CLI’s release, not the website. It has to agree with the release it installs: the Rust version, the archive names, the `dist` installer URL. If it lived in aimdb-site, every CLI release would also need a site change, and a forgotten one breaks every new install.

|  | aimdb repo (chosen) | aimdb-site |
| --- | --- | --- |
| Rust version | Taken from `rust-toolchain.toml` at release time | Copied by hand; drifts |
| Tested with | The CI run that builds the release | Nothing that builds the CLI |
| Pinned versions | Each release has its own script | Only “latest” |
| Site change per release | None | Every time |

**Layout in the aimdb repo**

- `scripts/install.sh`: the wrapper, with `RUST_VERSION` and `AIMDB_VERSION` as placeholders.
- `dist` config in `Cargo.toml` (or `dist-workspace.toml`): the `shell` installer for the `aimdb-cli` package only, built with `--features transport-tcp`.
- The release workflow fills in both placeholders, runs shellcheck and attaches `install.sh` next to the `dist` assets.

**Hosting on aimdb.dev**

- `/install` returns a 302 to `https://github.com/aimdb-dev/aimdb/releases/latest/download/install.sh`. aimdb-site holds only this one redirect rule.
- `/install/v1.4.0` (any version) can redirect to `releases/download/v1.4.0/install.sh`, for docs and bug reports that need an exact version.
- Each release’s `install.sh` downloads the `dist` installer from **its own** tag, not from `latest`. This way a script from one release can’t install a binary from another.

`curl -L` follows the redirect, and `-fsSL` includes `-L`. If you’d rather not depend on redirects, the site build can instead fetch the latest `install.sh` and serve it as `text/plain`. That costs a site rebuild per release.

## Security

A `curl | sh` script runs with the user’s full rights, so it must be short, easy to read, and must stop at the first problem.

- **Truncated download:** the whole script goes inside a `main()` function that’s called on the last line. If the download stops partway, nothing runs. `scripts/install.sh` does this.
- **HTTPS only:** every download it makes uses `curl --proto '=https' --tlsv1.2`.
- **Checksums:** the `dist` installer checks the archive’s checksum before unpacking it. The rustup installer does its own checks.
- **No sudo:** everything installs under `$HOME` (`~/.cargo/bin`, `~/.rustup`). Anything that would need root only prints a hint.
- **Consent:** installing a toolchain asks first, unless `--yes` was passed.
- **Readable:** the demo page links the script’s source next to the command. The script is kept under about 150 lines, with no downloaded helper scripts other than rustup’s and `dist`’s.
- **Provenance:** release assets get GitHub artifact attestations, so careful users can run `gh attestation verify` on the archive.

## Testing

CI runs the script against each row of the behavior table on every pull request that touches `scripts/install.sh`. It runs again on the release candidate, against the real assets.

| Case | Where it runs | Passes when |
| --- | --- | --- |
| Lint | Any runner | `shellcheck -s sh` is clean; `sh -n` with `dash` and `bash --posix` |
| No Rust, `--yes` | `ubuntu:24.04`, `debian:12`, `fedora` containers | `aimdb --version` and `rustc +1.98 --version` work |
| No Rust, no terminal | `ubuntu:24.04` with no `--yes` | Exits 0, installs the CLI, prints the `--yes` hint |
| rustup with a newer default | `ubuntu:24.04` with stable preinstalled | 1.98 is added; `rustup default` hasn’t changed |
| Distro `cargo` only | `debian:12` with the `cargo` package | Warns; no rustup is installed |
| No `cc` | Container without build tools | Prints the apt/dnf hint; CLI still installed |
| macOS, no Rust | `macos-latest` runner | Same as the Linux “No Rust” case |
| End to end | `ubuntu:24.04`, `macos-latest`, nightly | `aimdb run --git` on talk-to-your-fleet reaches a running hub |

The end-to-end case is the one that matters to visitors. It covers the script, the CLI and the fleet repo together, so a break in any of them shows up before a visitor hits it.

## Versioning and rollout

The script ships with the next tagged release. The demo page switches to it only once the end-to-end test passes.

- [x] Set up dist in the aimdb repo: `shell` installer, `aimdb-cli` only (archives built by `scripts/build-cli-archive.sh` with `transport-tcp`).
- [x] Add `scripts/install.sh` with the `main()` wrapper and the version placeholders.
- [x] Extend the release workflow: fill in the placeholders, shellcheck, attach `install.sh`, add attestations.
- [x] Add the test matrix from Testing.
- [ ] Tag a release candidate and check the assets by hand on a clean Mac and a clean Ubuntu.
- [ ] Add the `/install` and `/install/<version>` redirects in aimdb-site.
- [ ] Change the install steps in the talk-to-your-fleet README to the one-liner, and drop the pinned `cargo install --git` step.
- [ ] Change the last step of the demo page to the three commands, with a link to the script source and the Linux/macOS note.

Old releases keep working: a pinned `/install/<version>` URL still resolves to that release’s own script and binaries.

## Open questions

- Should the demo page’s copy button include `--yes`? That’s one less question for the visitor, but the rustup install then happens without a prompt.
- Should the script also run `. "$HOME/.cargo/env"`-style PATH setup for the current shell? A piped script can’t change its parent shell, so the alternative is printing the line, which it does now.
- Alpine/musl: build an `x86_64-unknown-linux-musl` target in `dist`, or treat Alpine as unsupported?
- Install directory: keep the `dist` default (`$CARGO_HOME/bin`, already on PATH after rustup), or use a separate `~/.aimdb/bin`?
- Should `aimdb self update` reuse the same release assets, so the install script and updates never diverge?

## Implementation notes

What the code does where this draft is silent or turned out to be wrong.

- **dist does not own the release workflow, and only makes the installer.**
  dist picks packages by tag: `vX.Y.Z` releases every package at version
  X.Y.Z, but `aimdb-cli` has its own version (0.8.0 next to workspace 3.0.0),
  so `dist plan --tag v3.0.1` finds nothing to release. And dist cannot pin
  the glibc version of a Linux build: on Ubuntu 22.04 runners its binaries
  need glibc 2.35, and its cross-built armv7 binary needs 2.34, too new for
  Raspberry Pi OS Bullseye. So `scripts/build-cli-archive.sh` builds every
  archive in dist's layout (Linux with `cargo zigbuild` against glibc 2.28),
  `scripts/assemble-release.sh` runs `dist build --artifacts=global` under the
  `aimdb-cli-v<version>` tag for the installer, and `release.yml` attaches
  both to the repo-wide `vX.Y.Z` release. `dist-workspace.toml` has no
  `ci = "github"`.
- **ARM.** Linux builds cover x86_64, arm64 and armv7 (hard-float, NEON:
  Raspberry Pi 2 and later); macOS covers both. `install.sh` picks the build
  by the userland, not the kernel: a 32-bit Raspberry Pi OS on a 64-bit
  kernel reports `aarch64` but gets armv7. ARMv6 (Pi Zero, Pi 1) is refused
  with a message. CI tests arm64 natively and armv7 under QEMU, including
  Debian 11 for the glibc floor.
- **Checksums are in install.sh, not in dist's installer.** dist 0.34 embeds
  archive checksums in its installer only when every archive is built in the
  same invocation, which a per-runner CI build never is; without them, it
  says "no checksums to verify" and installs anyway. So
  `scripts/fill-install-sh.sh` writes each archive's SHA-256 into the script
  at release time. `install.sh` downloads the archive for its platform,
  checks it, and hands the checked file to dist's installer through its
  documented mirror override (`AIMDB_CLI_DOWNLOAD_URL=file://…`). That also
  pins each script to the exact bytes of its release.
- **Length:** about 200 lines rather than 150; the checksum check and the
  platform detection it needs account for most of the difference.
- **Rust version** is the full channel in `rust-toolchain.toml` (`1.98.0`),
  not `1.98`.
- **rustup** comes from `https://static.rust-lang.org/rustup/rustup-init.sh`,
  the official file that `https://sh.rustup.rs` redirects to.
- **Archives are `.tar.gz`**, not dist's default `.tar.xz`, so minimal images
  without `xz` can unpack them.
- **Alpine/musl** stops with a clear message instead of a dist error, until
  the open question below is settled.
- **`AIMDB_DOWNLOAD_URL`** overrides the release URL. It exists for the tests,
  which serve a dist build of the commit under test over HTTPS
  (`scripts/install-test/serve-https.py`) and check each row of the behavior
  table with `scripts/install-test/run-case.sh`. Downloads stay HTTPS-only.
- **End to end** counts the hub as up once `aimdb instance list` shows an
  instance. If the fleet's hub serves TCP only, the check needs its
  endpoint instead.
