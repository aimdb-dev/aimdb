//! Reactive transform primitives for derived records.
//!
//! # Transform Archetypes
//!
//! - **Map** (1:1, stateless): Transform each input value to zero-or-one output value
//! - **Accumulate** (N:1, stateful): Aggregate a stream of values with persistent state
//! - **Join** (M×N:1, stateful, multi-input): Combine values from multiple input records
//!
//! All three are handled by a unified API surface:
//! - Single-input: `.transform()` with `TransformBuilder`
//! - Multi-input: `.transform_join()` with `JoinBuilder`

mod events;

use core::any::TypeId;
use core::fmt::Debug;

use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};

use crate::typed_record::BoxFuture;

pub mod join;
mod shared;
pub mod single;

pub use shared::{PushShared, Shared, SharedStageBuilder};
pub(crate) use shared::{SharedDecl, SharedDecls};

// Public re-exports
pub use single::{
    SharedStatefulTransformBuilder, SharedTransformBuilder, StatefulTransformBuilder,
    TransformBuilder, TransformPipeline,
};

/// What a single-input transform does when its reader reports lag.
///
/// A ring reader lags when the ring overwrote values it had not read yet.
/// The policy is per transform: other readers of the same ring keep their
/// own cursors and policies. Set it with
/// [`TransformPipeline::on_lag`](single::TransformPipeline::on_lag).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum OnLag {
    /// Report the lag and go on with the oldest value still held. Right for
    /// state: the next value corrects it.
    #[default]
    Skip,
    /// Report `LaggedStop` as an error and end the transform on its first
    /// lag. Right for commands, where a lost value is a lost command.
    Stop,
}

#[cfg(feature = "observability")]
use crate::{profiling::Clock, StageMetrics};
pub use join::{JoinBuilder, JoinEventRx, JoinPipeline, JoinTrigger, SharedJoinBuilder};

// ============================================================================
// TransformDescriptor — stored per output record in TypedRecord
// ============================================================================

/// Futures contributed by a transform at build-time collection.
///
/// `task_future` is the transform's main event loop; `fanin_futures` is any
/// per-input forwarder needed for multi-input joins (empty for single-input).
pub(crate) struct CollectedTransform {
    pub task_future: BoxFuture<'static, ()>,
    pub fanin_futures: Vec<BoxFuture<'static, ()>>,
}

#[cfg(feature = "observability")]
pub(crate) type TransformProfiling = Option<(Arc<StageMetrics>, Clock)>;

#[cfg(not(feature = "observability"))]
pub(crate) type TransformProfiling = ();

pub(crate) struct TransformDescriptor<T>
where
    T: Send + 'static + Debug + Clone,
{
    pub input_keys: Vec<String>,

    /// Type each input is read as, parallel to `input_keys`. `build()` checks
    /// that every input record holds this type.
    pub input_types: Vec<(TypeId, &'static str)>,

    /// Records read with `.shared()`, in declaration order. They never
    /// trigger the stage; `build()` checks each and the dependency graph
    /// shows each as a shared edge. `build_fn` binds their handles.
    pub shared: Vec<SharedDecl>,

    /// Build the transform's futures.
    ///
    /// Receives:
    /// - `Producer<T>` — the pre-resolved write handle for the output record.
    /// - `Arc<AimDb>` — used to resolve the inputs and subscribe to them, in
    ///   `build_fn` itself (so during `build()`), not when the stage first runs.
    /// - `&str` — the output record's key, threaded through so the transform
    ///   task can include it in tracing messages even though `Producer<T>` no
    ///   longer carries a `.key()` accessor. Important when
    ///   multiple records share type `T` under different keys.
    #[allow(clippy::type_complexity)]
    pub build_fn: Box<
        dyn FnOnce(
                crate::Producer<T>,
                Arc<crate::AimDb>,
                &str,
                TransformProfiling,
            ) -> CollectedTransform
            + Send,
    >,
}
