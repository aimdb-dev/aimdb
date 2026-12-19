---
name: aimdb
description: Build, migrate, or debug AimDB applications in Rust. Use when integrating AimDB records, buffers, connectors or versioned contracts on Tokio, Embassy or browser WASM, or inspecting an AimDB instance with MCP. Skip unrelated database and MCP tasks.
---

# AimDB

## Match the application first

Inspect the project's manifests and lockfile. Use `cargo tree -e features`
for the relevant package and target to identify the actual adapter, features
and duplicate AimDB dependencies. Preserve the project's dependency source.
Types from two copies of aimdb-core can look identical and still fail trait
bounds. Align the sources before writing an adapter to fix that error.

Use a matching local checkout when available. Otherwise read the relevant
files at `https://github.com/aimdb-dev/aimdb/blob/REV/PATH`, replacing REV
with the resolved Git commit and PATH with a path below. For published
crates, check their versioned source and docs.rs API. Examples on main can
use APIs missing from a release. For a new Git-based project, resolve one
commit and use the same `rev` for all AimDB crates.

Start with `docs/aimdb-usage-guide.md` and the closest working example.
Check its Cargo.toml as well as its source. Use `docs/knowledge/index.md`
to locate concepts and confirm details in the implementing crate.

| Task | Starting point |
| --- | --- |
| Local Tokio pipeline | `examples/readme-quickstart/src/main.rs` |
| Slow readers and current state | `examples/hello-single-latest-async/src/main.rs` |
| MQTT between devices and a gateway | `examples/embassy-mqtt-connector-demo`, `examples/tokio-mqtt-connector-demo` and their shared `examples/mqtt-connector-demo-common` |
| Browser | `aimdb-wasm-adapter/README.md` and `aimdb-wasm-adapter/tests` |
| Remote inspection | `examples/remote-access-demo` and the root README section “Watch your fleet” |

## Trace one reading

Identify the writer, readers, units, version and process owning each record.
For example, decide whether a power dashboard can miss intermediate readings
before choosing its buffer.

- Reuse a typed `Name<T>` for local data or `Key<T>` for a shared contract.
  For `Key<T>`, check the `aimdb-core` feature of `aimdb-data-contracts`.
  Keep schema and conversions with the shared type. Keep addresses, secrets
  and board configuration in deployment code.
- Use `SingleLatest` for current state. Use `SpmcRing` for bounded history
  and handle lag explicitly. A bounded ring cannot promise lossless delivery
  to a stalled reader.
- Register one producer. For interchangeable hardware and simulation, select
  the source at compile time. Use a tap for side effects and a transform for
  derived records. Prefer the connector's inbound or outbound link over a
  hand-written polling loop.
- Drive the runtime. In the Tokio example, `builder.run().await` drives the
  registered work. If retaining a handle via `build()`, also drive the runner.
  For Embassy, check the board target, static capacities and no_std feature
  graph. For browser WASM, check the wasm32 build and exercise the browser
  runtime separately from host tests.

## Evolve a contract

Locate the incoming version on the wire or in the route configuration.
Check the carrier and codec at both ends. Never infer units from magnitude.
Declare the oldest accepted version and implement the conversion where
the incoming reading enters the current schema. Check numeric bounds
and specify rounding for any reverse conversion.

For a watts-to-milliwatts change, exercise these cases with the real codec.

| Input | Expected result for a v2 receiver supporting v1 and v2 |
| --- | --- |
| v1, 326 W | Migrate once to 326000 mW |
| v2, 326000 mW | Accept unchanged |
| Unsupported v3 | Reject without replacing the last good value |

Also exercise malformed payloads and overflow for the chosen numeric type.
If a sample disappears, inspect the route's admission result before
debugging subscribers.

## Inspect and verify

For a local instance check the installed CLI's `aimdb mcp --help` and
the README for its transport and client setup. Use an existing connection
when possible. The hosted demo at https://aimdb.dev/demo is separate.
With the shared endpoint `https://aimdb.dev/mcp`, call `connect_demo` with
the current tab's code. A tab-specific endpoint already selects the hub.
Keep the tab open and keep session codes and private URLs out of reports.

Discover available tools. With read access, use `list_records` to identify
the record and `get_record` to read it. For the browser tour, send a reading
first and inspect `live.here.power`. Compare two fresh sequence numbers
or timestamps and values. Where available, correlate the inbound route's
`stats.last_admission` with the sample. A source version change alone
doesn't prove a migration. Report missing evidence explicitly.

Run the relevant target checks and tests. Verify delivery through a real
reader. For multi-peer changes, exercise a disconnect and recovery when
safe in a test setup. Record untested hardware or transports. See
`docs/aimdb-agent-checklist.md` for deeper checks.

For a reproducible upstream problem, offer a minimal issue draft with
crate revisions, target, features, steps, expected and observed values,
and sanitized logs. Use https://github.com/aimdb-dev/aimdb/issues/new/choose
if the user wants to file it.
