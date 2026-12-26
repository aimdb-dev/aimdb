---
type: Rust Crate
title: "aimdb-mqtt-connector"
description: "MQTT connector for AimDB: rumqttc on std, mountain-mqtt on no_std, one MqttConnector type."
resource: https://crates.io/crates/aimdb-mqtt-connector
tags: [connector, mqtt, std, no-std]
sources:
  - id: manifest
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/Cargo.toml
    title: "aimdb-mqtt-connector Cargo.toml"
  - id: readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/README.md
    title: "aimdb-mqtt-connector README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: crates-io
    resource: https://crates.io/crates/aimdb-mqtt-connector
    title: "aimdb-mqtt-connector on crates.io"
generated: { by: "process:claude-code", at: "2026-12-22T20:50:41Z" }
verified: { by: "human:lxsaah", at: "2026-12-22T20:32:27Z" }
x-aimdb-crate-version: "0.9.2"
---

`aimdb-mqtt-connector` links records to MQTT topics in both directions.
One `MqttConnector` covers two backends: with no transport it uses
`rumqttc`, and with `.transport(..)` it runs `mountain-mqtt` over whatever
the adapter dials. The split is std versus `no_std`, not Tokio versus
Embassy.[^readme]

Each connector registers a link scheme, `mqtt` by default; give each
broker its own scheme with `.scheme(…)`. Two connectors on one scheme fail
at `build()`.[^readme] Inbound links accept MQTT topic filters and
`{name}` wildcards.[^v3] See [connectors](../concepts/connectors.md) and
[links](../concepts/links.md).

# Features

| Feature | What it enables |
| --- | --- |
| `std` | The `rumqttc` backend, from the `rumqttc-v4-next` fork |
| `tokio-native-tls`, `tokio-rustls` | TLS for `mqtts://`; pick one or neither |
| `embedded` | The `mountain-mqtt` backend over a caller-supplied transport |

With neither TLS feature, `mqtts://` fails at connect time with a message
naming the missing feature.[^manifest]

# Caveats

For Embassy builds, see [Embassy setup](../playbooks/embassy-setup.md).[^guide]

# Version

Workspace manifest version: 0.9.2.[^manifest] Latest on crates.io as of 2026-12-26: 0.9.1.[^crates-io]

[^manifest]: [aimdb-mqtt-connector Cargo.toml](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/Cargo.toml)
[^readme]: [aimdb-mqtt-connector README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-mqtt-connector/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^crates-io]: [aimdb-mqtt-connector on crates.io](https://crates.io/crates/aimdb-mqtt-connector)
