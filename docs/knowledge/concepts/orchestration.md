---
type: Concept
title: "Orchestration with shared state"
description: "Tasks gate their work on a shared system-state record without polling: Shareable, .shared(), single_writer, WaitSet and Deadline."
tags: [orchestration, state, core]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: design-064
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/design/064-aimdb-orchestration.md
    title: "Design 064: Orchestration with AimDB records"
  - id: builder
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/builder.rs
    title: "aimdb-core builder (validate_sampled_read)"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Orchestration in AimDB uses ordinary records, not a framework. One
orchestrator writes the system state, every stage can read it, and
`build()` rejects reads that could disagree.[^root-readme] Tasks are
state-aware, not stateful. They read the state when a trigger arrives and
act per state.[^design-064]

# Parts

- **State record.** A `Shareable` contract in a `SingleLatest` record with
  `.single_writer()`. `build()` reports a `.shared()` read of a missing
  record, a wrong type, another buffer or a record without a single
  writer.[^builder]
- **`.shared(KEY)`.** Inside a transform, reads the state's latest value
  without the state triggering the stage.[^root-readme]
- **Read-skew check.** `build()` fails when a stage reads two records
  derived from the same command.[^root-readme]
- **`WaitSet` and `Deadline`.** The orchestrator waits for a reply or a
  deadline. Its policy is pure functions, testable without a
  runtime.[^root-readme]

It builds for `no_std` with `alloc`.[^root-readme] Phase 1 is implemented,
and follow-up questions are in §9 of the design.[^design-064] Run
`cargo run -p hello-orchestration`.[^root-readme]

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^design-064]: [Design 064: Orchestration with AimDB records](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/064-aimdb-orchestration.md)
[^builder]: [aimdb-core builder (validate_sampled_read)](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/builder.rs)
