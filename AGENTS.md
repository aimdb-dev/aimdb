# Building AimDB applications and examples

Before implementing or changing an application or example, read the
[usage guide](docs/aimdb-usage-guide.md) and pick the closest working
[example](examples/README.md). Check APIs and Cargo features against the
revision you are building.

- Start with typed keys and shared contracts. Identify the writer, readers,
  buffer and transport for each record.
- Keep the builder readable. Prefer registered sources, transforms, taps
  and standard connectors. Explain the missing capability before adding
  custom infrastructure.
- For replaceable sensors, select simulation or hardware at compile time.
  Keep simulation dependencies out of the hardware build.
- For crate choice and core concepts, the [knowledge bundle](docs/knowledge/index.md)
  (Open Knowledge Format) summarises each crate, concept and playbook with
  sources. The documents it cites stay authoritative.
- Follow the [implementation and review checklist](docs/aimdb-agent-checklist.md).
  Run the relevant example and report what you observed, including any
  paths you could not verify.
