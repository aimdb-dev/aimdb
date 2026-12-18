---
type: Playbook
title: "Evolve a contract without a flag day"
description: "Steps for adding a new contract version, migrating old senders and verifying a rolling upgrade."
tags: [contracts, migration, rollout]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Use this when a deployed contract has to change shape. Background is in
[contract evolution](../concepts/contract-evolution.md).

# Steps

1. **Add a new version; do not edit the old one.** Removing or changing a
   field changes the wire shape. For a locked contract, add a `VERSION` and
   a migration step, and keep historical layouts unchanged.[^guide]
2. **Write the step.** Implement `MigrationStep` with `up` and `down`, and
   list it in `migration_chain!`.[^root-readme]
3. **Update the lock.** Run `AIMDB_UPDATE_LOCK=1 cargo test` in the contracts
   crate, then commit `aimdb.lock`.[^guide]
4. **Decide how the hub learns the version.** Use an inline envelope with
   `accepts_from`, a static `with_contract::<Old>()` binding for bare
   senders, an explicit version passed to `migrate_from`, or strict
   decoding of disjoint shapes.[^guide]
5. **Test both directions.** Round-trip tests cover upgrade and downgrade
   across chains.[^root-readme]
6. **Verify the rollout.** Establish a `watch_instance` baseline, restart one
   peer with the new version, and match fresh sample IDs and units on
   both sides. Without overlapping IDs, delivery is unverified.[^guide]

# Examples

The rolling-upgrade fixture runs separately locked firmware and hub
contracts through both MQTT backends.[^guide]

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
