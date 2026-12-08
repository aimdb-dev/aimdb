//! `WaitSet` and `Deadline` on Tokio (design 064 §6.2).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{AimDb, AimDbBuilder, DbError, Deadline, Name, WaitSet, Waited};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};

const HIGH: Name<u32> = Name::new("test.high");
const LOW: Name<u32> = Name::new("test.low");
const SMALL: Name<u32> = Name::new("test.small");
const LATEST: Name<u32> = Name::new("test.latest");

#[derive(Debug, PartialEq, Eq)]
enum Ev {
    High(u32),
    Low(u32),
    Latest(u32),
    Lagged,
    Closed,
}

async fn db() -> AimDb {
    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    b.configure(HIGH, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 16 });
    });
    b.configure(LOW, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 16 });
    });
    b.configure(SMALL, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 2 });
    });
    b.configure(LATEST, |r| {
        r.buffer(BufferCfg::SingleLatest);
    });
    let (db, runner) = b.build().await.unwrap();
    tokio::spawn(runner.run());
    db
}

fn high_low(db: &AimDb) -> WaitSet<Ev> {
    WaitSet::new()
        .on(db.consumer(HIGH).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::High(v.value))
        })
        .on(db.consumer(LOW).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::Low(v.value))
        })
}

async fn wait<E>(ws: &mut WaitSet<E>, d: &mut Deadline) -> Waited<E> {
    tokio::time::timeout(Duration::from_secs(5), ws.wait(d))
        .await
        .expect("wait hung")
}

#[tokio::test]
async fn registration_order_is_priority() {
    let db = db().await;
    let mut ws = high_low(&db);
    db.produce(LOW, 1).unwrap();
    db.produce(HIGH, 2).unwrap();
    db.produce(LOW, 3).unwrap();
    db.produce(HIGH, 4).unwrap();

    let mut d = Deadline::none();
    let mut got = Vec::new();
    for _ in 0..4 {
        match wait(&mut ws, &mut d).await {
            Waited::Event(e) => got.push(e),
            other => panic!("{other:?}"),
        }
    }
    // Both high values first, although a low one was written first; the
    // low input kept both of its values meanwhile.
    assert_eq!(got, [Ev::High(2), Ev::High(4), Ev::Low(1), Ev::Low(3)]);
}

#[tokio::test]
async fn none_skips_and_keeps_polling_that_input() {
    let db = db().await;
    let mut ws = WaitSet::new().on(db.consumer(HIGH).unwrap().subscribe(), |r| {
        r.ok()
            .filter(|v| v.value % 2 == 0)
            .map(|v| Ev::High(v.value))
    });
    for v in [1, 3, 4] {
        db.produce(HIGH, v).unwrap();
    }
    assert_eq!(
        wait(&mut ws, &mut Deadline::none()).await,
        Waited::Event(Ev::High(4))
    );
}

#[tokio::test]
async fn lag_is_passed_to_map_and_the_input_continues() {
    let db = db().await;
    let mut ws = WaitSet::new().on(db.consumer(SMALL).unwrap().subscribe(), |r| {
        Some(match r {
            Ok(v) => Ev::High(v.value),
            Err(DbError::BufferLagged { .. }) => Ev::Lagged,
            Err(e) => panic!("{e:?}"),
        })
    });
    for v in 0..5 {
        db.produce(SMALL, v).unwrap();
    }
    let mut d = Deadline::none();
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::Lagged));
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::High(3)));
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::High(4)));
}

#[tokio::test]
async fn expired_deadline_wins_over_a_ready_input() {
    let db = db().await;
    let ctx = db.runtime_ctx();
    let mut ws = high_low(&db);
    let mut d = Deadline::new(&ctx, Some(Duration::from_millis(20)));
    tokio::time::sleep(Duration::from_millis(40)).await;
    db.produce(HIGH, 1).unwrap();

    assert_eq!(wait(&mut ws, &mut d).await, Waited::Timeout);
    assert!(!d.is_armed());
    // The input kept its value for the next call.
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::High(1)));
}

#[tokio::test]
async fn a_busy_single_latest_input_cannot_hold_off_the_deadline() {
    let db = db().await;
    let ctx = db.runtime_ctx();
    let mut ws = WaitSet::new().on(db.consumer(LATEST).unwrap().subscribe(), |r| {
        r.ok().map(|v| Ev::Latest(v.value))
    });
    let writer = {
        let db = db.clone();
        tokio::spawn(async move {
            for v in 0u32..u32::MAX {
                db.produce(LATEST, v).unwrap();
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
    };
    let start = tokio::time::Instant::now();
    let mut d = Deadline::new(&ctx, Some(Duration::from_millis(50)));
    let mut events = 0;
    loop {
        match wait(&mut ws, &mut d).await {
            Waited::Event(_) => events += 1,
            Waited::Timeout => break,
            Waited::Closed => panic!("closed"),
        }
    }
    writer.abort();
    assert!(events > 0, "the input was busy");
    assert!(
        start.elapsed() < Duration::from_millis(200),
        "{:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn deadline_fires_once() {
    let db = db().await;
    let ctx = db.runtime_ctx();
    let mut ws = high_low(&db);
    let mut d = Deadline::new(&ctx, Some(Duration::from_millis(10)));
    assert!(d.is_armed());
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Timeout);
    assert!(!d.is_armed());
    // Unarmed now: the next wait returns only on an input.
    let second = tokio::time::timeout(Duration::from_millis(50), ws.wait(&mut d)).await;
    assert!(second.is_err(), "fired twice: {second:?}");
}

#[tokio::test]
async fn dropping_a_deadline_cancels_its_timeout() {
    let db = db().await;
    let ctx = db.runtime_ctx();
    let mut ws = high_low(&db);
    drop(Deadline::new(&ctx, Some(Duration::from_millis(5))));
    let mut d = Deadline::none();
    tokio::time::sleep(Duration::from_millis(20)).await;
    db.produce(LOW, 7).unwrap();
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::Low(7)));
}

/// Readers close when their buffer is dropped with the database (Tokio
/// only). The close is mapped once; then, with no deadline, `Closed`.
#[tokio::test]
async fn closed_inputs_then_closed() {
    let db = db().await;
    let mut ws: WaitSet<Ev> = WaitSet::new()
        .on(db.consumer(HIGH).unwrap().subscribe(), |r| match r {
            Ok(v) => Some(Ev::High(v.value)),
            Err(_) => Some(Ev::Closed), // reported
        })
        .on(db.consumer(LOW).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::Low(v.value)) // close skipped
        });
    db.produce(HIGH, 1).unwrap();
    let ctx = db.runtime_ctx();
    drop(db);
    tokio::task::yield_now().await;

    let mut d = Deadline::none();
    // Still-buffered values come first, then the close.
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::High(1)));
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::Closed));
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Closed);
    assert_eq!(ws.open_inputs(), 0);

    // An armed deadline still fires with every input closed.
    let mut d = Deadline::new(&ctx, Some(Duration::from_millis(10)));
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Timeout);
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Closed);
}

const BIG: Name<u32> = Name::new("test.big");
const CMD: Name<u32> = Name::new("test.cmd");

/// #559: a ring registered before a mailbox keeps its priority even after
/// Tokio's cooperative budget (128 per task poll) runs out mid-burst.
#[tokio::test]
async fn priority_holds_past_the_cooperative_budget() {
    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    b.configure(BIG, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 512 });
    });
    b.configure(CMD, |r| {
        r.buffer(BufferCfg::Mailbox);
    });
    let (db, runner) = b.build().await.unwrap();
    tokio::spawn(runner.run());

    let mut ws = WaitSet::new()
        .on(db.consumer(BIG).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::High(v.value))
        })
        .on(db.consumer(CMD).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::Low(v.value))
        });
    for v in 0..300 {
        db.produce(BIG, v).unwrap();
    }
    db.produce(CMD, 1).unwrap();

    let mut d = Deadline::none();
    for v in 0..300 {
        assert_eq!(
            wait(&mut ws, &mut d).await,
            Waited::Event(Ev::High(v)),
            "at {v}"
        );
    }
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::Low(1)));
}

/// A deadline that expired before the waiter ran wins, although its sleep
/// was registered earlier and a value is ready (design 064 §8, "expiry at
/// the poll boundary"), with Tokio's paused clock. Tokio's `advance` also
/// fires the sleep, so this passes on the sleep alone; the unit tests in
/// `aimdb_core::wait` cover expiry decided on the clock with a sleep that
/// never completes.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn expiry_at_the_poll_boundary_beats_a_queued_value() {
    let db = db().await;
    let ctx = db.runtime_ctx();
    let mut ws = high_low(&db);
    let mut d = Deadline::new(&ctx, Some(Duration::from_millis(100)));

    // One poll registers the sleep with the timer.
    let first = std::future::poll_fn(|cx| Poll::Ready(ws.poll_wait(&mut d, cx))).await;
    assert!(first.is_pending(), "{first:?}");

    db.produce(HIGH, 1).unwrap();
    tokio::time::advance(Duration::from_millis(100)).await;

    assert_eq!(wait(&mut ws, &mut d).await, Waited::Timeout);
    assert_eq!(wait(&mut ws, &mut d).await, Waited::Event(Ev::High(1)));
}

/// Counts wake-ups.
struct CountingWaker(AtomicUsize);

impl Wake for CountingWaker {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A burst of filtered values yields to the executor (one self-wake) and
/// keeps the priority across the yield: the accepted value after the
/// burst comes before a lower-priority input that was ready all along.
#[tokio::test]
async fn a_filtered_burst_yields_and_keeps_priority() {
    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    b.configure(BIG, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 512 });
    });
    b.configure(LOW, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 16 });
    });
    let (db, runner) = b.build().await.unwrap();
    tokio::spawn(runner.run());

    let mut ws = WaitSet::new()
        .on(db.consumer(BIG).unwrap().subscribe(), |r| {
            r.ok().filter(|v| v.value >= 40).map(|v| Ev::High(v.value))
        })
        .on(db.consumer(LOW).unwrap().subscribe(), |r| {
            r.ok().map(|v| Ev::Low(v.value))
        });
    db.produce(LOW, 1).unwrap();
    for v in 0..=40 {
        db.produce(BIG, v).unwrap();
    }

    let counter = Arc::new(CountingWaker(AtomicUsize::new(0)));
    let waker = Waker::from(counter.clone());
    let mut cx = Context::from_waker(&waker);
    let mut d = Deadline::none();

    // 32 skips, then a yield: pending, with the task woken again.
    assert!(ws.poll_wait(&mut d, &mut cx).is_pending());
    assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    // The next poll starts at the high input again.
    assert_eq!(
        ws.poll_wait(&mut d, &mut cx),
        Poll::Ready(Waited::Event(Ev::High(40)))
    );
    assert_eq!(
        ws.poll_wait(&mut d, &mut cx),
        Poll::Ready(Waited::Event(Ev::Low(1)))
    );
}
