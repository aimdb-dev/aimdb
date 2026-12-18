---
type: Playbook
title: "Write a connector"
description: "How a connector plugs into aimdb-core since 3.0: ConnectorBuilder, InboundDispatch, OutboundRoutes and one transport task."
tags: [connectors, spi, extending]
status: draft
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: v3
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md
    title: "AimDB v3.0.0 release notes"
  - id: checklist
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md
    title: "AimDB application checklist"
  - id: connector
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/connector.rs
    title: "aimdb-core connector module (ConnectorBuilder)"
  - id: routes
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/outbound/routes.rs
    title: "aimdb-core OutboundRoutes"
  - id: design-052
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/design/052-runtime-neutral-connectors.md
    title: "Design 052: Runtime-neutral connectors"
  - id: design-054
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/design/054-zero-alloc-connector-boundary.md
    title: "Design 054: Zero-allocation connector boundary"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

Use this to add a protocol AimDB does not support yet. The README
describes a new connector as one trait impl.[^root-readme] This page
reflects the 3.0 pull model. Design doc 012, the older connector guide,
still describes the removed `Connector` trait and
`spawn_outbound_publishers`.[^v3]

# Steps

1. **Check the existing connectors first.** A custom connector needs a named
   requirement that the existing APIs cannot meet.[^checklist]
2. **Implement `ConnectorBuilder`.** `scheme()` returns the URL scheme the
   connector serves. `build(db)` runs during `AimDbBuilder::build()` and
   returns the futures that `AimDbRunner::run()` drives.[^connector]
3. **Collect inbound routes.** Create
   `InboundDispatch::new(db, scheme, &grammar)`. The grammar is the
   connector's wildcard rules, or `&ExactGrammar` if it has none. Call
   `dispatch(topic, payload)` for each received message.[^connector]
4. **Collect outbound routes.** Create `OutboundRoutes::new(db, scheme)`,
   then pull messages in the transport task with `next().await`, or with
   `poll_stage` and `take_staged`.[^connector][^routes]
5. **Drive both directions from one task.** Core runs no task per route;
   the connector's own transport task handles inbound and outbound.[^v3]
6. **Stay runtime-neutral.** Take sockets, binders and clocks from an
   adapter through core's I/O traits rather than depending on Tokio or
   Embassy.[^design-052]
7. **Declare ownership.** Return `true` from `owns_scheme()` when `build()`
   claims every route of its scheme, so a second connector on the scheme
   fails at build. Return remotely writable keys from `writable_keys()`.[^connector]
8. **Measure.** The `b0_alloc_connector` bench measures allocations on
   the connector boundary.[^design-054]

# Examples

`aimdb-mqtt-connector` and `aimdb-tcp-connector` are in-tree references.
See also [connectors](../concepts/connectors.md).

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^v3]: [AimDB v3.0.0 release notes](https://github.com/aimdb-dev/aimdb/blob/main/docs/releases/v3.0.0.md)
[^checklist]: [AimDB application checklist](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-agent-checklist.md)
[^connector]: [aimdb-core connector module (ConnectorBuilder)](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/connector.rs)
[^routes]: [aimdb-core OutboundRoutes](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/outbound/routes.rs)
[^design-052]: [Design 052: Runtime-neutral connectors](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/052-runtime-neutral-connectors.md)
[^design-054]: [Design 054: Zero-allocation connector boundary](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/054-zero-alloc-connector-boundary.md)
