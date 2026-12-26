//! AimDB on a phone, as a blocking object that UniFFI exposes to Kotlin.
//!
//! Three records: `phone.observed` is what the app watches, `phone.outbound`
//! is what goes to MQTT (including resends, which the app must not see), and
//! `phone.acks` comes back from the hub.

mod outbox;

use aimdb_core::{buffer::BufferCfg, AimDbBuilder, DbErrorKind};
use aimdb_data_contracts::{publish, subscribe, Key};
use aimdb_mqtt_connector::{MqttConnector, MqttLinkExt};
use aimdb_sync::{AimDbBuilderSyncExt, AimDbHandle, SyncError, SyncProducer};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use outbox::Outbox;
use phone_contract as wire;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

uniffi::setup_scaffolding!();

const OBSERVED: Key<wire::PhoneEvent> = Key::new("phone.observed");
const OUTBOUND: Key<wire::PhoneEvent> = Key::new("phone.outbound");
const ACKS: Key<wire::Ack> = Key::new("phone.acks");

/// Bounded, so a long offline period does not flood the ring on reconnect.
const RESEND_BATCH: usize = 16;
const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum MobileError {
    #[error("invalid configuration: {0}")]
    Config(String),
    #[error("outbox: {0}")]
    Storage(String),
    #[error("aimdb: {0}")]
    Database(String),
    #[error("the node is closed")]
    Closed,
}

impl From<SyncError> for MobileError {
    fn from(e: SyncError) -> Self {
        match e {
            SyncError::RuntimeShutdown => Self::Closed,
            e => Self::Database(e.to_string()),
        }
    }
}

impl From<std::io::Error> for MobileError {
    fn from(e: std::io::Error) -> Self {
        Self::Storage(e.to_string())
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MobileConfig {
    /// `mqtt://host:port`
    pub broker_url: String,
    pub household: String,
    pub area: String,
    /// A file in app-private storage. One node per file.
    pub outbox_path: String,
    pub resend_after_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EventKind {
    ExternalPowerLost,
    ExternalPowerRestored,
    PossibleOutage,
    PossibleOutageEnded,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PhoneEvent {
    pub event_id: String,
    pub kind: EventKind,
    pub observed_at_ms: u64,
}

impl From<EventKind> for wire::EventKind {
    fn from(k: EventKind) -> Self {
        match k {
            EventKind::ExternalPowerLost => Self::ExternalPowerLost,
            EventKind::ExternalPowerRestored => Self::ExternalPowerRestored,
            EventKind::PossibleOutage => Self::PossibleOutage,
            EventKind::PossibleOutageEnded => Self::PossibleOutageEnded,
        }
    }
}

impl From<&wire::PhoneEvent> for PhoneEvent {
    fn from(e: &wire::PhoneEvent) -> Self {
        let kind = match e.kind {
            wire::EventKind::ExternalPowerLost => EventKind::ExternalPowerLost,
            wire::EventKind::ExternalPowerRestored => EventKind::ExternalPowerRestored,
            wire::EventKind::PossibleOutage => EventKind::PossibleOutage,
            wire::EventKind::PossibleOutageEnded => EventKind::PossibleOutageEnded,
        };
        Self {
            event_id: e.event_id.clone(),
            kind,
            observed_at_ms: e.observed_at_ms,
        }
    }
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: PhoneEvent);
    /// The node closed or the subscription failed. Nothing follows.
    fn on_closed(&self);
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(uniffi::Object)]
pub struct MobileNode {
    config: MobileConfig,
    db: AimDbHandle,
    observed: SyncProducer<wire::PhoneEvent>,
    outbound: SyncProducer<wire::PhoneEvent>,
    outbox: Arc<Mutex<Outbox>>,
    stop: Arc<AtomicBool>,
    delivery: Mutex<Option<JoinHandle<()>>>,
}

#[uniffi::export]
impl MobileNode {
    /// Does not wait for the broker, so it works offline.
    #[uniffi::constructor]
    pub fn open(config: MobileConfig) -> Result<Arc<Self>, MobileError> {
        if !wire::valid_household(&config.household) {
            return Err(MobileError::Config(
                "household must be 1-64 letters, digits, '-' or '_'".into(),
            ));
        }
        let outbox = Arc::new(Mutex::new(Outbox::open(Path::new(&config.outbox_path))?));

        let mut builder = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
        let mqtt = builder.connect(MqttConnector::new(config.broker_url.clone()));
        builder.configure(OBSERVED, |reg| {
            reg.buffer(BufferCfg::SpmcRing { capacity: 64 });
        });
        builder.configure(OUTBOUND, |reg| {
            reg.buffer(BufferCfg::SpmcRing { capacity: 64 })
                .output(publish(mqtt, &wire::events_topic(&config.household)).with_qos(1));
        });
        builder.configure(ACKS, |reg| {
            reg.buffer(BufferCfg::SpmcRing { capacity: 64 })
                .input(subscribe(mqtt, &wire::acks_topic(&config.household)).with_qos(1));
        });
        let db = builder.attach()?;
        let observed = db.producer(OBSERVED)?;
        let outbound = db.producer(OUTBOUND)?;
        let mut acks = db.consumer(ACKS)?;

        let stop = Arc::new(AtomicBool::new(false));
        let delivery = {
            let (stop, outbox, outbound) = (stop.clone(), outbox.clone(), outbound.clone());
            let resend_after = Duration::from_millis(config.resend_after_ms.max(100));
            thread::Builder::new()
                .name("aimdb-delivery".into())
                .spawn(move || {
                    // Send what an earlier process left behind straight away.
                    let mut next_send = Instant::now();
                    while !stop.load(Ordering::Acquire) {
                        match acks.get_with_timeout(POLL) {
                            Ok(ack) => {
                                // A failed ack write only causes a resend.
                                let _ = lock(&outbox).ack(&ack.value.event_id);
                            }
                            Err(SyncError::RuntimeShutdown) => return,
                            Err(_) => {}
                        }
                        if Instant::now() >= next_send {
                            next_send = Instant::now() + resend_after;
                            let batch: Vec<_> = lock(&outbox)
                                .pending()
                                .iter()
                                .take(RESEND_BATCH)
                                .cloned()
                                .collect();
                            for event in batch {
                                let _ = outbound.set(event);
                            }
                        }
                    }
                })?
        };

        Ok(Arc::new(Self {
            config,
            db,
            observed,
            outbound,
            outbox,
            stop,
            delivery: Mutex::new(Some(delivery)),
        }))
    }

    /// Stores the event, then publishes it to local observers and the broker.
    /// Touches the disk: call it off the main thread.
    pub fn record(&self, kind: EventKind, observed_at_ms: u64) -> Result<PhoneEvent, MobileError> {
        if self.db.is_closed() {
            return Err(MobileError::Closed);
        }
        let event = wire::PhoneEvent {
            event_id: uuid::Uuid::new_v4().to_string(),
            household: self.config.household.clone(),
            area: self.config.area.clone(),
            kind: kind.into(),
            observed_at_ms,
        };
        lock(&self.outbox).put(event.clone())?;
        self.observed.set(event.clone())?;
        self.outbound.set(event.clone())?;
        Ok((&event).into())
    }

    /// Events not yet acknowledged by the hub.
    pub fn pending(&self) -> Vec<PhoneEvent> {
        lock(&self.outbox)
            .pending()
            .iter()
            .map(Into::into)
            .collect()
    }

    /// Starts with the next event. The listener runs on its own thread.
    pub fn subscribe(
        &self,
        listener: Arc<dyn EventListener>,
    ) -> Result<Arc<Subscription>, MobileError> {
        let mut events = self.db.consumer(OBSERVED)?;
        let gate = Arc::new(Gate {
            active: Mutex::new(true),
            cancelled: AtomicBool::new(false),
        });
        let g = gate.clone();
        let worker = thread::Builder::new()
            .name("aimdb-observe".into())
            .spawn(move || loop {
                let next = events.get_with_timeout(POLL);
                let active = lock(&g.active);
                if !*active || g.cancelled.load(Ordering::Acquire) {
                    return;
                }
                match next {
                    Ok(e) => listener.on_event((&e.value).into()),
                    // Timeouts and lag: keep going.
                    Err(e) if e.kind() == DbErrorKind::Retry => {}
                    Err(SyncError::Db(aimdb_core::DbError::BufferLagged { .. })) => {}
                    Err(_) => {
                        listener.on_closed();
                        return;
                    }
                }
            })?;
        Ok(Arc::new(Subscription {
            gate,
            worker: worker.thread().id(),
        }))
    }

    /// Stops the runtime. Unacknowledged events stay in the outbox.
    pub fn shutdown(&self) -> Result<(), MobileError> {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = lock(&self.delivery).take() {
            let _ = t.join();
        }
        self.db.shutdown()?;
        Ok(())
    }
}

impl Drop for MobileNode {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

struct Gate {
    /// Held during a callback, which is what makes `cancel` a barrier.
    active: Mutex<bool>,
    cancelled: AtomicBool,
}

#[derive(uniffi::Object)]
pub struct Subscription {
    gate: Arc<Gate>,
    worker: ThreadId,
}

#[uniffi::export]
impl Subscription {
    /// Once this returns, no further callback starts and none is running
    /// (except the one calling it, if called from a callback).
    pub fn cancel(&self) {
        self.gate.cancelled.store(true, Ordering::Release);
        if thread::current().id() != self.worker {
            *lock(&self.gate.active) = false;
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.gate.cancelled.store(true, Ordering::Release);
    }
}
