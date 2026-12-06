//! A record declared twice must agree on its buffer configuration (#551).

use super::*;
use crate::buffer::BufferCfg;

const KEY: crate::Name<TestRecord> = crate::Name::new("dup.rec");

/// Declares `dup.rec` once per entry, with that buffer (or none), in order.
async fn build_with(
    decls: &[Option<BufferCfg>],
) -> DbResult<(crate::AimDb, crate::builder::AimDbRunner)> {
    let mut builder = crate::AimDbBuilder::new()
        .runtime(Arc::new(MockRuntime))
        .with_connector(NoopConnectorBuilder);
    for cfg in decls.iter().cloned() {
        builder.configure(KEY, move |reg| {
            if let Some(cfg) = cfg {
                reg.buffer_with_cfg(Box::new(MockBuffer), cfg);
            }
        });
    }
    builder.build().await
}

/// Builds both orders of `a` and `b`, which must conflict.
async fn assert_conflict(a: BufferCfg, b: BufferCfg) {
    for (first, then) in [(&a, &b), (&b, &a)] {
        let errors = config_errors(build_with(&[Some(first.clone()), Some(then.clone())]).await);
        assert_eq!(errors.len(), 1, "{first} then {then}: {errors:?}");
        assert_eq!(errors[0].record_key, "dup.rec");
        assert_eq!(
            errors[0].message,
            alloc::format!(
                "key already registered with a different buffer configuration: \
                 {first} first, then {then}"
            ),
        );
    }
}

#[tokio::test]
async fn same_buffer_twice_builds() {
    for cfg in [
        BufferCfg::SingleLatest,
        BufferCfg::SpmcRing { capacity: 8 },
        BufferCfg::Mailbox,
    ] {
        build_with(&[Some(cfg.clone()), Some(cfg.clone())])
            .await
            .unwrap_or_else(|e| panic!("{cfg} twice: {e:?}"));
    }
}

#[tokio::test]
async fn single_latest_vs_spmc_ring_fails() {
    assert_conflict(BufferCfg::SingleLatest, BufferCfg::SpmcRing { capacity: 8 }).await;
}

#[tokio::test]
async fn ring_capacities_differ_fails() {
    assert_conflict(
        BufferCfg::SpmcRing { capacity: 8 },
        BufferCfg::SpmcRing { capacity: 16 },
    )
    .await;
}

#[tokio::test]
async fn declaration_without_buffer_builds() {
    let cfg = BufferCfg::SingleLatest;
    for decls in [[Some(cfg.clone()), None], [None, Some(cfg.clone())]] {
        let (db, _runner) = build_with(&decls)
            .await
            .unwrap_or_else(|e| panic!("{decls:?}: {e:?}"));
        let rec = db.inner().get_typed_record_by_key(KEY).unwrap();
        assert_eq!(rec.buffer_cfg(), Some(&cfg), "{decls:?}");
    }
}
