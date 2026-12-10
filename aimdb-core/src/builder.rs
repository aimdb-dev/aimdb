//! Database builder with type-safe record registration
//!
//! Provides `AimDb` and `AimDbBuilder` for constructing databases with
//! type-safe, self-registering records using the producer-consumer pattern.

use core::any::TypeId;
use core::fmt::Debug;

use alloc::{
    boxed::Box,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use futures_util::future::{AbortHandle, Abortable};
use hashbrown::HashMap;

use crate::extensions::Extensions;
use crate::graph::DependencyGraph;

/// Shorthand for a heap-pinned, `Send`, `'static` future — the unit of work
/// the `AimDbRunner` drives. Canonical definition lives in `crate::executor`.
pub type BoxFuture = crate::executor::BoxFuture;

/// `on_start` task stored in `AimDbBuilder::start_fns`, invoked at `build()`.
type StartFnType = Box<dyn FnOnce(crate::RuntimeContext) -> BoxFuture + Send>;

/// Per-record future collector stored in `AimDbBuilder::spawn_fns`.
///
/// At `build()` time each is invoked in topological order; the returned
/// `Vec<BoxFuture>` is appended to the runner's accumulator.
type SpawnFnType = Box<dyn FnOnce(&Arc<AimDb>, RecordId) -> DbResult<Vec<BoxFuture>> + Send>;
use crate::record_id::{RecordId, RecordKey, StringKey};
use crate::typed_api::RecordRegistrar;
use crate::typed_record::{AnyRecord, RecordFutureCollector, TypedRecord};
use crate::{DbError, DbResult};

/// One registered record: its key, concrete type, and type-erased storage.
struct RecordEntry {
    key: StringKey,
    type_id: TypeId,
    record: Box<dyn AnyRecord>,
    key_table: Option<Arc<crate::inbound_key::KeyTable>>,
}

/// Internal database state
///
/// The registry is immutable after `build()` and holds tens of records, so
/// it needs exactly two structures: the entries in registration order
/// (indexed by `RecordId`) and a key → id map for name resolution. The hot
/// path (produce/consume) uses pre-resolved handles and never touches the
/// registry; everything else here is control-plane/introspection.
pub struct AimDbInner {
    /// Record entries, indexed by `RecordId`. Order matches registration
    /// order. Immutable after build().
    ///
    /// Per-client authorization is based on index of RecordEntry in `storage`
    /// Never reorder, remove, or `swap_remove` entries as these could break current logic.
    storages: Vec<RecordEntry>,

    /// Name → RecordId lookup (control plane)
    ///
    /// Used by remote access, CLI, MCP for name resolution.
    by_key: HashMap<StringKey, RecordId>,

    /// Dependency graph (immutable after build)
    ///
    /// Contains all record nodes, edges, and topological order.
    /// Used for introspection, spawn ordering, and graph queries.
    dependency_graph: crate::graph::DependencyGraph,

    /// Generic extension storage (frozen after build)
    ///
    /// External crates (e.g. `aimdb-persistence`) store typed state here
    /// during builder configuration and retrieve it at query time via
    /// `AimDb::extensions()`.
    pub(crate) extensions: Extensions,

    /// Build info, instance name and UID, checked at build().
    identity: crate::identity::Identity,

    /// The instance clock every write is stamped from, created in build().
    clock: Arc<dyn crate::clock::InstanceClock>,
}

impl AimDbInner {
    /// Resolve RecordKey to RecordId (control plane - O(1) average)
    #[inline]
    pub fn resolve<K: RecordKey>(&self, key: &K) -> Option<RecordId> {
        self.by_key.get(key.as_str()).copied()
    }

    /// Resolve string to RecordId (convenience for remote access)
    ///
    /// O(1) average thanks to `Borrow<str>` implementation on `RecordKey`.
    #[inline]
    pub fn resolve_str(&self, name: &str) -> Option<RecordId> {
        self.by_key.get(name).copied()
    }

    /// Get storage by RecordId (hot path - O(1))
    #[inline]
    pub fn storage(&self, id: RecordId) -> Option<&dyn AnyRecord> {
        self.storages.get(id.index()).map(|e| e.record.as_ref())
    }

    /// Get the StringKey for a given RecordId
    #[inline]
    pub fn key_for(&self, id: RecordId) -> Option<&StringKey> {
        self.storages.get(id.index()).map(|e| &e.key)
    }

    /// Get all RecordIds for a type (introspection)
    ///
    /// Linear scan — the registry is immutable after `build()`, holds tens of
    /// records, and this is called from introspection paths only.
    pub fn records_of_type<T: 'static>(&self) -> Vec<RecordId> {
        let wanted = TypeId::of::<T>();
        self.storages
            .iter()
            .enumerate()
            .filter(|(_, e)| e.type_id == wanted)
            .map(|(i, _)| RecordId::new(i as u32))
            .collect()
    }

    /// Get the number of registered records
    #[inline]
    pub fn record_count(&self) -> usize {
        self.storages.len()
    }

    /// Get the dependency graph (immutable reference)
    ///
    /// The graph is constructed once during `build()` and never changes.
    /// Contains all record nodes, edges, and topological ordering.
    #[inline]
    pub fn dependency_graph(&self) -> &crate::graph::DependencyGraph {
        &self.dependency_graph
    }

    /// Inspects a record using its declared payload type.
    pub fn get_typed_record_by_key<N: crate::TypedName>(
        &self,
        key: N,
    ) -> DbResult<&TypedRecord<N::Contract>> {
        self.get_typed_record_by_key_raw::<N::Contract>(key.name())
    }

    /// Helper to get a typed record by RecordKey
    ///
    /// This encapsulates the common pattern of:
    /// 1. Resolving key to RecordId
    /// 2. Validating TypeId matches
    /// 3. Downcasting to the typed record
    pub(crate) fn get_typed_record_by_key_raw<T>(
        &self,
        key: impl AsRef<str>,
    ) -> DbResult<&TypedRecord<T>>
    where
        T: Send + 'static + Debug + Clone,
    {
        let key_str = key.as_ref();

        // Resolve key to RecordId
        let id = self
            .resolve_str(key_str)
            .ok_or_else(|| DbError::record_key_not_found(key_str))?;

        self.get_typed_record_by_id::<T>(id)
    }

    /// Helper to get a typed record by RecordId with type validation
    pub(crate) fn get_typed_record_by_id<T>(&self, id: RecordId) -> DbResult<&TypedRecord<T>>
    where
        T: Send + 'static + Debug + Clone,
    {
        use crate::typed_record::AnyRecordExt;

        let entry = self
            .storages
            .get(id.index())
            .ok_or(DbError::InvalidRecordId { id: id.raw() })?;

        // The downcast is the type check; keep the descriptive error on failure.
        entry
            .record
            .as_typed::<T>()
            .ok_or_else(|| DbError::TypeMismatch {
                record_id: id.raw(),
                expected_type: core::any::type_name::<T>().to_string(),
            })
    }

    /// Collects metadata for all registered records
    ///
    /// Returns a vector of `RecordMetadata` for remote introspection.
    /// Available only when the `remote` feature is enabled.
    #[cfg(feature = "remote")]
    pub fn list_records(&self) -> Vec<crate::remote::RecordMetadata> {
        self.storages
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let id = RecordId::new(i as u32);
                let mut metadata = e.record.collect_metadata(e.type_id, e.key, id);
                // build() snapshots the graph in RecordId order before moving the
                // source, transform and tap callbacks into the runner.
                let node = &self.dependency_graph.nodes[id.index()];
                debug_assert_eq!(node.key, e.key.as_str());
                metadata.producer_count =
                    usize::from(matches!(node.origin, crate::graph::RecordOrigin::Source));
                metadata.consumer_count = node.tap_count;
                metadata.origin = node.origin.clone();
                metadata.inbound_keys = e.key_table.as_ref().map(|table| {
                    let captures = e.record.inbound_connectors().iter();
                    crate::remote::InboundKeysInfo {
                        captures: captures
                            .filter_map(|l| l.key.as_ref().map(|(capture, _)| capture.clone()))
                            .collect(),
                        capacity: table.capacity(),
                        assigned: table.assigned(),
                        dropped: table.dropped(),
                    }
                });
                metadata
            })
            .collect()
    }

    /// Try to get record's latest value as JSON by record key
    ///
    /// O(1) lookup using the key-based index.
    ///
    /// # Arguments
    /// * `record_key` - The record key (e.g., "sensors.temperature")
    ///
    /// # Returns
    /// `Some` with the current record value and its write metadata, or `None`
    #[cfg(feature = "remote")]
    pub fn try_latest_as_json(
        &self,
        record_key: &str,
    ) -> Option<crate::Stamped<serde_json::Value>> {
        let id = self.resolve_str(record_key)?;
        self.storages
            .get(id.index())?
            .record
            .json_access()?
            .latest_json()
    }

    /// Try to get a record's latest value as owned JSON bytes.
    ///
    /// This is the byte-oriented sibling of
    /// [`try_latest_as_json`](Self::try_latest_as_json). The built-in Serde
    /// codec serializes the typed record directly; compatibility codecs may
    /// inherit a `Value`-based fallback.
    #[cfg(feature = "remote")]
    pub fn try_latest_as_json_bytes(&self, record_key: &str) -> Option<crate::Stamped<Vec<u8>>> {
        let id = self.resolve_str(record_key)?;
        self.storages
            .get(id.index())?
            .record
            .json_access()?
            .latest_json_bytes()
    }

    /// Sets a record value from JSON (remote access API)
    ///
    /// Deserializes the JSON value and writes it to the record's buffer.
    ///
    /// **SAFETY:** Enforces the "No Producer Override" rule:
    /// - Only works for records with `producer_count == 0`
    /// - Returns error if the record has active producers
    ///
    /// # Arguments
    /// * `record_key` - The record key (e.g., "config.app")
    /// * `json_value` - JSON representation of the value
    ///
    /// # Returns
    /// - `Ok(())` - Successfully set the value
    /// - `Err(DbError)` - If record not found, has producers, or deserialization fails
    #[cfg(feature = "remote")]
    pub fn set_record_from_json(
        &self,
        record_key: &str,
        json_value: serde_json::Value,
    ) -> DbResult<()> {
        let id = self
            .resolve_str(record_key)
            .ok_or_else(|| DbError::record_key_not_found(record_key.to_string()))?;

        self.storages[id.index()]
            .record
            .json_access()
            .ok_or_else(|| {
                DbError::runtime_error(alloc::format!(
                    "Record '{record_key}' does not support JSON remote access"
                ))
            })?
            .set_from_json(json_value)
    }
}

/// Database builder for producer-consumer pattern
///
/// Provides a fluent API for constructing databases with type-safe record registration.
/// Set the runtime via `.runtime()`; a missing runtime is reported by `build()`
/// like any other configuration mistake.
pub struct AimDbBuilder {
    /// Registered records with their keys (order matters for RecordId assignment)
    records: Vec<(StringKey, TypeId, Box<dyn AnyRecord>)>,

    /// Key → index into `records`, so repeated `configure()` calls resolve a
    /// key without scanning the vec.
    record_index: HashMap<StringKey, usize>,

    /// Runtime capabilities, held as a value
    runtime: Option<Arc<dyn crate::executor::RuntimeOps>>,

    /// Connector builders that will be invoked during build()
    connector_builders: Vec<Box<dyn crate::connector::ConnectorBuilder>>,

    /// Identifies this builder in the
    /// [`ConnectorHandle`](crate::connector::ConnectorHandle)s it returns.
    builder_id: u32,

    /// Per-record future collectors with their keys.
    spawn_fns: Vec<(StringKey, SpawnFnType)>,

    /// Startup tasks registered via on_start() — spawned after build() completes.
    start_fns: Vec<StartFnType>,

    /// Generic extension storage for external crates (e.g., persistence, metrics).
    /// Moved into AimDbInner during build() so it can be read on the live AimDb handle.
    extensions: Extensions,

    /// Builder-level configuration mistakes (e.g. declaring a key twice),
    /// recorded instead of panicking and reported — together
    /// with the per-record errors — by `build()` via
    /// [`DbError::InvalidConfiguration`].
    config_errors: Vec<crate::error::ConfigError>,

    /// Build info, instance name and UID; checked by `build()`.
    identity: crate::identity::IdentityConfig,

    /// Permutes the record task start order; see [`Self::start_order_seed`].
    #[cfg(feature = "start-order-seed")]
    start_order_seed: Option<u64>,
}

impl AimDbBuilder {
    /// Creates a new database builder without a runtime
    ///
    /// Call `.runtime()` to set the runtime adapter.
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            record_index: HashMap::new(),
            runtime: None,
            connector_builders: Vec::new(),
            builder_id: crate::connector::next_builder_id(),
            spawn_fns: Vec::new(),
            start_fns: Vec::new(),
            extensions: Extensions::new(),
            config_errors: Vec::new(),
            identity: Default::default(),
            #[cfg(feature = "start-order-seed")]
            start_order_seed: None,
        }
    }

    /// This binary's build-info section, from
    /// [`aimdb_build_info::section!`]. Served by the AimX method
    /// `instance.info`; `build()` fails if AimX could not serve it (see
    /// [`Identity::build_info`](crate::identity::Identity::build_info)).
    pub fn build_info(mut self, section: &'static [u8]) -> Self {
        self.identity.build_info = Some(section);
        self
    }

    /// The instance's name, given at startup: at most
    /// [`NAME_MAX`](crate::identity::NAME_MAX) bytes. Sent in the AimX welcome
    /// and by `instance.info`.
    pub fn instance_name(mut self, name: impl Into<String>) -> Self {
        self.identity.name = Some(name.into());
        self
    }

    /// The instance's unique ID, e.g. the chip's: at most
    /// [`UID_MAX`](crate::identity::UID_MAX) bytes. Reported by
    /// `instance.info` as lowercase hex, in the given byte order.
    pub fn instance_uid(mut self, uid: &[u8]) -> Self {
        self.identity.uid = Some(uid.to_vec());
        self
    }

    /// Permutes the order in which record tasks start, reproducibly per seed.
    ///
    /// Records that are ready at the same time start in an order drawn from
    /// `seed`; every record still starts after its inputs. Without a seed they
    /// start in registration order. Run a test under several seeds to find
    /// results that depend on start order, and replay a failing one by its
    /// seed. `graph.topo_order` reports the order used.
    ///
    /// For tests and simulation only, so it sits behind the
    /// `start-order-seed` feature.
    #[cfg(feature = "start-order-seed")]
    pub fn start_order_seed(mut self, seed: u64) -> Self {
        self.start_order_seed = Some(seed);
        self
    }

    /// Sets the runtime adapter.
    ///
    /// Accepts any adapter implementing the dyn-safe
    /// [`RuntimeOps`](crate::executor::RuntimeOps) capability surface
    /// (`TokioAdapter`, `EmbassyAdapter`, `WasmAdapter`); the builder stores it
    /// as a value — no runtime type parameter.
    pub fn runtime(mut self, rt: Arc<impl crate::executor::RuntimeOps + 'static>) -> Self {
        self.runtime = Some(rt);
        self
    }
    /// Returns a shared reference to the extension storage.
    ///
    /// External crates use this to retrieve state stored via `extensions_mut()`.
    pub fn extensions(&self) -> &Extensions {
        &self.extensions
    }

    /// Returns a mutable reference to the extension storage.
    ///
    /// Use this inside `AimDbBuilderPersistExt` (or similar) to store typed state
    /// that `.persist()` and `AimDbQueryExt` will later retrieve.
    pub fn extensions_mut(&mut self) -> &mut Extensions {
        &mut self.extensions
    }

    /// Registers a task to be spawned after `build()` completes.
    ///
    /// The closure receives the [`RuntimeContext`](crate::RuntimeContext) and
    /// must return a future that runs for as long as needed (e.g. an infinite
    /// cleanup loop). Tasks are spawned in registration order, after all
    /// record tasks and connectors have been started.
    pub fn on_start<F, Fut>(&mut self, f: F) -> &mut Self
    where
        F: FnOnce(crate::RuntimeContext) -> Fut + Send + 'static,
        Fut: core::future::Future<Output = ()> + Send + 'static,
    {
        self.start_fns.push(Box::new(move |ctx| Box::pin(f(ctx))));
        self
    }

    /// Registers a connector builder, invoked during [`build`](Self::build).
    ///
    /// This single entry point registers **two kinds** of connector — both
    /// implement [`ConnectorBuilder`](crate::connector::ConnectorBuilder) and are
    /// driven the same way:
    ///
    /// 1. **Data-plane links** (MQTT / KNX / WebSocket): a record opts in with
    ///    `link_to("<scheme>://<topic>")` / `link_from(...)`, and the connector
    ///    mirrors that record to/from the external topic. The connector's
    ///    [`scheme`](crate::connector::ConnectorBuilder::scheme) is what those
    ///    links match against.
    /// 2. **Remote-access session connectors** (UDS / serial / TCP): these expose
    ///    AimDB itself over a transport so peers can introspect/subscribe/write.
    ///    - The **client** half (e.g. `UdsClient`) dials a peer and *does* use
    ///      `link_to`/`link_from` under its scheme — just like (1), the scheme is
    ///      `"uds"` by default instead of `"mqtt"`.
    ///    - The **server** half (e.g. `UdsServer`) *accepts* connections and takes
    ///      **no links** — registering it is how a server stands up remote access
    ///      (this replaces the old `with_remote_access(config)`).
    ///
    /// To keep a handle to the connector, register it with
    /// [`connect`](Self::connect) instead.
    ///
    /// # Examples
    ///
    /// Illustrative (not compiled: the connector types live in downstream
    /// crates `aimdb-core` cannot depend on):
    ///
    /// ```rust,ignore
    /// // (1) data-plane link to an MQTT topic
    /// let mut b = AimDbBuilder::new().runtime(rt)
    ///     .with_connector(MqttConnector::new("mqtt://broker.local:1883"));
    /// let record_1 = aimdb_core::Name::<Temperature>::new("commands.temp");
    /// b.configure(record_1, |r| {
    ///     r.link_from("mqtt://commands/temp").with_deserializer(parse).finish();
    /// });
    /// b.build().await?;
    ///
    /// // (2a) remote-access SERVER — no links, just expose this db over UDS
    /// AimDbBuilder::new().runtime(rt)
    ///     .with_connector(UdsServer::from_config(remote_config))
    ///     .build().await?;
    ///
    /// // (2b) remote-access CLIENT — mirror a record to a peer over UDS
    /// let mut b = AimDbBuilder::new().runtime(rt)
    ///     .with_connector(UdsClient::new("/run/aimdb.sock"));
    /// let record_2 = aimdb_core::Name::<Temp>::new("temp");
    /// b.configure(record_2, |r| { r.with_remote_access().link_to("uds://temp"); });
    /// b.build().await?;
    /// ```
    pub fn with_connector(
        mut self,
        builder: impl crate::connector::ConnectorBuilder + 'static,
    ) -> Self {
        self.connector_builders.push(Box::new(builder));
        self
    }

    /// Registers a connector, exactly like [`with_connector`](Self::with_connector),
    /// and returns a [`ConnectorHandle`](crate::connector::ConnectorHandle) for it.
    ///
    /// Takes `&mut self`, so it follows the by-value setup chain, like
    /// [`configure`](Self::configure):
    ///
    /// ```rust,ignore
    /// let mut b = AimDbBuilder::new().runtime(rt);
    /// let mqtt = b.connect(MqttConnector::new("mqtt://broker.local:1883"));
    /// // A contract record is declared with `Key<T>`, which carries its schema.
    /// let record_3 = aimdb_data_contracts::Key::<Temperature>::new("temp.indoor");
    /// b.configure(record_3, |r| {
    ///     // A contract (`Linkable`) brings its own wire format:
    ///     r.output(aimdb_data_contracts::publish(mqtt, "sensors/temp/indoor"));
    ///     // Any other type, with a serializer of its own:
    ///     r.output(OutboundLink::on(mqtt, "sensors/temp/raw").with_serializer(ser));
    /// });
    /// ```
    pub fn connect(
        &mut self,
        builder: impl crate::connector::ConnectorBuilder + 'static,
    ) -> crate::connector::ConnectorHandle {
        let index = self.connector_builders.len();
        self.connector_builders.push(Box::new(builder));
        // Nobody registers more than u16::MAX connectors; saturating leaves an
        // index that matches no connector rather than wrapping onto one.
        crate::connector::ConnectorHandle {
            builder: self.builder_id,
            index: u16::try_from(index).unwrap_or(u16::MAX),
        }
    }

    // NOTE: a remote-access **server** is registered like any other connector —
    // there is no dedicated builder method:
    //
    //     .with_connector(aimdb_uds_connector::UdsServer::from_config(config))
    //
    // This rides the `with_connector` spine (see its docs) and lets the transport
    // be swapped (UDS / serial / TCP) without touching the builder. The per-record
    // `TypedRecord::with_remote_access()` is unrelated.

    /// Configures a record type manually with a unique key
    ///
    /// The key uniquely identifies this record instance. Multiple records of the same
    /// type can exist with different keys (e.g., "sensor.temperature.room1" and
    /// "sensor.temperature.room2").
    ///
    /// # Arguments
    /// * `key` - A static typed declaration (`Key<T>`, `Name<T>` or typed enum).
    ///   Runtime names must be interned before registration; borrowed names are for lookup.
    /// * `f` - Configuration closure
    ///
    /// Configures the record named by a typed key (063). The payload type is
    /// the key's contract, and the record's schema is set from it.
    ///
    /// Each key is declared once. A second `configure` with the same key
    /// skips its closure and fails `build()`, whatever it configures: one
    /// declaration owns the record's type, schema, buffer and writers.
    /// Other code reaches the record through handles after `build()`.
    pub fn configure<K: crate::record_id::TypedKey>(
        &mut self,
        key: K,
        f: impl FnOnce(&mut RecordRegistrar<'_, K::Contract, K::Schema>),
    ) -> &mut Self {
        type Payload<K> = <K as crate::TypedName>::Contract;
        // Convert any RecordKey to StringKey for internal storage
        let record_key: StringKey = StringKey::new(key.as_str());

        if self.record_index.contains_key(&record_key) {
            self.config_errors.push(crate::error::ConfigError::new(
                record_key.as_str(),
                None,
                "key already declared; declare each record once",
            ));
            return self;
        }

        // Configure the record before storing it: the list holds it as
        // `Box<dyn AnyRecord>`, which would need a downcast to configure.
        let mut rec = TypedRecord::<Payload<K>>::new();
        let mut reg = RecordRegistrar {
            rec: &mut rec,
            connector_builders: &self.connector_builders,
            builder_id: self.builder_id,
            record_key: record_key.as_str().to_string(),
            key_link_address: key.link_address().map(ToString::to_string),
            extensions: &self.extensions,
            last_stage: None,
            _schema: core::marker::PhantomData,
        };
        if let Some((name, version)) = K::SCHEMA {
            reg.rec.set_schema(name, version);
        }
        f(&mut reg);

        self.record_index.insert(record_key, self.records.len());
        self.records
            .push((record_key, TypeId::of::<Payload<K>>(), Box::new(rec)));

        let spawn_fn: SpawnFnType = Box::new(move |db: &Arc<AimDb>, id: RecordId| {
            let typed_record = db.inner().get_typed_record_by_id::<Payload<K>>(id)?;
            // Resolve the record's key for key-based Producer/Consumer construction.
            let key = db
                .inner()
                .key_for(id)
                .map(|k| k.as_str().to_string())
                .unwrap_or_else(|| alloc::format!("__record_{}", id.index()));
            RecordFutureCollector::<Payload<K>>::collect_all_futures(typed_record, db, key.as_str())
        });

        self.spawn_fns.push((record_key, spawn_fn));

        self
    }

    /// Builds the database and drives every collected future to completion.
    ///
    /// Convenience wrapper for the common case: call `build()`, then immediately
    /// `runner.run().await`. The database handle is dropped on exit.
    ///
    /// For programmatic access to the handle (manual subscriptions, holding the
    /// `AimDb` for other uses), prefer `build()` directly.
    ///
    /// # Returns
    /// `DbResult<()>` — Ok once the database starts; the call then blocks until
    /// every future the runner is driving has completed (typically forever).
    pub async fn run(self) -> DbResult<()> {
        log_info!("Building database and spawning background tasks...");

        let (_db, runner) = self.build().await?;

        log_info!("Database running, runner driving collected futures.");

        runner.run().await;

        Ok(())
    }

    /// Builds the database and returns a `(handle, runner)` pair.
    ///
    /// `build()` collects every future the database needs to drive (producer
    /// services, consumer taps, transforms with fan-in forwarders, connectors,
    /// remote-access supervisor, `on_start` tasks) into the [`AimDbRunner`]
    /// returned alongside the clone-able [`AimDb`] handle. **No background
    /// work runs until `runner.run().await` is awaited.**
    ///
    /// Use this when you need programmatic access to the handle for manual
    /// subscriptions or production. For typical services, use `.run().await`
    /// which calls `build()` and `runner.run()` for you.
    ///
    /// **Connector Setup:** Connectors are constructed during `build()` from
    /// the `ConnectorBuilder`s previously registered via `.with_connector()`.
    /// Their driving futures are appended to the runner.
    ///
    /// # Returns
    /// `DbResult<(AimDb, AimDbRunner)>` — the handle (cloneable) and the
    /// non-`Clone` runner that owns the collected futures.
    ///
    /// # Errors
    ///
    /// `build()` is the single surface for configuration mistakes: everything
    /// recorded during configuration (conflicting `.source()`/`.transform()`/
    /// `.link_from()`, missing serializers, unregistered schemes, …) plus the
    /// build-time checks here (record validation, linked records without a
    /// buffer, duplicate keys, transform inputs that are unregistered or hold
    /// another type, dependency-graph cycles) is collected and
    /// returned as one [`DbError::InvalidConfiguration`] carrying **all**
    /// findings — one run surfaces every mistake.
    pub async fn build(mut self) -> DbResult<(AimDb, AimDbRunner)> {
        use crate::error::ConfigError;

        // ── Validation pass: collect every configuration mistake before any
        // effectful phase runs. Nothing returns early here.
        let mut errors = core::mem::take(&mut self.config_errors);
        let (identity, identity_errors) = core::mem::take(&mut self.identity).freeze();
        errors.extend(
            identity_errors
                .into_iter()
                .map(|message| ConfigError::new("", None, message)),
        );

        // Remote write access counts as a writer of a `.single_writer()`
        // record; connectors that grant it name the records here.
        let remote_writable: Vec<String> = self
            .connector_builders
            .iter()
            .flat_map(|b| b.writable_keys())
            .collect();

        for (key, _, record) in self.records.iter_mut() {
            if remote_writable.iter().any(|k| k == key.as_str()) {
                record.mark_remote_writer();
            }

            // Mistakes recorded during configuration — fill in the record key
            // the setters didn't have.
            for mut e in record.drain_config_errors() {
                if e.record_key.is_empty() {
                    e.record_key = key.as_str().to_string();
                }
                errors.push(e);
            }

            // Writer exclusivity: sources, transforms and inbound links all
            // write into the record's buffer and would race as
            // last-writer-wins — at most one origin kind per record. Validated
            // once here (the setters only catch same-stage duplicates). The
            // message names kinds, not methods: `.input(..)` reaches the same
            // origins as `.source()` and `.link_from()`.
            let mut writers: Vec<&str> = Vec::new();
            if record.has_producer() {
                writers.push("source");
            }
            if record.has_transform() {
                writers.push("transform");
            }
            if !record.inbound_connectors().is_empty() {
                writers.push("inbound link");
            }
            // A `.single_writer()` record counts remote write access too.
            let single_writer = record.is_single_writer();
            if single_writer && remote_writable.iter().any(|k| k == key.as_str()) {
                writers.push("remote write access");
            }
            if writers.len() > 1 {
                let url = record
                    .inbound_connectors()
                    .first()
                    .map(|l| l.url.to_string());
                errors.push(ConfigError::new(
                    key.as_str(),
                    url,
                    if single_writer {
                        alloc::format!(
                            "conflicting writers: single-writer record has {}; \
                             it takes exactly one",
                            writers.join(" + ")
                        )
                    } else {
                        alloc::format!(
                            "conflicting writers: record has {}; these are mutually \
                             exclusive (all write the same buffer)",
                            writers.join(" + ")
                        )
                    },
                ));
            }

            // Connector links subscribe to / produce into the record's buffer;
            // a linked record without one only surfaced at spawn time before.
            let has_links =
                !record.outbound_connectors().is_empty() || !record.inbound_connectors().is_empty();
            if has_links && !record.has_buffer() {
                let url = record
                    .outbound_connectors()
                    .first()
                    .map(|l| l.url.to_string())
                    .or_else(|| {
                        record
                            .inbound_connectors()
                            .first()
                            .map(|l| l.url.to_string())
                    });
                errors.push(ConfigError::new(
                    key.as_str(),
                    url,
                    "linked record requires a buffer (call .buffer(...))",
                ));
            }
        }

        // Ensure runtime is set — a missing runtime is a configuration
        // mistake, collected like every other so it never hides the rest of
        // the findings. The runtime is bound at the final check.
        if self.runtime.is_none() {
            errors.push(ConfigError::new(
                "",
                None,
                "runtime not set (use .runtime())",
            ));
        }

        // Build the registry
        let record_count = self.records.len();
        let mut storages: Vec<RecordEntry> = Vec::with_capacity(record_count);
        let mut by_key: HashMap<StringKey, RecordId> = HashMap::with_capacity(record_count);

        for (key, type_id, record) in self.records.into_iter() {
            // Duplicate keys (should not happen if configure() is used
            // correctly): collect and skip so every mistake is reported.
            if by_key.contains_key(&key) {
                errors.push(ConfigError::new(key.as_str(), None, "duplicate record key"));
                continue;
            }

            let id = RecordId::new(storages.len() as u32);
            // `finish()` checked that keyed links of a record agree on it.
            let key_capacity = record
                .inbound_connectors()
                .iter()
                .find_map(|l| l.key.as_ref().map(|(_, capacity)| *capacity));
            storages.push(RecordEntry {
                key,
                type_id,
                record,
                key_table: key_capacity.map(|c| Arc::new(crate::inbound_key::KeyTable::new(c))),
            });
            by_key.insert(key, id);
        }

        // Every transform input must hold the type the transform reads it as;
        // otherwise its consumer fails to resolve at runtime and the transform
        // silently never runs. Unregistered inputs are left to the graph.
        for entry in &storages {
            for (input_key, type_id, type_name) in entry.record.transform_input_types() {
                let Some(input) = by_key
                    .get(input_key.as_str())
                    .and_then(|id| storages.get(id.index()))
                else {
                    continue;
                };
                if input.type_id != type_id {
                    errors.push(ConfigError::new(
                        entry.key.as_str(),
                        None,
                        alloc::format!(
                            "transform reads input '{input_key}' as {type_name}, \
                             but that record holds {}",
                            input.record.type_name()
                        ),
                    ));
                }
            }
        }

        // A record read with `.shared()` is state with one known writer: it
        // has one current value (`SingleLatest`), and `.single_writer()`
        // names who writes it. A ring or mailbox has no current value, and a
        // record anyone may write would be an untracked dependency.
        let single_latest = crate::buffer::BufferCfg::SingleLatest.name();
        for entry in &storages {
            for (shared_key, type_id, type_name) in entry
                .record
                .transform_shared()
                .into_iter()
                .chain(entry.record.source_shared())
                .chain(
                    entry
                        .record
                        .tap_shared()
                        .into_iter()
                        .flat_map(|(_, reads)| reads),
                )
            {
                let Some(shared) = by_key
                    .get(shared_key.as_str())
                    .and_then(|id| storages.get(id.index()))
                else {
                    errors.push(ConfigError::new(
                        entry.key.as_str(),
                        None,
                        alloc::format!(
                            "reads '{shared_key}' with .shared(), but no such record is configured"
                        ),
                    ));
                    continue;
                };
                let mut wrong = Vec::new();
                if shared.type_id != type_id {
                    wrong.push(alloc::format!(
                        "it holds {}, not {type_name}",
                        shared.record.type_name()
                    ));
                }
                // `.buffer_cfg()` records metadata only: `buffer_info()` then
                // names a buffer that does not exist, and the handle could not
                // bind.
                let (buffer, _) = shared.record.buffer_info();
                if !shared.record.has_buffer() {
                    wrong.push("it has no buffer".to_string());
                } else if buffer != single_latest {
                    wrong.push(alloc::format!("its buffer is {buffer}, not single_latest"));
                }
                if !shared.record.is_single_writer() {
                    wrong.push("it is not .single_writer()".to_string());
                }
                if !wrong.is_empty() {
                    errors.push(ConfigError::new(
                        entry.key.as_str(),
                        None,
                        alloc::format!(
                            "reads '{shared_key}' with .shared(), but {}",
                            wrong.join(" and ")
                        ),
                    ));
                }
            }
        }

        // Build dependency graph nodes straight from the records.
        let graph_nodes: Vec<crate::graph::GraphNode> = storages
            .iter()
            .map(|e| {
                let record = &e.record;
                let (buffer_type, buffer_capacity) = record.buffer_info();
                let outbound_links: Vec<String> = record
                    .outbound_connectors()
                    .iter()
                    .map(|link| link.url.to_string())
                    .collect();

                crate::graph::GraphNode {
                    key: e.key.as_str().to_string(),
                    origin: record.record_origin(),
                    buffer_type,
                    buffer_capacity,
                    tap_count: record.consumer_count(),
                    has_outbound_link: !outbound_links.is_empty(),
                    outbound_links,
                    schema: record.schema().cloned(),
                    tap_shared: record
                        .tap_shared()
                        .into_iter()
                        .map(|(i, ds)| (i, ds.into_iter().map(|(k, _, _)| k).collect()))
                        .collect(),
                    shared: record
                        .transform_shared()
                        .into_iter()
                        .chain(record.source_shared())
                        .map(|(key, _, _)| key)
                        .collect(),
                }
            })
            .collect();

        // Build and validate the dependency graph; fold its findings (cycles,
        // unregistered transform inputs) into the collected errors.
        #[cfg(feature = "start-order-seed")]
        let seed = self.start_order_seed;
        #[cfg(not(feature = "start-order-seed"))]
        let seed = None;
        let dependency_graph = match DependencyGraph::build_and_validate_seeded(graph_nodes, seed) {
            Ok(graph) => graph,
            Err(e) => {
                errors.push(ConfigError::new("", None, alloc::format!("{e}")));
                return Err(DbError::InvalidConfiguration { errors });
            }
        };

        // Read skew (design 064 §2.5): a stage reading two records derived
        // from a common record can see them from different writes of it.
        // With a `.shared()` read that is an error; a join over trigger
        // inputs alone predates the check and is logged as a warning.
        for risk in dependency_graph.read_skew_risks() {
            if risk.via_shared {
                errors.push(ConfigError::new(
                    risk.stage.as_str(),
                    None,
                    alloc::format!("{risk}"),
                ));
            } else {
                // Formatted first: `defmt` takes `&str`, not `Display`.
                let message = alloc::format!("{risk}");
                log_warn!("⚠️ record '{}': {}", risk.stage.as_str(), message.as_str());
            }
        }

        // All validation done — report every collected mistake at once. The
        // runtime binding lives here so a missing one is reported alongside
        // every other finding instead of short-circuiting them.
        let runtime = match (self.runtime.take(), errors.is_empty()) {
            (Some(rt), true) => rt,
            _ => return Err(DbError::InvalidConfiguration { errors }),
        };

        // The instance clock: created once and bound to every record before
        // any task runs, so there is no unstamped write (design 058 §3.3).
        // Every `RuntimeContext` the instance hands out reads it too.
        let clock = runtime.new_clock();
        for entry in &mut storages {
            entry.record.bind_clock(clock.clone());
        }

        log_debug!(
            "Dependency graph built successfully ({} nodes, {} edges, topo order: {:?})",
            dependency_graph.nodes.len(),
            dependency_graph.edges.len(),
            dependency_graph.topo_order
        );

        let inner = Arc::new(AimDbInner {
            storages,
            by_key,
            dependency_graph,
            extensions: self.extensions,
            identity,
            clock: clock.clone(),
        });

        #[cfg(feature = "observability")]
        let profiling_clock = crate::profiling::make_clock(clock);

        let db = Arc::new(AimDb {
            inner: inner.clone(),
            runtime: runtime.clone(),
            #[cfg(feature = "observability")]
            profiling_clock,
        });

        // Accumulator for every future the runner will drive.
        let mut futures_acc: Vec<BoxFuture> = Vec::new();

        log_info!("Collecting futures for {} records", self.spawn_fns.len());

        // Build a lookup map from spawn_fns for topological ordering
        let mut spawn_fn_map: HashMap<StringKey, SpawnFnType> =
            self.spawn_fns.into_iter().collect();

        // Execute collectors in topological order — transforms collect after their inputs.
        // `StringKey: Borrow<str>` with content-based Hash, so the map lookup by
        // `&str` is O(1) and yields both the interned key and the RecordId.
        for key_str in inner.dependency_graph.topo_order() {
            let Some((&key, &id)) = inner.by_key.get_key_value(key_str.as_str()) else {
                continue;
            };

            let Some(spawn_fn) = spawn_fn_map.remove(&key) else {
                continue;
            };

            futures_acc.extend(spawn_fn(&db, id)?);
        }

        log_info!("Record future collection complete");

        // AimX remote-access servers are no longer stood up here: register a
        // session connector (`UdsServer::from_config(...)`) via `with_connector`
        // instead — it collects below like any other connector, binds its
        // transport, applies the security policy's writable marking, and drives
        // the shared session engine. See `with_connector`'s docs.

        // A connector that claims every route for its scheme must be the only
        // one registered under it (see `ConnectorBuilder::owns_scheme`).
        // Checked before any `build`, so the error names the misconfiguration
        // instead of surfacing later as duplicated or misdirected traffic.
        // Keyless `ConfigError`s: the mistake is the db's, not a record's.
        let mut duplicate_schemes: Vec<crate::error::ConfigError> = Vec::new();
        for (i, builder) in self.connector_builders.iter().enumerate() {
            if !builder.owns_scheme() {
                continue;
            }
            let first = self.connector_builders[..i]
                .iter()
                .position(|earlier| earlier.scheme() == builder.scheme());
            // Only the second registration reports; a third would repeat it.
            if first.is_some()
                && !duplicate_schemes
                    .iter()
                    .any(|e| e.url.as_deref() == Some(builder.scheme()))
            {
                duplicate_schemes.push(crate::error::ConfigError::new(
                    "",
                    Some(builder.scheme().into()),
                    alloc::format!(
                        "More than one connector registered for scheme '{}'. Routes are \
                         collected by scheme alone, so each connector would claim all of \
                         them: every `link_to` would publish twice, and the routes cannot \
                         be divided between the two. Register one connector for this \
                         scheme, or give one of them a distinct scheme.",
                        builder.scheme()
                    ),
                ));
            }
        }
        if !duplicate_schemes.is_empty() {
            return Err(DbError::InvalidConfiguration {
                errors: duplicate_schemes,
            });
        }

        // Collect connector futures. Connector builders return a
        // `Vec<BoxFuture>` for the runner to drive — there is no connector
        // object to keep.
        for builder in self.connector_builders {
            log_debug!("Building connector for scheme: {}", builder.scheme());

            let connector_futures = builder.build(&db).await?;
            let n_futures = connector_futures.len();
            futures_acc.extend(connector_futures);

            log_info!(
                "Connector '{}' contributed {} future(s)",
                builder.scheme(),
                n_futures
            );
        }

        // Collect on_start futures (registered by external crates like aimdb-persistence).
        if !self.start_fns.is_empty() {
            log_debug!("Collecting {} on_start future(s)", self.start_fns.len());

            for start_fn in self.start_fns {
                futures_acc.push(start_fn(db.runtime_ctx()));
            }
        }

        let db_owned = (*db).clone();

        Ok((db_owned, AimDbRunner::new(futures_acc)))
    }
}

impl Default for AimDbBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Producer-consumer database
///
/// A database instance with type-safe record registration and cross-record
/// communication via the Emitter pattern. The runtime is held as a value
/// (`Arc<dyn RuntimeOps>`) — records are the only generic surface.
///
/// See `examples/` for usage.
///
/// # Examples
///
/// Illustrative (not compiled: the runtime adapter lives in a downstream
/// crate `aimdb-core` cannot depend on):
///
/// ```rust,ignore
/// use aimdb_tokio_adapter::TokioAdapter;
///
/// let mut builder = AimDbBuilder::new().runtime(Arc::new(TokioAdapter::new()?));
/// builder.register_record::<Temperature>(&TemperatureConfig);
/// let (db, runner) = builder.build().await?;
/// ```
#[derive(Clone)]
pub struct AimDb {
    /// Internal state
    inner: Arc<AimDbInner>,

    /// Runtime capabilities, held as a value
    runtime: Arc<dyn crate::executor::RuntimeOps>,

    /// Shared wall clock for stage profiling, built from the runtime at `build()` time.
    #[cfg(feature = "observability")]
    profiling_clock: crate::profiling::Clock,
}

// ============================================================================
// AimDbRunner — drives every future the builder collected
// ============================================================================

/// Non-`Clone` runner returned alongside [`AimDb`] from
/// [`AimDbBuilder::build()`].
///
/// Owns the complete set of futures that drive the database (producer
/// services, consumer taps, transforms with fan-in forwarders, connectors,
/// remote-access supervisor, `on_start` tasks). `run()` consumes `self`,
/// drives every future cooperatively via a `FuturesUnordered`, and returns
/// only when **every** future has completed — typically never, since
/// producer/consumer loops run for the application's lifetime.
///
/// To stop a runner after handing it to an executor, use
/// [`stoppable()`](Self::stoppable) and keep the returned stop handle.
pub struct AimDbRunner {
    futures: Vec<BoxFuture>,
}

/// Requests cancellation of a running database's tasks.
#[derive(Clone)]
pub struct StopHandle(AbortHandle);

impl StopHandle {
    /// Wake the runner so it can drop all remaining tasks on its next poll.
    ///
    /// This can be called before the runner starts. Repeated calls have the
    /// same effect as one call. Await the run future's completion to know when
    /// all tasks have been dropped.
    pub fn stop(&self) {
        self.0.abort();
    }
}

impl AimDbRunner {
    pub(crate) fn new(futures: Vec<BoxFuture>) -> Self {
        Self { futures }
    }

    /// Returns the number of futures the runner will drive. Useful for tests
    /// and diagnostic logging.
    pub fn future_count(&self) -> usize {
        self.futures.len()
    }

    /// Returns a run future and a handle that can stop it on any executor.
    ///
    /// The future completes when all tasks finish or when it processes a stop
    /// request. A stop request drops the tasks without waiting for their normal
    /// completion. Dropping a stop handle leaves the runner running.
    ///
    /// ```no_run
    /// # async fn example(runner: aimdb_core::builder::AimDbRunner) {
    /// let (run, stop) = runner.stoppable();
    /// let task = tokio::spawn(run);
    /// stop.stop();
    /// task.await.unwrap();
    /// # }
    /// ```
    pub fn stoppable(
        self,
    ) -> (
        impl core::future::Future<Output = ()> + Send + 'static,
        StopHandle,
    ) {
        let (handle, registration) = AbortHandle::new_pair();
        let run = async move {
            let _ = Abortable::new(self.run(), registration).await;
        };
        (run, StopHandle(handle))
    }

    /// Drives every collected future to completion.
    ///
    /// Returns when all futures complete. Dropping this future cancels every
    /// task. Use [`stoppable()`](Self::stoppable) if the executor owns the
    /// future and you need to cancel it through a handle.
    pub async fn run(self) {
        use futures_util::stream::{FuturesUnordered, StreamExt};

        if self.futures.is_empty() {
            return;
        }

        let mut set: FuturesUnordered<BoxFuture> = self.futures.into_iter().collect();
        while set.next().await.is_some() {}
    }
}

#[cfg(test)]
mod runner_tests {
    use super::{AimDbRunner, Arc, Box};
    use alloc::vec;
    use core::{future::pending, time::Duration};
    use futures_channel::oneshot;
    use tokio::time::timeout;

    #[tokio::test]
    async fn stopping_a_running_runner_wakes_it_and_drops_its_tasks() {
        let state = Arc::new(());
        let task_alive = Arc::downgrade(&state);
        let (started, wait_for_start) = oneshot::channel();
        let runner = AimDbRunner::new(vec![Box::pin(async move {
            let _state = state;
            let _ = started.send(());
            pending::<()>().await;
        })]);
        let (run, stop) = runner.stoppable();
        let task = tokio::spawn(run);

        timeout(Duration::from_secs(5), wait_for_start)
            .await
            .expect("runner did not start")
            .expect("runner dropped its task");
        assert!(task_alive.upgrade().is_some());
        stop.clone().stop();
        stop.stop();
        timeout(Duration::from_secs(5), task)
            .await
            .expect("runner did not stop")
            .expect("runner panicked");
        assert!(task_alive.upgrade().is_none());
    }

    #[tokio::test]
    async fn stopping_before_the_first_poll_prevents_tasks_from_starting() {
        let runner = AimDbRunner::new(vec![Box::pin(async {
            panic!("a stopped task was polled");
        })]);
        let (run, stop) = runner.stoppable();
        stop.stop();
        run.await;
    }
}

impl AimDb {
    /// Internal accessor for the inner state
    ///
    /// Used by adapter crates and internal spawning logic.
    #[doc(hidden)]
    pub fn inner(&self) -> &Arc<AimDbInner> {
        &self.inner
    }

    /// Returns the extension storage frozen at `build()` time.
    ///
    /// External crates (e.g. `aimdb-persistence`) retrieve their typed state here
    /// to service query calls. The extensions are read-only on the live handle.
    pub fn extensions(&self) -> &Extensions {
        &self.inner.extensions
    }

    /// Build info, instance name and UID, checked at `build()`.
    pub fn identity(&self) -> &crate::identity::Identity {
        &self.inner.identity
    }

    /// Shared wall clock used by stage profiling (nanoseconds since an arbitrary epoch).
    #[cfg(feature = "observability")]
    pub(crate) fn profiling_clock(&self) -> &crate::profiling::Clock {
        &self.profiling_clock
    }

    /// Builds a database with a closure-based builder pattern
    pub async fn build_with(
        rt: Arc<impl crate::executor::RuntimeOps + 'static>,
        f: impl FnOnce(&mut AimDbBuilder),
    ) -> DbResult<()> {
        let mut b = AimDbBuilder::new().runtime(rt);
        f(&mut b);
        b.run().await
    }

    /// Produces a value to a specific record by key.
    ///
    /// Uses O(1) key-based lookup to find the correct record. Sync + fallible —
    /// the lookup can fail, and so can the write on a record that already has
    /// a source or transform (a second writer would race it);
    /// the buffer push itself is infallible. On a
    /// [`.single_writer()`](crate::RecordRegistrar::single_writer) record the
    /// first runtime write — `produce()` or `producer()` — claims it, so
    /// take a `Producer` once rather than calling `produce()` repeatedly.
    ///
    /// For hot paths, prefer `db.producer(aimdb_core::Name::<T>::new(key))?` once and reuse the
    /// returned handle.
    ///
    /// # Arguments
    /// * `key` - The record key (e.g., "sensor.temperature")
    /// * `value` - The value to produce
    pub fn produce<N: crate::TypedName>(&self, key: N, value: N::Contract) -> DbResult<()> {
        self.produce_raw::<N::Contract>(key.name(), value)
    }
    pub(crate) fn produce_raw<T>(&self, key: impl AsRef<str>, value: T) -> DbResult<()>
    where
        T: Send + 'static + Debug + Clone,
    {
        // Single write path via WriteHandle. For hot paths,
        // prefer `db.producer(aimdb_core::Name::<T>::new(key))` once and reuse the returned handle.
        let key = key.as_ref();
        let typed_rec = self.inner.get_typed_record_by_key_raw::<T>(key)?;
        typed_rec.runtime_writer_handle(key)?.push(value);
        Ok(())
    }

    /// Reads a record's current value without consuming it.
    ///
    /// Returns `Ok(None)` before the first value, for records without a buffer,
    /// or for buffers without a canonical latest value (notably
    /// [`SpmcRing`](crate::buffer::BufferCfg::SpmcRing)). Use a subscriber to
    /// read a ring's stream instead.
    ///
    /// Unknown keys and mismatched types return the same errors as
    /// [`produce`](Self::produce). This read needs neither serialization nor
    /// remote-access registration and is available on both std and no_std.
    ///
    /// The value comes with the metadata of the write that stored it; read
    /// `.value` for the value alone, `.stamp()` for its write time.
    pub fn latest<N: crate::TypedName>(
        &self,
        key: N,
    ) -> DbResult<Option<crate::Stamped<N::Contract>>> {
        self.latest_raw::<N::Contract>(key.name())
    }
    pub(crate) fn latest_raw<T>(&self, key: impl AsRef<str>) -> DbResult<Option<crate::Stamped<T>>>
    where
        T: Send + 'static + Debug + Clone,
    {
        let record = self.inner.get_typed_record_by_key_raw::<T>(key)?;
        Ok(record.latest().map(|value| value.into_stamped()))
    }

    /// Subscribes to a specific record by key
    ///
    /// Uses O(1) key-based lookup to find the correct record.
    ///
    /// # Arguments
    /// * `key` - The record key (e.g., "sensor.temperature")
    pub fn subscribe<N: crate::TypedName>(
        &self,
        key: N,
    ) -> DbResult<crate::buffer::Reader<N::Contract>> {
        self.subscribe_raw::<N::Contract>(key.name())
    }
    pub(crate) fn subscribe_raw<T>(
        &self,
        key: impl AsRef<str>,
    ) -> DbResult<crate::buffer::Reader<T>>
    where
        T: Send + Sync + 'static + Debug + Clone,
    {
        let typed_rec = self.inner.get_typed_record_by_key_raw::<T>(key)?;
        typed_rec.subscribe()
    }

    /// Creates a type-safe producer for a specific record by key
    ///
    /// Returns a `Producer<T>` bound to a specific record key. Fails with
    /// [`DbError::InvalidOperation`] if the record already has a source or
    /// transform: that is its writer, and a second one would race it. Records
    /// with an inbound link accept producers (a two-way mirror writes locally),
    /// and several runtime producers on one record are allowed.
    ///
    /// A [`.single_writer()`](crate::RecordRegistrar::single_writer) record
    /// also refuses with an inbound link or remote write access, and hands
    /// out one runtime producer in total: a second call fails, even after
    /// the first `Producer` is dropped.
    ///
    /// # Arguments
    /// * `key` - The record key (e.g., "sensor.temperature")
    ///
    /// Typed producer for a record declared with a [`TypedKey`](crate::TypedKey) (063).
    pub fn producer<N: crate::record_id::TypedName>(
        &self,
        key: N,
    ) -> DbResult<crate::typed_api::Producer<N::Contract>> {
        self.producer_dyn::<N::Contract>(key.name())
    }
    pub(crate) fn producer_dyn<T>(
        &self,
        key: impl Into<alloc::string::String>,
    ) -> DbResult<crate::typed_api::Producer<T>>
    where
        T: Send + 'static + Debug + Clone,
    {
        // Pre-resolve the typed record so the returned Producer holds a write
        // handle to the record's buffer/snapshot/metadata directly
        let key_str: alloc::string::String = key.into();
        let typed_rec = self.inner.get_typed_record_by_key_raw::<T>(&key_str)?;
        Ok(crate::typed_api::Producer::new(
            typed_rec.runtime_writer_handle(&key_str)?,
        ))
    }

    /// Creates a type-safe consumer for a specific record by key
    ///
    /// Returns a `Consumer<T>` bound to a specific record key.
    ///
    /// # Arguments
    /// * `key` - The record key (e.g., "sensor.temperature")
    ///
    /// Typed consumer for a record declared with a [`TypedKey`](crate::TypedKey) (063).
    pub fn consumer<N: crate::record_id::TypedName>(
        &self,
        key: N,
    ) -> DbResult<crate::typed_api::Consumer<N::Contract>> {
        self.consumer_dyn::<N::Contract>(key.name())
    }
    pub(crate) fn consumer_dyn<T>(
        &self,
        key: impl Into<alloc::string::String>,
    ) -> DbResult<crate::typed_api::Consumer<T>>
    where
        T: Send + Sync + 'static + Debug + Clone,
    {
        // Pre-resolve the buffer Arc so the returned Consumer subscribes
        // through a direct virtual call. A `.consumer()` without
        // a configured buffer surfaces as `MissingConfiguration` here rather
        // than panicking later inside `subscribe()`.
        let key_str: alloc::string::String = key.into();
        let typed_rec = self.inner.get_typed_record_by_key_raw::<T>(&key_str)?;
        let buffer = typed_rec.buffer_handle().ok_or_else(|| {
            DbError::missing_configuration(alloc::format!("buffer for record '{}'", key_str))
        })?;
        Ok(crate::typed_api::Consumer::new(buffer))
    }

    /// Resolve a record key to its RecordId
    ///
    /// Useful for checking if a record exists before operations.
    pub fn resolve_key(&self, key: &str) -> Option<crate::record_id::RecordId> {
        self.inner.resolve_str(key)
    }

    /// Get all record IDs for a specific type
    ///
    /// Returns a slice of RecordIds for all records of type T.
    /// Useful for introspection when multiple records of the same type exist.
    pub fn records_of_type<T: 'static>(&self) -> Vec<crate::record_id::RecordId> {
        self.inner.records_of_type::<T>()
    }

    /// Returns an owned `Arc` handle to the runtime capabilities.
    ///
    /// The runtime holds no clock reading of its own: code that reads time
    /// takes [`runtime_ctx`](Self::runtime_ctx), whose clock is the instance's.
    pub fn runtime_ops(&self) -> Arc<dyn crate::executor::RuntimeOps> {
        self.runtime.clone()
    }

    /// The instance clock's current reading: time since this instance was
    /// built, on the clock that stamps every write. With it, in-process code
    /// computes a value's age: `db.now().since(v.stamp())`.
    pub fn now(&self) -> crate::clock::Stamp {
        self.inner.clock.now()
    }

    /// Returns a [`RuntimeContext`](crate::RuntimeContext) over this
    /// database's runtime — the value handed to services and context-aware
    /// (de)serializers.
    pub fn runtime_ctx(&self) -> crate::RuntimeContext {
        crate::RuntimeContext::with_clock(self.runtime.clone(), self.inner.clock.clone())
    }

    /// Lists all registered records (std only)
    ///
    /// Returns metadata for all registered records, useful for remote access introspection.
    /// Available only when the `std` feature is enabled.
    #[cfg(feature = "remote")]
    pub fn list_records(&self) -> Vec<crate::remote::RecordMetadata> {
        self.inner.list_records()
    }

    /// Resets stage profiling counters for every record (feature `observability`).
    #[cfg(feature = "observability")]
    pub fn reset_stage_profiling(&self) {
        for entry in &self.inner.storages {
            entry.record.reset_profiling();
        }
    }

    /// Resets buffer introspection counters for every record (feature `observability`).
    #[cfg(feature = "observability")]
    pub fn reset_buffer_metrics(&self) {
        for entry in &self.inner.storages {
            entry.record.reset_buffer_metrics();
        }
    }

    /// Try to get record's latest value as JSON by name
    ///
    /// Convenience wrapper around `AimDbInner::try_latest_as_json()`.
    ///
    /// # Arguments
    /// * `record_name` - The full Rust type name (e.g., "server::Temperature")
    ///
    /// # Returns
    /// `Some(JsonValue)` with the current value, or `None` if the record has no
    /// value yet, no buffer, or a buffer with **no canonical latest** — i.e.
    /// [`SpmcRing`](crate::buffer::BufferCfg::SpmcRing). A ring is a stream/backlog
    /// with no single "current value"; read it via a subscriber or `record.drain`,
    /// not a peek (`record.get`). Use [`SingleLatest`](crate::buffer::BufferCfg::SingleLatest)
    /// for state you want to read latest-value style.
    #[cfg(feature = "remote")]
    pub fn try_latest_as_json(
        &self,
        record_name: &str,
    ) -> Option<crate::Stamped<serde_json::Value>> {
        self.inner.try_latest_as_json(record_name)
    }

    /// Try to get a record's latest value as owned JSON bytes.
    ///
    /// Semantics match [`try_latest_as_json`](Self::try_latest_as_json):
    /// buffers without a canonical latest value (notably `SpmcRing`) return
    /// `None`. AimX `record.get` retains its per-connection drain fallback for
    /// those records.
    #[cfg(feature = "remote")]
    pub fn try_latest_as_json_bytes(&self, record_name: &str) -> Option<crate::Stamped<Vec<u8>>> {
        self.inner.try_latest_as_json_bytes(record_name)
    }

    /// Sets a record value from JSON (remote access API)
    ///
    /// Deserializes JSON and produces the value to the record's buffer.
    ///
    /// **SAFETY:** Enforces "No Producer Override" rule - only works for configuration
    /// records without active producers.
    ///
    /// # Arguments
    /// * `record_name` - Full Rust type name
    /// * `json_value` - JSON value to set
    ///
    /// # Returns
    /// `Ok(())` on success, error if record not found, has producers, or deserialization fails
    #[cfg(feature = "remote")]
    pub fn set_record_from_json(
        &self,
        record_name: &str,
        json_value: serde_json::Value,
    ) -> DbResult<()> {
        self.inner.set_record_from_json(record_name, json_value)
    }

    /// The inbound router for `scheme`: every link compiled against the
    /// connector's `grammar`, keyed links sharing their record's key table.
    ///
    /// Also returns one [`InboundRouteInfo`](crate::InboundRouteInfo) per
    /// route, in the router's order.
    ///
    /// Rejects every link the grammar or its key cannot compile, naming the
    /// record and the resolved topic.
    pub(crate) fn inbound_router(
        &self,
        scheme: &str,
        grammar: &'static dyn crate::TopicGrammar,
    ) -> DbResult<(crate::router::Router, Vec<crate::InboundRouteInfo>)> {
        let mut routes = Vec::new();
        let mut infos = Vec::new();
        let mut errors = Vec::new();

        for (record_index, entry) in self.inner.storages.iter().enumerate() {
            for link in entry.record.inbound_connectors() {
                if link.url.scheme() != scheme {
                    continue;
                }
                let topic = link.resolve_topic();
                match self.inbound_route(entry, link, &topic, grammar) {
                    Ok(route) => {
                        routes.push(route);
                        infos.push(crate::InboundRouteInfo {
                            id: infos.len(),
                            topic: Arc::from(topic),
                            type_id: entry.type_id,
                            record_index,
                            config: crate::transport::ConnectorConfig::from_query(&link.config),
                        });
                    }
                    Err(message) => errors.push(crate::ConfigError::new(
                        entry.key.as_str(),
                        Some(link.url.to_string()),
                        message,
                    )),
                }
            }
        }

        if !errors.is_empty() {
            return Err(DbError::InvalidConfiguration { errors });
        }
        Ok((crate::router::Router::new(grammar, routes), infos))
    }

    fn inbound_route(
        &self,
        entry: &RecordEntry,
        link: &crate::connector::InboundConnectorLink,
        topic: &str,
        grammar: &'static dyn crate::TopicGrammar,
    ) -> Result<crate::router::CompiledRoute, String> {
        let pattern = crate::TopicPattern::parse(topic).map_err(|e| e.to_string())?;
        let filter = grammar.compile(&pattern)?;
        let names: Box<[Box<str>]> = pattern.capture_names().map(Box::from).collect();

        let key = match (&link.key, &entry.key_table) {
            (Some((capture, _)), Some(table)) => {
                let capture_number =
                    names.iter().position(|n| **n == **capture).ok_or_else(|| {
                        alloc::format!("key '{capture}' is not a capture of '{topic}'")
                    })?;
                Some((table.clone(), capture_number))
            }
            _ => None,
        };

        Ok(
            crate::router::CompiledRoute::pattern(filter, names, key, link.create_ingest(self))
                .with_stats(link.stats.clone(), entry.key.as_str()),
        )
    }

    /// The capture value `key` stands for on record `record_key`.
    pub fn inbound_key_name(&self, record_key: &str, key: crate::KeyId) -> Option<Arc<str>> {
        let id = self.inner.by_key.get(record_key)?;
        self.inner
            .storages
            .get(id.index())?
            .key_table
            .as_ref()?
            .name(key)
    }

    /// Every outbound link of `scheme`, with its record's index and type.
    pub(crate) fn outbound_links<'a>(
        &'a self,
        scheme: &'a str,
    ) -> impl Iterator<Item = (usize, TypeId, &'a crate::connector::ConnectorLink)> + 'a {
        self.inner
            .storages
            .iter()
            .enumerate()
            .flat_map(move |(i, entry)| {
                // i and RecordId must match: connectors get i as `record_index`
                debug_assert_eq!(
                    self.inner.by_key.get(&entry.key).map(|id| id.index()),
                    Some(i),
                    "record storage order diverges from RecordId for key {}",
                    entry.key.as_str()
                );
                entry
                    .record
                    .outbound_connectors()
                    .iter()
                    .filter(move |link| link.url.scheme() == scheme)
                    .map(move |link| (i, entry.type_id, link))
            })
    }
}

#[cfg(test)]
mod instance_clock_tests {
    use crate::executor::test_support::ManualClockRuntimeOps;
    use crate::Stamp;
    use core::time::Duration;

    /// 058 §3.1: one notion of time per instance. Everything an instance hands
    /// out reads the clock `build()` created.
    #[tokio::test]
    async fn every_time_source_of_an_instance_reads_its_clock() {
        let ops = ManualClockRuntimeOps::default();
        let (db, _runner) = crate::AimDbBuilder::new()
            .runtime(alloc::sync::Arc::new(ops.clone()))
            .build()
            .await
            .unwrap();
        ops.clock.advance(Duration::from_nanos(4242));

        assert_eq!(db.now(), Stamp::from_nanos(4242));
        assert_eq!(db.runtime_ctx().time().now(), Stamp::from_nanos(4242));
        assert_eq!(db.runtime_ctx().clock().now(), Stamp::from_nanos(4242));
        #[cfg(feature = "observability")]
        assert_eq!((db.profiling_clock())(), 4242);
    }
}

#[cfg(test)]
mod connect_tests {
    use crate::connector::ConnectorBuilder;
    use crate::{AimDb, AimDbBuilder, DbResult};
    use alloc::boxed::Box;
    use alloc::vec::Vec;
    use core::future::Future;
    use core::pin::Pin;

    struct Scheme(&'static str);

    impl ConnectorBuilder for Scheme {
        fn build<'a>(
            &'a self,
            _db: &'a AimDb,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = DbResult<Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>>>,
                    > + Send
                    + 'a,
            >,
        > {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn scheme(&self) -> &str {
            self.0
        }
    }

    #[test]
    fn connect_hands_out_one_handle_per_connector() {
        let mut a = AimDbBuilder::new();
        let mqtt = a.connect(Scheme("mqtt"));
        let knx = a.connect(Scheme("knx"));
        let other = AimDbBuilder::new().connect(Scheme("mqtt"));

        assert_eq!((mqtt.index, knx.index), (0, 1));
        assert_eq!(mqtt.builder, knx.builder);
        assert_ne!(mqtt.builder, other.builder);
        let schemes: Vec<&str> = a.connector_builders.iter().map(|c| c.scheme()).collect();
        assert_eq!(schemes, ["mqtt", "knx"]);
    }
}
