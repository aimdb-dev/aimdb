---
type: Rust Crate
title: "aimdb-websocket-connector"
description: "WebSocket connector: an Axum server for browser clients and a client for AimDB-to-AimDB sync, both speaking AimX."
resource: https://crates.io/crates/aimdb-websocket-connector
tags: [connector, websocket, aimx, std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-websocket-connector/Cargo.toml
    title: "aimdb-websocket-connector Cargo.toml"
  - id: lib
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-websocket-connector/src/lib.rs
    title: "aimdb-websocket-connector crate docs"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-websocket-connector
    title: "aimdb-websocket-connector on crates.io"
generated: { by: "process:claude-code", at: "2026-12-22T20:50:41Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.5.1"
---

`aimdb-websocket-connector` has two modes. The default `server` accepts
WebSocket connections through Axum; `link_to("ws://topic")` pushes data to
browsers. `client` dials out with `tokio-tungstenite` for
`ws-client://host/topic` links between AimDB instances.[^lib] Both speak
[AimX](../concepts/remote-access-aimx.md), one frame per text message;
there is no separate WebSocket protocol.[^lib]

# Caveats

Since 3.0, read grants are record-key patterns resolved at the upgrade,
and `record.list` and `record.query` return only what the client may
read.[^v3]

The server refuses pages from other websites. List the page's address with
`with_allowed_origins` if it is served from elsewhere or through a reverse
proxy.[^lib]

# Version

Workspace manifest version: 0.5.1.[^manifest] Latest on crates.io as of 2026-12-29: 0.5.0.[^crates-io]

[^manifest]: [aimdb-websocket-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-websocket-connector/Cargo.toml)
[^lib]: [aimdb-websocket-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-websocket-connector/src/lib.rs)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-websocket-connector on crates.io](https://crates.io/crates/aimdb-websocket-connector)
