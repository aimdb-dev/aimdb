use crate::transform::events::{report, TransformEvent};

use core::any::{type_name, TypeId};
use core::fmt::Debug;
use core::marker::PhantomData;

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec,
};

use crate::transform::{CollectedTransform, TransformDescriptor, TransformProfiling};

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
            spawn_factory: Box::new(move |input_key| {
                let transform_fn = move |val: &I, _state: &mut ()| f(val);
                create_single_transform_descriptor::<I, O, ()>(input_key, (), transform_fn)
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
            spawn_factory: Box::new(move |input_key| {
                create_single_transform_descriptor::<I, O, S>(input_key, initial, f)
            }),
            _phantom_i: PhantomData,
        }
    }
}

/// Completed single-input transform pipeline, ready to be stored in `TypedRecord`.
pub struct TransformPipeline<I, O: Send + Sync + Clone + Debug + 'static> {
    pub(crate) input_key: String,
    pub(crate) spawn_factory: Box<dyn FnOnce(String) -> TransformDescriptor<O> + Send + Sync>,
    pub(crate) _phantom_i: PhantomData<I>,
}

impl<I, O> TransformPipeline<I, O>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
{
    pub(crate) fn into_descriptor(self) -> TransformDescriptor<O> {
        (self.spawn_factory)(self.input_key)
    }
}

fn create_single_transform_descriptor<I, O, S>(
    input_key: String,
    initial_state: S,
    transform_fn: impl Fn(&I, &mut S) -> Option<O> + Send + Sync + 'static,
) -> TransformDescriptor<O>
where
    I: Send + Sync + Clone + Debug + 'static,
    O: Send + Sync + Clone + Debug + 'static,
    S: Send + Sync + 'static,
{
    let input_key_clone = input_key.clone();
    let input_keys = vec![input_key];

    TransformDescriptor {
        input_keys,
        input_types: vec![(TypeId::of::<I>(), type_name::<I>())],
        build_fn: Box::new(
            move |producer, db, output_key, profiling| CollectedTransform {
                // Subscribe now, during `build()`: a ring reader taken on the
                // task's first poll would miss values written before it.
                task_future: Box::pin(run_single_transform::<I, O, S>(
                    subscribe_input::<I>(&db, &input_key_clone),
                    input_key_clone,
                    output_key.to_string(),
                    producer,
                    initial_state,
                    transform_fn,
                    profiling,
                )),
                fanin_futures: alloc::vec::Vec::new(),
            },
        ),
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

#[allow(unused_variables)]
pub(crate) async fn run_single_transform<I, O, S>(
    input: crate::DbResult<crate::buffer::Reader<I>>,
    input_key: String,
    output_key: String,
    producer: crate::Producer<O>,
    mut state: S,
    transform_fn: impl Fn(&I, &mut S) -> Option<O> + Send + Sync + 'static,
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
            Err(crate::DbError::BufferLagged { .. }) => {
                report(TransformEvent::Lagged {
                    input: &input_key,
                    output: &output_key,
                });
                continue;
            }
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
                #[cfg(feature = "observability")]
                None,
                #[cfg(not(feature = "observability"))]
                (),
            ),
        )
        .await;
        assert!(seen.load(core::sync::atomic::Ordering::Relaxed));
    }
}
