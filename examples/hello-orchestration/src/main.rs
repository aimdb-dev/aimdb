//! Orchestration with AimDB records (design 064): a dosing pump must be
//! primed before it doses.
//!
//! The orchestrator primes the pump, retries when no acknowledgement arrives
//! in time, and then makes the system `Ready`. Dose requests are rejected
//! until it does.
//!
//! ```text
//! orchestrator ──► ctl.cmd ──┬──► sys.state   (SingleLatest, Shareable)   Priming | Ready | Fault
//!                  (ring)    └──► pump.cmd    (ring, OnLag::Stop)         Prime
//!                                    └──► pump.primed (ring)              simulated pump: acknowledgement
//! dose.request (ring) ──► dose.result (ring), reads sys.state with .shared()
//! ```
//!
//! Run: `cargo run -p hello-orchestration`

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{
    AimDb, AimDbBuilder, Deadline, Name, OnLag, Producer, Reader, RuntimeContext, WaitSet, Waited,
};
use aimdb_data_contracts::{Key, SchemaType, Shareable, ShareableExt};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};

// ── Records ────────────────────────────────────────────────────────────────

/// The orchestrator's private phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Priming { attempt: u32 },
    Ready,
    Fault,
}

/// One command per phase entered: the only record the orchestrator writes.
#[derive(Clone, Copy, Debug)]
struct Command {
    #[allow(dead_code)] // names the command; this example reads only the phase
    step: u32,
    phase: Phase,
}

/// The public state other stages read. A level, not an event (§2.4).
/// `Shareable`: other stages may read it with `.shared()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Shareable)]
enum SysState {
    Priming,
    Ready,
    Fault,
}
impl SchemaType for SysState {
    const NAME: &'static str = "sys_state";
}

/// A device command. The attempt lets the reply name the request it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PumpCmd {
    Prime { attempt: u32 },
}

/// The pump's reply to `Prime`.
#[derive(Clone, Copy, Debug)]
struct Primed {
    attempt: u32,
}

#[derive(Clone, Copy, Debug)]
struct DoseRequest {
    id: u32,
    ml: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rejected {
    NoState,
    NotReady(SysState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoseResult {
    Dosed { id: u32, ml: u32 },
    Rejected { id: u32, reason: Rejected },
}

const CTL_CMD: Name<Command> = Name::new("ctl.cmd");
const SYS_STATE: Key<SysState> = Key::new("sys.state");
const PUMP_CMD: Name<PumpCmd> = Name::new("pump.cmd");
const PUMP_PRIMED: Name<Primed> = Name::new("pump.primed");
const DOSE_REQUEST: Name<DoseRequest> = Name::new("dose.request");
const DOSE_RESULT: Name<DoseResult> = Name::new("dose.result");

const RING: BufferCfg = BufferCfg::SpmcRing { capacity: 16 };

// ── Policy: pure functions ─────────────────────────────────────────────────

/// What the orchestrator waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Primed { attempt: u32 },
    Timeout,
    InputFault,
}

const MAX_ATTEMPTS: u32 = 3;

/// The next phase for an event, or `None` to stay.
fn next(phase: Phase, event: Event) -> Option<Phase> {
    match (phase, event) {
        (Phase::Priming { attempt }, Event::Primed { attempt: a }) if a == attempt => {
            Some(Phase::Ready)
        }
        // A late reply to an earlier attempt.
        (Phase::Priming { .. }, Event::Primed { .. }) => None,
        (Phase::Priming { attempt }, Event::Timeout) if attempt < MAX_ATTEMPTS => {
            Some(Phase::Priming {
                attempt: attempt + 1,
            })
        }
        (Phase::Priming { .. }, Event::Timeout | Event::InputFault) => Some(Phase::Fault),
        (Phase::Ready | Phase::Fault, _) => None,
    }
}

fn timeout(phase: Phase) -> Option<Duration> {
    match phase {
        Phase::Priming { .. } => Some(Duration::from_millis(300)),
        Phase::Ready | Phase::Fault => None,
    }
}

/// The public state of a phase: derived, never written by the orchestrator.
fn state_of(phase: Phase) -> SysState {
    match phase {
        Phase::Priming { .. } => SysState::Priming,
        Phase::Ready => SysState::Ready,
        Phase::Fault => SysState::Fault,
    }
}

/// The device command a phase issues when it is entered, if any.
fn cmd_of(phase: Phase) -> Option<PumpCmd> {
    match phase {
        Phase::Priming { attempt } => Some(PumpCmd::Prime { attempt }),
        Phase::Ready | Phase::Fault => None,
    }
}

/// Whether a dose may run in this state. `None`: nothing written yet.
fn admit(state: Option<SysState>) -> Result<(), Rejected> {
    match state {
        Some(SysState::Ready) => Ok(()),
        Some(s) => Err(Rejected::NotReady(s)),
        None => Err(Rejected::NoState),
    }
}

// ── Wiring ─────────────────────────────────────────────────────────────────

fn register(b: &mut AimDbBuilder) {
    b.configure(CTL_CMD, |r| {
        r.buffer(RING).single_writer();
    });
    // The public state: a projection of the command ring.
    b.configure(SYS_STATE, |r| {
        r.buffer(BufferCfg::SingleLatest)
            .single_writer()
            .transform(CTL_CMD, |t| t.map(|c| Some(state_of(c.phase))));
    });
    // Device commands: every one must arrive, so a lag stops the transform.
    b.configure(PUMP_CMD, |r| {
        r.buffer(RING)
            .transform(CTL_CMD, |t| t.map(|c| cmd_of(c.phase)).on_lag(OnLag::Stop));
    });
    // The simulated pump: it misses the first prime, then acknowledges.
    b.configure(PUMP_PRIMED, |r| {
        r.buffer(RING).transform(PUMP_CMD, |t| {
            t.with_state(0u32).on_value(|cmd, seen| {
                *seen += 1;
                let PumpCmd::Prime { attempt } = *cmd;
                (*seen > 1).then_some(Primed { attempt })
            })
        });
    });
    b.configure(DOSE_REQUEST, |r| {
        r.buffer(RING);
    });
    // A state-aware task: triggered by requests only, reads the state.
    b.configure(DOSE_RESULT, |r| {
        r.buffer(RING).transform(DOSE_REQUEST, |t| {
            t.shared(SYS_STATE).map(|req, state| {
                let id = req.id;
                Some(match admit(state.latest().map(|s| s.value)) {
                    Ok(()) => DoseResult::Dosed { id, ml: req.ml },
                    Err(reason) => DoseResult::Rejected { id, reason },
                })
            })
        });
    });
}

// ── Orchestrator ───────────────────────────────────────────────────────────

/// Reads: `pump.primed`. Writes: `ctl.cmd`.
///
/// [`start`](Self::start) enters the first phase; [`run`](Self::run) waits
/// and moves on. A real orchestrator calls both at once. The demo does
/// something in between: until `run`, no deadline exists and the phase
/// cannot change.
struct Orchestrator {
    ctx: RuntimeContext,
    cmds: Producer<Command>,
    inputs: WaitSet<Event>,
    step: u32,
    phase: Phase,
}

impl Orchestrator {
    /// Enters the first phase.
    fn start(ctx: RuntimeContext, cmds: Producer<Command>, primed: Reader<Primed>) -> Self {
        let inputs = WaitSet::new().on(primed, |r| {
            Some(match r {
                Ok(v) => Event::Primed {
                    attempt: v.value.attempt,
                },
                Err(_) => Event::InputFault, // lag or closed
            })
        });
        let mut o = Self {
            ctx,
            cmds,
            inputs,
            step: 0,
            phase: Phase::Priming { attempt: 1 },
        };
        o.enter(o.phase);
        o
    }

    /// One write per phase entered; the state and the device command follow
    /// from it.
    fn enter(&mut self, phase: Phase) {
        println!("orchestrator: {phase:?}");
        self.step += 1;
        self.phase = phase;
        self.cmds.produce(Command {
            step: self.step,
            phase,
        });
    }

    /// Waits for events and deadlines until the phase settles; returns it.
    ///
    /// A real orchestrator keeps waiting in `Ready`, for example for a pump
    /// fault; this one returns so the example ends.
    async fn run(mut self) -> Phase {
        while !matches!(self.phase, Phase::Ready | Phase::Fault) {
            // One deadline per phase entered.
            let mut deadline = Deadline::new(&self.ctx, timeout(self.phase));
            let next_phase = loop {
                let event = match self.inputs.wait(&mut deadline).await {
                    Waited::Event(e) => e,
                    Waited::Timeout => Event::Timeout,
                    Waited::Closed => Event::InputFault,
                };
                println!("orchestrator:   {event:?}");
                if let Some(p) = next(self.phase, event) {
                    break p;
                }
            };
            // `deadline` drops here: leaving the phase cancels its timeout.
            self.enter(next_phase);
        }
        self.phase
    }
}

// ── Demo ───────────────────────────────────────────────────────────────────

/// Waits until `sys.state` reads `want`.
async fn state_becomes(state: &mut Reader<SysState>, want: SysState) {
    while state.recv().await.expect("sys.state closed").value != want {}
}

async fn dose(db: &AimDb, results: &mut Reader<DoseResult>, id: u32) {
    db.produce(DOSE_REQUEST, DoseRequest { id, ml: 5 }).unwrap();
    let result = results.recv().await.expect("dose.result closed").value;
    println!("dose #{id}: {result:?}");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== hello-orchestration: prime a pump, then dose ===\n");

    let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter::new()?));
    register(&mut b);
    let (db, runner) = b.build().await?;
    tokio::spawn(runner.run());

    // Take every handle before the orchestrator starts, so nothing is missed.
    let mut state = db.subscribe(SYS_STATE)?;
    let mut results = db.subscribe(DOSE_RESULT)?;
    let orchestrator = Orchestrator::start(
        db.runtime_ctx(),
        db.producer(CTL_CMD)?,
        db.subscribe(PUMP_PRIMED)?,
    );

    // The pump ignores the first prime and no deadline runs before `run`:
    // the state stays `Priming` until dose #1 has been answered.
    state_becomes(&mut state, SysState::Priming).await;
    dose(&db, &mut results, 1).await;

    let settled = orchestrator.run().await;
    state_becomes(&mut state, state_of(settled)).await;
    dose(&db, &mut results, 2).await;

    println!("\nDone. The pump was primed on the second attempt.");
    Ok(())
}

// ── Policy tests: no runtime needed ────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_reply_is_ignored_and_three_timeouts_fault() {
        let p = Phase::Priming { attempt: 2 };
        assert_eq!(next(p, Event::Primed { attempt: 1 }), None);
        assert_eq!(next(p, Event::Primed { attempt: 2 }), Some(Phase::Ready));
        let p = next(p, Event::Timeout).unwrap();
        assert_eq!(p, Phase::Priming { attempt: 3 });
        assert_eq!(next(p, Event::Timeout), Some(Phase::Fault));
    }

    #[test]
    fn only_ready_admits_a_dose() {
        assert_eq!(admit(None), Err(Rejected::NoState));
        assert_eq!(
            admit(Some(state_of(Phase::Priming { attempt: 1 }))),
            Err(Rejected::NotReady(SysState::Priming))
        );
        assert_eq!(admit(Some(state_of(Phase::Ready))), Ok(()));
        assert_eq!(cmd_of(Phase::Ready), None);
    }
}
