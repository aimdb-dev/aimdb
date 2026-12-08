use alloc::boxed::Box;
use alloc::sync::Arc;
use core::fmt::Debug;
use core::marker::PhantomData;

use crate::buffer::{BufferReader, DynBuffer};

#[cfg(feature = "std")]
type Mutex<T> = std::sync::Mutex<T>;
#[cfg(not(feature = "std"))]
type Mutex<T> = spin::Mutex<T>;

/// A reader taken during `build()`, waiting for the first `subscribe()`.
type ReservedReader<T> = Arc<Mutex<Option<Box<dyn BufferReader<crate::Stamped<T>> + Send>>>>;

/// Takes the reserved reader out, hiding the std/spin lock API difference.
fn take_reserved<T>(
    reserved: &ReservedReader<T>,
) -> Option<Box<dyn BufferReader<crate::Stamped<T>> + Send>> {
    #[cfg(feature = "std")]
    let mut guard = reserved
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    #[cfg(not(feature = "std"))]
    let mut guard = reserved.lock();
    guard.take()
}

// ============================================================================
// Consumer - Type-safe value consumption
// ============================================================================

/// Type-safe consumer for a specific record type
///
/// `Consumer<T>` provides scoped access to subscribe to values of type `T` only.
/// This follows the principle of least privilege - services only get access
/// to what they need, not the entire database.
///
/// # Type Parameters
/// * `T` - The record type this consumer can subscribe to
///
/// # Benefits
///
/// - **Type Safety**: Compile-time guarantee of correct type
/// - **Testability**: Easy to mock for testing
/// - **Clear Intent**: Function signature shows what it consumes
/// - **Decoupling**: No access to other record types
/// - **Security**: Cannot misuse database for unintended operations
pub struct Consumer<T> {
    /// Pre-resolved buffer handle to the record's buffer.
    buffer: Arc<dyn DynBuffer<crate::Stamped<T>>>,
    /// For a `.tap()`: the reader taken during `build()`, so values written
    /// after `build()` but before the tap first runs are not missed. The
    /// first `subscribe()` on this consumer or any clone takes it.
    reserved: Option<ReservedReader<T>>,
    /// Stage profiling state (set by the spawn machinery for `.tap()` / `.link_to()`).
    #[cfg(feature = "observability")]
    profiling: Option<(Arc<crate::profiling::StageMetrics>, crate::profiling::Clock)>,
    // See Producer<T>: `fn() -> T` keeps Send/Sync independent of T.
    _phantom: PhantomData<fn() -> T>,
}

impl<T> Consumer<T>
where
    T: Send + Sync + 'static + Debug + Clone,
{
    /// Create a new consumer bound to a pre-resolved buffer handle.
    pub(crate) fn new(buffer: Arc<dyn DynBuffer<crate::Stamped<T>>>) -> Self {
        Self {
            buffer,
            reserved: None,
            #[cfg(feature = "observability")]
            profiling: None,
            _phantom: PhantomData,
        }
    }

    /// Takes a reader now, for the first [`subscribe()`](Self::subscribe) to
    /// return. Internal: called during `build()` for `.tap()` consumers.
    pub(crate) fn reserve_reader(&mut self) {
        self.reserved = Some(Arc::new(Mutex::new(Some(self.buffer.subscribe_boxed()))));
    }

    /// Attaches stage profiling state. Internal — called by the spawn machinery.
    #[cfg(feature = "observability")]
    pub(crate) fn set_profiling(
        &mut self,
        metrics: Arc<crate::profiling::StageMetrics>,
        clock: crate::profiling::Clock,
    ) {
        self.profiling = Some((metrics, clock));
    }

    /// Subscribe to updates for this record type.
    ///
    /// Returns a [`Reader<T>`](crate::buffer::Reader) that yields values as they
    /// are produced. Its `recv().await` is allocation-free.
    /// Infallible — the buffer is pre-resolved at `Consumer` construction.
    ///
    /// A reader starts where it subscribes; for a ring that means it sees
    /// only values written after this call. The exception is the consumer a
    /// `.tap()` receives: its reader was taken during `build()`, and the first
    /// `subscribe()` on that consumer or any of its clones returns it, so the
    /// tap sees every value written after `build()`. Later calls subscribe
    /// anew.
    ///
    /// On Embassy the reserved reader holds one of the buffer's fixed
    /// subscriber slots from `build()` on, even for a tap that only calls
    /// [`latest()`](Self::latest).
    pub fn subscribe(&self) -> crate::buffer::Reader<T> {
        let reader = self
            .reserved
            .as_ref()
            .and_then(take_reserved)
            .unwrap_or_else(|| self.buffer.subscribe_boxed());
        #[cfg(feature = "observability")]
        if let Some((metrics, clock)) = &self.profiling {
            return crate::buffer::Reader::new(Box::new(
                crate::profiling::ProfilingBufferReader::new(
                    reader,
                    metrics.clone(),
                    clock.clone(),
                ),
            ));
        }
        crate::buffer::Reader::new(reader)
    }

    /// Read the record's current value without subscribing.
    ///
    /// Returns a point-in-time snapshot of the buffer's current value, or `None`
    /// if no value has been produced yet or the buffer has no canonical latest
    /// value (such as [`BufferCfg::SpmcRing`](crate::buffer::BufferCfg::SpmcRing),
    /// which always returns `None`).
    ///
    /// Intended for gates and state checks rather than observing transitions:
    /// intermediate writes between calls are not observed, and calling
    /// `latest()` does not advance or affect any subscriber's
    /// [`Reader::recv()`](crate::buffer::Reader::recv) position.
    ///
    /// Non-blocking and infallible.
    pub fn latest(&self) -> Option<crate::Stamped<T>> {
        self.buffer.peek()
    }
}

impl<T> Clone for Consumer<T> {
    fn clone(&self) -> Self {
        Self {
            buffer: self.buffer.clone(),
            reserved: self.reserved.clone(),
            #[cfg(feature = "observability")]
            profiling: self.profiling.clone(),
            _phantom: PhantomData,
        }
    }
}
