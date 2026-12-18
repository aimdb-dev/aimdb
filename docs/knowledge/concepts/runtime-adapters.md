---
type: Concept
title: "Runtime adapters"
description: "AimDB code is runtime-agnostic; an adapter for Tokio, Embassy or WASM is the only platform-specific choice."
tags: [runtime, tokio, embassy, wasm]
sources:
  - id: core-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md
    title: "aimdb-core README"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: tokio-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md
    title: "aimdb-tokio-adapter README"
  - id: wasm-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/README.md
    title: "aimdb-wasm-adapter README"
  - id: tokio-manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/Cargo.toml
    title: "aimdb-tokio-adapter Cargo.toml"
  - id: runner
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/builder.rs
    title: "AimDbRunner implementation"
  - id: bindings
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/src/bindings.rs
    title: "Browser bindings"
  - id: uds
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs
    title: "Unix socket transport"
generated: { by: "human:lxsaah", at: "2026-12-18T21:10:54Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

The only platform-specific code in an AimDB application is the choice of
runtime adapter passed to the builder.[^core-readme] Adapters implement
`RuntimeOps`: the instance clock, sleeping and logging.[^tokio-readme]

| Tier | Adapter | Footprint |
| --- | --- | --- |
| Microcontrollers (Cortex-M), `no_std` | [aimdb-embassy-adapter](../crates/aimdb-embassy-adapter.md) | ~50 KB+ |
| Edge gateways, containers | [aimdb-tokio-adapter](../crates/aimdb-tokio-adapter.md) | ~10 MB+ |
| Browser | [aimdb-wasm-adapter](../crates/aimdb-wasm-adapter.md) | ~2 MB+ |

Footprints are the README's figures.[^root-readme]
`AimDbRunner::run()` polls the collected futures together using
`FuturesUnordered`.[^runner] The application can await the runner directly.
The browser bindings use `spawn_local` to drive it.[^bindings][^wasm-readme]

Adapters can provide network transports through core’s I/O traits,
as the Tokio adapter does with its `net` feature.[^tokio-manifest]
Some connectors also use runtime APIs directly. The Unix socket
connector binds a Tokio `UnixListener`.[^uds]

# Choosing

Use Tokio for Linux, macOS, Windows and existing Tokio code. Use Embassy
for MCUs, `no_std` targets and minimal footprint.[^guide]

[^core-readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^tokio-readme]: [aimdb-tokio-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md)
[^wasm-readme]: [aimdb-wasm-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/README.md)
[^tokio-manifest]: [aimdb-tokio-adapter Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/Cargo.toml)
[^runner]: [AimDbRunner implementation](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/builder.rs)
[^bindings]: [Browser bindings](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/src/bindings.rs)
[^uds]: [Unix socket transport](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs)
