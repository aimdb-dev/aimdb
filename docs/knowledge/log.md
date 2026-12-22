# Directory Update Log

## 2026-12-22
* **Update**: Set the crate versions of the 4.0.0 release on every page in [crates](crates/), and updated [version pinning](playbooks/version-pinning.md) and [Embassy setup](playbooks/embassy-setup.md) to match. Not yet reviewed.
* **Update**: Removed the `[patch.crates-io]` instructions from [Embassy setup](playbooks/embassy-setup.md), [aimdb-embassy-adapter](crates/aimdb-embassy-adapter.md), [aimdb-mqtt-connector](crates/aimdb-mqtt-connector.md) and [aimdb-knx-connector](crates/aimdb-knx-connector.md) after the move to `embassy-sync` 0.9.0 (#386). Changed the patch step in [version pinning](playbooks/version-pinning.md) to match.
* **Verification**: human:lxsaah reviewed all five updated pages.

## 2026-12-18
* **Verification**: human:lxsaah reviewed and confirmed every page in [crates](crates/), [concepts](concepts/) and [playbooks](playbooks/), after correcting [connectors](concepts/connectors.md), [data contracts](concepts/data-contracts.md), [pipeline stages](concepts/pipeline-stages.md), [runtime adapters](concepts/runtime-adapters.md) and [version pinning](playbooks/version-pinning.md).
* **Update**: Checked every page against the source code at the same commit and corrected [aimdb-derive](crates/aimdb-derive.md), [aimdb-data-contracts](crates/aimdb-data-contracts.md), [aimdb-mcp](crates/aimdb-mcp.md), [aimdb-bench](crates/aimdb-bench.md), [buffers](concepts/buffers.md), [connectors](concepts/connectors.md) and [links](concepts/links.md); added code sources to others. Still generated content: no page is verified.
* **Initialization**: Created the bundle with [crates](crates/), [concepts](concepts/) and [playbooks](playbooks/), generated from the README, usage guide, agent checklist, crate READMEs and manifests, selected design docs and the v3.0.0 release notes at commit 3cc731c. No page is verified yet.
