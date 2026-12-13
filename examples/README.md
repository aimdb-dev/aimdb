# Choose an AimDB example

Start with the smallest example that exercises your data path. See the
[usage guide](../docs/aimdb-usage-guide.md) for dependency features and the
[review checklist](../docs/aimdb-agent-checklist.md) for verification.

| Goal | Start here | Look for |
| --- | --- | --- |
| Run a local Tokio source and consumer | [README quick start](readme-quickstart/src/main.rs) | A finite source, ring buffer and tap |
| Choose how to buffer readings | [Latest state](hello-single-latest-async/), [event history](hello-spmc-ring-async/), [mailbox](hello-mailbox-async/) | What happens when readers fall behind |
| React to state changes | [Orchestration](hello-orchestration/README.md) | Transforms, shared state and a single writer |
| Inspect a running process | [Remote access](remote-access-demo/src/server.rs) | Typed keys, AimX Unix sockets and write permissions |
| Connect two native processes | [Station and hub](../docs/aimdb-usage-guide.md#native-tcp-station-and-hub) | Read-only TCP subscriptions, simulation and reconnection |
| Exercise TCP directly | [TCP demo](../aimdb-tcp-connector/examples/tcp_demo.rs) | Server, client and explicit remote writes |
| Switch a sensor at build time | [Contracts](../tools/embedded-check-fixture/src/contracts.rs) and [wiring](../tools/embedded-check-fixture/src/wiring.rs) | Feature-gated `Simulatable` implementations and source selection |
| Evolve a deployed contract | [Rolling upgrade fixture](../tools/rolling-upgrade-fixture/README.md) | Independently built peers, migration chains and link compatibility |

## Talk to Your Fleet

Try the [interactive fleet demo](https://aimdb.dev/demo) for the operator
experience. To build a local version, start with the station and hub above.
Read the application in data-flow order.

1. **Contracts** define typed keys, schemas, simulation parameters and migrations.
2. **Station** registers one producer per sensor and exposes read-only records.
3. **Hub** subscribes to each station, validates input and normalizes units.
4. **Supervisor** owns processes, endpoints, operator commands and cleanup.
   The runtime entry point selects a role. Keep sensor drivers separate
   from the hub and the contracts.

For the observation side, see [watch your fleet](../README.md#3-watch-your-fleet).
