//! Waiting on several records and one deadline at once (design 064 §3.5).
//!
//! [`WaitSet`] merges several [`Reader`]s into one stream of application
//! events, in a fixed priority; [`Deadline`] is the one-shot timeout of the
//! current phase. Both are runtime-neutral and need only `alloc`.
//!
//! ```ignore
//! let mut ws = WaitSet::new()
//!     .on(acks, |r| Some(match r {
//!         Ok(v) => Event::Applied(v.value.attempt),
//!         Err(_) => Event::InputFault, // lag or closed
//!     }));
//! let mut deadline = Deadline::new(&ctx, Some(Duration::from_secs(2)));
//! match ws.wait(&mut deadline).await {
//!     Waited::Event(e) => { /* evaluate e */ }
//!     Waited::Timeout => { /* the phase timed out */ }
//!     Waited::Closed => { /* every input closed, no deadline armed */ }
//! }
//! ```

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::future::poll_fn;
use core::task::{Context, Poll};
use core::time::Duration;

use crate::buffer::Reader;
use crate::clock::{InstanceClock, Stamp};
use crate::executor::BoxFuture;
use crate::{DbError, DbErrorKind, RuntimeContext, Stamped};

/// Values an input's mapping may skip (return `None` for) within one poll
/// of [`WaitSet::wait`] before the set yields: it wakes its task and
/// returns `Pending`, so a flood of filtered values neither starves the
/// executor nor holds off the deadline. The next poll starts again with
/// the deadline and the highest-priority input.
const SKIPS_PER_POLL: u32 = 32;

/// What [`WaitSet::wait`] returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waited<E> {
    /// An input produced a value (or an error) and its mapping returned `Some`.
    Event(E),
    /// The deadline expired. Reported once; the deadline is then unarmed.
    Timeout,
    /// Every input is closed and no deadline is armed: nothing can wake
    /// this set again.
    Closed,
}

/// The one-shot timeout of one phase entry.
///
/// Armed with a duration, it fires once, then behaves as unarmed. Unarmed
/// ([`Deadline::none`] or `Deadline::new(ctx, None)`), it never fires.
/// The clock starts when it is created. Dropping it cancels the timeout:
/// it is never reported.
///
/// Expiry is decided on the context's clock: every poll first compares the
/// elapsed time with the duration, so a deadline that has passed wins even
/// when the sleep that wakes an idle waiter has not been polled yet. On
/// Wasm the underlying `setTimeout` still runs to its end after a drop;
/// nothing polls it.
pub struct Deadline {
    armed: Option<Armed>,
}

struct Armed {
    clock: Arc<dyn InstanceClock>,
    start: Stamp,
    timeout: Duration,
    /// Wakes the waiter when nothing else does.
    sleep: BoxFuture,
}

impl Deadline {
    /// A deadline `timeout` from now on `ctx`'s clock, or an unarmed one
    /// for `None`.
    ///
    /// One boxed sleep from [`RuntimeContext`] per armed deadline.
    pub fn new(ctx: &RuntimeContext, timeout: Option<Duration>) -> Self {
        Self {
            armed: timeout.map(|timeout| Armed {
                clock: ctx.clock().clone(),
                start: ctx.time().now(),
                timeout,
                sleep: ctx.time().sleep(timeout),
            }),
        }
    }

    /// A deadline that never fires.
    pub fn none() -> Self {
        Self { armed: None }
    }

    /// Whether this deadline can still fire.
    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    /// `Ready` once, when the timeout has expired; `Pending` otherwise and
    /// forever after.
    fn poll_expired(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let Some(armed) = self.armed.as_mut() else {
            return Poll::Pending;
        };
        let elapsed = armed.clock.now().since(armed.start);
        if elapsed >= armed.timeout || armed.sleep.as_mut().poll(cx).is_ready() {
            self.armed = None;
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

impl core::fmt::Debug for Deadline {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut d = f.debug_struct("Deadline");
        d.field("armed", &self.is_armed());
        if let Some(armed) = &self.armed {
            d.field("timeout", &armed.timeout);
        }
        d.finish()
    }
}

/// Outcome of polling one input.
enum InputPoll<E> {
    Event(E),
    /// The input closed and its mapping turned the close into an event.
    LastEvent(E),
    Pending,
    /// The input closed and is no longer polled.
    Closed,
    /// The poll's skip budget is spent; the input may hold more values.
    Yield,
}

/// One input of a [`WaitSet`]: a reader and its mapping, type-erased.
trait Input<E>: Send {
    fn poll_input(&mut self, cx: &mut Context<'_>, skips: &mut u32) -> InputPoll<E>;
}

struct MappedReader<T: Clone + Send, F> {
    reader: Reader<T>,
    map: F,
}

impl<T, E, F> Input<E> for MappedReader<T, F>
where
    T: Clone + Send,
    F: FnMut(Result<Stamped<T>, DbError>) -> Option<E> + Send,
{
    fn poll_input(&mut self, cx: &mut Context<'_>, skips: &mut u32) -> InputPoll<E> {
        loop {
            let result = match self.reader.poll_recv(cx) {
                Poll::Pending => return InputPoll::Pending,
                Poll::Ready(result) => result,
            };
            let closed = matches!(&result, Err(e) if e.kind() == DbErrorKind::Closed);
            match ((self.map)(result), closed) {
                (Some(e), false) => return InputPoll::Event(e),
                (Some(e), true) => return InputPoll::LastEvent(e),
                (None, true) => return InputPoll::Closed,
                (None, false) => {
                    // Skipped: keep polling this input, within the budget.
                    *skips += 1;
                    if *skips >= SKIPS_PER_POLL {
                        return InputPoll::Yield;
                    }
                }
            }
        }
    }
}

struct Slot<E> {
    input: Box<dyn Input<E>>,
    closed: bool,
}

/// Several record readers and a deadline, waited on together.
///
/// [`wait`](Self::wait) checks, in this order:
///
/// 1. the deadline: once it has expired, [`Waited::Timeout`] wins over
///    every ready input;
/// 2. the inputs, in the order of their [`on`](Self::on) calls: the first
///    one with a value whose mapping returns `Some` wins.
///
/// Inputs after the winner are not polled, so nothing is taken from them;
/// what they hold until the next call is their buffer's semantics (a ring
/// keeps a backlog, `SingleLatest` the newest value, a `Mailbox` the last
/// unconsumed one). A flooded input delays every input registered after
/// it, but never the deadline. There is no order across records: when
/// several inputs are ready together, the priority decides, not the order
/// of the writes.
///
/// A closed input is passed to its mapping once, then no longer polled.
/// With every input closed and no deadline armed, `wait` returns
/// [`Waited::Closed`] instead of waiting forever.
///
/// One box per input when the set is built; none per event.
pub struct WaitSet<E> {
    slots: Vec<Slot<E>>,
}

impl<E> Default for WaitSet<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> core::fmt::Debug for WaitSet<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WaitSet")
            .field("inputs", &self.slots.len())
            .field("open_inputs", &self.open_inputs())
            .finish()
    }
}

impl<E> WaitSet<E> {
    /// An empty set.
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Adds `reader` after the inputs already added (lower priority).
    ///
    /// `map` turns each value or error of the reader into an event; `None`
    /// skips it and keeps polling this input. A lag error
    /// ([`DbError::BufferLagged`]) is passed to `map` like any other error;
    /// the reader carries on after it. A close is passed to `map` once;
    /// the input is then no longer polled.
    pub fn on<T, F>(mut self, reader: Reader<T>, map: F) -> Self
    where
        T: Clone + Send + 'static,
        E: 'static,
        F: FnMut(Result<Stamped<T>, DbError>) -> Option<E> + Send + 'static,
    {
        self.slots.push(Slot {
            input: Box::new(MappedReader { reader, map }),
            closed: false,
        });
        self
    }

    /// Number of inputs not yet closed.
    pub fn open_inputs(&self) -> usize {
        self.slots.iter().filter(|s| !s.closed).count()
    }

    /// Waits for the deadline or the next event, whichever comes first;
    /// see the type's docs for the order.
    pub async fn wait(&mut self, deadline: &mut Deadline) -> Waited<E> {
        poll_fn(|cx| self.poll_wait(deadline, cx)).await
    }

    /// The poll behind [`wait`](Self::wait), for hand-written `poll` code.
    pub fn poll_wait(&mut self, deadline: &mut Deadline, cx: &mut Context<'_>) -> Poll<Waited<E>> {
        if deadline.poll_expired(cx).is_ready() {
            return Poll::Ready(Waited::Timeout);
        }
        let mut skips = 0;
        for slot in self.slots.iter_mut().filter(|s| !s.closed) {
            match slot.input.poll_input(cx, &mut skips) {
                InputPoll::Event(e) => return Poll::Ready(Waited::Event(e)),
                InputPoll::LastEvent(e) => {
                    slot.closed = true;
                    return Poll::Ready(Waited::Event(e));
                }
                InputPoll::Closed => slot.closed = true,
                InputPoll::Pending => {}
                InputPoll::Yield => {
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
            }
        }
        if !deadline.is_armed() && self.slots.iter().all(|s| s.closed) {
            return Poll::Ready(Waited::Closed);
        }
        Poll::Pending
    }
}

#[cfg(all(test, target_has_atomic = "64"))]
mod tests {
    use super::*;
    use crate::executor::test_support::ManualClock;
    use crate::executor::{LogLevel, RuntimeOps};
    use core::task::Waker;

    /// A runtime whose sleeps never complete and whose clock the test
    /// advances: expiry can only come from the clock check.
    struct StuckSleepOps {
        clock: Arc<ManualClock>,
    }

    impl RuntimeOps for StuckSleepOps {
        fn name(&self) -> &'static str {
            "stuck-sleep"
        }
        fn sleep(&self, _d: Duration) -> BoxFuture {
            Box::pin(core::future::pending())
        }
        fn log(&self, _level: LogLevel, _msg: &str) {}
        fn new_clock(&self) -> Arc<dyn InstanceClock> {
            self.clock.clone()
        }
    }

    fn ctx() -> (RuntimeContext, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::new());
        let ops = Arc::new(StuckSleepOps {
            clock: clock.clone(),
        });
        (RuntimeContext::with_clock(ops, clock.clone()), clock)
    }

    #[test]
    fn expiry_is_decided_on_the_clock_even_if_the_sleep_has_not_fired() {
        let (ctx, clock) = ctx();
        let mut cx = Context::from_waker(Waker::noop());
        let mut ws: WaitSet<()> = WaitSet::new();
        let mut d = Deadline::new(&ctx, Some(Duration::from_millis(100)));

        assert!(ws.poll_wait(&mut d, &mut cx).is_pending());
        clock.advance(Duration::from_millis(99));
        assert!(ws.poll_wait(&mut d, &mut cx).is_pending());
        clock.advance(Duration::from_millis(1));
        assert_eq!(ws.poll_wait(&mut d, &mut cx), Poll::Ready(Waited::Timeout));
        assert!(!d.is_armed());
        // Fired once; with no input left, nothing can wake the set.
        assert_eq!(ws.poll_wait(&mut d, &mut cx), Poll::Ready(Waited::Closed));
    }

    #[test]
    fn an_unarmed_deadline_never_fires() {
        let (ctx, clock) = ctx();
        let mut cx = Context::from_waker(Waker::noop());
        let mut d = Deadline::new(&ctx, None);
        assert!(!d.is_armed());
        clock.advance(Duration::from_secs(3600));
        assert!(d.poll_expired(&mut cx).is_pending());
        assert!(Deadline::none().poll_expired(&mut cx).is_pending());
    }
}
