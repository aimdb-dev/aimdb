---
type: Rust Crate
title: "aimdb-client"
description: "Internal Rust client for the AimX remote access protocol, used by the aimdb CLI and MCP server."
resource: https://crates.io/crates/aimdb-client
tags: [remote-access, aimx, client]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/Cargo.toml
    title: "aimdb-client Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/README.md
    title: "aimdb-client README"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-client
    title: "aimdb-client on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.8.0"
---

`aimdb-client` implements the client side of
[AimX](../concepts/remote-access-aimx.md). It connects over a transport
chosen by endpoint URL: `unix://` or `uds://` (or a bare path),
`serial://DEVICE?baud=N`, and `tcp://HOST:PORT` behind `transport-tcp`.[^readme]
It is an internal library used by [aimdb-cli](aimdb-cli.md) and
[aimdb-mcp](aimdb-mcp.md); application developers are pointed to those
tools instead.[^readme]

Operations cover discovery, list, get, set, drain, subscribe, graph
introspection, query and instance identity. It declares protocol
version 4.0 at `hello`, and a 3.x peer is refused.[^readme]

# Features

`transport-uds` is the default; `transport-serial` and `transport-tcp`
add the other dialers.[^manifest]

# Version

Workspace manifest version: 0.8.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.8.0.[^crates-io]

[^manifest]: [aimdb-client Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/Cargo.toml)
[^readme]: [aimdb-client README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/README.md)
[^crates-io]: [aimdb-client on crates.io](https://crates.io/crates/aimdb-client)
