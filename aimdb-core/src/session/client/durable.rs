//! Durable subscription state belongs to the engine. Only new registrations
//! cross the lock. The ordinary offline queue remains available to callers.
use super::*;
use alloc::collections::VecDeque;
use alloc::sync::Weak;
use core::time::Duration;
use futures_core::Stream;
use futures_util::future::Fuse;

// Even an immediate redial policy must pace repeated refusals on a live link.
const MIN_SUBSCRIBE_RETRY_MS: u64 = 100;

type Updates = Result<SubUpdate, RpcError>;
type Inbox = spin::Mutex<Vec<Entry>>;

struct Entry {
    topic: String,
    sink: Sender<Updates>,
    failures: u32,
    received: bool,
    interrupted: bool,
    waiting: Option<RpcError>,
}

impl Entry {
    fn stop(self, error: RpcError) {
        report(SessionEvent::MirrorStopped {
            topic: &self.topic,
            error: Some(&error),
        });
        send_terminal(self.sink, error);
    }
}

/// A live stream owns the engine just like a handle. Wake the engine even
/// when the peer will never send another update on this subscription.
struct Subscription {
    rx: core::pin::Pin<Box<Receiver<Updates>>>,
    owner: Option<StreamOwner>,
    inbox: Weak<Inbox>,
}

// Both channels must close when the last stream ends. The command receiver
// observes shutdown while connected, and the wake receiver during redial.
struct StreamOwner {
    _commands: Sender<ClientCmd>,
    wake: Sender<()>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.rx.close();
        // Repeated subscribe/drop before the engine runs must not accumulate
        // abandoned sinks. Once collected, only the engine touches the entry.
        if let Some(inbox) = self.inbox.upgrade() {
            inbox.lock().retain(|entry| !entry.sink.is_closed());
        }
        if let Some(owner) = &self.owner {
            let _ = owner.wake.try_send(());
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Registrations(Weak<Inbox>);

impl ClientHandle {
    /// Subscribe once and keep receiving through reconnects. The engine
    /// retries missing topics and internal failures with the reconnect policy,
    /// with a minimum wait of 100 ms after jitter, even for zero-delay redials.
    /// Other errors end the stream with an error item. Engine shutdown ends
    /// the stream. Dropping it cancels registration even on a quiet topic.
    ///
    /// Each active stream keeps the engine alive. A reconnect may deliver
    /// a fresh snapshot and starts a new sequence for loss accounting.
    pub fn subscribe_durable(
        &self,
        topic: impl Into<String>,
    ) -> Result<BoxStream<'static, Result<SubUpdate, RpcError>>, RpcError> {
        let inbox = self.registrations.0.upgrade().ok_or(RpcError::Internal)?;
        let (sink, rx) = async_channel::bounded(SUBSCRIBE_CHANNEL_CAP);
        let entry = Entry {
            topic: topic.into(),
            sink,
            failures: 0,
            received: false,
            interrupted: false,
            waiting: None,
        };
        inbox.lock().push(entry);
        self.request_prune();
        let mut subscription = Subscription {
            rx: Box::pin(rx),
            owner: Some(StreamOwner {
                _commands: self.cmd_tx.clone(),
                wake: self.prune_tx.clone(),
            }),
            inbox: self.registrations.0.clone(),
        };
        Ok(Box::pin(futures_util::stream::poll_fn(move |cx| {
            let item = subscription.rx.as_mut().poll_next(cx);
            if matches!(item, core::task::Poll::Ready(None | Some(Err(_)))) {
                subscription.owner.take();
            }
            item
        })))
    }
}

/// Entries move between ready, active and waiting. Only active entries
/// have wire ids. The engine never holds an owning command sender.
pub(super) struct Durable {
    inbox: Arc<Inbox>,
    ids: Arc<AtomicUsize>,
    ready: VecDeque<Entry>,
    active: HashMap<String, Entry>,
    waiting: Vec<(u64, Entry)>,
    cancel: Vec<String>,
    deadline: Option<u64>,
    pub(super) timer: Fuse<crate::executor::BoxFuture>,
}

impl Durable {
    pub(super) fn new(ids: Arc<AtomicUsize>) -> Self {
        Self {
            inbox: Arc::default(),
            ids,
            ready: VecDeque::new(),
            active: HashMap::new(),
            waiting: Vec::new(),
            cancel: Vec::new(),
            deadline: None,
            timer: Fuse::terminated(),
        }
    }

    pub(super) fn registrations(&self) -> Registrations {
        Registrations(Arc::downgrade(&self.inbox))
    }

    pub(super) fn collect(&mut self, ctx: &crate::RuntimeContext) {
        let added = core::mem::take(&mut *self.inbox.lock());
        self.ready.extend(added);
        self.ready.retain(|entry| !entry.sink.is_closed());
        self.waiting.retain(|(_, entry)| !entry.sink.is_closed());
        self.active.retain(|id, entry| {
            if entry.sink.is_closed() {
                self.cancel.push(id.clone());
                false
            } else {
                true
            }
        });
        self.arm(ctx);
    }

    pub(super) fn disconnected(&mut self) {
        self.cancel.clear();
        self.timer = Fuse::terminated();
        self.deadline = None;
        self.ready
            .extend(self.waiting.drain(..).map(|(_, entry)| entry));
        self.ready
            .extend(self.active.drain().map(|(_, entry)| entry));
        self.ready.retain(|entry| !entry.sink.is_closed());
        for entry in &mut self.ready {
            entry.failures = 0;
            if entry.received && !entry.interrupted {
                entry.interrupted = true;
                report(SessionEvent::MirrorInterrupted {
                    topic: &entry.topic,
                });
            }
        }
    }

    /// Wire recovery is independent of buffer space. Only locally accepted
    /// updates advance the sequence cursor in `deliver`.
    pub(super) fn received(&mut self, id: &str) {
        if let Some(entry) = self.active.get_mut(id) {
            if entry.interrupted || entry.waiting.is_some() {
                report(SessionEvent::MirrorResumed {
                    topic: &entry.topic,
                });
            }
            entry.interrupted = false;
            entry.received = true;
            entry.failures = 0;
            entry.waiting = None;
        }
    }

    /// A locally rejected frame leaves the subscription live on the peer.
    /// The caller forwards the terminal error through the normal sink.
    pub(super) fn missing_stamp(&mut self, id: &str) {
        if let Some(entry) = self.active.remove(id) {
            self.cancel.push(id.to_string());
            report(SessionEvent::MirrorStopped {
                topic: &entry.topic,
                error: Some(&RpcError::Protocol),
            });
        }
    }

    /// The codec cannot encode this subscription's request, which nothing
    /// will change, so end it for good instead of replaying it.
    pub(super) fn unencodable(
        &mut self,
        id: &str,
        sinks: &mut HashMap<String, Sender<Updates>>,
        cursors: &mut HashMap<String, u64>,
    ) {
        sinks.remove(id);
        cursors.remove(id);
        if let Some(entry) = self.active.remove(id) {
            entry.stop(RpcError::Protocol);
        }
    }

    /// Returns the error for one-shot subscriptions, which never retry.
    pub(super) fn failed(
        &mut self,
        id: &str,
        error: RpcError,
        config: &ClientConfig,
        ctx: &crate::RuntimeContext,
    ) -> Option<RpcError> {
        let Some(mut entry) = self.active.remove(id) else {
            return Some(error);
        };
        if matches!(error, RpcError::NotFound | RpcError::Internal) {
            if entry.waiting.as_ref() != Some(&error) {
                report(SessionEvent::MirrorWaiting {
                    topic: &entry.topic,
                    error: &error,
                });
                entry.waiting = Some(error);
            }
            entry.failures = entry.failures.saturating_add(1);
            let delay = delay_ms(entry.failures, ctx.ops().random_u32(), &config.backoff())
                .max(MIN_SUBSCRIBE_RETRY_MS);
            let due = ctx
                .time()
                .now()
                .as_nanos()
                .saturating_add(delay.saturating_mul(1_000_000));
            self.waiting.push((due, entry));
            self.arm(ctx);
        } else {
            entry.stop(error);
        }
        None
    }

    fn arm(&mut self, ctx: &crate::RuntimeContext) {
        let next = self.waiting.iter().map(|(due, _)| *due).min();
        if self.deadline != next {
            self.deadline = next;
            self.timer = match next {
                Some(due) => ctx
                    .time()
                    .sleep(Duration::from_nanos(
                        due.saturating_sub(ctx.time().now().as_nanos()),
                    ))
                    .fuse(),
                None => Fuse::terminated(),
            };
        }
    }

    pub(super) fn retry(&mut self, ctx: &crate::RuntimeContext) {
        let now = ctx
            .time()
            .now()
            .as_nanos()
            .max(self.deadline.take().unwrap_or_default());
        let mut i = 0;
        while i < self.waiting.len() {
            if self.waiting[i].0 <= now {
                self.ready.push_back(self.waiting.swap_remove(i).1);
            } else {
                i += 1;
            }
        }
        self.arm(ctx);
    }

    pub(super) fn has_work(&self) -> bool {
        !self.cancel.is_empty() || !self.ready.is_empty()
    }

    pub(super) fn next(
        &mut self,
        sinks: &mut HashMap<String, Sender<Updates>>,
        cursors: &mut HashMap<String, u64>,
    ) -> Option<Inbound> {
        if let Some(sub) = self.cancel.pop() {
            sinks.remove(&sub);
            cursors.remove(&sub);
            return Some(Inbound::Unsubscribe { sub });
        }
        while let Some(entry) = self.ready.pop_front() {
            if entry.sink.is_closed() {
                continue;
            }
            let Ok(id) = allocate_id(&self.ids) else {
                entry.stop(RpcError::Internal);
                continue;
            };
            let topic = entry.topic.clone();
            sinks.insert(id.to_string(), entry.sink.clone());
            self.active.insert(id.to_string(), entry);
            return Some(Inbound::Subscribe { id, topic });
        }
        None
    }
}
