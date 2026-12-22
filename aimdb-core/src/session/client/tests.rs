use super::*;
use crate::session::{CodecError, PeerInfo, TransportResult};
use core::future::pending;

/// Sink connection: swallows every frame and never yields one, i.e. a peer
/// that keeps the link open and answers nothing.
#[derive(Default)]
struct SilentPeer {
    peer: PeerInfo,
}

impl Connection for SilentPeer {
    fn recv(&mut self) -> BoxFut<'_, TransportResult<Option<Vec<u8>>>> {
        Box::pin(pending())
    }
    fn send<'a>(&'a mut self, _frame: &'a [u8]) -> BoxFut<'a, TransportResult<()>> {
        Box::pin(async { Ok(()) })
    }
    fn peer(&self) -> &PeerInfo {
        &self.peer
    }
}

/// Frames are never inspected in these tests — only the pending-call
/// bookkeeping is.
struct NullCodec;

impl EnvelopeCodec for NullCodec {
    fn decode(&self, _frame: &[u8]) -> Result<Inbound, CodecError> {
        Err(CodecError::Malformed)
    }
    fn encode(&self, _msg: Outbound<'_>, _out: &mut Vec<u8>) -> Result<(), CodecError> {
        Ok(())
    }
    fn encode_inbound(&self, _msg: Inbound, _out: &mut Vec<u8>) -> Result<(), CodecError> {
        Ok(())
    }
    fn decode_outbound<'a>(&self, _frame: &'a [u8]) -> Result<Outbound<'a>, CodecError> {
        Err(CodecError::Malformed)
    }
}

/// A handle whose channel nobody drains — an engine still dialing, or
/// sleeping between redials. `cap` is [`ClientConfig::max_offline_queue`].
/// The prune receiver comes back too: dropping it would close the signal
/// channel and silently no-op every [`ClientHandle::request_prune`].
fn test_handle_capped(cap: usize) -> (ClientHandle, Receiver<ClientCmd>, Receiver<()>) {
    let (cmd_tx, cmd_rx) = async_channel::bounded(cap.max(1));
    let (prune_tx, prune_rx) = async_channel::bounded(1);
    (
        ClientHandle {
            cmd_tx,
            prune_tx,
            registrations: Registrations::default(),
            next_id: Arc::new(AtomicUsize::new(1)),
            inline_envelopes: true,
        },
        cmd_rx,
        prune_rx,
    )
}

fn test_handle() -> (ClientHandle, Receiver<ClientCmd>, Receiver<()>) {
    test_handle_capped(256)
}

/// Poll a call once — enough to queue its command — then abandon it, which
/// is what a lost timeout race does to the future.
async fn abandon_call(handle: &ClientHandle, method: &'static str) {
    let call = handle.call(method, Payload::from(&b"x"[..]));
    assert!(
        tokio::time::timeout(core::time::Duration::ZERO, call)
            .await
            .is_err(),
        "the call must not resolve"
    );
}

/// The caller half of the reclaim path: abandoning a call queues a
/// `CancelCall` naming exactly that call, so the engine never has to guess
/// which entry died.
#[tokio::test]
async fn abandoning_a_call_queues_its_cancellation() {
    let (handle, cmd_rx, _prune_rx) = test_handle();
    abandon_call(&handle, "one").await;

    match cmd_rx.try_recv() {
        Ok(ClientCmd::Call { id: 1, .. }) => {}
        _ => panic!("the call must be queued first"),
    }
    match cmd_rx.try_recv() {
        Ok(ClientCmd::CancelCall { id: 1 }) => {}
        _ => panic!("abandoning the call must queue its cancellation"),
    }
    assert!(cmd_rx.is_empty(), "no other command is emitted");
}

/// A call that resolves normally must not also queue a cancellation — the
/// engine already dropped its entry when it routed the reply.
#[tokio::test]
async fn a_resolved_call_queues_no_cancellation() {
    let (handle, cmd_rx, _prune_rx) = test_handle();
    let call = handle.call("one", Payload::from(&b"x"[..]));
    let answer = async {
        // Take the reply channel out of the queued command and answer it.
        match cmd_rx.recv().await {
            Ok(ClientCmd::Call { reply, .. }) => {
                let _ = reply.send(Ok(Payload::from(&b"ok"[..])));
            }
            _ => panic!("the call must be queued"),
        }
    };
    let (reply, ()) = futures_util::future::join(call, answer).await;
    assert_eq!(&*reply.expect("the call resolves"), b"ok");
    assert!(
        cmd_rx.is_empty(),
        "a resolved call must not queue a cancellation"
    );
}

/// Regression for the *concurrent* timeout batch: every call is issued and
/// tracked while its receiver is live, then all of them are abandoned at
/// once, with keepalive disabled and no later call to trigger a sweep.
///
/// Each entry the engine frees drops its reply sender, which the (retained)
/// receiver observes as `Canceled` — so this asserts the table actually
/// empties rather than that some reclaim path merely ran. Pre-fix all 1000
/// entries stayed until the connection ended.
#[tokio::test]
async fn a_concurrent_batch_of_cancellations_frees_every_entry() {
    const BATCH: u64 = 1_000;
    let (cmd_tx, cmd_rx) = async_channel::unbounded::<ClientCmd>();
    let config = ClientConfig {
        reconnect: false,
        // The point of the test: nothing but the cancellations can reclaim.
        keepalive_interval: None,
        ..Default::default()
    };
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    // Never signalled: this asserts the by-id path reclaims on its own.
    let (_prune_tx, prune_rx) = async_channel::bounded::<()>(1);
    let mut durable = Durable::new(Arc::new(AtomicUsize::new(1)));
    let engine = drive_connection(
        Box::new(SilentPeer::default()),
        &NullCodec,
        &cmd_rx,
        &prune_rx,
        &config,
        &ctx,
        &mut durable,
    );

    let exercise = async {
        // All in flight at once: every receiver is alive as its call is
        // tracked, so nothing is reclaimable until the batch is abandoned.
        let mut replies = Vec::new();
        for id in 1..=BATCH {
            let (reply, rx) = oneshot::channel();
            cmd_tx
                .try_send(ClientCmd::Call {
                    id,
                    method: String::from("hang"),
                    params: Payload::from(&b"x"[..]),
                    reply,
                })
                .expect("the channel is unbounded");
            replies.push(rx);
        }
        // Then the whole batch times out.
        for id in 1..=BATCH {
            cmd_tx
                .try_send(ClientCmd::CancelCall { id })
                .expect("the channel is unbounded");
        }
        for (i, rx) in replies.into_iter().enumerate() {
            assert!(
                rx.await.is_err(),
                "call {} was still held by the engine",
                i + 1
            );
        }
    };

    futures_util::pin_mut!(engine);
    futures_util::pin_mut!(exercise);
    match futures_util::future::select(engine, exercise).await {
        futures_util::future::Either::Left(_) => panic!("the engine ended early"),
        futures_util::future::Either::Right(((), _)) => {}
    }
}

/// The id counter refuses rather than wraps at its ceiling: a wrapped id
/// would re-issue one a live subscription still holds, and the engine would
/// demux that subscription's updates into the wrong sink. Both allocating
/// call sites fail, and neither reaches the engine — so no pending entry is
/// ever created under an id that would be mis-routed.
#[tokio::test]
async fn exhausted_ids_are_refused_not_wrapped() {
    let (handle, cmd_rx, _prune_rx) = test_handle();
    handle.next_id.store(usize::MAX, Ordering::Relaxed);

    // Bounded at zero: the refusal happens before the id is queued, so it
    // resolves on the first poll. A wrapping counter would instead queue the
    // call and await a reply forever — the timeout turns that regression
    // into a failure rather than a hang.
    let refused = tokio::time::timeout(
        core::time::Duration::ZERO,
        handle.call("one", Payload::from(&b"x"[..])),
    )
    .await
    .expect("a refused call must not reach the engine and await a reply");
    assert!(
        matches!(refused, Err(RpcError::Internal)),
        "a call at the id ceiling must be refused"
    );
    assert!(
        handle.subscribe("tele").is_err(),
        "a subscription at the id ceiling must be refused"
    );
    assert!(
        cmd_rx.is_empty(),
        "a refused allocation must not reach the engine"
    );
}

/// Evict-oldest puts a cancellation on the same lossy footing as a write,
/// but dropping one silently strands its pending entry until the connection
/// ends — so the eviction has to be noticed. Nothing drains the queue here:
/// the saturated state a pending dial or a backoff sleep produces.
#[tokio::test]
async fn an_evicted_cancellation_raises_the_prune_signal() {
    let (handle, cmd_rx, prune_rx) = test_handle_capped(1);

    handle
        .enqueue(ClientCmd::CancelCall { id: 1 })
        .expect("the engine is still running");
    assert!(prune_rx.is_empty(), "nothing has been evicted yet");

    // Fills the single slot, displacing the cancellation.
    handle
        .write("tele", Payload::from(&b"x"[..]))
        .expect("the engine is still running");

    assert_eq!(cmd_rx.len(), 1, "the cap still holds");
    assert_eq!(
        prune_rx.len(),
        1,
        "an evicted cancellation must fall back to a sweep"
    );
}

/// The negative control: eviction is the documented, caller-visible cost of
/// the bound for ordinary commands. Signalling on every one would drag an
/// `O(N)` sweep into steady-state backpressure.
#[tokio::test]
async fn an_evicted_write_raises_no_prune_signal() {
    let (handle, _cmd_rx, prune_rx) = test_handle_capped(1);

    for topic in ["one", "two"] {
        handle
            .write(topic, Payload::from(&b"x"[..]))
            .expect("the engine is still running");
    }

    assert!(
        prune_rx.is_empty(),
        "an evicted write is expected loss, not a leak"
    );
}

/// A cancellation is bookkeeping; a queued `Write` is work the caller asked
/// for. Cap 2, so the write and the call itself both fit and the
/// cancellation is the only command that finds the queue full.
#[tokio::test]
async fn a_cancellation_never_evicts_a_queued_write() {
    let (handle, cmd_rx, prune_rx) = test_handle_capped(2);

    handle
        .write("tele", Payload::from(&b"x"[..]))
        .expect("the engine is still running");
    abandon_call(&handle, "hang").await;

    assert_eq!(cmd_rx.len(), 2, "the cap still holds");
    match cmd_rx.try_recv() {
        Ok(ClientCmd::Write { topic, .. }) => assert_eq!(topic, "tele"),
        _ => panic!("the caller's write must survive the cancellation"),
    }
    match cmd_rx.try_recv() {
        Ok(ClientCmd::Call { id: 1, .. }) => {}
        _ => panic!("the call itself must still be queued"),
    }
    assert_eq!(
        prune_rx.len(),
        1,
        "the cancellation it could not queue must fall back to a sweep"
    );
}

/// The reclaim itself: an abandoned entry goes, a live one stays. Identity
/// is the dropped receiver, which is why the sweep can stand in for a
/// cancellation that never arrived.
#[test]
fn the_sweep_frees_abandoned_entries_and_keeps_live_ones() {
    let mut pending: PendingCalls = HashMap::new();
    let (abandoned, rx) = oneshot::channel();
    let (live, _live_rx) = oneshot::channel();
    pending.insert(1, abandoned);
    pending.insert(2, live);
    drop(rx); // the caller's future went away

    sweep_abandoned(&mut pending);

    assert!(
        !pending.contains_key(&1),
        "the abandoned call must be freed"
    );
    assert!(
        pending.contains_key(&2),
        "a caller still awaiting its reply must not be dropped"
    );
}

/// End to end at capacity 1 against a peer that answers nothing: the exact
/// loss the bound can inflict. The engine files a call while its caller
/// still waits, the caller then abandons it — the cancellation lands in the
/// drained queue — and a write evicts that cancellation. The engine still
/// reclaims: keepalive off and no later command, so the signal is the only
/// thing that can wake the sweep.
///
/// Consuming the signal *is* the sweep running (one match arm), and
/// [`the_sweep_frees_abandoned_entries_and_keeps_live_ones`] pins what it
/// then does. The table is engine-local, and it cannot be watched from a
/// retained receiver either: an entry whose receiver is retained is exactly
/// the entry the sweep must keep. The timeout turns "never woke" into a
/// failure rather than a hang.
#[tokio::test]
async fn an_evicted_cancellation_is_still_reclaimed() {
    use core::future::Future;

    let (handle, cmd_rx, prune_rx) = test_handle_capped(1);
    let config = ClientConfig {
        reconnect: false,
        // Nothing but the signal may reclaim.
        keepalive_interval: None,
        ..Default::default()
    };
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    let mut durable = Durable::new(Arc::new(AtomicUsize::new(1)));
    let engine = drive_connection(
        Box::new(SilentPeer::default()),
        &NullCodec,
        &cmd_rx,
        &prune_rx,
        &config,
        &ctx,
        &mut durable,
    );

    let exercise = async {
        // Queue the call, then let the engine file it *while the caller
        // still waits* — a receiver already dropped when the command is
        // read is discarded on arrival and never reaches the table.
        let mut call = Box::pin(handle.call("hang", Payload::from(&b"x"[..])));
        core::future::poll_fn(|cx| {
            assert!(
                call.as_mut().poll(cx).is_pending(),
                "the call must not resolve"
            );
            core::task::Poll::Ready(())
        })
        .await;
        tokio::task::yield_now().await;
        assert!(cmd_rx.is_empty(), "the engine must have filed the call");

        // Abandon it: the queue is drained, so the cancellation lands. No
        // yield before the write — the engine must not get the chance to
        // remove the entry by id.
        drop(call);
        assert_eq!(cmd_rx.len(), 1, "the cancellation must be queued");
        assert!(prune_rx.is_empty(), "nothing has fallen back to a sweep");
        handle
            .write("tele", Payload::from(&b"x"[..]))
            .expect("the engine is still running");
        assert_eq!(prune_rx.len(), 1, "the eviction must have been noticed");

        // The wake-up is the point: the engine is parked on a silent peer
        // with keepalive off, so only the signal itself can reach it.
        tokio::time::timeout(core::time::Duration::from_secs(5), async {
            while !prune_rx.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the signal must wake the engine and be consumed");
    };

    futures_util::pin_mut!(engine);
    futures_util::pin_mut!(exercise);
    match futures_util::future::select(engine, exercise).await {
        futures_util::future::Either::Left(_) => panic!("the engine ended early"),
        futures_util::future::Either::Right(((), _)) => {}
    }
}

/// The cap is a hard bound: nothing drains this channel, as during a pending
/// dial or a backoff sleep.
#[tokio::test]
async fn the_command_queue_is_bounded() {
    let (handle, cmd_rx, _prune_rx) = test_handle_capped(2);

    for topic in ["one", "two", "three", "four"] {
        handle
            .write(topic, Payload::from(&b"x"[..]))
            .expect("the engine is still running");
    }

    assert_eq!(cmd_rx.len(), 2, "the backlog must not exceed the cap");
    // Oldest-first: the two most recent writes are the ones kept.
    for expected in ["three", "four"] {
        match cmd_rx.try_recv() {
            Ok(ClientCmd::Write { topic, .. }) => assert_eq!(topic, expected),
            _ => panic!("the newest writes must survive eviction"),
        }
    }
}

/// `usize::MAX` was the old "unbounded" sentinel; preallocated, it would abort
/// in the allocator, so it has to degrade to the ceiling instead.
#[tokio::test]
async fn an_unbounded_cap_degrades_to_the_ceiling() {
    struct UndialableRemote;
    impl Dialer for UndialableRemote {
        fn connect(&self) -> BoxFut<'_, TransportResult<Box<dyn Connection>>> {
            Box::pin(async { Err(TransportError::Closed) })
        }
    }

    let config = ClientConfig {
        max_offline_queue: usize::MAX,
        ..Default::default()
    };
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    let (handle, _engine) = run_client(UndialableRemote, NullCodec, config, ctx);

    handle
        .write("t", Payload::from(&b"x"[..]))
        .expect("the engine is still running");
}

/// A zero cap is clamped, not honored: every command reaches the engine
/// through this channel, so a zero-capacity one could never deliver.
#[tokio::test]
async fn a_zero_cap_is_clamped_to_one() {
    let (handle, cmd_rx, _prune_rx) = test_handle_capped(0);
    let (reply, rx) = oneshot::channel();

    handle
        .enqueue(ClientCmd::Call {
            id: 1,
            method: String::from("one"),
            params: Payload::from(&b"x"[..]),
            reply,
        })
        .expect("the engine is still running");
    handle
        .write("later", Payload::from(&b"x"[..]))
        .expect("the engine is still running");

    assert_eq!(cmd_rx.len(), 1, "a clamped cap still holds exactly one");
    assert!(rx.await.is_err(), "and the evicted caller learns it");
}

/// The cap is the channel's own, so it holds across cloned handles without an
/// admission lock: a full channel evicts rather than admitting a second sender.
#[tokio::test]
async fn cloned_handles_cannot_exceed_the_cap() {
    let (handle, cmd_rx, _prune_rx) = test_handle_capped(1);
    let other = handle.clone();

    handle
        .write("first", Payload::from(&b"x"[..]))
        .expect("the engine is still running");
    other
        .write("second", Payload::from(&b"x"[..]))
        .expect("the engine is still running");

    assert_eq!(cmd_rx.len(), 1, "clones share one bounded channel");
    match cmd_rx.try_recv() {
        Ok(ClientCmd::Write { topic, .. }) => assert_eq!(topic, "second"),
        _ => panic!("oldest-first eviction must hold across clones"),
    }
}

/// A trimmed command is not silently lost: it carried the only sender of its
/// reply channel, so the caller resolves rather than awaiting a reply the
/// engine will never send.
#[tokio::test]
async fn a_trimmed_call_fails_its_caller() {
    let (handle, _cmd_rx, _prune_rx) = test_handle_capped(1);
    let (reply, rx) = oneshot::channel();
    handle
        .enqueue(ClientCmd::Call {
            id: 1,
            method: String::from("one"),
            params: Payload::from(&b"x"[..]),
            reply,
        })
        .expect("the engine is still running");

    // At cap 1 the next command displaces it.
    handle
        .write("later", Payload::from(&b"x"[..]))
        .expect("the engine is still running");

    assert!(
        rx.await.is_err(),
        "a trimmed call must not leave its caller waiting"
    );
}

type SubSinks = HashMap<String, Sender<Result<SubUpdate, RpcError>>>;
type SubCursors = HashMap<String, u64>;

/// One sink and its cursor, for driving [`deliver`] directly.
fn test_sink() -> (SubSinks, SubCursors, Receiver<Result<SubUpdate, RpcError>>) {
    let (tx, rx) = async_channel::bounded(SUBSCRIBE_CHANNEL_CAP);
    let mut subs = HashMap::new();
    subs.insert(String::from("1"), tx);
    (subs, HashMap::new(), rx)
}

fn deliver_event(subs: &mut SubSinks, last_seq: &mut SubCursors, seq: u64) {
    deliver(
        subs,
        last_seq,
        "1",
        seq,
        SubUpdate::new(Payload::from(&b"x"[..]), crate::Stamp::from_nanos(0)),
        Delivery::Event,
    );
}

/// `seq` arrives off the wire unvalidated, so the ceiling is reachable by a
/// peer. Computing the gap as `prev + 1` panicked in debug on the *next*
/// frame, and wrapped to a nonsense gap in release.
#[tokio::test]
async fn a_saturated_sequence_does_not_overflow() {
    let (mut subs, mut last_seq, rx) = test_sink();

    deliver_event(&mut subs, &mut last_seq, u64::MAX);
    deliver_event(&mut subs, &mut last_seq, 5);

    let skips: Vec<u64> = core::iter::from_fn(|| rx.try_recv().ok())
        .map(|u| u.unwrap().skipped)
        .collect();
    assert_eq!(skips.len(), 2, "both frames must be delivered");
    assert_eq!(skips[1], 0, "a saturated cursor cannot manufacture a gap");
}

/// A repeated or reordered `seq` is delivered but must not rewind the cursor:
/// a lower cursor makes the *next* valid frame look like a jump, reporting a
/// loss that never happened.
#[tokio::test]
async fn a_rewound_sequence_does_not_invent_a_gap() {
    let (mut subs, mut last_seq, rx) = test_sink();

    for seq in [1, 3, 2, 4] {
        deliver_event(&mut subs, &mut last_seq, seq);
    }

    let skips: Vec<u64> = core::iter::from_fn(|| rx.try_recv().ok())
        .map(|u| u.unwrap().skipped)
        .collect();
    assert_eq!(
        skips,
        alloc::vec![0, 1, 0, 0],
        "only the real gap (2 missing between 1 and 3) may be reported"
    );
    assert_eq!(last_seq.get("1"), Some(&4));
}

/// A slow subscriber whose sink is already full of updates must still see
/// the terminal error, not buffered values followed by a bare EOF.
#[tokio::test]
async fn a_terminal_error_survives_a_full_sink() {
    let (mut subs, mut last_seq, rx) = test_sink();

    for seq in 1..=(SUBSCRIBE_CHANNEL_CAP as u64 + 10) {
        deliver_event(&mut subs, &mut last_seq, seq);
    }
    end_sub(&mut subs, &mut last_seq, "1", RpcError::Protocol);

    let items: Vec<_> = core::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(items.len(), SUBSCRIBE_CHANNEL_CAP);
    assert!(items[..items.len() - 1].iter().all(Result::is_ok));
    assert!(matches!(items.last(), Some(Err(RpcError::Protocol))));
    assert!(rx.is_closed(), "the sink is dropped after the error");
}

/// The mirror's loss contract (see [`inbound_pump`]): a server-reported gap
/// is stepped over, not treated as a fault. The update *carrying* `skipped`
/// is itself produced into the local record — it is current state, which is
/// all a mirror promises — and delivery continues past it.
#[tokio::test]
async fn a_mirror_gap_still_routes_and_keeps_mirroring() {
    let (inbound, seen) = recording_inbound("tele");
    let (events, rx) = async_channel::bounded(SUBSCRIBE_CHANNEL_CAP);
    let pump = inbound_pump(Box::pin(rx), inbound, Arc::from("tele"));
    let remote = async {
        for (data, skipped) in [(&b"gapped"[..], 7u64), (&b"after"[..], 0)] {
            events
                .send(Ok(SubUpdate::new(
                    Payload::from(data),
                    crate::Stamp::from_nanos(0),
                )
                .with_skipped(skipped)))
                .await
                .expect("the pump holds the receiver");
        }
        // Stop the engine, so the pump returns.
        drop(events);
    };
    #[cfg(feature = "std")]
    let gap_seen = Arc::new(core::sync::atomic::AtomicUsize::new(0));
    #[cfg(feature = "std")]
    let pump = crate::session::events::capture::future(
        {
            let seen = gap_seen.clone();
            Arc::new(move |event| match event {
                SessionEvent::MirrorGap { topic, skipped } => {
                    assert_eq!((*topic, *skipped), ("tele", 7));
                    seen.fetch_add(1, Ordering::Relaxed);
                }
                // The test's own shutdown.
                SessionEvent::MirrorInterrupted { .. }
                | SessionEvent::MirrorStopped { error: None, .. } => {}
                other => panic!("unexpected event: {other:?}"),
            })
        },
        pump,
    );
    futures_util::future::join(pump, remote).await;
    #[cfg(feature = "std")]
    assert_eq!(gap_seen.load(Ordering::Relaxed), 1);

    let seen = seen.lock();
    assert_eq!(seen.len(), 2, "the gap must not drop or end the mirror");
    assert_eq!(
        seen[0].as_slice(),
        b"gapped",
        "the update reporting the gap must still be produced"
    );
    assert_eq!(seen[1].as_slice(), b"after", "mirroring must continue");
}

/// An inbound dispatch for `topic` that records every value it is handed.
type Seen = Arc<spin::Mutex<Vec<Vec<u8>>>>;
fn recording_inbound(topic: &'static str) -> (crate::InboundDispatch, Seen) {
    let seen: Seen = Arc::new(spin::Mutex::new(Vec::new()));
    let recorder = seen.clone();
    let ingest: crate::connector::IngestFn = Arc::new(move |_ctx, _m, bytes: &[u8]| {
        recorder.lock().push(bytes.to_vec());
        Ok(crate::IngestOutcome::current())
    });
    let route = crate::router::CompiledRoute::exact(topic, ingest);
    let router = crate::router::Router::new(&crate::ExactGrammar, alloc::vec![route]);
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    (crate::InboundDispatch::from_parts(router, ctx), seen)
}

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

struct Pipe {
    tx: UnboundedSender<Vec<u8>>,
    rx: UnboundedReceiver<Vec<u8>>,
    peer: PeerInfo,
}
impl Connection for Pipe {
    fn recv(&mut self) -> BoxFut<'_, TransportResult<Option<Vec<u8>>>> {
        Box::pin(async move { Ok(self.rx.recv().await) })
    }
    fn send<'a>(&'a mut self, frame: &'a [u8]) -> BoxFut<'a, TransportResult<()>> {
        let sent = self.tx.send(frame.to_vec());
        Box::pin(async move { sent.map_err(|_| TransportError::Closed) })
    }
    fn peer(&self) -> &PeerInfo {
        &self.peer
    }
}
/// Hands the server end of every dialed connection to the test.
struct PipeDialer(UnboundedSender<Pipe>);
impl Dialer for PipeDialer {
    fn connect(&self) -> BoxFut<'_, TransportResult<Box<dyn Connection>>> {
        let (to_server, from_client) = unbounded_channel();
        let (to_client, from_server) = unbounded_channel();
        let server = Pipe {
            tx: to_client,
            rx: from_client,
            peer: PeerInfo::default(),
        };
        let sent = self.0.send(server);
        Box::pin(async move {
            sent.map_err(|_| TransportError::Closed)?;
            Ok(Box::new(Pipe {
                tx: to_server,
                rx: from_server,
                peer: PeerInfo::default(),
            }) as Box<dyn Connection>)
        })
    }
}
/// Minimal client-side codec for exercising the real engine over a pipe.
struct WireCodec;
impl EnvelopeCodec for WireCodec {
    fn decode(&self, _frame: &[u8]) -> Result<Inbound, CodecError> {
        Err(CodecError::Malformed)
    }
    fn encode(&self, _msg: Outbound<'_>, _out: &mut Vec<u8>) -> Result<(), CodecError> {
        Err(CodecError::Malformed)
    }
    fn encode_inbound(&self, msg: Inbound, out: &mut Vec<u8>) -> Result<(), CodecError> {
        match msg {
            // A topic the codec cannot express, for encode-failure tests.
            Inbound::Subscribe { topic, .. } if topic == "unencodable" => {
                Err(CodecError::Malformed)
            }
            Inbound::Subscribe { id, topic } => {
                out.extend_from_slice(alloc::format!("S {id} {topic}").as_bytes());
                Ok(())
            }
            Inbound::Unsubscribe { sub } => {
                out.extend_from_slice(alloc::format!("U {sub}").as_bytes());
                Ok(())
            }
            Inbound::Ping => {
                out.push(b'P');
                Ok(())
            }
            Inbound::Write { topic, .. } => {
                out.extend_from_slice(alloc::format!("W {topic}").as_bytes());
                Ok(())
            }
            Inbound::Request { id, method, .. } => {
                out.extend_from_slice(alloc::format!("R {id} {method}").as_bytes());
                Ok(())
            }
        }
    }
    fn hello(&self) -> Option<(&'static str, Payload)> {
        Some(("hello", Payload::from(&b"{}"[..])))
    }
    fn decode_outbound<'a>(&self, frame: &'a [u8]) -> Result<Outbound<'a>, CodecError> {
        let text = core::str::from_utf8(frame).map_err(|_| CodecError::Malformed)?;
        let mut parts = text.splitn(4, ' ');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("missing"), Some(sub), _, _) => Err(CodecError::MissingStamp { sub: sub.into() }),
            (Some("error"), Some(id), Some(reason), _) => Ok(Outbound::Reply {
                id: id.parse().map_err(|_| CodecError::Malformed)?,
                result: Err(match reason {
                    "absent" => RpcError::NotFound,
                    "internal" => RpcError::Internal,
                    "denied" => RpcError::Denied,
                    "protocol" => RpcError::Protocol,
                    _ => return Err(CodecError::Malformed),
                }),
            }),
            (Some("pong"), session, None, None) => Ok(Outbound::Pong {
                session: match session {
                    None => None,
                    Some("yes") => Some(true),
                    Some("no") => Some(false),
                    _ => return Err(CodecError::Malformed),
                },
            }),
            (Some("E"), Some(sub), Some(seq), Some(data)) => Ok(Outbound::Event {
                sub,
                seq: seq.parse().map_err(|_| CodecError::Malformed)?,
                topic: None,
                ts: crate::Stamp::from_nanos(0),
                data: Payload::from(data.as_bytes()),
            }),
            _ => Err(CodecError::Malformed),
        }
    }
}

#[tokio::test]
async fn a_mirror_survives_a_real_reconnect() {
    /// Read the subscribe on a fresh connection and publish `value` to it.
    async fn serve_one(server: &mut Pipe, value: &str) {
        let frame = server.rx.recv().await.expect("the mirror subscribes");
        let frame = String::from_utf8(frame).unwrap();
        let mut parts = frame.split(' ');
        assert_eq!(parts.next(), Some("S"));
        let id = parts.next().unwrap().to_string();
        assert_eq!(parts.next(), Some("tele"));
        server
            .tx
            .send(alloc::format!("E {id} 1 {value}").into_bytes())
            .unwrap();
    }

    async fn wait_for(seen: &Seen, n: usize) {
        while seen.lock().len() < n {
            tokio::time::sleep(core::time::Duration::from_millis(1)).await;
        }
    }

    let (inbound, seen) = recording_inbound("tele");
    let (servers_tx, mut servers) = unbounded_channel();
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    let config = ClientConfig {
        reconnect: true,
        reconnect_delay: 0,
        max_reconnect_delay: 0,
        ..ClientConfig::default()
    };
    let (handle, engine) = run_client(PipeDialer(servers_tx), WireCodec, config, ctx);
    let stream = handle.subscribe_durable("tele").unwrap();
    drop(handle);
    let engine = tokio::spawn(engine);
    let pump = tokio::spawn(inbound_pump(stream, inbound, Arc::from("tele")));

    tokio::time::timeout(core::time::Duration::from_secs(5), async {
        let mut server = servers.recv().await.unwrap();
        serve_one(&mut server, "before").await;
        wait_for(&seen, 1).await;
        // The server goes away; the engine redials.
        drop(server);
        let mut server = servers.recv().await.unwrap();
        serve_one(&mut server, "after").await;
        wait_for(&seen, 2).await;
    })
    .await
    .expect("the mirror must resume on the new connection");

    assert_eq!(*seen.lock(), [b"before".to_vec(), b"after".to_vec()]);
    pump.abort();
    let _ = pump.await;
    tokio::time::timeout(core::time::Duration::from_secs(2), engine)
        .await
        .expect("last stream dropped")
        .unwrap();
}

impl Pipe {
    fn frame(&mut self) -> String {
        String::from_utf8(self.rx.try_recv().expect("expected an outbound frame")).unwrap()
    }

    fn subscribe_id(&mut self, topic: &str) -> String {
        let frame = self.frame();
        let mut parts = frame.split(' ');
        assert_eq!(parts.next(), Some("S"));
        let id = parts.next().unwrap();
        assert_eq!(parts.next(), Some(topic));
        id.into()
    }

    fn reply(&self, frame: String) {
        self.tx.send(frame.into_bytes()).unwrap();
    }
}

#[derive(Clone, Default)]
struct SleepLog {
    #[cfg(target_has_atomic = "64")]
    clock: Arc<crate::executor::test_support::ManualClock>,
    waits: Arc<spin::Mutex<Vec<u64>>>,
    block_first: bool,
    yield_on_sleep: bool,
}

impl crate::RuntimeOps for SleepLog {
    fn name(&self) -> &'static str {
        "sleep-log"
    }
    fn sleep(&self, d: core::time::Duration) -> crate::executor::BoxFuture {
        let mut waits = self.waits.lock();
        waits.push(d.as_millis() as u64);
        if self.block_first && waits.len() == 1 {
            Box::pin(pending())
        } else if self.yield_on_sleep {
            Box::pin(tokio::task::yield_now())
        } else {
            Box::pin(core::future::ready(()))
        }
    }
    fn log(&self, _level: crate::LogLevel, _msg: &str) {}
    fn new_clock(&self) -> Arc<dyn crate::InstanceClock> {
        #[cfg(target_has_atomic = "64")]
        return self.clock.clone();
        #[cfg(not(target_has_atomic = "64"))]
        crate::executor::test_support::NoopRuntimeOps.new_clock()
    }
}

/// Poll explicitly so the test controls exactly which commands arrive during an outage.
fn pipe_client(clock: SleepLog) -> (ClientHandle, BoxFut<'static, ()>, UnboundedReceiver<Pipe>) {
    let (tx, rx) = unbounded_channel();
    let config = ClientConfig {
        reconnect_delay: 100,
        max_reconnect_delay: 300,
        reconnect_jitter: false,
        max_offline_queue: 1,
        ..ClientConfig::default()
    };
    let (handle, engine) = run_client(
        PipeDialer(tx),
        WireCodec,
        config,
        crate::RuntimeContext::new(Arc::new(clock)),
    );
    (handle, engine, rx)
}

#[tokio::test]
async fn durable_refusals_back_off_on_the_same_connection() {
    let clock = SleepLog::default();
    let (handle, mut engine, mut servers) = pipe_client(clock.clone());
    let mut stream = handle.subscribe_durable("tele").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let mut id = server.subscribe_id("tele");
    for reason in ["absent", "absent", "internal"] {
        server.reply(alloc::format!("error {id} {reason}"));
        assert!(futures_util::poll!(&mut engine).is_pending());
        let next = server.subscribe_id("tele");
        assert_ne!(id, next);
        id = next;
    }
    server.reply(alloc::format!("E {id} 1 recovered"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(
        stream.next().await.unwrap().unwrap().data.as_ref(),
        b"recovered"
    );
    assert_eq!(*clock.waits.lock(), [100, 200, 300]);
}

#[tokio::test]
async fn outage_writes_precede_replay_and_one_shots_end() {
    let (handle, mut engine, mut servers) = pipe_client(SleepLog {
        yield_on_sleep: true,
        ..Default::default()
    });
    let mut once = handle.subscribe("once").unwrap();
    let mut durable = handle.subscribe_durable("first").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    server.subscribe_id("once");
    let before = server.subscribe_id("first");
    server.reply(alloc::format!("E {before} 20 before"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(durable.next().await.unwrap().unwrap().skipped, 19);
    drop(server);
    // Let the engine observe EOF and park in its redial sleep.
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert!(once.next().await.is_none());
    handle.write("queued", Payload::from(&b"new"[..])).unwrap();
    let _second = handle.subscribe_durable("second").unwrap();
    let _third = handle.subscribe_durable("third").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    assert_eq!(server.frame(), "W queued");
    let after = server.subscribe_id("first");
    assert_ne!(before, after);
    server.subscribe_id("second");
    server.subscribe_id("third");
    assert!(server.rx.try_recv().is_err());
    server.reply(alloc::format!("E {after} 2 after"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(durable.next().await.unwrap().unwrap().skipped, 1);
}

#[tokio::test]
async fn dropping_a_quiet_stream_unsubscribes_and_releases_the_engine() {
    let (handle, mut engine, mut servers) = pipe_client(SleepLog::default());
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let stream = handle.subscribe_durable("quiet").unwrap();
    drop(handle);
    assert!(futures_util::poll!(&mut engine).is_pending());
    let id = server.subscribe_id("quiet");
    drop(stream);
    assert!(futures_util::poll!(&mut engine).is_ready());
    assert_eq!(server.frame(), alloc::format!("U {id}"));
}

#[tokio::test]
async fn disconnect_discards_pending_retry_and_quiet_topics_replay_immediately() {
    let clock = SleepLog {
        block_first: true,
        ..Default::default()
    };
    let (handle, mut engine, mut servers) = pipe_client(clock.clone());
    let _stream = handle.subscribe_durable("quiet").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let id = server.subscribe_id("quiet");
    server.reply(alloc::format!("error {id} absent"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert!(server.rx.try_recv().is_err());
    for _ in 0..3 {
        drop(server);
        assert!(futures_util::poll!(&mut engine).is_pending());
        server = servers.try_recv().unwrap();
        server.subscribe_id("quiet");
    }
    // One blocked subscription retry, then only the engine's redial delays.
    assert_eq!(*clock.waits.lock(), [100, 100, 100, 100]);
}

#[tokio::test]
async fn permanent_errors_end_only_the_affected_subscription() {
    let (handle, mut engine, mut servers) = pipe_client(SleepLog::default());
    let mut bad = handle.subscribe_durable("bad").unwrap();
    let mut denied = handle.subscribe_durable("denied").unwrap();
    let mut protocol = handle.subscribe_durable("protocol").unwrap();
    let mut good = handle.subscribe_durable("good").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let id = server.subscribe_id("bad");
    let refused = server.subscribe_id("denied");
    let remote = server.subscribe_id("protocol");
    let live = server.subscribe_id("good");
    server.reply(alloc::format!("missing {id}"));
    server.reply(alloc::format!("error {refused} denied"));
    server.reply(alloc::format!("error {remote} protocol"));
    server.reply(alloc::format!("E {live} 1 ok"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert!(matches!(bad.next().await, Some(Err(RpcError::Protocol))));
    assert!(matches!(
        protocol.next().await,
        Some(Err(RpcError::Protocol))
    ));
    assert!(matches!(denied.next().await, Some(Err(RpcError::Denied))));
    assert!(bad.next().await.is_none() && denied.next().await.is_none());
    assert_eq!(server.frame(), alloc::format!("U {id}"));
    assert!(server.rx.try_recv().is_err());
    assert!(good.next().await.unwrap().is_ok());
}

#[tokio::test]
async fn an_unencodable_durable_subscription_ends_alone_and_keeps_the_link() {
    let (handle, mut engine, mut servers) = pipe_client(SleepLog::default());
    let mut bad = handle.subscribe_durable("unencodable").unwrap();
    let mut good = handle.subscribe_durable("good").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    // Only the encodable subscription reaches the wire.
    let live = server.subscribe_id("good");
    assert!(server.rx.try_recv().is_err());
    assert!(matches!(bad.next().await, Some(Err(RpcError::Protocol))));
    assert!(bad.next().await.is_none());
    // The link survives: no redial, and the other subscription keeps working.
    server.reply(alloc::format!("E {live} 1 ok"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert!(good.next().await.unwrap().is_ok());
    assert!(servers.try_recv().is_err());
}

#[cfg(feature = "std")]
#[tokio::test]
async fn durable_events_distinguish_initial_wait_from_an_interruption() {
    let (handle, engine, mut servers) = pipe_client(SleepLog::default());
    let _stream = handle.subscribe_durable("tele").unwrap();
    let events = Arc::new(spin::Mutex::new(Vec::new()));
    let log = events.clone();
    let mut engine = Box::pin(crate::session::events::capture::future(
        Arc::new(move |event| {
            log.lock().push(match event {
                SessionEvent::MirrorInterrupted { .. } => "interrupted",
                SessionEvent::MirrorWaiting { .. } => "waiting",
                SessionEvent::MirrorResumed { .. } => "resumed",
                other => panic!("unexpected event {other:?}"),
            });
        }),
        engine,
    ));
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    for _ in 0..2 {
        let id = server.subscribe_id("tele");
        server.reply(alloc::format!("error {id} absent"));
        assert!(futures_util::poll!(&mut engine).is_pending());
    }
    for deliver in [false, true, false, false, true] {
        let id = server.subscribe_id("tele");
        if deliver {
            server.reply(alloc::format!("E {id} 1 value"));
            assert!(futures_util::poll!(&mut engine).is_pending());
        }
        drop(server);
        assert!(futures_util::poll!(&mut engine).is_pending());
        server = servers.try_recv().unwrap();
    }
    assert_eq!(
        *events.lock(),
        [
            "waiting",
            "resumed",
            "interrupted",
            "resumed",
            "interrupted"
        ]
    );
}

#[tokio::test]
async fn last_stream_drop_stops_a_pending_dial() {
    struct PendingDial;
    impl Dialer for PendingDial {
        fn connect(&self) -> BoxFut<'_, TransportResult<Box<dyn Connection>>> {
            Box::pin(pending())
        }
    }
    let ctx = crate::RuntimeContext::new(Arc::new(crate::executor::test_support::NoopRuntimeOps));
    let (handle, mut engine) = run_client(PendingDial, WireCodec, ClientConfig::default(), ctx);
    let stream = handle.subscribe_durable("quiet").unwrap();
    drop(handle);
    assert!(futures_util::poll!(&mut engine).is_pending());
    drop(stream);
    assert!(futures_util::poll!(&mut engine).is_ready());
}

#[tokio::test]
async fn engine_drop_ends_unprocessed_registrations() {
    let (handle, engine, _servers) = pipe_client(SleepLog::default());
    let mut stream = handle.subscribe_durable("quiet").unwrap();
    drop(engine);
    assert!(stream.next().await.is_none());
    assert!(matches!(
        handle.subscribe_durable("late"),
        Err(RpcError::Internal)
    ));
}

#[tokio::test]
async fn shutdown_drains_a_write_queued_during_redial() {
    let (handle, mut engine, mut servers) = pipe_client(SleepLog {
        yield_on_sleep: true,
        ..Default::default()
    });
    assert!(futures_util::poll!(&mut engine).is_pending());
    drop(servers.try_recv().unwrap());
    // The engine sees EOF and enters the redial delay with a queued write
    // and both sender channels closed.
    handle.write("last", Payload::from(&b"value"[..])).unwrap();
    drop(handle);
    tokio::time::timeout(core::time::Duration::from_secs(2), &mut engine)
        .await
        .unwrap();
    let mut server = servers.try_recv().expect("redial to drain the queue");
    assert_eq!(server.frame(), "W last");
    assert!(server.rx.try_recv().is_err());
}

#[tokio::test]
async fn zero_redial_delay_still_paces_transient_refusals() {
    let (tx, mut servers) = unbounded_channel();
    let clock = SleepLog::default();
    let config = ClientConfig {
        reconnect_delay: 0,
        max_reconnect_delay: 0,
        ..ClientConfig::default()
    };
    let (handle, mut engine) = run_client(
        PipeDialer(tx),
        WireCodec,
        config,
        crate::RuntimeContext::new(Arc::new(clock.clone())),
    );
    let _stream = handle.subscribe_durable("missing").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    for reason in ["absent", "internal"] {
        let id = server.subscribe_id("missing");
        server.reply(alloc::format!("error {id} {reason}"));
        assert!(futures_util::poll!(&mut engine).is_pending());
    }
    drop(server);
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(*clock.waits.lock(), [100, 100, 0]);
}

#[cfg(feature = "std")]
#[tokio::test]
async fn full_sink_reports_wire_recovery_and_preserves_the_local_gap() {
    let (handle, engine, mut servers) = pipe_client(SleepLog::default());
    let mut stream = handle.subscribe_durable("tele").unwrap();
    let resumed = Arc::new(AtomicUsize::new(0));
    let count = resumed.clone();
    let mut engine = Box::pin(tokio::task::unconstrained(
        crate::session::events::capture::future(
            Arc::new(move |event| {
                if matches!(event, SessionEvent::MirrorResumed { .. }) {
                    count.fetch_add(1, Ordering::Relaxed);
                }
            }),
            engine,
        ),
    ));
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let id = server.subscribe_id("tele");
    for seq in 1..SUBSCRIBE_CHANNEL_CAP {
        server.reply(alloc::format!("E {id} {seq} old"));
    }
    assert!(futures_util::poll!(&mut engine).is_pending());
    drop(server);
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    let id = server.subscribe_id("tele");
    server.reply(alloc::format!("E {id} 1 dropped"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(resumed.load(Ordering::Relaxed), 1);
    for _ in 1..SUBSCRIBE_CHANNEL_CAP {
        assert!(stream.next().await.unwrap().is_ok());
    }
    server.reply(alloc::format!("E {id} 2 fresh"));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(stream.next().await.unwrap().unwrap().skipped, 1);
    assert_eq!(resumed.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn durable_terminal_errors_survive_a_full_sink_across_reconnect() {
    for expected in [RpcError::Denied, RpcError::Internal] {
        let (handle, engine, mut servers) = pipe_client(SleepLog::default());
        let mut engine = Box::pin(tokio::task::unconstrained(engine));
        let mut stream = handle.subscribe_durable("tele").unwrap();
        assert!(futures_util::poll!(&mut engine).is_pending());
        let mut server = servers.try_recv().unwrap();
        let id = server.subscribe_id("tele");
        for seq in 1..=SUBSCRIBE_CHANNEL_CAP {
            server.reply(alloc::format!("E {id} {seq} old"));
        }
        assert!(futures_util::poll!(&mut engine).is_pending());
        drop(server);
        if expected == RpcError::Internal {
            handle.next_id.store(usize::MAX, Ordering::Relaxed);
        }
        assert!(futures_util::poll!(&mut engine).is_pending());
        let mut server = servers.try_recv().unwrap();
        if expected == RpcError::Denied {
            let id = server.subscribe_id("tele");
            server.reply(alloc::format!("error {id} denied"));
            assert!(futures_util::poll!(&mut engine).is_pending());
        }
        for _ in 1..SUBSCRIBE_CHANNEL_CAP {
            assert!(stream.next().await.unwrap().is_ok());
        }
        assert_eq!(stream.next().await.unwrap().unwrap_err(), expected);
        assert!(stream.next().await.is_none());
    }
}

#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn unsent_durable_work_does_not_postpone_keepalive() {
    let (tx, mut servers) = unbounded_channel();
    let runtime = SleepLog {
        yield_on_sleep: true,
        ..Default::default()
    };
    let clock = runtime.clock.clone();
    let config = ClientConfig {
        keepalive_interval: Some(100),
        ..ClientConfig::default()
    };
    let (handle, mut engine) = run_client(
        PipeDialer(tx),
        WireCodec,
        config,
        crate::RuntimeContext::new(Arc::new(runtime)),
    );
    assert!(futures_util::poll!(&mut engine).is_pending());
    let mut server = servers.try_recv().unwrap();
    clock.advance(core::time::Duration::from_millis(50));
    // Exhausted ids force a durable step without any outbound frame.
    handle.next_id.store(usize::MAX, Ordering::Relaxed);
    let mut stream = handle.subscribe_durable("tele").unwrap();
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert!(matches!(stream.next().await, Some(Err(RpcError::Internal))));
    assert!(server.rx.try_recv().is_err());
    clock.advance(core::time::Duration::from_millis(50));
    assert!(futures_util::poll!(&mut engine).is_pending());
    assert_eq!(server.frame(), "P");
}

// ---------------------------------------------------------------------------
// #612: a server that restarted behind a connection that stayed open.
// ---------------------------------------------------------------------------

/// A client that greets, pings after 100 ms of silence, and never redials
/// (a serial line's `OneShotDialer` cannot).
#[cfg(target_has_atomic = "64")]
fn greeting_client(
    sends_hello: bool,
) -> (
    ClientHandle,
    BoxFut<'static, ()>,
    UnboundedReceiver<Pipe>,
    Arc<crate::executor::test_support::ManualClock>,
) {
    let runtime = SleepLog {
        yield_on_sleep: true,
        ..Default::default()
    };
    let clock = runtime.clock.clone();
    let (tx, rx) = unbounded_channel();
    let config = ClientConfig {
        reconnect: false,
        sends_hello,
        keepalive_interval: Some(100),
        ..ClientConfig::default()
    };
    let (handle, engine) = run_client(
        PipeDialer(tx),
        WireCodec,
        config,
        crate::RuntimeContext::new(Arc::new(runtime)),
    );
    (handle, engine, rx, clock)
}

/// Poll the engine until it parks: the sleeps in these tests only yield.
#[cfg(target_has_atomic = "64")]
async fn settle(engine: &mut BoxFut<'static, ()>) {
    for _ in 0..16 {
        assert!(
            futures_util::poll!(&mut *engine).is_pending(),
            "the engine stopped"
        );
        tokio::task::yield_now().await;
    }
}

/// Every frame the client sent since the last call.
#[cfg(target_has_atomic = "64")]
fn drain(server: &mut Pipe) -> Vec<String> {
    let mut frames = Vec::new();
    while let Ok(f) = server.rx.try_recv() {
        frames.push(String::from_utf8(f).unwrap());
    }
    frames
}

/// Go silent past the keepalive window and return the client's frames,
/// which must include a ping.
#[cfg(target_has_atomic = "64")]
async fn ping_window(
    engine: &mut BoxFut<'static, ()>,
    clock: &crate::executor::test_support::ManualClock,
    server: &mut Pipe,
) -> Vec<String> {
    clock.advance(core::time::Duration::from_millis(100));
    settle(engine).await;
    let frames = drain(server);
    assert!(frames.iter().any(|f| f == "P"), "no ping in {frames:?}");
    frames
}

/// The server answers a ping with "no session": the client greets again and
/// replays its durable subscriptions on the same connection, without a redial,
/// and the mirror carries on.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn a_lost_session_is_restarted_on_the_same_connection() {
    let (handle, mut engine, mut servers, clock) = greeting_client(true);
    let mut stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    assert_eq!(server.frame(), "R 0 hello");
    let first = server.subscribe_id("tele");
    server.reply(alloc::format!("E {first} 1 before"));
    settle(&mut engine).await;
    assert_eq!(&*stream.next().await.unwrap().unwrap().data, b"before");

    // The server restarted: the line is up, its session is gone.
    ping_window(&mut engine, &clock, &mut server).await;
    server.reply("pong no".into());
    settle(&mut engine).await;
    let frames = drain(&mut server);
    assert_eq!(
        frames[0], "R 0 hello",
        "greets the new server first: {frames:?}"
    );
    let second = frames
        .iter()
        .find_map(|f| f.strip_prefix("S ").and_then(|r| r.strip_suffix(" tele")))
        .expect("the durable subscription is replayed")
        .to_string();
    assert_ne!(second, first, "a fresh subscription id");
    assert!(servers.try_recv().is_err(), "no redial");

    server.reply(alloc::format!("E {second} 1 after"));
    settle(&mut engine).await;
    assert_eq!(&*stream.next().await.unwrap().unwrap().data, b"after");
}

/// A server that still holds the session, or does not report it, changes
/// nothing.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn a_kept_or_unreported_session_is_left_alone() {
    let (handle, mut engine, mut servers, clock) = greeting_client(true);
    let _stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    drain(&mut server);
    for pong in ["pong yes", "pong"] {
        ping_window(&mut engine, &clock, &mut server).await;
        server.reply(pong.into());
        settle(&mut engine).await;
        assert_eq!(drain(&mut server), Vec::<String>::new(), "after {pong:?}");
    }
}

/// A pong the client did not ask for answers a ping from before a session
/// restart, so it says nothing about the session now.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn an_unrequested_pong_is_ignored() {
    let (handle, mut engine, mut servers, _clock) = greeting_client(true);
    let _stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    drain(&mut server);
    server.reply("pong no".into());
    settle(&mut engine).await;
    assert_eq!(drain(&mut server), Vec::<String>::new());
}

/// A client that never greeted has no session for the server to lose.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn a_client_without_hello_ignores_session_reports() {
    let (handle, mut engine, mut servers, clock) = greeting_client(false);
    let _stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    assert_eq!(server.subscribe_id("tele"), "1");
    ping_window(&mut engine, &clock, &mut server).await;
    server.reply("pong no".into());
    settle(&mut engine).await;
    assert_eq!(drain(&mut server), Vec::<String>::new());
}

/// Writes do not count as hearing from the server: a client that writes
/// steadily still pings a server that went quiet, or it could never notice
/// the server restarting.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn steady_writes_do_not_suppress_the_keepalive() {
    let (handle, mut engine, mut servers, clock) = greeting_client(true);
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    drain(&mut server);
    for _ in 0..5 {
        clock.advance(core::time::Duration::from_millis(30));
        handle.write("cfg", Payload::from(&b"1"[..])).unwrap();
        settle(&mut engine).await;
    }
    let frames = drain(&mut server);
    assert!(frames.iter().any(|f| f == "P"), "no ping among {frames:?}");
}

// ---------------------------------------------------------------------------
// #638: a peer that vanished without closing the connection.
// ---------------------------------------------------------------------------

/// A client that pings after 100 ms of silence and may redial.
#[cfg(target_has_atomic = "64")]
fn redialing_client(
    max_unanswered_pings: u32,
) -> (
    ClientHandle,
    BoxFut<'static, ()>,
    UnboundedReceiver<Pipe>,
    Arc<crate::executor::test_support::ManualClock>,
) {
    let runtime = SleepLog {
        yield_on_sleep: true,
        ..Default::default()
    };
    let clock = runtime.clock.clone();
    let (tx, rx) = unbounded_channel();
    let config = ClientConfig {
        keepalive_interval: Some(100),
        max_unanswered_pings,
        ..ClientConfig::default()
    };
    let (handle, engine) = run_client(
        PipeDialer(tx),
        WireCodec,
        config,
        crate::RuntimeContext::new(Arc::new(runtime)),
    );
    (handle, engine, rx, clock)
}

/// The connection never closes, but nothing comes back: the client redials
/// one window after the last allowed ping and replays its subscription.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn a_silent_peer_is_redialed_after_its_unanswered_pings() {
    let (handle, mut engine, mut servers, clock) = redialing_client(2);
    let _stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut silent = servers.try_recv().unwrap();
    silent.subscribe_id("tele");
    for _ in 0..2 {
        ping_window(&mut engine, &clock, &mut silent).await;
        assert!(servers.try_recv().is_err(), "redialed too early");
    }
    clock.advance(core::time::Duration::from_millis(100));
    settle(&mut engine).await;
    let mut next = servers.try_recv().expect("a redial");
    next.subscribe_id("tele");
}

/// Any frame proves the peer alive, not only a pong: the count starts over.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn any_frame_resets_the_unanswered_pings() {
    let (handle, mut engine, mut servers, clock) = redialing_client(2);
    let _stream = handle.subscribe_durable("tele").unwrap();
    settle(&mut engine).await;
    let mut server = servers.try_recv().unwrap();
    let id = server.subscribe_id("tele");
    for seq in 1..=4 {
        for _ in 0..2 {
            ping_window(&mut engine, &clock, &mut server).await;
        }
        server.reply(alloc::format!("E {id} {seq} v"));
        settle(&mut engine).await;
    }
    assert!(servers.try_recv().is_err(), "no redial");
}

/// `0` never gives up, and neither does a client that could not redial.
#[cfg(target_has_atomic = "64")]
#[tokio::test]
async fn a_line_that_cannot_be_redialed_keeps_pinging() {
    for (handle, mut engine, mut servers, clock) in [redialing_client(0), greeting_client(true)] {
        settle(&mut engine).await;
        let mut silent = servers.try_recv().unwrap();
        for _ in 0..6 {
            ping_window(&mut engine, &clock, &mut silent).await;
        }
        assert!(servers.try_recv().is_err(), "no redial");
        drop(handle);
    }
}
