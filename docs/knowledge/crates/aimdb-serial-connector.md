---
type: Rust Crate
title: "aimdb-serial-connector"
description: "COBS-framed serial/UART transport for AimX: record mirroring and remote access on Tokio and Embassy."
resource: https://crates.io/crates/aimdb-serial-connector
tags: [connector, serial, uart, aimx, embedded]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/Cargo.toml
    title: "aimdb-serial-connector Cargo.toml"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/src/lib.rs
    title: "aimdb-serial-connector crate docs"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-serial-connector
    title: "aimdb-serial-connector on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.2.0"
---

`aimdb-serial-connector` carries the same compact AimX JSON as UDS,
framed with COBS and a `0x00` delimiter so it resynchronises on a lossy
line.[^lib] The byte source comes from an adapter: `EmbassyUart` on the MCU,
or a Tokio serial stream on the host.[^lib]

A UART has no connect or disconnect. A client's `hello` marks a new
session, and the server ends the previous one and releases its buffer
slots.[^lib] The `connector` feature is runtime-neutral, and `std` adds the
`tokio-serial` port backend.[^manifest]

# Version

Workspace manifest version: 0.2.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.2.0.[^crates-io]

[^manifest]: [aimdb-serial-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/Cargo.toml)
[^lib]: [aimdb-serial-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/src/lib.rs)
[^crates-io]: [aimdb-serial-connector on crates.io](https://crates.io/crates/aimdb-serial-connector)
