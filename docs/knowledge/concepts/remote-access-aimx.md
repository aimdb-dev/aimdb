---
type: Concept
title: "Remote access with AimX"
description: "AimX is AimDB's remote access protocol (v4.0): NDJSON frames over UDS, TCP, serial and WebSocket, used by the CLI, MCP and browsers."
tags: [remote-access, aimx, protocol, security]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: client-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/README.md
    title: "aimdb-client README"
  - id: design-047
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/design/047-retire-ws-protocol-converge-on-aimx.md
    title: "Design 047: every transport speaks AimX"
  - id: serial
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/src/lib.rs
    title: "aimdb-serial-connector crate docs"
  - id: tcp
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/src/lib.rs
    title: "aimdb-tcp-connector crate docs"
  - id: registrar
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs
    title: "aimdb-core registrar API docs"
  - id: config
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/remote/config.rs
    title: "aimdb-core remote config"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

AimX lets tools reach every record through one server per instance.
The [CLI](../crates/aimdb-cli.md) and [MCP server](../crates/aimdb-mcp.md)
use it.[^root-readme] Its wire is NDJSON tagged frames over the core session
engine. The protocol version is 4.0, and compatibility is by major
version.[^client-readme]

Every transport speaks AimX: UDS and WebSocket carry the NDJSON frames,
TCP adds a length prefix, and serial adds COBS framing.[^design-047][^tcp][^serial] Operations include list,
get, set, drain, subscribe, graph introspection, query and instance
info.[^client-readme]

# Enabling it

`.with_remote_access()` on a record installs its JSON codec for AimX
`record.get`, `set` and `subscribe`.[^registrar] The server's
`SecurityPolicy` is `ReadOnly` by default in `AimxConfig`. `ReadWrite` allows `record.set`
only for records in an explicit writable set.[^config]

# Caveats

AimX 4.0 requires `ts` on every value and refuses 3.x peers at `hello`.
Servers, clients, CLI, MCP and browser bridges must be upgraded
together.[^v3]

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^client-readme]: [aimdb-client README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-client/README.md)
[^design-047]: [Design 047: every transport speaks AimX](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/047-retire-ws-protocol-converge-on-aimx.md)
[^serial]: [aimdb-serial-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-serial-connector/src/lib.rs)
[^tcp]: [aimdb-tcp-connector crate docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-tcp-connector/src/lib.rs)
[^registrar]: [aimdb-core registrar API docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs)
[^config]: [aimdb-core remote config](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/remote/config.rs)
