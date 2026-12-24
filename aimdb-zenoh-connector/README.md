# aimdb-zenoh-connector

Zenoh connector for AimDB, with an rmw_zenoh-compatible ROS 2 profile:
`zenoh://` links for plain Zenoh, and `ros2://` links that make AimDB records
ROS 2 topics. No ROS installation is needed on the AimDB side, only a Zenoh
router such as `rmw_zenohd`.

## Installation

```toml
[dependencies]
aimdb-zenoh-connector = { version = "0.2", features = ["std"] }
# ROS 2 message types: #[derive(RosMessage)]
aimdb-data-contracts = { version = "0.4", features = ["ros2"] }
```

| Feature | What it adds |
|---|---|
| `std` | The `zenoh` crate backend: `zenoh://` and `ros2://`, over TCP and UDP |
| `transport-tls`, `transport-quic`, `transport-ws` | Further Zenoh transports for `with_zenoh_config` |
| `auth-usrpwd` | Zenoh user/password authentication; without it `transport/auth/usrpwd` in a config is ignored. Pubkey auth is left out: it pulls in `rsa` (RUSTSEC-2023-0071); use mutual TLS instead |
| `tracing`, `log` | Logging through aimdb-core's facade |
| `embedded` | Reserved for the `zenoh-nostd` backend, which follows once zenoh-nostd is on crates.io |

The `std` backend needs Tokio's multi-thread scheduler (one worker thread is
enough); `build()` fails on the current-thread scheduler.

## ROS 2 topics

A ROS message is a struct with the `.msg`'s fields, in order, and one derive.
Copy the type hash from `ros2 topic info -v` on the robot.

```rust,ignore
use aimdb_data_contracts::{LinkableRegistrarExt, RosMessage};
use aimdb_zenoh_connector::{Ros2Connector, Ros2Node};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, RosMessage)]
#[ros(type = "cell_msgs/msg/SpindleCommand", hash = "RIHS01_<64 hex>")]
pub struct SpindleCommand {
    pub rpm: f64,
    pub enabled: bool,
}

let ros2 = Ros2Connector::new("tcp/192.168.10.5:7447",
        Ros2Node::new("cell4_gateway").namespace("/cell4"))
    .domain_id(7)                              // else ROS_DOMAIN_ID, else 0
    .register::<Temperature>()
    .register::<SpindleCommand>();

let mut builder = AimDbBuilder::new().runtime(runtime).with_connector(ros2);
let record_1 = aimdb_data_contracts::Key::<Temperature>::new("cell4.temperature");
builder.configure(record_1, |reg| {
    reg.buffer(BufferCfg::SpmcRing { capacity: 16 })
        .linked_to("ros2://cell4/temperature");     // a ROS publisher
});
let record_2 = aimdb_data_contracts::Key::<SpindleCommand>::new("cell4.spindle.cmd");
builder.configure(record_2, |reg| {
    reg.buffer(BufferCfg::Mailbox)
        .linked_from("ros2://cell4/spindle_cmd");   // a ROS subscription
});
```

- A `ros2://` URL names a fully qualified topic: `ros2://cell4/temperature` is
  `/cell4/temperature`. The node's namespace sets its identity, not its topics.
- Each link advertises `KEEP_LAST` 10, `RELIABLE`, `VOLATILE`. Override per link
  with `Ros2LinkExt`:

  ```rust,ignore
  reg.link_to("ros2://cell4/temperature")
      .with_link_codec(link_codecs::Default)
      .with_depth(1)
      .with_reliability(Reliability::BestEffort)
      .finish();
  ```

- `build()` fails for a type that is not registered, a codec other than CDR,
  a topic writer, a `{…}` pattern, two ROS types on one topic, and an invalid
  ROS name or `ROS_DOMAIN_ID`. A domain above 232 warns.

See [AimDB and ROS 2](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-and-ros2.md) for the type mapping, the
gateway pattern and how to check the result with the ROS 2 CLI.

## Plain Zenoh

```rust,ignore
use aimdb_zenoh_connector::ZenohConnector;

let zenoh = ZenohConnector::new("tcp/192.168.10.5:7447");
builder.with_connector(zenoh);

let record_3 = aimdb_data_contracts::Key::<MachineState>::new("cell4.state");
builder.configure(record_3, |reg| {
    reg.buffer(BufferCfg::SingleLatest)
        .linked_to_with("zenoh://aimdb/cell4/state", Postcard::<128>);
});
let record_4 = aimdb_core::Name::<MachineState>::new("cells.state");
builder.configure(record_4, |reg| {
    reg.buffer(BufferCfg::SpmcRing { capacity: 64 })
        .link_from("zenoh://aimdb/{cell}/state")      // every cell
        .key("cell", 64)                              // a KeyId per cell
        .with_match_deserializer(|_ctx, m, bytes| decode(m.get("cell"), bytes))
        .finish();
});
```

- Inbound keys follow Zenoh's rules: `*` one chunk, `**` any number, `$*` within
  a chunk; `{name}` and `{name..}` capture whole chunks. A sample is ingested
  once per route, even when several subscriptions receive it.
- Subscriptions and publications are remote-only: the connector never receives
  its own puts. Deletes and samples on wildcard keys are dropped.
- `with_zenoh_config(zenoh::Config)` starts from your own Zenoh configuration:
  peer mode, TLS, QUIC, access control.

### Versions and stored values

Two options, both experimental:

```rust,ignore
use aimdb_zenoh_connector::{ZenohInboundExt, ZenohLinkExt};

InboundLink::<Power>::new("zenoh://plant/alpha/power")
    .with_link_codec(Json)
    .with_version_in_encoding()   // application/json;power@1
    .accepts_from::<1>()          // older versions are converted
    .with_stored_value()          // query the key once at startup
```

- `with_version_in_encoding` puts the contract's name and version into the
  Zenoh encoding, in both directions, and leaves the payload to the value.
  Any Zenoh peer can do the same. Zenoh's storages keep the encoding; they
  drop attachments. Without it, `EnvelopeCarrier::Inline` puts a header in
  front of the payload, which only AimDB reads.
- `with_stored_value` starts the record with what a Zenoh storage holds. A
  live value that arrives first wins. AimDB stamps a stored value on arrival,
  so it looks newer than it is. Do not use the option for commands: the last
  one would run again on every start.
- Links that can receive the same sample must agree on both options, or
  `build()` fails.

## Both on one session

A gateway bridges devices on plain Zenoh to ROS 2. Derive the ROS view from
the Zenoh connector so both share one router connection, and register both
on the same `AimDbBuilder`:

```rust,ignore
let zenoh = ZenohConnector::new("tcp/192.168.10.5:7447");
let ros2 = zenoh.ros2(Ros2Node::new("cell4_gateway")).register::<Temperature>();
let mut builder = AimDbBuilder::new().runtime(runtime)
    .with_connector(zenoh)
    .with_connector(ros2);

let record_5 = aimdb_data_contracts::Key::<Temperature>::new("cell4.temperature");
builder.configure(record_5, |reg| {
    reg.buffer(BufferCfg::SpmcRing { capacity: 16 })
        .linked_from("zenoh://cell4/probe/temperature")
        .linked_to("ros2://cell4/temperature");
});
```

## Limits

- **Reliability is advertised, not applied.** A `BEST_EFFORT` link says so in
  its token but is sent on Zenoh's default reliable path, because zenoh 1.10's
  publisher reliability is still an unstable API.
- **No services, actions or `TRANSIENT_LOCAL`** yet.
- **Deserializers run on Zenoh's receive thread.** A slow one delays every
  subscription on the session; one that panics drops its sample, logged.
- **Keys are at most 65,535 bytes**, the Zenoh wire format's limit: a longer
  fixed key fails the build, a longer written key is skipped.
- **An inner `**` is exposed to
  [zenoh#2836](https://github.com/eclipse-zenoh/zenoh/issues/2836).** Zenoh
  checks each delivered sample against every subscription with `intersects`,
  which recurses once per chunk under a `**` that more chunks follow. On an
  inbound link such as `zenoh://site/{path..}/state`, one sample with a long
  matching key (about 64 KB) overflows a stack and aborts the process. A `**`
  or `{name..}` at the end of a link is not affected.
- **Transport compression stays off.** zenoh 1.10.1 decompresses through
  `lz4_flex` 0.10.0, which has RUSTSEC-2026-0041; this crate never enables it.
  An application whose own dependencies enable `zenoh`'s compression, for
  example `zenoh` with default features, compiles that path in.

## Testing

```text
cargo test -p aimdb-zenoh-connector --features std   # includes an in-process router
make ros2-interop DISTRO=lyrical                      # against real ROS 2, in Docker
```

## Examples

| Example | What it shows |
|---|---|
| `ros2_talker`, `ros2_listener` | A ROS publisher and a ROS subscription |
| [`ros2_gateway`](examples/ros2_gateway.rs) | `geometry_msgs/Twist` from `/cmd_vel` kept as a record, republished as JSON on plain Zenoh on the same session, watched with `aimdb watch` |
| [`turtlesim_mcp`](examples/turtlesim_mcp.rs) | turtlesim driven by goals written over AimX, for example by Claude through `aimdb-mcp`; an AimDB controller turns goal and pose into `cmd_vel` |
| [`stored_versions`](examples/stored_versions.rs) | A hub that starts with stored values, written in several versions by plain Zenoh stations |
| [`zenoh_sub`](examples/zenoh_sub.rs) | Prints the samples on a key expression, a stand-in for `z_sub` |

[The ROS 2 walkthrough](https://github.com/aimdb-dev/aimdb/blob/main/docs/ros2-walkthrough.md)
runs the gateway and the turtle step by step; `make ros2-interop` checks it.

Design: [053 — Zenoh connector](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/053-zenoh-connector.md).
