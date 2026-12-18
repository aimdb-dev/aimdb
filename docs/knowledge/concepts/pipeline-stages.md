---
type: Concept
title: "Pipeline stages: source, tap, transform and join"
description: "The builder verbs that produce and consume records: .source(), .simulate(), .tap(), .transform(), .transform_join() and .observe()."
tags: [core, pipeline, transforms]
sources:
  - id: core-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md
    title: "aimdb-core README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: registrar
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs
    title: "aimdb-core registrar API docs"
  - id: agents
    resource: https://github.com/aimdb-dev/aimdb/blob/main/AGENTS.md
    title: "AimDB AGENTS.md"
  - id: tokio-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md
    title: "aimdb-tokio-adapter README"
  - id: simulatable
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/simulatable.rs
    title: "aimdb-data-contracts simulatable module"
  - id: cfg
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/buffer/cfg.rs
    title: "Buffer delivery semantics"
generated: { by: "human:lxsaah", at: "2026-12-18T21:10:54Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Records relate to each other in a dependency graph, and the builder
declares the tasks that write and read them.[^core-readme] AimDB schedules
these tasks, so application code does not spawn its own readers.[^guide]

| Verb | Role |
| --- | --- |
| `.source()` | Gets a `Producer<T>` and writes the record, for example from a device |
| `.simulate()` | Writes generated samples from a `Simulatable` contract (extension trait behind `aimdb-data-contracts`' `simulatable` feature) |
| `.tap()` | Gets a `Reader<T>` for side effects |
| `.transform(input, ..)` | Derives this record reactively from another record |
| `.transform_join(..)` | Derives this record from several input records |
| `.observe()` | Extracts a signal from an `Observable` contract |

The roles follow the core README and usage guide.[^core-readme][^guide][^simulatable] A
tap subscribes during `build()`.[^registrar] Delivery depends on the
[buffer](buffers.md). `SingleLatest` collapses updates, `Mailbox` can
overwrite unread values, and a full `SpmcRing` drops the oldest value
and reports lag to affected readers.[^cfg]

Callbacks receive a `RuntimeContext` with
`ctx.time()` and `ctx.log()`, so portable code needs no platform
imports.[^core-readme]

# Rules checked at build

A source, a transform and an inbound link are alternative writers.
Conflicts are recorded and reported from `build()`.[^registrar] Select
simulation or hardware at compile time, and keep simulation dependencies
out of the hardware build.[^agents]

# Running

`builder.run().await` builds the database and drives every task. Use
`let (db, runner) = builder.build().await?` when the handle is needed,
then drive `runner.run()`.[^tokio-readme] Since 3.0, record tasks start in
registration order.[^v3]

See [links](links.md) for connector inputs and outputs, and
[orchestration](orchestration.md) for `.shared()` reads.

[^core-readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^registrar]: [aimdb-core registrar API docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs)
[^agents]: [AimDB AGENTS.md](https://github.com/aimdb-dev/aimdb/blob/main/AGENTS.md)
[^tokio-readme]: [aimdb-tokio-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tokio-adapter/README.md)
[^simulatable]: [aimdb-data-contracts simulatable module](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/simulatable.rs)
[^cfg]: [Buffer delivery semantics](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/buffer/cfg.rs)
