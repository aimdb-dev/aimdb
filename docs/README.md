# AimDB documentation

Pick the page that matches what you want to do. AimDB needs Rust 1.98 or newer.

## Try it

| Goal | Start here |
| --- | --- |
| See a hub convert old readings in the browser | [Live demo](https://aimdb.dev/demo) |
| Run your first typed pipeline, then add a migration | [Rust quickstart](https://aimdb.dev/quickstart) |
| Run three stations and a hub on your computer | [Talk to Your Fleet](https://github.com/lxsaah/talk-to-your-fleet) |

## Build an application

| Goal | Start here |
| --- | --- |
| Design, wire and verify an application | [Build an AimDB application](knowledge/playbooks/build-an-application.md) |
| Choose a buffer | [Buffers](knowledge/concepts/buffers.md) |
| Copy from a working example | [Example index](../examples/README.md) |
| Use a coding agent | [AimDB skill](../skills/aimdb/SKILL.md) |

## Connect devices and systems

| Goal | Start here |
| --- | --- |
| Connect a station to a hub over TCP | [Native TCP station and hub](aimdb-usage-guide.md#native-tcp-station-and-hub) |
| Run on a microcontroller | [Set up AimDB on Embassy](knowledge/playbooks/embassy-setup.md) |
| Use MQTT, KNX or another connector | [Using connectors](aimdb-usage-guide.md#using-connectors) |
| Work with ROS 2 | [AimDB and ROS 2](aimdb-and-ros2.md) |
| Write your own connector | [Write a connector](knowledge/playbooks/write-a-connector.md) |

## Evolve and operate a fleet

| Goal | Start here |
| --- | --- |
| Change a contract while old devices keep running | [Evolve a contract](knowledge/playbooks/evolve-a-contract.md) |
| Inspect records from a terminal | [CLI](../tools/aimdb-cli/README.md) |
| Let an agent inspect your instances | [MCP server](../tools/aimdb-mcp/README.md) |
| Pin AimDB versions | [Version pinning](knowledge/playbooks/version-pinning.md) |

## Look something up

- [Usage guide](aimdb-usage-guide.md), the full reference in one page
- [Knowledge bundle](knowledge/index.md), one page per concept and crate
- [API reference](https://docs.rs/aimdb-core) for the latest crates.io release
- [Release notes](releases/)
