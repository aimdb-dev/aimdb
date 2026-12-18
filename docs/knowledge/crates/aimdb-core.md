---
type: Rust Crate
title: "aimdb-core"
description: "The AimDB engine: typed records, buffers, the builder, transforms, connectors' SPI and AimX remote access, on std and no_std."
resource: https://crates.io/crates/aimdb-core
tags: [core, no-std, std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml
    title: "aimdb-core Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md
    title: "aimdb-core README"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-core
    title: "aimdb-core on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "3.0.0"
---

`aimdb-core` is the crate every AimDB application depends on. It provides a
type-safe pipeline in which the Rust type is the schema, and records flow
through typed producer-consumer stages that compile unchanged for Tokio,
Embassy and WASM.[^readme]

It holds the [records and keys](../concepts/records-and-keys.md), the three
[buffers](../concepts/buffers.md), the builder and its
[pipeline stages](../concepts/pipeline-stages.md), the
[links](../concepts/links.md) and the connector SPI that
[connectors](../concepts/connectors.md) implement, and the
[AimX remote access](../concepts/remote-access-aimx.md) server. A runtime is
chosen by passing a [runtime adapter](../concepts/runtime-adapters.md) to
the builder.[^readme]

# Features

| Feature | What it enables |
| --- | --- |
| `std` (default) | Implies `alloc`, `serde`, `remote` and `connector-session` |
| `alloc` (default) | Heap allocation on `no_std` |
| `derive` (default) | The `RecordKey` derive from [aimdb-derive](aimdb-derive.md) |
| `remote` | JSON value codec and the AimX data model; compiles on `no_std + alloc` |
| `connector-session` | The connector-session substrate that transports and the AimX server use |

The feature list is taken from the manifest comments.[^manifest] On
embedded targets, depend on it with `default-features = false`.[^guide]

# Caveats

The README quick start notes that the typed keys and tap API it shows are
newer than the crates.io release, and installs the crates from `main`.[^root-readme]

# Version

Workspace manifest version: 3.0.0.[^manifest] Latest on crates.io as of 2026-12-18: 3.0.0.[^crates-io]

[^manifest]: [aimdb-core Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/Cargo.toml)
[^readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^crates-io]: [aimdb-core on crates.io](https://crates.io/crates/aimdb-core)
