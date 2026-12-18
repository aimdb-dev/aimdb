---
type: Rust Crate
title: "aimdb-mcp"
description: "Model Context Protocol server that lets LLM agents introspect, watch and debug running AimDB instances."
resource: https://crates.io/crates/aimdb-mcp
tags: [tool, mcp, agents]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/Cargo.toml
    title: "aimdb-mcp Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/README.md
    title: "aimdb-mcp README"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: server
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/src/server.rs
    title: "aimdb-mcp server source"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-mcp
    title: "aimdb-mcp on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.11.0"
---

`aimdb-mcp` exposes running AimDB instances to LLM clients through MCP:
auto-discovery, record contracts, record operations and history, instance
and record watches, the dependency graph, and metrics.[^readme] The server
defines 16 tools. Three of them change a running instance:
`set_record`, `reset_stage_profiling` and `reset_buffer_metrics`.[^server]

The same server is built into the CLI as `aimdb mcp`, and
`aimdb mcp install --claude-code` writes a Claude Code configuration.[^root-readme]
It is read-only by default. The three write tools are advertised and
callable only with `--allow-writes`, and never in public mode.[^server]

# Caveats

crates.io lags the workspace for this crate (see Version below), so a
crates.io install can miss features on `main`.

# Version

Workspace manifest version: 0.11.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.10.0.[^crates-io]

[^manifest]: [aimdb-mcp Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/Cargo.toml)
[^readme]: [aimdb-mcp README](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/README.md)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^server]: [aimdb-mcp server source](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-mcp/src/server.rs)
[^crates-io]: [aimdb-mcp on crates.io](https://crates.io/crates/aimdb-mcp)
