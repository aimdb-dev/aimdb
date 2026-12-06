//! Tests for `Consumer<T>::latest()`.

use super::*;
use crate::buffer::{BufferReader, DynBuffer};
use crate::{DbError, Stamp, Stamped, WriteMetadata};
use alloc::{sync::Arc, vec::Vec};
use core::any::Any;
use core::task::{Context, Poll};
use spin::Mutex;

fn sample(v: i32) -> Stamped<i32> {
    Stamped::new(v, WriteMetadata::new(Stamp::from_nanos(v as u64)))
}

// ============================================================================
// Minimal in-memory DynBuffer models for SingleLatest, Mailbox, and SpmcRing
// ============================================================================

struct SingleLatestState {
    latest: Option<Stamped<i32>>,
    subscribers: Vec<Arc<Mutex<Option<Stamped<i32>>>>>,
}

struct TestSingleLatest(Arc<Mutex<SingleLatestState>>);

impl TestSingleLatest {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(SingleLatestState {
            latest: None,
            subscribers: Vec::new(),
        })))
    }
}

impl DynBuffer<Stamped<i32>> for TestSingleLatest {
    fn push(&self, value: Stamped<i32>) {
        let mut state = self.0.lock();
        state.latest = Some(value.clone());
        for sub in &state.subscribers {
            *sub.lock() = Some(value.clone());
        }
    }

    fn subscribe_boxed(&self) -> Box<dyn BufferReader<Stamped<i32>> + Send> {
        let mut state = self.0.lock();
        let slot = Arc::new(Mutex::new(state.latest.clone()));
        state.subscribers.push(slot.clone());
        Box::new(SlotReader(slot))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn peek(&self) -> Option<Stamped<i32>> {
        self.0.lock().latest.clone()
    }
}

struct TestMailbox(Arc<Mutex<Option<Stamped<i32>>>>);

impl TestMailbox {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(None)))
    }
}

impl DynBuffer<Stamped<i32>> for TestMailbox {
    fn push(&self, value: Stamped<i32>) {
        *self.0.lock() = Some(value);
    }

    fn subscribe_boxed(&self) -> Box<dyn BufferReader<Stamped<i32>> + Send> {
        Box::new(SlotReader(self.0.clone()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn peek(&self) -> Option<Stamped<i32>> {
        self.0.lock().clone()
    }
}

struct SlotReader(Arc<Mutex<Option<Stamped<i32>>>>);

impl BufferReader<Stamped<i32>> for SlotReader {
    fn poll_recv(&mut self, _cx: &mut Context<'_>) -> Poll<Result<Stamped<i32>, DbError>> {
        match self.try_recv() {
            Ok(v) => Poll::Ready(Ok(v)),
            Err(DbError::BufferEmpty) => Poll::Pending,
            Err(e) => Poll::Ready(Err(e)),
        }
    }

    fn try_recv(&mut self) -> Result<Stamped<i32>, DbError> {
        self.0.lock().take().ok_or(DbError::BufferEmpty)
    }
}

struct TestSpmcRing(Arc<Mutex<Vec<Stamped<i32>>>>);

impl TestSpmcRing {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }
}

impl DynBuffer<Stamped<i32>> for TestSpmcRing {
    fn push(&self, value: Stamped<i32>) {
        self.0.lock().push(value);
    }

    fn subscribe_boxed(&self) -> Box<dyn BufferReader<Stamped<i32>> + Send> {
        let cursor = self.0.lock().len();
        Box::new(RingReader {
            ring: self.0.clone(),
            cursor,
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    // Uses default DynBuffer::peek() -> None.
}

struct RingReader {
    ring: Arc<Mutex<Vec<Stamped<i32>>>>,
    cursor: usize,
}

impl BufferReader<Stamped<i32>> for RingReader {
    fn poll_recv(&mut self, _cx: &mut Context<'_>) -> Poll<Result<Stamped<i32>, DbError>> {
        match self.try_recv() {
            Ok(v) => Poll::Ready(Ok(v)),
            Err(DbError::BufferEmpty) => Poll::Pending,
            Err(e) => Poll::Ready(Err(e)),
        }
    }

    fn try_recv(&mut self) -> Result<Stamped<i32>, DbError> {
        let ring = self.ring.lock();
        if self.cursor < ring.len() {
            let v = ring[self.cursor].clone();
            self.cursor += 1;
            Ok(v)
        } else {
            Err(DbError::BufferEmpty)
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[test]
fn latest_returns_none_before_first_write() {
    let single_latest = Consumer::new(Arc::new(TestSingleLatest::new()));
    let mailbox = Consumer::new(Arc::new(TestMailbox::new()));
    let ring = Consumer::new(Arc::new(TestSpmcRing::new()));

    assert_eq!(single_latest.latest(), None);
    assert_eq!(mailbox.latest(), None);
    assert_eq!(ring.latest(), None);
}

#[test]
fn latest_returns_newest_value_after_several_writes_on_single_latest_and_mailbox() {
    let sl_buf = Arc::new(TestSingleLatest::new());
    let sl = Consumer::new(sl_buf.clone());
    sl_buf.push(sample(1));
    sl_buf.push(sample(2));
    sl_buf.push(sample(3));
    assert_eq!(sl.latest(), Some(sample(3)));
    // Non-destructive: repeated calls still return the same snapshot.
    assert_eq!(sl.latest(), Some(sample(3)));

    let mb_buf = Arc::new(TestMailbox::new());
    let mb = Consumer::new(mb_buf.clone());
    mb_buf.push(sample(10));
    mb_buf.push(sample(20));
    mb_buf.push(sample(30));
    assert_eq!(mb.latest(), Some(sample(30)));
    // Non-destructive: repeated calls do not drain the mailbox slot.
    assert_eq!(mb.latest(), Some(sample(30)));
}

#[test]
fn latest_returns_none_on_spmc_ring_even_after_writes() {
    let ring_buf = Arc::new(TestSpmcRing::new());
    let ring = Consumer::new(ring_buf.clone());

    ring_buf.push(sample(1));
    ring_buf.push(sample(2));
    ring_buf.push(sample(3));

    assert_eq!(ring.latest(), None);
}

#[tokio::test]
async fn subscriber_next_recv_is_unaffected_by_latest() {
    // SingleLatest: latest() does not consume or advance the subscriber's recv().
    let sl_buf = Arc::new(TestSingleLatest::new());
    let sl = Consumer::new(sl_buf.clone());
    let mut sl_rx = sl.subscribe();

    sl_buf.push(sample(1));
    sl_buf.push(sample(2));
    assert_eq!(sl.latest(), Some(sample(2)));
    assert_eq!(sl_rx.recv().await.unwrap(), sample(2));
    assert!(matches!(sl_rx.try_recv(), Err(DbError::BufferEmpty)));

    // Mailbox: latest() does not drain the pending slot before recv().
    let mb_buf = Arc::new(TestMailbox::new());
    let mb = Consumer::new(mb_buf.clone());
    let mut mb_rx = mb.subscribe();

    mb_buf.push(sample(7));
    assert_eq!(mb.latest(), Some(sample(7)));
    assert_eq!(mb_rx.recv().await.unwrap(), sample(7));
    assert_eq!(mb.latest(), None);

    // SpmcRing: latest() returns None and does not advance the ring cursor.
    let ring_buf = Arc::new(TestSpmcRing::new());
    let ring = Consumer::new(ring_buf.clone());
    let mut ring_rx = ring.subscribe();

    ring_buf.push(sample(100));
    ring_buf.push(sample(200));
    assert_eq!(ring.latest(), None);
    assert_eq!(ring_rx.recv().await.unwrap(), sample(100));
    assert_eq!(ring_rx.recv().await.unwrap(), sample(200));
}
