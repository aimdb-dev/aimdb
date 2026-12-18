---
type: Rust Crate
title: "aimdb-persistence-sqlite"
description: "SQLite backend for aimdb-persistence, using WAL mode and a dedicated writer thread; Tokio only."
resource: https://crates.io/crates/aimdb-persistence-sqlite
tags: [persistence, sqlite, tokio]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence-sqlite/Cargo.toml
    title: "aimdb-persistence-sqlite Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence-sqlite/README.md
    title: "aimdb-persistence-sqlite README"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-persistence-sqlite
    title: "aimdb-persistence-sqlite on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.3.0"
---

`aimdb-persistence-sqlite` stores record history in a local SQLite file.
It uses WAL mode and one writer thread, so the async executor never
blocks on SQLite I/O. SQLite is bundled.[^readme]
`SqliteBackend::new(path)` opens or creates the database and applies the
schema synchronously.[^readme]

# Caveats

It requires a Tokio runtime and will not link with the Embassy
adapter.[^readme]

# Version

Workspace manifest version: 0.3.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.3.0.[^crates-io]

[^manifest]: [aimdb-persistence-sqlite Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence-sqlite/Cargo.toml)
[^readme]: [aimdb-persistence-sqlite README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-persistence-sqlite/README.md)
[^crates-io]: [aimdb-persistence-sqlite on crates.io](https://crates.io/crates/aimdb-persistence-sqlite)
