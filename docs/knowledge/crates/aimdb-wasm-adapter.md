---
type: Rust Crate
title: "aimdb-wasm-adapter"
description: "WebAssembly runtime adapter that runs the full AimDB engine in a browser, with a JS/TS facade and a WebSocket bridge."
resource: https://crates.io/crates/aimdb-wasm-adapter
tags: [runtime, wasm, browser]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/Cargo.toml
    title: "aimdb-wasm-adapter Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/README.md
    title: "aimdb-wasm-adapter README"
  - id: bindings
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/src/bindings.rs
    title: "aimdb-wasm-adapter JS bindings"
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-wasm-adapter
    title: "aimdb-wasm-adapter on crates.io"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
x-aimdb-crate-version: "0.4.0"
---

`aimdb-wasm-adapter` runs records, buffers, producers, consumers and
contract enforcement inside a browser or any `wasm32-unknown-unknown`
host, so the TypeScript side needs no separate validation layer.[^readme]
Buffers sit on `Rc<RefCell<…>>` and tasks spawn with `spawn_local`.[^readme]

Its `WasmDb` facade offers `configureRecord`, `get`, `set`, `subscribe`,
`knownSchemas` and the static `WasmDb.discover(url)`. `connectBridge`
returns a `WsBridge` to a remote server over
[AimX](../concepts/remote-access-aimx.md).[^bindings] The npm
package is `@aimdb/aimdb-wasm-adapter`.[^root-readme]

# Caveats

- Calls dispatch through a `SchemaRegistry` keyed by schema name; register
  the newest type per name.[^readme]
- There is no React entry point; build hooks over `WasmDb` and `WsBridge` in
  the application.[^readme]
- Since AimX 4.0, bridges connect with `?v=4.0`, and `get` and `subscribe`
  yield `{ value, ts }` with `ts` as a `BigInt`.[^v3]

# Version

Workspace manifest version: 0.4.0.[^manifest] Latest on crates.io as of 2026-12-18: 0.4.0.[^crates-io]

[^manifest]: [aimdb-wasm-adapter Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/Cargo.toml)
[^readme]: [aimdb-wasm-adapter README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/README.md)
[^bindings]: [aimdb-wasm-adapter JS bindings](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-wasm-adapter/src/bindings.rs)
[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-wasm-adapter on crates.io](https://crates.io/crates/aimdb-wasm-adapter)
