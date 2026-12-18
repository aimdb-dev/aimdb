# Playbooks

Step-by-step procedures for common AimDB tasks.

* [Build an AimDB application](build-an-application.md) - Steps for designing, wiring and verifying an AimDB application or example, for people and coding agents.
* [Set up AimDB on Embassy](embassy-setup.md) - Dependencies, required [patch.crates-io] entries and the embassy-time timer queue for AimDB firmware.
* [Evolve a contract without a flag day](evolve-a-contract.md) - Steps for adding a new contract version, migrating old senders and verifying a rolling upgrade.
* [Pin AimDB versions](version-pinning.md) - How to pin AimDB crates, which versions match this revision, and when the [patch.crates-io] entries can go.
* [Write a connector](write-a-connector.md) - How a connector plugs into aimdb-core since 3.0: ConnectorBuilder, InboundDispatch, OutboundRoutes and one transport task.
