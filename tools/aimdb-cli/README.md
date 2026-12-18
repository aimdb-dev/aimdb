# AimDB CLI

Command-line interface for introspecting and managing running AimDB instances.

## Overview

The AimDB CLI is a thin client over the AimX remote access protocol, providing intuitive commands for:
- Discovering running AimDB instances
- Listing and inspecting records
- Getting current record values
- Watching record values, instance reachability and declared schema changes
- Setting writable record values

## Installation

Prebuilt, on Linux (x86_64, arm64, armv7 such as a Raspberry Pi 2 or later;
glibc 2.28 or later) and macOS:

```bash
curl -fsSL https://aimdb.dev/install | sh
```

The [script](../../scripts/install.sh) installs this release's `aimdb` into
`$CARGO_HOME/bin` (`~/.cargo/bin`) after checking its SHA-256 checksum, and
needs no sudo. If Rust is missing it asks to install it through rustup, since
`aimdb run --git` builds fleets from source; with rustup present it only adds
the pinned toolchain and leaves your default alone. Pass flags through `sh`:

```bash
curl -fsSL https://aimdb.dev/install | sh -s -- --yes      # no questions (CI, containers)
curl -fsSL https://aimdb.dev/install | sh -s -- --no-rust  # only the CLI
```

A specific release's script is at
`https://github.com/aimdb-dev/aimdb/releases/download/aimdb-cli-vX.Y.Z/install.sh`.

Build from source:

```bash
cd /aimdb
cargo build --release -p aimdb-cli
```

The binary will be available at `target/release/aimdb`.

## Quick Start

### 1. Discover Running Instances

```bash
aimdb instance list
```

Example output:
```
┌──────────────────────┬────────────────┬──────────┬─────────────┬──────────┬───────────────┐
│ Socket Path          │ Server Version │ Protocol │ Permissions │ Writable │ Authenticated │
├──────────────────────┼────────────────┼──────────┼─────────────┼──────────┼───────────────┤
│ /tmp/aimdb-demo.sock │ aimdb          │ 1.0      │ 2           │ 0        │ no            │
└──────────────────────┴────────────────┴──────────┴─────────────┴──────────┴───────────────┘
```

### 2. List All Records

```bash
aimdb record list
```

Example output:
```
┌─────────────────────┬─────────────────────┬────────────────────────────────────────────┬────────────────┬───────────────┬───────────┬───────────┬──────────┬────────┐
│ Key                 │ Name                │ Type ID                                    │ Schema         │ Buffer Type   │ Producers │ Consumers │ Writable │ Signal │
├─────────────────────┼─────────────────────┼────────────────────────────────────────────┼────────────────┼───────────────┼───────────┼───────────┼──────────┼────────┤
│ server::Temperature │ server::Temperature │ TypeId(0xaee15e261d918c67cee5a96c2f604ce0) │ temperature v2 │ single_latest │ 1         │ 2         │ no       │ -      │
├─────────────────────┼─────────────────────┼────────────────────────────────────────────┼────────────────┼───────────────┼───────────┼───────────┼──────────┼────────┤
│ server::Config      │ server::Config      │ TypeId(0xc2af5c8376864a24e916c87f88505fac) │ -              │ mailbox       │ 0         │ 3         │ yes      │ -      │
└─────────────────────┴─────────────────────┴────────────────────────────────────────────┴────────────────┴───────────────┴───────────┴───────────┴──────────┴────────┘
```

`Key` is the record key that `aimdb record get`, `aimdb record set` and
`aimdb watch` take; `Name` is the record's Rust type name, which can differ
from the key. `Schema` is the record's declared data contract (`name vN`), or
`-` when the record was configured without one. `--format json` carries it as
`schema_type` / `schema_version`.

### 3. Get Current Record Value

```bash
aimdb record get server::Temperature
```

Example output:
```json
{
  "celsius": 23.5,
  "sensor_id": "sensor-001",
  "timestamp": 1730379296
}
```

### 4. Watch a Record for Live Updates

```bash
aimdb watch server::Temperature
```

Example output:
```
📡 Watching record: server::Temperature (subscription: sub-123)
Press Ctrl+C to stop

2025-11-02 10:30:45.123 | seq:42 | {"celsius":23.5,"sensor_id":"sensor-001","timestamp":1730379296}
2025-11-02 10:30:47.456 | seq:43 | {"celsius":23.6,"sensor_id":"sensor-001","timestamp":1730379298}
2025-11-02 10:30:49.789 | seq:44 | {"celsius":23.7,"sensor_id":"sensor-001","timestamp":1730379300}
^C
✅ Stopped watching
```

### 5. Set a Writable Record

```bash
aimdb record set server::Config '{"log_level":"debug","max_connections":100}'
```

## Command Reference

### Run

`aimdb run` fetches, builds and runs an AimDB application in the
foreground, from a Git repository or a local Cargo project:

```text
aimdb run --git <URL> [--tag <TAG> | --rev <COMMIT>] [--bin <NAME>] [--release] [--yes] [-- <APP_ARGS>...]
aimdb run --path <DIRECTORY> [--bin <NAME>] [--release] [-- <APP_ARGS>...]
```

```bash
# Launch the application
aimdb run --git https://github.com/aimdb-dev/aimdb-demo

# In another terminal, see its instances
aimdb instance list

# Or let an agent see them, through the read-only MCP server
codex mcp add aimdb -- aimdb mcp
```

Prerequisites: `git` and `cargo` on `PATH`. The project's own
`rust-toolchain.toml` and `.cargo/config.toml` apply, as they do for
`cargo build` in that directory.

- **Source.** Give exactly one of `--git` or `--path`. Without `--tag` or
  `--rev`, `--git` takes the repository's default branch. `--rev` takes a
  full or abbreviated commit hash. The checkout and its build live under
  `$AIMDB_CACHE_DIR/run` (default `$XDG_CACHE_HOME/aimdb` or
  `~/.cache/aimdb`, `%LOCALAPPDATA%\aimdb` on Windows), one per repository
  URL, so later runs rebuild only what changed. Avoid running the same
  repository twice at once; the two runs share a checkout.
- **Binary.** The binary is chosen as `cargo run` chooses: `--bin`, else the
  package's `default-run`, else the only binary. In a workspace root, the
  default members' binaries count. Anything else is an error that lists the
  binaries.
- **The application.** Everything after `--` reaches the application
  unchanged. It runs in the current directory with this terminal's stdin,
  stdout and stderr. On Unix it replaces the `aimdb` process, so Ctrl+C and
  other signals go straight to it, and its exit status is the command's.
  Before that, `aimdb run` writes its own messages to stderr and fails with
  the [exit codes](#exit-codes) below: 1 for a declined prompt or a failed
  build, 2 for a missing project, an unclear binary or an unknown revision,
  and 3 for a failed fetch or a missing `git` or `cargo`.

**Trust.** Building a project runs its build scripts and procedural macros
with your permissions, and then runs the program: trust code from `--git` as
you would any program you download and execute. Before building,
`aimdb run --git` prints the repository and the exact commit and asks
`Build and run it? [y/N]`. Anything but `y`/`yes`, including end of input, stops it with
nothing built. `--yes` skips the question; use it only for repositories you
trust, ideally pinned with `--rev`. `--path` does not ask: it builds the
directory you name.

### MCP

`aimdb mcp` serves the MCP server over stdio, the same server as `aimdb-mcp`:

```bash
aimdb mcp                      # read-only tools
aimdb mcp --allow-writes       # also set_record and the reset tools
aimdb mcp install --claude-code  # .mcp.json in this directory
aimdb mcp --allow-writes install --claude-code --dry-run
```

`install` writes an `aimdb` entry that runs this binary with `mcp` and the
flags given before `install`. Other servers in the file are kept, and the
file is replaced atomically. `--connect` is written only when given on the
command line, never taken from `AIMDB_CONNECT`. `--dry-run` prints only the
`aimdb` entry. A symlinked config is refused; pass `--path` with the file it
points to. Other MCP clients (Claude Desktop, VS Code, …) are configured by
hand; see the `aimdb-mcp` README.

All commands accept a global `--connect <ENDPOINT>` flag to choose the target
instance (see [Connecting to an Instance](#connecting-to-an-instance)). When
omitted, the CLI reads the `AIMDB_CONNECT` env var, then falls back to UDS
auto-discovery. `instance list` is discovery-only and ignores `--connect`.

`--request-timeout <SECS>` (global, default 5) bounds each reply after the
handshake, so a hung instance or a link that dropped without closing fails
with exit code 3 instead of hanging the command. It does not limit how long
`watch` waits for updates; that is `watch --timeout`.

### Instance Commands

#### `instance list`
List all running AimDB instances by scanning for Unix domain socket files.

```bash
aimdb instance list [--format <FORMAT>]
```

Options:
- `-f, --format <FORMAT>`: Output format (table, json, json-compact, yaml)

#### `instance info`
Show detailed information about a specific instance: its name and UID, the
build it runs (from the binary's build info, protocol 3.1), and its
permissions. Works over any endpoint, not just discovered sockets.

```bash
aimdb [--connect <ENDPOINT>] instance info [--format <FORMAT>] [--post-link]
```

Options:
- `-f, --format <FORMAT>`: Output format (table, json, json-compact, yaml)
- `--post-link`: Also read the bytes written into the build info's post-link
  region after linking, as hex (`post_link_data` in JSON)

Against a 3.0 server the build is shown as not reported; a binary without
build info shows it as not embedded.

#### `instance ping`
Test connection to an instance.

```bash
aimdb [--connect <ENDPOINT>] instance ping
```

### Record Commands

#### `record list`
List all registered records in an AimDB instance.

```bash
aimdb record list [OPTIONS]
```

Options:
- `-f, --format <FORMAT>`: Output format (table, json, json-compact, yaml)
- `-w, --writable`: Show only writable records

#### `record get`
Get the current value of a specific record. A `spmc_ring` record is a stream
with no current value, so `record get` reports `unsupported` for it; use
`watch` to follow its events.
An empty `single_latest` or `mailbox` record reports `no_value`. A mailbox
can be empty before its first write or after its consumer takes the value.
If `record get` reports `not_found`, check the record name. If the name is
correct, check that the application enabled remote access for that record
with `.with_remote_access()`.

```bash
aimdb record get <RECORD> [OPTIONS]
```

Arguments:
- `<RECORD>`: Record name (e.g., `server::Temperature`)

Options:
- `-f, --format <FORMAT>`: Output format (default: json)

#### `record history`
Show the stored history of a record, oldest row first. Needs persistence on
the instance (`with_persistence`, and `.persist()` on the record); without it
the command reports "history is not enabled on this instance (no
`with_persistence`)".

```bash
aimdb record history <RECORD> [--since <TIME>] [--until <TIME>] [--limit <N>] [-f <FORMAT>]
```

Arguments:
- `<RECORD>`: Record name, or a pattern: `temp.*` (`*` is one dot-separated
  segment, `#` any number)

Options:
- `--since <TIME>`: Start of the range, inclusive. A duration back from now
  (`90s`, `15m`, `24h`, `7d`) or an RFC 3339 timestamp
  (`2026-12-12T08:00:00Z`). Default: all stored history
- `--until <TIME>`: End of the range, inclusive, in the same forms. Default: now
- `-l, --limit <N>`: Rows per matching record (default: 50). The limit keeps
  the **newest** rows of the range, not rows spread across it; to see older
  rows, move `--until` back
- `-f, --format <FORMAT>`: `table` (default): the time in UTC, the record, and
  the value as one line of raw JSON. `json` / `json-compact`: the full rows,
  `{"topic", "payload", "ts"}` with `ts` in Unix milliseconds

```bash
aimdb record history temp.vienna --since 24h
aimdb record history 'temp.*' --since 2026-12-12T00:00:00Z --until 1h --limit 10
```

**Reply size.** The default of 50 rows is sized so that one record with small
values (about 150 bytes per row) fits in a serial frame, the smallest frame of
any transport. A larger `--limit`, or a pattern that matches several records
(the limit applies to each), makes a larger reply; whether it fits is up to
you. Frame limits: UDS none, TCP 64 KiB, serial 8 KiB. A reply over the limit
is not delivered: over TCP the command fails with `internal`, over serial it
times out after `--request-timeout`. Both errors name the frame limit as the
likely cause.

For a coarser history over a long range, persist a downsampled record; see
[Downsampling](../../aimdb-persistence/README.md#downsampling).

#### `record set`
Set the value of a writable record.

```bash
aimdb record set <NAME> <VALUE> [OPTIONS]
```

Arguments:
- `<NAME>`: Record name
- `<VALUE>`: JSON value to set

Options:
- `--dry-run`: Validate but don't actually set

**Note**: Only records without producers can be set remotely.

### Watch Command

#### `watch instance`

```bash
aimdb watch instance @alpha
aimdb watch instance @alpha @beta --format json --count 2 --timeout 60
```

Pass 1–16 distinct endpoints or saved targets directly. Two spellings of one
endpoint (`/tmp/a.sock` and `unix:///tmp/a.sock`) count as the same. This
command ignores `AIMDB_CONNECT` and rejects `--connect`. `watch instance` or
`watch record` with nothing after it is a usage error; watch a record named
`instance` with `watch record instance`.

The initial baseline shows each resolved endpoint as reachable or unknown.
Two consecutive failed metadata reads produce `unreachable`. Recovery produces
`reachable`, as does the first successful read of an endpoint that was unknown
at the baseline. A changed declared type or version for the same key produces
`schema_changed`, including on recovery. A record read without its schema, or
missing for a while, keeps its last known contract, so a later version is still
compared against it. Short outages between polls can go unseen.
Each round reads endpoints concurrently with a 1.5 s deadline per endpoint
and a one-second pause between rounds.

With `--format json`, stdout carries a baseline object followed by one JSON
object per change. Only changes count toward `--count`. Press Ctrl+C to stop.
`--timeout` limits the whole watch and exits 4 if a requested count is unmet.
`--new`, `--queue-size` and `--full` apply only to record watches.

#### `watch record` and `watch`
Watch a record for live updates, displaying updates as they arrive.

```bash
aimdb watch record <RECORD> [OPTIONS]
aimdb watch <RECORD> [OPTIONS]
```

Arguments:
- `<RECORD>`: Record name to watch

Options:
- `-q, --queue-size <SIZE>`: Subscription queue size (default: 100)
- `-c, --count <N>`: Maximum number of events to receive (0 = unlimited)
- `-f, --full`: Show full pretty-printed JSON for each event
- `--format <table|json>`: `json` writes one NDJSON object per update on
  stdout and every status line on stderr
- `--new`: Count only updates written after the watch is armed. Without it, the
  record's current value arrives first, as a snapshot followed by a
  `📸 snapshot complete` line, and counts toward `--count`.
- `--timeout <SECS>`: Give up after SECS. Exits 4 if `--count` updates have not
  arrived by then; with `--count 0` it is a normal end.

Press Ctrl+C to stop watching and unsubscribe cleanly.

The "Watching record" status line means **armed**: subscribed and, with
`--new`, the record's current write stamp taken as the baseline. An update
written after that line is caught. Armed does not guarantee delivery: a
failure the server reports later, such as a buffer out of subscriber slots,
still ends the watch with exit 1.

With `--format json`, the watch ends with one outcome line on stderr, so a
caller can read the result from a file without the exit code:

```json
{"outcome":"timeout","received":0,"skipped":0,"wanted":1}
```

| `outcome` | Exit | Meaning |
|---|---|---|
| `ok` | 0 | `--count` updates arrived (or, with `--count 0`, the stream or timeout ended) |
| `timeout` | 4 | `--timeout` passed first |
| `disconnected` | 3 | Connection lost before `--count` updates, or unreachable at start. Stamps are per instance lifetime, so the watch does not resume. |
| `refused` | 1 | Subscription refused or record not found; the line carries `error` |
| `stopped` | 0 | Ctrl+C |

#### Waiting for an event (agents, scripts)

To confirm that something happens ("press B1, then check `button.b1`
fired"), arm the watch first, then prompt, then read the result. Each step
works as a separate shell command, so it fits an agent whose tool calls each
run in a new shell:

```bash
# 1. Arm in the background and wait for the "armed" line.
aimdb watch button.b1 --new --format json --count 1 --timeout 60 >out.ndjson 2>status.log &
until grep -q 'Watching record' status.log; do sleep 0.1; done

# 2. Prompt: "Please press B1."

# 3. Later: wait for the outcome, then read the updates.
until grep -q '"outcome"' status.log; do sleep 0.5; done
grep '"outcome"' status.log
cat out.ndjson
```

A record that updates on its own (a periodic sensor) shows up as lines in
`out.ndjson` before the prompt. Check for those before prompting: if there
are any, the check cannot tell the person's action from the record's own
updates.

**Serial links** carry a single AimX connection, and a new `hello` resets any
other session on the line. Do not run `aimdb watch` over `serial://` while
`aimdb-mcp` (or another CLI command) holds the same link.

### Graph Commands

Commands for exploring the dependency graph of records in an AimDB instance.

#### `graph nodes`
List all nodes in the dependency graph, showing record origins, schemas, buffer types, tap counts, and the address of each outbound link.

```bash
aimdb graph nodes [OPTIONS]
```

Options:
- `-f, --format <FORMAT>`: Output format (table, json, json-compact, yaml)

Example output:
```
┌───────────────────┬────────────────┬────────────────┬───────────────┬──────────┬──────┬──────────────────────────┐
│ Key               │ Origin         │ Schema         │ Buffer Type   │ Capacity │ Taps │ Outbound                 │
├───────────────────┼────────────────┼────────────────┼───────────────┼──────────┼──────┼──────────────────────────┤
│ temp.vienna       │ link           │ temperature v2 │ single_latest │ -        │ 1    │ -                        │
│ temp.berlin       │ link           │ temperature v2 │ single_latest │ -        │ 1    │ -                        │
│ weather.aggregate │ transform_join │ -              │ single_latest │ -        │ 0    │ mqtt://weather/aggregate │
└───────────────────┴────────────────┴────────────────┴───────────────┴──────────┴──────┴──────────────────────────┘
```

#### `graph edges`
List all edges in the dependency graph, showing how data flows between records.

```bash
aimdb graph edges [OPTIONS]
```

Options:
- `-f, --format <FORMAT>`: Output format

Example output:
```
┌────────────────┬───────────────────┬─────────────────┐
│ From           │ To                │ Edge Type       │
├────────────────┼───────────────────┼─────────────────┤
│ temp.vienna    │ weather.aggregate │ transform_input │
│ temp.berlin    │ weather.aggregate │ transform_input │
└────────────────┴───────────────────┴─────────────────┘
```

#### `graph order`
Show the topological ordering of records (spawn/initialization order).

```bash
aimdb graph order [OPTIONS]
```

Options:
- `-f, --format <FORMAT>`: Output format

Example output:
```
┌───┬───────────────────┐
│ # │ Record Key        │
├───┼───────────────────┤
│ 1 │ temp.vienna       │
│ 2 │ temp.berlin       │
│ 3 │ weather.aggregate │
└───┴───────────────────┘
```

#### `graph dot`
Export the dependency graph in DOT format for visualization with Graphviz.

```bash
aimdb graph dot [OPTIONS]
```

Options:
- `-n, --name <NAME>`: Graph name (default: "aimdb")

Example:
```bash
# Generate DOT file and render as PNG
aimdb graph dot > graph.dot
dot -Tpng graph.dot -o graph.png

# Or pipe directly to dot
aimdb graph dot | dot -Tsvg > graph.svg
```

## Output Formats

The CLI supports multiple output formats:

- **table** (default for lists): Human-readable formatted tables
- **json**: Pretty-printed JSON with indentation
- **json-compact**: Single-line JSON for scripting
- **yaml**: YAML format (requires `yaml` feature)

## Connecting to an Instance

Pick the target instance with the global `--connect <ENDPOINT>` flag. The endpoint
is a `scheme://` URL — the scheme selects the transport at runtime, the same way
records pick one for links:

| Endpoint | Transport |
|---|---|
| `unix:///tmp/aimdb.sock` / `uds:///tmp/aimdb.sock` | Unix domain socket |
| `/tmp/aimdb.sock` (bare path) | Unix domain socket (the `unix://` shorthand) |
| `serial:///dev/ttyACM0?baud=115200` | Serial/UART (`?baud=` defaults to 115200) |
| `tcp://127.0.0.1:7001` | TCP (requires the `transport-tcp` build feature) |
| `@board` | A target saved with `aimdb target add` |

```bash
# Explicit endpoint
aimdb --connect unix:///tmp/aimdb.sock record list

# Bare path shorthand
aimdb --connect /tmp/aimdb.sock record list

# Serial board
aimdb --connect serial:///dev/ttyACM0?baud=115200 record list

# A saved target
aimdb --connect @board record list

# TCP endpoint (CLI built with --features transport-tcp)
aimdb --connect tcp://127.0.0.1:7001 record list
```

An unknown scheme — or one whose transport isn't compiled into this binary — is
rejected with a clear error listing the built-in schemes.

### Resolution order

When `--connect` is omitted, the endpoint is resolved in this order:

1. `--connect <ENDPOINT>`
2. `AIMDB_CONNECT` environment variable
3. UDS auto-discovery — scans `/tmp` and `/var/run/aimdb` for `.sock` files and
   uses the first running instance.

```bash
export AIMDB_CONNECT=unix:///tmp/aimdb.sock
aimdb record list   # uses $AIMDB_CONNECT
```

`instance list` is always discovery-only and ignores `--connect`.

### Serial boards

`aimdb serial list` shows the USB serial ports a board could be on, with their
USB vendor:product ID, description and serial number. It opens nothing.
`--all` adds built-in UARTs and Bluetooth ports.

```bash
aimdb serial list
aimdb serial list --probe              # ask each port for an AimX server
aimdb serial list --probe --baud 9600 --probe-timeout 3000
```

`--probe` opens each listed port and writes one `hello`, so use it when you
expect a board there: opening a port can reset a board that wires DTR to
reset, and a device that does not speak AimX receives a few stray bytes. A
port another program holds is reported as unavailable and not touched.

When a serial connect fails, the error says why: the device does not exist,
it is in use by another program, your user may not open it (on Linux, join
the `dialout` group), or it opens but no AimX server answers at that baud.

### Saved targets

Save an endpoint under a name instead of retyping the device path:

```bash
aimdb target add board serial:///dev/cu.usbmodem1103
aimdb --connect @board record list
AIMDB_CONNECT=@board aimdb watch counter
aimdb target list
aimdb target remove board
```

Targets live in `targets.json` in `$AIMDB_CONFIG_DIR`, else
`$XDG_CONFIG_HOME/aimdb` or `~/.config/aimdb` (Unix), `%APPDATA%\aimdb`
(Windows). `aimdb mcp` and `aimdb-mcp` resolve `@NAME` the same way.

### Transport features

The Unix-socket and serial transports are built in by default. TCP is off by
default:

```bash
cargo build --release -p aimdb-cli --features transport-tcp
cargo build --release -p aimdb-cli --no-default-features   # no serial transport
```

## Error Handling

The CLI provides clear, actionable error messages:

```
Error: Connection failed: /tmp/aimdb.sock
  Reason: connection timeout
  Hint: Check if AimDB instance is running
```

```
Error: Permission denied: record.set
  Record 'server::Temperature' is not writable
  Hint: Check 'writable' column in 'aimdb record list'
```

### Exit codes

Every command shares one exit-code taxonomy, so a script can retry an
unreachable instance without retrying a rejected request:

| Code | Class | Examples |
|---|---|---|
| 0 | Success | |
| 1 | Rejected: the instance or a remote service refused the request | record not found, record not writable, server error, `run` declined or its build failed |
| 2 | Usage: bad arguments or malformed input | unknown subcommand or flag, unsupported `--connect` endpoint, invalid JSON for `record set`, `run` with no single binary or an unknown revision |
| 3 | Environment: worth retrying | connection failed, no instance found, protocol mismatch, I/O error, a reply that does not parse, no reply within `--request-timeout`, `run` could not fetch |
| 4 | Timeout | `watch --timeout` passed before `--count` updates arrived |

```bash
aimdb instance ping
case $? in
    0) echo "up" ;;
    3) echo "unreachable, retry later" ;;
    *) echo "failed" ;;
esac
```

## Examples

### Health Check Workflow

```bash
# Discover instances
aimdb instance list

# Check connectivity
aimdb instance ping

# List all records
aimdb record list

# Get specific values
aimdb record get server::Temperature
aimdb record get server::SystemStatus
```

### Debugging Workflow

```bash
# Find writable records
aimdb record list --writable

# Watch live updates
aimdb watch server::Temperature --count 10

# Update configuration
aimdb record set server::Config '{"log_level":"debug"}'

# Verify change
aimdb record get server::Config
```

### Monitoring Integration

```bash
# Export metrics as JSON
aimdb record list --format json > records.json

# Check specific value in script
TEMP=$(aimdb record get server::Temperature | jq '.celsius')
if (( $(echo "$TEMP > 80" | bc -l) )); then
    echo "Warning: High temperature!"
fi

# Continuous monitoring
watch -n 1 'aimdb record get server::Temperature | jq ".celsius"'
```

### Graph Analysis Workflow

```bash
# View all nodes and their origins
aimdb graph nodes

# See data flow edges
aimdb graph edges

# Check spawn order
aimdb graph order

# Generate visual graph
aimdb graph dot > aimdb-graph.dot
dot -Tpng aimdb-graph.dot -o aimdb-graph.png
open aimdb-graph.png

# Export as JSON for further analysis
aimdb graph nodes --format json | jq '.[] | select(.origin | objects | has("transform"))'
```

## Protocol

The CLI uses the AimX remote access protocol with NDJSON message format, over
whichever transport the `--connect` endpoint selects (Unix domain socket by
default; serial/UART with the `transport-serial` feature).

See `docs/design/008-M3-remote-access.md` for the full protocol specification.

## Development

Run tests:
```bash
cargo test -p aimdb-cli
```

Run with logging:
```bash
RUST_LOG=debug cargo run -p aimdb-cli -- record list
```

## License

See [LICENSE](../../LICENSE) file.
