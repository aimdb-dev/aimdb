---
type: Rust Crate
title: "aimdb-knx-connector"
description: "KNX/IP tunnelling connector for building automation, runtime-neutral across Tokio and Embassy."
resource: https://crates.io/crates/aimdb-knx-connector
tags: [connector, knx, building-automation]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-knx-connector/Cargo.toml
    title: "aimdb-knx-connector Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-knx-connector/README.md
    title: "aimdb-knx-connector README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-knx-connector
    title: "aimdb-knx-connector on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.6.0"
---

`aimdb-knx-connector` speaks KNXnet/IP tunnelling over UDP port 3671,
turning group telegrams into typed records in both directions.[^readme]
It names no runtime: the caller passes an adapter's UDP binder and
clock.[^readme] Addresses use three-level notation, for example
`knx://192.168.1.19:3671/1/0/7`, and inbound patterns such as
`knx://1/{middle}/{sub}` follow groups.[^readme]

KNX payloads are not contract wire formats, so links use the raw
`link_from(..).with_deserializer(..)` builder.[^guide] Since 3.0,
`KnxConnector::new(binder, delay, url)` no longer takes a static
channels argument.[^v3]

# Caveats

It needs the patched `knx-pico` fork; see
[Embassy setup](../playbooks/embassy-setup.md).[^guide]

# Version

Workspace manifest version: 0.6.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.6.0.[^crates-io]

[^manifest]: [aimdb-knx-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-knx-connector/Cargo.toml)
[^readme]: [aimdb-knx-connector README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-knx-connector/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-knx-connector on crates.io](https://crates.io/crates/aimdb-knx-connector)
