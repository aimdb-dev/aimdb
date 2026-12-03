# aimdb-embassy-adapter

Embassy async runtime adapter for AimDB in embedded `no_std` environments.

## Quick Start

Add the adapter to your firmware's dependencies:

```toml
[dependencies]
aimdb-core = { version = "3.0", default-features = false, features = ["alloc"] }
aimdb-embassy-adapter = { version = "0.8", features = ["embassy-runtime"] }
```

Select your board's Embassy HAL, executor, and time driver in the application.
Initialize the allocator before building AimDB. The
[Embassy MQTT demo](../examples/embassy-mqtt-connector-demo) shows a complete
setup, including [board initialization](../examples/embassy-mqtt-connector-demo/src/board.rs).

Pass `alloc::sync::Arc::new(EmbassyAdapter::new())` to
`AimDbBuilder::runtime()`. Configure records with a typed `Name<T>` or a
contract key, then use `EmbassyRecordRegistrarExt::buffer()` with
`BufferCfg::SpmcRing`, `BufferCfg::SingleLatest`, or `BufferCfg::Mailbox`.

If the application needs the database handle, call
`let (db, runner) = builder.build().await?;` and drive `runner.run()` on the
Embassy executor. The MQTT example does this from an Embassy task. For an
application that only needs to drive the registered work,
`builder.run().await?` combines those two steps.

## Runtime Capabilities

`EmbassyAdapter` implements [`aimdb_core::RuntimeOps`](../aimdb-core/src/executor.rs)
with the `embassy-time` feature. It creates the database's monotonic clock,
sleeps through `embassy_time::Timer`, and routes application logging to
`defmt`. Use `ctx.time()` and `ctx.log()` from
[`RuntimeContext`](../aimdb-core/src/context.rs) in portable record callbacks.

Supply a defmt logger in the firmware, such as `defmt-rtt` with `probe-rs`.
The adapter's `defmt`, `tracing`, and `log` features select destinations
for operational events such as subscriber slot exhaustion.

## Features

| Feature | What it enables |
| --- | --- |
| `alloc` | Default feature for heap-backed readers |
| `embassy-runtime` | Embassy executor, time, and synchronization |
| `embassy-executor` | Embassy executor support only |
| `embassy-sync` | Embassy buffer implementations |
| `embassy-time` | Clock, timer, and `RuntimeOps` support |
| `embassy-net-support` | Embassy network stack only, without connector transports |
| `net` | Network transports for connectors |
| `connectors`, `connector-io` | Connector support and I/O such as UART |
| `observability` | Buffer metrics and stage profiling |
| `defmt`, `tracing`, `log` | Operational event destinations |

## Testing and Examples

- Run the workspace's cross-compilation checks with `make test-embedded`.
- Generate API docs with `cargo doc -p aimdb-embassy-adapter --open`.
- See the [MQTT](../examples/embassy-mqtt-connector-demo), [KNX](../examples/embassy-knx-connector-demo), and [serial](../examples/embassy-serial-connector-demo) demos for firmware examples.

Choose buffer capacities that fit your device's heap and monitor the size
of executor tasks, including their async stacks, on the target board.

## License

See [LICENSE](../LICENSE).
