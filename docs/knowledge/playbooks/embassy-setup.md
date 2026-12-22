---
type: Playbook
title: "Set up AimDB on Embassy"
description: "Dependencies and the embassy-time timer queue for AimDB firmware."
tags: [embassy, embedded, setup, no-std]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: adapter
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/README.md
    title: "aimdb-embassy-adapter README"
generated: { by: "process:claude-code", at: "2026-12-22T20:19:41Z" }
verified: { by: "human:lxsaah", at: "2026-12-22T20:32:27Z" }
---

Use this when you add AimDB to an Embassy firmware project. Start from
an Embassy project created with Embassy's own guide.[^guide]

# Steps

1. **Add dependencies.** Add `aimdb-core` with `default-features = false`,
   plus [aimdb-embassy-adapter](../crates/aimdb-embassy-adapter.md), an
   executor, `embassy-time` and the board HAL.[^guide]
2. **Enable a generic timer queue.** Turn on a `generic-queue-N` feature of
   `embassy-time` in the binary; `generic-queue-16` is a reasonable start.
   AimDB drives its futures from one task, so the default executor timer
   queue panics at the first timer await.[^guide]
3. **Initialise the allocator** before building AimDB, then pass
   `Arc::new(EmbassyAdapter::new())` to the builder.[^adapter]
4. **Supply a defmt logger**, such as `defmt-rtt` with `probe-rs`.[^adapter]
5. **Check the build** with `make test-embedded` in the workspace.[^adapter]

# Caveats

- Size buffer capacities for the device heap, and watch executor task
  sizes on the board.[^adapter]
- `aimdb-embassy-adapter` 0.8.0 on crates.io still needs a patched
  `embassy-sync`; use a later release or a git revision of AimDB.[^guide]

# Examples

See `examples/embassy-mqtt-connector-demo`, `embassy-knx-connector-demo`
and `embassy-serial-connector-demo`.[^adapter]

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^adapter]: [aimdb-embassy-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-embassy-adapter/README.md)
