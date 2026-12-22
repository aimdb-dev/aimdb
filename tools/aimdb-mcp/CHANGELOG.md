# Changelog - aimdb-mcp

All notable changes to the `aimdb-mcp` MCP server will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0] - 2026-12-22

### Added

- **`query_record` tool (#580):** a record's or pattern's stored history (`record.query`), with `since` / `until` (`24h` or RFC 3339) and `limit` (the newest rows per record, default 50). Rows carry `topic`, `time` (RFC 3339 UTC), `ts_ms` and `value`. Offered by default, not in `--public` mode. An instance without `with_persistence` is reported as such; a TCP `internal` error or a timeout names the transport's frame limit as the likely cause.
- `watch_record` collects a bounded number of updates for one record, with optional snapshot filtering and partial results on timeout. An unknown key fails at once with `not_found`.
- `watch_instance` waits for reachability and declared schema changes in a local MCP session (#623).
- `list_records` exposes the current value’s write stamp as `latest_write_ns` and the most recent rejection in each inbound link’s stats (#584).

### Changed

- `transport-tcp` is a default feature (#637). `--public` mode still ignores or rejects endpoints supplied by a client.
- `get_record` reports `no_value` for a record with no current value, and `not_found` for an unknown name or a record without remote access (#596).
- `transport-serial` is a default feature (#583). `discover_instances` also lists USB serial ports, each with an endpoint, status (`running`, `not_probed`, `no_answer`, `unavailable` + reason), USB identity and saved targets; `probe_serial: true` probes them, reusing a session the server already holds. Socket entries gain `transport`, `endpoint` and `status`. `--public` lists sockets only. Endpoints accept `@NAME` saved targets. The pool keys a serial port by device and baud, so `?baud=115200` and its omission share one session.
- Version 0.11.0: the new `serve` and `install` modules are used by `aimdb-cli`, so it needs this version from crates.io; `make publish` now publishes `aimdb-mcp` before `aimdb-cli`.
- The serve loop moved into the library: `aimdb_mcp::serve::{McpArgs, run}`. `aimdb mcp` (in `aimdb-cli`) and this binary both call it, so the flags and behaviour are the same. `aimdb_mcp::install` writes the Claude Code MCP config (`.mcp.json`) (`aimdb mcp install`, #578). The manual client configurations in the README name both working forms: `aimdb-mcp` with `"args": []`, or `aimdb` with `"args": ["mcp"]`.

### Added

- `transport-tcp` feature: `tcp://HOST:PORT` endpoints, in `--connect`, `AIMDB_CONNECT` and the tools' `endpoint` argument. `aimdb-cli`'s `transport-tcp` turns it on for `aimdb mcp`.

### Fixed

- The MCP server now reports a failed write and stops if it cannot send a JSON-RPC error reply, just as it does for a success reply (#611).
- Argument errors from the record and graph tools name their prefix once: `Invalid parameters: missing field ...` instead of `Invalid parameters: Invalid parameters: ...` (#619).
- The MCP server sends only the response to an `initialize` request. The client sends `notifications/initialized` after receiving that response (#586).

- **A silent instance no longer hangs a tool (#474).** Each request on the
  persistent client times out after 5 s, releasing the client for the next
  call. The timeout reaches the agent as a tool error (`isError: true`, text
  naming the method) rather than a JSON-RPC error, so it can retry or report
  the instance as unresponsive. The session is kept: a timeout does not
  reconnect.

- **Every tool shares one session per endpoint (#451).** Tools opened a new
  connection per call, which over serial failed (the tty was already open) or
  sent a new `hello` that reset the board's session and discarded its drain
  cursor. All tools and the records resource now use the persistent client, one
  call at a time, and parallel first calls wait for a single connect.
- **`get_record` answers at once (#444).** It no longer retries `not_found` for
  up to 3 s, so an empty record or a misspelled name returns immediately
  instead of after 3 s. A ring returns `unsupported` (use `drain_record`), and
  `get_record` no longer shares `drain_record`'s cursor.
- **`get_record` and `drain_record` share one session per endpoint (#450).**
  `get_record` opened a second connection, which over serial failed (the tty
  was already open) or sent a new `hello` that reset the board's session and
  discarded its drain cursor. Both now use the persistent client, one call at a
  time. An error reply (`not_found`, `unsupported`, even `internal`) keeps the
  session; the client is replaced only once its engine has stopped.

### Removed (breaking)

- **The architecture agent (#411).** The 16 `state.toml` tools
  (`get_architecture`, `propose_*`, `resolve_proposal`, `remove_*`,
  `rename_record`, `validate_against_instance`, `save_memory`,
  `reset_session`), the `aimdb://architecture*` resources, the
  `architecture_agent`, `onboarding` and `breaking_change_review` prompts, and
  the `aimdb-codegen` dependency. The server is introspection only. `--allow-writes` and `--public` are unchanged. Write
  the wiring in Rust as the AimDB usage guide shows and inspect it with these
  tools.

- **`query_schema` (#420).** It inferred a JSON Schema from one live value,
  marking every field present as required and typing arrays from their first
  element, which clients could mistake for the record's contract. MCP clients
  that call it now get an `Unknown tool` error. Use `list_records`
  (`schema_type` / `schema_version`) for the declared contract and
  `get_record` for an observed value. 13 tools remain, 10 offered by default.

### Added

- **`list_records` returns `inbound_routes` (#494):** each inbound link's
  admission counters (`accepted`, `upgraded`, `too_new`, `shape_mismatch`,
  `malformed`, `decode_error`, ...), so an agent can see why values were
  rejected. Omitted for records without inbound links.

- **`list_records` returns `schema_type` and `schema_version` (#420)** for
  records configured with a data-contract schema; both are omitted otherwise.

## [0.10.0] - 2026-11-03

### Added

- **`get_instance_info` returns `aimdb_version`, `instance` and `build`
  (#331)**, absent against a 3.0 server; `discover_instances` returns `name`.

- **`graph_nodes` returns each record's `schema` (`{ name, version }`) and
  `outbound_links` (#332).** Passed through from the server; the tool
  description lists them.

### Changed (breaking)

- **Write timestamps (#326).** `get_record` returns `{value, ts}` and every
  `drain_record` value is `{value, ts}` (nanoseconds since instance start).

- **Tools that change a running instance are opt-in: `--allow-writes` (Issue #335).** Without flags, `aimdb-mcp` no longer offers `set_record`, `reset_stage_profiling` or `reset_buffer_metrics`, so an agent connected for introspection cannot write to a live system on its own initiative. `--allow-writes` adds them back. The tool list reflects the mode, and a call to a write tool that is not offered is refused with `MethodNotFound` naming the flag. `--public` is unchanged and wins over `--allow-writes`. All read-only tools, including `drain_record`, and the architecture-agent tools stay available by default. Configurations that rely on the write tools must add `--allow-writes`.

## [0.9.0] - 2026-09-18

### Changed (breaking)

- **Tools take an `endpoint` (a `scheme://` URL), not a `socket_path` (Issue #123).** Every tool's `socket_path` parameter is renamed `endpoint` and now accepts any endpoint URL — `unix://PATH`, `serial://DEVICE?baud=N` (with the `transport-serial` feature), or a bare path (the `unix://` shorthand). The startup `--socket <PATH>` flag is now `--connect <ENDPOINT>`, and the `AIMDB_SOCKET` env var is now `AIMDB_CONNECT` (resolution order: explicit `endpoint` → `--connect` → `AIMDB_CONNECT`). The connection pool is keyed by endpoint URL, and public-mode SSRF stripping now strips `endpoint`. `get_instance_info`'s result field `socket_path` is renamed `endpoint`; `discover_instances` (Unix-socket discovery) keeps `socket_path`. New `transport-serial` feature (off by default; pulls libudev) adds the serial transport to the resolver.

### Changed

- **`list_records`, the `records` resource, and `query_schema` no longer emit `created_at` / `last_update` (Issue #120).** `aimdb-core` dropped per-record timestamp tracking from `RecordMetadata` (it kept no wall-clock state for the `no_std` AimX server), so the AimX `record.list` payload — and these MCP outputs derived from it — no longer carry those two fields. The `RecordInfo` struct drops them too. Every other record-metadata field is unchanged.
- **Migrated to the engine-based `aimdb-client::AimxConnection` (Issue #39).** The connection pool and every tool now use `AimxConnection` instead of the retired `AimxClient`, speaking the reshaped **AimX-v2** protocol. Internal-only; no tool surface or behavior change (drain clients are still pooled per socket behind an `Arc<Mutex<AimxConnection>>`).

## [0.8.0] - 2026-05-22

### Added

- **Stage profiling tools** (Issue #58): Two new MCP tools surfaced from the `aimdb-core` `profiling` feature (enabled here on the `aimdb-core` dependency so the server always understands the `stage_profiling` metadata field).
  - `get_stage_profiling` — per-stage wall-clock timing for `.source()` / `.tap()` / `.link()` callbacks of records matching a `record_key` substring. Returns per-stage `call_count` / `avg_time_ns` / `min_time_ns` / `max_time_ns` plus a `bottleneck` pointing at the stage with the highest average, with a human-readable `recommendation` string. Unnamed stages appear as `source[0]`, `tap[0]`, etc.; names set via `.with_name("...")` on the registrar surface as the `name` field.
  - `reset_stage_profiling` — clears profiling counters for every record on the target instance. Issues the `profiling.reset` AimX request via `aimdb-client`; requires write permission. Falls back to a friendly `{ "reset": false, "message": ... }` response when the target was built without the `profiling` feature.
- **Public mode** (`--public` flag): Restricts the server to read-only tools (`discover_instances`, `list_records`, `get_record`) for safe internet-facing deployments. Suppresses resources and prompts capabilities. Strips client-supplied `socket_path` arguments to prevent SSRF.
- **Default socket flag** (`--socket <PATH>`): Sets a default socket path at startup, removing the need for clients to pass `socket_path` on every call. Resolution order: explicit arg → `--socket` → `AIMDB_SOCKET` env var.
- **CLI argument parsing**: Added `clap` dependency for structured CLI flags.
- **Comprehensive tests**: Public mode tool filtering, tool rejection, socket stripping, and capability suppression.

## [0.7.0] - 2026-03-24

### Changed

- **Optional `socket_path`**: All tools now accept `socket_path` as optional, falling back to `AIMDB_SOCKET` environment variable when omitted. Reduces repetition when working with a single instance.

## [0.6.1] - 2026-03-21

### Fixed

- **list_records Tool**: Added missing `record_key` field to `RecordInfo` response, making it easier to identify which key to use when calling `get_record` or `set_record`

## [0.6.0] - 2026-03-11

### Added

- **Architecture Agent**: Full design-time architecture agent with session state machine (`Idle → Gathering → Proposing → Resolve`)
  - `ArchitectureState` management with file-locking and `.aimdb/state.toml` persistence
  - Conflict detection and resolution module
- **Architecture MCP Tools** (16+ new tools):
  - `propose_add_record` — Add a record to the architecture proposal
  - `propose_add_connector` — Add a connector to the proposal
  - `propose_modify_buffer` — Modify buffer configuration
  - `propose_modify_fields` — Modify record fields
  - `propose_modify_key_variants` — Modify record key variants
  - `remove_record` — Remove a record from architecture
  - `rename_record` — Rename a record
  - `reset_session` — Reset the architecture session
  - `resolve_proposal` — Accept or reject a proposal, triggering codegen
  - `save_memory` — Persist architecture decisions
  - `validate_against_instance` — Validate architecture against a running AimDB instance
  - `get_architecture` — Get current architecture state
  - `get_buffer_metrics` — Get buffer performance metrics
- **Architecture MCP Resources**: Mermaid diagram and validation results as MCP resources
- **Architecture Prompts**: Updated prompts module with architecture agent guidance
- `CONVENTIONS.md` asset for architecture agent prompt context
- New dependencies on `aimdb-codegen` and `toml`

## [0.5.0] - 2026-02-21

### Added

- **Graph Introspection Tools**: Three new MCP tools for dependency graph exploration
  - `graph_nodes`: Get all graph nodes with origin, buffer type, tap count, outbound status
  - `graph_edges`: Get all directed edges showing data flow between records
  - `graph_topo_order`: Get record keys in topological (spawn/initialization) order
- **Record Drain Tool**: `drain_record` tool for batch history access
  - Drains accumulated values since last call (destructive read)
  - Supports optional `limit` parameter
  - Cold-start semantics: first drain creates reader and returns empty
  - Uses persistent drain client for value accumulation between calls

### Removed

- **Subscription System**: Removed complex real-time subscription infrastructure in favor of simpler drain-based polling
  - Removed `subscribe_record`, `unsubscribe_record`, `list_subscriptions`, `get_notification_directory` tools
  - Removed `SubscriptionManager` and `NotificationFileWriter` modules
  - Removed subscription-related prompts
  - Simplified architecture: LLMs use `drain_record` for batch analysis instead of streaming subscriptions

### Changed

- **Simplified Architecture**: MCP server now focused on introspection and batch analysis
- **Connection Pool**: Added persistent drain client management for proper cold-start semantics

## [0.4.0] - 2025-12-25

### Changed

- **Dependency Update**: Updated `aimdb-client` and `aimdb-core` dependencies to 0.4.0

## [0.3.0] - 2025-12-15

### Changed

- **RecordMetadata Updates**: MCP server now exposes `record_id` and `record_key` fields in all record metadata responses
- Tools and resources updated to display RecordId and RecordKey for improved record identification
- Schema inference and introspection tools benefit from key-based identification

## [0.2.0] - 2025-11-20

### Changed

- **Internal: Field Rename**: Updated internal usage of `RecordMetadata` to use `outbound_connector_count` field (renamed from `connector_count`) in tools and resources
- Updated record listing, schema inference, and metadata display to reflect new field name

## [0.1.0] - 2025-11-06

### Added

- Initial release of Model Context Protocol (MCP) server for AimDB
- LLM-powered introspection and debugging capabilities
- Discover running AimDB instances via socket scanning
- Query record values and metadata
- Subscribe to live record updates with configurable sample limits
- Set writable record values
- JSON Schema inference from record values
- Notification persistence to JSONL files for subscription data
- Instance information retrieval (version, protocol, permissions)
- Subscription management (list active subscriptions, unsubscribe)
- Get notification directory for saved subscription data

### Features

- **Tools**: 10 MCP tools for database introspection
- **Prompts**: Helper prompts for subscription workflows
- **Resources**: Dynamic resource generation for records
- **Persistence**: Automatic JSONL file creation for subscriptions

---

[Unreleased]: https://github.com/aimdb-dev/aimdb/compare/v4.0.0...HEAD
[0.11.0]: https://github.com/aimdb-dev/aimdb/compare/v3.0.0...v4.0.0
[0.10.0]: https://github.com/aimdb-dev/aimdb/compare/v2.0.0...v3.0.0
[0.9.0]: https://github.com/aimdb-dev/aimdb/compare/v1.1.0...v2.0.0
[0.8.0]: https://github.com/aimdb-dev/aimdb/compare/aimdb-mcp-v0.7.0...aimdb-mcp-v0.8.0
[0.7.0]: https://github.com/aimdb-dev/aimdb/compare/aimdb-mcp-v0.6.1...aimdb-mcp-v0.7.0
[0.6.1]: https://github.com/aimdb-dev/aimdb/compare/aimdb-mcp-v0.6.0...aimdb-mcp-v0.6.1
[0.6.0]: https://github.com/aimdb-dev/aimdb/compare/aimdb-mcp-v0.5.0...aimdb-mcp-v0.6.0
[0.5.0]: https://github.com/aimdb-dev/aimdb/compare/aimdb-mcp-v0.4.0...aimdb-mcp-v0.5.0
[0.4.0]: https://github.com/aimdb-dev/aimdb/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/aimdb-dev/aimdb/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/aimdb-dev/aimdb/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/aimdb-dev/aimdb/releases/tag/v0.1.0
