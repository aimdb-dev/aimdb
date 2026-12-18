---
type: Rust Crate
title: "aimdb-cli"
description: "The aimdb command-line tool: discover instances, inspect and watch records, run projects, and serve MCP."
resource: https://crates.io/crates/aimdb-cli
tags: [tool, cli, aimx]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/Cargo.toml
    title: "aimdb-cli Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/README.md
    title: "aimdb CLI README"
  - id: error
    resource: https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/src/error.rs
    title: "aimdb CLI error and exit-code source"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-cli
    title: "aimdb-cli on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.8.0"
---

The `aimdb` CLI is a thin client over [AimX](../concepts/remote-access-aimx.md)
for discovering instances, listing and reading records, watching records,
reachability and schema changes, and setting writable records.[^readme]
`aimdb run` launches a local Cargo project or a Git repository, and
`aimdb mcp` runs the [MCP server](aimdb-mcp.md).[^root-readme]

Install a prebuilt binary with `curl -fsSL https://aimdb.dev/install | sh`
on Linux (x86_64, arm64, armv7) and macOS, or build with
`cargo build --release -p aimdb-cli`.[^readme]

# Caveats

Since 3.0, exit codes are per failure class: 1 refused, 2 usage,
3 environment or retryable, 4 watch timeout.[^v3] A connection failure,
a protocol mismatch or a request timeout exits with 3.[^error]

# Version

Workspace manifest version: 0.8.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.8.0.[^crates-io]

[^manifest]: [aimdb-cli Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/Cargo.toml)
[^readme]: [aimdb CLI README](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/README.md)
[^error]: [aimdb CLI error and exit-code source](https://github.com/aimdb-dev/aimdb/blob/main/tools/aimdb-cli/src/error.rs)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-cli on crates.io](https://crates.io/crates/aimdb-cli)
