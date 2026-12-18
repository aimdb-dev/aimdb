# Crates

One concept per crate in the workspace, with its version at this revision, features and caveats.

## Core

* [aimdb-core](aimdb-core.md) - The AimDB engine: typed records, buffers, the builder, transforms, connectors' SPI and AimX remote access, on std and no_std.
* [aimdb-derive](aimdb-derive.md) - Proc macros for AimDB: #[derive(RecordKey)], the Linkable, Shareable and RosMessage derives, and migration_chain!.
* [aimdb-data-contracts](aimdb-data-contracts.md) - Data-contract traits (SchemaType, Streamable, Linkable, Simulatable, Observable, MigrationStep/MigrationChain, Settable, Shareable), Key<T>, codecs, admission and the aimdb.lock check.

## Runtime adapters

* [aimdb-tokio-adapter](aimdb-tokio-adapter.md) - Tokio runtime adapter for AimDB on std platforms: Linux, macOS, Windows, servers and containers.
* [aimdb-embassy-adapter](aimdb-embassy-adapter.md) - Embassy runtime adapter for AimDB on no_std microcontrollers such as Cortex-M.
* [aimdb-wasm-adapter](aimdb-wasm-adapter.md) - WebAssembly runtime adapter that runs the full AimDB engine in a browser, with a JS/TS facade and a WebSocket bridge.

## Connectors

* [aimdb-mqtt-connector](aimdb-mqtt-connector.md) - MQTT connector for AimDB: rumqttc on std, mountain-mqtt on no_std, one MqttConnector type.
* [aimdb-knx-connector](aimdb-knx-connector.md) - KNX/IP tunnelling connector for building automation, runtime-neutral across Tokio and Embassy.
* [aimdb-zenoh-connector](aimdb-zenoh-connector.md) - Zenoh connector with an rmw_zenoh-compatible ROS 2 profile: zenoh:// and ros2:// links.
* [aimdb-websocket-connector](aimdb-websocket-connector.md) - WebSocket connector: an Axum server for browser clients and a client for AimDB-to-AimDB sync, both speaking AimX.
* [aimdb-tcp-connector](aimdb-tcp-connector.md) - Length-prefixed TCP transport for AimX: record mirroring and remote access on Tokio and Embassy.
* [aimdb-uds-connector](aimdb-uds-connector.md) - Unix-domain-socket transport for AimX: local record mirroring and remote access.
* [aimdb-serial-connector](aimdb-serial-connector.md) - COBS-framed serial/UART transport for AimX: record mirroring and remote access on Tokio and Embassy.

## APIs, persistence and support

* [aimdb-sync](aimdb-sync.md) - Synchronous, blocking wrapper over AimDB for FFI, legacy code and scripts without an async executor.
* [aimdb-persistence](aimdb-persistence.md) - Optional persistence layer: a backend trait plus builder, record and query extensions for record history.
* [aimdb-persistence-sqlite](aimdb-persistence-sqlite.md) - SQLite backend for aimdb-persistence, using WAL mode and a dedicated writer thread; Tokio only.
* [aimdb-cdr](aimdb-cdr.md) - no_std serde encoding for OMG CDR (XCDR1), the ROS 2 wire format.
* [aimdb-build-info](aimdb-build-info.md) - Embeds a fixed-layout build identity section in a binary, readable over AimX, from a file, or from flash.

## Remote access and tools

* [aimdb-client](aimdb-client.md) - Internal Rust client for the AimX remote access protocol, used by the aimdb CLI and MCP server.
* [aimdb-cli](aimdb-cli.md) - The aimdb command-line tool: discover instances, inspect and watch records, run projects, and serve MCP.
* [aimdb-mcp](aimdb-mcp.md) - Model Context Protocol server that lets LLM agents introspect, watch and debug running AimDB instances.

## Internal

* [aimdb-bench](aimdb-bench.md) - Internal benchmark crate: allocations per message, latency and throughput on Tokio and Embassy. Not published.
