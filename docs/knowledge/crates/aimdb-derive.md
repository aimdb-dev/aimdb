---
type: Rust Crate
title: "aimdb-derive"
description: "Derive macros for AimDB record key types, chiefly #[derive(RecordKey)]."
resource: https://crates.io/crates/aimdb-derive
tags: [core, macros, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/Cargo.toml
    title: "aimdb-derive Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/README.md
    title: "aimdb-derive README"
  - id: core-manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml
    title: "aimdb-core Cargo.toml"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-derive
    title: "aimdb-derive on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:31:50Z" }
x-aimdb-crate-version: "0.3.0"
---

`aimdb-derive` provides `#[derive(RecordKey)]`, which turns an enum into
compile-time checked record keys: each variant maps to a string key, and
the macro generates `RecordKey` with `as_str()` plus `Borrow<str>` for
O(1) map lookups. It is `no_std` compatible.[^readme]

`aimdb-core` re-exports it through its default `derive` feature.[^core-manifest]
The current attribute form binds a key enum to its payload with
`#[record_key(contract = T, prefix = "...")]` or
`#[record_key(payload = T)]`; the older `key_prefix` attribute is
removed.[^guide] The crate README still documents `#[key_prefix]`, so
prefer the usage guide. See [records and keys](../concepts/records-and-keys.md).

# Version

Workspace manifest version: 0.3.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.3.0.[^crates-io]

[^manifest]: [aimdb-derive Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/Cargo.toml)
[^readme]: [aimdb-derive README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/README.md)
[^core-manifest]: [aimdb-core Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^crates-io]: [aimdb-derive on crates.io](https://crates.io/crates/aimdb-derive)
