---
type: Rust Crate
title: "aimdb-cdr"
description: "no_std serde encoding for OMG CDR (XCDR1), the ROS 2 wire format."
resource: https://crates.io/crates/aimdb-cdr
tags: [codec, cdr, ros2, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-cdr/Cargo.toml
    title: "aimdb-cdr Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-cdr/README.md
    title: "aimdb-cdr README"
  - id: contracts-manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml
    title: "aimdb-data-contracts Cargo.toml"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-cdr
    title: "aimdb-cdr on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.1.0"
---

`aimdb-cdr` encodes and decodes OMG CDR (XCDR1) with the 4-byte
encapsulation header. It encodes little-endian and decodes both
endiannesses. `to_slice` writes without allocating, and `to_vec` needs
`alloc`.[^readme] `Option`, enums, maps and `char` have no XCDR1 mapping in
ROS 2 and are rejected.[^readme] It backs the `linkable-cdr` codec and the
[Zenoh connector's](aimdb-zenoh-connector.md) ROS 2 profile.[^contracts-manifest]

# Version

Workspace manifest version: 0.1.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.1.0.[^crates-io]

[^manifest]: [aimdb-cdr Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-cdr/Cargo.toml)
[^readme]: [aimdb-cdr README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-cdr/README.md)
[^contracts-manifest]: [aimdb-data-contracts Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml)
[^crates-io]: [aimdb-cdr on crates.io](https://crates.io/crates/aimdb-cdr)
