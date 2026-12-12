# aimdb-mcp

[![aimdb-mcp MCP server](https://glama.ai/mcp/servers/aimdb-dev/aimdb/badges/score.svg)](https://glama.ai/mcp/servers/aimdb-dev/aimdb)

Model Context Protocol (MCP) server for AimDB - enables LLM-powered introspection and debugging.

## Overview

`aimdb-mcp` provides an MCP server implementation that enables Large Language Models (like Claude, GPT-4, etc.) to interact with running AimDB instances for introspection, debugging, and monitoring.

**Key Features:**
- **LLM-Powered**: Natural language queries to AimDB instances
- **Auto-Discovery**: Automatically finds running AimDB servers
- **Record Contracts**: Reports each record's declared schema name and version
- **Rich Toolset**: 16 tools covering introspection, record ops and history, instance and record watches, the dependency graph, and metrics/profiling
- **VS Code Integration**: Works seamlessly with GitHub Copilot

## Architecture

```
┌──────────────────────────────┐
│  LLM Host (VS Code/Claude)   │
│  - Natural language queries  │
│  - Tool invocations          │
└──────────────┬───────────────┘
               │ stdio (JSON-RPC 2.0)
               ▼
┌──────────────────────────────┐
│     aimdb-mcp Server         │
│  - Protocol translation      │
│  - Tool implementations      │
│  - Record introspection      │
└──────────────┬───────────────┘
               │ aimdb-client
               ▼
┌──────────────────────────────┐
│  AimDB Instances             │
│  (Unix domain sockets)       │
└──────────────────────────────┘
```

## Quick Start

### Installation

Build from source:

```bash
cd /aimdb
cargo build --release -p aimdb-mcp
```

Binary will be at `target/release/aimdb-mcp`.

The same server is also built into the `aimdb` CLI as `aimdb mcp`, which can
write the Claude Code configuration for you:

```bash
cargo build --release -p aimdb-cli
aimdb mcp install --claude-code   # .mcp.json in this directory
aimdb mcp --allow-writes install --claude-code --dry-run   # print, write nothing
```

Other servers in the file are kept. Other clients (Claude Desktop, VS Code, opencode, …) are
configured by hand as below. The examples run the standalone `aimdb-mcp`
binary with `"args": []`. To run the CLI instead, use `"command":
"/path/to/aimdb"` with `"args": ["mcp"]`; `aimdb` without the `mcp`
subcommand does not serve MCP. Server flags go after `mcp`, for example
`["mcp", "--allow-writes"]`.

### VS Code Configuration

Add `.vscode/mcp.json` to your workspace:

```json
{
  "servers": {
    "aimdb": {
      "type": "stdio",
      "command": "/path/to/aimdb-mcp",
      "args": [],
      "env": {
        "RUST_LOG": "info"
      }
    }
  }
}
```

**Note:** VS Code will automatically detect and load MCP servers from `.vscode/mcp.json`.

### Claude Desktop Configuration

Add to `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "aimdb": {
      "command": "/path/to/aimdb-mcp",
      "args": []
    }
  }
}
```

### Choosing the Target Instance

Every tool that talks to an instance takes an optional `endpoint` argument — a
`scheme://` URL that selects the transport at runtime:

| Endpoint | Transport |
|---|---|
| `unix:///tmp/aimdb.sock` / `uds:///tmp/aimdb.sock` | Unix domain socket |
| `/tmp/aimdb.sock` (bare path) | Unix domain socket (the `unix://` shorthand) |
| `serial:///dev/ttyACM0?baud=115200` | Serial/UART (`?baud=` defaults to 115200) |
| `tcp://127.0.0.1:7001` | TCP (requires the `transport-tcp` build feature) |
| `@board` | A target saved with `aimdb target add` (read on each call) |

When a tool's `endpoint` is omitted, the server resolves it in this order:

1. The tool's explicit `endpoint` argument
2. The `--connect <ENDPOINT>` startup flag
3. The `AIMDB_CONNECT` environment variable

This lets you pin a single instance once at startup so the LLM never has to pass a
path. Pass it as a flag:

```json
{
  "mcpServers": {
    "aimdb": {
      "command": "/path/to/aimdb-mcp",
      "args": ["--connect", "unix:///tmp/aimdb-demo.sock"]
    }
  }
}
```

…or via the environment:

```json
{
  "mcpServers": {
    "aimdb": {
      "command": "/path/to/aimdb-mcp",
      "args": [],
      "env": { "AIMDB_CONNECT": "unix:///tmp/aimdb-demo.sock" }
    }
  }
}
```

In `--public` mode watches reject client targets and other reads strip `endpoint`. Tools fall back
to the server-pinned `--connect` / `AIMDB_CONNECT` and clients cannot probe
arbitrary paths on the host.

### Tool Modes

| Mode | Offered tools |
|---|---|
| default | All read-only tools; none that change a running instance |
| `--allow-writes` | Also `set_record`, `reset_stage_profiling` and `reset_buffer_metrics` |
| `--public` | Only `discover_instances`, `list_records`, `get_record`, `watch_instance` and `watch_record` (for untrusted, internet-facing endpoints; wins over `--allow-writes`) |

The tool list a client sees reflects the mode. Calling a write tool without
`--allow-writes` is refused with a message naming the flag. Enable it only where
an agent should be able to change a live system:

```json
{
  "mcpServers": {
    "aimdb": {
      "command": "/path/to/aimdb-mcp",
      "args": ["--connect", "unix:///tmp/aimdb-demo.sock", "--allow-writes"]
    }
  }
}
```

The instance's own AimX security policy still applies: an instance running
`SecurityPolicy::read_only()` refuses writes even with `--allow-writes`.

The serial transport is **on by default**; build with `--no-default-features` to
leave it out. TCP is off by default: build with `--features transport-tcp` to
dial `tcp://` endpoints. `aimdb mcp` gets both transports from the `aimdb-cli`
features of the same names.

### Test Server

Start the example server:

```bash
cd /aimdb/examples/remote-access-demo
cargo run
```

This creates an instance at `/tmp/aimdb-demo.sock` with sample records.

## Demo

> 🎬 **Demo video coming soon** - showing natural language queries via GitHub Copilot

<!-- TODO: Add GIF/video showing:
     1. Starting demo server
     2. Asking Copilot "What AimDB instances are running?"
     3. Asking "What's the current temperature?"
     4. Draining a record for trend analysis
     
     Suggested location: assets/aimdb-mcp-demo.gif
     Usage: ![AimDB MCP in Action](../../assets/aimdb-mcp-demo.gif)
-->

## Available Tools

15 tools in total. The three tools that change a running instance
(`set_record`, `reset_stage_profiling`, `reset_buffer_metrics`) are offered only
with `--allow-writes`, so 12 tools are advertised by default. In `--public` mode only
`discover_instances`, `list_records`, `get_record`, `watch_instance` and `watch_record` are advertised (see
[Tool Modes](#tool-modes)).

### 1. discover_instances

Find AimDB instances on this host:

```
Query: "What AimDB instances are running?"

Result: Unix-socket instances, and the USB serial ports a board could be on
```

Each entry has a `transport` (`unix` or `serial`), the `endpoint` to pass to
the other tools, and a `status`: `running`, `not_probed`, `no_answer`, or
`unavailable` with a `reason` (port in use, no permission). Serial entries
carry the port's USB identity (`usb_id`, manufacturer, product, serial
number) and any saved targets (`@NAME`) that point at it.

Serial ports are not opened unless the call passes `probe_serial: true`
(optionally `baud` and `probe_timeout_ms`): a probe writes one `hello` to each
port. A port the server already has a session on is reported from that session
and never probed, and a probe that finds an instance keeps its session for the
next call. In `--public` mode the tool lists Unix sockets only.

### 2. get_instance_info

Get detailed information about a specific instance:

```
Query: "Show me details about /tmp/aimdb-demo.sock"

Result: Server version, protocol, permissions, capabilities; from protocol 3.1
servers also the instance name and UID and the build it runs (application,
version, git revision, uncommitted changes, kind, config hash, target)
```

### 3. list_records

List all records in an instance:

```
Query: "What records are in the demo instance?"

Result: Record names, types, buffer configs, producer/consumer counts, the
declared schema (`schema_type`, `schema_version`) where the record has one, and
per-link admission counters (`inbound_routes`) where it has inbound links,
with each link's most recent rejection. A state record (`single_latest`, or a
`mailbox` while a value is pending) also carries its current value's write
stamp in `latest_write_ns` (nanoseconds since instance start); streams
(`spmc_ring`) never do. A sender that went quiet shows as `latest_write_ns`
(state) or a link's `accepted` counter (stream) not changing between two calls.
```

### 4. get_record

Get current value of a record:

```
Query: "What's the current temperature?"

Result: JSON value of server::Temperature record
```

### 5. set_record

Set value of a writable record (requires `--allow-writes`):

```
Query: "Set the config log_level to debug"

Action: Updates server::Config record
```

### 6. drain_record

Drain all values accumulated since the last drain (a destructive batch read):

```
Query: "Drain the temperature buffer and analyze the trend"

Result: Values in chronological order; the first call is a cold start (empty)
```

To wait for the *next* update after a prompt ("press B1, then check it
fired"), use the CLI's `aimdb watch --new --timeout`; see
[Waiting for an event](../aimdb-cli/README.md#waiting-for-an-event-agents-scripts).

### 7. query_record

Stored history of a record or pattern (`record.query`), oldest row first.
Needs persistence on the instance (`with_persistence`, and `.persist()` on the
record); without it the tool reports "history is not enabled on this instance
(no `with_persistence`)".

Arguments: `record_name` (a name, or a pattern like `temp.*`), and optional
`since` / `until` (a duration back from now such as `24h`, or RFC 3339) and
`limit`.

```
Query: "What did the Vienna temperature do over the last 24 hours?"

Call:   query_record { "record_name": "temp.vienna", "since": "24h" }
Result: { "record_name": "temp.vienna", "count": 50,
          "rows": [{ "topic": "temp.vienna", "time": "2026-12-12T07:00:00.250Z",
                     "ts_ms": 1797058800250, "value": { "c": 18.5 } }, ...] }
```

`time` and `ts_ms` are wall-clock storage times, unlike the instance-relative
`ts` of `get_record` and `drain_record`.

**`limit` keeps the newest rows** of the range per matching record, not rows
spread across it; the default is 50. The default is sized so that one record
with small values fits in a serial frame (8 KiB), the smallest of any
transport. A larger limit, or a pattern that matches several records, makes a
larger reply; whether it fits is up to the caller. Frame limits: UDS none, TCP
64 KiB, serial 8 KiB. A reply over the limit is not delivered: over TCP the
tool fails with `internal`, over serial it times out; both errors name the frame
limit as the likely cause. For a coarser history over a long range, persist a
downsampled record; see
[Downsampling](../../aimdb-persistence/README.md#downsampling).

### 8. graph_nodes

List all nodes in the dependency graph:

```
Query: "Show me the record graph nodes"

Result: Per-record origin (source/link/transform/passive), schema name and version, buffer config, tap count, and outbound link addresses
```

### 9. graph_edges

List the directed edges (data flow) between records:

```
Query: "How does data flow between records?"

Result: Directed edges from sources through transforms to consumers
```

### 10. graph_topo_order

Show the topological (spawn/initialization) order of records:

```
Query: "What order are records initialized in?"

Result: Record keys ordered so dependencies precede their dependents
```

### 11. get_stage_profiling

Show automatic per-stage timing — how long each `.source()` / `.tap()` / `.link()`
callback takes (wall-clock, including `.await` / I/O / sleeps) — for records
matching a key, and flag the slowest stage. Requires the target instance to be
built with the `profiling` feature; otherwise records carry no profiling data.

```
Query: "Which stage of my Temperature pipeline is the bottleneck?"

Result: Per-stage call_count / avg / min / max (ns) plus a "bottleneck" pointing
        at the stage with the highest average time, with a recommendation string.
```

Stage names come from `.with_name("...")` on the registrar; unnamed stages show as
`source[0]`, `tap[0]`, etc.

### 12. reset_stage_profiling

Reset stage profiling counters for every record on the target instance (requires
`--allow-writes`, write permission on the instance and the `profiling` feature).
Useful for windowed measurements.

```
Query: "Reset the stage profiling counters."

Result: { "reset": true }
```

### 13. get_buffer_metrics

Return live buffer introspection counters
(`produced_count` / `consumed_count` / `dropped_count` / `occupancy`) for records
matching a key. Requires the target instance to be built with the `metrics`
feature; otherwise records carry no buffer metrics.

```
Query: "What's the producer/consumer lag on my Temperature buffer?"

Result: Per-record produced/consumed/dropped counts and current (used, capacity).
```

### 14. reset_buffer_metrics

Reset buffer introspection counters for every record on the target instance
(requires `--allow-writes`, write permission on the instance and the `metrics`
feature). Useful for windowed measurements.

```
Query: "Reset the buffer metrics counters."

Result: { "reset": true }
```

### 15. watch_instance

Watch 1–16 distinct explicit endpoints in a local, read-only MCP session.
In `--public` mode omit endpoints. Both watch tools reject client targets and use the configured connection. Instance results label it `session`.

Pass `{"source_versions":true}` on the baseline and subsequent calls to
also detect a fresh change of source contract version per record and inbound
link. A `source_version_changed` event carries the previous and current
versions, outcome, optional rejection reason and admission stamp. A first
reading establishes a baseline. This samples the latest decision, so changes
between polls can be missed. Switching the option resets the baseline.

```json
{"endpoints":["@alpha","@beta"],"timeout_seconds":10}
```

The first call returns `status: "baseline"`, an empty `events` array and
`instances` with each resolved endpoint, reachability and last known contracts.
Repeat in the same session for `changed` or `timeout` (2–30 seconds, default 10).
Changing the endpoint set or restarting the session resets the baseline.
Reordering targets or spelling an endpoint differently (`/tmp/a.sock` and
`unix:///tmp/a.sock`, a default serial baud given or not) preserves it. Only one call can watch at a time. No polling
runs between calls.

Reads run concurrently with a 1.5 second deadline per endpoint and a one-second
pause between unchanged rounds. One failed read leaves status unknown. Two
consecutive failures emit `unreachable` once. The next success emits `reachable`,
as does the first success of an endpoint that was unknown at the baseline.
The last known contracts survive an outage. A changed declared type or version
on the same key emits `schema_changed` with `endpoint`, `record_key`,
`previous_type`, `schema_type`, `previous_version` and `current_version`.
A record read without its schema, or missing for a while, keeps its last known
contract, so a later version is still compared against it. Short outages may be
missed. These events cannot
establish whether firmware was installed.

With the local AimDB MCP server configured in Codex and targets saved, try asking

> Use watch_instance on @alpha and @beta to establish a baseline, then wait
> up to 10 seconds for a change using the same endpoints. Report any schema
> changes with the previous and current type and version.

### 16. watch_record

Collect updates for one exact record key on a local connection. For example,
to wait up to ten seconds for two new temperature readings, call `watch_record` with

```json
{"endpoint":"@alpha","record_name":"temperature","new_only":true,"count":2,"timeout_seconds":10}
```

- `record_name` is required. Wildcards are rejected. Omit `endpoint` to use
  `--connect` or `AIMDB_CONNECT`.
- `count` accepts 1–100 updates and defaults to 1. The current snapshot counts
  unless `new_only` is true. Empty records and ring buffers have no snapshot.
- `timeout_seconds` accepts 1–30 seconds and defaults to 10. The deadline
  includes connection setup.
- A key the instance does not serve fails at once with `not_found`. A record
  that disappears during the watch, for example in a restart, is retried until
  the deadline.

The result includes `endpoint`, `record_name`, `outcome` (`ok`, `timeout` or
`disconnected`), `received`, `wanted`, total `skipped` and an `updates` array.
Each update carries the value, write stamp `ts` in nanoseconds since instance
start, number of skipped updates and `snapshot_end`. A timeout preserves any
updates already received.

Each call opens a fresh subscription and releases it on return. Changes
between calls can be missed. In `--public` mode omit `endpoint`.

## Record Contracts

The MCP server does not infer schemas. To learn what a record holds, use the
contract the record declares and look at a real value:

- **`list_records`** returns `schema_type` and `schema_version` for each record
  configured with a data-contract schema. This is the versioned AimDB contract.
- **`get_record`** returns the current value as `{value, ts}`. Treat it as one
  observed sample: it shows the shape of this value, not which fields are
  optional or what an array may hold.

Schema metadata can be absent. A record configured without a schema has no
`schema_type` or `schema_version`; the fields are omitted, not null. In that
case `get_record` is the only view of the data, and the agent should ask the
user about units or semantics it cannot tell from the value.

```json
// list_records (excerpt)
{ "record_key": "temp.berlin", "buffer_type": "single_latest",
  "schema_type": "temperature", "schema_version": 2 }

// get_record
{ "value": { "celsius": 23.5, "sensor_id": "sensor-001" }, "ts": 81234000 }
```

`graph_nodes` carries the same contract as `schema: { name, version }`.

## Resources

Instance resources are discovered by scanning for Unix sockets, so their URIs
are keyed by socket path:

- `aimdb://instances` — list of all discovered instances
- `aimdb://instance/{socket_path}` — details about a specific instance
- `aimdb://{socket_path}/records` — all records in an instance

## Prompts

The server provides one helper prompt (not available in `--public` mode):

- `troubleshooting` — guided diagnostics for connection/record issues

## Protocol Details

### Transport
- **stdio**: JSON-RPC 2.0 over standard input/output
- **Format**: NDJSON (newline-delimited JSON)

### Capabilities
- **Tools**: ✓ (15 tools; 12 advertised by default, all 15 with `--allow-writes`, 5 in `--public` mode)
- **Resources**: ✓ (instances and their records)
- **Prompts**: ✓ (1 prompt)
- **Sampling**: ✗ (not supported)
- **Logging**: ✓ (stderr)

### Message Flow

```
Client → Server: initialize request
Client ← Server: initialize response

Client → Server: tools/list request
Client ← Server: tool definitions

Client → Server: tools/call (discover_instances)
Client ← Server: tool result

Client → Server: resources/read (aimdb://instances)
Client ← Server: resource content
```

## Usage Examples

### Health Check

```
User: "Check the health of all AimDB instances"

LLM:
1. discover_instances() → finds instances
2. For each: get_instance_info() → checks status
3. Reports: healthy/unhealthy with details
```

### Record Exploration

```
User: "What data is available in the demo instance?"

LLM:
1. list_records(/tmp/aimdb-demo.sock) → gets record list
2. Reads schema_type / schema_version from that list → the declared contract
3. For interesting records: get_record() → an observed value
4. Summarizes available data, noting records without a declared schema
```

### Data Monitoring

```
User: "Monitor temperature and analyze the trend"

LLM:
1. drain_record(server::Temperature)   # cold start — creates the reader, returns empty
2. drain_record(server::Temperature)   # later: returns values accumulated since last drain
3. Analyzes: min, max, avg, trends, anomalies
4. Generates report
```

### Configuration Update

Requires `--allow-writes`:

```
User: "Set the log level to debug"

LLM:
1. list_records() → finds writable config record
2. get_record(server::Config) → sees current value
3. set_record(server::Config, {"log_level": "debug", ...})
4. Confirms change
```

## Error Handling

The MCP server provides clear error messages:

```
Error: Connection failed: /tmp/aimdb.sock
  Reason: No such file or directory
  Hint: Check if AimDB instance is running
```

```
Error: Permission denied
  Record 'server::Temperature' is not writable
  Hint: Only records without producers can be set
```

## Development

### Building

```bash
cargo build -p aimdb-mcp
```

### Testing

```bash
# Unit tests
cargo test -p aimdb-mcp

# Integration test (requires running instance)
cargo run --example remote-access-demo  # Terminal 1
cargo test -p aimdb-mcp --test integration  # Terminal 2
```

### Debugging

Enable debug logging:

```bash
RUST_LOG=debug aimdb-mcp
```

Logs go to stderr, keeping stdio clean for MCP protocol.

### Adding Tools

1. Define tool in `tools.rs`:
```rust
pub fn my_new_tool() -> Tool {
    Tool {
        name: "my_tool".to_string(),
        description: "Does something useful".to_string(),
        input_schema: json!({ /* ... */ }),
    }
}
```

2. Implement handler in `server.rs`:
```rust
"my_tool" => {
    let result = handle_my_tool(params).await?;
    // Return result
}
```

3. Add to tool list in `list_tools()`.

## Security Considerations

### Authentication
- Currently no authentication required
- Unix socket permissions control access
- Future: Token-based auth planned

### Permissions
- Read-only by default (list, get, drain, graph): tools that change a running
  instance (`set_record`, `reset_stage_profiling`, `reset_buffer_metrics`) are
  offered only with `--allow-writes`
- Write operations (set) also require writable records on the instance
- No shell access or arbitrary code execution

### Data Privacy
- No network communication
- All data stays on local machine

## Performance

- **Tool latency**: < 10ms for local operations
- **Memory usage**: ~5MB base
- **Concurrent connections**: Single-threaded stdio

## Troubleshooting

### Server not responding

1. Check if MCP server is running:
```bash
ps aux | grep aimdb-mcp
```

2. Test stdio manually:
```bash
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | aimdb-mcp
```

### Can't find instances

1. Check socket paths:
```bash
ls /tmp/*.sock /var/run/aimdb/*.sock
```

2. Verify permissions:
```bash
stat /tmp/aimdb-demo.sock
```

## References

- **MCP Specification**: https://spec.modelcontextprotocol.io/
- **AimX Protocol**: `docs/design/008-M3-remote-access.md`
- **Schema Query (superseded, historical)**: `docs/design/011-M4-schema-query.md`

## License

See [LICENSE](../../LICENSE) file.
