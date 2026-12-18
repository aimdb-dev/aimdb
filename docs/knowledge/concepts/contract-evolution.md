---
type: Concept
title: "Contract evolution and migration"
description: "How AimDB lets old and new nodes run side by side: versioned contracts, migration chains, envelopes and the aimdb.lock shape check."
tags: [contracts, migration, versioning]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: design-062
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/design/062-value-envelope.md
    title: "Design 062: Value envelope"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Fleets never update at once, so AimDB lets old and new nodes run side
by side. A hub upgrades v1 payloads to v2 on arrival and can downgrade for
older peers.[^root-readme] A migration is written once as a `MigrationStep`
with `up` and `down`, and `migration_chain!` links the steps. The compiler
checks that the steps form a chain.[^root-readme]

# How the receiver learns the version

Decide this before choosing a decoder.[^guide]

| Receiver knows | Strategy |
| --- | --- |
| The carrier supports an inline contract envelope | Versioned links with the oldest accepted version |
| A bare sender always uses one known version | `with_contract::<Old>()` |
| The application sends a version beside the payload | Validate it and call `migrate_from` |
| Only the payload, with disjoint shapes | Decode strictly and pick the conversion |

Bare payloads are the default. Inline envelopes are opt-in on both
peers and are tested on both MQTT backends.[^guide] The envelope carries
name, version and shape, and removes the version field from the payload,
so migration works with every codec.[^design-062]

# The lock file

`catalog!` lists a crate's contracts and generates a test against
`aimdb.lock`. A new contract or version fails until accepted with
`AIMDB_UPDATE_LOCK=1 cargo test`. A changed shape under an existing
`NAME@VERSION` always fails.[^guide] Every firmware and hub CI build must
run this test.[^guide]

# Caveats

- The shape check cannot see `skip_serializing_if`, and it merges two types
  that share a serde name.[^guide]
- Two crates that define the same `NAME` are not detected; prefix
  contract names per crate.[^guide]

The step-by-step procedure is in [evolve a contract](../playbooks/evolve-a-contract.md).

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^design-062]: [Design 062: Value envelope](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/062-value-envelope.md)
