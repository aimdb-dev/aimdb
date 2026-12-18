---
type: Playbook
title: "Build an AimDB application"
description: "Steps for designing, wiring and verifying an AimDB application or example, for people and coding agents."
tags: [application, agents, checklist]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: agents
    resource: https://github.com/aimdb-dev/aimdb/blob/main/AGENTS.md
    title: "AimDB AGENTS.md"
  - id: checklist
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md
    title: "AimDB application checklist"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Use this when you start or review an application. It condenses the
repository's agent instructions, usage guide and checklist.[^agents]

# Steps

1. **Read the guide and pick an example.** Read the usage guide, and pick
   the closest working example from the example index. Check APIs and Cargo
   features against the revision you build.[^agents]
2. **Trace the data path.** Follow one reading from its source to its
   consumers. Name each record, its writer, its readers and the owning
   process.[^guide]
3. **Declare keys and contracts.** Use `Key<T>` for contracts and `Name<T>`
   for local data, and declare each once. Share contracts and conversions
   across peers.[^guide] See [records and keys](../concepts/records-and-keys.md)
   and [data contracts](../concepts/data-contracts.md).
4. **Choose buffers.** Use `SingleLatest` for current state and `SpmcRing`
   for bounded history, and decide how lag and lost events are
   handled.[^guide] See [buffers](../concepts/buffers.md).
5. **Wire stages and links.** Use `.source()` or `.simulate()`, `.tap()`,
   `.transform()`, and `.link_from()` or `.link_to()`. Keep the builder
   readable, and prefer standard connectors over custom
   infrastructure.[^agents]
6. **Select simulation or hardware at compile time.** Keep simulation
   dependencies out of the hardware build.[^agents]
7. **Run it.** Use `builder.run().await`, or `build()` when you also need the
   handle.[^guide]
8. **Verify.** Run the example. Confirm keys, versions and permissions
   through introspection, check that a write to a read-only record is
   denied, and prove delivery with a changed value or matching sample IDs.
   A successful connection only proves reachability.[^checklist]
9. **Report.** Record the commands, results and any untested platforms or
   hardware.[^checklist]

# For external projects

Copy the checklist's `AGENTS.md` snippet into the project, pinned to the
AimDB revision it depends on.[^checklist]

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^agents]: [AimDB AGENTS.md](https://github.com/aimdb-dev/aimdb/blob/main/AGENTS.md)
[^checklist]: [AimDB application checklist](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md)
