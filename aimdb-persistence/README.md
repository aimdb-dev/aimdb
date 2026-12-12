# aimdb-persistence

Optional persistence layer for AimDB. Adds long-term record history to any
AimDB database without touching `aimdb-core` — persistence is implemented as a
**buffer subscriber**, just like `.tap()`, keeping it fully within AimDB's
existing producer–consumer architecture.

## Overview

`aimdb-persistence` provides the traits and extension methods that wire a
pluggable storage backend into the AimDB builder and query API:

| Crate component | What it adds |
|---|---|
| [`PersistenceBackend`] trait | Interface for concrete backends (SQLite, Postgres, …) |
| `AimDbBuilderPersistExt` | `.with_persistence(backend, retention)` on the builder |
| `RecordRegistrarPersistExt` | `.persist()` on record configuration |
| `AimDbQueryExt` | `.query_latest()` / `.query_range()` on a live `AimDb<R>` |

For a concrete backend, add [`aimdb-persistence-sqlite`](../aimdb-persistence-sqlite/README.md).

## Installation

```toml
[dependencies]
aimdb-persistence        = "0.3"
aimdb-persistence-sqlite = "0.3"          # or another backend
```

Optional features:

```toml
# Enable structured logging via the `tracing` crate
aimdb-persistence = { version = "0.3", features = ["tracing"] }
```

## Quick Start

```rust
use std::sync::Arc;
use std::time::Duration;

use aimdb_core::AimDbBuilder;
use aimdb_persistence::{AimDbBuilderPersistExt, AimDbQueryExt, RecordRegistrarPersistExt};
use aimdb_persistence_sqlite::SqliteBackend;
use aimdb_tokio_adapter::TokioAdapter;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Accuracy {
    value: f64,
    city: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Arc::new(TokioAdapter::new()?);

    // 1. Create a backend — keeps data for 7 days.
    let backend = Arc::new(SqliteBackend::new("./data/history.db")?);

    let mut builder = AimDbBuilder::new()
        .runtime(runtime)
        .with_persistence(backend, Duration::from_secs(7 * 24 * 3600));

    // 2. Opt individual records into persistence.
    let record_1 = aimdb_core::Name::<Accuracy>::new("accuracy.vienna");
    builder.configure(record_1, |reg| {
        reg.persist();
    });
    let record_2 = aimdb_core::Name::<Accuracy>::new("accuracy.berlin");
    builder.configure(record_2, |reg| {
        reg.persist();
    });

    let db = builder.build().await?;

    // 3. Query historical data. `*` is one segment, so `accuracy.*` covers
    //    both cities.
    let latest: Vec<Accuracy> = db.query_latest("accuracy.*", 10).await?;
    println!("Latest 10 per city: {} rows total", latest.len());

    let since = 1_700_000_000_000_u64; // Unix ms
    let until = 1_800_000_000_000_u64;
    let range: Vec<Accuracy> = db.query_range("accuracy.vienna", since, until, None).await?;
    println!("Vienna in range: {} rows", range.len());

    Ok(())
}
```

## Architecture

```
  AimDB producer / connector
          │
          ▼
  ┌───────────────┐
  │  Record buffer │  ← typed ring / latest / SPMC
  └───────┬───────┘
          │ tap (side-effect subscriber)
          ▼
  ┌────────────────────┐
  │  Persistence sub.  │  (spawned by .persist())
  │  serde_json::to_   │
  │  value(&T)         │
  └────────┬───────────┘
           │ async write
           ▼
  ┌─────────────────────┐
  │  PersistenceBackend │  ← trait object (SqliteBackend, …)
  └─────────────────────┘
```

**Key design properties:**

- **Zero coupling to `aimdb-core`** — persistence is an optional crate; the
  core crate has no dependency on storage types.
- **Runtime-agnostic** — the subscriber serialises values synchronously and
  delegates I/O to the backend trait, which is responsible for its own async
  strategy.
- **Retention via `on_start()` hook** — a cleanup task is registered during
  `with_persistence()` and runs once at startup, then every 24 hours. It
  deletes rows older than the retention but keeps each record's newest row,
  so a value that has not changed in a long time is still there.

## API Reference

### Builder extension

```rust
// Configure backend + retention in one call.
builder.with_persistence(
    Arc::new(SqliteBackend::new("./db")?),
    Duration::from_secs(30 * 24 * 3600), // 30-day retention
);
```

### Record registration

```rust
let record_3 = aimdb_core::Name::<MyRecord>::new("my_record.key");
builder.configure(record_3, |reg| {
    reg.persist();
});
```

History is stored under the record key (`my_record.key` here), so a history
query returns rows with that key as their name.

`T` must implement `serde::Serialize`. `.with_remote_access()` is **not**
required — the persistence subscriber taps the typed buffer directly.

### Query methods

A record pattern is MQTT-style over dot-separated keys, the grammar
subscriptions use: `*` covers exactly one segment, `#` zero or more, and a
wildcard is always a whole segment. So `my_record.*` matches `my_record.vienna`
but not `my_record.vienna.raw`; `my_record.#` matches both. Reach for `*` at a
known depth, `#` where it varies. A key with no dots is a single segment, so no
pattern can partition it.

```rust
use aimdb_persistence::AimDbQueryExt;

// Latest N values per matching record.
let latest: Vec<MyRecord> = db.query_latest("my_record.*", 5).await?;

// All values in a time range (Unix milliseconds), no row limit.
let range: Vec<MyRecord> = db
    .query_range("my_record.vienna", start_ms, end_ms, None)
    .await?;

// Time range with at most 100 rows per matching record.
let capped: Vec<MyRecord> = db
    .query_range("my_record.*", start_ms, end_ms, Some(100))
    .await?;

// Untyped query (returns raw JSON — used by the AimX protocol handler).
// `#`, not `*`: remote callers key at whatever depth they registered.
use aimdb_persistence::QueryParams;
let raw = db.query_raw("my_record.#", QueryParams {
    limit_per_record: Some(1),
    ..Default::default()
}).await?;
```

`query_latest` applies `limit_per_record` rows per matching record.
`query_range` accepts an optional `limit_per_record` — pass `None` for all
matching rows, or `Some(n)` to cap results per record name.

### From the CLI and MCP

`with_persistence` also serves the AimX `record.query` method, so the history
of every persisted record is one command away:

```bash
aimdb record history temp.vienna --since 24h      # newest 50 rows of the last day
aimdb record history 'temp.*' --limit 10 -f json  # newest 10 per matching record
```

The MCP server offers the same as the `query_record` tool. Both send a limit
of 50 rows unless told otherwise, and the limit keeps the **newest** rows of
the range. Without `with_persistence` the instance answers `not_found`, which
both report as "history is not enabled on this instance".

### Downsampling

Neither the backend nor `record.query` downsamples: which value represents an
interval (the last one, the mean, min and max, ...) depends on the data. To
keep a coarser history, write it into a second record and persist that one.
After `build()`, a timer loop reads the raw record and writes its value into
the downsampled record once per interval:

```rust
use aimdb_persistence::AimDbQueryExt;

let raw = aimdb_core::Name::<Temperature>::new("temp.vienna");
let per_minute = aimdb_core::Name::<Temperature>::new("temp.vienna.per_minute");
builder.configure(per_minute, |reg| {
    reg.buffer(BufferCfg::SingleLatest).persist();
});

let (db, runner) = builder.build().await?;
let sampler = db.clone();
tokio::spawn(async move {
    let raw_reader = sampler.consumer(raw).expect("raw record");
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        // A buffer with a latest value (`SingleLatest`, `Mailbox`).
        if let Some(sample) = raw_reader.latest() {
            let _ = sampler.produce(per_minute, sample.value);
        }
        // For an `SpmcRing`, where `latest()` is always `None`, read the
        // newest stored row instead (the raw record must be persisted too):
        // if let Ok(mut rows) = sampler.query_latest::<Temperature>("temp.vienna", 1).await {
        //     if let Some(value) = rows.pop() { let _ = sampler.produce(per_minute, value); }
        // }
    }
});
runner.run().await;
```

`aimdb record history temp.vienna.per_minute` then queries it like any other
record, other stages can read it, and it shows up in the graph. Two things to
know:

- The loop writes on every tick, even when the source has gone quiet: the
  downsampled history then repeats the last value. Compare the raw record's
  write stamp (`sample.stamp()`) between ticks to skip unchanged values.
- The graph shows the downsampled record without an edge from the raw one:
  the loop is application code, not a declared stage.

On a runtime other than Tokio, sleep with `RuntimeContext::sleep()` instead of
`tokio::time::sleep`.

## Error Handling

```rust
use aimdb_persistence::PersistenceError;

match db.query_latest::<MyRecord>("my_record.*", 10).await {
    Ok(rows) => { /* … */ }
    Err(PersistenceError::NotConfigured) => {
        // .with_persistence() was not called on the builder
    }
    Err(PersistenceError::Backend(msg)) => {
        // Storage-layer error (e.g. disk full, SQLite locked)
        eprintln!("Backend error: {msg}");
    }
    Err(PersistenceError::BackendShutdown) => {
        // Writer thread or channel unexpectedly closed
    }
    Err(e) => eprintln!("Other: {e}"),
}
```

Rows that fail to deserialise as `T` are skipped and reported through the enabled
logging destinations rather than failing the entire query.

## Implementing a Custom Backend

```rust
use aimdb_persistence::backend::{BoxFuture, PersistenceBackend, QueryParams, StoredValue};
use aimdb_persistence::PersistenceError;
use serde_json::Value;

struct MyBackend { /* … */ }

impl PersistenceBackend for MyBackend {
    fn store<'a>(
        &'a self,
        record_name: &'a str,
        value: &'a Value,
        timestamp: u64,
    ) -> BoxFuture<'a, Result<(), PersistenceError>> {
        Box::pin(async move {
            // persist (record_name, value, timestamp) …
            Ok(())
        })
    }

    fn query<'a>(
        &'a self,
        record_pattern: &'a str,
        params: QueryParams,
    ) -> BoxFuture<'a, Result<Vec<StoredValue>, PersistenceError>> {
        Box::pin(async move {
            // query by pattern, honouring params.limit_per_record /
            // start_time / end_time …
            Ok(vec![])
        })
    }

    fn cleanup(&self, older_than: u64) -> BoxFuture<'_, Result<u64, PersistenceError>> {
        Box::pin(async move {
            // delete rows where stored_at < older_than, return count deleted
            Ok(0)
        })
    }
}
```

## Features

| Feature | Default | Description |
|---|---|---|
| `std` | yes | Enables `std`-backed types; required for Tokio runtimes |
| `log` | no | Forward operational events through the `log` facade |
| `tracing` | no | Emit structured log events via the `tracing` crate |

Operational failures are reported as internal typed events. Enable `tracing`
or `log` to forward them to the corresponding facade destination; both may
be enabled together. Their log target is `aimdb_persistence::events`.

## Related Crates

| Crate | Role |
|---|---|
| [`aimdb-persistence-sqlite`](../aimdb-persistence-sqlite/README.md) | SQLite backend (bundled, WAL mode, dedicated writer thread) |
| [`aimdb-core`](../aimdb-core/README.md) | Core AimDB types; `Extensions` TypeMap |
| [`aimdb-tokio-adapter`](../aimdb-tokio-adapter/README.md) | Tokio runtime adapter |

## License

See [LICENSE](../LICENSE).
