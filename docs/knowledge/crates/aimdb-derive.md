---
type: Rust Crate
title: "aimdb-derive"
description: "Proc macros for AimDB: #[derive(RecordKey)], the Linkable, Shareable and RosMessage derives, and migration_chain!."
resource: https://crates.io/crates/aimdb-derive
tags: [core, macros, derive, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/Cargo.toml
    title: "aimdb-derive Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/README.md
    title: "aimdb-derive README"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/src/lib.rs
    title: "aimdb-derive source"
  - id: core-manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml
    title: "aimdb-core Cargo.toml"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-derive
    title: "aimdb-derive on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.3.0"
---

`aimdb-derive` holds AimDB's procedural macros.[^lib]

| Macro | What it generates |
| --- | --- |
| `#[derive(RecordKey)]` | `RecordKey` with `as_str()` and `link_address()`, plus `Borrow<str>` and `Hash` on the string key |
| `#[derive(Linkable)]` | A `Linkable` wire encoding for a contract |
| `#[derive(Shareable)]` | The `Shareable` contract for shared state |
| `#[derive(RosMessage)]` | ROS 2 message identity |
| `migration_chain!` | A version chain from migration steps |

The table follows the macro definitions.[^lib] A variant's optional
`#[link_address = "..."]` gives it a connector address.[^lib] The
generated code is `no_std` compatible.[^readme] Most users reach these
macros through re-exports in `aimdb-core` and `aimdb-data-contracts`.

`aimdb-core` re-exports the `RecordKey` derive through its default `derive` feature.[^core-manifest]
The current attribute form binds a key enum to its payload with
`#[record_key(contract = T, prefix = "...")]` or
`#[record_key(payload = T)]`; the older `key_prefix` attribute is
removed.[^guide] The crate README still documents `#[key_prefix]`, so
prefer the usage guide. The macro rejects `#[key_prefix]` with the error
"key_prefix was removed; use prefix inside record_key".[^lib] See
[records and keys](../concepts/records-and-keys.md).

# Version

Workspace manifest version: 0.3.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.3.0.[^crates-io]

[^manifest]: [aimdb-derive Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/Cargo.toml)
[^readme]: [aimdb-derive README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/README.md)
[^lib]: [aimdb-derive source](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-derive/src/lib.rs)
[^core-manifest]: [aimdb-core Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^crates-io]: [aimdb-derive on crates.io](https://crates.io/crates/aimdb-derive)
