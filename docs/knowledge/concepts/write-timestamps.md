---
type: Concept
title: "Write timestamps"
description: "Every record write is stamped from the instance's monotonic clock; reads return Stamped<T> with .value and .stamp()."
tags: [core, time, observability]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Since 3.0, every write is stamped and every read returns the stamp with
the value.[^v3] Readers yield `Stamped<T>`: the value is `.value`, and the
write time is `.stamp()`. `db.latest()`, `aimdb-sync`'s `get` family and a
join's trigger carry it too.[^guide]

- **Meaning.** The time the value was written into this instance. A source
  value is stamped when produced, a transform output when computed, and an
  inbound value when ingested. It is not wall-clock or measurement
  time.[^guide]
- **Scope.** Nanoseconds since the instance started. Stamps compare only
  within one instance lifetime.[^guide]
- **Wall clock.** `ctx.time().unix_time()`, separate from the stamp clock.[^v3]
- **Remote.** AimX 4.0 carries the stamp as `ts` on every value.[^guide]

Keep measurement time in the record's own data.[^guide] Design rationale:
[design 058](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/058-write-timestamps.md).

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
