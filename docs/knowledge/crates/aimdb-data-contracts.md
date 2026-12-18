---
type: Rust Crate
title: "aimdb-data-contracts"
description: "Data-contract traits (SchemaType, Streamable, Linkable, Simulatable, Observable, MigrationStep/MigrationChain, Settable, Shareable), Key<T>, codecs, admission and the aimdb.lock check."
resource: https://crates.io/crates/aimdb-data-contracts
tags: [contracts, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml
    title: "aimdb-data-contracts Cargo.toml"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/lib.rs
    title: "aimdb-data-contracts crate docs"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: migratable
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/migratable.rs
    title: "aimdb-data-contracts migratable module"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-data-contracts
    title: "aimdb-data-contracts on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.3.0"
---

`aimdb-data-contracts` defines the traits that make a Rust type a
[data contract](../concepts/data-contracts.md): a schema with a stable
identity that works the same on MCU, edge and cloud.[^lib] It also provides
`Key<T>`, the typed key for contract records, behind its `aimdb-core`
feature, and the migration and lock machinery described in
[contract evolution](../concepts/contract-evolution.md).[^guide]

# Features

| Feature | What it enables |
| --- | --- |
| `alloc` (default) | `serde/alloc` |
| `linkable` | Format-neutral connector contract; enables `aimdb-core` |
| `linkable-json`, `linkable-postcard`, `linkable-cdr` | JSON, Postcard and CDR codecs |
| `ros2` | ROS 2 message identity for `ros2://` links |
| `migratable` | Migration chains; implies `linkable` |
| `observable` | `.observe()` signal extraction |
| `simulatable` | Simulation support; dev-tier, never a default |
| `settable` | `Settable`, a pure trait |
| `shareable` | `Shareable` and `.shared()`; enables `aimdb-core` |
| `lock` | The `aimdb.lock` shape check; dev-dependency only |

Feature descriptions follow the manifest.[^manifest] The `lock` feature
belongs in `[dev-dependencies]` only.[^guide] `Key<T>` exists only when
the optional `aimdb-core` dependency is enabled, which `linkable`,
`observable`, `simulatable` and `shareable` do.[^lib][^manifest]

# Caveats

The manifest's package description names a `Migratable` trait. The
crate has no such trait: migrations use `MigrationStep` and
`MigrationChain` behind the `migratable` feature.[^migratable]

# Version

Workspace manifest version: 0.3.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.3.0.[^crates-io]

[^manifest]: [aimdb-data-contracts Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml)
[^lib]: [aimdb-data-contracts crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/lib.rs)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^migratable]: [aimdb-data-contracts migratable module](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/migratable.rs)
[^crates-io]: [aimdb-data-contracts on crates.io](https://crates.io/crates/aimdb-data-contracts)
