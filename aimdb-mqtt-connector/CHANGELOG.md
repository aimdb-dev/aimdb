# Changelog - aimdb-mqtt-connector

All notable changes to the `aimdb-mqtt-connector` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- The native MQTT backend uses `rumqttc-v4-next` 0.35, a maintained fork of `rumqttc`, in place of `rumqttc` 0.25. It still speaks MQTT 3.1.1, and the connector's API is unchanged. The `tokio-rustls` feature no longer pulls in `rustls-webpki` 0.102.8 and its advisories.
- The native MQTT backend publishes only while a session is up and its filters are subscribed. Messages produced during an outage wait in their record's buffer, under that buffer's overflow policy, instead of in the client's queue.

## [0.9.2] - 2026-12-26

### Security

- Update the embedded MQTT TLS transport and certificate verifier to use patched crypto-bigint and RSA dependencies (#340). Existing board RNGs remain compatible.

### Fixed

- The native MQTT backend restores every inbound filter at its configured QoS when the broker starts a fresh session after reconnect. Previously, inbound records stopped updating after a broker restart even though publishing continued (#669).
- The native MQTT backend carries packets up to 1 MiB in both directions, up from `rumqttc`'s default of 10 KiB. A larger packet ends the session, and a retained one over the limit does so on every reconnect, which also interrupts publishing.

## [0.9.1] - 2026-12-24

### Security

- The embedded client's `mqtts://` accepted servers that had not proven their identity. A server that never sent a certificate completed the handshake and received the `CONNECT`, with its username and password. Any certificate under the trusted root could issue one for the broker's name. An empty encrypted record panicked the client. All releases with `embedded-tls` or `embassy-tls` are affected; plain `mqtt://` and the native client are not. The connector now verifies certificates with rustls-webpki, over a patched `embedded-tls` 0.19 (`aimdb-embedded-tls`).

### Fixed

- `mqtts://` on the embedded client connects to servers that append a cross-signed root to their chain, such as `broker.emqx.io`.

### Changed

- **Visible behavior:** the embedded client matches the broker's host against the certificate's subject alternative names only, not its common name. An IPv4 broker address needs an IP SAN, not a DNS SAN that spells the address. A CA certificate is refused as the broker's own certificate.

## [0.9.0] - 2026-12-22

### Changed

- The embedded client uses `embassy-sync` 0.9.0 from crates.io instead of a patched 0.8.0 (#386).
- **Visible behavior:** the embedded client's default reconnect backoff caps at 30 s instead of a flat 2 s (#602). The base stays 2 s, and every delay is full-jittered over `[0, d)`: 2 s, 4 s, 8 s, 16 s, then 30 s. With jitter alone and the cap at the base, the mean delay would have halved to 1 s, redialing a broker that is down twice as often.
- The embedded client's reconnect backoff goes through `aimdb_core::backoff` and is full-jittered (#602). The crate-internal session settings gain `reconnection_delay_max` (default 30 s) and `reconnection_jitter` (default `true`): consecutive failures double the delay up to the cap, the broker accepting `CONNECT` starts over (a refused login keeps backing off, over plain TCP and TLS alike), and each delay is drawn from `[0, d)` with the runtime's `random_u32()`. The native (`rumqttc`) backend is unchanged.

### Removed (breaking)

- **The deprecated `tokio-runtime` feature alias (#458).** Enable `std`
  instead; the alias enabled exactly that. `embassy-runtime` and
  `critical-section-std-impl` are real features of this crate and stay.

## [0.8.0] - 2026-11-03

### Changed

- **`tracing`, `log` and `defmt` also enable the matching
  `aimdb-embassy-adapter` feature (#365)** when the Embassy runtime is in use,
  so one feature choice covers the connector and its adapter.

### Changed

- `MqttLinkExt` / `MqttOutboundLinkExt` also apply to detached links
  (`OutboundLink` / `InboundLink`, #389).

- **A second MQTT connector now fails the build instead of silently
  duplicating every route (#329).** `MqttConnector` declares
  `ConnectorBuilder::owns_scheme`, so registering two is a configuration
  error. It never worked: both backends collect every `mqtt://` route
  regardless of which broker it was meant for, so each connector published
  every outbound value and subscribed every inbound topic. This is a guard,
  not a new limit: one connector is one broker connection, with as many
  topics as records declare. What it rules out is a second *broker*, which
  the scheme-keyed routing cannot express (several brokers per db is #327).
  `aimdb-codegen` output with two external MQTT connectors now fails at
  `build()` too.

### Added

- **Several brokers in one database: `MqttConnector::scheme(…)` (#327).**
  A connector registers under a configurable link scheme (default `mqtt`),
  and both backends collect only that scheme's routes, so
  `MqttConnector::new("mqtts://cloud.example.com:8883").scheme("mqtt-cloud")`
  carries exactly the `mqtt-cloud://…` links. The scheme changes routing only;
  the broker URL's `mqtt://`/`mqtts://` still selects plain TCP or TLS.
  `owns_scheme` (#329) now guards each scheme on its own: a second connector
  on the same scheme still fails at `build()`. Existing code with the default
  scheme behaves as before.

- **Inbound `with_qos` is the subscribe QoS (#268).** Each subscribed filter
  is subscribed at the highest `qos` among the inbound links it stands for
  (a pattern covering an exact link included), default 1, on both backends.
  Before, both subscribed every filter at QoS 1 and ignored inbound `with_qos`.
  The `Embedded` backends cap at QoS 1 and warn once per inbound route asking
  for `qos=2`, as they already did for outbound routes.

- **`MqttGrammar`**: MQTT 3.1.1 §4.7 topic filters for inbound links. `+` and
  `{name}` match one level, `#` and `{name..}` the rest (last only, including
  the parent level); a leading wildcard does not match a `$…` topic.

- **`MqttConnector::with_write_buffer(bytes)`** sizes the `Embedded` and
  `EmbeddedTls` backends' write ring (default 4,096 bytes), allocated once and
  reused across reconnects. An outbound PUBLISH plus a 64-byte reserve must fit
  in half the ring. `build()` fails for a route whose largest frame, or a
  CONNECT or SUBSCRIBE, does not fit; an owned payload over the limit at
  runtime is skipped and counted as rejected in the route's `RouteStats`.

### Changed

- **No duplicate `defmt` lines (#352).** Core's `log_*!` macros forward to
  `defmt` now, so the embedded backend's hand-written mirrors of its
  `log_warn!` lines (qos=2 caps, oversized publish) are gone; the device shows
  the full `log_*!` text. Its `defmt`-only lines (connect, TLS, SNTP) stay. The
  native backend logs `rumqttc` errors through `LogDisplay` / `LogDebug`, so an
  all-features build (`std` with `defmt`) compiles.

- **An invalid inbound `qos` fails `build()` (#268).** A value other than 0,
  1 or 2 on an inbound link is reported, naming the route, like on an outbound
  link. It used to be ignored.

- **No core pumps.** Each backend's own task drives both
  directions: it dispatches inbound publishes through an `InboundDispatch` and
  pulls outbound messages from `OutboundRoutes`. The `Embedded` backends
  encode packets into one `bbqueue` write ring instead of a `Vec` per packet
  on a `Channel`, and the `Native` backend moves the topic out of `rumqttc`'s
  `Publish` instead of cloning it. `AimdbMqttAction` and `AimdbMqttEvent` are
  gone.
- **At QoS 1 the PUBACK is sent before delivery**, so it means the message
  reached AimDB, not that every record kept it: a record whose buffer is full
  drops it, and the broker does not resend.
- **A route's `qos` and `retain` are parsed once at `build()`**, and a bad
  value fails the build rather than the first publish. The `Embedded` backends
  warn once per route asking for `qos=2`, which they send at QoS 1.
- **`bbqueue` is a new dependency of the `embedded` features.**
- **Both backends route through `inbound_router("mqtt", &MqttGrammar)`** and
  subscribe `subscriptions()`: a filter another one covers is not subscribed,
  so the MQTT 3.1.1 (`Native`) and MQTT 5 (`Embedded`) backends each receive an
  overlapping topic once. A hand-written `+`/`#` topic now matches; it used to
  subscribe and never deliver.
- **The `with_qos` doc no longer claims an inbound subscribe QoS.** Inbound
  subscriptions stay at QoS 1, as before.

### Fixed

- **A failed `Native` publish is logged with its topic and counted as
  rejected** in the route's `RouteStats`.
- **The `Native` backend masks the broker password in its error lines.** The
  URL parse error quotes its input, password included.
- **An oversized retained message no longer reconnects the `Embedded` backend
  forever.** The session receives packets of up to 3,328 bytes (its 3,584-byte
  buffer minus one read), but its MQTT 5 CONNECT did not say so. A broker
  could send a larger packet, which ends the session, and a retained one is
  replayed after every SUBSCRIBE, so the client reconnected once per
  reconnection delay. CONNECT now advertises `Maximum Packet Size` 3,328, and
  the broker withholds anything larger instead of sending it.

## [0.7.0] - 2026-09-18

### Changed (breaking)

- **The embedded session is event-driven: nothing polls.** The
  loop used to wake every 10 ms to ask three sources whether they had work,
  which on a battery node is the only state that normally runs — and the
  "non-blocking peek" it polled with could block indefinitely, parking the loop
  and with it the pings, the liveness check and every queued publish. Both were
  one problem. The stream is now split into halves driven by three futures in
  one `select`: a reader that lifts bytes off the socket, a writer that drains
  encoded packets, and the session itself selecting on two channels and one
  timer. Measured against the loop it replaces: **5 wakes in 3 seconds where
  the poll cost ~300**, and a QoS 1 publish no longer spins at 1 kHz waiting
  inline for its PUBACK — the acknowledgement arrives through the read half
  like any other packet while the ping deadline keeps running.

  Two consequences worth knowing about. A partial packet is now "not enough
  yet" rather than a parked loop, because packets are reassembled incrementally
  instead of being read to a length the peer promised. And **the largest MQTT
  packet the session can receive is 3328 bytes** (previously 4096): the
  reassembly buffer, the read scratch and the inbound slot are carved out of
  the same total the old single buffer cost, rather than added to it, and the
  reassembly buffer keeps one read chunk of that in reserve so a chunk
  completing one packet can still carry the head of the next. Outbound packets
  are encoded to exactly their own size on the heap the action channel already
  uses, so they gain no fixed cap.

  Size the inbound topics accordingly: an over-limit packet ends the session
  rather than being skipped. An ordinary publish then costs one dropped message
  and a reconnect, because the session is clean-start and the broker requeues
  nothing — but a **retained** message lives with the topic, so it is replayed
  on every resubscribe and reconnect-loops the connector until it is cleared.
  Either way the cause is named in the session's error log.

- **TLS runs that same session.** `mqtts://` was a loop of
  its own because the MQTT client wanted a readiness peek that a TLS session
  cannot answer honestly — its readiness is two-layered, since bytes on the
  wire may decrypt to no application data at all. Nothing peeks any more, so
  the bespoke `Connection`, the readiness probe onto the raw socket underneath
  the TLS session, and the single `RefCell` that wrapped the whole socket so
  both could reach it are all gone. What replaces them is one lock per
  direction behind a cloneable handle, which is what lets `embedded-tls`'s
  reader and writer run at once. TLS is now two adapter types and a handshake.

- **`Settings::poll_interval` is removed.** There is no poll to pace. What
  remains arms real deadlines rather than being compared against a 10 ms tick —
  and is derived from the keep-alive rather than set field by field; see
  `with_keep_alive` below.

- **`BrokerTransport` and `SocketTransport` are removed** from
  `embedded::session`. They existed to carry the readiness peek that a
  `ByteStream` could not express; with the peek gone, a runtime that can dial a
  `StreamDialer` can speak MQTT with no protocol code and no
  `embedded-io-async` of its own. `MqttConnector::new(..).transport(..)` and
  `.tls(..)` are untouched — this only affects code naming those two items
  directly.

- **The `D::Stream: embedded_io_async::{Read, Write, ReadReady}` bounds are
  gone** from the connector's builders. A relaxation, so no caller breaks: the
  connector now reaches a stream only through core's byte-stream traits.

- **The `mountain-mqtt` dependency is the codec alone.** It
  moves to `aimdb-mountain-mqtt` 0.5.1 — upstream `main` with a zero-line
  source delta — with `default-features = false` and **no features**, `defmt`
  added back on the defmt leg alone. What this crate takes from it is the
  sans-io half: the packet types, the readers and writers, the client state
  machine. The driver half — the incremental reader, the loop, the in-flight
  tracking — lives here now, so `embedded-hal-async` leaves the crate entirely
  and `embedded-io-async` moves to the `embedded-tls` feature, the only place
  that still names those traits. A Makefile guard asserts the dependency's
  subtree stays codec-only.

- **At-most-once delivery is unchanged, but a publish fails later.** An action
  is still taken off the queue before it is performed and still dropped if the
  session ends, logged with its topic. What changed is *when* a publish counts
  as failed: it no longer blocks the loop waiting for its acknowledgement, so a
  slow broker no longer stops pings, and only one QoS 1 publish is in flight at
  a time — the action arm simply parks until the PUBACK lands.

  Everything the protocol obliges the session to send — CONNECT, SUBSCRIBE,
  PUBLISH, and the PUBACKs answering QoS 1 delivery — waits for a slot in the
  write queue rather than being discarded when it is full, which is also where
  the session takes backpressure from a peer that has stopped reading. Only
  pings are still dropped on a full queue: a ping arms no response deadline, so
  skipping one costs nothing and the next deadline reissues it, whereas parking
  on one would stall the loop that has to notice the link is gone.

- **The backend split is std vs `no_std`, not Tokio vs Embassy.** The embedded
  backend runs on any target whose adapter supplies a `StreamDialer`, so a new
  platform costs one adapter crate and no change here. Features rename
  accordingly: `std` carries the `rumqttc` backend (`tokio-runtime` is a
  deprecated alias), `embedded` carries `mountain-mqtt` with `alloc` only — no
  executor, network stack, adapter or logger in its graph — and `embassy-runtime`
  becomes a convenience bundle over it. TLS splits the same way: `embedded-tls`
  is runtime-neutral, `embassy-tls` adds the SNTP time source a board with no
  RTC needs. Modules follow: `tokio_client` → `native`, `embassy_client` →
  `embedded`, renamed outright with no compatibility re-export. A shim would
  have been theatre: the builders those modules held are gone too, so the old
  import fails either way. Failing at the module boundary — `unresolved import
  ... could not find 'tokio_client'` — at least points at the line to change,
  where a module alias would have resolved and then failed on a type the caller
  never named.
- **One constructor.** `MqttConnector::new(url)` is unconditional, and the
  transport — or its absence — picks the backend, so both compile into one
  binary. Previously the two inherent `new`s collided with `E0034` whenever
  both features were on. Broker URL, client id and credentials moved onto
  `MqttConnector` itself, so `with_client_id` / `with_credentials` work on
  either backend; `with_credentials` now reaches `rumqttc` too. Both backends
  honour credentials in the URL authority (`mqtt://user:pass@host`), and on
  both the setter takes precedence over them — it is the only way to name a
  password that is not URL-safe.
- **An undersized TLS write buffer is refused at `build()`.** It joins the read
  buffer, which was already checked. Not for symmetry: `embedded-tls` encodes
  the handshake into whichever buffer is larger, and the read-buffer floor makes
  that the read buffer, so a small write buffer only splits application data
  across more records — legal, merely chatty. The floor is underneath that.
  `embedded-tls` guards `len > TLS_RECORD_OVERHEAD` (128 bytes) with a
  `debug_assert!`, which a release build — every firmware build — strips, and
  past it `len - TLS_RECORD_OVERHEAD` underflows and the writer copies off the
  end of the buffer; at exactly the overhead it computes a zero-length payload
  and stops making progress. A panic or a hang on the device, in other words,
  now a named error at startup. Both floors have tests.
- **`with_keep_alive(Duration)`, and a session cadence derived from it.** The
  CONNECT used to promise whatever nobody had chosen — `rumqttc` hard-coded
  30 s, the embedded path sent mountain-mqtt's 60 s because
  `ConnectionSettings::keep_alive` has no setter — while the embedded session
  pinged every 2 s regardless, an interval inherited from the absorbed fork's
  polled loop. One route URL, two different promises, and a client talking 30×
  more often than it had said it would. Both backends now send the keep-alive
  they were given (60 s by default), and the embedded session derives the rest
  from it: ping at half, give up on an unanswered CONNACK/SUBACK/PUBACK at one,
  abandon the session after one and a half — the same multiple MQTT gives the
  broker for dropping a silent client, so both sides give up together. Strictly
  ordered, so no two deadlines ever come due at once. Keep-alive is the only
  cadence knob because the others are not independent of it: noticing a link
  that died silently means sending something and waiting, so the detection
  window *is* the ping interval. Values under 10 s, and the 0 that means "no
  keep-alive" in MQTT, are refused at `build()` rather than silently adjusted.
- **`.tls(dialer, options)` replaces `.tls(stack, options)`.** The dialer
  resolves the host, so TLS needs no network stack: DNS, the socket buffers and
  the SNTP task all leave the TLS path. The certificate-validity clock comes
  from `RuntimeOps::unix_time()`; SNTP is opt-in via `TlsOptions::with_sntp`
  for a runtime with no wall clock of its own.
- **The `mountain-mqtt-embassy` fork is absorbed and dropped.** Its state,
  event handler and message pump live in `embedded::manager`, with the mutex
  and the clock as this crate's choices rather than the fork's.
- **The fork's `MqttEvent` goes with it, and `embedded::manager` is now
  private.** The fork reported `Connected`, `ConnectionStable`, `Disconnected`,
  `SubscriptionGrantedBelowMaximumQos`,
  `PublishedMessageHadNoMatchingSubscribers` and `NoSubscriptionExisted` over a
  channel the *application* held. In AimDB `pump_source` owns that end and a
  record has no connection-state callback, so all six were constructed and then
  dropped on the floor — along with `Settings::stabilisation_interval` and the
  `stable_at` deadline in the session loop, whose sole output was
  `ConnectionStable`. `ConnectionId` went too: it threaded through four
  signatures only to populate those events. The event channel now carries the
  application message itself. `embedded::manager` and `embedded::session` are
  `pub(crate)`, which also withdraws `Settings` — public, documented, and never
  reachable, since both build paths hard-code `Settings::default()`. Session
  cadence stays a crate-internal constant; making it a knob is a separate
  change. Disconnects are unaffected: `defmt` already reported them next to the
  event, and still does.
- **Session channels use `CriticalSectionRawMutex` in an `Arc`.** They are
  therefore `Sync`, so `MqttSink` and `MqttSource` are plain `Connector` /
  `Source` impls and the `EmbassySink`/`EmbassySource` force-`Send` spine is
  gone from the data plane. std binaries need a `critical-section` impl; the
  `critical-section-std-impl` feature supplies one, mirroring the KNX connector.
  A single documented `unsafe impl Send` remains on the session future:
  `embedded-io-async` puts no `Send` bound on its futures and the loop reaches
  them through a generic transport, which needs return-type notation to express
  — still unstable on the pinned toolchain. It rests on `StreamDialer`'s
  `Stream: Send` guarantee rather than on a single-core executor, so it holds
  under a preemptive scheduler.
- **Time comes from core's `Delay`**, supplied by the dialer, so the session
  loop names no executor. `Settings` is `core::time::Duration` and lost its
  dead `address`/`port` fields.
- **Two protocol backends behind one type.** `Native` is `rumqttc` (QoS 0–2,
  rustls); `Embedded<D>` is `mountain-mqtt` over a caller-supplied transport
  (QoS 0–1 — a `qos=2` route publishes at QoS 1, and the build now names each
  such route in a warning, since the same route gets exactly-once on `Native`).
  The Tokio path is unchanged; Embassy callers now write
  `MqttConnector::new(url).transport(EmbassyNet::tcp(..))`, or
  `.tls(EmbassyNet::tcp(..), opts)` for `mqtts://`, instead of passing the
  stack to `new`. The `Tokio*`/`Embassy*` aliases and `MqttConnectorBuilder`
  are gone.
- **`run_with_subscriptions` replaced by an owned session loop.** It binds
  `embassy_net::Stack` and cannot take a transport, so reconnect-and-resubscribe
  is now explicit in `embedded::session::run_sessions` — one loop for both plain
  and TLS, extracted from the TLS path already running it.


- **`TlsOptions::new` requires a `Send` RNG** —
  `&'static mut (dyn CryptoRngCore + Send)`. Every concrete CSPRNG already
  satisfies it (`embassy_stm32::rng::Rng` included), so callers are unchanged
  textually. With it, `TlsSlot` becomes core's `OneShot<TlsOptions>` and this
  crate carries **zero `unsafe impl`s** (was two).
- **Issue #131:** the Embassy `MqttConnectorBuilder::new` takes the network stack — `MqttConnectorBuilder::new(broker_url, stack)` — since the deleted `EmbassyNetwork` runtime trait can no longer supply it; both `ConnectorBuilder` impls and the `MqttLinkExt`/`MqttOutboundLinkExt` link-builder ext traits are non-generic over the runtime.


- **`ConnectorBuilder::build()` now returns `Vec<BoxFuture<'static, ()>>` instead of `Arc<dyn Connector>` (Issue #88).** Both Tokio and Embassy implementations updated. The MQTT event-loop, the Embassy event-router, and every outbound publisher are returned as futures that the `AimDbRunner` drives — no more `runtime.spawn` / `tokio::spawn` inside the connector. `R: Spawn` bounds dropped throughout in favour of `R: RuntimeAdapter`.
- `spawn_event_loop()` → `build_event_loop_future()` (Tokio side). `spawn_outbound_publishers()` → `collect_outbound_futures()` on both Tokio and Embassy.
- The `transport::Connector` impl on `MqttConnectorImpl` was removed alongside the discarded `Arc<dyn Connector>` return path; direct programmatic publish was already unreachable through the `AimDbBuilder` public API.
- **`MqttConnectorImpl` (Embassy) removed entirely (M17).** It was a build-time aggregation holder; its logic collapsed into the private `setup_manager` + the pump composition in `build()`. Register via `MqttConnectorBuilder` as before — the builder's public API is unchanged.

### Added

- **Host coverage for the embedded backend**, which previously had none. A fake
  MQTT broker over real sockets drives the session loop on a multi-thread Tokio
  runtime: reconnect-and-resubscribe, record round-trip both ways, both backends
  against one broker in one process, and — the first test the TLS path has ever
  had — an `mqtts://` handshake against a self-signed certificate pinned as the
  root CA, with no SNTP.
- **`#[diagnostic::on_unimplemented]` for a missing backend.** A `no_std` build
  that forgets `.transport(..)` now gets a message naming the fix instead of an
  unsatisfied `ConnectorBuilder` bound.
- **`embedded::session` — the broker transport seam.** `BrokerTransport` over
  `mountain-mqtt`'s own `Connection` (the client needs a non-blocking peek that
  a byte stream cannot express and TLS cannot provide), plus `SocketTransport`
  bridging from core's `StreamDialer`. A new runtime supplies MQTT by
  implementing that dialer — no code here.
- **`tests/embassy_broker.rs`** — the connector against a fake broker over two
  crossover-wired `embassy-net` stacks, asserting CONNECT *and* SUBSCRIBE reach
  the wire.
- **Tokio client: the TLS backend for `mqtts://` is now a build-time choice.**
  Two new features — `tokio-native-tls` (system OpenSSL, what this crate linked
  before) and `tokio-rustls` (pure Rust, no `libssl`/`libcrypto`) — plus the
  option of neither. Neither is a supported build rather than an oversight: a
  deployment speaking `mqtt://` on a trusted network links no TLS stack at all,
  which for a shared library is the difference between inheriting a system
  OpenSSL ABI and inheriting nothing. `mqtts://` then fails at connect time with
  a message naming the missing feature, instead of at the linker. `make test`
  and `make clippy` gain a leg for each of the three states.
- **Embassy client: TLS (`mqtts://`) and broker authentication ([design 044](../docs/design/044-embassy-mqtt-tls.md), WP7).** New `embassy-tls` feature (`embassy-runtime` + `embedded-tls`/`embedded-io-async`/`rand_core`, `embassy-net/dns`, `embassy-net/udp`) adds an `embedded-tls` 1.3 session over the Embassy TCP socket, with pure-Rust (`rustpki`) certificate verification (`rsa` + `p384`, so public CA chains verify out of the box) and SNI/hostname verification taken from the broker URL. `MqttConnectorBuilder::new` now accepts `mqtts://host[:port]` (default port 8883) alongside plain `mqtt://` (1883); the scheme selects the transport at `build()`. New `MqttConnectorBuilder::with_tls(TlsOptions)` supplies the TLS materials — entropy (`&'static mut dyn CryptoRngCore`, app-owned TRNG), app-provided static record buffers, and the SNTP server address; `build()` errors if `mqtts://` is used without `.with_tls(...)`, if `.with_tls(...)` is used with a plain `mqtt://` URL, or if the `embassy-tls` feature is off. IPv6 broker literals are rejected at `build()` (can never pass certificate verification); IPv4 literals are allowed with a `defmt` warning (only a private CA that pins the dotted quad in its CN will verify). A connector-internal SNTP (UDP) task backs the TLS clock and gates the first handshake on a successful time sync, so certificate validity is always checked. The plain `mqtt://` path is unchanged.
- **`MqttConnectorBuilder::with_credentials(username, password)` (Embassy, design 044 D8).** Feeds the MQTT CONNECT username/password on both the plain and TLS transports. The `aimdb-dev/mountain-mqtt` fork submodule is bumped to pick up upstream 0.4's `ConnectionSettings::with_auth`/`authenticated` (`aimdb-dev/mountain-mqtt@89a7129`).
- `make check` gains an `embassy-runtime,embassy-tls,defmt` clippy leg on `thumbv7em-none-eabihf`.


- **`MqttLinkExt` / `MqttOutboundLinkExt` — the MQTT knobs, now where the protocol lives (Issue #134, design 034 §3.6).** New `link_ext` module (compiled on every feature leg, `alloc`-only) with extension traits over core's generic link builders: `MqttLinkExt::with_qos(u8)` on outbound *and* inbound links (publish / subscribe QoS), and `MqttOutboundLinkExt::with_retain(bool)` on outbound links only (retain is a publish-side flag). They push the exact `("qos", …)` / `("retain", …)` option keys both clients have always read from `protocol_options` — wire behavior identical to the deleted core methods; only an extra `use aimdb_mqtt_connector::{MqttLinkExt, MqttOutboundLinkExt};` is needed. The crate now declares `extern crate alloc` unconditionally.

### Changed

- **Reports through the `log_*` facade instead of `tracing::` directly** (design
  050 §10.5), so a `log` destination — an FFI layer's, say — sees this crate's
  events too. Each call site also shed the hand-written
  `#[cfg(feature = "tracing")]` the facade carries itself. The `tracing` feature
  no longer pulls `dep:tracing`; a mirrored `log` feature is added alongside it.
  No change to what is emitted, or to a consumer that enables `tracing`.


- **Embassy connector reuses the upstream session loop instead of copying it.** The TLS path no longer duplicates mountain-mqtt-embassy's `handle_messages`/`State`/`ChannelEventHandler`/`try_action` (~195 lines): the `aimdb-dev/mountain-mqtt` fork now exposes them publicly (plus a `run_with_subscriptions`), so the plain and TLS transports share one keep-alive/action-dispatch/event loop and can no longer drift. The plain `mqtt://` path also switches to `run_with_subscriptions`, which **re-subscribes inbound topics on every connection** — previously it queued subscribe actions once at startup, so subscriptions were silently lost after a reconnect. The submodule is bumped to the matching change; no public API change.
- **Embassy broker URL parsing now validates the scheme.** `MqttConnectorBuilder::new`'s URL must be `mqtt://` or `mqtts://` (previously any scheme's host/port were used as-is); this is what selects the transport for the `embassy-tls` change above.


- **Connector-build errors carry their message on `no_std` too (Issue #129).** With `DbError` unified on `alloc::String`, the dual `#[cfg]` error-construction branches in both clients collapse to one `DbError::runtime_error(...)` expression; the Embassy client's "Failed to build MQTT connector" detail is no longer dropped on embedded targets. No API change.
- **Tokio client rebuilt on the shared data-plane toolkit (Issue #39, [design doc](../docs/design/remote-access-via-connectors.md)).** The hand-rolled consume-serialize-publish and read-route loops are replaced by `aimdb-core`'s `pump_sink` / `pump_source` helpers (the connector now writes only its `Connector`/`Source` I/O adapters and composes the pumps in `build()`). Per-route configuration (`qos` / `retain` / `timeout_ms` / …) is threaded from each link URL's query via `ConnectorConfig::from_query`. `std` now enables `aimdb-core/connector-session` (where the pump helpers live; `std` implies it transitively). No public API change.
- **Outbound publisher survives a consumer lag (Embassy client, Issue #39).** A `BufferLagged` (SPMC-ring overflow) on the outbound reader now skips the gap and keeps publishing instead of terminating the publisher; only a closed buffer stops it.
- **M17 — Embassy client rebuilt on core's pumps via the adapter spine ([Design 033](../docs/design/033-M17-unify-connectors-drop-send.md)).** The hand-rolled outbound publisher and inbound event-router loops are gone: the Embassy half now rides core's `pump_sink` / `pump_source` through the force-`Send` `EmbassySink` / `EmbassySource` bridges in `aimdb-embassy-adapter::connectors`, exactly like the Tokio half rides them — this crate contributes only the broker **manager task** (mountain-mqtt's `run`, force-`Send`ed once via `into_box_future`) and the `MqttSink` / `MqttSource` over its action/event channels. **No `unsafe`, no `SendFutureWrapper`** remain in this crate. Per-route `qos` / `retain` still arrive from each link URL's query (now via `ConnectorConfig::protocol_options`, parsed per publish). Note: per-message inbound routing logs moved from this crate's `defmt` calls into core's `pump_source` (`tracing` feature), so defmt-only MCU builds no longer log per-message routing failures.

### Fixed

- **A broker hostname works on every backend, `mqtt://` and `mqtts://` alike.**
  `setup_manager` vetted plain `mqtt://` hosts with `Ipv4Addr::from_str`, a
  rule inherited from the days when this crate built the `embassy_net`
  address itself. Since the host string now goes to a `StreamDialer`, that gate
  described no dialer in particular: `mqtt://broker.local:1883` connected on
  `Native`, and the same URL with `.transport(TokioNet::tcp())` — a dialer that
  resolves names perfectly well — was rejected at `build()`. On Embassy the
  mirror image bit `mqtts://`, which skips the gate: its hostname reached a
  dialer that parsed only IP literals — and a hostname is the configuration
  `build()` steers TLS users toward — so it reconnect-looped. The gate is gone
  and `EmbassyTcpDialer` resolves (see the adapter's changelog: its `net`
  feature now enables `embassy-net/dns` and each stack needs one more
  `StackResources` slot). `backend_parity` dials `localhost` on both backends.
- **The embedded session's dead retry path is gone, and a dropped publish now
  says so.** `try_action` parked a failed action in `SessionState` for the next
  loop iteration to retry, but both call sites propagated the error with `?`,
  which ends the session — and `run_sessions` built a *fresh* `SessionState`
  per connection, so the parked action was dropped with the old one.
  `take_pending_action` could only ever return `None` and `is_retry` was never
  `true`. The mechanism is removed rather than repaired: the loss window is
  narrow (a dead link is normally found by the 10 ms poll or the 2 s ping, not
  by a publish), and where a publish *is* the detector — a response timeout —
  the broker has most likely already received the message, so a resend would
  duplicate it. An action that fails now logs its topic and the `ClientError`
  before the session ends, so the drop is visible instead of silent, and
  `handle_messages` documents the at-most-once contract: the action in flight
  is lost, everything still queued survives. Dropping the parking slot also
  makes `SessionState` non-generic and removes the unused type parameter it
  forced onto `ChannelEventHandler`.
- **A second connector in one process no longer steals the first's identity.**
  Client id and credentials were parked in process-global `OnceLock`s, so every
  connector after the first connected as the first.
- **One allocation per inbound message instead of two.** The payload is built
  as a `Payload` on arrival rather than as a `Vec` that is converted again.
- **`defmt` is no longer forced on `mountain-mqtt`**, and is absent from the
  `embedded` graph entirely.


- **The rustls path no longer builds its configuration through
  `TlsConfiguration::default()`**, which `expect`s on `load_native_certs()` and
  `unwrap`s each `add()`. Two panics on the connect path, in a crate reachable
  through an FFI boundary where a panic is undefined behaviour rather than an
  error. The configuration is now built explicitly, and a machine with no usable
  trust roots gets a message saying so.

## [0.6.0] - 2026-05-22

### Changed

- Updated `Router::route()` calls to pass runtime context via `db.runtime_any()`, enabling context-aware deserializers (Design 026)
- Updated outbound publishers (Tokio and Embassy) to dispatch via `SerializerKind`, enabling context-aware serializers with `db.runtime_any()`

## [0.5.1] - 2026-03-16

### Changed

- Updated Embassy dependency versions: executor 0.10.0, time 0.5.1, sync 0.8.0, net 0.9.0

## [0.5.0] - 2026-02-21

### Added

- **Dynamic Topic Routing (Design 018)**: Full support for dynamic MQTT topic resolution
  - **Outbound**: Uses `TopicProvider` to dynamically determine publish topics based on data values. Configure via `.with_topic_provider()` on outbound connectors.
  - **Inbound**: Uses `TopicResolverFn` for late-binding subscription topics at connector startup. Configure via `.with_topic_resolver()` on inbound connectors.
  - Topics resolved at connector startup via `collect_inbound_routes()` and per-message via `TopicProviderFn` for outbound

## [0.4.0] - 2025-12-25

### Fixed

- **MQTT Connector Deadlock with >10 Topics (Issue #63)**: Fixed initialization deadlock when subscribing to more than 10 MQTT topics. The fix has two parts:
  1. **Spawn-before-subscribe**: Event loop is now spawned before subscribing to topics, allowing continuous channel draining
  2. **Dynamic channel capacity**: Channel capacity now scales with topic count (`topics + 10`) instead of hard-coded `10`
  3. Added `tokio::task::yield_now().await` to ensure proper task scheduling before subscriptions

### Changed

- **Dependency Update**: Upgraded `rumqttc` from 0.24 to 0.25

## [0.3.0] - 2025-12-15

### Changed

- **Breaking: Record Registration**: Updated demo examples to use new key-based `configure<T>(key, |reg| ...)` API
- Demo records now have explicit keys (e.g., `"sensor.temp.indoor"`, `"sensor.temp.outdoor"`, `"command.temp.indoor"`)
- Demos refactored to use shared `mqtt-connector-demo-common` crate for cross-platform types and monitors

## [0.2.0] - 2025-11-20

### Added

- **Bidirectional MQTT Support**: Complete rewrite supporting simultaneous publishing and subscribing with automatic message routing
- **Inbound Message Routing**: Automatic routing of incoming MQTT messages to appropriate AimDB producers based on topic patterns
- **ConnectorBuilder Pattern**: New `MqttConnectorBuilder` for both Tokio and Embassy runtimes
- **Automatic Task Spawning**: Background tasks (connection management, message routing) now spawn automatically during `build()`
- **Router Integration**: Uses new `Router` system for type-safe message dispatch to correct record producers
- **Outbound Publisher Support**: Added `spawn_outbound_publishers()` method for both Tokio and Embassy implementations to handle AimDB → MQTT publishing via `ConsumerTrait`

### Changed

- **Breaking: Builder API**: Changed from `MqttConnector::new()` to `MqttConnectorBuilder::new()` with automatic initialization
- **Breaking: Task Management**: Removed manual `mqtt_background_task` spawning - tasks spawn automatically during database `build()`
- **Breaking: Configuration**: Simplified Embassy configuration with automatic network stack access
- **Breaking: Outbound Architecture**: Refactored to use `ConsumerTrait`-based outbound routing:
  - Added: `spawn_outbound_publishers()` method in both Tokio and Embassy implementations
  - Required: Must call `spawn_outbound_publishers()` in `ConnectorBuilder::build()` for outbound publishing to work
  - Changed: Outbound publishing now uses type-erased `ConsumerTrait` instead of automatic spawning
- **Tokio Client**: Refactored for bidirectional support with unified client and automatic reconnection
- **Embassy Client**: Simplified API with integrated task spawning and network stack management
- **Client ID**: Now properly passes client ID from user configuration instead of generating random IDs

### Fixed

- Session persistence with user-configured client IDs
- Reconnection handling in background tasks
- Topic subscription management for inbound routes

### Removed

- Manual background task spawning requirement in Embassy implementation
- Separate consumer registration API (now integrated into builder)

## [0.1.0] - 2025-11-06

### Added

- Initial release of MQTT connector for AimDB
- Dual runtime support for both Tokio and Embassy
- Automatic consumer registration via builder pattern
- Topic mapping with QoS and retain configuration
- Pluggable serializers (JSON, MessagePack, Postcard, custom)
- Automatic reconnection handling
- Uses `rumqttc` for std environments (Tokio)
- Uses `mountain-mqtt` for embedded environments (Embassy)
- Support for MQTT v3.1.1 protocol
- Configurable keep-alive and connection timeouts

---

[Unreleased]: https://github.com/aimdb-dev/aimdb/compare/v4.0.0...HEAD
[0.9.0]: https://github.com/aimdb-dev/aimdb/compare/v3.0.0...v4.0.0
[0.8.0]: https://github.com/aimdb-dev/aimdb/compare/v2.0.0...v3.0.0
[0.7.0]: https://github.com/aimdb-dev/aimdb/compare/v1.1.0...v2.0.0
[0.6.0]: https://github.com/aimdb-dev/aimdb/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/aimdb-dev/aimdb/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/aimdb-dev/aimdb/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/aimdb-dev/aimdb/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/aimdb-dev/aimdb/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/aimdb-dev/aimdb/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/aimdb-dev/aimdb/releases/tag/v0.1.0
