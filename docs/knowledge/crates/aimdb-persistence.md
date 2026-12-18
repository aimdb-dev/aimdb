---
type: Rust Crate
title: "aimdb-persistence"
description: "Optional persistence layer: a backend trait plus builder, record and query extensions for record history."
resource: https://crates.io/crates/aimdb-persistence
tags: [persistence, history]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/Cargo.toml
    title: "aimdb-persistence Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/README.md
    title: "aimdb-persistence README"
  - id: builder-ext
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/src/builder_ext.rs
    title: "aimdb-persistence builder extension"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-persistence
    title: "aimdb-persistence on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.3.0"
---

`aimdb-persistence` adds long-term record history without changing
`aimdb-core`. Persistence is a buffer subscriber, like `.tap()`.[^readme]

| Item | What it adds |
| --- | --- |
| `PersistenceBackend` | Trait for concrete backends |
| `AimDbBuilderPersistExt` | `.with_persistence(backend, retention)` |
| `RecordRegistrarPersistExt` | `.persist()` on a record |
| `AimDbQueryExt` | `.query_latest()` and `.query_range()` |

The table follows the README.[^readme] Retention cleanup runs at start and
then every 24 hours. It keeps each record's newest row however old it
is.[^readme] History is stored under the record key, and `T` must
implement `Serialize`.[^readme] `with_persistence` also registers a query
handler, so AimX `record.query` reaches the backend.[^builder-ext] The
concrete backend is
[aimdb-persistence-sqlite](aimdb-persistence-sqlite.md).

# Version

Workspace manifest version: 0.3.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.3.0.[^crates-io]

[^manifest]: [aimdb-persistence Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/Cargo.toml)
[^readme]: [aimdb-persistence README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/README.md)
[^builder-ext]: [aimdb-persistence builder extension](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence/src/builder_ext.rs)
[^crates-io]: [aimdb-persistence on crates.io](https://crates.io/crates/aimdb-persistence)
