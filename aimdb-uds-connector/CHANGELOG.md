# Changelog - aimdb-uds-connector

All notable changes to the `aimdb-uds-connector` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-22

### Added

- **`UdsServer::event_queue(updates)`** sizes the queue each connection allocates for
  a slow client (#643).
- **`UdsServer` reports its writable keys** (`ConnectorBuilder::writable_keys`), so
  `build()` counts remote write access on `.single_writer()` records (#550).
- **Startup warning for `max_connections(1)`.** A persistent client such as
  `aimdb-mcp` can occupy the only slot, and instance discovery's separate
  connection then fails.

## [0.2.0] - 2026-11-03

### Changed (breaking, wire)

- **AimX 4.0 (#326).** Values carry their write stamp (`ts`); 3.x peers are
  refused. `run_client` takes a `RuntimeContext`
  (`RuntimeContext::new(Arc::new(adapter))` outside an instance).

### Fixed

- **A UDS frame no longer gets lost when `recv` is cancelled (#202).** Both
  session loops drop the `recv` future whenever another `select` arm wins.
  `UdsConnection::recv` read with `read_line` into a `String` held by that
  future, so a line that needed more than one read, arriving while an event,
  keepalive or command was ready, was cut in half: the first part was
  dropped, and the rest arrived as a broken frame. The partial line now lives
  on the connection and is resumed with `read_until`, which tokio documents
  as cancel-safe. A side effect: a line that isn't valid UTF-8 now reaches
  the codec, which skips it as malformed and keeps the session, as it already
  does for invalid JSON. Before, it failed the read with `Io` and ended the
  connection.

## [0.1.0] - 2026-09-18

### Changed

- **Reports through the `log_*` facade instead of `tracing::` directly** (design
  050 §10.5), so a `log` destination — an FFI layer's, say — sees this crate's
  events too. Each call site also shed the hand-written
  `#[cfg(feature = "tracing")]` the facade carries itself. The `tracing` feature
  no longer pulls `dep:tracing`; a mirrored `log` feature is added alongside it.
  No change to what is emitted, or to a consumer that enables `tracing`.

### Added

- **New crate — the Unix-domain-socket transport for AimDB remote access (Issue #39, [design doc](../docs/design/remote-access-via-connectors.md)).** A thin, swappable transport that rides the shared session engine in `aimdb-core::session`: it contributes only the `Dialer`/`Listener`/`Connection` triple (`UdsDialer` / `UdsListener` / `UdsConnection`, NDJSON framing in the transport — one line per logical frame); the AimX codec + dispatch and the engine wiring are reused verbatim from core. Two ergonomic constructors:
  - **`UdsServer`** — accepts connections and serves the full AimX toolset over a socket. Register it via `with_connector` to stand up remote access (this replaces `aimdb-core`'s removed `AimDbBuilder::with_remote_access(config)`). Sugar over `SessionServerConnector`; `UdsServer::from_config(config)` is the one-line migration, plus `new`/`max_connections`/`max_subs_per_connection`/`socket_permissions`/`scheme` builders. Binds synchronously (remove-stale → `bind` → `set_permissions`) so bind errors surface from `build()`, and applies the security policy's writable-record marking.
  - **`UdsClient`** — dials a peer over UDS and mirrors records under a scheme (default `"uds"`), using `link_to`/`link_from` like any data-plane connector. Sugar over `SessionClientConnector<UdsDialer, AimxCodec>`; chain `.scheme(...)` / `.with_config(...)`.

### Changed (breaking)

- **`UdsServer::new` takes `impl Into<String>` (was `impl Into<PathBuf>`) (Issue #120).** Follows `aimdb-core`'s de-std of `AimxConfig.socket_path` (`PathBuf` → `String`) for the `no_std` AimX server. `&str` / `String` callers are unaffected; callers passing a `&Path` / `PathBuf` must convert (e.g. `path.to_str().unwrap()`). The internal bind now goes through `std::path::Path::new(&config.socket_path)`, so the synchronous remove-stale → `bind` → `set_permissions` behavior is unchanged.