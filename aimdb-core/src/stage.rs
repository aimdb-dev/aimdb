//! Build-time input declarations for registered callbacks.

use alloc::{string::String, vec::Vec};
use core::any::TypeId;

/// Record key, expected value type and diagnostic type name.
pub type DeclaredRead = (String, TypeId, &'static str);

/// Inputs declared by one callback on the registered record. The enclosing
/// record is the writer's output or the tap's single trigger, respectively.
pub enum StageInputs {
    /// Source, transform or join producing this record.
    Writer {
        /// Inputs whose writes drive the callback, in declaration order.
        triggers: Vec<DeclaredRead>,
        /// Values the callback may sample, in declaration order.
        sampled: Vec<DeclaredRead>,
    },
    /// Observer triggered by this record, with no output record.
    Tap {
        /// Zero-based index in callback registration order.
        index: usize,
        /// Additional records sampled by the observer.
        sampled: Vec<DeclaredRead>,
    },
}

/// The source or tap factory owns its explicit reads. A tap's trigger is
/// implicit in the record it is registered on.
pub(crate) struct Callback<F> {
    pub sampled: Vec<DeclaredRead>,
    pub factory: F,
}
