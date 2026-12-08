//! Pipeline stages subscribe to their inputs during `build()` (#564).
//!
//! A ring reader starts where it subscribes. If a transform, join or tap took
//! its reader on its first poll, a value written after `build()` but before
//! the runner got to that stage would be missed. Each test writes before the
//! runner starts, so it needs no sleeps, retries or startup barrier; the
//! timeouts only turn a regression into a failure instead of a hang.

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{AimDbBuilder, DbError, Name};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use tokio::sync::mpsc;
use tokio::time::timeout;

#[derive(Clone, Debug, PartialEq)]
struct Input(u32);

#[derive(Clone, Debug, PartialEq)]
struct Doubled(u32);

#[derive(Clone, Debug, PartialEq)]
struct Other(u32);

#[derive(Clone, Debug, PartialEq)]
struct Joined(u32);

const RING: BufferCfg = BufferCfg::SpmcRing { capacity: 16 };
const WAIT: Duration = Duration::from_secs(2);

fn builder() -> AimDbBuilder {
    AimDbBuilder::new().runtime(Arc::new(TokioAdapter::new().unwrap()))
}

#[tokio::test]
async fn transform_and_tap_see_a_value_written_before_the_runner_starts() {
    let input = Name::<Input>::new("first::input");
    let doubled = Name::<Doubled>::new("first::doubled");
    let (tap_tx, mut tap_rx) = mpsc::unbounded_channel();

    let mut b = builder();
    b.configure(input, |reg| {
        reg.buffer(RING).tap(move |_ctx, consumer| async move {
            let mut reader = consumer.subscribe();
            while let Ok(v) = reader.recv().await {
                let _ = tap_tx.send(v.value.0);
            }
        });
    });
    b.configure(doubled, |reg| {
        reg.buffer(RING)
            .transform(input, |t| t.map(|v: &Input| Some(Doubled(v.0 * 2))));
    });

    let (db, runner) = b.build().await.unwrap();
    let mut out = db.subscribe(doubled).unwrap();
    db.produce(input, Input(21)).unwrap();
    tokio::spawn(runner.run());

    let tapped = timeout(WAIT, tap_rx.recv()).await.expect("tap missed it");
    assert_eq!(tapped, Some(21));
    let transformed = timeout(WAIT, out.recv())
        .await
        .expect("transform missed it")
        .unwrap();
    assert_eq!(transformed.value, Doubled(42));
}

#[tokio::test]
async fn join_sees_values_written_to_each_input_before_the_runner_starts() {
    let a = Name::<Input>::new("join::a");
    let other = Name::<Other>::new("join::b");
    let joined = Name::<Joined>::new("join::out");
    let (seen_tx, mut seen_rx) = mpsc::unbounded_channel();

    let mut b = builder();
    b.configure(a, |reg| {
        reg.buffer(RING);
    });
    b.configure(other, |reg| {
        reg.buffer(RING);
    });
    b.configure(joined, |reg| {
        reg.buffer(RING).transform_join(move |j| {
            j.input(a)
                .input(other)
                .on_triggers(move |mut rx, _producer| async move {
                    while let Ok(trigger) = rx.recv().await {
                        let value = match trigger.index() {
                            0 => trigger.as_input::<Input>().map(|v| v.0),
                            _ => trigger.as_input::<Other>().map(|v| v.0),
                        };
                        let _ = seen_tx.send((trigger.index(), value));
                    }
                })
        });
    });

    let (db, runner) = b.build().await.unwrap();
    db.produce(a, Input(1)).unwrap();
    db.produce(other, Other(2)).unwrap();
    tokio::spawn(runner.run());

    let mut seen = Vec::new();
    for _ in 0..2 {
        let trigger = timeout(WAIT, seen_rx.recv())
            .await
            .expect("join missed a value");
        seen.push(trigger.unwrap());
    }
    // Cross-input ordering is unspecified.
    seen.sort();
    assert_eq!(seen, vec![(0, Some(1)), (1, Some(2))]);
}

#[tokio::test]
async fn tap_hands_out_its_reserved_reader_once() {
    let input = Name::<Input>::new("reserved::input");
    let (report_tx, mut report_rx) = mpsc::unbounded_channel();
    let (after_tx, mut after_rx) = mpsc::unbounded_channel();

    let mut b = builder();
    b.configure(input, |reg| {
        reg.buffer(RING).tap(move |_ctx, consumer| async move {
            // A clone shares the reservation: its first subscribe takes it.
            let mut first = consumer.clone().subscribe();
            // Later subscriptions start where they subscribe.
            let mut second = consumer.subscribe();

            let before_runner = first.recv().await.unwrap().value.0;
            let second_was_empty = matches!(second.try_recv(), Err(DbError::BufferEmpty));
            report_tx.send((before_runner, second_was_empty)).unwrap();

            let after = (
                first.recv().await.unwrap().value.0,
                second.recv().await.unwrap().value.0,
            );
            after_tx.send(after).unwrap();
        });
    });

    let (db, runner) = b.build().await.unwrap();
    db.produce(input, Input(1)).unwrap();
    tokio::spawn(runner.run());

    let (before_runner, second_was_empty) = timeout(WAIT, report_rx.recv())
        .await
        .expect("tap missed the first value")
        .unwrap();
    assert_eq!(
        before_runner, 1,
        "the reserved reader holds the first value"
    );
    assert!(
        second_was_empty,
        "a later subscription starts at its own subscription point"
    );

    db.produce(input, Input(2)).unwrap();
    let after = timeout(WAIT, after_rx.recv()).await.unwrap().unwrap();
    assert_eq!(
        after,
        (2, 2),
        "both readers see a value written after they subscribed"
    );
}
