---
type: Rust Crate
title: "aimdb-zenoh-connector"
description: "Zenoh connector with an rmw_zenoh-compatible ROS 2 profile: zenoh:// and ros2:// links."
resource: https://crates.io/crates/aimdb-zenoh-connector
tags: [connector, zenoh, ros2, std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-zenoh-connector/Cargo.toml
    title: "aimdb-zenoh-connector Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-zenoh-connector/README.md
    title: "aimdb-zenoh-connector README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-zenoh-connector
    title: "aimdb-zenoh-connector on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.1.0"
---

`aimdb-zenoh-connector` serves `zenoh://` links for plain Zenoh, and
`ros2://` links that make records ROS 2 topics. The AimDB side needs no
ROS installation, only a Zenoh router such as `rmw_zenohd`.[^readme]
ROS messages derive `RosMessage` and travel as CDR via
[aimdb-cdr](aimdb-cdr.md).[^v3] Each `ros2://` link advertises
`KEEP_LAST` 10, `RELIABLE`, `VOLATILE`, which `Ros2LinkExt` can override.[^readme]

# Features

`std` is the `zenoh` backend. `transport-tls`, `transport-quic`,
`transport-ws` and `auth-usrpwd` add Zenoh options. `embedded` is
reserved for a future `zenoh-nostd` backend.[^readme]

# Caveats

- The `std` backend needs Tokio's multi-thread scheduler; `build()` fails
  on the current-thread scheduler.[^readme]
- It is `std` only for now.[^guide]
- See [AimDB and ROS 2](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-and-ros2.md)
  for type mapping and the gateway pattern.

# Version

Workspace manifest version: 0.1.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.1.0.[^crates-io]

[^manifest]: [aimdb-zenoh-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-zenoh-connector/Cargo.toml)
[^readme]: [aimdb-zenoh-connector README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-zenoh-connector/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-zenoh-connector on crates.io](https://crates.io/crates/aimdb-zenoh-connector)
