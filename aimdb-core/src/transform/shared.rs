//! Records a stage reads with `.shared()`: their current value, read on
//! demand, never a trigger (design 064 §2.2, §6.2).
//!
//! The declaring verb is `aimdb-data-contracts`' `ShareableExt::shared`,
//! which exists only for keys that declare a `Shareable` contract. Core
//! holds the mechanism: the declarations `build()` checks and shows in the
//! dependency graph, and the typed handles bound to them during `build()`.

use core::any::{type_name, TypeId};
use core::fmt::Debug;

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use crate::record_id::TypedKey;
use crate::typed_api::Consumer;

/// A record a stage reads with `.shared()`, bound during `build()`.
///
/// It reads only the record it was bound to. The stage is not triggered by
/// it: [`latest`](Self::latest) returns its current value when the stage's
/// trigger arrives.
pub struct Shared<T> {
    key: String,
    consumer: Consumer<T>,
}

impl<T> Shared<T>
where
    T: Send + Sync + Clone + Debug + 'static,
{
    /// The current value of the bound record, or `None` before its first
    /// write. Moves no reader and does not wait.
    ///
    /// It takes no key: a handle reads only the record it was declared for.
    ///
    /// ```compile_fail,E0061
    /// # fn read(state: &aimdb_core::transform::Shared<u32>) {
    /// let _ = state.latest(aimdb_core::Name::<u32>::new("other"));
    /// # }
    /// ```
    pub fn latest(&self) -> Option<crate::Stamped<T>> {
        self.consumer.latest()
    }

    /// The key of the bound record.
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl<T> Debug for Shared<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Shared")
            .field("key", &self.key)
            .field("type", &type_name::<T>())
            .finish()
    }
}

mod sealed {
    pub trait Sealed {}
}

/// The handles a stage receives after one more `.shared()` declaration.
///
/// No declaration: `()`. One: `Shared<A>`. Several: a tuple in declaration
/// order, `(Shared<A>, Shared<B>)`, up to four.
#[diagnostic::on_unimplemented(
    message = "a stage reads at most four records with `.shared()`",
    note = "values read together belong in one record: derive it from a common root (design 064 §2.5)"
)]
pub trait PushShared<T>: sealed::Sealed + Sized {
    /// The handles after the declaration.
    type Out: Send + Sync + 'static;
    #[doc(hidden)]
    fn push(self, next: Shared<T>) -> Self::Out;
}

impl sealed::Sealed for () {}
impl<A> sealed::Sealed for Shared<A> {}
impl<A, B> sealed::Sealed for (Shared<A>, Shared<B>) {}
impl<A, B, C> sealed::Sealed for (Shared<A>, Shared<B>, Shared<C>) {}

impl<T: Send + Sync + 'static> PushShared<T> for () {
    type Out = Shared<T>;
    fn push(self, next: Shared<T>) -> Self::Out {
        next
    }
}

impl<A, T> PushShared<T> for Shared<A>
where
    A: Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    type Out = (Shared<A>, Shared<T>);
    fn push(self, next: Shared<T>) -> Self::Out {
        (self, next)
    }
}

impl<A, B, T> PushShared<T> for (Shared<A>, Shared<B>)
where
    A: Send + Sync + 'static,
    B: Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    type Out = (Shared<A>, Shared<B>, Shared<T>);
    fn push(self, next: Shared<T>) -> Self::Out {
        (self.0, self.1, next)
    }
}

impl<A, B, C, T> PushShared<T> for (Shared<A>, Shared<B>, Shared<C>)
where
    A: Send + Sync + 'static,
    B: Send + Sync + 'static,
    C: Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    type Out = (Shared<A>, Shared<B>, Shared<C>, Shared<T>);
    fn push(self, next: Shared<T>) -> Self::Out {
        (self.0, self.1, self.2, next)
    }
}

/// One `.shared()` declaration, as `build()` checks it and the graph shows it.
#[derive(Clone, Debug)]
pub(crate) struct SharedDecl {
    pub key: String,
    pub type_id: TypeId,
    pub type_name: &'static str,
}

type Bind<H> = Box<dyn FnOnce(&crate::AimDb) -> crate::DbResult<H> + Send + Sync>;

/// The `.shared()` declarations of one stage, and how to bind their handles.
pub(crate) struct SharedDecls<H> {
    decls: Vec<SharedDecl>,
    bind: Bind<H>,
}

impl SharedDecls<()> {
    /// No declarations; binds `()`.
    pub(crate) fn none() -> Self {
        Self {
            decls: Vec::new(),
            bind: Box::new(|_| Ok(())),
        }
    }
}

impl<H: Send + Sync + 'static> SharedDecls<H> {
    /// Adds a declaration after the existing ones.
    pub(crate) fn push<K>(self, key: K) -> SharedDecls<H::Out>
    where
        K: TypedKey,
        H: PushShared<K::Contract>,
    {
        let name = key.as_str().to_string();
        let mut decls = self.decls;
        decls.push(SharedDecl {
            key: name.clone(),
            type_id: TypeId::of::<K::Contract>(),
            type_name: type_name::<K::Contract>(),
        });
        let prev = self.bind;
        SharedDecls {
            decls,
            bind: Box::new(move |db| {
                let handles = prev(db)?;
                let consumer = db.consumer_dyn::<K::Contract>(name.as_str())?;
                Ok(handles.push(Shared {
                    key: name,
                    consumer,
                }))
            }),
        }
    }

    /// The declarations, and the binder `build()` calls once.
    pub(crate) fn into_parts(self) -> (Vec<SharedDecl>, Bind<H>) {
        (self.decls, self.bind)
    }
}

use crate::{RecordRegistrar, SchemaState};

/// Shared reads for the next source or tap on a record.
#[must_use = "register a source or tap to use these reads"]
pub struct SharedStageBuilder<'r, 'a, T: Send + Sync + Clone + Debug + 'static, S: SchemaState, H> {
    registrar: &'r mut RecordRegistrar<'a, T, S>,
    shared: SharedDecls<H>,
}

impl<'a, T: Send + Sync + Clone + Debug + 'static, S: SchemaState> RecordRegistrar<'a, T, S> {
    #[doc(hidden)]
    pub fn __shared<K: TypedKey>(
        &mut self,
        key: K,
    ) -> SharedStageBuilder<'_, 'a, T, S, Shared<K::Contract>> {
        SharedStageBuilder {
            registrar: self,
            shared: SharedDecls::none().push(key),
        }
    }
}

impl<
        'r,
        'a,
        T: Send + Sync + Clone + Debug + 'static,
        S: SchemaState,
        H: Send + Sync + 'static,
    > SharedStageBuilder<'r, 'a, T, S, H>
{
    #[doc(hidden)]
    pub fn __shared<K: TypedKey>(self, key: K) -> SharedStageBuilder<'r, 'a, T, S, H::Out>
    where
        H: PushShared<K::Contract>,
    {
        SharedStageBuilder {
            registrar: self.registrar,
            shared: self.shared.push(key),
        }
    }

    /// Register a source receiving its shared handles as the last argument.
    pub fn source<F, Fut>(self, f: F) -> &'r mut RecordRegistrar<'a, T, S>
    where
        F: FnOnce(crate::RuntimeContext, crate::Producer<T>, H) -> Fut + Send + 'static,
        Fut: core::future::Future<Output = ()> + Send + 'static,
    {
        let (decls, bind) = self.shared.into_parts();
        let rec = &mut self.registrar.rec;
        rec.set_source_factory(
            decls,
            Box::new(move |db, stage| Ok(Box::pin(f(db.runtime_ctx(), stage, bind(db)?)))),
        );
        self.registrar.finish_source()
    }

    /// Register a tap receiving its shared handles as the last argument.
    pub fn tap<F, Fut>(self, f: F) -> &'r mut RecordRegistrar<'a, T, S>
    where
        F: FnOnce(crate::RuntimeContext, crate::Reader<T>, H) -> Fut + Send + 'static,
        Fut: core::future::Future<Output = ()> + Send + 'static,
    {
        let (decls, bind) = self.shared.into_parts();
        let rec = &mut self.registrar.rec;
        rec.add_tap_factory(
            decls,
            Box::new(move |db, stage| Ok(Box::pin(f(db.runtime_ctx(), stage, bind(db)?)))),
        );
        self.registrar.finish_tap()
    }
}
