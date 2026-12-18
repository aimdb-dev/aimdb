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
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
---

The only platform-specific code in an AimDB application is the choice of
runtime adapter passed to the builder.[^core-readme] Adapters implement
`RuntimeOps`: the instance clock, sleeping and logging.[^tokio-readme]

| Tier | Adapter | Footprint |
| --- | --- | --- |
| Microcontrollers (Cortex-M), `no_std` | [aimdb-embassy-adapter](../crates/aimdb-embassy-adapter.md) | ~50 KB+ |
| Edge gateways, containers | [aimdb-tokio-adapter](../crates/aimdb-tokio-adapter.md) | ~10 MB+ |
| Browser | [aimdb-wasm-adapter](../crates/aimdb-wasm-adapter.md) | ~2 MB+ |

Footprints are the README's figures.[^root-readme] Tasks spawn with
`tokio::spawn` on Tokio, a static task pool on Embassy, and `spawn_local`
in the browser.[^wasm-readme]

Adapters also provide network transports (`net` features) behind core's
runtime-neutral I/O traits, so connector crates need no runtime
dependency.[^tokio-manifest]

# Choosing

Use Tokio for Linux, macOS, Windows and existing Tokio code. Use Embassy
for MCUs, `no_std` targets and minimal footprint.[^guide]

[^core-readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^tokio-readme]: [aimdb-tokio-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md)
[^wasm-readme]: [aimdb-wasm-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/README.md)
[^tokio-manifest]: [aimdb-tokio-adapter Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/Cargo.toml)
