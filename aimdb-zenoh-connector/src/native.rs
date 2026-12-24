//! The `zenoh` crate backend: one session task that subscribes, dispatches
//! inbound samples from the subscriber callbacks, and pulls outbound
//! messages.

use crate::events::{report, ZenohEvent};

use std::boxed::Box;
use std::collections::HashSet;
use std::format;
use std::string::{String, ToString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use std::vec::Vec;

use aimdb_core::{
    log_debug, log_info, AimDb, DbError, DbResult, InboundDispatch, OutboundRoutes, RouteInfo,
    TopicFilter, TopicGrammar, TopicPattern, MAX_CAPTURES,
};
use zenoh::bytes::Encoding;
use zenoh::key_expr::{keyexpr, KeyExpr};
use zenoh::pubsub::Publisher;
use zenoh::sample::{Locality, Sample, SampleKind};
use zenoh::Session;

use crate::connector::BuildFuture;
use crate::shared::Shared;
use crate::wire_version::{self, option, CONTRACT_KEY};
use crate::{ZenohGrammar, SCHEME};

/// The first wait before retrying to open the session; it doubles up to
/// [`OPEN_RETRY_MAX`] while no router answers.
const OPEN_RETRY: Duration = Duration::from_secs(1);
const OPEN_RETRY_MAX: Duration = Duration::from_secs(30);

/// Link config key of an inbound link that fetches the stored value.
pub(crate) const STORED_KEY: &str = "zenoh.stored";

/// Validate every route and return the session task.
pub(crate) fn build<'a>(db: &'a AimDb, shared: &'a Arc<Shared>) -> BuildFuture<'a> {
    Box::pin(async move {
        let inbound = InboundDispatch::new(db, SCHEME, &ZenohGrammar)?;
        // Subscribed now, so values produced before the session opens are kept.
        let outbound = OutboundRoutes::new(db, SCHEME)?;
        let keys = outbound
            .routes()
            .iter()
            .map(route_key)
            .collect::<Result<Vec<_>, _>>()?;
        let contracts = outbound
            .routes()
            .iter()
            .map(|route| contract_name(&route.config.protocol_options))
            .collect::<Result<Vec<_>, _>>()?;
        let filters = subscriptions(&inbound)?;
        let options = InboundOptions::new(&inbound)?;

        log_info!(
            "Zenoh: {} subscriptions, {} outbound routes",
            filters.len(),
            keys.len()
        );
        shared.deposit_zenoh(ZenohParts {
            inbound,
            filters,
            options,
            outbound,
            keys,
            contracts,
        })
    })
}

/// What `build()` prepares for the session task.
pub(crate) struct ZenohParts {
    inbound: InboundDispatch,
    filters: Vec<(KeyExpr<'static>, Box<dyn TopicFilter>)>,
    options: InboundOptions,
    outbound: OutboundRoutes,
    keys: Vec<KeyExpr<'static>>,
    /// Per outbound route: the contract name to put in the encoding.
    contracts: Vec<Option<String>>,
}

/// The contract name of a link whose version travels in the encoding.
fn contract_name(options: &[(String, String)]) -> DbResult<Option<String>> {
    let Some(name) = option(options, CONTRACT_KEY) else {
        return Ok(None);
    };
    if option(options, aimdb_core::connector::WIRE_ENVELOPE_KEY) != Some("inline") {
        return Err(config_error(format!(
            "'{name}' has its version in the encoding and a bound envelope"
        )));
    }
    if !wire_version::is_name(name) {
        return Err(config_error(format!(
            "contract name '{name}' does not fit into an encoding"
        )));
    }
    Ok(Some(name.to_string()))
}

/// What the `zenoh://` options of inbound links ask for.
struct InboundOptions {
    /// The links that take the version from the encoding.
    versioned: Arc<[Box<dyn TopicFilter>]>,
    /// The key expressions to query at startup.
    stored: Vec<KeyExpr<'static>>,
}

impl InboundOptions {
    /// A sample is dispatched once to every link that matches it, so links
    /// that can receive the same sample must agree on both options.
    fn new(inbound: &InboundDispatch) -> DbResult<Self> {
        let mut links = Vec::with_capacity(inbound.route_count());
        for route in inbound.routes() {
            let options = &route.config.protocol_options;
            let (key, filter) = compile(&route.topic)?;
            let asks = (
                contract_name(options)?.is_some(),
                option(options, STORED_KEY).is_some(),
            );
            links.push((key, filter, asks));
        }
        for (i, (key, _, asks)) in links.iter().enumerate() {
            for (other, _, other_asks) in &links[..i] {
                if asks != other_asks && key.intersects(other) {
                    return Err(config_error(format!(
                        "links from '{other}' and '{key}' can receive the same sample, so both \
                         or neither must use `with_version_in_encoding` and `with_stored_value`"
                    )));
                }
            }
        }
        let mut stored = Vec::new();
        for (key, _, (_, asks)) in &links {
            if *asks && !stored.contains(key) {
                stored.push(key.clone());
            }
        }
        Ok(Self {
            versioned: links
                .into_iter()
                .filter(|(_, _, (versioned, _))| *versioned)
                .map(|(_, filter, _)| filter)
                .collect(),
            stored,
        })
    }
}

/// Keeps stored values from replacing newer live ones: while the queries run,
/// it holds the keys that samples have arrived on.
#[derive(Clone)]
struct Startup(Arc<Mutex<Option<HashSet<String>>>>);

impl Startup {
    /// `querying`: whether there is a query to wait for.
    fn new(querying: bool) -> Self {
        Self(Arc::new(Mutex::new(querying.then(HashSet::new))))
    }

    fn live(&self, key: &str) {
        if let Some(seen) = &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            seen.insert(key.to_string());
        }
    }

    /// Runs `ingest` for the first stored sample of a key, unless a live one
    /// came before it. It holds the lock, so a live sample that arrives
    /// meanwhile is ingested after it.
    fn stored(&self, key: &str, ingest: impl FnOnce()) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seen
            .as_mut()
            .is_some_and(|seen| seen.insert(key.to_string()))
        {
            ingest();
        }
    }

    fn finish(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Takes samples, live or stored, to the records.
#[derive(Clone)]
struct Ingest {
    inbound: InboundDispatch,
    versioned: Arc<[Box<dyn TopicFilter>]>,
    warned_wildcard: Arc<AtomicBool>,
    warned_unversioned: Arc<AtomicBool>,
}

impl Ingest {
    /// The sample's key, unless it is a delete or on a wildcard key.
    fn key<'a>(&self, sample: &'a Sample) -> Option<&'a str> {
        let key = sample.key_expr().as_str();
        if sample.kind() == SampleKind::Delete {
            log_debug!("Zenoh: ignored a delete on '{}'", key);
            return None;
        }
        if key.contains('*') {
            if !self.warned_wildcard.swap(true, Ordering::Relaxed) {
                report(ZenohEvent::WildcardSampleDropped { key });
            }
            log_debug!("Zenoh: dropped a sample on wildcard key '{}'", key);
            return None;
        }
        Some(key)
    }

    fn sample(&self, key: &str, sample: &Sample) {
        let payload = sample.payload().to_bytes();
        let mut spans = [(0, 0); MAX_CAPTURES];
        if self.versioned.iter().any(|f| f.matches(key, &mut spans)) {
            if let Some(frame) = wire_version::frame(sample.encoding(), &payload) {
                return dispatch_guarded(&self.inbound, key, &frame);
            }
            if !self.warned_unversioned.swap(true, Ordering::Relaxed) {
                report(ZenohEvent::UnversionedSample {
                    key,
                    encoding: sample.encoding(),
                });
            }
            // Core rejects and counts it, or finds a header in the payload.
        }
        dispatch_guarded(&self.inbound, key, &payload);
    }
}

/// The longest key the Zenoh wire format carries: its length is a `u16`. A
/// longer key panics zenoh-transport while it holds its pipeline lock, which
/// aborts the process.
pub(crate) const KEY_MAX: usize = u16::MAX as usize;

pub(crate) fn config_error(message: String) -> DbError {
    DbError::runtime_error(format!("Failed to build Zenoh connector: {message}"))
}

/// The key of a route's link URL. Outbound keys hold no wildcards: a `put` on
/// `a/*` would reach every intersecting subscriber, and AimDB peers drop such
/// samples.
fn route_key(route: &RouteInfo) -> DbResult<KeyExpr<'static>> {
    let topic = &*route.default_topic;
    if topic.len() > KEY_MAX {
        return Err(config_error(format!(
            "outbound key of {} bytes is longer than {KEY_MAX}",
            topic.len()
        )));
    }
    let key = KeyExpr::try_from(topic.to_string())
        .map_err(|e| config_error(format!("'{topic}' is not a key expression: {e}")))?;
    if topic.contains('*') {
        return Err(config_error(format!(
            "outbound key '{topic}' must not hold a wildcard"
        )));
    }
    Ok(key)
}

/// Zenoh's defaults in client mode, or the caller's configuration, with
/// `endpoint` as the router to connect to.
pub(crate) fn session_config(
    endpoint: &str,
    config: Option<zenoh::Config>,
) -> DbResult<zenoh::Config> {
    let mut config = match config {
        Some(config) => config,
        None => {
            let mut config = zenoh::Config::default();
            config
                .insert_json5("mode", r#""client""#)
                .map_err(|e| config_error(format!("mode: {e}")))?;
            config
        }
    };
    if !endpoint.is_empty() {
        if endpoint.contains(['"', '\\']) {
            return Err(config_error(format!("invalid endpoint '{endpoint}'")));
        }
        config
            .insert_json5("connect/endpoints", &format!(r#"["{endpoint}"]"#))
            .map_err(|e| config_error(format!("endpoint '{endpoint}': {e}")))?;
    }
    Ok(config)
}

/// The filters to subscribe, each compiled to tell which earlier subscriber
/// also delivers a sample.
fn subscriptions(
    inbound: &InboundDispatch,
) -> DbResult<Vec<(KeyExpr<'static>, Box<dyn TopicFilter>)>> {
    inbound
        .subscriptions()
        .iter()
        .map(|filter| compile(filter))
        .collect()
}

/// A pattern's filter, as Zenoh's key expression and as our matcher.
fn compile(pattern: &str) -> DbResult<(KeyExpr<'static>, Box<dyn TopicFilter>)> {
    let compiled = TopicPattern::parse(pattern)
        .map_err(|e| e.to_string())
        .and_then(|pattern| ZenohGrammar.compile(&pattern))
        .map_err(|e| config_error(format!("filter '{pattern}': {e}")))?;
    let filter = compiled.filter();
    if filter.len() > KEY_MAX {
        return Err(config_error(format!(
            "filter of {} bytes is longer than {KEY_MAX}",
            filter.len()
        )));
    }
    let key = KeyExpr::try_from(filter.to_string())
        .map_err(|e| config_error(format!("filter '{filter}': {e}")))?;
    Ok((key, compiled))
}

/// Subscribe, then publish until every outbound route has closed. Zenoh
/// reconnects and re-declares on its own once the session is open.
///
/// Subscribers and publishers are remote-only: a `put` never reaches this
/// session's own subscribers. Otherwise a record linked to and from one key
/// would ingest its own publications in a loop, and an inbound link would see
/// the database's own writes.
impl ZenohParts {
    pub(crate) async fn serve(self, session: &Session) {
        let ZenohParts {
            inbound,
            filters,
            options,
            mut outbound,
            keys,
            contracts,
        } = self;
        let ingest = Ingest {
            inbound,
            versioned: options.versioned,
            warned_wildcard: Arc::new(AtomicBool::new(false)),
            warned_unversioned: Arc::new(AtomicBool::new(false)),
        };
        // Subscribed before querying, so nothing falls in between.
        let startup = Startup::new(!options.stored.is_empty());
        let _subscribers = subscribe(session, &ingest, &startup, filters).await;
        fetch_stored(session, &ingest, startup, options.stored).await;
        let mut publishers: Vec<Option<Publisher<'static>>> = Vec::with_capacity(keys.len());
        for key in keys {
            match session
                .declare_publisher(key)
                .allowed_destination(Locality::Remote)
                .await
            {
                Ok(publisher) => publishers.push(Some(publisher)),
                Err(_e) => {
                    report(ZenohEvent::PublisherDeclarationFailed { error: &_e });
                    publishers.push(None);
                }
            }
        }

        while let Some(msg) = outbound.next().await {
            let id = msg.route.id;
            let written = msg.topic != &*msg.route.default_topic;
            let (encoding, payload) = match &contracts[id] {
                None => (Encoding::default(), msg.payload.into_vec()),
                Some(name) => match wire_version::unframe(name, msg.payload.as_slice()) {
                    Ok((encoding, payload)) => (encoding, payload.to_vec()),
                    Err(_e) => {
                        report(ZenohEvent::VersionUnreadable {
                            route: &msg.route.default_topic,
                            reason: &_e,
                        });
                        outbound.reject(id);
                        continue;
                    }
                },
            };
            let result = match (&publishers[id], written) {
                (Some(publisher), false) => publisher.put(payload).encoding(encoding).await,
                _ => match written_key(msg.topic) {
                    Some(key) => {
                        session
                            .put(key, payload)
                            .encoding(encoding)
                            .allowed_destination(Locality::Remote)
                            .await
                    }
                    None => {
                        report(ZenohEvent::InvalidPublishKey { topic: msg.topic });
                        outbound.reject(id);
                        continue;
                    }
                },
            };
            if let Err(_e) = result {
                report(ZenohEvent::PublishFailed {
                    route: &outbound.routes()[id].default_topic,
                    error: &_e,
                });
                outbound.reject(id);
            }
        }

        report(ZenohEvent::OutboundClosed);
        // The subscribers keep delivering for the life of the database.
        core::future::pending::<()>().await;
    }
}

/// Open a session, retrying with a back-off while no router answers.
///
/// Each attempt runs on a task of its own: zenoh's `open` blocks its thread
/// until it connects or times out (up to `open_timeout`, 10 s by default),
/// which would stall every other future of the database.
pub(crate) async fn open(config: zenoh::Config) -> Session {
    let mut wait = OPEN_RETRY;
    let session = loop {
        let attempt = config.clone();
        let opened = tokio::spawn(async move { zenoh::open(attempt).await })
            .await
            .map_err(|e| e.to_string())
            .and_then(|opened| opened.map_err(|e| e.to_string()));
        match opened {
            Ok(session) => break session,
            Err(_e) => {
                report(ZenohEvent::SessionOpenFailed {
                    retry_after: wait,
                    reason: &_e,
                });
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(OPEN_RETRY_MAX);
            }
        }
    };
    report(ZenohEvent::SessionOpened {
        session: session.zid(),
    });
    session
}

/// A key written by a topic writer, if it is a valid key without wildcards
/// that the wire format can carry.
fn written_key(topic: &str) -> Option<&keyexpr> {
    if topic.len() > KEY_MAX || topic.contains('*') {
        return None;
    }
    keyexpr::new(topic).ok()
}

/// The zenoh runtime refuses Tokio's current-thread scheduler: every open
/// would panic. One worker thread is enough.
pub(crate) fn check_runtime() -> DbResult<()> {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread => {
            Err(config_error(String::from(
                "zenoh needs Tokio's multi-thread scheduler; one worker thread is enough \
                 (`#[tokio::main(flavor = \"multi_thread\", worker_threads = 1)]`)",
            )))
        }
        _ => Ok(()),
    }
}

/// Dispatches a sample, so that a panicking deserializer drops the sample
/// instead of unwinding out of zenoh's receive task, which would end every
/// subscription on the session for good.
pub(crate) fn dispatch_guarded(inbound: &InboundDispatch, topic: &str, payload: &[u8]) {
    let dispatched = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        inbound.dispatch(topic, payload)
    }));
    if dispatched.is_err() {
        report(ZenohEvent::IngestPanicked { topic });
    }
}

/// One subscriber per filter. A sample matching several filters reaches
/// each subscriber; only the first one dispatches it, so every route sees it
/// once. A sample on a wildcard key is dropped (`ZenohGrammar`), and so is a
/// delete: a record has no value to remove.
async fn subscribe(
    session: &Session,
    ingest: &Ingest,
    startup: &Startup,
    filters: Vec<(KeyExpr<'static>, Box<dyn TopicFilter>)>,
) -> Vec<zenoh::pubsub::Subscriber<()>> {
    // The filters of the subscribers declared so far: a later subscriber
    // defers to these only, so a failed declaration suppresses nothing.
    let mut earlier: Vec<Arc<dyn TopicFilter>> = Vec::with_capacity(filters.len());
    let mut subscribers = Vec::with_capacity(filters.len());
    for (key, compiled) in filters {
        let ingest = ingest.clone();
        let startup = startup.clone();
        let shadows: Arc<[Arc<dyn TopicFilter>]> = earlier.clone().into();
        let declared = session
            .declare_subscriber(key)
            .allowed_origin(Locality::Remote)
            .callback(move |sample| {
                let Some(key) = ingest.key(&sample) else {
                    return;
                };
                let mut spans = [(0, 0); MAX_CAPTURES];
                if shadows.iter().any(|f| f.matches(key, &mut spans)) {
                    return;
                }
                startup.live(key);
                ingest.sample(key, &sample);
            })
            .await;
        match declared {
            Ok(subscriber) => {
                subscribers.push(subscriber);
                earlier.push(Arc::from(compiled));
            }
            Err(_e) => report(ZenohEvent::SubscriberDeclarationFailed { error: &_e }),
        }
    }
    subscribers
}

/// Queries each key expression once, in the background: a storage that does
/// not answer must not hold up publishing.
async fn fetch_stored(
    session: &Session,
    ingest: &Ingest,
    startup: Startup,
    stored: Vec<KeyExpr<'static>>,
) {
    let mut queries = Vec::with_capacity(stored.len());
    for key in stored {
        match session
            .get(&key)
            .allowed_destination(Locality::Remote)
            .await
        {
            Ok(replies) => queries.push((key, replies)),
            Err(_e) => report(ZenohEvent::StoredValueQueryFailed {
                filter: &key,
                reason: &_e.to_string(),
            }),
        }
    }
    if queries.is_empty() {
        return startup.finish();
    }
    let ingest = ingest.clone();
    tokio::spawn(async move {
        for (filter, replies) in queries {
            while let Ok(reply) = replies.recv_async().await {
                match reply.result() {
                    Ok(sample) => {
                        if let Some(key) = ingest.key(sample) {
                            startup.stored(key, || ingest.sample(key, sample));
                        }
                    }
                    Err(_e) => report(ZenohEvent::StoredValueQueryFailed {
                        filter: &filter,
                        reason: &String::from_utf8_lossy(&_e.payload().to_bytes()),
                    }),
                }
            }
        }
        startup.finish();
    });
}

#[cfg(test)]
mod event_tests {
    use super::*;
    #[tokio::test]
    async fn ingest_panics_are_contained_and_typed() {
        let key_value_1 = aimdb_core::Name::<u32>::new("value");
        use aimdb_core::ConnectorBuilder;
        use aimdb_tokio_adapter::TokioRecordRegistrarExt;
        struct Noop;
        impl ConnectorBuilder for Noop {
            fn scheme(&self) -> &str {
                "zenoh"
            }
            fn build<'a>(&'a self, _: &'a AimDb) -> crate::connector::BuildFuture<'a> {
                Box::pin(async { Ok(Vec::new()) })
            }
        }
        let mut builder = aimdb_core::AimDbBuilder::new()
            .runtime(Arc::new(aimdb_tokio_adapter::TokioAdapter::new().unwrap()))
            .with_connector(Noop);
        builder.configure(key_value_1, |reg| {
            reg.buffer(aimdb_core::buffer::BufferCfg::SingleLatest);
            reg.link_from("zenoh://tele")
                .with_deserializer(|_, _| -> Result<u32, aimdb_core::IngestError> {
                    panic!("bad decoder")
                })
                .finish();
        });
        let (db, _runner) = builder.build().await.unwrap();
        let inbound = InboundDispatch::new(&db, "zenoh", &ZenohGrammar).unwrap();
        let seen = Arc::new(AtomicBool::new(false));
        let observer = {
            let seen = seen.clone();
            Arc::new(move |event: &ZenohEvent<'_>| {
                assert!(matches!(
                    event,
                    ZenohEvent::IngestPanicked { topic: "tele" }
                ));
                seen.store(true, Ordering::Relaxed);
            })
        };
        crate::events::capture::with(observer, || dispatch_guarded(&inbound, "tele", b"bad"));
        assert!(seen.load(Ordering::Relaxed));
    }
}
