# 064 — Orchestration with AimDB records

**Status:** ✅ Implemented (phase 1). Future work in §9.

**Implementation:** the §6.1 prerequisites, then the §6.2 items:
subscription at `build()` (#567), `OnLag` (#569), `WaitSet`, `Waited` and
`Deadline` (#570), the `Shareable` contract with `.shared()` (#571) and
`#[derive(Shareable)]` with `examples/hello-orchestration` (#572), and the
read-skew check. The check was called the glitch check in earlier versions
of this design and in the prototypes.

**Prototypes:** findings from December 2026 (§8). The first two ran at
`ec6e94b`, before the prerequisites; the third and fourth ran on the
throwaway branch `prototype/064-waitset`, at `4c0667c` and `ab8db49`.

**Prerequisites:** #549, #530, #550, #551, #529 and #559 (§6.1) are
implemented.

**Goal:** An application can make its tasks behave according to a system
state, and can sequence work (configure, wait, request, retry, abort) in
one testable controller, using ordinary records. Phase 1 adds the small,
generic core APIs that remove the boilerplate the prototypes needed, and
lets state-aware tasks be ordinary pipeline stages. It adds no
orchestration framework.

**Scope:** §1–§5 describe the pattern. §6 lists what phase 1 implements
in core and what stays application code. §7 shows the resulting user
code. §8 keeps the prototype evidence. §9 lists follow-up questions that depend on how
applications use these APIs.

## 1. Two layers

Orchestration answers two questions:

- **What is allowed now?** The system's public **state** (for example
  `Preparing`, `Ready(cfg)`, `Fault`) is published in one record. Tasks
  read it when a trigger arrives and act differently per state. An image
  acquisition task rejects a trigger while the system is still
  `Preparing`. Tasks are *state-aware*, not stateful: their only input
  from orchestration is the current public state, and their reaction is a
  pure function of that state and the trigger.
- **What happens next, and who decides?** A **controller** owns the phase.
  It reads events, decides the next phase with a pure function, and writes
  one record: a **command ring**, `ctl.cmd`, with one command per phase it
  enters: "go to this phase". The public state and the device commands are
  derived from it by transforms (§3.3). Even a system without multi-step
  sequences needs this small controller, because something has to move the
  system from `Preparing` to `Ready` (wait for each device's
  acknowledgement, time out, fault).

An orchestrated instance therefore has three parts:

| Part | What it is | In the camera example (§7) |
| --- | --- | --- |
| Transition function | Pure functions: the next phase for an event, the timeout of a phase | `next`, `timeout` |
| Command ring | The one record the controller writes: `Command { step, phase }` for each phase entered | `ctl.cmd` |
| Derivations | Transforms of the command ring: state as `SingleLatest` projections, `Shareable`; device commands as rings | `sys.state`; `cam.cmd` |

The command ring commands the instance: each command tells it which phase
to go to. Every derivation reads every command; nothing is consumed, and a
reader that falls behind is told so. A second derivation never takes
commands from the first. The command ring is the only truth: every other
orchestration record can be recomputed from it. §4 applies the same shape
one level up, to several instances.

The command ring belongs to the controller and changes with its phases.
An external system that needs every phase the instance went through (a
dashboard, an audit log, a peer) reads a **journal** (`ctl.journal`)
instead: a ring derived from `ctl.cmd` like any other output, with a type
meant to stay stable, linked or persisted for those readers. It is
optional; the camera example has none.

Phase and public state are separate:

| | Phase (in `ctl.cmd`) | Public state (`sys.state`) |
| --- | --- | --- |
| Written by | The controller, one command per phase entered | A transform of the commands: `state_of(phase)` |
| Granularity | Fine: `Configuring { attempt: 2 }`, `Aborting(job_7)` | Coarse: a few application-defined values, each carrying the data that must agree with it (`Ready(cfg)`) |
| Readers | The transforms that derive state, device commands and the journal; restore | Every state-aware task, with `.shared()` (§2.2) |
| Stability | Private to the controller; may change freely | Public contract between controller and tasks: `Shareable` |

Tasks never read the phase. The controller may change its phases without
touching any task, as long as `state_of` keeps the public contract.

## 2. Public state and state-aware tasks

### 2.1 The public state record

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SysState {          // application-defined
    Preparing,
    Ready(CameraCfg),        // the configuration in effect
    Fault,
}
```

- `sys.state` is a `SingleLatest` record. State is state: a task that
  subscribes or starts late reads the current one.
- It has one writer, the transform that derives it from `ctl.cmd`,
  enforced with `single_writer` (#550, §6.1).
- It is a `Shareable` contract declared with a `Key<SysState>`, so tasks
  can read it with `.shared()` (§2.2, §6.2).
- It is one record for everything that must agree (§2.5). A variant
  carries the data that is valid only in it, so `Ready` without a
  configuration, or a configuration in `Fault`, cannot be written. A
  separate mode record next to it would be a sibling a stage could read
  together with it (§6.4).
- It carries no counter or epoch: the controller's own replies and
  request identities already absorb a stale read (§2.4). The step counter
  lives in the command ring.
- The set of states is application-defined. Core does not define one: a
  fixed set would force one lifecycle on every application.

### 2.2 Admission is a pure function

```rust
pub fn admit(state: Option<SysState>) -> Result<CameraCfg, Rejected> {
    match state {
        Some(SysState::Ready(cfg)) => Ok(cfg),
        Some(s) => Err(Rejected::NotReady(s)),
        None => Err(Rejected::NoState), // nothing written yet = not ready
    }
}
```

`admit` returns what the task works with, so a task cannot act in `Ready`
with anything but the configuration in effect. A state-aware task is a
transform of its trigger. It declares the state with `.shared(SYS_STATE)`
and receives a typed handle bound to that record at build. When a trigger
arrives, the task reads the current value through that handle (§6.2). The state never
triggers the task; only the trigger does:

```rust
b.configure(RESULT, |r| {
    r.buffer(BufferCfg::SpmcRing { capacity: 16 })
        .transform(TRIGGER, |t| t.shared(SYS_STATE).map(|trigger, state| {
            Some(match admit(state.latest().map(|s| s.value)) {
                Ok(cfg) => acquire(trigger, cfg),
                Err(reason) => AcqResult::Rejected { id: trigger.id, reason },
            })
        }));
});
```

It needs no second reader, no merged poll and no cached copy, and the
dependency graph shows what it reads. Before the first state is written,
`latest()` returns `None`; treat that as not ready. A task outside the
graph (spawned with its own handles) reads the state with
`Consumer::latest()` (#549, §6.1) instead.

### 2.3 A rejection is a reply

A rejected trigger produces a typed reply on the task's result record
(`AcqResult::Rejected { id, reason }`), matched to the request like any
other reply. Dropping the trigger or logging an error locally leaves the
controller waiting until its step timeout. Whether a task rejects or
queues a trigger until the state allows it is the application's choice;
rejecting is the default because it keeps the task stateless.

### 2.4 State is a level, not an edge

State on `SingleLatest` says where the system is now. It does not say
that a transition happened: a reader can miss a short-lived state
entirely. The first prototype lost an abort request in 50 of 50 runs by
deriving it from the phase on `SingleLatest`; in the fourth, a projection
of 60 commands saw one of them (§8).

- Use the state to **gate** what a task accepts.
- Never use a state change to **trigger** an action. Anything that must
  happen once per phase entered is a device command on a ring, derived
  from the command ring (§3.3).

The state and a trigger are separate records, and there is no order
across records, so a task can read a stale state. The two kinds of
trigger are handled differently:

- **Triggers from outside the controller** (a hardware trigger, a remote
  `aimdb-client` write, another task) are gated by `admit(current state)`.
  The check is best effort: a trigger arriving while `Ready → Preparing`
  is in flight can be admitted. An action that must never run in the
  wrong state needs its own handshake with the controller.
- **Device commands from the controller** are correlated by request
  identity. They are derived only from phases that issue them, and the
  controller handles every reply through its policy:
  - The state and a device command are separate records with no order
    between them: both are derived from the command ring by independent
    transforms (§3.3), and across devices they travel on separate topics.
    A device command that arrives before its state is rejected as
    `NotReady`; the controller sees "rejected as not ready while I am
    `Ready`" and retries, like any other reply it can act on. A task that
    must see the command and the state it was issued under together gets
    both from one record (§2.5).
  - A device command executed after the state changed produces a reply the
    controller no longer waits for; it ignores it by request identity.
    If a device command must not run once the controller has moved on,
    the controller enters a phase that issues an explicit abort. It never
    relies on the task inferring that from the state.

### 2.5 Values that must agree: no read skew

Records derived from the same record are **siblings**: `sys.state` and
`cam.cmd` are both transforms of `ctl.cmd`. Their transforms run
independently, so the siblings of one command are written in any order.
A stage that reads two of them can see one command's value of the first
with another command's value of the second, a combination that never
existed.
It happens only with some timings, so it does not reproduce in tests.
Databases call this **read skew**: two reads that see different writes.

- **Values that must agree are one record.** `sys.state` holds the state
  and the configuration in effect, both computed from one phase value by
  `state_of(phase)`, in one variant: `Ready(cfg)`. A stage that needs
  both reads only `sys.state`.
- **The root holds what must agree.** `state_of` can only compute what the
  phase holds: `Ready { attempt }` names the configuration in effect.
- **Reading the root also works** but makes it public: a stage triggered
  by `ctl.cmd` itself is consistent, and the controller's commands are
  no longer private (§1).
- **`build()` rejects read skew.** A source or transform whose reads (its
  trigger inputs and its `.shared()` records) have a common ancestor fails
  to build if a `.shared()` read is involved. A join over trigger inputs
  alone, and any tap, is reported as a warning (§6.2): a tap writes no
  record, so a disagreement cannot propagate, and a tap gating on state
  wants its current value. A stage reading `sys.state` and a separate
  `sys.mode` record fails with:

```text
record 'acq.result': reads 'sys.state' and 'sys.mode', both derived from
'ctl.cmd': they can come from different writes of 'ctl.cmd' (read skew).
Read one record that holds both values, derived from 'ctl.cmd'
```

The check prevents combinations that never existed. It does not make a
read current: a shared read is the value at the moment of reading, and the
state can change right after (§2.4). A decision that must change when the
state changes needs the state as a trigger, not a shared read.

## 3. Controller

### 3.1 Policy as pure functions

Keep the policy in one Rust controller. Write it as pure functions: the
next phase for an event, the timeout of the active phase, the public state
of a phase (`state_of`), the device command a phase issues (`cmd_of`), and
the phase to resume after a restore. The controller only moves values
between records and those functions, so the policy can be tested without
records or a runtime (§7.5).

### 3.2 Records and buffers

| Record | Meaning | Buffer |
| --- | --- | --- |
| Command ring (`ctl.cmd`) | One `Command { step, phase }` per phase entered | `SpmcRing`, single writer: the controller |
| Public state (`sys.state`) | The current state, with the values that must agree with it | `SingleLatest`, single writer: a transform of `ctl.cmd`; `Shareable` |
| Device commands (`cam.cmd`, `job.request`, `job.abort`) | Individual commands, each carrying the data its consumer needs | `SpmcRing`, single writer: a transform of `ctl.cmd` with `OnLag::Stop` |
| Journal (`ctl.journal`, optional) | Every phase the instance went through, for external systems | `SpmcRing`, single writer: a transform of `ctl.cmd`; linked or persisted |
| Context (`ctl.context`) | Current parameters | `SingleLatest` |
| Events (`work.item`, `cam.cfg.applied`, `job.result`) | Incoming work, configuration acknowledgements, and request results | Separate `SpmcRing` records |

A configuration a device must apply is a device command
(`CameraCmd::Configure(cfg)`), so every attempt reaches the device, in
order. The configuration in effect is state (`SysState::Ready(cfg)`).
Requests and replies are events, and each needs a ring. §3.6 says which
buffer fits what, `Mailbox` included.

### 3.3 One command, one write; derive state and device commands

The controller handles one input event or active-state timeout at a time.
On every state entry, including a self-transition, it:

1. increments the step counter and writes one command,
   `Command { step, phase }`, to the command ring;
2. arms one deadline for the phase's timeout.

Events that do not change the phase do not re-arm the deadline. Leaving a
state drops its deadline, which cancels the timeout. Context updates are
read when evaluating an event and never cause a transition.

**Derive state and device commands from the ring.** Both are transforms
of the command ring, declared on the record they write:

```rust
// State: a projection. Skipping commands is fine; written only on change.
b.configure(SYS_STATE, |r| {
    r.buffer(BufferCfg::SingleLatest).single_writer()
        .transform(CTL_CMD, |t| t.with_state(None).on_value(|e, last| {
            let state = state_of(e.phase);
            (*last != Some(state)).then(|| *last.insert(state))
        }));
});
// Device commands: a ring derived from the ring. Every command, in order.
b.configure(CAM_CMD, |r| {
    r.buffer(BufferCfg::SpmcRing { capacity: 8 }).single_writer()
        .transform(CTL_CMD, |t| t.map(|e| cmd_of(e.phase)).on_lag(OnLag::Stop));
});
```

- **State is a projection.** A transform that writes a `SingleLatest`
  record leaves only the newest value; a reader of the state can skip
  commands. For state that is correct, because only the newest value
  matters.
- **Device commands are a ring derived from the ring.** The device command
  transform reads every command, in order, so each phase entered issues
  its device command once. If it falls behind by more than the command
  ring's capacity, commands are overwritten and it cannot know which
  device commands it lost: with `OnLag::Stop` it reports `LaggedStop` and
  stops instead of going on (§6.2). Size the command ring for the longest
  pause of its device command transforms. A stopped transform is only
  logged so far (§6.5).
- **Never derive device commands from state.** A transform of a
  `SingleLatest` record sees only the newest value when it runs. A device
  command derived from `sys.state` is lost when the state changes twice
  before the transform runs, as the first prototype's abort was (§2.4,
  §8).
- **Device commands are a pure function of the command**
  (`cmd_of(phase)`). The phase must hold everything a device command
  needs, as it must for the state (§2.5).
- **Nothing written before a reader starts is lost.** Transforms, join
  inputs and taps subscribe when `build()` runs (§6.2), so the
  controller's first command, written as soon as it starts, reaches every
  derivation even if their tasks have not run yet.

For example, entering `Aborting(job_7)` writes one command. If the next
event moves the controller to `Idle`, the ring holds both commands: the
abort transform writes `Abort(job_7)` to `job.abort`, while `sys.state`
and a dashboard projection may see only `Idle`. The fourth prototype ran
this 30 times back to back: 30 of 30 aborts arrived, in order, and the
projection saw 1 of 60 commands (§8).

The derived records of one command are written in any order. A stage that
needs values that agree reads one record (§2.5); a device that
finds the state not yet updated rejects, and the controller retries
(§2.4). The `step` counter lets any reader of the ring detect a gap,
and is what a receiver in another instance needs (§4).

### 3.4 Running the controller

The controller runs as its own task. It does not hold an `AimDb` handle:
it is built from a bundle of typed handles (a producer for its command
ring, a reader per record it reads), taken before the task is spawned.
Taking the readers first means no input written after that point can be
missed; a missing or mistyped record fails at startup; and the bundle
lists exactly what the controller reads and writes.

The controller's crate also declares its records: one `register` function
names each record, its type, its buffer and, for the state and the device
commands, the transform that derives it from `ctl.cmd`. A placement
decides where the device-side records live. With `Local` they are declared
in the controller's instance, next to the device tasks. With `Linked` the
device commands and the public state are linked out and the replies linked
in, and a `register_peer` function declares the same records in the
device's instance with write access for device commands only. The
controller, its handle bundle and the device tasks do not change between
the two.

- Buffers are built by runtime-specific registrar extensions, so a
  runtime-neutral `register` takes a small hook that builds a buffer from
  a `BufferCfg`.
- Give each record one declarer: the controller's crate declares the
  records it writes and derives, and device crates take handles. Since
  #551 any second declaration of a key is a build error (§6.1).
- Co-located is the default. A linked controller costs a second instance,
  a connector and a hop per command and reply, and it loses lag detection
  on replies (§4).

### 3.5 Merging inputs with `WaitSet` and `Deadline`

The controller waits on all of its inputs and its active deadline at once.
The prototypes wrote this as a hand-written poll: one `poll_fn` closure
calling `Reader::poll_recv` on each input in a fixed order, then the
timer. No busy waiting: every input that returns `Pending` registers the
task's waker, so a write to any input wakes the loop. Phase 1 moves that
code into core as `WaitSet<E>` and `Deadline` (§6.2):

```rust
let mut ws = WaitSet::new()
    .on(ack, |r| Some(match r {
        Ok(v) => Event::CfgApplied { attempt: v.value.attempt },
        Err(_) => Event::InputFault,               // lag or closed
    }))
    .on(work, |r| match r {
        Ok(v) => Some(Event::Work(v.value)),
        Err(_) => Some(Event::InputFault),
    });

let mut deadline = Deadline::new(&ctx, timeout(phase));  // one per phase entered
match ws.wait(&mut deadline).await {
    Waited::Event(e) => { /* evaluate e */ }
    Waited::Timeout => { /* evaluate the timeout */ }
    Waited::Closed => { /* every input closed and no deadline armed */ }
}
```

The properties the controller relies on:

- **Nothing taken from unchosen inputs.** A reader consumes a value only
  when it returns it, and `wait` stops at the first input it returns.
  What a waiting input holds until the next call is its buffer's
  semantics: a ring keeps a backlog, `SingleLatest` keeps the newest
  value, a `Mailbox` keeps the last unconsumed one.
- **Fixed priority.** The order of `.on()` calls is the order of handling
  when several inputs are ready together. Register replies and results
  before external changes, so a result that is ready together with a
  cancellation of its work item still completes. A cancellation handled
  before the result arrives is a different case and needs its own
  transition; the prototype treats it as a fault. On Tokio this holds
  only if every reader in the set takes part in the task's cooperative
  budget (#559, §6.1).
- **Deadline first.** `wait` checks the deadline before any input. Once
  it has expired, `Timeout` wins over every ready input, so a phase ends
  on the first `wait` after its deadline however busy its inputs are. The
  price: a reply written just before the deadline but not yet taken
  loses to the timeout, and the next attempt discards it as stale by its
  attempt (§5.3). That costs one extra attempt, never a wrong result.
  With the deadline last, a `SingleLatest` or `Mailbox` input that keeps
  changing (neither lags) could hold a phase past its deadline without
  limit.
- **Strict priority can starve.** A flooded high-priority input delays
  lower ones, but not the deadline. This is intended for replies; size
  and order inputs with it in mind.
- **No order across records.** When writes to several inputs are ready
  together, the priority decides which is handled first, not the order in
  which they were written.
- **No allocation per event.** One box per input when the set is built
  and one boxed sleep per armed deadline; none per event.

### 3.6 Which buffer for what

| Buffer | A reader sees | Use for | In the pattern |
| --- | --- | --- | --- |
| `SpmcRing` | Every value, in order, per reader; overflow reported as lag | Commands, device commands, journals, events | `ctl.cmd`, `cam.cmd`, `cam.cfg.applied` |
| `SingleLatest` | The newest value; a late reader gets the current one | State | `sys.state` |
| `Mailbox` | One slot, overwritten if not taken; each value taken by exactly one reader; no lag | Latest-wins work for one of several workers | Outbound work, for example frames for one of several GPU workers |

The `Mailbox` semantics are the same on all three adapters: a take-on-read
slot on Tokio and Wasm, a one-slot channel with overwrite on Embassy. A
mailbox drops an untaken value silently when a newer one arrives and
reports nothing, so it never carries commands or device commands, which
must all arrive. The `BufferCfg` documentation no longer recommends it for
commands (§6.2).

## 4. Several instances

Workloads can run in separate AimDB instances. The controller code does
not change; where its handles come from does.

- **One process.** Take each handle from the instance that owns the
  record and pass them together. Stamps then come from two clocks and
  cannot be compared: a reply written after a state entry can carry a
  smaller stamp than the entry. Matching replies on their request
  identity is unaffected.
- **Separate processes or machines.** The controller takes all its handles
  from its own instance, and device commands, state and replies cross with
  record links (`link_to` for device commands and state, `link_from` for
  replies). A linked value is stamped when it arrives in the local record,
  so local stamps stay ordered. The ring rules hold only after arrival;
  the transport decides what is lost, duplicated or reordered on the way,
  which reply matching and timeouts absorb. A reply lost before the link
  forwarded it is not reported as lag in the controller's ring: the
  inbound link logs the gap and continues, so the controller sees nothing
  until the step timeout. Size the device-side reply rings for the link,
  not only for the controller.

**When an instance stops.** Stopping an instance's runner drops its tasks
but not its records, so readers held by the controller stay open and
nothing tells it: only the step timeout ends the wait. When the instance
itself is dropped, its readers close; `WaitSet` reports the close once
through the input's mapping and stops polling that input, and the
controller treats it as a fault. Only the Tokio adapter drops buffers
this way. Embassy buffers are `'static` and Wasm buffers are never
closed, so there a stopped peer never shows as `Waited::Closed`; on
Embassy, `BufferClosed` means an earlier `subscribe()` found no free
subscriber slot. Watch other instances explicitly (a heartbeat or
connection-state record) if a step timeout is too slow a signal.

**Across devices: durability is the connector's job.** Within one
instance, `SingleLatest` behaves like DDS `RELIABLE` + `TRANSIENT_LOCAL` +
`KEEP_LAST(1)`: a late subscriber reads the current value, and values it
missed are merged into the newest. A link has to provide the same for
state records, or a device that restarts or reconnects is left without
the current state, and `admit` rejects everything until the controller
next changes it. Core does not add a buffer type for this; the connector
maps record kinds to transport guarantees. With a DDS connector:

| Records | QoS | Reason |
| --- | --- | --- |
| State: `sys.state` | `RELIABLE`, `TRANSIENT_LOCAL`, `KEEP_LAST(1)` | A restarted or late device reads the current value from the writer |
| Device commands and replies | `RELIABLE`, `VOLATILE`, `KEEP_LAST(N)` sized like the ring | A restarted device must not receive old commands again (§5.2) |

- **Liveliness.** While the writer is gone, the device's `sys.state` keeps
  the last value it received. The connector publishes the writer's
  liveliness (DDS `NOT_ALIVE_NO_WRITERS`, liveliness changes) into a
  record, and `admit` treats "writer gone" as not ready.
- **Writer lifetime.** `TRANSIENT_LOCAL` keeps the value only while the
  writer exists. After a controller restart, devices get the state again
  when it is derived from the controller's first command.
- **Session links today.** The UDS / AimX session client subscribes its
  inbound links once and does not subscribe again after a reconnect, and
  its outbound links do not resend current values to a restarted peer
  (issue #548). Until that is fixed, a linked deployment over UDS does
  not survive a reconnect.

**The same pattern one level up.** Several instances can be commanded the
way one instance is (§1): a coordinator writes a fleet command ring, each
instance derives its own `ctl.cmd` or device commands from it, and each
instance's `Shareable` state flows back to the coordinator, as the
camera's acknowledgement flows back to the controller.

| One instance | Several instances |
| --- | --- |
| The controller writes `ctl.cmd` | A coordinator writes a fleet command ring |
| `cam.cmd` is derived from `ctl.cmd` | Each instance derives its local commands from the fleet commands |
| The camera replies with `cam.cfg.applied` | Each instance's `sys.state` flows back to the coordinator |
| `Shareable`: readable by other stages | `Shareable`: allowed to leave the instance |

Two guarantees stop at the instance boundary and have to be rebuilt. Both
are open questions for a linked deployment (§9):

- **The ring's guarantees.** Within an instance a ring reader sees every
  command or is told it lagged. A link can lose, duplicate or reorder
  commands, depending on the transport. The receiver uses `step` to detect
  a gap and ignore a duplicate, and must treat a gap as `OnLag::Stop`
  treats lag.
- **The read-skew check.** There is no common graph across instances, and the
  states of two instances never come from one write. Every exported state
  names the command it reflects (its `step`), and the coordinator decides
  only on states that reflect the same fleet command: a check at run time
  in place of the one at build.

One coordinator writes each fleet ring. Failover between coordinators
needs leader election, which this design does not address.

## 5. Decision points and restart

### 5.1 Decision points

An advisor outside the controller, such as an LLM off the device, can
make chosen decisions without becoming the controller. In a decision
phase the controller writes a request to a `ctl.decision.request` ring
and waits on a `ctl.decision.reply` ring. It treats advice like any reply:

- The reply identifies the request it answers (work item and attempt);
  late and stale advice is ignored.
- The controller checks advice against its own bounds (value ranges, an
  attempt cap). Advice outside them is counted and discarded.
- A timeout, discarded advice, or a closed reply input falls back to the
  built-in policy. A missing or wrong advisor costs one decision timeout,
  never a stall.
- Lag on the reply ring is counted but is not a fault, unlike lag on
  other inputs: otherwise whoever can write advice could fault the
  controller by flooding it. The input's mapping in `WaitSet` decides this
  per input.
- The controller still writes every command, from which the state and
  the device commands are derived. Advice selects among transitions; it
  never writes a command record.

An advisor on another machine reaches the two records through the
remote-access interface (`aimdb-client` or a tool built on it). Only the
reply record is writable from outside (`allow_write_key`); the
controller, its handles and its timing stay on the device.

### 5.2 Restart

The newest command is a restore point. A ring has no current value
(`latest()` returns `None` for rings, §6.1), so restore reads it from
persistence, from the journal, or from a `SingleLatest` projection of
`ctl.cmd` kept for that purpose. On restore, the controller enters
`resume(restored_phase)` like any other phase: it writes a command, and
the transforms derive the state and that phase's device commands. Because
entering a phase issues its device commands, the restart policy decides
which phase to enter. Restoring the phase does not restore the physical
world, so each phase that issues a request needs a restart policy:

| Restored phase | Policy | Reason |
| --- | --- | --- |
| Waiting for a configuration acknowledgement | Resume; the `Configure` device command is derived again | Applying a configuration again is harmless |
| Waiting for a request's result | Enter `Fault`, which issues no request (the camera's issues `Reset`) | Whether the request was executed is unknown |
| Waiting for advice | Resume; ask again | Advice has no effect until accepted |
| No command pending | Resume | Nothing to repeat |

The step counter continues from the restored command.
Repeating a request after a restore is safe only if its consumer treats
repeats as harmless.

### 5.3 Delivery limits

- A ring preserves order within that record for each subscriber.
  Subscription starts at the time of subscription. Overflow reports lag.
  Size each ring for the expected burst and handle lag explicitly. The
  controller treats lag on any of its inputs as a fault, because it cannot
  know which event it lost. A slow consumer of a device command ring is
  told it lagged and loses the overwritten device commands, so size each device
  command ring for the longest pause of its consumer. A device command
  transform that lags on `ctl.cmd` stops (`OnLag::Stop`, §3.3).
- Each command is one write, finished before the controller handles
  another event. The derived records follow it on their own, each
  becoming visible independently. A crash can occur after the command and
  before the transforms have derived the state and the device commands.
- A reply must identify the request it answers, for example by work item
  and attempt. Equal timestamps can occur, so timestamp comparison alone
  cannot establish that a reply was written after state entry.
- Writing a request establishes that the controller issued it. Evidence
  of completion comes from the device protocol. Restoring a phase
  snapshot alone cannot establish whether a physical action occurred.
- A state read is a snapshot. It gates; it never proves that a transition
  happened or that a peer has seen it (§2.4). Two reads of records with a
  common ancestor can come from different writes of that ancestor (§2.5).
- The AimX server takes a `write` payload as the record itself and never
  unwraps it (#529, §6.1), so a linked type with a field named `value`
  arrives unchanged. Link serializers emit the record itself. When
  upgrading a sender that added the prototype's `{"value": …}` wrapper in
  its serializer, remove it.

## 6. Phase 1

### 6.1 Prerequisites

Implemented before phase 1, each in its own PR as tracked in its
issue. Each item is generic record behaviour, useful beyond
orchestration. None of them encodes modes, phases or policy.

| Item | API | Behaviour | Replaces in user code | Issue |
| --- | --- | --- | --- | --- |
| Current value from a consumer | `Consumer::<T>::latest() -> Option<Stamped<T>>` | Reads the buffer's current value through `DynBuffer::peek`, the read already behind `record.latest()` and AimX `record.get`. `None` before the first write and for rings. Moves no subscriber. | A second reader, a merged poll and a cached copy in every state-aware task | #549 |
| Writers checked after `build()` | none (fix) | `db.producer()`, `db.produce()` and remote writes on a record with a `.source()` or transform fail. | A second writer racing a source unnoticed | #530 (PR #533) |
| Single writer | Registrar `.single_writer()` | Build fails if the record has more than one writer among `.source()`, transform output, inbound link and remote write access. `AimDb::producer` on such a record fails if any writer exists or a producer was already handed out. | "One writer" as a code-review rule | #550 (after #530) |
| One declaration per key | none (build check) | A second `configure` of a key fails `build()` with `key already declared; declare each record once`, even with the same type and buffer configuration, and its closure does not run (063 §5.5). One declaration owns the record's type, buffer and writers (§3.4). | Declaration order silently deciding the buffer | #551 (PR #555) |
| Linked `value` field | none (fix) | The AimX server takes a `write` payload as the record itself and never unwraps it (design 047), so a type with a field named `value` arrives unchanged. | Wrapping or renaming fields by hand | #529 (PR #522) |
| Mailbox in Tokio's budget | none (fix; prototyped, §8) | The Tokio `Mailbox` reader takes part in the task's cooperative budget, like the ring (`broadcast`) and `SingleLatest` (`watch`) readers: once the budget is spent it returns `Pending` and keeps its value. Without this, a `WaitSet` whose higher-priority ring is held back by the budget hands a lower-priority mailbox's value out first. | Ordering a `WaitSet` around the adapter | #559 (PR #566) |

### 6.2 Implemented in phase 1

Also generic record behaviour; none of it encodes modes, phases or
policy. All of it is implemented: subscription at build (#567), the lag
policy (#569), `WaitSet` and `Deadline` (#570), shared reads (#571) and the
read-skew check.

| Item | API | Behaviour | Replaces in user code |
| --- | --- | --- | --- |
| Input merge | `WaitSet<E>`: `new()`, `on(reader, map)`, `async wait(&mut Deadline) -> Waited<E>`; `enum Waited<E> { Event(E), Timeout, Closed }` | Polls the deadline first, then the inputs in registration order: an expired deadline returns `Timeout` even with inputs ready (§3.5). `map: FnMut(Result<Stamped<T>, DbError>) -> Option<E>`; `None` skips the value and keeps polling that input. A closed input is passed to `map` once, then no longer polled. Returns `Closed` when every input is closed and no deadline is armed, instead of waiting forever. `no_std` with `alloc`, runtime-neutral. | The hand-written `poll_fn` merge |
| Phase deadline | `Deadline::new(&RuntimeContext, Option<Duration>)`, `Deadline::none()`, `is_armed()` | Uses `ctx.time().now()` for elapsed time and `ctx.time().sleep(duration)` to wake the waiter (§8). Fires once, then behaves as unarmed. Dropping it cancels the timeout: it is never reported. On Wasm the underlying `setTimeout` still runs to its end; nothing polls it. | An `Option<BoxFuture>` polled by hand |
| Shareable contract | `pub trait Shareable: SchemaType {}` in `aimdb-data-contracts`, feature `shareable`, with `#[diagnostic::on_unimplemented]` | A marker: the type's values are meant to be read as current state by other stages. A contract, like `Linkable` or `Observable`: implementing it unlocks one verb, `.shared()` (041 §2). | Readable-by-anyone records with no declaration |
| Shared read | `ShareableExt::shared(key)` on `TransformBuilder`, `JoinBuilder` and, before `.source()` or `.tap()`, `RecordRegistrar`. The bound handle exposes `Shared<T>::latest() -> Option<Stamped<T>>`. | A declaration requires a contract key (`Key<T>` or `#[record_key(contract = T)]`) with `T: Shareable`. At build, resolve each declaration once, bind the typed handle and derive the graph edge from that binding. Only trigger inputs wake the stage. Core holds the binding mechanism and the contracts crate exposes the verb. | A join that caches the state from its own input, or a spawned task with a `Consumer` |
| Shared-read checks | none (build check) | `build()` fails unless each shared record exists, has the type read, is `SingleLatest` and is `.single_writer()`: it has one current value and a known writer. | Reading a ring or a record anyone writes as "current state" |
| Shared edges in the graph | `GraphNode::shared: Vec<String>`, `GraphNode::taps: Vec<Vec<String>>`, `EdgeType::Shared`, `EdgeType::TapShared { record, index }` | A source or transform read is a `Shared` edge from the shared record to the reading record. A tap read is a `TapShared` edge with no target, naming the tap; it does not count toward the record's ancestry. Neither is part of the start order, so neither can form a cycle. On the wire, `tap_count` stays beside `taps`. | Hidden dependencies |
| Lag policy | `enum OnLag { Skip, Stop }` (default `Skip`); `TransformPipeline::on_lag(policy)` on single-input transforms | `Skip` reports lag and goes on with the oldest value still held: right for state, the next value corrects it. `Stop` reports `LaggedStop` as an error and ends the transform: right for device commands derived from a ring, where a lost command is a lost device command (§3.3). | A hand-written transform task that checks lag |
| Subscription at build | none (fix) | Single-input transforms, join inputs and taps subscribe to their inputs inside `build()`, before any task runs, so a value written between `build()` and the stage's first poll is delivered. A tap receives that `Reader<T>` instead of a `Consumer<T>`: on the read side the stage gets the endpoint, as a source gets its `Producer<T>`. Before, they subscribed when their task first ran, and a command written right after start could be lost (§8). | Waiting for stages to start before writing |
| `BufferCfg` documentation | none (docs) | The selection guide stops recommending `Mailbox` for commands and describes it as latest-wins work for one of several readers (§3.6). | |
| Read-skew check | `DependencyGraph::read_skew_risks() -> Vec<ReadSkewRisk>`; `ReadSkewRisk { record, tap, reads, common, via_shared }` | For every writer and every tap, the lineage of each read (trigger inputs and shared records, following trigger and shared edges, including the record itself; a tap's trigger is the record it observes). Two reads whose lineages intersect are a risk (§2.5). `build()` turns a writer's risk involving a shared read into an error naming the common ancestor. A join over trigger inputs alone is logged as a warning, since joins predate the check, and so is every tap risk, naming the tap. Runs once at build, on every target. | Read skew found by debugging |

With one shared declaration, the transform receives its handle as the final
argument to `map` or `on_value` (§2.2). A join receives the handle alongside
its trigger receiver and producer. With several declarations the callback
receives a tuple of handles in declaration order. Each handle reads only its
bound record. An empty `latest()` therefore means that record has yet to
receive its first value. The callback has no keyed lookup.

Naming: `WaitSet` follows the DDS and ROS 2 term for waiting on several
conditions with a timeout. Unlike a DDS WaitSet, `wait` returns one
mapped event, from the first ready input in registration order, not the
set of ready conditions.
`WaitSet` reads records through `Reader`s. It is unrelated to the
`Input` trait taken by `RecordRegistrar::input`, which writes into a
record, and to a transform's inputs, which the graph shows. `Deadline`
is one-shot and may be unarmed, and does not clash with
`embassy_time::Timer`. `wait` and `Waited` leave `next` to the policy
function; `Waited` avoids `std::task::Wake`, which core implements for
its wakers.

Naming: `Shareable` follows the contract names (`Linkable`,
`Observable`, `Settable`); `.shared()` is the verb it unlocks. Rejected:
`.reading()` (every record can be read by subscribing), `.given()` and
`.lookup()`.

Tests:

- Tokio integration tests for `WaitSet` and `Deadline` covering priority,
  skipping, lag, close, `Closed`, an expired deadline winning over a ready
  input, deadline fire-once and cancel on drop. Include the paused-clock
  boundary and the filtered burst spanning a yield from §8.
- Tokio integration tests for `.shared()`: a shared record does not
  trigger and its newest value is read; the graph edge; the build
  errors for a missing, ring or multi-writer shared record and for read
  skew; `None` before the first write. Cover transforms and joins, including
  two declared keys of the same type bound to distinct values and graph edges.
- Graph unit tests for `read_skew_risks`: siblings, a record with its own
  derivative, a trigger with a shared sibling, a diamond through an
  upstream shared read, the root alone, independent reads, and a join
  (warning only).
- Tokio integration tests for the command ring: a command written before
  the runner starts reaches a device command transform and a tap; device
  commands derived from the ring are never skipped while a projection may
  skip; a device command transform lagging with `OnLag::Stop` stops, with
  `OnLag::Skip` goes on.
- `compile_fail` doctests: `.shared()` with a non-`Shareable` contract,
  and with a `Name<T>` key. Attempting to pass an undeclared key to a
  handle’s `latest()` must also fail to compile.
- `WaitSet`, `Deadline` and the shared-read code also build for
  `thumbv8m.main-none-eabihf` and `wasm32-unknown-unknown`.

### 6.3 Stays application code

| Concern | Where it lives |
| --- | --- |
| The command type, the public state type, `state_of`, `cmd_of`, and `impl Shareable` for the state | The controller's crate |
| The transforms that derive the state, the device commands and an optional journal from `ctl.cmd` | The controller's `register` (§3.4) |
| `admit`, rejection types, reject-or-queue choice | Each task or device crate |
| Phases, events, `next`, `timeout`, restart policy | The controller's crate, as pure functions |
| The controller loop (§3.3) built on `WaitSet` and `Deadline` | The controller's crate |
| Which values must agree, and the state variants that hold them (§2.5) | The record contracts |
| Request identity and attempts in command and reply types | The record contracts |
| `register` / `register_peer` and placement | The controller's crate |
| Heartbeat or connection-state records for other instances | The application (§4, §9) |
| Durability and liveliness across devices (§4) | The connector, for example a DDS QoS mapping |
| Decision requests, advice bounds and fallback | The controller's crate |

### 6.4 Considered and rejected

| Alternative | Why not |
| --- | --- |
| State-aware task as a join with the state as a second input, caching the last state | The state triggers the task for nothing, and the task keeps a copy of a value the record already holds (#549) |
| Tasks declared on the builder (`b.task(name).reads(..).writes(..)`), reading and writing any records | Works around the pipeline: a stage writes one record. It hides how the task combines its reads, so the read-skew check cannot reason about it |
| Any record readable by any stage, no declaration | A hidden global: the graph does not show the dependency and nothing limits the writers |
| The controller writes the state, configurations and commands itself, in a fixed order (earlier versions of this design) | Several writes per phase entered, and every reader depends on the controller's write order rather than on the graph. Deriving them from one command ring needs one write and states every dependency in the graph; §2.5 replaces the order with "one record for values that must agree" |
| The controller writes the phase on `SingleLatest` and commands to their rings directly (the previous version of this design) | Two kinds of writes per phase entered, and the device commands are outside the graph: nothing shows that a device command and the state come from the same phase |
| Device commands derived from a `SingleLatest` phase or state | Loses device commands: the transform sees only the newest value (§2.4, §8) |
| `Mailbox` for commands | Drops an untaken command silently and reports no lag (§3.6) |
| The command ring named `ctl.journal` or `ctl.entered` (names it had in the fourth prototype) | A journal is an output external systems rely on, stable and derived (§1), not the controller's own commands. `ctl.entered` reads well only from inside the controller |
| A public mode record next to the public state | Two siblings a stage may read together; one record whose variants carry their data cannot disagree (§2.1) |
| The commands or the phase as the public `Shareable` record | Consistent, but every change of the controller's phases reaches every task (§1) |
| Skew-free propagation in topological order | Needs a scheduler across all stages; does not fit independent async stages, and not Embassy |
| Consistency checked at run time (derived values carry their root's write) | Costs metadata and run time and needs an answer for "not consistent yet"; reconsider only if the static check proves too strict |

### 6.5 Known limits

- On a registrar, declare reads immediately before the consuming callback,
  e.g. `r.shared(STATE).source(|ctx, out, state| …)` or
  `r.shared(STATE).tap(|ctx, reader, state| …)`. Multiple declarations
  supply a tuple in declaration order. The skew check compares a source's
  shared reads with each other. For each tap it also includes the observed
  record. Only source and transform reads contribute to output ancestry.
  A skew finding on a tap is a warning, not an error: a tap writes no
  record, and a tap gating on state wants its current value.
  In `graph.nodes`, `shared` lists the writer's reads and `taps` lists
  each tap's reads by tap index (registration order, taps without reads
  included). In `graph.edges`, a writer read points to its record; a tap
  read has `to: null` and `tap_shared { record, index }` names the tap.
- On Embassy, each shared handle peeks at the watch directly and consumes
  zero subscriber slots on the shared record.
- The graph sees only declared stages. A spawned task, the controller
  included, is outside the read-skew check.
- A device command transform stopped by `OnLag::Stop` is only logged.
  Nothing in the system reacts to it yet, for example by entering `Fault`;
  that needs a health record the controller reads (§9).
- On Embassy, a tap's reader, subscribed at `build()`, holds one of the
  buffer's fixed subscriber slots for the life of the database.
- There is no opt-out from the read-skew error on a writer. Add an explicitly named one
  only for a real case.

## 7. Reference shape after phase 1

A camera system: the controller configures the camera, waits for its
acknowledgement with up to three attempts, then moves to `Ready` or
`Fault`; in `Fault` it resets the camera. An acquisition task acquires on
external triggers only while the system is `Ready`, with the exposure of
the configuration in effect. `examples/orchestration-camera` on the
prototype branch runs this shape, with a README that explains it as SIPOC
tables, a transition table and timelines.

```text
controller ──► ctl.cmd ──┬──► sys.state  (SingleLatest)  state, Shareable
               (ring)    └──► cam.cmd    (ring)          device commands, OnLag::Stop
```

### 7.1 Records

```rust
pub const CTL_CMD:   Name<Command>      = Name::new("ctl.cmd");     // private
pub const SYS_STATE: Key<SysState>    = Key::new("sys.state");        // Shareable
pub const CAM_CMD:   Name<CameraCmd>  = Name::new("cam.cmd");
pub const CAM_ACK:   Name<CfgApplied> = Name::new("cam.cfg.applied");
pub const TRIGGER:   Name<AcqTrigger> = Name::new("acq.trigger");
pub const RESULT:    Name<AcqResult>  = Name::new("acq.result");

/// A command to the instance: go to this phase.
/// The only record the controller writes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command { pub step: u32, pub phase: Phase }

/// The public state. `Ready` carries the configuration in effect (§2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SysState { Preparing, Ready(CameraCfg), Fault }

/// A command to the camera. Every one counts, so they travel on a ring.
#[derive(Clone, Debug, PartialEq)]
pub enum CameraCmd { Configure(CameraCfg), Reset }

impl SchemaType for SysState { const NAME: &'static str = "sys.state"; }
impl Shareable for SysState {}

pub fn register(b: &mut AimDbBuilder<R>) {
    // The instance's commands: the one record the controller writes.
    b.configure(CTL_CMD, |r| r.buffer(BufferCfg::SpmcRing { capacity: 16 }).single_writer());
    // State: a projection of the commands, written only on change (§3.3).
    b.configure(SYS_STATE, |r| r.buffer(BufferCfg::SingleLatest).single_writer()
        .transform(CTL_CMD, |t| t.with_state(None).on_value(|e, last| {
            let state = state_of(e.phase);
            (*last != Some(state)).then(|| *last.insert(state))
        })));
    // Device commands: a ring derived from the ring; a lost command stops it.
    b.configure(CAM_CMD, |r| r.buffer(BufferCfg::SpmcRing { capacity: 8 }).single_writer()
        .transform(CTL_CMD, |t| t.map(|e| cmd_of(e.phase)).on_lag(OnLag::Stop)));
    // Events.
    b.configure(CAM_ACK, |r| r.buffer(BufferCfg::SpmcRing { capacity: 8 }));
    b.configure(TRIGGER, |r| r.buffer(BufferCfg::SpmcRing { capacity: 8 }));
    b.configure(RESULT,  |r| r.buffer(BufferCfg::SpmcRing { capacity: 16 })
        .transform(TRIGGER, |t| t.shared(SYS_STATE).map(acquire)));     // §7.4
}
```

The camera's device task (a join of `cam.cmd` writing `cam.cfg.applied`
in the prototype) and the trigger source are left out.

### 7.2 Policy

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Configuring { attempt: u8 },
    Ready { attempt: u8 },          // names the configuration in effect (§2.5)
    Fault,
}

pub enum Event { CfgApplied { attempt: u8 }, Timeout, InputFault }

const ATTEMPTS: u8 = 3;
const STEP_TIMEOUT: Duration = Duration::from_millis(300);

pub fn next(p: Phase, ev: Event) -> Option<Phase> {
    match (p, ev) {
        (_, Event::InputFault) => Some(Phase::Fault),
        (Phase::Configuring { attempt }, Event::CfgApplied { attempt: a }) if a == attempt =>
            Some(Phase::Ready { attempt }),
        (Phase::Configuring { attempt }, Event::Timeout) if attempt + 1 < ATTEMPTS =>
            Some(Phase::Configuring { attempt: attempt + 1 }),
        (Phase::Configuring { .. }, Event::Timeout) => Some(Phase::Fault),
        _ => None, // a stale acknowledgement, or nothing to do in this phase
    }
}

pub fn timeout(p: Phase) -> Option<Duration> {
    matches!(p, Phase::Configuring { .. }).then_some(STEP_TIMEOUT)
}

pub fn cfg_for(attempt: u8) -> CameraCfg {
    CameraCfg { exposure_us: 1000 + 200 * attempt as u32, attempt }
}

/// The command entering a phase issues, if any.
pub fn cmd_of(p: Phase) -> Option<CameraCmd> {
    match p {
        Phase::Configuring { attempt } => Some(CameraCmd::Configure(cfg_for(attempt))),
        Phase::Fault => Some(CameraCmd::Reset),
        Phase::Ready { .. } => None,
    }
}

/// The public state of a phase. Retries stay `Preparing`.
pub fn state_of(p: Phase) -> SysState {
    match p {
        Phase::Configuring { .. } => SysState::Preparing,
        Phase::Ready { attempt } => SysState::Ready(cfg_for(attempt)),
        Phase::Fault => SysState::Fault,
    }
}
```

### 7.3 Controller

```rust
/// Reads: `cam.cfg.applied`. Writes: `ctl.cmd`.
pub async fn controller(ctx: RuntimeContext, cmds: Producer<Command>, acks: Reader<CfgApplied>) {
    let mut ws = WaitSet::new().on(acks, |r| Some(match r {
        Ok(v) => Event::CfgApplied { attempt: v.value.attempt },
        Err(_) => Event::InputFault, // lag or closed
    }));

    let mut phase = Phase::Configuring { attempt: 0 };
    for step in 1..=u32::MAX {
        // One write (§3.3): the state and the device commands are derived from it.
        cmds.produce(Command { step, phase });
        let mut deadline = Deadline::new(&ctx, timeout(phase));

        phase = loop {
            let ev = match ws.wait(&mut deadline).await {
                Waited::Event(e) => e,
                Waited::Timeout => Event::Timeout,
                Waited::Closed => Event::InputFault,
            };
            if let Some(p) = next(phase, ev) { break p; }
        };
        // `deadline` drops here: leaving the phase cancels its timeout.
    }
}
```

The controller writes nothing but commands to `ctl.cmd`: the `Configure`
and `Reset` device commands and the state follow from them. (In `Fault`
with every input closed, a real controller should stop rather than
re-enter `Fault`.)

### 7.4 State-aware task

```rust
/// Transform of `acq.trigger` into `acq.result`; reads `sys.state` (§2.2).
fn acquire(trigger: &AcqTrigger, state: &Shared<SysState>) -> Option<AcqResult> {
    let id = trigger.id;
    Some(match admit(state.latest().map(|s| s.value)) {
        Ok(cfg) => AcqResult::Acquired { id, exposure_us: cfg.exposure_us },
        Err(reason) => AcqResult::Rejected { id, reason },
    })
}
```

Reading a second record derived from `ctl.cmd` here as well would
fail `build()` with the read-skew error of §2.5.

### 7.5 Wiring and tests

```rust
let mut b = AimDbBuilder::new().runtime(adapter);
records::register(&mut b);
let (db, runner) = b.build().await?;   // every stage subscribes here (§3.3)

spawn(runner.run());
spawn(controller(
    db.runtime_ctx(),
    db.producer(CTL_CMD)?,
    db.consumer(CAM_ACK)?.subscribe(), // subscribe before spawning
));
```

The dependency graph `build()` produced, as the prototype prints it:

```text
  ctl.cmd      written by producer handed out at run time
  sys.state        written by transform of ctl.cmd
  cam.cmd          written by transform of ctl.cmd
  cam.cfg.applied  written by transform of cam.cmd
  acq.trigger      written by source
  acq.result       written by transform of acq.trigger, reading sys.state (shared)
```

```rust
#[test]
fn stale_ack_ignored_then_fault_after_three_timeouts() {
    let p = Phase::Configuring { attempt: 1 };
    assert!(next(p, Event::CfgApplied { attempt: 0 }).is_none());
    let p = next(p, Event::Timeout).unwrap();
    assert_eq!(next(p, Event::Timeout), Some(Phase::Fault));
    assert_eq!(admit(Some(state_of(Phase::Fault))), Err(Rejected::NotReady(SysState::Fault)));
}

#[test]
fn configuring_sends_its_configuration_and_fault_resets() {
    assert_eq!(cmd_of(Phase::Configuring { attempt: 1 }), Some(CameraCmd::Configure(cfg_for(1))));
    assert_eq!(cmd_of(Phase::Ready { attempt: 1 }), None);
    assert_eq!(cmd_of(Phase::Fault), Some(CameraCmd::Reset));
}
```

The application writes the policy, one controller loop that writes one
record, one transform per derived record and one state check per task.
Everything else is ordinary record usage, and every stage but the
controller is in the graph.

## 8. Prototype evidence

Four throwaway prototypes, not merged, ran on Tokio with simulated
devices. The first two ran before phase 1. They used a hand-written poll
where §3.5 now uses `WaitSet`, and had no public state record. The
scenario: a work item starts a sequence of configure, acknowledge, request
and result, with up to three attempts, each with an adjusted configuration
value; after the third failed result the controller issues an abort
request.

**The first prototype** built a framework that derived commands from
subscriptions to the phase record. With the phase record on
`SingleLatest`, the abort request was lost in 50 of 50 runs when the work
item was cancelled right after the third failed result. This is why
commands are never derived from state, and why a state change must never
trigger an action (§2.4).

**The second prototype** built the controller in this document:

| Claim | Evidence |
| --- | --- |
| Three failed attempts | Configuration values 1000, 1200 and 1440, then one abort request |
| Commands written directly | Over 30 runs with the work item cancelled together with the third result: a dashboard on the phase record missed `Aborting` in 30 of 30 and saw the entry gap in all 30; the abort consumer received the request in 30 of 30; the entry stream held `Aborting` in 30 of 30 with contiguous steps |
| Stale acknowledgement with an equal timestamp | Under a paused clock, a duplicate attempt-0 acknowledgement had the same stamp as the attempt-1 entry. Matching on work item and attempt ignored it; the attempt-1 acknowledgement was then accepted |
| Timeout and cancellation | A silent device led to `Aborting` after 5.001 s of virtual time; after a completed sequence, another 30 s produced no timeout |
| Input lag | Ten results written into a ring of four while the controller waited: lag reported once, controller entered a fault |
| Request consumer lag | Four abort requests into a ring of two with an idle consumer: the consumer was told it lagged, then read the last two requests only |
| Order across records | Cancellation and result ready together: result handled first, then idle. Cancellation handled before the result arrived: fault |
| Restart | A snapshot waiting for a result, read from one instance's phase record, restored in a second instance as a fault, with no request issued; a restored snapshot waiting for a configuration acknowledgement wrote its configuration again and completed |
| Subscription start | A ring write before subscription was not delivered; a late `SingleLatest` subscriber read the current value |
| Writer check | A record with a `.source()` built successfully and still handed out a producer |
| Allocation | On Tokio a ring write costs one allocation, also when nobody reads it; an event the controller ignores costs the same one, so the merge itself allocates nothing |
| Two instances, one process | With handles from two instances, the second started 50 ms later, the three-attempt run produced the same values and abort. The attempt-0 acknowledgement, written after the entry, carried stamp 12 ms on the second instance's clock; the entry carried 64 ms on the first |
| An instance stops | Second instance's runner stopped: after 500 ms the controller was still waiting, and only the step timeout moved it on. Second instance dropped as well: both of its inputs closed and the controller entered a fault |
| Advice replaces the built-in policy | An advisor doubling the configuration value: 1000, 2000, 4000 and 8000, completing on a fourth attempt the built-in policy would not make; an abort as first advice wrote one abort request after one attempt |
| Silent advisor | Three decision timeouts of 2 s each, then the built-in sequence 1000, 1200, 1440 and the abort request, 6.001 s of virtual time |
| Invalid advice | A value outside the range and a retry past the attempt cap of five: both counted, the built-in policy decided each time |
| Late and stale advice | Advice for attempt 0 arriving after its timeout, and again during the attempt-1 decision: both ignored, no fault; the attempt-1 advice was accepted |
| Advice flood | 50 replies for an unknown attempt and then the valid one, into a ring of four: lag counted once, no fault, the valid advice applied |
| Restored decision | A restored decision phase wrote its request again and accepted the answer |
| Remote advisor | An advisor connected through `aimdb-client` over UDS: only the reply record was writable; a write to a command record was denied and malformed advice was refused at the server as not matching the record's type. 20 of 20 work items completed with the advised values, no timeout; request-to-reply round trip on the controller's clock 502 µs median, 1090 µs maximum |
| One module, two deployments | The same `register`, handle bundle, controller and device tasks, co-located and linked over UDS: identical outcomes for the built-in sequence (1000, 1200, 1440, abort) and the advised one (1000, 2000, 4000, 8000), in 5 of 5 repeated runs |
| Reply burst | The awaited result followed by 63 unrelated ones, back to back into reply rings of four. Co-located: the controller reported lag and entered a fault after 1.1 ms. Linked: the awaited result was lost before the link forwarded it, the controller reported no lag, and only the step timeout ended the wait after 5.0 s |
| Duplicate declaration | A device crate declaring the configuration record as a ring, next to the controller's `SingleLatest`: both orders built; the later declaration's buffer was used |
| Cycle time | One successful sequence on Tokio, 100 work items: co-located 1.3 ms median, 2.3 ms maximum; linked 1.8 ms median, 5.3 ms maximum. The co-located figure is mostly the test's polling interval; the difference is four link crossings |
| Memory | Live heap of the whole system on Tokio after one sequence, rings of 16: co-located 17 KiB, linked 177 KiB |
| Linked field named `value` | Ten linked writes each: a type with a `value` field arrived 0 times; the same type wrapped as `{"value": …}`, and a type without that field, arrived |
| Two instances, linked over UDS | Commands linked out, replies linked in: the three-attempt run completed without a timeout in 50 of 50 runs, with and without first waiting for the inbound links; each acknowledgement's local stamp came after the entry's in 50 of 50 |

The controller crate is runtime-neutral (`no_std` with `alloc`) and
cross-compiled for Cortex-M (`thumbv8m.main-none-eabihf`) and WASM
(`wasm32-unknown-unknown`). Unverified: hardware behavior, running under
Embassy (where the controller needs its own task), crash recovery, restore
through `aimdb-persistence` (the prototype restored from another
instance's latest value), links other than one UDS connection on one host,
reconnects (the linked runs never reconnected; see #548), a real LLM as
advisor (the prototype's advisor is scripted; an LLM's latency sets the
decision timeout), and the public state and state-aware tasks of §2, which
postdate the first two prototypes. No startup loss was seen over that
link, but the prototype did not establish why: a link whose replies travel
on a separate connection, or a device that writes before it is asked, may
still race the inbound subscription.

**The third prototype** implemented the first part of §6.2 (`WaitSet`,
`Deadline`, `.shared()`, the read-skew check, then called the glitch check)
in core on the branch
`prototype/064-waitset` and ran an earlier reference shape as
`examples/orchestration-camera`, with a simulated camera that loses its
first configuration (scenario 1) or takes 350 ms against a 300 ms step
timeout (scenario 2). It predates the command ring: its controller wrote a
`SingleLatest` phase record, `ctl.phase`, and `sys.mode`, `sys.state` and
`cam.cfg` were derived from it:

| Claim | Evidence |
| --- | --- |
| `WaitSet` and `Deadline` as specified | 9 Tokio integration tests: priority, skipping, lag, close, `Closed`, expired deadline first, fire-once, cancel on drop |
| #559 is real | 300 values in a ring registered before a `Mailbox` holding one value, all ready: before the fix the mailbox's value came out at the 128th wait, the end of Tokio's budget, ahead of the ring. With the `Mailbox` reader in the budget (`tokio::task::coop::poll_proceed`), all 300 ring values came first |
| A shared read never triggers | Writing the mode alone produced no output; the next trigger saw the newest mode, also after `Off`, `On`, `Off` in a row |
| Shared-read checks | A ring shared record without `.single_writer()` failed `build()` with both reasons; a missing one failed with "no such record" |
| Contract gate | `.shared()` with a contract that is not `Shareable`: `` `Reading` is not a `Shareable` contract ``; with a `Name<T>`: "this record's key declares no data contract" |
| Derived siblings have no order | The mode and the configuration of the same phase were written in a different order in different runs |
| The read-skew check finds real cases | Its first run rejected the example's own acquisition, which read `sys.mode` and `cam.cfg`, with the read-skew error of §2.5. Reading `sys.state` built |
| The root must hold what must agree | Fixing that read skew needed `Ready { attempt }`: the phase had not recorded which configuration was in effect |
| Same behavior after each refactoring | Controller writing mode and configuration, then deriving them, then `sys.state`: scenario 1 reached `Ready` at about 345 ms and acquired at 1200 µs; scenario 2 ignored both stale acknowledgements and faulted at about 900 ms |
| Policy without a runtime | 4 unit tests of `next`, `mode_of`, `state_of` and `cfg_of` |

Unverified in the third prototype: cross-compilation of the shared-read
and read-skew code (core built without default features and the
Embassy adapter checked on the host), allocation per shared read, and
joins whose read-skew warning would become an error.

**The fourth prototype** moved the example to the command ring of §3.3, on
the same branch (`9206d14` to `ab8db49`), and added `OnLag` and
subscription at `build()` to core. Section 7 follows its wiring and uses the proposed bound handle for shared reads:

| Claim | Evidence |
| --- | --- |
| Stages subscribed too late | A command written right after the runner started: on the third prototype's core, the command derived from it never arrived (`abort lost: Elapsed`); with subscription at `build()` it arrived. In the example, the `cam.cmd` tap missed the first `Configure` the same way until taps subscribed at build |
| Commands from the ring are never skipped | 30 × (`Aborting(job)`, `Idle`) written back to back: all 30 abort commands arrived, in order. A `SingleLatest` projection of the same commands saw 1 of 60 commands and 0 of 30 aborts |
| `OnLag::Stop` | 20 commands into a command ring of 4 before the run: with `Stop` the device command transform reported `LaggedStop` and wrote nothing more; with `Skip` it went on and wrote the next command |
| Every command reaches a busy device, in order | Scenario 2: `Configure` 0, 1 and 2, then `Reset`, all reached the camera, which was busy when each was written, through the `cam.cmd` ring |
| One public state record is enough | `ctl.phase` and `sys.mode` had no stage reading them and were removed; `SysState` became `Preparing`, `Ready(cfg)` or `Fault`. Both scenarios behaved as before |
| The read-skew check still applies | A stage reading `sys.state` and `sys.mode`, both derived from `ctl.cmd`, failed `build()` with the message of §2.5 |
| Same behavior | Scenario 1 reached `Ready` at about 343 ms and acquired at 1200 µs; scenario 2 ignored both stale acknowledgements, faulted at about 902 ms and reset the camera at about 1054 ms |
| No regressions | The tests of core, the Tokio adapter, sync, persistence, the std connectors and the examples passed; clippy with `-D warnings` and core without default features were clean. Two connector doctests that need features the test run did not enable failed; the MQTT one fails without the change too |

Unverified in the fourth prototype: cross-compilation of the `OnLag` and
subscription changes, the subscriber slots taps take at build on
Embassy, restore from a ring (§5.2), and commands crossing to
another instance (§4).

**An independent Tokio prototype** exercised the command ring with AimDB core
and the Tokio adapter at `973240e`. Two findings concern the implementation
of `wait`:

- **Expiry at the poll boundary.** With time paused, the test queued the
  matching acknowledgement on the final configuration attempt, then advanced
  time to expiry before the controller ran. Polling the sleep first still
  allowed the acknowledgement through. The solution records the start with
  `ctx.time().now()`, arms one `ctx.time().sleep(duration)`, and checks elapsed
  instance time before polling readers. With that check the final attempt
  took the timeout and entered `Fault`. The sleep wakes an idle waiter.
- **Cooperation while filtering.** The application chooses which values to
  skip and sets input priority. When the mapper returns `None`, `WaitSet`
  owns the loop that polls the reader again. The prototype bounded that loop:
  after 32 consecutive skips in a poll it woke the task and returned `Pending`.
  The next poll checked the deadline and started at the highest-priority input.
  With 40 filtered replies followed by one accepted reply and a lower-priority
  trigger already queued, the waiter delivered the reply and then the trigger.
  The batch size was an implementation choice internal to the prototype.

The shared-read experiment used a typed consumer and a separately supplied
graph. Binding the handle and the edge together in the builder (§6.2) is the
proposed follow-up. The prototype did not exercise that builder API.

## 9. Future work

Phase 1 stands on its own for a local controller. Each item below can be
taken up independently when an application needs it.

### 9.1 Command and journal contracts

**Keep `ctl.cmd` application-defined.** The controller and its derivations
share the meaning of each phase. If a second controller repeats the
`{ step, phase }` structure, a generic `Command<P>` could save some code
while each controller keeps its own phase type. Sharing the wrapper alone
would give a peer no way to interpret a camera's `Configuring` phase.

**Let a journal reader drive the schema.** An application can already
derive an optional `ctl.journal` for its readers (§1). Consider a common
contract when, for example, one dashboard or audit tool needs to consume
transitions from two different controllers. Establish which controller
emitted each entry, how that reader orders entries across a restart, and
which transitions it needs to distinguish. Each application can then map
its private phases to those stable events.

### 9.2 Coordination across instances

Start with a linked workload and the decisions its coordinator must make
(§4). For example, a device reconnects after missing command 12 and reports
`Ready` as the coordinator issues command 14. Which command does that
state acknowledge? How does the receiver detect the gap, and when can it
resume? Define command identity across restarts, duplicate handling, and
how exported state identifies the fleet command it reflects. Exercise the
protocol with dropped, repeated and delayed messages before sharing it
across applications.

Two connector capabilities could support such a workload. An inbound link
could report a detected gap as lag on its local ring (§8, reply burst).
A connection-state record could let the controller react to a lost peer
before its step times out (§4).

### 9.3 Local implementation questions

- If several applications repeat the controller loop or its wiring, extract
  the common parts into an optional `aimdb-flow` crate. Repeated test setup
  or phase sequences would give a controller harness or reusable
  sub-sequences a concrete scope.
- If a controller needs graph validation of its own reads, explore declaring
  it as a stage on `ctl.cmd` with a deadline. State views in Architect can
  be considered when operators need to inspect those transitions.
- If a controller must act when a device-command transform stops, expose
  the `OnLag::Stop` outcome in a health record it can read (§6.5).
- Revisit treating read-skew risks in trigger-only joins as build errors once
  existing joins over siblings have been migrated (§6.2).
