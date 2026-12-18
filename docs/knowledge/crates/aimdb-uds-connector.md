---
type: Rust Crate
title: "aimdb-uds-connector"
description: "Unix-domain-socket transport for AimX: local record mirroring and remote access."
resource: https://crates.io/crates/aimdb-uds-connector
tags: [connector, uds, aimx, transport]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/Cargo.toml
    title: "aimdb-uds-connector Cargo.toml"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs
    title: "aimdb-uds-connector crate docs"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-uds-connector
    title: "aimdb-uds-connector on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.2.0"
---

`aimdb-uds-connector` contributes the UDS dialer, listener and connection,
and reuses the AimX codec, dispatch and engines from `aimdb-core`.[^lib]
`UdsServer` serves the AimX toolset on a socket when registered with
`with_connector`. `UdsClient` mirrors records to a peer under the `uds`
scheme with `link_to` and `link_from`.[^lib] It is the default transport of
[aimdb-client](aimdb-client.md).

# Version

Workspace manifest version: 0.2.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.2.0.[^crates-io]

[^manifest]: [aimdb-uds-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/Cargo.toml)
[^lib]: [aimdb-uds-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs)
[^crates-io]: [aimdb-uds-connector on crates.io](https://crates.io/crates/aimdb-uds-connector)
