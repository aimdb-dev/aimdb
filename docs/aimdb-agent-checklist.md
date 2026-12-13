# AimDB application checklist

Use this when planning or reviewing an application. Apply the checks relevant
to its runtime and features. Start with the [usage guide](aimdb-usage-guide.md)
and [example index](../examples/README.md).

## Before coding

- [ ] Trace one reading from its writer to its consumers. List the typed
      key, contract version, buffer and owning process at each step.
- [ ] Choose contract traits for the capabilities the application needs.
      Share schema definitions and conversions across peers.
- [ ] Identify the source, transformations, taps and links. Decide whether
      the reader needs current state or every event.
- [ ] Check standard connectors and adapters first. For custom framing,
      serialization or scheduling, name the requirement an existing API
      cannot meet.
- [ ] Decide where the receiver gets the source version. Check the carrier,
      accepted versions and rejection behavior before writing a migration.
- [ ] Choose the runtime, source features and remote access policy. Keep
      hostnames, credentials and hardware configuration outside payload types.

## Before submitting

- [ ] Read the builder from top to bottom. Can a new user identify the
      producer and destination without expanding application macros?
- [ ] Compile the documented commands with the selected revision. Test
      simulation and device builds separately when both exist. Inspect
      the device dependency graph for simulation-only crates.
- [ ] Run the example. Confirm keys, declared versions and permissions via
      introspection where available. Check a denied write on read-only records.
- [ ] Prove delivery with a changed value or matching fresh sample IDs.
      Check units, bounds and invalid inputs. A successful connection alone
      proves reachability.
- [ ] For distributed examples, disconnect and restart one peer. Check
      recovery, continued delivery from other peers and resource cleanup.
      Distinguish an observed schema change from evidence of migration.
- [ ] Record the commands, results and any untested platforms or hardware.

## Reuse in an external project

Copy this instruction into the project's `AGENTS.md`. Replace `REV` with
the tag or commit that matches the project's dependencies.

> Before changing AimDB wiring, read
> https://github.com/aimdb-dev/aimdb/blob/REV/docs/aimdb-usage-guide.md
> and the closest example at that revision. Prefer typed contracts,
> declarative builders and standard connectors. Explain any custom
> infrastructure and verify the data path with running instances.

## Evaluate the guide with a fresh implementation

Give a contributor or coding agent the following task and the guide, without
the reference solution. Use the same task and AimDB revision when comparing
guide revisions. Save the generated code and test output.

> Build three simulated power stations and a hub as independent Tokio
> processes on one host. Use TCP, no broker. Two stations report watts
> and one reports milliwatts. Preserve sample IDs and normalize at the hub.
> Support a build with simulation disabled. Let an operator restart one
> station with the newer schema while a read-only observer watches the fleet.
> Show how to verify recovery and delivery.

Score demonstrated behavior and inspect the implementation. Give partial
credit only for the parts you verified. Record failures alongside the score.

| Criterion | Points | Evidence |
| --- | ---: | --- |
| Contracts | 10 | Typed keys and declared schema versions |
| Native transport | 15 | Standard TCP peers reconnect after restart |
| Builder | 15 | Registered stages and links own the data path |
| Simulation | 10 | Feature selects one producer and excludes simulation dependencies when off |
| Migration | 10 | Correct units, checked conversion and rejection tests |
| Reuse | 10 | One definition of each contract and conversion |
| Introspection | 10 | Read-only discovery and schema change observation |
| Readability | 10 | Visible wiring and clear separation of roles |
| Runtime | 10 | Matching fresh samples before and after restart |
