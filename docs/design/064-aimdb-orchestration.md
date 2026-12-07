# 064 — Orchestration with AimDB records

**Status:** 📝 Proposed (phase 1). Prototype findings, December 2026.

**Implementation baseline:** `main` at `b4817ff`, with the §6.1
prerequisites merged. `WaitSet`, `Waited` and `Deadline` are proposed APIs
(§6.2); everything else used here already exists. The prototypes of §8
ran at `ec6e94b`, before the prerequisites.

**Prerequisites:** #549, #530, #550, #551 and #529 (§6.1) are
implemented. #559 (§6.1) is open.

**Goal:** An application can make its tasks behave according to a system
mode, and can sequence work (configure, wait, request, retry, abort) in
one testable controller, using ordinary records. Phase 1 adds the small,
generic core APIs that remove the boilerplate the prototypes needed. It
adds no orchestration framework.

**Scope:** §1–§5 describe the pattern. §6 lists what phase 1 implements
in core and what stays application code. §7 shows the resulting user
code. §8 keeps the prototype evidence. §9 lists what phase 2 will look
at once phase 1 is done.

## 1. Two layers

Orchestration answers two questions:

- **What is allowed now?** A system **mode** (for example `Preparing`,
  `Ready`, `Fault`) is published in one record. Tasks read it when a
  trigger arrives and act differently per mode. An image acquisition task
  rejects a trigger while the system is still `Preparing`. Tasks are
  *state-aware*, not stateful: their only input from orchestration is the
  current mode, and their reaction is a pure function of mode and trigger.
- **What happens next, and who decides?** A **controller** owns the mode.
  It reads events, keeps its current phase, writes the mode and writes
  commands. Even a system without multi-step sequences needs this small
  controller, because something has to move the system from `Preparing`
  to `Ready` (wait for each device's acknowledgement, time out, fault).

Phase and mode are separate:

| | Phase (`ctl.phase`) | Mode (`sys.mode`) |
| --- | --- | --- |
| Owner | The controller | The controller, derived as `mode_of(phase)` |
| Granularity | Fine: `Configuring { attempt: 2 }`, `Aborting(job_7)` | Coarse: a few application-defined values |
| Readers | Dashboards, restore | Every mode-aware task |
| Stability | Private to the controller; may change freely | Public contract between controller and tasks |

Tasks never read the phase. The controller may change its phases without
touching any task, as long as `mode_of` keeps the mode contract.

## 2. Mode and mode-aware tasks

### 2.1 The mode record

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode { Preparing, Ready, Fault }        // application-defined
```

- `sys.mode` is a `SingleLatest` record. A mode is state: a task that
  subscribes or starts late reads the current one.
- It has one writer, the controller, enforced with `single_writer` (#550, §6.1).
- The record holds the mode and nothing else. It carries no counter or
  epoch: the controller's own replies and request identities already
  absorb a stale mode read (§2.4). The controller's entry counter lives
  in `ctl.phase`, not here.
- The set of modes is application-defined. Core does not define one: a
  fixed set would force one lifecycle on every application.

### 2.2 Admission is a pure function

```rust
pub fn admit(mode: Option<Mode>) -> Result<(), Rejected> {
    match mode {
        Some(Mode::Ready) => Ok(()),
        Some(m) => Err(Rejected::NotReady(m)),
        None => Err(Rejected::NotReady(Mode::Preparing)), // no mode yet = not ready
    }
}
```

A task awaits its own trigger, reads the current mode with
`Consumer::latest()` (#549, §6.1), and calls `admit`. It needs no second
reader, no merged poll and no cached copy. Before the first mode is
written, `latest()` returns `None`; treat that as not ready.

### 2.3 A rejection is a reply

A rejected trigger produces a typed reply on the task's result record
(`AcqResult::Rejected { id, reason }`), matched to the request like any
other reply. Dropping the trigger or logging an error locally leaves the
controller waiting until its step timeout. Whether a task rejects or
queues a trigger until the mode allows it is the application's choice;
rejecting is the default because it keeps the task stateless.

### 2.4 The mode is a level, not an edge

A mode on `SingleLatest` says where the system is now. It does not say
that a transition happened: a reader can miss a short-lived mode
entirely. The first prototype showed this (§8): deriving an abort request
from a subscription to the phase record lost it in 50 of 50 runs.

- Use the mode to **gate** what a task accepts.
- Never use a mode change to **trigger** an action. Anything that must
  happen once per transition is a command on a ring, written by the
  controller (§3.3).

The mode and a trigger are separate records, and there is no order
across records, so a task can read a stale mode. The two kinds of trigger
are handled differently:

- **Triggers from outside the controller** (a hardware trigger, a remote
  `aimdb-client` write, another task) are gated by `admit(current mode)`.
  The check is best effort: a trigger arriving while `Ready → Preparing`
  is in flight can be admitted. An action that must never run in the
  wrong mode needs its own handshake with the controller.
- **Commands from the controller** are correlated by request identity.
  The controller issued them only in a phase that allows them, and it
  handles every reply through its policy:
  - Within one instance the controller writes the mode before the command
    (§3.3), so a task that reads the command and then `latest()` sees at
    least the mode the command was issued under.
  - Across devices, mode and commands travel on separate topics and can
    arrive in either order. A command that arrives before its mode is
    rejected as `NotReady`; the controller sees "rejected as not ready
    while I am `Ready`" and retries, like any other reply it can act on.
  - A command executed after the mode changed produces a reply the
    controller no longer waits for; it ignores it by request identity.
    If a command must not run once the controller has moved on, the
    controller writes an explicit abort command. It never relies on the
    task inferring that from the mode.

## 3. Controller

### 3.1 Policy as pure functions

Keep the policy in one Rust controller. Write it as pure functions: the
next phase for an event, the timeout of the active phase, the mode of a
phase, and the phase to resume after a restore. The controller only moves
values between records and those functions, so the policy can be tested
without records or a runtime (§7.5).

### 3.2 Records and buffers

| Record | Meaning | Buffer |
| --- | --- | --- |
| Mode (`sys.mode`) | Current mode | `SingleLatest`, single writer |
| Phase (`ctl.phase`) | Current phase, its data, and an entry counter | `SingleLatest`, single writer |
| Context and configuration (`ctl.context`, `dev.cfg`) | Current parameters, and the desired configuration of a device | `SingleLatest` |
| Events (`work.item`, `dev.cfg.applied`, `job.result`) | Incoming work, configuration acknowledgements, and request results | Separate `SpmcRing` records |
| Requests (`job.request`, `job.abort`) | Individual requests, each carrying the data its consumer needs | Separate `SpmcRing` records, single writer |

A configuration is state: a device task that subscribes late still reads
the current one. Requests and replies are events, and each needs a ring.

### 3.3 One entry, separate writes

The controller handles one input event or active-state timeout at a time.
On every state entry, including a self-transition, it:

1. increments the entry counter and writes the phase snapshot;
2. writes the mode if `mode_of` changed;
3. issues each command for that entry;
4. arms one deadline for the entry's timeout.

It finishes these writes before handling another event. Events that do
not change the phase do not re-arm the deadline. Leaving a state drops
its deadline, which cancels the timeout. Context updates are read when
evaluating an event and never cause a transition.

The mode is written before the commands, so a co-located task that reads
a command and then `latest()` sees at least the mode it was issued under
(§2.4).

For example, entering `Aborting(job_7)` writes the new snapshot to
`ctl.phase` and writes `Abort(job_7)` directly to `job.abort`. If the
next event moves the controller to `Idle`, a dashboard may see only
`Idle`. An abort consumer subscribed before the write can still read the
request while its ring entry is retained. Deriving commands from a
subscription to the phase or mode record loses that property.

If a consumer needs to observe every phase entry, add a separate
`StateEntered { step, phase }` ring and publish to it from the same entry
handler. A gap in snapshot steps tells a dashboard it skipped entries.
Only the entry stream carries those intermediate values.

### 3.4 Running the controller

The controller runs as its own task. It does not hold an `AimDb` handle:
it is built from a bundle of typed handles (a producer per record it
writes, a reader per record it reads), taken before the task is spawned.
Taking the readers first means no input written after that point can be
missed; a missing or mistyped record fails at startup; and the bundle
lists exactly what the controller reads and writes.

The controller's crate also declares its records: one `register` function
names each record, its type and its buffer, and a placement decides where
the device-side records live. With `Local` they are declared in the
controller's instance, next to the device tasks. With `Linked` the
commands and the mode are linked out and the replies linked in, and a
`register_peer` function declares the same records in the device's
instance with write access for commands only. The controller, its handle
bundle and the device tasks do not change between the two.

- Buffers are built by runtime-specific registrar extensions, so a
  runtime-neutral `register` takes a small hook that builds a buffer from
  a `BufferCfg`.
- Give each record one declarer: the controller's crate declares the
  records it writes and reads, and device crates take handles. Since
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

let mut deadline = Deadline::new(&ctx, timeout(phase));  // one per entry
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

## 4. Several instances

Workloads can run in separate AimDB instances. The controller code does
not change; where its handles come from does.

- **One process.** Take each handle from the instance that owns the
  record and pass them together. Stamps then come from two clocks and
  cannot be compared: a reply written after a state entry can carry a
  smaller stamp than the entry. Matching replies on their request
  identity is unaffected.
- **Separate processes or machines.** The controller takes all its
  handles from its own instance, and commands, mode and replies cross
  with record links (`link_to` for commands and mode, `link_from` for
  replies). A linked value is stamped when it arrives in the local record,
  so local stamps stay ordered. The ring rules hold only after arrival;
  the transport decides what is lost, duplicated or reordered on the way,
  which reply matching and timeouts absorb. A reply lost before
  the link forwarded it is not reported as lag in the controller's ring:
  the inbound link logs the gap and continues, so the controller sees
  nothing until the step timeout. Size the device-side reply rings for
  the link, not only for the controller.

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
the current mode, and `admit` rejects everything until the controller
next changes it. Core does not add a buffer type for this; the connector
maps record kinds to transport guarantees. With a DDS connector:

| Records | QoS | Reason |
| --- | --- | --- |
| State: `sys.mode`, configurations | `RELIABLE`, `TRANSIENT_LOCAL`, `KEEP_LAST(1)` | A restarted or late device reads the current value from the writer |
| Commands and replies | `RELIABLE`, `VOLATILE`, `KEEP_LAST(N)` sized like the ring | A restarted device must not receive old commands again (§5.2) |

- **Liveliness.** While the writer is gone, the device's `sys.mode` keeps
  the last value it received. The connector publishes the writer's
  liveliness (DDS `NOT_ALIVE_NO_WRITERS`, liveliness changes) into a
  record, and `admit` treats "writer gone" as not ready.
- **Writer lifetime.** `TRANSIENT_LOCAL` keeps the value only while the
  writer exists. After a controller restart, devices get the mode again
  when the controller writes it on its first entry.
- **Session links today.** The UDS / AimX session client subscribes its
  inbound links once and does not subscribe again after a reconnect, and
  its outbound links do not resend current values to a restarted peer
  (issue #548). Until that is fixed, a linked deployment over UDS does
  not survive a reconnect.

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
- The controller still writes every command and the mode. Advice selects
  among transitions; it never writes a command record.

An advisor on another machine reaches the two records through the
remote-access interface (`aimdb-client` or a tool built on it). Only the
reply record is writable from outside (`allow_write_key`); the
controller, its handles and its timing stay on the device.

### 5.2 Restart

The latest phase value is a restore point. On restore, the controller
enters the restored phase like any other, so it writes
`mode_of(restored_phase)`. Restoring the phase does not
restore the physical world, so each phase that issues a request needs a
restart policy:

| Restored phase | Policy | Reason |
| --- | --- | --- |
| Waiting for a configuration acknowledgement | Resume; write the configuration again | Configuration is state; writing it again is harmless |
| Waiting for a request's result | Fault; issue no request | Whether the request was executed is unknown |
| Waiting for advice | Resume; ask again | Advice has no effect until accepted |
| No command pending | Resume | Nothing to repeat |

The entry counter continues from the restored value.
Repeating a request after a restore is safe only if its consumer treats
repeats as harmless.

### 5.3 Delivery limits

- A ring preserves order within that record for each subscriber.
  Subscription starts at the time of subscription. Overflow reports lag.
  Size each ring for the expected burst and handle lag explicitly. The
  controller treats lag on any of its inputs as a fault, because it
  cannot know which event it lost. A slow consumer of a request ring is
  told it lagged and loses the overwritten requests, so size each request
  ring for the longest pause of its consumer.
- Completing the writes before handling another event orders the
  controller's work. Each record becomes visible independently. A crash
  can occur between the snapshot, mode and command writes.
- A reply must identify the request it answers, for example by work item
  and attempt. Equal timestamps can occur, so timestamp comparison alone
  cannot establish that a reply was written after state entry.
- Writing a request establishes that the controller issued it. Evidence
  of completion comes from the device protocol. Restoring a phase
  snapshot alone cannot establish whether a physical action occurred.
- A mode read is a snapshot. It gates; it never proves that a transition
  happened or that a peer has seen it (§2.4).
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
| Current value from a consumer | `Consumer::<T>::latest() -> Option<Stamped<T>>` | Reads the buffer's current value through `DynBuffer::peek`, the read already behind `record.latest()` and AimX `record.get`. `None` before the first write and for rings. Moves no subscriber. | A second reader, a merged poll and a cached copy in every mode-aware task | #549 |
| Writers checked after `build()` | none (fix) | `db.producer()`, `db.produce()` and remote writes on a record with a `.source()` or transform fail. | A second writer racing a source unnoticed | #530 (PR #533) |
| Single writer | Registrar `.single_writer()` | Build fails if the record has more than one writer among `.source()`, transform output, inbound link and remote write access. `AimDb::producer` on such a record fails if any writer exists or a producer was already handed out. | "One writer" as a code-review rule | #550 (after #530) |
| One declaration per key | none (build check) | A second `configure` of a key fails `build()` with `key already declared; declare each record once`, even with the same type and buffer configuration, and its closure does not run (063 §5.5). One declaration owns the record's type, buffer and writers (§3.4). | Declaration order silently deciding the buffer | #551 (PR #555) |
| Linked `value` field | none (fix) | The AimX server takes a `write` payload as the record itself and never unwraps it (design 047), so a type with a field named `value` arrives unchanged. | Wrapping or renaming fields by hand | #529 (PR #522) |
| Mailbox in Tokio's budget | none (fix) | The Tokio `Mailbox` reader takes part in the task's cooperative budget, like the ring (`broadcast`) and `SingleLatest` (`watch`) readers: once the budget is spent it returns `Pending` and keeps its value. Without this, a `WaitSet` whose higher-priority ring is held back by the budget hands a lower-priority mailbox's value out first. | Ordering a `WaitSet` around the adapter | #559 (open) |

### 6.2 Implemented in phase 1

Also generic record behaviour; neither encodes modes, phases or policy.

| Item | API | Behaviour | Replaces in user code |
| --- | --- | --- | --- |
| Input merge | `WaitSet<E>`: `new()`, `on(reader, map)`, `async wait(&mut Deadline) -> Waited<E>`; `enum Waited<E> { Event(E), Timeout, Closed }` | Polls the deadline first, then the inputs in registration order: an expired deadline returns `Timeout` even with inputs ready (§3.5). `map: FnMut(Result<Stamped<T>, DbError>) -> Option<E>`; `None` skips the value and keeps polling that input. A closed input is passed to `map` once, then no longer polled. Returns `Closed` when every input is closed and no deadline is armed, instead of waiting forever. `no_std` with `alloc`, runtime-neutral. | The hand-written `poll_fn` merge |
| Entry deadline | `Deadline::new(&RuntimeContext, Option<Duration>)`, `Deadline::none()`, `is_armed()` | Wraps `RuntimeContext::sleep`. Fires once, then behaves as unarmed. Dropping it cancels the timeout: it is never reported. On Wasm the underlying `setTimeout` still runs to its end; nothing polls it. | An `Option<BoxFuture>` polled by hand |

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

Tests: Tokio integration tests for `WaitSet` and `Deadline` covering
priority, skipping, lag, close, `Closed`, an expired deadline winning
over a ready input, deadline fire-once and cancel on drop. `WaitSet` and `Deadline` also build for `thumbv8m.main-none-eabihf`
and `wasm32-unknown-unknown`.

### 6.3 Stays application code

| Concern | Where it lives |
| --- | --- |
| The mode enum and `mode_of` | The controller's crate |
| `admit`, rejection types, reject-or-queue choice | Each task or device crate |
| Phases, events, `next`, `timeout`, restart policy | The controller's crate, as pure functions |
| The entry loop (§3.3) built on `WaitSet` and `Deadline` | The controller's crate |
| Request identity and attempts in command and reply types | The record contracts |
| `register` / `register_peer` and placement | The controller's crate |
| Heartbeat or connection-state records for other instances | The application, until phase 2 |
| Durability and liveliness across devices (§4) | The connector, for example a DDS QoS mapping |
| Decision requests, advice bounds and fallback | The controller's crate |

## 7. Reference shape after phase 1

A camera system: the controller configures the camera, waits for its
acknowledgement with up to three attempts, then moves to `Ready` or
`Fault`. An acquisition task acquires on external triggers only while
the system is `Ready`.

### 7.1 Records

```rust
pub const MODE:    Name<Mode>         = Name::new("sys.mode");
pub const CAM_CFG: Name<CameraCfg>    = Name::new("cam.cfg");
pub const CAM_ACK: Name<CfgApplied>   = Name::new("cam.cfg.applied");
pub const TRIGGER: Name<AcqTrigger>   = Name::new("acq.trigger");
pub const RESULT:  Name<AcqResult>    = Name::new("acq.result");

pub fn register(b: &mut AimDbBuilder<R>) {
    b.configure(MODE,    |r| r.buffer(BufferCfg::SingleLatest).single_writer());
    b.configure(CAM_CFG, |r| r.buffer(BufferCfg::SingleLatest).single_writer());
    b.configure(CAM_ACK, |r| r.buffer(BufferCfg::SpmcRing { capacity: 8 }));
    b.configure(TRIGGER, |r| r.buffer(BufferCfg::SpmcRing { capacity: 8 }));
    b.configure(RESULT,  |r| r.buffer(BufferCfg::SpmcRing { capacity: 16 }));
}
```

### 7.2 Policy

```rust
#[derive(Clone, Copy, Debug)]
pub enum Phase { Configuring { attempt: u8 }, Ready, Fault }

pub enum Event { CfgApplied { attempt: u8 }, Timeout, InputFault }

pub fn mode_of(p: Phase) -> Mode {
    match p {
        Phase::Configuring { .. } => Mode::Preparing,
        Phase::Ready => Mode::Ready,
        Phase::Fault => Mode::Fault,
    }
}

pub fn next(p: Phase, ev: Event) -> Option<Phase> {
    match (p, ev) {
        (_, Event::InputFault) => Some(Phase::Fault),
        (Phase::Configuring { attempt }, Event::CfgApplied { attempt: a }) if a == attempt =>
            Some(Phase::Ready),
        (Phase::Configuring { attempt }, Event::Timeout) if attempt < 2 =>
            Some(Phase::Configuring { attempt: attempt + 1 }),
        (Phase::Configuring { .. }, Event::Timeout) => Some(Phase::Fault),
        _ => None, // stale acknowledgement or irrelevant event
    }
}

pub fn timeout(p: Phase) -> Option<Duration> {
    matches!(p, Phase::Configuring { .. }).then_some(Duration::from_secs(2))
}

pub fn cfg_for(attempt: u8) -> CameraCfg {
    CameraCfg { exposure_us: 1000 + 200 * attempt as u32, attempt }
}
```

### 7.3 Controller

```rust
pub struct CtlHandles {
    pub mode: Producer<Mode>,
    pub cfg: Producer<CameraCfg>,
    pub ack: Reader<CfgApplied>,
}

pub async fn controller(ctx: RuntimeContext, h: CtlHandles) {
    let mut ws = WaitSet::new().on(h.ack, |r| Some(match r {
        Ok(v) => Event::CfgApplied { attempt: v.value.attempt },
        Err(_) => Event::InputFault,
    }));

    let mut phase = Phase::Configuring { attempt: 0 };
    let mut last_mode = None;
    loop {
        // Entry (§3.3): mode before commands, one deadline per entry.
        let mode = mode_of(phase);
        if last_mode != Some(mode) {
            h.mode.produce(mode);
            last_mode = Some(mode);
        }
        if let Phase::Configuring { attempt } = phase {
            h.cfg.produce(cfg_for(attempt));
        }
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

(A real controller also writes `ctl.phase` with its entry counter; it is
left out here for brevity. In `Fault` with every input closed, the loop
should stop rather than re-enter `Fault`.)

### 7.4 Mode-aware task

```rust
pub async fn acquisition(
    trigger: Consumer<AcqTrigger>,
    mode: Consumer<Mode>,
    results: Producer<AcqResult>,
) {
    let mut triggers = trigger.subscribe();
    while let Ok(t) = triggers.recv().await {
        let result = match admit(mode.latest().map(|m| m.value)) {
            Ok(()) => acquire(&t.value).await,
            Err(reason) => AcqResult::Rejected { id: t.value.id, reason },
        };
        results.produce(result);
    }
}
```

### 7.5 Wiring and tests

```rust
let mut b = AimDbBuilder::new().runtime(adapter);
records::register(&mut b);
let (db, runner) = b.build().await?;

let ctl = CtlHandles {
    mode: db.producer(MODE)?,
    cfg: db.producer(CAM_CFG)?,
    ack: db.consumer(CAM_ACK)?.subscribe(), // subscribe before spawning
};
spawn(controller(ctx.clone(), ctl));
spawn(acquisition(db.consumer(TRIGGER)?, db.consumer(MODE)?, db.producer(RESULT)?));
spawn(runner.run());
```

```rust
#[test]
fn stale_ack_ignored_then_fault_after_three_timeouts() {
    let p = Phase::Configuring { attempt: 1 };
    assert!(next(p, Event::CfgApplied { attempt: 0 }).is_none());
    let p = next(p, Event::Timeout).unwrap();
    assert!(matches!(next(p, Event::Timeout), Some(Phase::Fault)));
    assert_eq!(admit(Some(mode_of(Phase::Fault))), Err(Rejected::NotReady(Mode::Fault)));
}
```

The application writes the policy, one controller loop and one line of
mode check per task. Everything else is ordinary record usage.

## 8. Prototype evidence

Two throwaway prototypes, not merged, ran on Tokio with simulated
devices, before phase 1. They used a hand-written poll where §3.5 now
uses `WaitSet`, and had no mode record. The scenario: a work item starts a
sequence of configure, acknowledge, request and result, with up to three
attempts, each with an adjusted configuration value; after the third
failed result the controller issues an abort request.

**The first prototype** built a framework that derived commands from
subscriptions to the phase record. With the phase record on
`SingleLatest`, the abort request was lost in 50 of 50 runs when the work
item was cancelled right after the third failed result. This is why the
controller writes commands directly, and why a mode change must never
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
Embassy (where the controller needs its own task), crash recovery,
restore through `aimdb-persistence` (the prototype restored from another
instance's latest value), links other than one UDS connection on one
host, reconnects (the linked runs never reconnected; see #548), a real LLM as advisor (the prototype's advisor is scripted; an
LLM's latency sets the decision timeout), and the mode record and
mode-aware tasks of §2, which postdate the prototypes. No startup loss
was seen over that link, but the prototype did not establish why: a link
whose replies travel on a separate connection, or a device that writes
before it is asked, may still race the inbound subscription.

## 9. Phase 2 (after phase 1 lands)

Phase 2 starts once §6.2 is implemented and the reference shape of §7
runs against it. Candidates, none committed:

- **`aimdb-flow` crate.** A `Policy` trait (`next`, `timeout`, `enter`)
  and a `run` function that owns the entry loop of §3.3: entry counter,
  mode-before-commands, one deadline per entry, cancel on exit. Kept out of
  core because it encodes one orchestration style. Adopt it only if a
  real application (the camera system is the first candidate) shows the
  loop being rewritten or gotten wrong.
- **Link gaps reported as lag.** An inbound link that detects a gap
  reports lag on the local ring, so the controller's lag rule covers
  replies lost on a link and co-located and linked deployments behave the
  same (§8, reply burst).
- **Link connection state as a record.** Each link publishes its state in
  a core record, so a controller reacts to a lost peer without a
  hand-made heartbeat (§4).
- Deferred with the framework: a controller test harness, state views in
  Architect, and reusable sub-sequences.
