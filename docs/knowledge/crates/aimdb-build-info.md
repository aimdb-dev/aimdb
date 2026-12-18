---
type: Rust Crate
title: "aimdb-build-info"
description: "Embeds a fixed-layout build identity section in a binary, readable over AimX, from a file, or from flash."
resource: https://crates.io/crates/aimdb-build-info
tags: [build-identity, embedded, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-build-info/Cargo.toml
    title: "aimdb-build-info Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-build-info/README.md
    title: "aimdb-build-info README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-build-info
    title: "aimdb-build-info on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.1.0"
---

`aimdb-build-info` writes a section that identifies a build: name,
version, git revision, dirty flag, profile, target and optional
application data. The payload is compact JSON of at most 4 KiB.[^readme]
AimDB serves it as `instance.info` over AimX, and tools can read it from a
binary or through a debug probe without a running server.[^readme] The
`build` feature adds the build-script helper. `section!()` places the
image once per binary.[^readme] `aimdb instance info` and MCP
`get_instance_info` show it.[^v3]

# Version

Workspace manifest version: 0.1.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.1.0.[^crates-io]

[^manifest]: [aimdb-build-info Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-build-info/Cargo.toml)
[^readme]: [aimdb-build-info README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-build-info/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-build-info on crates.io](https://crates.io/crates/aimdb-build-info)
