//! AimDB Core Database Engine
//!
//! # aimdb-core
//!
//! Type-safe, async in-memory database for data synchronization
//! across MCU → edge → cloud environments.
//!
//! # Architecture
//!
//! - **RecordKey/RecordId**: Stable identifiers for multi-instance records
//! - **Runtime Agnostic**: Works with Tokio (std) or Embassy (embedded)
//! - **Producer-Consumer**: Built-in typed message passing
//!
//! See examples in the repository for usage patterns.
//!
//! # A panic is a bug, not an error channel
//!
//! Every failure is a [`DbError`]. The crate is compiled under
//! `deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)` outside its
//! tests; the sites that remain carry an `allow` with a reason. A dependency
//! can still panic on its own, and a poisoned lock is recovered from.
//!
//! # Where aimdb's own reporting goes
//!
//! Two optional destinations, neither on by default: **`tracing`**, the ordinary
//! choice for a Rust binary, and **`log`**, for a host that cannot be handed a
//! process-global subscriber — chiefly an FFI layer, which needs its callback's
//! context pointer to live somewhere a `tracing::Layer` has no room for. Both
//! may be on at once; both off emits nothing. Events carry the emitting module
//! as their target (`aimdb_core::builder`) either way.
//! Every crate in this workspace that reports at all now does so through the
//! facade, so a destination sees the connectors too. See
//! [docs/design/050](https://github.com/aimdb-dev/aimdb/blob/main/docs/design/050-log-destination-for-ffi.md)
//! for filtering and duplicate delivery.
//!
//! ## What a `log` destination must guarantee
//!
//! Getting one wrong costs a deadlock or memory unsafety, not a bad log line:
//!
//! 1. **Called from any thread**, aimdb's runtime thread included.
//! 2. **Must not unwind** — across a C or C++ boundary that is UB.
//! 3. **Must not re-enter aimdb on a path that itself logs.** `log` has no
//!    reentrancy guard (`tracing` does), so this recurses without bound.
//!    Getters are fine.
//! 4. **Must not block on anything a thread might hold while calling into
//!    aimdb** — that is the lock ordering.
//! 5. **Cannot be uninstalled.** `set_logger` is once per process; a second
//!    call returns `Err` and the first destination keeps receiving.

// A panic here is a bug: two FFI doors sit above this crate, and a consumer's
// `panic = "abort"` compiles their guard out.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

// Must precede the other modules: `macro_rules!` visibility is textual.
#[macro_use]
mod log;
mod event_capture;

/// Implementation detail of the `log_*` macros; no stability guarantee.
///
/// The macros expand in the *calling* crate, so they can only name paths
/// reachable from there — this re-export is what saves a facade user from
/// declaring `log` itself.
#[doc(hidden)]
pub mod __private {
    // `::log`, not `log`: this crate has a private `log` module at its root.
    #[cfg(feature = "log")]
    pub use ::log;
    #[cfg(feature = "tracing")]
    pub use ::tracing;
}

// Every type the `log_*!` macros format must implement `defmt::Format` when
// `defmt` is on (#352); this fails the build if one stops doing so.
#[cfg(all(feature = "defmt", feature = "connector-session"))]
const _: () = {
    fn format<T: defmt::Format + ?Sized>() {}
    let _ = format::<DbError>;
    let _ = format::<outbound::SerializeFailure>;
    let _ = format::<session::TransportError>;
    let _ = format::<session::CodecError>;
    let _ = format::<session::AuthError>;
    let _ = format::<session::FrameFault>;
    let _ = format::<alloc::string::String>;
    let _ = format::<alloc::vec::Vec<alloc::string::String>>;
    let _ = format::<alloc::sync::Arc<str>>;
};

pub mod backoff;
pub mod buffer;
pub mod builder;
pub mod clock;
#[cfg(feature = "remote")]
pub mod codec;
pub mod connector;
pub mod context;
pub mod envelope;
mod error;
pub mod executor;
pub mod extensions;
pub mod graph;
pub mod identity;
#[doc(hidden)]
pub mod link_wire;
pub use link_wire::EnvelopeCarrier;
mod ingest;
pub use ingest::{
    AdmissionContext, AdmissionDetail, InboundRouteMetrics, InboundRouteStats, IngestDetail,
    IngestError, IngestOutcome, IngestValue, LastAdmission, LastRejection, Rejection, UpgradeCount,
    REJECTION_DETAIL_CAPACITY,
};
mod inbound_dispatch;
mod inbound_key;
mod outbound;
#[cfg(feature = "observability")]
pub mod profiling;
pub mod record_id;
#[cfg(feature = "remote")]
pub mod remote;
mod router;
#[cfg(feature = "connector-session")]
pub mod session;
pub mod shared;
pub mod signal;
mod stage;
pub mod stamped;
pub mod topic_pattern;
pub mod transform;
pub mod transport;
pub mod typed_api;
pub mod typed_record;
pub mod wait;

// Public API exports
pub use context::RuntimeContext;
pub use error::{ConfigError, DbError, DbErrorKind, DbResult};
pub use extensions::Extensions;
pub use log::{LogDebug, LogDisplay};

// Runtime capability surface: the runtime travels as `Arc<dyn RuntimeOps>`,
// the one trait an adapter implements.
pub use executor::{BoxFuture, ExecutorError, ExecutorResult, LogLevel, RuntimeOps};

// Write timestamps (design 058): the instance clock and the value envelope.
pub use clock::{InstanceClock, Stamp};
pub use stamped::{Stamped, WriteMetadata};

// Producer-Consumer Pattern exports
#[cfg(feature = "remote")]
pub use buffer::JsonReader;
pub use buffer::Reader;
pub use buffer::TryProduceError;
pub use builder::{AimDb, AimDbBuilder};
pub use connector::{ConnectorBuilder, ConnectorHandle};
pub use transport::{ConnectorConfig, PublishError};
pub use typed_api::{
    Consumer, Detached, InboundConnectorBuilder, InboundLink, InboundLinkBuilder, Input,
    OutboundConnectorBuilder, OutboundLink, OutboundLinkBuilder, Output, Producer, RecordRegistrar,
    StageKind,
};
pub use typed_record::{AnyRecord, AnyRecordExt, TypedRecord};
#[cfg(feature = "remote")]
pub use typed_record::{JsonRecordAccess, LatestJsonMiss};
pub use wait::{Deadline, WaitSet, Waited};

// JSON codec (feature `remote`, no_std + alloc compatible)
#[cfg(feature = "remote")]
pub use codec::{JsonCodec, RemoteSerialize, SerdeJsonCodec};

// Record-key leaf/entity derivation, shared by record metadata and the
// connectors that surface the `entity` field.
#[cfg(feature = "remote")]
pub use remote::topic_leaf;

// connector-session contracts (feature `connector-session`, no_std + alloc
// compatible). See docs/design/remote-access-via-connectors.md.
#[cfg(feature = "connector-session")]
pub use session::{
    is_wildcard, pattern_contains, topic_matches, AuthError, BoxFut, BoxStream, CodecError,
    Connection, Dialer, Dispatch, EnvelopeCodec, Inbound, Listener, Outbound, Payload, PeerInfo,
    RpcError, SessionCtx, SessionLimits, SubUpdate, TransportError, TransportResult,
};

// Signal gauge handle (always available; inert without `observability`)
pub use signal::SignalGaugeHandle;

// Stage profiling exports (feature-gated)
#[cfg(feature = "observability")]
pub use profiling::{
    RecordProfilingMetrics, SignalGauge, SignalStats, SignalStatsInfo, StageMetrics,
    StageProfilingInfo,
};

// Connector Infrastructure exports
pub use connector::TopicResolverFn;
pub use connector::{ConnectorLink, ConnectorUrl, LinkAddress, SerializeError};
pub use connector::{IngestFactoryFn, IngestFn};
pub use connector::{TopicBuf, TopicOverflow, TopicWriter};

// Router exports for connector implementations
pub use inbound_dispatch::{InboundDispatch, InboundRouteInfo};
pub use outbound::{
    LatestMessage, OutboundLatest, OutboundMessage, OutboundPayload, OutboundRoutes, RouteId,
    RouteInfo, RouteStats,
};

// Topic grammar for connectors with wildcard subscriptions
pub use topic_pattern::{
    ExactGrammar, PatternError, PatternPart, Spans, TopicFilter, TopicGrammar, TopicMatch,
    TopicPattern, MAX_CAPTURES,
};

// Keys assigned to capture values of keyed inbound links
pub use inbound_key::KeyId;

// Record identification exports
pub use record_id::{
    ContractDeclared, Declared, Name, RecordId, RecordKey, SchemaState, StringKey, TypedKey,
    TypedName, Undeclared,
};

// Graph exports (dependency graph for record topology)
pub use graph::{DependencyGraph, EdgeType, GraphEdge, GraphNode, ReadSkewRisk, RecordOrigin};

// Transform API exports
pub use transform::{JoinBuilder, JoinEventRx, JoinPipeline, JoinTrigger};
pub use transform::{OnLag, Shared, TransformBuilder, TransformPipeline};
