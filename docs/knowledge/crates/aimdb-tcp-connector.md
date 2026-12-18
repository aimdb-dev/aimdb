---
type: Rust Crate
title: "aimdb-tcp-connector"
description: "Length-prefixed TCP transport for AimX: record mirroring and remote access on Tokio and Embassy."
resource: https://crates.io/crates/aimdb-tcp-connector
tags: [connector, tcp, aimx, transport]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/Cargo.toml
    title: "aimdb-tcp-connector Cargo.toml"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/src/lib.rs
    title: "aimdb-tcp-connector crate docs"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-tcp-connector
    title: "aimdb-tcp-connector on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.2.0"
---

`aimdb-tcp-connector` frames each [AimX](../concepts/remote-access-aimx.md)
envelope as a big-endian `u32` length plus payload. It adds only the
framing and `TcpClient`/`TcpServer` sugar. The socket comes from an
adapter (`TokioNet`, `EmbassyNet`), and the codec and session engines
come from `aimdb-core`.[^lib] The `connector` feature is the whole
runtime-neutral crate; `std` lifts `no_std`.[^manifest]

`TcpServer` and `TcpClient` are the recommended way to mirror records
between native processes.[^guide]

# Version

Workspace manifest version: 0.2.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.2.0.[^crates-io]

[^manifest]: [aimdb-tcp-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/Cargo.toml)
[^lib]: [aimdb-tcp-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/src/lib.rs)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^crates-io]: [aimdb-tcp-connector on crates.io](https://crates.io/crates/aimdb-tcp-connector)
