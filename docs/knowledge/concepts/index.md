# Concepts

The ideas an AimDB application is built from.

* [Buffers: SpmcRing, SingleLatest and Mailbox](buffers.md) - The three AimDB buffer types and what each lets a slow reader miss; the buffer decides how data moves.
* [Connectors](connectors.md) - Connectors move record values between AimDB and external systems (MQTT, KNX, Zenoh/ROS 2, WebSocket, TCP, serial, UDS).
* [Contract evolution and migration](contract-evolution.md) - How AimDB lets old and new nodes run side by side: versioned contracts, migration chains, envelopes and the aimdb.lock shape check.
* [Data contracts](data-contracts.md) - A data contract is a Rust type with a stable NAME@VERSION identity, shared by every node that exchanges it; traits add capabilities.
* [Links](links.md) - Links connect a record to an external address through a connector: link_from for inputs, link_to for outputs, publish/subscribe for contracts.
* [Orchestration with shared state](orchestration.md) - Tasks gate their work on a shared system-state record without polling: Shareable, .shared(), single_writer, WaitSet and Deadline.
* [Pipeline stages: source, tap, transform and join](pipeline-stages.md) - The builder verbs that produce and consume records: .source(), .simulate(), .tap(), .transform(), .transform_join() and .observe().
* [Records and typed keys](records-and-keys.md) - A record is a named, typed slot in an AimDB instance; Key<T> and Name<T> bind its name to its payload type.
* [Remote access with AimX](remote-access-aimx.md) - AimX is AimDB's remote access protocol (v4.0): NDJSON frames over UDS, TCP, serial and WebSocket, used by the CLI, MCP and browsers.
* [Runtime adapters](runtime-adapters.md) - AimDB code is runtime-agnostic; an adapter for Tokio, Embassy or WASM is the only platform-specific choice.
* [Write timestamps](write-timestamps.md) - Every record write is stamped from the instance's monotonic clock; reads return Stamped<T> with .value and .stamp().
