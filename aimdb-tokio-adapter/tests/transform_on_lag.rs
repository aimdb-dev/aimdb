//! `OnLag` on single-input transforms (#565), over a real Tokio ring.
//!
//! The transforms subscribe during `build()` (#564), so writing before the
//! runner starts overflows their readers deterministically: a ring of
//! capacity two holding five writes reports lag, then holds 4 and 5.
//! The policy unit tests in core check the reported events.

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{AimDbBuilder, DbError, Name, OnLag};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use tokio::time::timeout;

#[derive(Clone, Debug, PartialEq)]
struct Cmd(u32);

#[derive(Clone, Debug, PartialEq)]
struct Derived(u32);

const OUT: BufferCfg = BufferCfg::SpmcRing { capacity: 16 };
const WAIT: Duration = Duration::from_secs(2);

#[tokio::test]
async fn skip_goes_on_and_stop_ends_on_the_same_overflowed_ring() {
    let cmd = Name::<Cmd>::new("lag::cmd");
    let default = Name::<Derived>::new("lag::default");
    let skip = Name::<Derived>::new("lag::skip");
    let stop = Name::<Derived>::new("lag::stop");

    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter::new().unwrap()));
    b.configure(cmd, |reg| {
        reg.buffer(BufferCfg::SpmcRing { capacity: 2 });
    });
    b.configure(default, |reg| {
        reg.buffer(OUT)
            .transform(cmd, |t| t.map(|c: &Cmd| Some(Derived(c.0))));
    });
    b.configure(skip, |reg| {
        reg.buffer(OUT).transform(cmd, |t| {
            t.map(|c: &Cmd| Some(Derived(c.0))).on_lag(OnLag::Skip)
        });
    });
    b.configure(stop, |reg| {
        reg.buffer(OUT).transform(cmd, |t| {
            t.map(|c: &Cmd| Some(Derived(c.0))).on_lag(OnLag::Stop)
        });
    });

    let (db, runner) = b.build().await.unwrap();
    let mut default_out = db.subscribe(default).unwrap();
    let mut skip_out = db.subscribe(skip).unwrap();
    let mut stop_out = db.subscribe(stop).unwrap();

    // Every transform is subscribed; none has polled yet.
    for v in 1..=5 {
        db.produce(cmd, Cmd(v)).unwrap();
    }
    tokio::spawn(runner.run());

    for out in [&mut default_out, &mut skip_out] {
        for expected in [4, 5] {
            let v = timeout(WAIT, out.recv()).await.unwrap().unwrap();
            assert_eq!(v.value, Derived(expected));
        }
    }

    // A later write reaches the `Skip` transforms only.
    db.produce(cmd, Cmd(6)).unwrap();
    for out in [&mut default_out, &mut skip_out] {
        let v = timeout(WAIT, out.recv()).await.unwrap().unwrap();
        assert_eq!(v.value, Derived(6));
    }

    // The runner polled every stage before any output above existed, and
    // the `Stop` transform ended on that first poll.
    assert!(
        matches!(stop_out.try_recv(), Err(DbError::BufferEmpty)),
        "Stop emits nothing from the retained values or the later write"
    );
}
