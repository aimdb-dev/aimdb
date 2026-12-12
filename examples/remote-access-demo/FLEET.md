# Watch a station change with local Codex

From the repository root on Linux with Rust and Python 3.9+:

```sh
cargo build -p aimdb-mcp --bin aimdb-mcp -p remote-access-demo --bin fleet-node
codex mcp add aimdb -- "$PWD/target/debug/aimdb-mcp"
python3 examples/remote-access-demo/fleet.py
```

Use a free MCP server name if aimdb is already registered. Leave writes disabled.
In a second terminal start Codex in read-only mode. Paste the four paths printed by
the first terminal into this prompt.

> Use only AimDB MCP watch_fleet and get_record. Watch these four endpoints for up
> to two minutes, repeating watch_fleet with a 10 second timeout in this session.
> Report the baseline and compare Alpha's power record with the hub's alpha record
> using matching sample IDs. Tell me when Alpha becomes unreachable and when it
> returns. Check the declared version before claiming a schema change. Verify a fresh
> matching pair after recovery, then stop. Do not run shell commands or perform updates.

After the baseline and initial sample comparison, press Enter in the operator terminal
to stop Alpha. Wait until the observer reports the outage before pressing Enter again.
The operator starts a v2 station on the same path. Press Enter once more after verification
to exit. The watch runs during tool calls only. No dashboard or cloud fleet is required.

## Reproduce the trace without an LLM

```sh
python3 examples/remote-access-demo/fleet.py --capture > events.json
```

This checks the real MCP stdio server against four local AimDB instances with synthetic
power inputs. The operator harness controls processes independently of MCP. Local Unix
datagrams carry the sample IDs and values. The demo hub calls a typed MigrationStep
for whole watts and accepts native milliwatts directly. It does not flash hardware,
use MQTT, or run the browser demo. The observer never initiates an update.
