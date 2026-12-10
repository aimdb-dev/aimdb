//! Build-time input declarations for registered callbacks.

use alloc::string::String;
use core::any::TypeId;

/// One declared input of a stage: the record key, the type the stage reads it
/// as, and that type's name for error messages.
#[derive(Clone, Debug)]
pub struct DeclaredRead {
    pub key: String,
    pub type_id: TypeId,
    pub type_name: &'static str,
}

impl DeclaredRead {
    pub(crate) fn of<T: 'static>(key: String) -> Self {
        Self {
            key,
            type_id: TypeId::of::<T>(),
            type_name: core::any::type_name::<T>(),
        }
    }
}

/// A source or tap factory with the `.shared()` reads it declared.
pub(crate) struct Callback<F> {
    pub sampled: alloc::vec::Vec<DeclaredRead>,
    pub factory: F,
}
