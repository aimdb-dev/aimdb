<p align="center">
  <img src="assets/aimdb-logo.svg" alt="AimDB" width="340">
</p>

<p align="center"><strong>Distributed by design. Data-driven by default.</strong></p>

<p align="center">
AimDB is an embedded, in-memory database for distributed systems, from microcontrollers to the cloud.
</p>

<p align="center">
Define typed records, react to changes, and evolve data contracts without updating your entire fleet at once.
</p>

<p align="center">
  Rust · <code>no_std</code> · Tokio · Embassy · WebAssembly
</p>

<p align="center">
  <a href="https://github.com/aimdb-dev/aimdb/stargazers"><img src="https://img.shields.io/github/stars/aimdb-dev/aimdb?style=social" alt="Stars"></a>
  <a href="https://github.com/aimdb-dev/aimdb/releases"><img src="https://img.shields.io/github/v/release/aimdb-dev/aimdb" alt="Release"></a>
  <a href="https://crates.io/crates/aimdb-core"><img src="https://img.shields.io/crates/v/aimdb-core.svg" alt="crates.io"></a>
  <a href="https://www.npmjs.com/package/@aimdb/aimdb-wasm-adapter"><img src="https://img.shields.io/npm/v/@aimdb/aimdb-wasm-adapter" alt="npm"></a>
  <a href="https://github.com/aimdb-dev/aimdb/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/aimdb-dev/aimdb/ci.yml?branch=main" alt="Build"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue.svg" alt="License"></a>
</p>

<p align="center">
  <a href="https://aimdb.dev/demo">Live demo</a> ·
  <a href="#3-watch-your-fleet">CLI &amp; MCP</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="#use-it-from-your-language">Python, C++, TypeScript</a> ·
  <a href="https://github.com/aimdb-dev/aimdb/discussions">Discussions</a>
</p>

[![AimDB fleet activity showing Phone 1 switching from v2 to v1 and the hub converting 326 W to 326,000 mW](assets/live-fleet.png)](https://aimdb.dev/demo)

**[Turn your phone into a power station](https://aimdb.dev/demo)**. Select **Join with phone** and scan the QR code or open it in a new tab. Switch from v2 to v1. The station now sends watts, and the hub converts them to milliwatts.

**Let an agent watch.** Select **Connect agent** and add the read-only URL to any client that supports remote MCP over Streamable HTTP. Keep both tabs open. Anyone with the URL can read this session’s hub. Set Phone 1 to v2, send the prompt below, then switch to v1 while the agent watches.

> Watch Phone 1 while I switch versions. Use `watch_instance` with `source_versions: true` to establish a baseline and again to detect the change. Tell me how the hub handled it, then use `watch_record` to check two fresh readings from `live.1.power`.

After the agent confirms both readings, try v3. The hub rejects the unsupported version.

## The problem

- **Formats drift.** A firmware team renames a field and the dashboard goes quiet three days later.
- **Fleets never update at once.** Devices in the field run last year's firmware next to this week's release.
- **Nobody has the full picture.** Which device sends what, in which version, over which link, lives in people's heads and old wiki pages.

## Where AimDB fits

AimDB runs inside your application. Each node keeps its own records in memory. A record can hold the latest sensor reading or buffer a stream of readings for tasks to process.

For data ingestion over MQTT, keep your broker. AimDB maps incoming messages to typed records so your tasks can react to updates, transform values and publish results.

For history across restarts, opt into [SQLite persistence](aimdb-persistence-sqlite) with `.persist()`.

AimDB is especially useful when devices and services update on different schedules. If you only forward opaque messages between endpoints, an MQTT client may be enough.

## How AimDB solves it

| | What you get | Built on |
| --- | --- | --- |
| **Stable** | Rust checks local record types at compile time. For versioned contracts, the hub checks incoming schema versions at runtime. | `SchemaType`, compile-time checks |
| **Evolvable** | Old and new nodes run side by side. The hub upgrades v1 payloads to v2 on arrival and can downgrade for older peers. | `migration_chain!`, works `no_std` |
| **Observable** | Watch several AimDB instances for outages and schema changes, then inspect fresh readings from a single record. | AimX, [CLI and MCP](#3-watch-your-fleet) |
| **Coordinated** | Tasks gate their work on a shared system state without polling or hidden globals. One orchestrator writes it, every stage reads it, and `build()` rejects reads that could disagree. | `Shareable`, `.shared()`, `WaitSet` |
| **Testable before hardware** | Generate simulated readings from your contracts to test the hub and dashboard before a single board ships. | `Simulatable`, `.simulate()` |

## Quick start

### Your first typed pipeline

You need [Rust 1.98 or newer](https://rustup.rs/) with Cargo.

From a checkout of this repository, run `cargo run -p readme-quickstart` to try the [example](examples/readme-quickstart/src/main.rs).

To build it in a new project, use both AimDB crates from `main`. The typed keys and tap API below are newer than the crates.io release.

```bash
cargo new my-aimdb-app && cd my-aimdb-app
cargo add --git https://github.com/aimdb-dev/aimdb --branch main aimdb-core aimdb-tokio-adapter
cargo add tokio --features full
```

Replace `src/main.rs` with the following code.

```rust
use aimdb_core::{buffer::BufferCfg, AimDbBuilder, Name};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PowerReading {
    pub power_mw: u32,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let power = Name::<PowerReading>::new("hub.power");
    let runtime = Arc::new(TokioAdapter::new()?);
    let mut builder = AimDbBuilder::new().runtime(runtime);

    builder.configure(power, |record| {
        record
            .buffer(BufferCfg::SpmcRing { capacity: 8 })
            .source(|ctx, producer| async move {
                let time = ctx.time();
                for power_mw in [326_000, 327_000, 325_000] {
                    producer.produce(PowerReading { power_mw });
                    time.sleep_secs(1).await;
                }
            })
            // The tap's reader is subscribed during build, so the ring
            // captures the first reading.
            .tap(|ctx, mut reader| async move {
                while let Ok(sample) = reader.recv().await {
                    ctx.log()
                        .info(&format!("hub.power: {} mW", sample.value.power_mw));
                }
            });
    });

    // Build the db and drive every source/tap future until shutdown.
    builder.run().await?;
    Ok(())
}
```

Run the pipeline with `cargo run`. With the default logger, look for three readings about a second apart.

```text
[info] hub.power: 326000 mW
[info] hub.power: 327000 mW
[info] hub.power: 325000 mW
```

Press Ctrl+C to stop the pipeline. The [Rust quickstart](https://aimdb.dev/quickstart)
extends this hub to accept readings in both watts and milliwatts.

### Build with a coding agent

The [AimDB skill](skills/aimdb/SKILL.md) helps a coding agent choose a
buffer, wire a typed record and verify a migration in your own Rust project.
It works without an MCP server.

From your project root, install the [AimDB skill from Skills.sh](https://www.skills.sh/aimdb-dev/aimdb/aimdb)
and select your coding agent.

```sh
npx skills add aimdb-dev/aimdb --skill aimdb
```

Alternatively, copy the skill from a local AimDB checkout.
Choose the destination for your client.

```sh
aimdb=/path/to/aimdb
dest=.agents/skills/aimdb  # Codex
# dest=.claude/skills/aimdb  # Claude Code
mkdir -p "$dest" && cp -i "$aimdb/skills/aimdb/SKILL.md" "$dest/"
```

Start a new session and invoke `$aimdb` in Codex or `/aimdb` in Claude Code.
Try this request with an existing temperature sensor.

> Add an AimDB record for the latest temperature. Show how a slow dashboard
> catches up after two readings and run a test that verifies the final value.

### Build a weather station

[`aimdb-weather-mesh`](https://github.com/aimdb-dev/aimdb-weather-mesh) provides station templates for publishing weather readings over MQTT. The hub calculates the dew point for each station and serves it over AimX.

[Usage guide](docs/aimdb-usage-guide.md)

## Under the hood

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/aimdb-architecture-dark.svg">
    <img src="assets/aimdb-architecture-light.svg" alt="AimDB architecture: inbound connectors push into typed records, outbound connectors pull from the same buffers, and the aimdb CLI and MCP server reach every record through one AimX server" width="900">
  </picture>
</p>

- **The Rust type is the contract.** No IDL, no schema registry. CI cross-compiles the same contracts from Cortex-M to WASM. → [Data contracts](https://aimdb.dev/blog/data-contracts-deep-dive)
- **Buffers decide how data moves.** SPMC Ring for streams and commands, SingleLatest for state, Mailbox for latest-wins work. Zero allocations per message, [measured](aimdb-bench/data/baselines). → [Buffers](aimdb-core/README.md#buffer-types)

## See it in three steps

### 1. Define the fleet's contracts once

One `no_std` crate holds every contract and record key. Stations, hub and dashboard all compile against it, so Rust checks their use of the shared types at compile time.

```rust,ignore
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TemperatureV2 {
    pub celsius: f32,
    pub timestamp: u64,
}

impl SchemaType for TemperatureV2 {
    const NAME: &'static str = "temperature";
    const VERSION: u32 = 2;
}

#[derive(RecordKey, Clone, Copy, PartialEq, Eq, Debug)]
#[record_key(contract = TemperatureV2, prefix = "temp.")]
pub enum TempKey {
    #[key = "alpha"]
    #[link_address = "mqtt://sensors/alpha/temperature"]
    Alpha,
    #[key = "beta"]
    #[link_address = "mqtt://sensors/beta/temperature"]
    Beta,
}
```

### 2. Evolve a contract without a flag day

v1 stations sent `temp` plus a `unit`. v2 sends `celsius`. Write the step once:

```rust,ignore
impl MigrationStep for TemperatureV1ToV2 {
    type Older = TemperatureV1;
    type Newer = TemperatureV2;
    const FROM_VERSION: u32 = 1;
    const TO_VERSION: u32 = 2;

    fn up(v1: TemperatureV1) -> Result<TemperatureV2, MigrationError> {
        let celsius = match v1.unit.as_str() {
            "F" => (v1.temp - 32.0) * 5.0 / 9.0,
            "K" => v1.temp - 273.15,
            "C" => v1.temp,
            _ => return Err(MigrationError::ConversionFailed("unknown temperature unit")),
        };
        Ok(TemperatureV2 { celsius, timestamp: v1.timestamp })
    }

    fn down(v2: TemperatureV2) -> Result<TemperatureV1, MigrationError> {
        Ok(TemperatureV1::new(v2.celsius, v2.timestamp, "C"))
    }
}

migration_chain! {
    type Current = TemperatureV2;
    steps { TemperatureV1ToV2: TemperatureV1 => TemperatureV2 }
}
```

The compiler checks that the migration steps form a chain. CI builds a [similar chain for Cortex-M](tools/embedded-check-fixture/src/contracts.rs).

### 3. Watch your fleet

[Watch the 60-second teaser](https://aimdb.dev/film/AimDB-launch.mp4). An operator upgrades Alpha to v2 while a read-only agent monitors four local AimDB instances. The agent detects the restart and schema change, then verifies that Alpha and the hub report the same sample ID and value.

In the [interactive browser demo](https://aimdb.dev/demo), one hub tracks which schema version each station sends.

To try the [CLI](tools/aimdb-cli/) locally, run these commands from the repository root on Linux or macOS.
The `transport-tcp` feature enables the `tcp://` endpoints used below.

```bash
cargo install --locked --path tools/aimdb-cli --features transport-tcp
cargo run -p remote-access-demo --bin server
```

For your own application, [`aimdb run`](tools/aimdb-cli/#run) can launch a local Cargo project or a Git repository.

In a second terminal, discover local AimX sockets and wait for two new readings.

```bash
aimdb instance list
aimdb --connect unix:///tmp/aimdb-demo.sock watch record server::Temperature --new --count 2 --timeout 15
```

For stations on different hosts, supply their AimX endpoints explicitly. Replace the example addresses with your own, or use [saved targets](tools/aimdb-cli/#saved-targets) such as `@alpha` and `@beta`.

```bash
aimdb watch instance tcp://alpha.local:7001 tcp://beta.local:7001 --timeout 30
```

You can use any AI provider through a client that supports local MCP servers over stdio. Configure the client to run `aimdb` with the argument `mcp`. The [AimDB MCP server](tools/aimdb-mcp/) is read-only by default.

| Client | Setup |
| --- | --- |
| Claude Code | `aimdb mcp install --claude-code` |
| Codex | `codex mcp add aimdb -- aimdb mcp` |
| VS Code | [Configure the workspace MCP server](tools/aimdb-mcp/README.md#vs-code-configuration) |

Start a new session and try this prompt with your own endpoints.

> Use `watch_instance` on `tcp://alpha.local:7001` and `tcp://beta.local:7001` to establish a baseline. Watch both for 30 seconds. Report any reachability or schema changes, including the previous and current versions.

## Coordinate tasks with a shared state

A dosing pump must be primed before it doses. An orchestrator primes it and retries on timeout. The system state is an ordinary record, and the dose task reads it without being triggered by it:

<details>
<summary>Show the Rust configuration and run the example</summary>

```rust,ignore
// The public state: one writer, one current value, readable by other stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Shareable)]
enum SysState { Priming, Ready, Fault }
impl SchemaType for SysState { const NAME: &'static str = "sys_state"; }

const SYS_STATE: Key<SysState> = Key::new("sys.state");

b.configure(SYS_STATE, |r| {
    r.buffer(BufferCfg::SingleLatest)
        .single_writer()
        .transform(CTL_CMD, |t| t.map(|c| Some(state_of(c.phase))));
});

// Triggered by dose requests only. A rejection is a reply, not a dropped request.
b.configure(DOSE_RESULT, |r| {
    r.buffer(RING).transform(DOSE_REQUEST, |t| {
        t.shared(SYS_STATE).map(|req, state| {
            Some(match admit(state.latest().map(|s| s.value)) {
                Ok(()) => DoseResult::Dosed { id: req.id, ml: req.ml },
                Err(reason) => DoseResult::Rejected { id: req.id, reason },
            })
        })
    });
});
```

`build()` fails unless the shared record exists, is `SingleLatest` and has a single writer. It also fails when a stage reads two records derived from the same command, which could come from different writes (read skew). The orchestrator waits for the pump's reply or its deadline with `WaitSet` and `Deadline`, and its policy is pure functions you test without a runtime. It all builds for `no_std` with `alloc`, from Cortex-M to WASM.

```bash
cargo run -p hello-orchestration
```

→ [`hello-orchestration`](examples/hello-orchestration)

</details>

## Use it from your language

| Language | How | Where |
| --- | --- | --- |
| **Rust** | Native: `aimdb-core` plus a runtime adapter (Tokio, Embassy, WASM) | [crates.io](https://crates.io/crates/aimdb-core) |
| **Python** | pyo3 bindings | [`weather-station-py`](https://github.com/aimdb-dev/aimdb-weather-mesh) |
| **C / C++** | C ABI | [`weather-station-cpp`](https://github.com/aimdb-dev/aimdb-weather-mesh) |
| **TypeScript / browser** | `npm i @aimdb/aimdb-wasm-adapter` | [npm](https://www.npmjs.com/package/@aimdb/aimdb-wasm-adapter) |

## Runs where your data is

| Tier | Runtime | Adapter | Footprint |
| --- | --- | --- | --- |
| Microcontrollers (Cortex-M) | Embassy, `no_std` | `aimdb-embassy-adapter` | ~50 KB+ |
| Edge gateways (Linux, RPi) | Tokio | `aimdb-tokio-adapter` | ~10 MB+ |
| Containers / Kubernetes | Tokio | `aimdb-tokio-adapter` | ~10 MB+ |
| Browser | WASM | `aimdb-wasm-adapter` | ~2 MB+ |

**Connectors today:** MQTT · KNX · Zenoh and ROS 2 · WebSocket · TCP · Serial · Unix sockets. Kafka and Modbus are planned. A new connector is one trait impl.

## Proven in the open

- **Migrations are tested both ways.** [Round-trip tests](aimdb-data-contracts/tests/migration_roundtrip.rs) cover upgrade and downgrade across multi-step chains.
- **Same behaviour on every runtime.** A [shared conformance suite](aimdb-core/src/buffer/test_support.rs) runs every buffer on Tokio, Embassy and WASM.
- **Performance is measured.** Per-message [allocation baselines](aimdb-bench/data/baselines) for Tokio, Embassy and WASM are committed to the repo.

## Contributing

Good first issues are sized for a few hours and come with file pointers and acceptance criteria: [see the list](https://github.com/aimdb-dev/aimdb/labels/good%20first%20issue). Comment on an issue to take it; we respond within a day.

Using AimDB somewhere? [Tell us about it](https://github.com/aimdb-dev/aimdb/discussions). We'd love to feature your project.

Questions and ideas: [Discussions](https://github.com/aimdb-dev/aimdb/discussions) · Build and style rules: [CONTRIBUTING.md](CONTRIBUTING.md) · Release notes: [newsletter](https://buttondown.com/aimdb)

## License

[Apache 2.0](LICENSE)

---

<p align="center"><strong>Distributed by design. Data-driven by default.</strong></p>
