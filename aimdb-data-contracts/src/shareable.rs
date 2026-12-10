//! Records other stages read as current state: [`Shareable`] and
//! `.shared()` (design 064 §2.2).
//!
//! A transform is triggered by its input. Sometimes it also needs the
//! current value of another record without being triggered by it: an
//! acquisition that runs on each trigger, but only while the system state
//! is `Ready`. `.shared(KEY)` declares such a read; the stage receives a
//! handle bound to that record during `build()`:
//!
//! ```rust,ignore
//! impl Shareable for SysState {}
//! const SYS_STATE: Key<SysState> = Key::new("sys.state");
//!
//! b.configure(RESULT, |r| {
//!     r.buffer(BufferCfg::SpmcRing { capacity: 16 })
//!         .transform(TRIGGER, |t| {
//!             t.shared(SYS_STATE)
//!                 .map(|trigger, state| acquire(trigger, state.latest()))
//!         });
//! });
//! ```
//!
//! With one declaration the handle is the last argument of `map` and
//! `on_value`; with several, a tuple in declaration order. A join declares
//! them the same way (`j.input(A).shared(SYS_STATE)`) and its task receives
//! them after the trigger receiver and the producer.
//!
//! A shared read is not a hidden global:
//!
//! - the contract opts in (`impl Shareable`), and only a key that declares
//!   it (`Key<T>`, `#[record_key(contract = T)]`) can be passed;
//! - the stage declares each read, and the dependency graph shows it as an
//!   [`Shared`](aimdb_core::graph::EdgeType::Shared) edge for a writer or a
//!   [`TapShared`](aimdb_core::graph::EdgeType::TapShared) edge for an observer;
//! - `build()` checks that the record exists, holds the type read, is
//!   `SingleLatest` (it has one current value) and `.single_writer()` (its
//!   writer is known);
//! - a shared read never triggers the stage, and a handle reads only the
//!   record it was bound to.

use aimdb_core::shared::{PushShared, Shared, SharedStageBuilder};
use aimdb_core::transform::{SharedJoinBuilder, SharedTransformBuilder};
use aimdb_core::{ContractDeclared, JoinBuilder, TransformBuilder, TypedKey};

use crate::SchemaType;

/// A contract whose records other stages may read as current state, with
/// `.shared()`.
///
/// A marker, like `Linkable` or `Observable`: implementing it, by hand or
/// with `#[derive(Shareable)]`, unlocks one verb,
/// [`ShareableExt::shared`]. The type says its value is meant to be read as
/// "what is true now" (a state, a configuration in effect, a setpoint), not
/// consumed as an event.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Shareable` contract",
    label = "other stages cannot read `{Self}` with `.shared()`",
    note = "`.shared()` reads a record's current value from another stage: implement `Shareable` for `{Self}`"
)]
pub trait Shareable: SchemaType {}

/// Adds `.shared(KEY)` to record registrars and transform builders, for keys that declare a
/// [`Shareable`] contract.
///
/// On a single-input [`TransformBuilder`] it returns a
/// [`SharedTransformBuilder`], whose `map` / `on_value` receive the handles
/// as their last argument. On a [`JoinBuilder`] it returns a
/// [`SharedJoinBuilder`], whose task receives them after the trigger
/// receiver and the producer. Each handle is a [`Shared<T>`] bound during
/// `build()`; a stage reads at most four.
///
/// On a registrar, chain declarations before `.source()` or `.tap()`. The
/// callback receives its handles after the producer or reader.
///
/// A contract that is not `Shareable` does not compile:
///
/// ```compile_fail,E0277
/// # use aimdb_core::JoinBuilder;
/// # use aimdb_data_contracts::{Key, SchemaType, ShareableExt};
/// #[derive(Clone, Debug)]
/// struct Reading;
/// impl SchemaType for Reading { const NAME: &'static str = "reading"; }
///
/// fn wire(j: JoinBuilder<u32>) {
///     let _ = j.shared(Key::<Reading>::new("reading"));
/// }
/// ```
///
/// Neither does a `Shareable` record named without its contract:
///
/// ```compile_fail,E0277
/// # use aimdb_core::{JoinBuilder, Name};
/// # use aimdb_data_contracts::{SchemaType, Shareable, ShareableExt};
/// #[derive(Clone, Debug)]
/// struct Mode;
/// impl SchemaType for Mode { const NAME: &'static str = "mode"; }
/// impl Shareable for Mode {}
///
/// fn wire(j: JoinBuilder<u32>) {
///     let _ = j.shared(Name::<Mode>::new("mode"));
/// }
/// ```
pub trait ShareableExt: Sized {
    /// The handles the stage receives so far.
    type Handles;
    /// The builder after the declaration.
    type Next<T: Send + Sync + 'static>
    where
        Self::Handles: PushShared<T>;

    /// Read `key`'s current value without it triggering the stage.
    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
        Self::Handles: PushShared<K::Contract>;
}

impl<I, O> ShareableExt for TransformBuilder<I, O>
where
    I: Send + Sync + Clone + core::fmt::Debug + 'static,
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
{
    type Handles = ();
    type Next<T: Send + Sync + 'static>
        = SharedTransformBuilder<I, O, Shared<T>>
    where
        (): PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
    {
        self.__shared(key)
    }
}

impl<I, O, H> ShareableExt for SharedTransformBuilder<I, O, H>
where
    I: Send + Sync + Clone + core::fmt::Debug + 'static,
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
    H: Send + Sync + 'static,
{
    type Handles = H;
    type Next<T: Send + Sync + 'static>
        = SharedTransformBuilder<I, O, <H as PushShared<T>>::Out>
    where
        H: PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
        H: PushShared<K::Contract>,
    {
        self.__shared(key)
    }
}

impl<O> ShareableExt for JoinBuilder<O>
where
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
{
    type Handles = ();
    type Next<T: Send + Sync + 'static>
        = SharedJoinBuilder<O, Shared<T>>
    where
        (): PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
    {
        self.__shared(key)
    }
}

impl<O, H> ShareableExt for SharedJoinBuilder<O, H>
where
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
    H: Send + Sync + 'static,
{
    type Handles = H;
    type Next<T: Send + Sync + 'static>
        = SharedJoinBuilder<O, <H as PushShared<T>>::Out>
    where
        H: PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
        H: PushShared<K::Contract>,
    {
        self.__shared(key)
    }
}

impl<'r, 'a, O, S> ShareableExt for &'r mut aimdb_core::RecordRegistrar<'a, O, S>
where
    S: aimdb_core::SchemaState,
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
{
    type Handles = ();
    type Next<T: Send + Sync + 'static>
        = SharedStageBuilder<'r, 'a, O, S, Shared<T>>
    where
        (): PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
    {
        self.__shared(key)
    }
}

impl<'r, 'a, O, S, H> ShareableExt for SharedStageBuilder<'r, 'a, O, S, H>
where
    S: aimdb_core::SchemaState,
    O: Send + Sync + Clone + core::fmt::Debug + 'static,
    H: Send + Sync + 'static,
{
    type Handles = H;
    type Next<T: Send + Sync + 'static>
        = SharedStageBuilder<'r, 'a, O, S, <H as PushShared<T>>::Out>
    where
        H: PushShared<T>;

    fn shared<K>(self, key: K) -> Self::Next<K::Contract>
    where
        K: TypedKey,
        K::Schema: ContractDeclared,
        K::Contract: Shareable,
        H: PushShared<K::Contract>,
    {
        self.__shared(key)
    }
}
