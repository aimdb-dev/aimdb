//! `.single_writer()` (#550): every writer kind counts, at `build()` and
//! after it.

use super::*;

/// The build-time writer kinds a single-writer record counts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Writer {
    Source,
    Transform,
    Link,
    Remote,
}

const WRITERS: [Writer; 4] = [
    Writer::Source,
    Writer::Transform,
    Writer::Link,
    Writer::Remote,
];

impl Writer {
    /// The name `build()` gives the kind in its error.
    fn kind(self) -> &'static str {
        match self {
            Writer::Source => "source",
            Writer::Transform => "transform",
            Writer::Link => "inbound link",
            Writer::Remote => "remote write access",
        }
    }
}

/// A connector granting remote write access to the records it names, like
/// an AimX server with a `ReadWrite` policy.
struct WritableConnector(Vec<String>);

impl crate::connector::ConnectorBuilder for WritableConnector {
    fn build<'a>(
        &'a self,
        _db: &'a crate::AimDb,
    ) -> Pin<
        Box<
            dyn Future<Output = DbResult<Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn scheme(&self) -> &str {
        "aimx"
    }
    fn writable_keys(&self) -> Vec<String> {
        self.0.clone()
    }
}

const KEY: crate::Name<TestRecord> = crate::Name::new("sw.rec");

/// Builds a db holding `sw.rec` with the given writers (and the flag when
/// `single`), plus the transform's input record.
async fn build_with(
    writers: &[Writer],
    single: bool,
) -> DbResult<(crate::AimDb, crate::builder::AimDbRunner)> {
    let input = crate::Name::<TestRecord>::new("sw.input");
    let writable = if writers.contains(&Writer::Remote) {
        vec!["sw.rec".to_string()]
    } else {
        Vec::new()
    };
    let mut builder = crate::AimDbBuilder::new()
        .runtime(Arc::new(MockRuntime))
        .with_connector(NoopConnectorBuilder)
        .with_connector(WritableConnector(writable));
    builder.configure(input, |reg| {
        reg.buffer_raw(Box::new(MockBuffer));
    });
    let writers = writers.to_vec();
    builder.configure(KEY, move |reg| {
        reg.buffer_raw(Box::new(MockBuffer));
        if single {
            reg.single_writer();
        }
        for w in writers {
            match w {
                Writer::Source => {
                    reg.input(Counter);
                }
                Writer::Transform => {
                    reg.transform(input, |b| b.map(|v| Some(v.clone())));
                }
                Writer::Link => {
                    reg.input(InboundLink::new("mqtt://a").with_deserializer(de));
                }
                // Granted by the connector, nothing to configure.
                Writer::Remote => {}
            }
        }
    });
    builder.build().await
}

fn invalid_operation(err: crate::DbError) -> String {
    match err {
        crate::DbError::InvalidOperation { reason, .. } => reason,
        other => panic!("expected InvalidOperation, got {other:?}"),
    }
}

/// Each pair of writer kinds fails `build()`, naming the key and both kinds.
#[tokio::test]
async fn each_pair_of_writers_fails_build() {
    for (i, &a) in WRITERS.iter().enumerate() {
        for &b in &WRITERS[i + 1..] {
            let errors = config_errors(build_with(&[a, b], true).await);
            assert_eq!(errors.len(), 1, "{a:?} + {b:?}: {errors:?}");
            assert_eq!(errors[0].record_key, "sw.rec");
            assert_eq!(
                errors[0].message,
                alloc::format!(
                    "conflicting writers: single-writer record has {} + {}; \
                     it takes exactly one",
                    a.kind(),
                    b.kind()
                ),
            );
        }
    }
}

/// One writer of each kind builds.
#[tokio::test]
async fn a_single_writer_of_each_kind_builds() {
    for w in WRITERS {
        build_with(&[w], true)
            .await
            .unwrap_or_else(|e| panic!("{w:?} alone: {e:?}"));
    }
}

/// Without the flag, remote write access is not counted at build time.
#[tokio::test]
async fn remote_access_next_to_a_source_builds_without_the_flag() {
    build_with(&[Writer::Source, Writer::Remote], false)
        .await
        .expect("builds without .single_writer()");
}

/// A single-writer record with a build-time writer refuses runtime
/// producers — the inbound link and remote write access included.
#[tokio::test]
async fn producer_refused_on_single_writer_with_build_time_writer() {
    for (w, holder) in [
        (Writer::Source, "a source"),
        (Writer::Transform, "a transform"),
        (Writer::Link, "an inbound link"),
        (Writer::Remote, "remote write access"),
    ] {
        let (db, _runner) = build_with(&[w], true).await.expect("builds");
        let expected = alloc::format!("record 'sw.rec' already has {holder} writing it");
        for reason in [
            invalid_operation(db.producer(KEY).err().expect("producer refused")),
            invalid_operation(
                db.produce(KEY, TestRecord { value: 1 })
                    .expect_err("produce refused"),
            ),
        ] {
            assert!(reason.contains(&expected), "{w:?}: {reason}");
        }
    }
}

/// A passive single-writer record hands out exactly one producer, and
/// dropping it does not release the record.
#[tokio::test]
async fn passive_single_writer_hands_out_one_producer() {
    let (db, _runner) = build_with(&[], true).await.expect("builds");
    let first = db.producer(KEY).expect("first producer");
    drop(first);

    let expected = "record 'sw.rec' already has a runtime producer (single-writer record)";
    for reason in [
        invalid_operation(db.producer(KEY).err().expect("second producer refused")),
        invalid_operation(
            db.produce(KEY, TestRecord { value: 1 })
                .expect_err("produce refused"),
        ),
    ] {
        assert!(reason.contains(expected), "{reason}");
    }
}

/// `produce()` is a runtime writer too: the first call claims the record.
#[tokio::test]
async fn produce_claims_a_single_writer_record() {
    let (db, _runner) = build_with(&[], true).await.expect("builds");
    db.produce(KEY, TestRecord { value: 1 })
        .expect("first write");
    db.producer(KEY)
        .err()
        .expect("producer refused after produce");
}

/// A single-writer record with remote access, granted remote write access
/// by a connector or not.
#[cfg(feature = "remote")]
async fn remote_db(granted: bool) -> (crate::AimDb, crate::builder::AimDbRunner) {
    let writable = if granted {
        vec!["sw.rec".to_string()]
    } else {
        Vec::new()
    };
    let mut builder = crate::AimDbBuilder::new()
        .runtime(Arc::new(MockRuntime))
        .with_connector(WritableConnector(writable));
    builder.configure(KEY, |reg| {
        reg.buffer_raw(Box::new(MockBuffer))
            .single_writer()
            .with_remote_access();
    });
    builder.build().await.expect("builds")
}

/// Remote writes reach a single-writer record only when a connector grants
/// remote write access to it.
#[cfg(feature = "remote")]
#[tokio::test]
async fn remote_write_needs_granted_access_on_single_writer() {
    let value = || serde_json::json!({ "value": 1 });

    let (granted, _runner) = remote_db(true).await;
    granted
        .set_record_from_json("sw.rec", value())
        .expect("remote write is the record's writer");

    let (not_granted, _runner) = remote_db(false).await;
    match not_granted.set_record_from_json("sw.rec", value()) {
        Err(crate::DbError::PermissionDenied { .. }) => {}
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}
