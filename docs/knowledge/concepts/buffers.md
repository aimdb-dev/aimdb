---
type: Concept
title: "Buffers: SpmcRing, SingleLatest and Mailbox"
description: "The three AimDB buffer types and what each lets a slow reader miss; the buffer decides how data moves."
tags: [core, buffers]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: core-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md
    title: "aimdb-core README"
  - id: examples
    resource: https://github.com/aimdb-dev/aimdb/blob/main/examples/README.md
    title: "AimDB example index"
  - id: cfg
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/buffer/cfg.rs
    title: "aimdb-core BufferCfg"
  - id: baselines
    resource: https://github.com/aimdb-dev/aimdb/tree/main/aimdb-bench/data/baselines
    title: "aimdb-bench committed baselines"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Every record has a buffer, and the buffer decides how data moves.
Buffer operations allocate nothing per message in the committed Tokio
and Embassy baselines.[^baselines] Choose a buffer by what a slow reader may
miss.[^guide]

| Buffer | Use for | Behaviour |
| --- | --- | --- |
| `SpmcRing { capacity }` | Streams, and commands or events that must all arrive | Bounded backlog for many readers; on overflow the oldest is dropped and the lagging reader is told |
| `SingleLatest` | State and configuration | Keeps only the newest value; intermediate updates collapse |
| `Mailbox` | Latest-wins work for one of several workers | One slot; each value is taken by exactly one reader; an untaken value is replaced silently |

The table follows the core README and `BufferCfg` docs.[^core-readme][^cfg]
Commands that must all arrive belong on an SPMC ring, not a Mailbox.[^cfg]

- A reader that subscribes to a `SingleLatest` after a value exists sees
  that value once, then waits for new ones.[^cfg]
- With several Mailbox readers, consumption is competitive: a Mailbox
  does not fan out.[^cfg]
- The Tokio backend rounds an `SpmcRing` capacity up to the next power
  of two. Metrics report the configured capacity.[^cfg]

A shared conformance suite runs every buffer on Tokio, Embassy and
WASM.[^root-readme] Records hold [stamped values](write-timestamps.md).

# Examples

Runnable examples: `hello-single-latest-async`, `hello-spmc-ring-async` and
`hello-mailbox-async`.[^examples]

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^core-readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^examples]: [AimDB example index](https://github.com/aimdb-dev/aimdb/blob/main/examples/README.md)
[^cfg]: [aimdb-core BufferCfg](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/buffer/cfg.rs)
[^baselines]: [aimdb-bench committed baselines](https://github.com/aimdb-dev/aimdb/tree/main/aimdb-bench/data/baselines)
