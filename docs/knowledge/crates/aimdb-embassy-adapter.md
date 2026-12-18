---
type: Rust Crate
title: "aimdb-embassy-adapter"
description: "Embassy runtime adapter for AimDB on no_std microcontrollers such as Cortex-M."
resource: https://crates.io/crates/aimdb-embassy-adapter
tags: [runtime, embassy, no-std, embedded]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/Cargo.toml
    title: "aimdb-embassy-adapter Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/README.md
    title: "aimdb-embassy-adapter README"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-embassy-adapter
    title: "aimdb-embassy-adapter on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.8.0"
---

`aimdb-embassy-adapter` implements `RuntimeOps` on Embassy: a monotonic
clock, sleeps through `embassy_time::Timer`, and application logging
routed to `defmt`.[^readme] The firmware selects its Embassy HAL, executor
and time driver, initialises the allocator before building AimDB, and
passes `Arc::new(EmbassyAdapter::new())` to `AimDbBuilder::runtime()`.[^readme]

Embassy projects need patched dependencies; see
[Embassy setup](../playbooks/embassy-setup.md) and
[runtime adapters](../concepts/runtime-adapters.md).

# Features

| Feature | What it enables |
| --- | --- |
| `alloc` (default) | Heap-backed readers |
| `embassy-runtime` | Embassy executor, time and sync |
| `embassy-net-support` | The Embassy network stack only |
| `net` | Network transports for connectors |
| `connectors`, `connector-io` | Connector support and I/O such as UART (`EmbassyUart`) |
| `observability` | Buffer metrics and stage profiling |
| `defmt`, `tracing`, `log` | Operational event destinations |

The table follows the crate README.[^readme]

# Caveats

Choose buffer capacities that fit the device heap, and monitor the size of
executor tasks on the target board.[^readme]

# Version

Workspace manifest version: 0.8.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.8.0.[^crates-io]

[^manifest]: [aimdb-embassy-adapter Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/Cargo.toml)
[^readme]: [aimdb-embassy-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/README.md)
[^crates-io]: [aimdb-embassy-adapter on crates.io](https://crates.io/crates/aimdb-embassy-adapter)
