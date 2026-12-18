---
type: Rust Crate
title: "aimdb-bench"
description: "Internal benchmark crate: allocations per message, latency and throughput on Tokio and Embassy. Not published."
resource: https://github.com/aimdb-dev/aimdb/tree/main/aimdb-bench
tags: [benchmarks, internal]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/Cargo.toml
    title: "aimdb-bench Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/README.md
    title: "aimdb-bench README"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: baselines
    resource: https://github.com/aimdb-dev/aimdb/tree/main/aimdb-bench/data/baselines
    title: "aimdb-bench committed baselines"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.1.0"
---

`aimdb-bench` measures B0 allocations per message, B1 push-to-receive
latency and B2 throughput; B1 and B2 share one Criterion bench per
adapter.[^readme] It is not for production use and has `publish = false`.[^manifest]
Committed baselines live in `aimdb-bench/data/baselines`.[^root-readme]
At this revision they cover Tokio, Embassy, the connector boundary and
STM32H5 cycle counts. There is no WASM baseline.[^baselines]

# Version

Workspace manifest version: 0.1.0.[^manifest]

[^manifest]: [aimdb-bench Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/Cargo.toml)
[^readme]: [aimdb-bench README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^baselines]: [aimdb-bench committed baselines](https://github.com/aimdb-dev/aimdb/tree/main/aimdb-bench/data/baselines)
