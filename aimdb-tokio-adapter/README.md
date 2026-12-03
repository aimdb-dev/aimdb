# aimdb-tokio-adapter

Tokio async runtime adapter for AimDB in standard library environments.

## Quick Start

Add the adapter to your application's dependencies:

```toml
[dependencies]
aimdb-core = "3.0"
aimdb-tokio-adapter = "0.8"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The [workspace quickstart](../examples/readme-quickstart/src/main.rs) shows a
complete application. It passes `Arc::new(TokioAdapter::new()?)` to
`AimDbBuilder::runtime()`, configures a record using a typed `Name<T>` and
`TokioRecordRegistrarExt::buffer()`, and runs the database with
`builder.run().await?`. Run the example from the workspace with
`cargo run -p readme-quickstart`.

Use `let (db, runner) = builder.build().await?;` when the application needs the
database handle separately from the task runner. Await `runner.run()` to drive
registered sources, taps, transforms, and connectors, or hand it to Tokio with
`tokio::spawn(runner.run())`. The adapter works on both Tokio's multithreaded
runtime and `#[tokio::main(flavor = "current_thread")]`.

## Runtime Capabilities

`TokioAdapter` implements [`aimdb_core::RuntimeOps`](../aimdb-core/src/executor.rs).
It provides the runtime name, creates the per-instance clock, sleeps through
`tokio::time`, and supplies application logging. Portable record callbacks use
`ctx.time()` and `ctx.log()` through
[`RuntimeContext`](../aimdb-core/src/context.rs). For example, a source can call
`ctx.time().sleep_secs(1).await` between writes.

The logger for `ctx.log()` forwards to the application's `log` backend when
one is configured. When no backend is configured, or the backend's level is
`Off`, it falls back to printing info and warn messages to standard output and
error messages to standard error; debug messages are dropped. The
adapter's `tracing` and `log` Cargo features enable the corresponding
destinations for adapter operational events. The application installs the
backend and controls its filtering.

## Features

| Feature | What it enables |
| --- | --- |
| `std`, `tokio-runtime` | Default features for standard library and Tokio support |
| `net` | Tokio TCP and UDP transports for connectors |
| `embedded-io` | Embedded I/O traits on the Tokio network streams |
| `observability` | Buffer metrics and stage profiling through AimDB core |
| `tracing`, `log` | Operational event destinations |
| `test-utils` | Core test helpers |

## Testing and Examples

- Run `cargo test -p aimdb-tokio-adapter` from the workspace.
- Generate API docs with `cargo doc -p aimdb-tokio-adapter --open`.
- See the [MQTT demo](../examples/tokio-mqtt-connector-demo), [remote access demo](../examples/remote-access-demo), and [synchronous API demo](../examples/sync-api-demo) for complete applications.

## License

See [LICENSE](../LICENSE).
