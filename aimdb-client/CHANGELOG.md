# Changelog - aimdb-client

All notable changes to the `aimdb-client` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.0] - 2026-12-22

### Added

- **`history` (#580):** `AimxConnection::history(&HistoryQuery)` returns typed `QueryRecord` rows from `record.query`; a server without `with_persistence` fails with `not_found` and the message `history::NOT_ENABLED`; an `internal` error carries `history::TOO_LARGE_HINT`. A limit above `i64::MAX` is sent as `i64::MAX`. `HistoryQuery::from_args` parses `24h`-style durations and RFC 3339 (`history::parse_time`) and applies `history::DEFAULT_LIMIT` (50). `QueryRecord` is re-exported. New dependency: `chrono` (no default features).
- `AimxConnection::watch_record` releases the server subscription when a watch ends on a shared connection.
- `watch_instance::InstanceWatch` polls instance metadata and tracks reachability and declared schema changes (#623).
- `LastRejection` re-exported (feature `observability`): the type of `InboundRouteStats::last_rejection` (#584).
- **Serial ports and saved targets (#583).** `serial` (feature `transport-serial`): `list_ports`, `probe`, `open_failure`. A failed `serial://` connect now reports why the port would not open, or that it opened and nothing answered. `targets`: endpoints saved by name in `targets.json`, resolved from `@NAME` with `targets::resolve`. `aimdb-uds-connector` is a Unix-only dependency, so the crate builds on Windows; `unix://` is refused there.
- **Requests time out (#474).** Every typed call that awaits a reply
  (`get_record`, `set_record`, `list_records`, `drain_record`, `query`,
  `graph_*`, `instance_info`, each `post_link` chunk, the resets) is bounded by
  the connection's request timeout, `DEFAULT_REQUEST_TIMEOUT` (5 s), and fails
  with the new `ClientError::Timeout { method, after }` instead of waiting
  forever on an instance that stopped answering after the handshake. Set it
  with `AimxConnection::with_request_timeout`. The connection stays open and a
  late reply is discarded. Subscriptions, `write_record` and raw
  `handle().call(…)` are not bounded.

### Changed

- `get_record` on an empty record fails with `no_value` and the message "record `NAME` currently has no value", not `not_found` (#596). `watch::arm` takes no baseline for it, as for `not_found`.
- **`write_record` sends the value unwrapped (wire).** It sent
  `{"value": <value>}`, which the server unwrapped by guessing; the guess lost
  every write of a record type with a field named `value`. The payload is now
  the value itself, like every other write. Against a server from before this
  release, a type with a `value` field is still refused; use `set_record`
  there.

- **A rejected `set_record` value is `invalid_value` (#454).** A value the
  record's type cannot decode now fails with `ServerError { code:
  "invalid_value" }` instead of `internal: engine/transport failure`.

- **`get_record` on a ring returns `unsupported` (#444).** A ring has no
  current value; use `drain_record` or `subscribe`. `get_record` no longer moves
  the connection's drain cursor, so `drain_record` returns every unread event.
  `watch::arm` treats `unsupported` like `not_found`: no baseline.

### Added

- **`InboundRouteMetrics` and `InboundRouteStats` are re-exported**
  (feature `observability`), the type of `RecordMetadata::inbound_routes`.

- **`AimxConnection::is_closed()` (#450):** whether the connection's engine has
  stopped. A caller keeping a connection open uses it to decide when to
  reconnect; an `internal` error reply does not mean the connection is gone.

### Removed (breaking)

- **Obsolete AimX message types (#419).** `protocol::{Request, Response,
  ErrorObject, Event}` are no longer re-exported; `aimdb-core` removed them.

## [0.8.0] - 2026-11-03

### Changed (breaking)

- **AimX 4.0 (#326).** `get_record` returns `Stamped<Value>`,
  `DrainResponse::values` are `Stamped<Value>` (no serde derives any more),
  `RecordUpdate` gains `ts`, and `set_record` checks the reply. A value
  without `ts` is the new `ClientError::Protocol`; 3.x servers are refused.
  `Stamp`, `Stamped` and `WriteMetadata` are re-exported.

### Added

- **`watch` module (#405).** `arm` subscribes and takes the record's write
  stamp as a baseline; `await_updates` waits for updates newer than it, with
  a count and deadline, and reports a `WatchOutcome` (`ok`, `timeout`,
  `disconnected`).

- **`instance_info()` and `post_link()` (#331)**, both `None` against a 3.0
  server; `InstanceInfo` gains `name`.

### Fixed

- **A subscription the server ended no longer reads as a transport failure
  (#328).** A subscription stream's terminal `Internal` error now says "the
  server ended the subscription (its source closed or could not be opened)";
  it used to say "engine/transport failure", although a dropped connection
  ends a subscription stream without an error. Calls keep the old text, which
  fits them: for a call, the client engine raises `Internal` itself when the
  connection drops.

## [0.7.0] - 2026-09-18

### Changed

- **`tcp://` endpoint validation shares one grammar with the connector.**
  `require_tcp_target` had grown a 56-line private copy of the `host:port`
  grammar; it now calls `aimdb_core::session::split_host_port_opt` and keeps
  only its own policy on top — a URL must name its port, where a connector
  constructor may default one. Rejection messages are unchanged and now pinned
  by a test, including the two that are easy to confuse: an unbracketed IPv6
  literal is told to add brackets, a bracketed one missing its port is told to
  add a port.

### Changed (breaking) — Design 047

- **One subscription API: `AimxConnection::subscribe`.** It now yields
  `Result<RecordUpdate, ClientError>` — the full-fidelity stream — and the
  value-only projections (`subscribe`'s old `Stream<Value>` shape and
  `subscribe_with_topics`) are gone. Three shapes of one stream meant every
  caller but one silently discarded the loss metadata the engine had already
  computed. A caller that only wants values maps:
  `stream.filter_map(|r| ready(r.ok().and_then(|u| u.value)))`.
  `RecordUpdate` carries:
  - `topic` — the concrete record that fired (wildcard subscriptions `#`/`*`
    fan in many records under one subscription);
  - `value: Option<Value>` — `None` when the frame arrived but its payload did
    not decode. Such a frame is delivered rather than dropped, so `skipped`
    and `snapshot_end` stay exact on the update they describe, and one bad
    record cannot kill a wildcard stream fanning in many;
  - `skipped` — updates lost immediately before this one;
  - `snapshot_end` — this update closes the late-join snapshot burst; every
    update after it is a live event. Only set when the burst produced a final
    snapshot to carry it (see below).
  `ClientHandle`-level streams carry `SubUpdate` (see `aimdb-core`).
- **Dead protocol helpers removed** (retired with the hand-rolled client in
  PR #124, deleted now): `RequestExt`, `ResponseExt`, `serialize_message`,
  `parse_message`, `EventMessage`, `cli_hello`. `RecordMetadata`,
  `WelcomeMessage`, `Request`, `Response`, `Event` re-exports remain.

### Added

- **Loss visibility on the subscription stream.** `RecordUpdate` exposes the delivery gap the engine already tracks (`SubUpdate::skipped`) — previously reachable only from raw `ClientHandle` streams, so ordinary client/CLI/bridge consumers could not tell a buffer overrun from an idle producer — plus `snapshot_end`, which marks the last update of a late-join snapshot burst. The engine reserves a sink slot for that final update, so an overrun cannot cost you the marker and a burst closes even when no live event ever follows; the client boundary preserves that by delivering every frame as exactly one stream item (an undecodable payload arrives as `value: None` rather than being dropped and folded into a *next* update that may never come). The marker rides the last snapshot's frame, so a burst that produced none — nothing matched, nothing has a value yet, an exact-topic subscribe, a tail that failed to encode — ends without one; its absence is not a signal and must not be waited on.

- **A refused subscription is observable.** A terminal rejection (denied, subscription limit reached) now arrives as one `Err` item that ends the stream, instead of a silent end of stream indistinguishable from a disconnect or a closed record. `aimdb watch` exits non-zero on one (see `aimdb-cli`).

- **Transport-agnostic endpoint resolver — pick the transport at runtime via a `scheme://` URL (Issue #123, follow-up to #39 / #122).** New `endpoint` module: `parse_endpoint` (pure, feature-independent grammar) and `dial(url) -> Box<dyn Dialer>` map an endpoint string to a transport `Dialer`, the way records already pick one for links. Schemes: `unix://PATH` / `uds://PATH`, a bare path (the `unix://` shorthand), and `serial://DEVICE?baud=N`. An unknown scheme — or one whose transport isn't compiled in — is rejected with a clear error. New `AimxConnection::connect_over(dialer)` / `connect_over_with_timeout` dial over an explicit `Dialer`, bypassing resolution. (Rides a new `impl Dialer for Box<dyn Dialer>` in `aimdb-core`.)

### Fixed

- **The `hello` handshake now reports protocol version `"2.0"` (was a stale `"1.0"`).** The client has spoken the AimX-v2 wire since the engine rewrite, but its local `PROTOCOL_VERSION` constant was never bumped; it is now a re-export of `aimdb_core::remote::PROTOCOL_VERSION`, so client and server can no longer drift. (The server does not validate the hello version, so this is cosmetic on the wire.) README updated to match the v2 reality (`AimxConnection`, endpoint URLs, v2 framing).

### Changed (breaking)

- **`AimxConnection::connect` now takes a `&str` endpoint, and transports are feature-gated (Issue #123).** `connect`/`connect_with_timeout` accept an endpoint string (was `impl AsRef<Path>`) — a `scheme://` URL or a bare path — resolved through the new `endpoint` module. The transports are now opt-in Cargo features: `transport-uds` (default; makes `aimdb-uds-connector` optional and gates the `discovery` module — a Unix-socket scan) and `transport-serial` (off by default; pulls `aimdb-serial-connector`, i.e. `tokio-serial` → libudev). `ClientError::ConnectionFailed`'s `socket` field is renamed `endpoint`, and a new `ClientError::UnsupportedEndpoint` covers malformed / not-built-in endpoints. The discovery `InstanceInfo.socket_path` field is likewise renamed `endpoint` — it now also carries a caller-supplied endpoint, not just a discovered socket path.
- **`AimxClient` → `AimxConnection`, rebuilt on the shared session engine (Issue #39, [design doc](../docs/design/remote-access-via-connectors.md)).** The synchronous `connection::AimxClient` is retired; the new `engine::AimxConnection` drives `aimdb-core`'s `run_client` engine over `aimdb-uds-connector`'s `UdsDialer` and speaks the reshaped **AimX-v2** protocol. Both the type and the module are re-exported from the crate root (`aimdb_client::AimxConnection`); the `connection` module is replaced by `engine`. `connect()` performs the `hello` handshake, and the full tool surface (list/get/set/subscribe/drain/graph/query) is available.
  - `subscribe(record_name)` now returns a `Stream` of updates directly — the engine routes events back by request id, so there is **no** server-allocated subscription id to track (the old `(subscription_id, queue_size)` handshake is gone).
  - New `connect_with_timeout(path, timeout)` bounds the whole dial + handshake (used by discovery probing).
  - New dependencies: `aimdb-uds-connector` (the UDS transport), `aimdb-tokio-adapter` (the `TimeOps` clock handed to `run_client`), and `futures`. `aimdb-core` is now pulled in with the `connector-session` feature.

## [0.6.0] - 2026-05-22

### Added

- **`AimxClient::reset_stage_profiling()`** (Issue #58): New method issuing the `profiling.reset` AimX request to clear stage profiling counters for every record on the server. Requires the server to be built with the `profiling` feature and the connection to have write permission.

## [0.5.0] - 2026-02-21

### Added

- **Record Drain API**: New methods for batch history access
  - `drain_record(name)`: Drain all pending values since last drain call
  - `drain_record_with_limit(name, limit)`: Drain with maximum count limit
  - `DrainResponse` struct with `record_name`, `values` (JSON array), and `count`
  - Cold-start semantics: first drain creates reader and returns empty
- **Graph Introspection API**: New methods for dependency graph exploration
  - `graph_nodes()`: Get all nodes with origin, buffer type, tap count, outbound status
  - `graph_edges()`: Get all directed edges showing data flow
  - `graph_topo_order()`: Get record keys in topological (spawn) order

### Changed

- **Re-export**: `DrainResponse` now re-exported from crate root for convenience

## [0.4.0] - 2025-12-25

### Changed

- **Dependency Update**: Updated `aimdb-core` dependency to 0.4.0 for RecordKey trait support

## [0.3.0] - 2025-12-15

### Changed

- **RecordMetadata Updates**: Client now handles new `record_id` and `record_key` fields in `RecordMetadata` from aimdb-core
- Protocol remains backward-compatible with AimX v1 - new fields are additional data

## [0.2.0] - 2025-11-20

### Changed

- **Breaking: RecordMetadata Field Rename (via aimdb-core)**: Re-exported `RecordMetadata` type now has `connector_count` field renamed to `outbound_connector_count`. This change originates from `aimdb-core` and affects code accessing this field through `aimdb-client`.

## [0.1.0] - 2025-11-06

### Added

- Initial release of AimDB client library
- Reusable connection and discovery logic for remote AimDB instances
- Unix domain socket communication
- AimX v1 protocol implementation
- Clean error handling with typed errors
- Instance discovery via socket scanning
- Record querying and value retrieval
- Support for subscription management

---

[Unreleased]: https://github.com/aimdb-dev/aimdb/compare/v4.0.0...HEAD
[0.9.0]: https://github.com/aimdb-dev/aimdb/compare/v3.0.0...v4.0.0
[0.8.0]: https://github.com/aimdb-dev/aimdb/compare/v2.0.0...v3.0.0
[0.7.0]: https://github.com/aimdb-dev/aimdb/compare/v1.1.0...v2.0.0
[0.6.0]: https://github.com/aimdb-dev/aimdb/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/aimdb-dev/aimdb/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/aimdb-dev/aimdb/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/aimdb-dev/aimdb/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/aimdb-dev/aimdb/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/aimdb-dev/aimdb/releases/tag/v0.1.0
