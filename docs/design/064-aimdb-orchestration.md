# 064 — Orchestration with AimDB records

**Status — Prototype findings, December 2026. A general `aimdb-flow` API is deferred.**

## Controller

Orchestration decides what a system does next: configure a device, issue a request, wait for its result, retry with different settings, or give up. Keep that policy in one Rust controller. The controller reads event records, keeps its current phase in a record, and writes command records. The tasks that execute commands exchange records with the controller and need no knowledge of its phases.

Write the policy as pure functions: the next phase for an event, the timeout of the active phase, and the phase to resume after a restore. The controller only moves values between records and those functions, so the policy can be tested without records or a runtime.

## Records and buffers

| Record | Meaning | Buffer |
| --- | --- | --- |
| Phase (`ctl.phase`) | Current phase, its data, and an entry counter | `SingleLatest` |
| Context and configuration (`ctl.context`, `dev.cfg`) | Current parameters, and the desired configuration of a device | `SingleLatest` |
| Events (`work.item`, `dev.cfg.applied`, `job.result`) | Incoming work, configuration acknowledgements, and request results | Separate `SpmcRing` records |
| Requests (`job.request`, `job.abort`) | Individual requests, each carrying the data its consumer needs | Separate `SpmcRing` records |

A configuration is state: a device task that subscribes late still reads the current one. Requests and replies are events, and each needs a ring.

## One entry, separate writes

The controller handles one input event or active-state timeout at a time. On every state entry, including a self-transition, it increments the entry counter, writes the phase snapshot, and issues each command for that entry before handling another event. Leaving a state cancels its timeout. Context updates are read when evaluating an event and never cause a transition.

For example, entering `Aborting(job_7)` writes the new snapshot to `ctl.phase` and writes `Abort(job_7)` directly to `job.abort`. If the next event moves the controller to `Idle`, a dashboard may see only `Idle`. An abort consumer subscribed before the write can still read the request while its ring entry is retained. Deriving commands from a subscription to the phase record loses that property.

If a consumer needs to observe every phase entry, add a separate `StateEntered { step, phase }` ring and publish to it from the same entry handler. A gap in snapshot steps tells a dashboard it skipped entries. Only the entry stream carries those intermediate values. A controller requires no entry stream to issue commands.

## Running the controller

The controller runs as its own task. It does not hold an `AimDb` handle: it is built from a bundle of typed handles (a producer per record it writes, a reader per record it reads), taken before the task is spawned. Taking the readers first means no input written after that point can be missed; a missing or mistyped record fails at startup; and the bundle lists exactly what the controller reads and writes.

The controller's crate also declares its records: one `register` function names each record, its type and its buffer, and a placement decides where the device-side records live. With `Local` they are declared in the controller's instance, next to the device tasks. With `Linked` the commands are linked out and the replies linked in, and a `register_peer` function declares the same records in the device's instance with write access for commands only. The controller, its handle bundle and the device tasks do not change between the two.

- Buffers are built by runtime-specific registrar extensions, so a runtime-neutral `register` takes a small hook that builds a buffer from a `BufferCfg`.
- Declaring a record twice with the same type is accepted, and the later declaration's buffer silently wins. Give each record one declarer: the controller's crate declares the records it writes and reads, and device crates take handles.
- Co-located is the default. A linked controller costs a second instance, a connector and a hop per command and reply, and it loses lag detection on replies (see below).

## Merging inputs

The controller waits on all of its inputs in one hand-written poll (`Reader::poll_recv` for each input, plus the active timer). A reader only consumes a value when it returns it, so the inputs that were not chosen keep their values. The merge adds no heap allocation per event.

There is no order across records. When writes to several inputs are ready together, the controller's fixed poll order decides which it handles first, not the order in which they were written. Poll replies and results before external changes, so a result that is ready together with a cancellation of its work item still completes. A cancellation handled before the result arrives is a different case and needs its own transition; the prototype treats it as a fault.

## Several instances

Workloads can run in separate AimDB instances. The controller code does not change; where its handles come from does.

- **One process.** Take each handle from the instance that owns the record and pass them together. Stamps then come from two clocks and cannot be compared: a reply written after a state entry can carry a smaller stamp than the entry. Matching replies on their request identity is unaffected.
- **Separate processes or machines.** The controller takes all its handles from its own instance, and commands and replies cross with record links (`link_to` for commands, `link_from` for replies). A linked value is stamped when it arrives in the local record, so local stamps stay ordered. The ring rules hold only after arrival; the transport decides what is lost, duplicated or reordered on the way, which reply matching and timeouts absorb. A reply lost before the link forwarded it is not reported as lag in the controller's ring: the inbound link logs the gap and continues, so the controller sees nothing until the step timeout. Size the device-side reply rings for the link, not only for the controller.

**When an instance stops.** Stopping an instance's runner drops its tasks but not its records, so readers held by the controller stay open and nothing tells it: only the step timeout ends the wait. When the instance itself is dropped, its readers close; the controller treats a closed input as a fault and stops polling that input. Watch other instances explicitly (a heartbeat or connection-state record) if a step timeout is too slow a signal.

## Decision points

An advisor outside the controller, such as an LLM off the device, can make chosen decisions without becoming the controller. In a decision phase the controller writes a request to a `ctl.decision.request` ring and waits on a `ctl.decision.reply` ring. It treats advice like any reply:

- The reply identifies the request it answers (work item and attempt); late and stale advice is ignored.
- The controller checks advice against its own bounds (value ranges, an attempt cap). Advice outside them is counted and discarded.
- A timeout, discarded advice, or a closed reply input falls back to the built-in policy. A missing or wrong advisor costs one decision timeout, never a stall.
- Lag on the reply ring is counted but is not a fault, unlike lag on other inputs: otherwise whoever can write advice could fault the controller by flooding it.
- The controller still writes every command. Advice selects among transitions; it never writes a command record.

An advisor on another machine reaches the two records through the remote-access interface (`aimdb-client` or a tool built on it). Only the reply record is writable from outside (`allow_write_key`); the controller, its handles and its timing stay on the device. A decision phase is resumed after a restore: asking again is harmless, because advice changes nothing until the controller accepts it.

## Restart

The latest phase value is a restore point. Restoring it does not restore the physical world, so each phase that issues a request needs a restart policy:

| Restored phase | Policy | Reason |
| --- | --- | --- |
| Waiting for a configuration acknowledgement | Resume; write the configuration again | Configuration is state; writing it again is harmless |
| Waiting for a request's result | Fault; issue no request | Whether the request was executed is unknown |
| Waiting for advice | Resume; ask again | Advice has no effect until accepted |
| No command pending | Resume | Nothing to repeat |

The entry counter continues from the restored value. Repeating a request after a restore is safe only if its consumer treats repeats as harmless.

## Delivery limits

- A ring preserves order within that record for each subscriber. Subscription starts at the time of subscription. Overflow reports lag. Size each ring for the expected burst and handle lag explicitly. The controller treats lag on any of its inputs as a fault, because it cannot know which event it lost. A slow consumer of a request ring is told it lagged and loses the overwritten requests, so size each request ring for the longest pause of its consumer.
- Completing the writes before handling another event orders the controller's work. Each record becomes visible independently. A crash can occur between the snapshot and command writes.
- A reply must identify the request it answers, for example by work item and attempt. Equal timestamps can occur, so timestamp comparison alone cannot establish that a reply was written after state entry.
- Writing a request establishes that the controller issued it. Evidence of completion comes from the device protocol. Restoring a phase snapshot alone cannot establish whether a physical action occurred.
- An outbound link writes the serialized record unwrapped, and the AimX server takes a top-level `value` field as its `{"value": …}` wrapper. A linked record type with a field named `value` therefore loses every write, and the server discards the error. Until core fixes this, wrap linked payloads as `{"value": …}` or avoid that field name.
- The controller writes through producer handles taken after `build()`, which the build-time writer check does not see: a record that already has a `.source()` still hands out a producer, and the build succeeds. Keep each command record's single writer visible in code review.

## Prototype evidence and scope

Two throwaway prototypes, not merged, run on Tokio with simulated devices. The scenario: a work item starts a sequence of configure, acknowledge, request and result, with up to three attempts, each with an adjusted configuration value; after the third failed result the controller issues an abort request.

**The first prototype** built a framework that derived commands from subscriptions to the phase record. With the phase record on `SingleLatest`, the abort request was lost in 50 of 50 runs when the work item was cancelled right after the third failed result. This is why the controller writes commands directly.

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

The controller crate is runtime-neutral (`no_std` with `alloc`) and cross-compiled for Cortex-M (`thumbv8m.main-none-eabihf`) and WASM (`wasm32-unknown-unknown`). Unverified: hardware behavior, running under Embassy (where the controller needs its own task), crash recovery, restore through `aimdb-persistence` (the prototype restored from another instance's latest value), links other than one UDS connection on one host, and a real LLM as advisor (the prototype's advisor is scripted; an LLM's latency sets the decision timeout). No startup loss was seen over that link, but the prototype did not establish why: a link whose replies travel on a separate connection, or a device that writes before it is asked, may still race the inbound subscription.

An application controller can hold ordinary AimDB producer handles for its phase and commands. This document proposes no core API change. Revisit framework support when a concrete application demonstrates a requirement the existing record APIs cannot meet.

Deferred with the framework: a controller test harness, state views in Architect, and reusable sub-sequences.
