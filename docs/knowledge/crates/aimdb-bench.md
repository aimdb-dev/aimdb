---
type: Rust Crate
title: "aimdb-bench"
description: "Internal benchmark crate: allocations per message, latency and throughput across Tokio, Embassy and WASM. Not published."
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
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:31:50Z" }
x-aimdb-crate-version: "0.1.0"
---

`aimdb-bench` measures B0 allocations per message, B1 push-to-receive
latency and B2 throughput; B1 and B2 share one Criterion bench per
adapter.[^readme] It is not for production use and has `publish = false`.[^manifest]
Committed baselines live in `aimdb-bench/data/baselines`.[^root-readme]

# Version

Workspace manifest version: 0.1.0.[^manifest]

[^manifest]: [aimdb-bench Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/Cargo.toml)
[^readme]: [aimdb-bench README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
