# hello-orchestration: prime a pump, then dose

A dosing pump must be primed before it doses. An orchestrator primes the pump, retries when no acknowledgement arrives in time, and then makes the system `Ready`. Dose requests are rejected until it does.

The example is the pattern of design 064 in one file: the orchestrator writes one record, everything else is derived from it, and a task reads the system state without being triggered by it.

```text
orchestrator ──► ctl.cmd ──┬──► sys.state   (SingleLatest, Shareable)   Priming | Ready | Fault
                 (ring)    └──► pump.cmd    (ring, OnLag::Stop)         Prime
                                   └──► pump.primed (ring)              simulated pump: acknowledgement
dose.request (ring) ──► dose.result (ring), reads sys.state with .shared()
```

## How it works

| Part | What it shows |
| --- | --- |
| `next`, `timeout`, `state_of`, `cmd_of`, `admit` | The policy as pure functions, tested without a runtime |
| `Orchestrator`: one `Command { step, phase }` per phase entered | The orchestrator's only write; the state and the device command are derived from it |
| `WaitSet` on `pump.primed` and a `Deadline` per phase | Waiting for a reply or a timeout, whichever comes first |
| `sys.state`: a transform of `ctl.cmd`, `SingleLatest`, `.single_writer()`, `#[derive(Shareable)]` | The public state: where the system is now, not that something happened |
| `pump.cmd`: a transform of `ctl.cmd` with `OnLag::Stop` | Device commands on a ring: a lost command stops the transform instead of going unnoticed |
| `dose.result`: `t.shared(SYS_STATE).map(...)` | A state-aware task, triggered only by requests; a rejection is a reply |

The simulated pump misses the first `Prime`, so the first attempt times out after 300 ms and the second one succeeds. The orchestrator returns once it settles in `Ready` so the example ends; a real one keeps waiting.

The output does not depend on timing. `Orchestrator::start` enters the first phase and `run` starts its deadline. The demo sends dose #1 between the two, so the state is still `Priming` when the request is answered. A real orchestrator calls both at once.

## How to run

From the workspace root:

```bash
cargo run -p hello-orchestration
```

Expected output:

```text
=== hello-orchestration: prime a pump, then dose ===

orchestrator: Priming { attempt: 1 }
dose #1: Rejected { id: 1, reason: NotReady(Priming) }
orchestrator:   Timeout
orchestrator: Priming { attempt: 2 }
orchestrator:   Primed { attempt: 2 }
orchestrator: Ready
dose #2: Dosed { id: 2, ml: 5 }

Done. The pump was primed on the second attempt.
```

The policy tests:

```bash
cargo test -p hello-orchestration
```
