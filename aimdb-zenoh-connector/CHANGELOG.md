# Changelog - aimdb-zenoh-connector

All notable changes to the `aimdb-zenoh-connector` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-26

### Added

- **`with_version_in_encoding`** (experimental) on `zenoh://` links carries
  the contract's name and version in the Zenoh encoding, for example
  `application/postcard;power@2`, and the bare value as payload. Plain Zenoh
  peers can read and write it, and Zenoh storages keep it, unlike an
  attachment.
- **`with_stored_value`** (experimental) on inbound `zenoh://` links queries
  the link's key once at startup, so a record starts with the value a Zenoh
  storage holds. It never replaces a live value that arrived first.
- The `stored_versions` example shows both.

## [0.2.0] - 2026-12-22

### Added

- **ROS 2 examples and walkthrough (#421).** `ros2_gateway` keeps
  `geometry_msgs/Twist` from `/cmd_vel` as a record and republishes it as
  JSON on plain Zenoh, on one session, with AimX for `aimdb watch`.
  `turtlesim_mcp` drives turtlesim with `GoTo`/`Stop` goals written over AimX,
  for example by Claude through `aimdb-mcp`; a `transform_join` controller
  turns goal and pose into `cmd_vel`. `zenoh_sub` prints a key expression's
  samples. `docs/ros2-walkthrough.md` runs both, and `make ros2-interop`
  checks them against Jazzy and Lyrical.

## [0.1.0] - 2026-11-03

### Added

- **`defmt` feature (#352)** for the embedded build: the connector's log lines
  reach `defmt` through core's `log_*!` macros.

- **First release: Zenoh links, and AimDB records as ROS 2 topics** through
  rmw_zenoh, on the `zenoh` crate (`std` feature). The `zenoh-nostd` backend
  for microcontrollers follows once zenoh-nostd is on crates.io.
- **`ZenohConnector`** for `zenoh://` links.
  - Outbound: one publisher per fixed key; a topic writer's keys are checked
    per message. A key with a wildcard fails the build.
  - Inbound: `ZenohGrammar` (`*`, `**` anywhere, `$*` within a chunk,
    verbatim `@` chunks, `{name}`/`{name..}` captures and keys) and one
    subscriber per filter of the covering set. A sample that several
    subscribers receive is ingested once per route.
  - Remote-only: the connector never receives its own publications. Deletes
    and samples on wildcard keys are dropped.
  - `with_zenoh_config` for peer mode, TLS, QUIC and the rest
    (`transport-tls`, `transport-quic`, `transport-ws`) and authentication
    (`auth-usrpwd`). Transport compression stays off; see the
    crate docs.
  - Opening the session never stalls the database: each attempt runs on a
    task of its own. Needs Tokio's multi-thread scheduler.
  - A deserializer that panics drops its sample; keys longer than the wire
    format's 65,535 bytes are refused.
- **`Ros2Connector`** for `ros2://` links, as a ROS 2 node (`Ros2Node`, with
  a namespace) in a domain (`domain_id`, else `ROS_DOMAIN_ID` read as `rcl`
  reads it, else 0; above 232 warns). Types are registered with
  `.register::<T: RosMessage>()`.
  - Outbound links are publishers: rmw_zenoh data keys, node and publisher
    liveliness tokens, and the attachment (sequence, timestamp, GID).
  - Inbound links are subscriptions: one subscriber per topic, dispatched to
    every record linked to it.
  - `Ros2LinkExt::with_depth` and `with_reliability` set the advertised QoS
    (default `KEEP_LAST` 10, `RELIABLE`, `VOLATILE`); reliability is not yet
    applied on the wire.
  - `build()` refuses an unregistered type, a non-CDR codec, a topic writer,
    a pattern, two ROS types on one topic, invalid ROS names and a bad
    `ROS_DOMAIN_ID`; a custom (de)serializer warns.
- **`zenoh.ros2(node)`**: a `Ros2Connector` on the `ZenohConnector`'s session,
  so a gateway (`zenoh://` from devices, `ros2://` to robots) keeps one
  router connection.
- Tested against an in-process router, and against Jazzy's and Lyrical's
  `rmw_zenohd` with the ROS 2 CLI in CI (`make ros2-interop`).
