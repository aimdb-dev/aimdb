---
type: Concept
title: "Records and typed keys"
description: "A record is a named, typed slot in an AimDB instance; Key<T> and Name<T> bind its name to its payload type."
tags: [core, records, keys]
sources:
  - id: root-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/README.md
    title: "AimDB README"
  - id: core-readme
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md
    title: "aimdb-core README"
  - id: guide
    resource: https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md
    title: "AimDB usage guide"
  - id: registrar
    resource: https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs
    title: "aimdb-core registrar API docs"
generated: { by: "claude/claude-opus-5-5", at: "2026-12-18T20:42:57Z" }
verified: { by: "human:lxsaah", at: "2026-12-18T21:15:35Z" }
---

A record is the unit of data in AimDB. Each instance keeps its records in
memory; a record can hold the latest reading or buffer a stream of
readings for tasks.[^root-readme] A record pairs a key with a Rust type, and
the builder ties key, type, [buffer](buffers.md), producer and consumers
together.[^core-readme]

# Declaring keys

Declare a record once and reuse the declaration for registration,
reads, writes, transforms and links.[^guide]

- `Key<T>` from [aimdb-data-contracts](../crates/aimdb-data-contracts.md)
  names a record whose payload is a [data contract](data-contracts.md). The
  key is the only source of the record's schema.[^guide]
- `Name<T>` from `aimdb-core` names local typed data. It reports no
  contract schema, even when `T` implements `SchemaType`.[^guide]
- A `RecordKey` enum from [aimdb-derive](../crates/aimdb-derive.md) needs
  `#[record_key(contract = T, prefix = "...")]` or
  `#[record_key(payload = T)]`.[^guide]

`configure`, transforms and joins need a static key. For runtime names,
declare `Key::<T>::interned(&name)` or `Name::<T>::interned(&name)` first.[^guide]

# Declared and undeclared registrars

`configure` passes a registrar typed by whether the key declares a
contract. The contract verbs (`publish`, `subscribe`, `linked_to`,
`linked_from` and `.observe()`) exist only on the `Declared` state, so
using one on a `Name<T>` record is a compile error. The raw `.link_to()`
and `.link_from()` work in both states.[^guide]

# Writers

By default a record has one build-time writer: a source, a transform or
inbound links. `.single_writer()` makes the record refuse any second
writer.[^registrar] Each record has a write timestamp; see
[write timestamps](write-timestamps.md).

# Examples

```rust
const INDOOR: Key<Temperature> = Key::new("temp.indoor");
const COUNT: Name<u64> = Name::new("internal.count");
builder.configure(INDOOR, |r| { r.buffer(BufferCfg::SingleLatest); });
```

[^root-readme]: [AimDB README](https://github.com/aimdb-dev/aimdb/blob/main/README.md)
[^core-readme]: [aimdb-core README](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/README.md)
[^guide]: [AimDB usage guide](https://github.com/aimdb-dev/aimdb/blob/main/docs/aimdb-usage-guide.md)
[^registrar]: [aimdb-core registrar API docs](https://github.com/aimdb-dev/aimdb/blob/main/aimdb-core/src/typed_api/registrar.rs)
