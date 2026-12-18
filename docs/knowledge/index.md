---
okf_version: "0.3"
title: AimDB knowledge bundle
description: Crates, core concepts and playbooks of AimDB, the typed real-time Rust dataplane from MCU to cloud. Use it to choose crates, understand records, buffers, contracts and connectors, and follow setup procedures.
license: Apache-2.0
x-aimdb-source-revision: "3cc731c729c2895a3d12a5a10eaa8f6bf3e5e1ef"
---

# AimDB knowledge bundle

An [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md)
v0.3 bundle about AimDB. Each page lists its sources in frontmatter and
attributes claims with footnotes; the source documents in this repository
remain authoritative. Start with the concepts, then the crate you need.

# Contents

* [Concepts](concepts/) - Records and keys, contracts, buffers, pipeline stages, links, connectors, runtimes, AimX, timestamps, orchestration
* [Crates](crates/) - One page per workspace crate and tool, with version, features and caveats
* [Playbooks](playbooks/) - Build an application, set up Embassy, write a connector, evolve a contract, pin versions

# Start here

* [Records and typed keys](concepts/records-and-keys.md) - What a record is and how to declare it
* [Build an AimDB application](playbooks/build-an-application.md) - The end-to-end procedure, for people and agents
* [aimdb-core](crates/aimdb-core.md) - The engine every application depends on

# Maintaining this bundle

Pages were generated, then reviewed by a maintainer; trust tiers follow the
`verified` field. A change in meaning updates `generated.at`, and the page
needs a new review. Validate with the OKF reference validator:

```bash
python3 skills/okf-generate/scripts/validate.py docs/knowledge
```

(run from a checkout of the OKF repository). CI runs the same check.
