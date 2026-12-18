---
type: Rust Crate
title: "aimdb-tokio-adapter"
description: "Tokio runtime adapter for AimDB on std platforms: Linux, macOS, Windows, servers and containers."
resource: https://crates.io/crates/aimdb-tokio-adapter
tags: [runtime, tokio, std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/Cargo.toml
    title: "aimdb-tokio-adapter Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md
    title: "aimdb-tokio-adapter README"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-tokio-adapter
    title: "aimdb-tokio-adapter on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:31:50Z" }
x-aimdb-crate-version: "0.8.0"
---

`aimdb-tokio-adapter` implements `aimdb_core::RuntimeOps` on Tokio. It
creates the per-instance clock, sleeps through `tokio::time` and supplies
application logging; portable callbacks reach these through
`ctx.time()` and `ctx.log()`.[^readme] Pass
`Arc::new(TokioAdapter::new()?)` to `AimDbBuilder::runtime()` and configure
records with `TokioRecordRegistrarExt::buffer()`. It works on the
multi-threaded and the current-thread runtime.[^readme] See
[runtime adapters](../concepts/runtime-adapters.md).

# Features

| Feature | What it enables |
| --- | --- |
| `std`, `tokio-runtime` | Defaults |
| `net` | Tokio TCP and UDP transports for connectors |
| `embedded-io` | `embedded-io-async` traits on the `net` streams |
| `observability` | Buffer metrics and stage profiling |
| `tracing`, `log` | Operational event destinations |
| `test-utils` | Core test helpers |

The table follows the crate README.[^readme] The crate is std-only.[^manifest]

# Logging

`ctx.log()` forwards to the application's `log` backend. Without one, it
prints info and warn to stdout and errors to stderr, and drops debug.[^readme]

# Version

Workspace manifest version: 0.8.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.8.0.[^crates-io]

[^manifest]: [aimdb-tokio-adapter Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/Cargo.toml)
[^readme]: [aimdb-tokio-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md)
[^crates-io]: [aimdb-tokio-adapter on crates.io](https://crates.io/crates/aimdb-tokio-adapter)
