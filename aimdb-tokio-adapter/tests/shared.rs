//! `.shared()`: a stage reads another record's current value through a
//! handle bound during `build()`, without being triggered by it (design 064
//! §2.2, §6.2).
//!
//! Each test writes before the runner starts or between triggers on rings,
//! so the order of outputs shows what triggered the stage; no sleeps.

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::graph::EdgeType;
use aimdb_core::{AimDb, AimDbBuilder, DbError, Name};
use aimdb_data_contracts::{Key, SchemaType, Shareable, ShareableExt};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use tokio::time::timeout;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Off,
    On,
}
impl SchemaType for Mode {
    const NAME: &'static str = "mode";
}
impl Shareable for Mode {}

const MODE: Key<Mode> = Key::new("s.mode");
const OTHER: Key<Mode> = Key::new("s.other");
const TICK: Name<u32> = Name::new("s.tick");
const OUT: Name<String> = Name::new("s.out");

const RING: BufferCfg = BufferCfg::SpmcRing { capacity: 16 };
const WAIT: Duration = Duration::from_secs(2);

fn builder() -> AimDbBuilder {
    AimDbBuilder::new().runtime(Arc::new(TokioAdapter))
}

/// A record as `.shared()` needs it: one current value, one writer.
fn state_record(b: &mut AimDbBuilder, key: Key<Mode>) {
    b.configure(key, |r| {
        r.buffer(BufferCfg::SingleLatest).single_writer();
    });
}

fn tick_record(b: &mut AimDbBuilder) {
    b.configure(TICK, |r| {
        r.buffer(RING);
    });
}

/// OUT: for each tick, "<tick> <mode>", reading MODE with `.shared()` in a
/// single-input transform.
fn transform_reading_mode(b: &mut AimDbBuilder) {
    b.configure(OUT, |r| {
        r.buffer(RING).transform(TICK, |t| {
            t.shared(MODE)
                .map(|tick, mode| Some(format!("{tick} {:?}", mode.latest().map(|m| m.value))))
        });
    });
}

/// OUT as [`transform_reading_mode`], as a join.
fn join_reading_mode(b: &mut AimDbBuilder) {
    b.configure(OUT, |r| {
        r.buffer(RING).transform_join(|j| {
            j.input(TICK)
                .shared(MODE)
                .on_triggers(|mut rx, out, mode| async move {
                    while let Ok(trigger) = rx.recv().await {
                        let tick = trigger.as_input::<u32>().copied().unwrap_or(0);
                        out.produce(format!("{tick} {:?}", mode.latest().map(|m| m.value)));
                    }
                })
        });
    });
}

async fn run(b: AimDbBuilder) -> AimDb {
    let (db, runner) = b.build().await.unwrap();
    tokio::spawn(runner.run());
    db
}

fn messages<T>(r: Result<T, DbError>) -> Vec<String> {
    match r {
        Err(DbError::InvalidConfiguration { errors }) => {
            errors.into_iter().map(|e| e.to_string()).collect()
        }
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("build succeeded"),
    }
}

/// `None` before the first write; then the newest value at each trigger.
/// Writes to the shared record alone produce nothing: the outputs follow
/// the ticks one to one.
async fn reads_current_value_without_trigger(wire: fn(&mut AimDbBuilder)) {
    let mut b = builder();
    state_record(&mut b, MODE);
    tick_record(&mut b);
    wire(&mut b);
    let db = run(b).await;
    let mode = db.producer(MODE).unwrap();
    let mut out = db.subscribe(OUT).unwrap();
    let mut next = async || timeout(WAIT, out.recv()).await.unwrap().unwrap().value;

    db.produce(TICK, 1).unwrap();
    assert_eq!(next().await, "1 None");

    mode.produce(Mode::On);
    db.produce(TICK, 2).unwrap();
    assert_eq!(next().await, "2 Some(On)");

    mode.produce(Mode::Off);
    mode.produce(Mode::On);
    mode.produce(Mode::Off);
    db.produce(TICK, 3).unwrap();
    assert_eq!(next().await, "3 Some(Off)");
}

#[tokio::test]
async fn a_transform_reads_the_current_value_and_is_not_triggered_by_it() {
    reads_current_value_without_trigger(transform_reading_mode).await;
}

#[tokio::test]
async fn a_join_reads_the_current_value_and_is_not_triggered_by_it() {
    reads_current_value_without_trigger(join_reading_mode).await;
}

#[tokio::test]
async fn a_stateful_transform_receives_the_handle_last() {
    let mut b = builder();
    state_record(&mut b, MODE);
    tick_record(&mut b);
    b.configure(OUT, |r| {
        r.buffer(RING).transform(TICK, |t| {
            t.shared(MODE)
                .with_state(0u32)
                .on_value(|tick, seen, mode| {
                    *seen += 1;
                    Some(format!(
                        "{tick} {:?} #{seen}",
                        mode.latest().map(|m| m.value)
                    ))
                })
        });
    });
    let db = run(b).await;
    let mut out = db.subscribe(OUT).unwrap();

    db.produce(TICK, 1).unwrap();
    db.producer(MODE).unwrap().produce(Mode::On);
    db.produce(TICK, 2).unwrap();
    let mut got = Vec::new();
    for _ in 0..2 {
        got.push(timeout(WAIT, out.recv()).await.unwrap().unwrap().value);
    }
    // The first tick may run before or after the write; the second sees it.
    assert!(
        got[0] == "1 None #1" || got[0] == "1 Some(On) #1",
        "{got:?}"
    );
    assert_eq!(got[1], "2 Some(On) #2");
}

/// Two keys of one type: each handle reads its own record, in declaration
/// order, and each read is its own graph edge.
#[tokio::test]
async fn two_keys_of_one_type_bind_to_their_own_records() {
    let mut b = builder();
    state_record(&mut b, MODE);
    state_record(&mut b, OTHER);
    tick_record(&mut b);
    b.configure(OUT, |r| {
        r.buffer(RING).transform(TICK, |t| {
            t.shared(MODE).shared(OTHER).map(|tick, (mode, other)| {
                Some(format!(
                    "{tick} {} {:?} {} {:?}",
                    mode.key(),
                    mode.latest().map(|m| m.value),
                    other.key(),
                    other.latest().map(|m| m.value)
                ))
            })
        });
    });
    const JOINED: Name<String> = Name::new("s.joined");
    b.configure(JOINED, |r| {
        r.buffer(RING).transform_join(|j| {
            j.input(TICK).shared(OTHER).shared(MODE).on_triggers(
                |mut rx, out, (other, mode)| async move {
                    while rx.recv().await.is_ok() {
                        out.produce(format!(
                            "{:?} {:?}",
                            other.latest().map(|m| m.value),
                            mode.latest().map(|m| m.value)
                        ));
                    }
                },
            )
        });
    });
    let (db, runner) = b.build().await.unwrap();

    let graph = db.inner().dependency_graph();
    assert_eq!(graph.node("s.out").unwrap().shared, ["s.mode", "s.other"]);
    assert_eq!(
        graph.node("s.joined").unwrap().shared,
        ["s.other", "s.mode"]
    );
    for (from, to) in [
        ("s.mode", "s.out"),
        ("s.other", "s.out"),
        ("s.other", "s.joined"),
        ("s.mode", "s.joined"),
    ] {
        let edges = graph
            .edges
            .iter()
            .filter(|e| {
                e.from.as_deref() == Some(from)
                    && e.to.as_deref() == Some(to)
                    && matches!(e.edge_type, EdgeType::Shared)
            })
            .count();
        assert_eq!(edges, 1, "{from} → {to}");
    }

    db.producer(MODE).unwrap().produce(Mode::On);
    db.producer(OTHER).unwrap().produce(Mode::Off);
    let mut out = db.subscribe(OUT).unwrap();
    let mut joined = db.subscribe(JOINED).unwrap();
    db.produce(TICK, 1).unwrap();
    tokio::spawn(runner.run());

    assert_eq!(
        timeout(WAIT, out.recv()).await.unwrap().unwrap().value,
        "1 s.mode Some(On) s.other Some(Off)"
    );
    assert_eq!(
        timeout(WAIT, joined.recv()).await.unwrap().unwrap().value,
        "Some(Off) Some(On)"
    );
}

/// A shared edge is not a trigger edge: reading state derived from the
/// stage's own output is no cycle. It is read skew, though: the state lags
/// behind the trigger it derives from, so `build()` rejects it for that.
#[tokio::test]
async fn reading_state_derived_from_its_own_output_is_read_skew_not_a_cycle() {
    const LEVEL: Name<u32> = Name::new("s.level");
    let mut b = builder();
    tick_record(&mut b);
    // MODE is derived from LEVEL; LEVEL's transform reads MODE.
    b.configure(MODE, |r| {
        r.buffer(BufferCfg::SingleLatest)
            .single_writer()
            .transform(LEVEL, |t| {
                t.map(|v| Some(if *v > 0 { Mode::On } else { Mode::Off }))
            });
    });
    b.configure(LEVEL, |r| {
        r.buffer(RING).transform(TICK, |t| {
            t.shared(MODE)
                .map(|tick, mode| Some(tick + u32::from(mode.latest().is_some())))
        });
    });
    let errors = messages(b.build().await);
    assert_eq!(
        errors,
        [
            "record 's.level': reads 's.tick' and 's.mode', both derived from 's.tick': \
          they can come from different writes of 's.tick' (read skew). Read one record \
          that holds both values, derived from 's.tick'"
        ]
    );
}

/// Two records derived from one root, read together with `.shared()`.
fn siblings(b: &mut AimDbBuilder) {
    const ROOT: Name<u32> = Name::new("s.root");
    b.configure(ROOT, |r| {
        r.buffer(BufferCfg::SingleLatest);
    });
    for key in [MODE, OTHER] {
        b.configure(key, |r| {
            r.buffer(BufferCfg::SingleLatest)
                .single_writer()
                .transform(ROOT, |t| {
                    t.map(|v| Some(if *v > 0 { Mode::On } else { Mode::Off }))
                });
        });
    }
    tick_record(b);
}

#[tokio::test]
async fn reading_two_siblings_with_shared_is_read_skew() {
    let mut b = builder();
    siblings(&mut b);
    b.configure(OUT, |r| {
        r.buffer(RING)
            .transform(TICK, |t| t.shared(MODE).shared(OTHER).map(|_, _| None));
    });
    let errors = messages(b.build().await);
    assert!(
        errors.iter().any(|e| e.starts_with(
            "record 's.out': reads 's.mode' and 's.other', both derived from 's.root'"
        ) && e.contains("(read skew)")),
        "{errors:?}"
    );
}

/// A join over the same siblings predates the check: it builds, with a
/// warning in the log.
#[tokio::test]
async fn a_join_over_siblings_still_builds() {
    let mut b = builder();
    siblings(&mut b);
    b.configure(OUT, |r| {
        r.buffer(RING).transform_join(|j| {
            j.input(MODE)
                .input(OTHER)
                .on_triggers(|mut rx, _out| async move { while rx.recv().await.is_ok() {} })
        });
    });
    let (db, _runner) = b.build().await.unwrap();
    let risks = db.inner().dependency_graph().read_skew_risks();
    assert_eq!(risks.len(), 1, "{risks:?}");
    assert!(!risks[0].via_shared);
}

#[tokio::test]
async fn a_shared_record_must_exist() {
    let mut b = builder();
    tick_record(&mut b);
    transform_reading_mode(&mut b);
    let errors = messages(b.build().await);
    assert!(
        errors.iter().any(|e| e.contains("s.out")
            && e.contains("reads 's.mode' with .shared(), but no such record is configured")),
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_shared_record_must_be_single_latest_and_single_writer() {
    let mut b = builder();
    b.configure(MODE, |r| {
        r.buffer(RING);
    });
    tick_record(&mut b);
    join_reading_mode(&mut b);
    let errors = messages(b.build().await);
    assert!(
        errors.iter().any(|e| e.contains(
            "reads 's.mode' with .shared(), but its buffer is spmc_ring, not single_latest \
             and it is not .single_writer()"
        )),
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_shared_record_must_have_one_writer() {
    let mut b = builder();
    b.configure(MODE, |r| {
        r.buffer(BufferCfg::SingleLatest);
    });
    tick_record(&mut b);
    transform_reading_mode(&mut b);
    let errors = messages(b.build().await);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("reads 's.mode' with .shared(), but it is not .single_writer()")),
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_shared_record_must_hold_the_type_read() {
    let mut b = builder();
    b.configure(Name::<u32>::new("s.mode"), |r| {
        r.buffer(BufferCfg::SingleLatest).single_writer();
    });
    tick_record(&mut b);
    transform_reading_mode(&mut b);
    let errors = messages(b.build().await);
    assert!(
        errors.iter().any(
            |e| e.contains("reads 's.mode' with .shared(), but it holds u32, not")
                && e.contains("Mode")
        ),
        "{errors:?}"
    );
}

/// `.buffer_cfg()` records buffer metadata only: `buffer_info()` reports
/// `single_latest`, but no buffer exists for a handle to bind to.
#[tokio::test]
async fn a_shared_record_must_have_a_buffer() {
    let mut b = builder();
    b.configure(MODE, |r| {
        r.buffer_cfg(BufferCfg::SingleLatest).single_writer();
    });
    tick_record(&mut b);
    transform_reading_mode(&mut b);
    let errors = messages(b.build().await);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("reads 's.mode' with .shared(), but it has no buffer")),
        "{errors:?}"
    );
}

#[tokio::test]
async fn source_and_tap_bind_their_own_shared_handles() {
    let mut b = builder();
    state_record(&mut b, MODE);
    state_record(&mut b, OTHER);
    let (tx, rx) = tokio::sync::oneshot::channel();
    b.configure(TICK, |r| {
        r.buffer(RING)
            .shared(MODE)
            .source(|_, out, mode| async move {
                if mode.latest().unwrap().value == Mode::On {
                    out.produce(7);
                }
            })
            .shared(OTHER)
            .tap(|_, mut events, other| async move {
                let tick = events.recv().await.unwrap().value;
                tx.send((tick, other.latest().unwrap().value)).unwrap();
            });
    });
    let (db, runner) = b.build().await.unwrap();
    let graph = db.inner().dependency_graph();
    let node = graph.node("s.tick").unwrap();
    assert_eq!(node.shared, ["s.mode"]);
    assert_eq!(node.taps, [["s.other"]]);
    let edges: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| matches!(e.edge_type, EdgeType::Shared) && e.to.as_deref() == Some("s.tick"))
        .map(|e| e.from.as_deref())
        .collect();
    assert_eq!(edges, [Some("s.mode")]);
    assert!(graph.edges.iter().any(|e| e.from.as_deref() == Some("s.other")
        && e.to.is_none()
        && matches!(&e.edge_type, EdgeType::TapShared { record, index: 0 } if record == "s.tick")));
    db.producer(MODE).unwrap().produce(Mode::On);
    db.producer(OTHER).unwrap().produce(Mode::Off);
    tokio::spawn(runner.run());
    assert_eq!(timeout(WAIT, rx).await.unwrap().unwrap(), (7, Mode::Off));
}

#[tokio::test]
async fn skew_is_checked_within_each_callback() {
    for separate_taps in [true, false] {
        let mut b = builder();
        state_record(&mut b, MODE);
        b.configure(OTHER, |r| {
            r.buffer(BufferCfg::SingleLatest)
                .single_writer()
                .transform(MODE, |t| t.map(|mode| Some(*mode)));
        });
        b.configure(TICK, |r| {
            r.buffer(RING);
            if separate_taps {
                r.shared(MODE)
                    .tap(|_, _, _| async {})
                    .shared(OTHER)
                    .tap(|_, _, _| async {});
            } else {
                r.shared(MODE).shared(OTHER).source(|_, _, (_, _)| async {});
            }
        });
        let result = b.build().await;
        if separate_taps {
            result.unwrap();
        } else {
            assert!(messages(result).iter().any(|e| e.contains("read skew")));
        }
    }
}

/// The gate from #581: the source pauses on MODE and the tap on TICK sends
/// only in the current MODE. The tap may see a tick produced under an older
/// MODE, which is what a gate wants, so the risk is reported but `build()`
/// succeeds.
#[tokio::test]
async fn a_tap_gating_on_its_records_state_builds_with_a_warning() {
    let mut b = builder();
    state_record(&mut b, MODE);
    b.configure(TICK, |r| {
        r.buffer(RING)
            .shared(MODE)
            .source(|_, _, _| async {})
            .shared(MODE)
            .tap(|_, _, _| async {});
    });
    let (db, _) = b.build().await.unwrap();
    let risks = db.inner().dependency_graph().read_skew_risks();
    assert_eq!(risks.len(), 1, "{risks:?}");
    assert_eq!(
        (risks[0].record.as_str(), risks[0].tap),
        ("s.tick", Some(0))
    );
    assert!(risks[0]
        .to_string()
        .starts_with("tap 0 reads 's.tick' and 's.mode'"));
}

/// A tap can sample MODE without making the observed TICK derive from MODE.
/// A downstream writer may therefore read both.
#[tokio::test]
async fn observer_inputs_do_not_become_writer_ancestors() {
    let mut b = builder();
    state_record(&mut b, MODE);
    b.configure(TICK, |r| {
        r.buffer(RING).shared(MODE).tap(|_, _, _| async {});
    });
    transform_reading_mode(&mut b);
    let (db, _) = b.build().await.unwrap();
    assert!(db.inner().dependency_graph().read_skew_risks().is_empty());
}
