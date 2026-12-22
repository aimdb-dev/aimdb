---
type: Playbook
title: "Pin AimDB versions"
description: "How to pin AimDB crates, which versions match this revision, and which old [patch.crates-io] entries to remove."
tags: [versions, dependencies]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: cargo
    resource: https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html
    title: "Cargo version requirements"
generated: { by: "process:claude-code", at: "2026-12-22T20:19:41Z" }
verified: { by: "human:lxsaah", at: "2026-12-22T20:32:27Z" }
---

Use this when you choose AimDB dependency versions.

# Steps

1. **Pick the crate versions.** Each crate page records its manifest
   version as `x-aimdb-crate-version`. At this revision they are
   `aimdb-core` 3.0, `aimdb-tokio-adapter` 0.8, `aimdb-mqtt-connector` 0.8
   and `aimdb-knx-connector` 0.6.[^guide]
2. **Choose a version range.** Use `"=3.0.0"` for exactly 3.0.0 or
   `"~3.0.0"` for patch updates within 3.0.x. Cargo treats `"3.0"` as
   `^3.0`, allowing compatible releases from 3.0.0 up to, but excluding,
   4.0.0.[^cargo]
3. **Upgrade AimX peers together.** AimDB 3.0 speaks AimX 4.0, which
   refuses AimX 3.x peers at `hello`. Servers, clients, the CLI, the MCP
   server and browser bridges move at the same time.[^v3]
4. **Remove old patches.** Delete `[patch.crates-io]` entries that earlier
   AimDB guides asked for. This revision needs none, but the published
   `aimdb-embassy-adapter` 0.8.0 still needs a patched
   `embassy-sync`.[^guide]

# Caveats

The README quick start installs from `main` because its typed-key and
tap API is newer than crates.io.[^root-readme]

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^cargo]: [Cargo version requirements](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html)
