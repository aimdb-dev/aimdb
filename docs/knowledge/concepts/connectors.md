---
type: Concept
title: "Connectors"
description: "Connectors move record values between AimDB and external systems (MQTT, KNX, Zenoh/ROS 2, WebSocket, TCP, serial, UDS)."
tags: [connectors, integration]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: mqtt-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/README.md
    title: "aimdb-mqtt-connector README"
  - id: baselines
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/data/baselines/b0_alloc_connector.json
    title: "b0_alloc_connector baseline"
  - id: uds
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs
    title: "Unix socket transport"
generated: { by: "human:lxsaah", at: "2026-12-18T21:10:54Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

A connector serves the [links](links.md) of one URL scheme. Inbound
connectors push into typed records, and outbound connectors pull from the
same buffers.[^root-readme] Available connectors: MQTT, KNX, Zenoh and ROS 2,
WebSocket, TCP, serial and Unix sockets. Kafka and Modbus are planned.[^root-readme]

| Connector | Crate | Runs on |
| --- | --- | --- |
| MQTT | [aimdb-mqtt-connector](../crates/aimdb-mqtt-connector.md) | std and `no_std` |
| KNX/IP | [aimdb-knx-connector](../crates/aimdb-knx-connector.md) | Tokio and Embassy |
| Zenoh, ROS 2 | [aimdb-zenoh-connector](../crates/aimdb-zenoh-connector.md) | std |
| WebSocket | [aimdb-websocket-connector](../crates/aimdb-websocket-connector.md) | std |
| TCP | [aimdb-tcp-connector](../crates/aimdb-tcp-connector.md) | Tokio and Embassy |
| Serial/UART | [aimdb-serial-connector](../crates/aimdb-serial-connector.md) | Tokio and Embassy |
| Unix socket | [aimdb-uds-connector](../crates/aimdb-uds-connector.md) | std |

The runtime column follows the usage guide and crate docs.[^guide]

# Runtime dependencies

Connectors can accept an adapter's dialer, listener, binder or clock
through core's I/O traits.[^mqtt-readme] Check each transport before
porting it to a new runtime. For example, the Unix socket connector
uses Tokio directly.[^uds]

Since 3.0, each connector drives both directions
from its own task, and core runs no task per route.[^v3] In the committed
connector baseline, inbound dispatch and outbound pulls with a static
topic and a scratch serializer allocate nothing per message. An owned
serializer and a wildcard key seen for the first time allocate about
once per message.[^baselines]

To build one, see [write a connector](../playbooks/write-a-connector.md).

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^mqtt-readme]: [aimdb-mqtt-connector README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/README.md)
[^baselines]: [b0_alloc_connector baseline](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-bench/data/baselines/b0_alloc_connector.json)
[^uds]: [Unix socket transport](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-uds-connector/src/lib.rs)
