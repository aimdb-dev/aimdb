use crate::transform::events::{report, TransformEvent};

use core::any::{type_name, TypeId};
use core::fmt::Debug;
use core::marker::PhantomData;

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec,
};

use crate::record_id::TypedKey;
use crate::transform::{
    CollectedTransform, OnLag, PushShared, Shared, SharedDecls, TransformDescriptor,
    TransformProfiling,
};

// ============================================================================
// TransformBuilder → TransformPipeline
// ============================================================================

/// Configures a single-input transform pipeline.
///
/// Created by `RecordRegistrar::transform()`. Use `.map()` for stateless
/// transforms or `.with_state()` for stateful transforms.
pub struct TransformBuilder<I, O> {
    input_key: String,
    _phantom: PhantomData<(I, O)>,
}

impl<I, O> TransformBuilder<I, O>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
{
    pub(crate) fn new(input_key: String) -> Self {
        Self {
            input_key,
            _phantom: PhantomData,
        }
    }

    /// Stateless 1:1 map. Returning `None` skips output for this input value.
    pub fn map<F>(self, f: F) -> TransformPipeline<I, O>
    where
        F: Fn(&I) -> Option<O> + Send + Sync + 'static,
    {
        TransformPipeline {
            input_key: self.input_key,
            on_lag: OnLag::default(),
            spawn_factory: Box::new(move |input_key, on_lag| {
                let transform_fn = move |val: &I, _state: &mut (), _: &()| f(val);
                create_single_transform_descriptor::<I, O, (), ()>(
                    input_key,
                    on_lag,
                    (),
                    SharedDecls::none(),
                    transform_fn,
                )
            }),
            _phantom_i: PhantomData,
        }
    }

    /// Begin configuring a stateful transform. `S` is the user-defined state type.
    pub fn with_state<S: Send + Sync + 'static>(
        self,
        initial: S,
    ) -> StatefulTransformBuilder<I, O, S> {
        StatefulTransformBuilder {
            input_key: self.input_key,
            initial_state: initial,
            _phantom: PhantomData,
        }
    }

    /// Declares a record read with `.shared()`. Use `ShareableExt::shared`
    /// from `aimdb-data-contracts`, which admits only keys that declare a
    /// `Shareable` contract.
    #[doc(hidden)]
    pub fn __shared<K>(self, key: K) -> SharedTransformBuilder<I, O, Shared<K::Contract>>
    where
        K: TypedKey,
    {
        SharedTransformBuilder {
            input_key: self.input_key,
            shared: SharedDecls::none().push(key),
            _phantom: PhantomData,
        }
    }
}

/// A single-input transform that reads records with `.shared()`.
///
/// `H` is the handles it receives: `Shared<A>` for one declaration, a tuple
/// in declaration order for several. They are bound during `build()`; only
/// the input triggers the transform.
pub struct SharedTransformBuilder<I, O, H> {
    input_key: String,
    shared: SharedDecls<H>,
    _phantom: PhantomData<(I, O)>,
}

impl<I, O, H> SharedTransformBuilder<I, O, H>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    H: Send + Sync + 'static,
{
    /// Declares one more record read with `.shared()`; see
    /// [`TransformBuilder::__shared`].
    #[doc(hidden)]
    pub fn __shared<K>(self, key: K) -> SharedTransformBuilder<I, O, H::Out>
    where
        K: TypedKey,
        H: PushShared<K::Contract>,
    {
        SharedTransformBuilder {
            input_key: self.input_key,
            shared: self.shared.push(key),
            _phantom: PhantomData,
        }
    }

    /// Stateless 1:1 map; the handles are the last argument. Returning
    /// `None` skips output for this input value.
    pub fn map<F>(self, f: F) -> TransformPipeline<I, O>
    where
        F: Fn(&I, &H) -> Option<O> + Send + Sync + 'static,
    {
        let shared = self.shared;
        TransformPipeline {
            input_key: self.input_key,
            on_lag: OnLag::default(),
            spawn_factory: Box::new(move |input_key, on_lag| {
                let transform_fn = move |val: &I, _state: &mut (), h: &H| f(val, h);
                create_single_transform_descriptor::<I, O, (), H>(
                    input_key,
                    on_lag,
                    (),
                    shared,
                    transform_fn,
                )
            }),
            _phantom_i: PhantomData,
        }
    }

    /// Begin configuring a stateful transform. `S` is the user-defined state type.
    pub fn with_state<S: Send + Sync + 'static>(
        self,
        initial: S,
    ) -> SharedStatefulTransformBuilder<I, O, S, H> {
        SharedStatefulTransformBuilder {
            input_key: self.input_key,
            initial_state: initial,
            shared: self.shared,
            _phantom: PhantomData,
        }
    }
}

/// A stateful single-input transform that reads records with `.shared()`.
pub struct SharedStatefulTransformBuilder<I, O, S, H> {
    input_key: String,
    initial_state: S,
    shared: SharedDecls<H>,
    _phantom: PhantomData<(I, O)>,
}

impl<I, O, S, H> SharedStatefulTransformBuilder<I, O, S, H>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    S: Send + Sync + 'static,
    H: Send + Sync + 'static,
{
    /// Called for each input value with mutable state; the handles are the
    /// last argument. Returns optional output.
    pub fn on_value<F>(self, f: F) -> TransformPipeline<I, O>
    where
        F: Fn(&I, &mut S, &H) -> Option<O> + Send + Sync + 'static,
    {
        let initial = self.initial_state;
        let shared = self.shared;
        TransformPipeline {
            input_key: self.input_key,
            on_lag: OnLag::default(),
            spawn_factory: Box::new(move |input_key, on_lag| {
                create_single_transform_descriptor::<I, O, S, H>(
                    input_key, on_lag, initial, shared, f,
                )
            }),
            _phantom_i: PhantomData,
        }
    }
}

/// Intermediate builder for stateful single-input transforms.
pub struct StatefulTransformBuilder<I, O, S> {
    input_key: String,
    initial_state: S,
    _phantom: PhantomData<(I, O)>,
}

impl<I, O, S> StatefulTransformBuilder<I, O, S>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    S: Send + Sync + 'static,
{
    /// Called for each input value. Receives mutable state, returns optional output.
    pub fn on_value<F>(self, f: F) -> TransformPipeline<I, O>
    where
        F: Fn(&I, &mut S) -> Option<O> + Send + Sync + 'static,
    {
        let initial = self.initial_state;
        TransformPipeline {
            input_key: self.input_key,
            on_lag: OnLag::default(),
            spawn_factory: Box::new(move |input_key, on_lag| {
                let transform_fn = move |val: &I, state: &mut S, _: &()| f(val, state);
                create_single_transform_descriptor::<I, O, S, ()>(
                    input_key,
                    on_lag,
                    initial,
                    SharedDecls::none(),
                    transform_fn,
                )
            }),
            _phantom_i: PhantomData,
        }
    }
}

/// Completed single-input transform pipeline, ready to be stored in `TypedRecord`.
pub struct TransformPipeline<I, O: Send + Sync + Clone + Debug + 'static> {
    pub(crate) input_key: String,
    pub(crate) on_lag: OnLag,
    #[allow(clippy::type_complexity)]
    pub(crate) spawn_factory:
        Box<dyn FnOnce(String, OnLag) -> TransformDescriptor<O> + Send + Sync>,
    pub(crate) _phantom_i: PhantomData<I>,
}

impl<I, O> TransformPipeline<I, O>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
{
    /// What to do when the input reader reports lag. Default:
    /// [`OnLag::Skip`].
    ///
    /// ```rust,ignore
    /// // A device command derived from a command ring: a lost command must
    /// // not go unnoticed.
    /// reg.transform(CTL_CMD, |t| t.map(cmd_of).on_lag(OnLag::Stop));
    /// ```
    pub fn on_lag(mut self, policy: OnLag) -> Self {
        self.on_lag = policy;
        self
    }

    pub(crate) fn into_descriptor(self) -> TransformDescriptor<O> {
        (self.spawn_factory)(self.input_key, self.on_lag)
    }
}

fn create_single_transform_descriptor<I, O, S, H>(
    input_key: String,
    on_lag: OnLag,
    initial_state: S,
    shared: SharedDecls<H>,
    transform_fn: impl Fn(&I, &mut S, &H) -> Option<O> + Send + Sync + 'static,
) -> TransformDescriptor<O>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    S: Send + Sync + 'static,
    H: Send + Sync + 'static,
{
    let input_key_clone = input_key.clone();
    let input_keys = vec![input_key];
    let (shared, bind) = shared.into_parts();

    TransformDescriptor {
        input_keys,
        input_types: vec![(TypeId::of::<I>(), type_name::<I>())],
        shared,
        build_fn: Box::new(move |producer, db, output_key, profiling| {
            // Subscribe and bind now, during `build()`: a ring reader taken on
            // the task's first poll would miss values written before it.
            let input = subscribe_input::<I>(&db, &input_key_clone);
            let task_future: crate::typed_record::BoxFuture<'static, ()> = match bind(&db) {
                Ok(handles) => Box::pin(run_single_transform::<I, O, S>(
                    input,
                    input_key_clone,
                    output_key.to_string(),
                    producer,
                    initial_state,
                    move |val: &I, state: &mut S| transform_fn(val, state, &handles),
                    on_lag,
                    profiling,
                )),
                Err(_e) => {
                    report(TransformEvent::SharedResolutionFailed {
                        output: output_key,
                        error: &_e,
                    });
                    Box::pin(async {})
                }
            };
            CollectedTransform {
                task_future,
                fanin_futures: alloc::vec::Vec::new(),
            }
        }),
    }
}

/// Resolves a transform input and subscribes to it. Called during `build()`.
pub(crate) fn subscribe_input<I>(
    db: &crate::AimDb,
    input_key: &str,
) -> crate::DbResult<crate::buffer::Reader<I>>
where
    I: Send + Sync + Clone + Debug + 'static,
{
    db.consumer_dyn::<I>(input_key)
        .map(|consumer| consumer.subscribe())
}

// ============================================================================
// Transform Task Runner
// ============================================================================

// One caller (the descriptor) plus tests; a struct would only rename the list.
#[allow(unused_variables, clippy::too_many_arguments)]
pub(crate) async fn run_single_transform<I, O, S>(
    input: crate::DbResult<crate::buffer::Reader<I>>,
    input_key: String,
    output_key: String,
    producer: crate::Producer<O>,
    mut state: S,
    transform_fn: impl Fn(&I, &mut S) -> Option<O> + Send + Sync + 'static,
    on_lag: OnLag,
    profiling: TransformProfiling,
) where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    S: Send + 'static,
{
    // `Producer<O>` no longer exposes a `.key()` accessor — the
    // output key is threaded in by the transform descriptor so diagnostics
    // remain unambiguous when multiple records share type `O`.
    log_info!("🔄 Transform started: '{}' → '{}'", input_key, output_key);

    let mut reader = match input {
        Ok(reader) => reader,
        Err(_e) => {
            report(TransformEvent::ConsumerResolutionFailed {
                input: &input_key,
                output: &output_key,
                error: &_e,
            });
            return;
        }
    };
    log_debug!(
        "✅ Transform '{}' → '{}' subscribed, entering event loop",
        input_key,
        output_key
    );

    loop {
        // The input's write metadata stays here: the output is a new write
        // and gets its own (design 058 §4.4).
        match reader.recv().await.map(crate::Stamped::into_value) {
            Ok(input_value) => {
                #[cfg(feature = "observability")]
                {
                    let started_ns = profiling.as_ref().map(|(_, clock)| clock());
                    let output_value = transform_fn(&input_value, &mut state);
                    if let (Some((metrics, clock)), Some(started_ns)) = (&profiling, started_ns) {
                        metrics.record(clock().saturating_sub(started_ns));
                    }
                    if let Some(output_value) = output_value {
                        producer.produce(output_value);
                    }
                }
                #[cfg(not(feature = "observability"))]
                {
                    if let Some(output_value) = transform_fn(&input_value, &mut state) {
                        producer.produce(output_value);
                    }
                }
            }
            Err(crate::DbError::BufferLagged { .. }) => match on_lag {
                OnLag::Skip => {
                    report(TransformEvent::Lagged {
                        input: &input_key,
                        output: &output_key,
                    });
                    continue;
                }
                OnLag::Stop => {
                    report(TransformEvent::LaggedStop {
                        input: &input_key,
                        output: &output_key,
                    });
                    break;
                }
            },
            Err(_) => {
                report(TransformEvent::InputClosed {
                    input: &input_key,
                    output: &output_key,
                });
                break;
            }
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod event_tests {
    use super::*;
    use alloc::sync::Arc;
    #[tokio::test]
    async fn missing_input_reports_a_typed_fatal_event() {
        let key_output_1 = crate::Name::<u32>::new("output");
        let mut builder = crate::AimDbBuilder::new()
            .runtime(Arc::new(crate::executor::test_support::NoopRuntimeOps));
        builder.configure(key_output_1, |_| {});
        let (db, _runner) = builder.build().await.unwrap();
        let producer = db.producer(key_output_1).unwrap();
        let seen = Arc::new(core::sync::atomic::AtomicBool::new(false));
        let observer = {
            let seen = seen.clone();
            Arc::new(move |event: &TransformEvent<'_>| match event {
                TransformEvent::ConsumerResolutionFailed {
                    input,
                    output,
                    error,
                } => {
                    assert_eq!((*input, *output), ("missing", "output"));
                    assert!(matches!(error, crate::DbError::RecordKeyNotFound { .. }));
                    seen.store(true, core::sync::atomic::Ordering::Relaxed);
                }
                other => panic!("unexpected {other:?}"),
            })
        };
        super::super::events::capture::future(
            observer,
            run_single_transform::<u32, u32, ()>(
                subscribe_input::<u32>(&db, "missing"),
                "missing".into(),
                "output".into(),
                producer,
                (),
                |_, _| None,
                OnLag::Skip,
                #[cfg(feature = "observability")]
                None,
                #[cfg(not(feature = "observability"))]
                (),
            ),
        )
        .await;
        assert!(seen.load(core::sync::atomic::Ordering::Relaxed));
    }

    /// A reader that returns a fixed script, then reports the buffer closed.
    struct Scripted(std::collections::VecDeque<crate::DbResult<crate::Stamped<u32>>>);

    impl crate::buffer::BufferReader<crate::Stamped<u32>> for Scripted {
        fn poll_recv(
            &mut self,
            _cx: &mut core::task::Context<'_>,
        ) -> core::task::Poll<crate::DbResult<crate::Stamped<u32>>> {
            core::task::Poll::Ready(self.try_recv())
        }
        fn try_recv(&mut self) -> crate::DbResult<crate::Stamped<u32>> {
            self.0
                .pop_front()
                .unwrap_or(Err(crate::DbError::BufferClosed {
                    buffer_name: "scripted".into(),
                }))
        }
    }

    /// What a ring of capacity two shows a reader after five writes it did
    /// not poll for: lag, then the two values still held. `6` stands for a
    /// later write.
    fn overflowed_ring() -> crate::buffer::Reader<u32> {
        let value = |v: u32| {
            Ok(crate::Stamped::new(
                v,
                crate::WriteMetadata::new(crate::Stamp::from_nanos(v as u64)),
            ))
        };
        crate::buffer::Reader::new(Box::new(Scripted(
            [
                Err(crate::DbError::BufferLagged {
                    lag_count: 3,
                    buffer_name: "ring".into(),
                }),
                value(4),
                value(5),
                value(6),
            ]
            .into(),
        )))
    }

    /// Runs a transform with `on_lag` over [`overflowed_ring`]; returns the
    /// events it reported and the input values it processed.
    async fn run_with(on_lag: OnLag) -> (std::vec::Vec<&'static str>, std::vec::Vec<u32>) {
        use std::sync::Mutex;
        let key = crate::Name::<u32>::new("output");
        let mut builder = crate::AimDbBuilder::new()
            .runtime(Arc::new(crate::executor::test_support::NoopRuntimeOps));
        builder.configure(key, |_| {});
        let (db, _runner) = builder.build().await.unwrap();
        let producer = db.producer(key).unwrap();

        let events = Arc::new(Mutex::new(std::vec::Vec::new()));
        let processed = Arc::new(Mutex::new(std::vec::Vec::new()));
        let observer = {
            let events = events.clone();
            Arc::new(move |event: &TransformEvent<'_>| {
                events.lock().unwrap().push(match event {
                    TransformEvent::Lagged { .. } => "Lagged",
                    TransformEvent::LaggedStop { .. } => "LaggedStop",
                    TransformEvent::InputClosed { .. } => "InputClosed",
                    other => panic!("unexpected {other:?}"),
                })
            })
        };
        let seen = processed.clone();
        let transform_fn = move |v: &u32, _: &mut ()| {
            seen.lock().unwrap().push(*v);
            None
        };
        super::super::events::capture::future(
            observer,
            run_single_transform::<u32, u32, ()>(
                Ok(overflowed_ring()),
                "ring".into(),
                "output".into(),
                producer,
                (),
                transform_fn,
                on_lag,
                #[cfg(feature = "observability")]
                None,
                #[cfg(not(feature = "observability"))]
                (),
            ),
        )
        .await;
        let events = events.lock().unwrap().clone();
        let processed = processed.lock().unwrap().clone();
        (events, processed)
    }

    #[test]
    fn skip_is_the_default() {
        assert_eq!(OnLag::default(), OnLag::Skip);
        let pipeline = TransformBuilder::<u32, u32>::new("in".into()).map(|v| Some(*v));
        assert_eq!(pipeline.on_lag, OnLag::Skip);
        assert_eq!(pipeline.on_lag(OnLag::Stop).on_lag, OnLag::Stop);
    }

    #[tokio::test]
    async fn skip_reports_lag_and_goes_on_in_order() {
        // The default is whatever a pipeline gets without `.on_lag()`.
        let default = TransformBuilder::<u32, u32>::new("in".into())
            .map(|v| Some(*v))
            .on_lag;
        for on_lag in [default, OnLag::Skip] {
            let (events, processed) = run_with(on_lag).await;
            assert_eq!(events, ["Lagged", "InputClosed"], "{on_lag:?}");
            assert_eq!(processed, [4, 5, 6], "{on_lag:?}");
        }
    }

    #[tokio::test]
    async fn stop_reports_lagged_stop_once_and_ends() {
        let (events, processed) = run_with(OnLag::Stop).await;
        assert_eq!(events, ["LaggedStop"]);
        assert!(
            processed.is_empty(),
            "neither the retained values nor a later write"
        );
    }
}
