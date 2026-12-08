//! A command ring with a state projection and a device command derived
//! from it (design 064 §2.4, §3.3): the device command sees every command,
//! the projection only the newest.
//!
//! Writes before the runner starts and before any `SingleLatest` read, so
//! the outcome needs no sleeps. Ordering before the runner and `OnLag` have
//! their own tests (`build_time_subscription.rs`, `transform_on_lag.rs`).

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{AimDbBuilder, Name, OnLag};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use tokio::time::timeout;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    Aborting(u32),
    /// The last command, so a reader knows the state has caught up.
    Done,
}

const CTL_CMD: Name<Phase> = Name::new("ctl.cmd");
const STATE: Name<Phase> = Name::new("sys.state");
const ABORT: Name<u32> = Name::new("job.abort");

const WAIT: Duration = Duration::from_secs(2);

/// The first prototype lost an abort by deriving it from the state. Here
/// every abort is followed at once by `Idle`: the device command derived
/// from the ring gets all 30, in order; a reader of the state sees where
/// the system is now and skips the aborts in between.
#[tokio::test]
async fn device_commands_see_every_command_the_state_only_the_newest() {
    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    b.configure(CTL_CMD, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 64 })
            .single_writer();
    });
    b.configure(STATE, |r| {
        r.buffer(BufferCfg::SingleLatest)
            .single_writer()
            .transform(CTL_CMD, |t| t.map(|p| Some(*p)));
    });
    b.configure(ABORT, |r| {
        r.buffer(BufferCfg::SpmcRing { capacity: 64 })
            .transform(CTL_CMD, |t| {
                t.map(|p| match p {
                    Phase::Aborting(job) => Some(*job),
                    Phase::Idle | Phase::Done => None,
                })
                .on_lag(OnLag::Stop)
            });
    });
    let (db, runner) = b.build().await.unwrap();
    let mut state = db.subscribe(STATE).unwrap();
    let mut aborts = db.subscribe(ABORT).unwrap();

    let cmd = db.producer(CTL_CMD).unwrap();
    for job in 0..30 {
        cmd.produce(Phase::Aborting(job));
        cmd.produce(Phase::Idle);
    }
    cmd.produce(Phase::Done);
    tokio::spawn(runner.run());

    let mut got = Vec::new();
    for _ in 0..30 {
        got.push(timeout(WAIT, aborts.recv()).await.unwrap().unwrap().value);
    }
    assert_eq!(got, (0..30).collect::<Vec<_>>(), "every abort, in order");

    // Read the state until it reaches the last command.
    let mut seen = Vec::new();
    while seen.last() != Some(&Phase::Done) {
        seen.push(timeout(WAIT, state.recv()).await.unwrap().unwrap().value);
    }
    let aborts_seen = seen
        .iter()
        .filter(|p| matches!(p, Phase::Aborting(_)))
        .count();
    assert!(
        aborts_seen < 30,
        "the state reader saw every abort: {seen:?}"
    );
}
