---
type: Concept
title: "Links"
description: "Links connect a record to an external address through a connector: link_from for inputs, link_to for outputs, publish/subscribe for contracts."
tags: [core, links, connectors]
sources:
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: connector
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/connector.rs
    title: "aimdb-core connector module"
  - id: linkable
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/linkable.rs
    title: "aimdb-data-contracts linkable module"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

A link attaches a record to an address such as `mqtt://sensors/temp`.
`.link_from()` is an input and `.link_to()` is an output.[^guide] The URL
scheme selects the [connector](connectors.md).[^connector]

# Forms

- **Contract links.** For a `Linkable` contract,
  `reg.input(subscribe(handle, "addr"))` and
  `reg.output(publish(handle, "addr"))` use the contract's own wire
  format. They compile only on a record declared with `Key<T>` or
  `contract = T`.[^linkable]
- **Raw links.** `link_from(..).with_deserializer(..).finish()` is the escape
  hatch for payloads that are not a contract's wire format, such as a KNX
  byte.[^guide]
- **Links as values.** `InboundLink` and `OutboundLink` build a link before
  its record exists. `reg.input(..)` and `reg.output(..)` register it.
  `builder.connect(..)` returns a handle, and `on` takes an address without a
  scheme.[^guide]
- **Wildcards.** Inbound links accept patterns such as
  `mqtt://sensors/{device}/temp`. Outbound links reject `{…}` topics at
  `build()`.[^v3]

# What is checked where

A record not buildable from an input's event, a non-`Linkable` contract
at `publish` or `subscribe`, a wrong direction, or one device channel
wired twice fails at compile time. A wrong scheme or two writer kinds on
one record fails at `build()`.[^guide] Several inbound links on one record
are allowed.[^guide]

# Diagnostics

Each inbound route counts accepted values and rejections by reason, and
keeps the last rejection. With `observability`, these appear in record
metadata over [AimX](remote-access-aimx.md).[^guide]

[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^connector]: [aimdb-core connector module](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/connector.rs)
[^linkable]: [aimdb-data-contracts linkable module](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-data-contracts/src/linkable.rs)
