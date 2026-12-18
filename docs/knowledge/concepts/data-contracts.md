---
type: Concept
title: "Data contracts"
description: "A data contract is a Rust type with a stable NAME@VERSION identity, shared by every node that exchanges it; traits add capabilities."
tags: [contracts, schema]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/lib.rs
    title: "aimdb-data-contracts crate docs"
  - id: checklist
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md
    title: "AimDB application checklist"
  - id: features
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml
    title: "Contract features"
generated: { by: "human:lxsaah", at: "2026-12-18T21:10:54Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

In AimDB the Rust type is the contract: there is no IDL and no schema
registry. One `no_std` crate holds the contracts and record keys, and every
station, hub and dashboard compiles against it.[^root-readme] Contracts
separate what data looks like from how it behaves at runtime.[^lib]

Applications built by different teams exchange contracts by their
identity `SchemaType::NAME@VERSION`. The rule a contracts crate enforces
is that the same `NAME@VERSION` always has the same wire shape.[^guide] See
[contract evolution](contract-evolution.md) for versions and the lock
file.

# Capability traits

| Trait | Use it to |
| --- | --- |
| `SchemaType` | Declare a stable schema name and version |
| `Linkable` | Give the contract a reusable wire encoding for links |
| `Simulatable` | Generate samples in a simulation build |
| `Observable` | Extract a signal for statistics with `.observe()` |
| `MigrationStep`, `MigrationChain` | Convert between adjacent versions |
| `Settable` | Build a reading from a primary value |
| `Shareable` | Read current state from another stage without being triggered |

The table follows the usage guide.[^guide] The traits live in
[aimdb-data-contracts](../crates/aimdb-data-contracts.md), where
`SchemaType` is always available. Enable the corresponding Cargo
features for the other capabilities.[^lib][^features]

# Caveats

- Remote write permission is a separate security policy from
  `Settable`.[^guide]
- Keep hostnames, credentials and hardware configuration out of payload
  types.[^checklist]

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^lib]: [aimdb-data-contracts crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/lib.rs)
[^checklist]: [AimDB application checklist](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md)
[^features]: [Contract features](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/Cargo.toml)
