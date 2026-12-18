---
type: Rust Crate
title: "aimdb-sync"
description: "Synchronous, blocking wrapper over AimDB for FFI, legacy code and scripts without an async executor."
resource: https://crates.io/crates/aimdb-sync
tags: [api, sync, ffi, std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-sync/Cargo.toml
    title: "aimdb-sync Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-sync/README.md
    title: "aimdb-sync README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-sync
    title: "aimdb-sync on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:31:50Z" }
x-aimdb-crate-version: "0.7.0"
---

`aimdb-sync` lets plain `fn main()` code produce and consume records. A
background thread runs AimDB's async tasks; producers write directly to
record buffers and consumers read through `Reader<T>`.[^readme]

`SyncProducer<T>` is `Send + Sync`; `SyncConsumer<T>` is `Send` only.
Consumers offer blocking, timeout and non-blocking receives, and
`get_latest()`.[^readme] Blocking calls panic if made from async code inside
a Tokio runtime.[^readme] The `data-contracts` feature adds
`SyncProducer::set_value` for `Settable` types.[^manifest]

In 3.0, `try_set`, `try_set_value` and `SyncError::SetTimeout` were
removed in favour of `set` and `set_value`, and reads return stamped
values.[^v3]

# Version

Workspace manifest version: 0.7.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.7.0.[^crates-io]

[^manifest]: [aimdb-sync Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-sync/Cargo.toml)
[^readme]: [aimdb-sync README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-sync/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-sync on crates.io](https://crates.io/crates/aimdb-sync)
