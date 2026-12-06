//! A key is declared once (#551): a second `configure` fails `build()`,
//! whatever it configures.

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

#[tokio::test]
async fn one_declaration_builds() {
    build_with(&[Some(BufferCfg::SingleLatest)]).await.unwrap();
}

/// Same buffer, different buffers, or one without a buffer: each fails, in
/// either order, with one error naming the key.
#[tokio::test]
async fn a_second_declaration_fails_build() {
    let ring = |capacity| Some(BufferCfg::SpmcRing { capacity });
    let pairs = [
        (Some(BufferCfg::SingleLatest), Some(BufferCfg::SingleLatest)),
        (Some(BufferCfg::SingleLatest), ring(8)),
        (ring(8), ring(16)),
        (Some(BufferCfg::SingleLatest), None),
    ];
    for (a, b) in pairs {
        for decls in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
            let errors = config_errors(build_with(&decls).await);
            assert_eq!(errors.len(), 1, "{decls:?}: {errors:?}");
            assert_eq!(errors[0].record_key, "dup.rec");
            assert_eq!(
                errors[0].message,
                "key already declared; declare each record once"
            );
        }
    }
}

/// The second declaration's closure does not run.
#[test]
fn a_second_declaration_is_not_applied() {
    let mut builder = crate::AimDbBuilder::new().runtime(Arc::new(MockRuntime));
    builder.configure(KEY, |_| {});
    let mut ran = false;
    builder.configure(KEY, |_| ran = true);
    assert!(!ran);
}
