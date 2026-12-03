# AimDB Makefile
# Simple automation for common development tasks

.PHONY: ros2-interop help build test clean clean-embedded fmt fmt-check clippy doc all check test-embedded test-wasm wasm wasm-test wasm-test-deps examples deny audit security publish publish-check readme-check check-no-sim check-no-globals check-toolchain-pin bench-gate
.DEFAULT_GOAL := help
.PHONY: check-feature-matrix

include mk/feature-matrix.mk

# Separate target dir for embedded checks so an interrupted example build
# (cargo build --target thumbv7em-none-eabihf) cannot leave corrupted .rmeta
# files that break the next cargo check run (E0786).  Clean it with
# `make clean-embedded`.
EMBEDDED_CHECK_TARGET_DIR := target/embedded-check

# Disable incremental compilation to avoid "Stale file handle" linker errors
# on Docker overlay filesystems when many cargo invocations run in sequence
# with different feature sets (as the test/check targets do).
export CARGO_INCREMENTAL := 0

# Colors for output
GREEN := \033[0;32m
YELLOW := \033[0;33m
BLUE := \033[0;34m
RED := \033[0;31m

# Crates that must never appear in aimdb-sync's --no-default-features graph.
# `tokio` is the obvious one; `libc` is here because it defaults to a `std`
# feature, so a target-specific dependency added for a std-only path (the
# pthread_atfork fork detector) silently un-no_std's the crate if it is not
# marked optional and gated behind `std`.
SYNC_NO_STD_FORBIDDEN := tokio|libc
# The embedded MQTT backend runs on any target with a `StreamDialer`, so no
# executor, network stack, adapter or logger may reach its graph.
MQTT_EMBEDDED_FORBIDDEN := embassy-net|embassy-executor|embassy-time|static_cell|aimdb-embassy-adapter|defmt|embedded-hal-async
MQTT_DEPENDENCY_FORBIDDEN := embedded-io|embedded-hal|tokio
# The `zenoh` crate (not `zenoh-nostd`/`zenoh-keyexpr`) and tokio are std-only.
ZENOH_EMBEDDED_FORBIDDEN := (^|[^-])zenoh v[0-9]|tokio
# `cargo deny check` sees default features only, which leave `zenoh` out.
ZENOH_DENY := cargo deny --features "std,transport-tls,transport-quic,transport-ws,auth-usrpwd" --manifest-path aimdb-zenoh-connector/Cargo.toml
# The guards below grep `cargo tree`'s stdout only — never `2>&1`. Cargo writes
# progress to stderr, so on a cold cache "Downloaded embedded-hal-nb v1.0.0"
# matches these patterns and fails the build.
NC := \033[0m # No Color

## Show available commands
help:
	@printf "$(GREEN)AimDB Development Commands$(NC)\n"
	@printf "\n"
	@printf "  $(YELLOW)Core Commands:$(NC)\n"
	@printf "    build         Build all components (std + embedded)\n"
	@printf "    test          Run all tests (std + embedded)\n"
	@printf "    examples      Build all example projects\n"
	@printf "    fmt           Format code\n"
	@printf "    fmt-check     Check code formatting (CI mode)\n"
	@printf "    clippy        Run linter\n"
	@printf "    doc           Generate docs\n"
	@printf "    clean         Clean build artifacts\n"
	@printf "\n"
	@printf "  $(YELLOW)Testing Commands:$(NC)\n"
	@printf "    check                Comprehensive development check (fmt + clippy + all tests)\n"
	@printf "    test-embedded        Test embedded/MCU cross-compilation compatibility\n"
	@printf "    test-build-info-link Build-info section in linked fixture binaries (slow)\n"
	@printf "    test-wasm            Test WASM cross-compilation compatibility\n"
	@printf "    readme-check         Verify the README quickstart matches its compiled example\n"
	@printf "    ros2-interop         ros2:// against a ROS 2 distribution in Docker (DISTRO=lyrical)\n"
	@printf "    bench-gate           Assert connector allocations and single-decode migration\n"
	@printf "\n"
	@printf "  $(YELLOW)Security & Quality:$(NC)\n"
	@printf "    deny                 Check dependencies (licenses, advisories, bans)\n"
	@printf "    audit                Audit dependencies for known vulnerabilities\n"
	@printf "    security             Run all security checks (deny + audit)\n"
	@printf "\n"
	@printf "  $(YELLOW)Release Management:$(NC)\n"
	@printf "    publish-check        Dry-run the full publish set (no git commit required)\n"
	@printf "    publish              Publish all crates to crates.io (requires clean git state)\n"
	@printf "\n"
	@printf "  $(YELLOW)WASM Commands:$(NC)\n"
	@printf "    wasm                 Build WASM adapter with wasm-pack\n"
	@printf "    wasm-test            Run WASM tests in headless browser\n"
	@printf "    wasm-test-deps       Install Chrome + matching chromedriver for wasm-test\n"
	@printf "\n"
	@printf "  $(YELLOW)Convenience:$(NC)\n"
	@printf "    all           Build everything\n"

## Core commands
check-feature-matrix:
	python3 tools/check_feature_matrix.py

build:
	@printf "$(GREEN)Building AimDB (all valid combinations)...$(NC)\n"
	@printf "$(YELLOW)  → Building aimdb-build-info (no_std, build helper)$(NC)\n"
	cargo build --package aimdb-build-info
	cargo build --package aimdb-build-info $(call cargo-features,aimdb-build-info.build)
	@printf "$(YELLOW)  → Building aimdb-cdr (alloc, no_std)$(NC)\n"
	cargo build --package aimdb-cdr
	cargo build --package aimdb-cdr --no-default-features
	@printf "$(YELLOW)  → Building aimdb-zenoh-connector (std, embedded)$(NC)\n"
	cargo build --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std)
	cargo build --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded)
	@printf "$(YELLOW)  → Building aimdb-data-contracts (std)$(NC)\n"
	cargo build --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2)
	@printf "$(YELLOW)  → Building aimdb-data-contracts (no_std)$(NC)\n"
	cargo build --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc)
	@printf "$(YELLOW)  → Building aimdb-data-contracts (no_std + format-neutral linkable)$(NC)\n"
	cargo build --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable)
	@printf "$(YELLOW)  → Building aimdb-data-contracts (no_std + linkable-postcard)$(NC)\n"
	cargo build --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-postcard)
	@printf "$(YELLOW)  → Building aimdb-data-contracts (no_std + linkable-json + migratable)$(NC)\n"
	cargo build --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-json+migratable)
	@printf "$(YELLOW)  → Building aimdb-core (no_std + alloc)$(NC)\n"
	cargo build --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc)
	@printf "$(YELLOW)  → Building aimdb-core (std platform)$(NC)\n"
	cargo build --package aimdb-core $(call cargo-features,aimdb-core.std+tracing+observability)
	@printf "$(YELLOW)  → Building aimdb-core (no_std + alloc + observability)$(NC)\n"
	cargo build --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+observability)
	@printf "$(YELLOW)  → Building aimdb-core (no_std + alloc + connector-session contracts)$(NC)\n"
	cargo build --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+connector-session)
	@printf "$(YELLOW)  → Building aimdb-core (std + connector-session engines)$(NC)\n"
	cargo build --package aimdb-core $(call cargo-features,aimdb-core.std+connector-session)
	@printf "$(YELLOW)  → Building tokio adapter$(NC)\n"
	cargo build --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.tokio-runtime+tracing+observability)
	@printf "$(YELLOW)  → Building tokio adapter (runtime-neutral transports)$(NC)\n"
	cargo build --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.net)
	@printf "$(YELLOW)  → Building tokio adapter (embedded-io streams)$(NC)\n"
	cargo build --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.embedded-io)
	@printf "$(YELLOW)  → Building sync wrapper$(NC)\n"
	cargo build --package aimdb-sync
	@printf "$(YELLOW)  → Building sync wrapper (no_std)$(NC)\n"
	cargo build --package aimdb-sync --no-default-features
	@printf "$(YELLOW)  → Asserting no std-only crates in sync wrapper (no_std)$(NC)\n"
	@err=$$(mktemp); \
	out=$$(cargo tree -p aimdb-sync --no-default-features -e features,no-dev 2>$$err) || { \
		printf "$(RED)✗ cargo tree failed — refusing to pass vacuously:$(NC)\n"; \
		cat $$err; rm -f $$err; exit 1; \
	}; \
	rm -f $$err; \
	if printf '%s\n' "$$out" | grep -qiE '$(SYNC_NO_STD_FORBIDDEN)'; then \
		printf "$(RED)✗ a std-only crate leaked into the no_std build$(NC)\n"; \
		printf '%s\n' "$$out" | grep -iE '$(SYNC_NO_STD_FORBIDDEN)'; exit 1; \
	fi
	@printf "$(BLUE)✓ no_std graph is free of $(SYNC_NO_STD_FORBIDDEN)$(NC)\n"
	@printf "$(YELLOW)  → Building CLI tools$(NC)\n"
	cargo build --package aimdb-cli
	@printf "$(YELLOW)  → Building MCP server$(NC)\n"
	cargo build --package aimdb-mcp
	@printf "$(YELLOW)  → Building persistence backend$(NC)\n"
	cargo build --package aimdb-persistence
	@printf "$(YELLOW)  → Building persistence SQLite backend$(NC)\n"
	cargo build --package aimdb-persistence-sqlite
	@printf "$(YELLOW)  → Building KNX connector$(NC)\n"
	cargo build --package aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.nodefault.std)
	@printf "$(YELLOW)  → Building WebSocket connector (server + client)$(NC)\n"
	cargo build --package aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.server+client)
	@printf "$(YELLOW)  → Building UDS connector$(NC)\n"
	cargo build --package aimdb-uds-connector
	@printf "$(YELLOW)  → Building serial connector (neutral: framer + sugar, no adapter)$(NC)\n"
	cargo build --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.connector)
	@printf "$(YELLOW)  → Building serial connector (tokio)$(NC)\n"
	cargo build --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.std)
	@printf "$(YELLOW)  → Building TCP connector (tokio)$(NC)\n"
	cargo build --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault.std)
	@printf "$(YELLOW)  → Building WASM adapter$(NC)\n"
	cargo build --package aimdb-wasm-adapter --target wasm32-unknown-unknown $(call cargo-features,aimdb-wasm-adapter.wasm-runtime)
	@printf "$(YELLOW)  → Building benchmarking infrastructure (host-only, incl. benches)$(NC)\n"
	cargo build --package aimdb-bench --benches

test: test-operational-events test-build-info-link
	@printf "$(GREEN)Running all tests (valid combinations)...$(NC)\n"
	@printf "$(YELLOW)  → Testing aimdb-build-info (no_std, build helper)$(NC)\n"
	cargo test --package aimdb-build-info
	cargo test --package aimdb-build-info $(call cargo-features,aimdb-build-info.build)
	@printf "$(YELLOW)  → Testing aimdb-cdr (alloc, no_std)$(NC)\n"
	cargo test --package aimdb-cdr
	cargo test --package aimdb-cdr --no-default-features
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (std)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2+lock)
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (no_std + alloc + format-neutral linkable)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable)
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (no_std + alloc + linkable-postcard)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-postcard)
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (no_std + alloc + linkable-json + migratable)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-json+migratable)
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (no_std + alloc + ros2)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+ros2)
	@printf "$(YELLOW)  → Testing aimdb-data-contracts (no_std + alloc + linkable-cdr)$(NC)\n"
	cargo test --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-cdr)
	@printf "$(YELLOW)  → Testing aimdb-core (no_std + alloc)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc)
	@printf "$(YELLOW)  → Testing aimdb-core (std platform)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+tracing)
	@printf "$(YELLOW)  → Testing aimdb-core (std + observability)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+tracing+observability)
	@printf "$(YELLOW)  → Testing aimdb-core (no_std + alloc + observability)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+observability)
	@printf "$(YELLOW)  → Testing aimdb-core (log destination: gate, first-wins, target)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+log)
	@printf "$(YELLOW)  → Testing aimdb-core (both destinations: once each)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+log+tracing) --test log_facade_delivery
	@printf "$(YELLOW)  → Testing aimdb-core (no_std + alloc + remote)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+remote)
	@printf "$(YELLOW)  → Testing aimdb-core (start-order-seed)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+start-order-seed) --test start_order_seed
	@printf "$(YELLOW)  → Testing aimdb-core remote module$(NC)\n"
	cargo test --package aimdb-core --lib $(call cargo-features,aimdb-core.std) remote::
	@printf "$(YELLOW)  → Testing aimdb-core connector-session (contracts object-safety)$(NC)\n"
	cargo test --package aimdb-core --lib $(call cargo-features,aimdb-core.std+connector-session) session::
	@printf "$(YELLOW)  → Testing aimdb-core connector-session engines (session_engine)$(NC)\n"
	cargo test --package aimdb-core $(call cargo-features,aimdb-core.std+connector-session) --test session_engine
	@printf "$(YELLOW)  → Testing aimdb-client (engine-based AimX client + UDS round-trip)$(NC)\n"
	cargo test --package aimdb-client
	@printf "$(YELLOW)  → Testing aimdb-client (endpoint resolver, serial transport arm)$(NC)\n"
	cargo test --package aimdb-client $(call cargo-features,aimdb-client.nodefault.transport-serial)
	@printf "$(YELLOW)  → Testing aimdb-client (endpoint resolver, TCP transport arm)$(NC)\n"
	cargo test --package aimdb-client $(call cargo-features,aimdb-client.nodefault.transport-tcp)
	@printf "$(YELLOW)  → Testing tokio adapter$(NC)\n"
	cargo test --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.tokio-runtime+tracing)
	@printf "$(YELLOW)  → Testing tokio adapter (with observability)$(NC)\n"
	cargo test --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.tokio-runtime+tracing+observability)
	@printf "$(YELLOW)  → Testing tokio adapter (runtime-neutral transports)$(NC)\n"
	cargo test --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.net)
	@printf "$(YELLOW)  → Testing tokio adapter (embedded-io streams)$(NC)\n"
	cargo test --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.embedded-io)
	@printf "$(YELLOW)  → Testing embassy adapter (host, no executor: buffers, join-queue, connector spine, doctests)$(NC)\n"
	cargo test --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+embassy-sync+embassy-time+connectors)
	@printf "$(YELLOW)  → Testing embassy adapter (host: runtime-neutral transports, UART + UDP over two embassy-net stacks)$(NC)\n"
	cargo test --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net)
	@printf "$(YELLOW)  → Testing embassy adapter (host: the neutral clock; --lib only, embassy-time's uptime timestamp collides with the test binaries')$(NC)\n"
	cargo test --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net+embassy-sync+embassy-time) --lib
	@printf "$(YELLOW)  → Testing WASM adapter (host lib: buffer semantics + shared contract suite; browser layer runs via wasm-test)$(NC)\n"
	cargo test --package aimdb-wasm-adapter --no-default-features --lib
	@printf "$(YELLOW)  → Testing WASM adapter (host lib with observability)$(NC)\n"
	cargo test --package aimdb-wasm-adapter $(call cargo-features,aimdb-wasm-adapter.nodefault.observability) --lib
	@printf "$(YELLOW)  → Testing sync wrapper$(NC)\n"
	cargo test --package aimdb-sync
	@printf "$(YELLOW)  → Testing sync wrapper (no_std)$(NC)\n"
	cargo test --package aimdb-sync --no-default-features
	@printf "$(YELLOW)  → Testing sync wrapper (log destination; guards the mirrored feature)$(NC)\n"
	cargo test --package aimdb-sync $(call cargo-features,aimdb-sync.log) --test log_facade
	@printf "$(YELLOW)  → Testing MQTT demo contracts (keys, aimdb.lock)$(NC)\n"
	cargo test --package mqtt-connector-demo-common $(call cargo-features,mqtt-connector-demo-common.std)
	@printf "$(YELLOW)  → Testing embedded-check-fixture (contracts against aimdb.lock, migration chain)$(NC)\n"
	cargo test --package embedded-check-fixture
	cargo test -p rolling-contracts-n -p rolling-contracts-n1 -p rolling-contracts-changed
	@printf "$(YELLOW)  → Testing sync wrapper (data-contracts: set_value family)$(NC)\n"
	cargo test --package aimdb-sync $(call cargo-features,aimdb-sync.data-contracts)
	@printf "$(YELLOW)  → Testing CLI tools$(NC)\n"
	cargo test --package aimdb-cli
	@printf "$(YELLOW)  → Testing CLI tools (YAML output)$(NC)\n"
	cargo test --package aimdb-cli $(call cargo-features,aimdb-cli.yaml)
	@printf "$(YELLOW)  → Testing MCP server$(NC)\n"
	cargo test --package aimdb-mcp
	@printf "$(YELLOW)  → Testing MCP server (serial: one session for every tool)$(NC)\n"
	cargo test --package aimdb-mcp $(call cargo-features,aimdb-mcp.transport-serial) --test serial_session
	@printf "$(YELLOW)  → Testing persistence backend$(NC)\n"
	cargo test --package aimdb-persistence
	@printf "$(YELLOW)  → Testing persistence SQLite backend$(NC)\n"
	cargo test --package aimdb-persistence-sqlite
	@printf "$(YELLOW)  → Testing Zenoh connector (std)$(NC)\n"
	cargo test --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std)
	@printf "$(YELLOW)  → Testing Zenoh connector (embedded, no_std+alloc)$(NC)\n"
	cargo test --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded)
	@printf "$(YELLOW)  → Testing MQTT connector (tokio, no TLS backend)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std)
	@printf "$(YELLOW)  → Testing MQTT connector (tokio + native-tls)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std+tokio-native-tls)
	@printf "$(YELLOW)  → Testing MQTT connector (tokio + rustls)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std+tokio-rustls)
	@printf "$(YELLOW)  → Testing KNX connector$(NC)\n"
	cargo test --package aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.nodefault.std)
	@printf "$(YELLOW)  → Testing WebSocket connector (server + client: unit, real-socket e2e, AimDB round-trip)$(NC)\n"
	cargo test --package aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.server+client)
	@printf "$(YELLOW)  → Testing WebSocket connector client-only build$(NC)\n"
	cargo test --package aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.nodefault.client) --lib
	@printf "$(YELLOW)  → Testing UDS connector$(NC)\n"
	cargo test --package aimdb-uds-connector
	@printf "$(YELLOW)  → Testing serial connector (tokio: COBS framing + AimX round-trip over a duplex)$(NC)\n"
	cargo test --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.std)
	@printf "$(YELLOW)  → Testing serial connector (embassy: COBS framing + client-engine smoke on the EmbassyAdapter clock)$(NC)\n"
	cargo test --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault._test-embassy)
	@printf "$(YELLOW)  → Testing TCP connector (tokio: length-prefix framing + AimX loopback)$(NC)\n"
	cargo test --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-tokio)
	@printf "$(YELLOW)  → Testing TCP connector (embassy: socket recycle + concurrent slots + redial over an embassy-net loopback)$(NC)\n"
	cargo test --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-embassy-loopback) --test embassy_loopback
	@printf "$(YELLOW)  → Testing TCP connector (accept pool over two embassy-net stacks)$(NC)\n"
	cargo test --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-embassy-loopback) --test accept_pool
	@printf "$(YELLOW)  → Testing MQTT connector (broker session loop against a fake broker)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-embassy-broker) --test embassy_broker
	@printf "$(YELLOW)  → Testing MQTT connector (embedded backend over TokioNet, reconnect)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test tokio_broker
	@printf "$(YELLOW)  → Testing MQTT connector (both backends, one broker, one process)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-backend-parity) --test backend_parity
	@printf "$(YELLOW)  → Testing MQTT connector (allocations per round trip, both backends)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-backend-parity) --test alloc_round_trip
	@printf "$(YELLOW)  → Testing MQTT connector (mqtts:// against a pinned self-signed root)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tls-broker) --test tls_broker
	@printf "$(YELLOW)  → Testing MQTT connector (event-driven session: wake cadence, partial packets, QoS 1)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test session_loop
	@printf "$(YELLOW)  → Testing MQTT connector (embedded packet-size limits against a fake broker)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test write_ring_proofs
	@printf "$(YELLOW)  → Testing MQTT connector (the same criteria over mqtts://)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tls-broker) --test tls_session
	@printf "$(YELLOW)  → Testing MQTT connector (no_std unit tests: framing, deadlines, TLS duplex)$(NC)\n"
	cargo test --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded-tls+critical-section-std-impl) --lib
	@printf "$(YELLOW)  → Checking compatibility and logging features$(NC)\n"
	cargo check -p aimdb-core -p aimdb-client -p aimdb-data-contracts -p aimdb-tokio-adapter $(call cargo-features,host.compatibility)
	cargo check -p aimdb-serial-connector -p aimdb-tcp-connector -p aimdb-uds-connector $(call cargo-features,host.connector-logging)

fmt:
	@printf "$(GREEN)Formatting code (workspace members only)...$(NC)\n"
	@for pkg in aimdb-derive aimdb-build-info aimdb-cdr aimdb-data-contracts aimdb-core aimdb-client aimdb-embassy-adapter aimdb-tokio-adapter aimdb-wasm-adapter aimdb-sync aimdb-persistence aimdb-persistence-sqlite aimdb-mqtt-connector aimdb-zenoh-connector aimdb-knx-connector aimdb-websocket-connector aimdb-uds-connector aimdb-serial-connector aimdb-tcp-connector aimdb-cli aimdb-mcp sync-api-demo tokio-mqtt-connector-demo embassy-mqtt-connector-demo tokio-knx-connector-demo embassy-knx-connector-demo embassy-serial-connector-demo embassy-bench-stm32h5 embedded-check-fixture rolling-contracts-n rolling-contracts-n1 rolling-contracts-changed hello-mailbox hello-mailbox-async hello-single-latest hello-single-latest-async hello-spmc-ring hello-spmc-ring-async aimdb-bench; do \
		printf "$(YELLOW)  → Formatting $$pkg$(NC)\n"; \
		cargo fmt -p $$pkg 2>/dev/null || true; \
	done
	@printf "$(GREEN)✓ Formatting complete!$(NC)\n"

fmt-check:
	@printf "$(GREEN)Checking code formatting (workspace members only)...$(NC)\n"
	@FAILED=0; \
	for pkg in aimdb-derive aimdb-build-info aimdb-cdr aimdb-data-contracts aimdb-core aimdb-client aimdb-embassy-adapter aimdb-tokio-adapter aimdb-wasm-adapter aimdb-sync aimdb-persistence aimdb-persistence-sqlite aimdb-mqtt-connector aimdb-zenoh-connector aimdb-knx-connector aimdb-websocket-connector aimdb-uds-connector aimdb-serial-connector aimdb-tcp-connector aimdb-cli aimdb-mcp sync-api-demo tokio-mqtt-connector-demo embassy-mqtt-connector-demo tokio-knx-connector-demo embassy-knx-connector-demo embassy-serial-connector-demo embassy-bench-stm32h5 embedded-check-fixture rolling-contracts-n rolling-contracts-n1 rolling-contracts-changed hello-mailbox hello-mailbox-async hello-single-latest hello-single-latest-async hello-spmc-ring hello-spmc-ring-async aimdb-bench; do \
		printf "$(YELLOW)  → Checking $$pkg$(NC)\n"; \
		if ! cargo fmt -p $$pkg -- --check 2>&1; then \
			printf "$(RED)❌ Formatting check failed for $$pkg$(NC)\n"; \
			FAILED=1; \
		fi; \
	done; \
	if [ $$FAILED -eq 1 ]; then \
		printf "$(RED)✗ Formatting check failed! Run 'make fmt' to fix.$(NC)\n"; \
		exit 1; \
	fi
	@printf "$(GREEN)✓ All packages properly formatted!$(NC)\n"

clippy: clippy-operational-events
	cargo clippy --package check-no-globals --all-targets -- -D warnings
	@printf "$(GREEN)Running clippy (all valid combinations)...$(NC)\n"
	@printf "$(YELLOW)  → Clippy on aimdb-derive$(NC)\n"
	cargo clippy --package aimdb-derive --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-build-info (no_std, build helper)$(NC)\n"
	cargo clippy --package aimdb-build-info --all-targets -- -D warnings
	cargo clippy --package aimdb-build-info $(call cargo-features,aimdb-build-info.build) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-cdr (alloc, no_std)$(NC)\n"
	cargo clippy --package aimdb-cdr --all-targets -- -D warnings
	cargo clippy --package aimdb-cdr --no-default-features --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (std)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2+lock) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc) -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc + format-neutral linkable)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc + linkable-postcard)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-postcard) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc + linkable-json + migratable)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-json+migratable) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc + ros2)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+ros2) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-data-contracts (no_std + alloc + linkable-cdr)$(NC)\n"
	cargo clippy --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-cdr) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (no_std + alloc)$(NC)\n"
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc) --all-targets -- -D warnings
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+start-order-seed) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (no_std + alloc + remote)$(NC)\n"
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+remote) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (std)$(NC)\n"
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.std+tracing+observability) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (connector-session contracts, no_std + alloc and std)$(NC)\n"
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc+connector-session) --all-targets -- -D warnings
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.std+connector-session) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (log destination, alone and beside tracing)$(NC)\n"
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.std+log) --all-targets -- -D warnings
	cargo clippy --package aimdb-core $(call cargo-features,aimdb-core.std+log+tracing) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on tokio adapter$(NC)\n"
	cargo clippy --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.tokio-runtime+tracing+observability) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on tokio adapter (runtime-neutral transports)$(NC)\n"
	cargo clippy --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.net) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on tokio adapter (embedded-io streams)$(NC)\n"
	cargo clippy --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.embedded-io) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on embassy adapter$(NC)\n"
	cargo clippy --package aimdb-embassy-adapter --target thumbv7em-none-eabihf $(call cargo-features,aimdb-embassy-adapter.embassy-runtime) -- -D warnings
	@printf "$(YELLOW)  → Clippy on embassy adapter with network support$(NC)\n"
	cargo clippy --package aimdb-embassy-adapter --target thumbv7em-none-eabihf $(call cargo-features,aimdb-embassy-adapter.embassy-runtime+embassy-net-support) -- -D warnings
	@printf "$(YELLOW)  → Clippy on embassy adapter (runtime-neutral transports, target and host tests)$(NC)\n"
	cargo clippy --package aimdb-embassy-adapter --target thumbv7em-none-eabihf $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net+embassy-runtime) -- -D warnings
	cargo clippy --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net) --all-targets -- -D warnings
	cargo clippy --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net+embassy-sync+embassy-time) --lib -- -D warnings
	@printf "$(YELLOW)  → Clippy on embedded-check-fixture (production and sim builds)$(NC)\n"
	cargo clippy --package embedded-check-fixture --target thumbv7em-none-eabihf -- -D warnings
	cargo clippy --package embedded-check-fixture --target thumbv7em-none-eabihf $(call cargo-features,embedded-check-fixture.sim) -- -D warnings
	cargo clippy -p rolling-contracts-n -p rolling-contracts-n1 -p rolling-contracts-changed --all-targets -- -D warnings
	cargo clippy --package embedded-check-fixture --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on sync wrapper$(NC)\n"
	cargo clippy --package aimdb-sync --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on sync wrapper (no_std)$(NC)\n"
	cargo clippy --package aimdb-sync --no-default-features --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on sync wrapper (data-contracts)$(NC)\n"
	cargo clippy --package aimdb-sync $(call cargo-features,aimdb-sync.data-contracts) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on sync wrapper (log destination)$(NC)\n"
	cargo clippy --package aimdb-sync $(call cargo-features,aimdb-sync.log) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on client library$(NC)\n"
	cargo clippy --package aimdb-client --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on client library (serial transport arm)$(NC)\n"
	cargo clippy --package aimdb-client $(call cargo-features,aimdb-client.nodefault.transport-serial) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on client library (TCP transport arm)$(NC)\n"
	cargo clippy --package aimdb-client $(call cargo-features,aimdb-client.nodefault.transport-tcp) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on CLI tools$(NC)\n"
	cargo clippy --package aimdb-cli --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on CLI tools (serial transport)$(NC)\n"
	cargo clippy --package aimdb-cli $(call cargo-features,aimdb-cli.transport-serial) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on CLI tools (TCP transport)$(NC)\n"
	cargo clippy --package aimdb-cli $(call cargo-features,aimdb-cli.transport-tcp) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on CLI tools (YAML output)$(NC)\n"
	cargo clippy --package aimdb-cli $(call cargo-features,aimdb-cli.yaml) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on MCP server$(NC)\n"
	cargo clippy --package aimdb-mcp --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on MCP server (serial transport)$(NC)\n"
	cargo clippy --package aimdb-mcp $(call cargo-features,aimdb-mcp.transport-serial) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on persistence backend$(NC)\n"
	cargo clippy --package aimdb-persistence --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on persistence SQLite backend$(NC)\n"
	cargo clippy --package aimdb-persistence-sqlite --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on KNX connector (std)$(NC)\n"
	cargo clippy --package aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.nodefault.std) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on KNX connector (neutral, no_std+alloc)$(NC)\n"
	cargo clippy --package aimdb-knx-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-knx-connector.nodefault.connector) -- -D warnings
	@printf "$(YELLOW)  → Clippy on Zenoh connector (std)$(NC)\n"
	cargo clippy --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std) --all-targets -- -D warnings
	cargo clippy --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std+tracing+transport-tls+transport-quic+transport-ws+auth-usrpwd) -- -D warnings
	@printf "$(YELLOW)  → Clippy on Zenoh connector (embedded, no_std+alloc)$(NC)\n"
	cargo clippy --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded) --all-targets -- -D warnings
	cargo clippy --package aimdb-zenoh-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded) -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (tokio, no TLS backend)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (tokio + native-tls)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std+tokio-native-tls) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (tokio + rustls)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std+tokio-rustls) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (neutral, no_std+alloc)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded) -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (Embassy bundle + defmt)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (neutral + TLS)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded-tls) -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (Embassy + TLS + defmt)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime+embassy-tls+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on KNX connector (neutral + defmt)$(NC)\n"
	cargo clippy --package aimdb-knx-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-knx-connector.nodefault.connector+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on aimdb-core (no_std + defmt log destination)$(NC)\n"
	cargo clippy --package aimdb-core --target thumbv7em-none-eabihf $(call cargo-features,aimdb-core.nodefault.alloc+connector-session+remote+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on Zenoh connector (embedded + defmt)$(NC)\n"
	cargo clippy --package aimdb-zenoh-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on WebSocket connector$(NC)\n"
	cargo clippy --package aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.server+client) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on UDS connector$(NC)\n"
	cargo clippy --package aimdb-uds-connector --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on serial connector (tokio)$(NC)\n"
	cargo clippy --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.std) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on serial connector (embassy)$(NC)\n"
	cargo clippy --package aimdb-serial-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-serial-connector.nodefault._test-embassy) -- -D warnings
	@printf "$(YELLOW)  → Clippy on serial connector (embassy + defmt)$(NC)\n"
	cargo clippy --package aimdb-serial-connector --target thumbv7em-none-eabihf $(call cargo-features,aimdb-serial-connector.nodefault._test-embassy+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on TCP connector (tokio)$(NC)\n"
	cargo clippy --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-tokio) --all-targets -- -D warnings
	@printf "$(YELLOW)  → Clippy on TCP connector (embassy)$(NC)\n"
	cargo clippy --package aimdb-tcp-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-tcp-connector.nodefault.connector) -- -D warnings
	@printf "$(YELLOW)  → Clippy on TCP connector (embassy + defmt)$(NC)\n"
	cargo clippy --package aimdb-tcp-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-tcp-connector.nodefault.connector+defmt) -- -D warnings
	@printf "$(YELLOW)  → Clippy on TCP connector (embassy-net loopback smoke, host)$(NC)\n"
	cargo clippy --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-embassy-loopback) --test embassy_loopback -- -D warnings
	@printf "$(YELLOW)  → Clippy on TCP connector (accept pool, host)$(NC)\n"
	cargo clippy --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault._test-embassy-loopback) --test accept_pool -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (broker session loop, host)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-embassy-broker) --test embassy_broker -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (embedded backend over TokioNet)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test tokio_broker -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (backend parity)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-backend-parity) --test backend_parity -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (allocations per round trip)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-backend-parity) --test alloc_round_trip -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (mqtts:// host smoke)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tls-broker) --test tls_broker -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (event-driven session criteria)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test session_loop -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (embedded packet-size limits)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tokio-broker) --test write_ring_proofs -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (the same criteria over mqtts://)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault._test-tls-broker) --test tls_session -- -D warnings
	@printf "$(YELLOW)  → Clippy on MQTT connector (no_std unit tests)$(NC)\n"
	cargo clippy --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded-tls+critical-section-std-impl) --lib --tests -- -D warnings
	@printf "$(YELLOW)  → Clippy on WASM adapter$(NC)\n"
	cargo clippy --package aimdb-wasm-adapter --target wasm32-unknown-unknown $(call cargo-features,aimdb-wasm-adapter.wasm-runtime) -- -D warnings
	@printf "$(YELLOW)  → Clippy on benchmarking infrastructure (host-only, incl. benches)$(NC)\n"
	cargo clippy --package aimdb-bench --all-targets -- -D warnings

# Doc links are public API: one pointing at a private or feature-gated item
# breaks the published page, and nothing else in `check` looks at rustdoc.
doc: export RUSTDOCFLAGS := -D warnings
doc:
	@printf "$(GREEN)Generating dual-platform documentation...$(NC)\n"
	@# Create directory structure
	@mkdir -p target/doc-final/cloud
	@mkdir -p target/doc-final/embedded
	@printf "$(YELLOW)  → Building cloud/edge documentation$(NC)\n"
	cargo doc --package aimdb-data-contracts $(call cargo-features,aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2) --no-deps
	cargo doc --package aimdb-core $(call cargo-features,aimdb-core.std+tracing+observability) --no-deps
	cargo doc --package aimdb-tokio-adapter $(call cargo-features,aimdb-tokio-adapter.tokio-runtime+tracing+observability+net+embedded-io) --no-deps
	cargo doc --package aimdb-sync --no-deps
	cargo doc --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std) --no-deps
	cargo doc --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std) --no-deps
	cargo doc --package aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.nodefault.std) --no-deps
	cargo doc --package aimdb-cli --no-deps
	cargo doc --package aimdb-mcp --no-deps
	cargo doc --package aimdb-persistence --no-deps
	cargo doc --package aimdb-persistence-sqlite --no-deps
	cargo doc --package aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.server) --no-deps
	cargo doc --package aimdb-uds-connector --no-deps
	@# The serial and TCP connectors document a different item set per feature:
	@# `std` adds the host-only port/socket helpers, `connector` is the neutral
	@# half an MCU gets. Both legs run - a link from an ungated item to a gated
	@# one only breaks in the leg that lacks it (see the embedded section below).
	cargo doc --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.std) --no-deps
	cargo doc --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault.std) --no-deps
	cargo doc --package aimdb-client $(call cargo-features,aimdb-client.transport-serial+transport-tcp) --no-deps
	cargo doc --package aimdb-derive --no-deps
	cargo doc --package aimdb-build-info $(call cargo-features,aimdb-build-info.build) --no-deps
	cargo doc --package aimdb-cdr --no-deps
	@cp -r target/doc/* target/doc-final/cloud/
	@printf "$(YELLOW)  → Building embedded documentation$(NC)\n"
	cargo doc --package aimdb-core $(call cargo-features,aimdb-core.nodefault.alloc) --no-deps
	cargo doc --package aimdb-cdr --no-default-features --no-deps
	cargo doc --package aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.embassy-runtime+net) --no-deps
	cargo doc --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded) --no-deps
	cargo doc --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded-tls) --no-deps
	cargo doc --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime) --no-deps
	cargo doc --package aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-tls) --no-deps
	cargo doc --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded) --no-deps
	cargo doc --package aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.nodefault.connector) --no-deps
	cargo doc --package aimdb-serial-connector $(call cargo-features,aimdb-serial-connector.nodefault.connector) --no-deps
	cargo doc --package aimdb-tcp-connector $(call cargo-features,aimdb-tcp-connector.nodefault.connector) --no-deps
	@cp -r target/doc/* target/doc-final/embedded/
	@printf "$(YELLOW)  → Building WASM/browser documentation$(NC)\n"
	cargo doc --package aimdb-wasm-adapter --target wasm32-unknown-unknown $(call cargo-features,aimdb-wasm-adapter.wasm-runtime) --no-deps
	@printf "$(YELLOW)  → Creating main index page$(NC)\n"
	@cp docs/index.html target/doc-final/index.html
	@printf "$(BLUE)Documentation generated at: file://$(PWD)/target/doc-final/index.html$(NC)\n"

clean:
	@printf "$(GREEN)Cleaning...$(NC)\n"
	cargo clean
	@rm -rf $(EMBEDDED_CHECK_TARGET_DIR)

clean-embedded:
	@printf "$(GREEN)Cleaning embedded check artifacts...$(NC)\n"
	@rm -rf $(EMBEDDED_CHECK_TARGET_DIR)
	cargo clean --target thumbv7em-none-eabihf

## Testing commands
test-wasm:
	@printf "$(BLUE)Testing WASM cross-compilation compatibility...$(NC)\n"
	@printf "$(YELLOW)  → Checking aimdb-wasm-adapter on wasm32-unknown-unknown target$(NC)\n"
	cargo check --package aimdb-wasm-adapter --target wasm32-unknown-unknown $(call cargo-features,aimdb-wasm-adapter.wasm-runtime)
	@printf "$(GREEN)✓ WASM target compatibility verified!$(NC)\n"

test-embedded:
	@printf "$(BLUE)Testing embedded/MCU cross-compilation compatibility...$(NC)\n"
	@printf "$(YELLOW)  → Checking aimdb-build-info (no_std) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-build-info --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR)
	@printf "$(YELLOW)  → Checking aimdb-cdr (alloc, no_std) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-cdr --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR)
	cargo check --package aimdb-cdr --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) --no-default-features
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc)
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc + format-neutral linkable) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable)
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc + linkable-postcard) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-postcard)
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc + linkable-json + migratable) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-json+migratable)
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc + ros2) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc+ros2)
	@printf "$(YELLOW)  → Checking aimdb-data-contracts (no_std + alloc + linkable-cdr) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-data-contracts --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-data-contracts.nodefault.alloc+linkable-cdr)
	@printf "$(YELLOW)  → Checking embedded-check-fixture (Linkable contracts, migration chain, sources, links and a transform_join on Embassy) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package embedded-check-fixture --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR)
	@printf "$(YELLOW)  → Checking embedded-check-fixture (sim build: .simulate() on Embassy) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package embedded-check-fixture --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,embedded-check-fixture.sim)
	@printf "$(YELLOW)  → Checking aimdb-core (no_std minimal) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc)
	@printf "$(YELLOW)  → Checking aimdb-core (no_std + alloc + remote) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+remote)
	@printf "$(YELLOW)  → Checking aimdb-core session engines (no_std + connector-session) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+connector-session)
	@printf "$(YELLOW)  → Checking aimdb-core AimX codec + dispatch (full no_std AimX server: connector-session + remote) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+connector-session+remote)
	@printf "$(YELLOW)  → Checking aimdb-core (no_std/embassy) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc)
	@printf "$(YELLOW)  → Checking aimdb-core (no_std + log destination) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+log)
	@printf "$(YELLOW)  → Checking aimdb-core (no_std + defmt log destination) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+defmt)
	@printf "$(YELLOW)  → Checking aimdb-core (full no_std AimX server + defmt log destination) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-core --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-core.nodefault.alloc+connector-session+remote+defmt)
	@printf "$(YELLOW)  → Checking aimdb-embassy-adapter on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.embassy-runtime)
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.embassy-runtime+defmt)
	@printf "$(YELLOW)  → Checking aimdb-embassy-adapter with network support on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.embassy-runtime+embassy-net-support)
	@printf "$(YELLOW)  → Checking aimdb-embassy-adapter with observability on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.embassy-runtime+observability)
	@printf "$(YELLOW)  → Checking aimdb-embassy-adapter connector spine (connector-io) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.embassy-runtime+connector-io)
	@printf "$(YELLOW)  → Checking aimdb-embassy-adapter runtime-neutral transports, with and without the clock, on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net+embassy-runtime)
	cargo check --package aimdb-embassy-adapter --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+net)
	@printf "$(YELLOW)  → Checking aimdb-mqtt-connector (runtime-neutral embedded backend) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-mqtt-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded)
	@printf "$(YELLOW)  → Asserting no runtime crates in the embedded MQTT backend$(NC)\n"
	@err=$$(mktemp); \
	out=$$(cargo tree -p aimdb-mqtt-connector --target thumbv7em-none-eabihf --no-default-features --features "embedded" -e features,no-dev 2>$$err) || { \
		printf "$(RED)✗ cargo tree failed — refusing to pass vacuously:$(NC)\n"; \
		cat $$err; rm -f $$err; exit 1; \
	}; \
	rm -f $$err; \
	if printf '%s\n' "$$out" | grep -qiE '$(MQTT_EMBEDDED_FORBIDDEN)'; then \
		printf "$(RED)✗ a runtime crate leaked into the embedded MQTT graph$(NC)\n"; \
		printf '%s\n' "$$out" | grep -iE '$(MQTT_EMBEDDED_FORBIDDEN)'; exit 1; \
	fi
	@printf "$(BLUE)✓ embedded MQTT graph is free of $(MQTT_EMBEDDED_FORBIDDEN)$(NC)\n"
	@printf "$(YELLOW)  → Asserting the MQTT dependency is codec-only$(NC)\n"
	@err=$$(mktemp); \
	out=$$(cargo tree -p aimdb-mountain-mqtt --target thumbv7em-none-eabihf -e normal 2>$$err) || { \
		printf "$(RED)✗ cargo tree failed — refusing to pass vacuously:$(NC)\n"; \
		cat $$err; rm -f $$err; exit 1; \
	}; \
	rm -f $$err; \
	if printf '%s\n' "$$out" | grep -qiE '$(MQTT_DEPENDENCY_FORBIDDEN)'; then \
		printf "$(RED)✗ the MQTT dependency pulled a driver crate$(NC)\n"; \
		printf '%s\n' "$$out" | grep -iE '$(MQTT_DEPENDENCY_FORBIDDEN)'; exit 1; \
	fi
	@printf "$(BLUE)✓ mountain-mqtt is the codec alone$(NC)\n"
	@printf "$(YELLOW)  → Checking aimdb-zenoh-connector (embedded backend) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-zenoh-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded)
	@printf "$(YELLOW)  → Checking aimdb-zenoh-connector (embedded backend + defmt) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-zenoh-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-zenoh-connector.nodefault.embedded+defmt)
	@printf "$(YELLOW)  → Asserting no std-only Zenoh crates in the embedded Zenoh backend$(NC)\n"
	@err=$$(mktemp); \
	out=$$(cargo tree -p aimdb-zenoh-connector --target thumbv7em-none-eabihf --no-default-features --features "embedded" -e features,no-dev 2>$$err) || { \
		printf "$(RED)✗ cargo tree failed — refusing to pass vacuously:$(NC)\n"; \
		cat $$err; rm -f $$err; exit 1; \
	}; \
	rm -f $$err; \
	if printf '%s\n' "$$out" | grep -qE '$(ZENOH_EMBEDDED_FORBIDDEN)'; then \
		printf "$(RED)✗ a std-only crate leaked into the embedded Zenoh graph$(NC)\n"; \
		printf '%s\n' "$$out" | grep -E '$(ZENOH_EMBEDDED_FORBIDDEN)'; exit 1; \
	fi
	@printf "$(BLUE)✓ embedded Zenoh graph is free of the zenoh crate and tokio$(NC)\n"
	@printf "$(YELLOW)  → Asserting the std Zenoh backend leaves transport compression off$(NC)\n"
	@err=$$(mktemp); \
	out=$$(cargo tree -p aimdb-zenoh-connector --features "std,tracing,transport-tls,transport-quic,transport-ws" -e features -i zenoh-transport 2>$$err) || { \
		printf "$(RED)✗ cargo tree failed — refusing to pass vacuously:$(NC)\n"; \
		cat $$err; rm -f $$err; exit 1; \
	}; \
	rm -f $$err; \
	if printf '%s\n' "$$out" | grep -q 'zenoh-transport feature "transport_compression"'; then \
		printf "$(RED)✗ zenoh transport compression is enabled; RUSTSEC-2026-0041 is ignored only because it is not$(NC)\n"; exit 1; \
	fi
	@printf "$(BLUE)✓ zenoh transport compression is off$(NC)\n"
	@printf "$(YELLOW)  → Checking aimdb-mqtt-connector (Embassy bundle) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-mqtt-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime)
	@printf "$(YELLOW)  → Checking aimdb-mqtt-connector (Embassy + defmt) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-mqtt-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime+defmt)
	@printf "$(YELLOW)  → Checking aimdb-knx-connector (neutral, no_std+alloc) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-knx-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-knx-connector.nodefault.connector)
	@printf "$(YELLOW)  → Checking aimdb-knx-connector (neutral + defmt) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-knx-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-knx-connector.nodefault.connector+defmt)
	@printf "$(YELLOW)  → Checking aimdb-serial-connector (Embassy: full no_std AimX serial client+server) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-serial-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-serial-connector.nodefault._test-embassy)
	@printf "$(YELLOW)  → Checking aimdb-serial-connector (Embassy + defmt) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-serial-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-serial-connector.nodefault._test-embassy+defmt)
	@printf "$(YELLOW)  → Checking aimdb-tcp-connector (Embassy TCP client) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-tcp-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-tcp-connector.nodefault.connector)
	@printf "$(YELLOW)  → Checking aimdb-tcp-connector (Embassy TCP client + defmt) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-tcp-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-tcp-connector.nodefault.connector+defmt)
	@printf "$(YELLOW)  → Checking aimdb-sync (no_std) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-sync --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) --no-default-features
	@printf "$(YELLOW)  → Checking aimdb-mqtt-connector (runtime-neutral TLS) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-mqtt-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-mqtt-connector.nodefault.embedded-tls)
	@printf "$(YELLOW)  → Checking aimdb-mqtt-connector (Embassy + TLS) on thumbv7em-none-eabihf target$(NC)\n"
	cargo check --package aimdb-mqtt-connector --target thumbv7em-none-eabihf --target-dir $(EMBEDDED_CHECK_TARGET_DIR) $(call cargo-features,aimdb-mqtt-connector.nodefault.embassy-runtime+embassy-tls)

## Example projects
examples:
	@printf "$(GREEN)Building all example projects...$(NC)\n"
	@printf "$(YELLOW)  → Building sync-api-demo (synchronous API wrapper)$(NC)\n"
	cargo build --package sync-api-demo
	@printf "$(YELLOW)  → Building mqtt-connector-demo-common (shared MQTT demo code, runtime-agnostic)$(NC)\n"
	cargo build --package mqtt-connector-demo-common
	@printf "$(YELLOW)  → Building tokio-mqtt-connector-demo (native, tokio runtime)$(NC)\n"
	cargo build --package tokio-mqtt-connector-demo
	@printf "$(YELLOW)  → Building embassy-mqtt-connector-demo (embedded, embassy runtime)$(NC)\n"
	cargo build --package embassy-mqtt-connector-demo --target thumbv8m.main-none-eabihf
	@printf "$(YELLOW)  → Building knx-connector-demo-common (shared KNX demo code, runtime-agnostic)$(NC)\n"
	cargo build --package knx-connector-demo-common
	@printf "$(YELLOW)  → Building tokio-knx-connector-demo (native, tokio runtime)$(NC)\n"
	cargo build --package tokio-knx-connector-demo
	@printf "$(YELLOW)  → Building embassy-knx-connector-demo (embedded, embassy runtime)$(NC)\n"
	cargo build --package embassy-knx-connector-demo --target thumbv8m.main-none-eabihf
	@printf "$(YELLOW)  → Building embassy-serial-connector-demo (embedded, embassy runtime)$(NC)\n"
	cargo build --package embassy-serial-connector-demo --target thumbv8m.main-none-eabihf
	@printf "$(YELLOW)  → Checking its build-info section sits at 0x08000400, before .text at 0x08002000$(NC)\n"
	cargo run --quiet --package aimdb-build-info --example inspect -- target/thumbv8m.main-none-eabihf/debug/embassy-serial-connector-demo --section-addr 0x08000400 --text-addr 0x08002000
	@printf "$(YELLOW)  → Building embassy-bench-stm32h5 (B3 on-target profiling, embassy runtime)$(NC)\n"
	cargo build --package embassy-bench-stm32h5 --target thumbv8m.main-none-eabihf
	@printf "$(YELLOW)  → Building remote-access-demo (AimX server + client)$(NC)\n"
	cargo build --package remote-access-demo
	@printf "$(YELLOW)  → Building hello-mailbox (sync)$(NC)\n"
	cargo build --package hello-mailbox
	@printf "$(YELLOW)  → Building hello-mailbox-async $(NC)\n"
	cargo build --package hello-mailbox-async
	@printf "$(YELLOW)  → Building hello-single-latest$(NC)\n"
	cargo build --package hello-single-latest
	@printf "$(YELLOW)  → Building hello-single-latest-async$(NC)\n"
	cargo build --package hello-single-latest-async
	@printf "$(YELLOW)  → Building hello-spmc-ring$(NC)\n"
	cargo build --package hello-spmc-ring
	@printf "$(YELLOW)  → Building hello-spmc-ring-async$(NC)\n"
	cargo build --package hello-spmc-ring-async
	@printf "$(YELLOW)  → Building readme-quickstart (compiled README example)$(NC)\n"
	cargo build --package readme-quickstart
	@printf "$(GREEN)All examples built successfully!$(NC)\n"

## Security & Quality commands
deny:
	@printf "$(GREEN)Checking dependencies with cargo-deny...$(NC)\n"
	@if ! command -v cargo-deny >/dev/null 2>&1; then \
		printf "$(YELLOW)  ⚠ cargo-deny not found, installing...$(NC)\n"; \
		cargo install cargo-deny --locked; \
	fi
	@printf "$(YELLOW)  → Checking licenses$(NC)\n"
	@printf "$(YELLOW)  → Checking security advisories$(NC)\n"
	@printf "$(YELLOW)  → Checking banned dependencies$(NC)\n"
	@printf "$(YELLOW)  → Checking dependency sources$(NC)\n"
	cargo deny check
	@printf "$(YELLOW)  → Checking the Zenoh connector's std graph (not a default feature)$(NC)\n"
	$(ZENOH_DENY) check

audit:
	@printf "$(GREEN)Auditing dependencies for vulnerabilities...$(NC)\n"
	@if ! command -v cargo-audit >/dev/null 2>&1; then \
		printf "$(YELLOW)  ⚠ cargo-audit not found, installing...$(NC)\n"; \
		cargo install cargo-audit --locked; \
	fi
	cargo audit

security: deny audit
	@printf "$(GREEN)All security checks completed!$(NC)\n"
	@printf "$(BLUE)✓ Dependencies verified (licenses, advisories, bans)$(NC)\n"
	@printf "$(BLUE)✓ Known vulnerabilities checked$(NC)\n"

## Release Management commands
# Dry-runs the whole publish set, not one crate. Passing every package to a
# single `cargo publish` invocation lets Cargo resolve the workspace's internal
# `path` + `version` deps against the siblings being packaged alongside them, so
# a not-yet-published `aimdb-core 2.0.0` no longer fails the check — that needs
# Cargo >= 1.83, and the toolchain is pinned well above it.
#
# Two phases because `--no-verify` is per-invocation, not per-package:
#   1. package every crate (manifest, metadata, file list, version resolution)
#   2. verification-build the ones that compile on the host
publish-check:
	@printf "$(GREEN)Testing crates.io publish readiness ($(words $(PUBLISH_ORDER)) crates)...$(NC)\n"
	@printf "\n"
	@printf "$(YELLOW)  → Phase 1/2: packaging all $(words $(PUBLISH_ORDER)) crates (cross-resolved)$(NC)\n"
	@cargo publish --dry-run --no-verify $(foreach p,$(PUBLISH_ORDER),-p $(p))
	@printf "\n"
	@printf "$(YELLOW)  → Phase 2/2: verification builds ($(words $(PUBLISH_VERIFIABLE)) crates)$(NC)\n"
	@cargo publish --dry-run $(foreach p,$(PUBLISH_VERIFIABLE),-p $(p))
	@printf "\n"
	@printf "$(GREEN)✓ All $(words $(PUBLISH_ORDER)) crates are ready to publish!$(NC)\n"
	@printf "$(BLUE)ℹ  $(PUBLISH_HOST_UNBUILDABLE) was packaged but not verification-built (wasm32-only).$(NC)\n"

# Topological publish order over normal + build dependencies (issue #242).
# Verified against `cargo metadata`: every crate is listed after everything it
# depends on. Dev-dependencies are deliberately excluded from the ordering —
# they form cycles (aimdb-tokio-adapter <-> aimdb-uds-connector, and four more
# through aimdb-client), and every workspace-internal one is now path-only, so
# Cargo drops it from the packaged manifest.
PUBLISH_ORDER := \
	aimdb-derive \
	aimdb-build-info \
	aimdb-cdr \
	aimdb-core \
	aimdb-data-contracts \
	aimdb-embassy-adapter \
	aimdb-persistence \
	aimdb-tokio-adapter \
	aimdb-uds-connector \
	aimdb-knx-connector \
	aimdb-mqtt-connector \
	aimdb-zenoh-connector \
	aimdb-persistence-sqlite \
	aimdb-serial-connector \
	aimdb-sync \
	aimdb-tcp-connector \
	aimdb-wasm-adapter \
	aimdb-websocket-connector \
	aimdb-client \
	aimdb-cli \
	aimdb-mcp

# Crates `publish-check`'s verification phase leaves out, because
# `cargo publish` verifies on the host and these cannot build there.
#
# `aimdb-wasm-adapter`'s default `wasm-runtime` feature is a deliberate
# `compile_error!` off wasm32 (its web-sys bridge futures are !Send), so the
# host verification build can never succeed. Nothing in the workspace depends on
# it, so phase 1 still packages it — manifest, metadata and version resolution
# stay covered — and only the build is skipped.
#
# Narrower than PUBLISH_NO_VERIFY below on purpose: `aimdb-embassy-adapter` does
# verify on the host, and skips verification at publish time for an unrelated
# reason (see there).
PUBLISH_HOST_UNBUILDABLE := aimdb-wasm-adapter
PUBLISH_VERIFIABLE := $(filter-out $(PUBLISH_HOST_UNBUILDABLE),$(PUBLISH_ORDER))

# Crates published without a verification build.
#
# `aimdb-embassy-adapter` needs embassy-sync's `poll_next_message` /
# `poll_changed`. Those are merged upstream but absent from the released 0.8.0,
# so the workspace supplies them through `[patch.crates-io]` (Cargo.toml).
# Patches are never published, and the vendored copy carries the same `0.8.0`
# version number as the registry release, so no version mismatch flags it: the
# packaged crate's `embassy-sync` feature cannot build for a downstream user
# until a release carries those APIs. Drop this entry — and the patch — once
# one does (issue #242).
PUBLISH_NO_VERIFY := aimdb-embassy-adapter aimdb-wasm-adapter

publish:
	@printf "$(GREEN)Publishing AimDB crates to crates.io...$(NC)\n"
	@printf "$(YELLOW)⚠  This will publish crates in dependency order$(NC)\n"
	@printf "$(YELLOW)⚠  Ensure git state is clean and version tags are correct$(NC)\n"
	@printf "\n"
	@if [ -z "$$CI" ]; then \
		read -p "Continue with publish? [y/N] " -n 1 -r; \
		echo; \
		if [[ ! $$REPLY =~ ^[Yy]$$ ]]; then \
			printf "$(RED)Publish cancelled$(NC)\n"; \
			exit 1; \
		fi; \
	else \
		printf "$(BLUE)Running in CI mode - skipping confirmation$(NC)\n"; \
	fi
	@total=$(words $(PUBLISH_ORDER)); i=0; \
	for pkg in $(PUBLISH_ORDER); do \
		i=$$((i + 1)); \
		flags=""; \
		case " $(PUBLISH_NO_VERIFY) " in \
			*" $$pkg "*) flags="--no-verify";; \
		esac; \
		printf "$(YELLOW)  → Publishing $$pkg ($$i/$$total)$(NC)\n"; \
		cargo publish -p "$$pkg" $$flags || exit 1; \
		if [ "$$i" -lt "$$total" ]; then \
			printf "$(YELLOW)  → Waiting 10s for crates.io propagation...$(NC)\n"; \
			sleep 10; \
		fi; \
	done
	@printf "$(GREEN)✓ All $(words $(PUBLISH_ORDER)) crates published successfully!$(NC)\n"
	@printf "$(BLUE)🎉 AimDB v$(shell grep '^version' Cargo.toml | head -1 | cut -d '"' -f 2) is now live on crates.io!$(NC)\n"

## Benchmark gates
# Runs connector and migration allocation benches. The connector bench asserts its EXPECTED
# allocations per message and fails on any difference.
# Deterministic, so it gates CI without a quiet runner.
bench-gate:
	@printf "$(GREEN)Checking connector allocation counts...$(NC)\n"
	cargo bench --package aimdb-bench --bench b0_alloc_connector
	cargo bench --package aimdb-bench --bench b0_alloc_migration

## Interop
# ros2:// against a real ROS 2 distribution (rmw_zenohd and the ros2 CLI in
# Docker, host networking). DISTRO is a ros:<distro> image tag.
DISTRO ?= lyrical
ros2-interop:
	@printf "$(GREEN)ROS 2 interop on $(DISTRO)...$(NC)\n"
	cargo build --package aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std) --examples
	cargo build --package aimdb-cli
	./aimdb-zenoh-connector/tests/interop/ros2_interop.sh $(DISTRO)

## Drift guards
# The README quickstart is compiled as examples/readme-quickstart; this target
# fails when the README code block and the example diverge, or when the
# example no longer compiles (design 038 §2.6/§3.13).
readme-check:
	@printf "$(GREEN)Checking README quickstart against examples/readme-quickstart...$(NC)\n"
	@awk '/^```rust$$/{f=1;next} f&&/^```$$/{exit} f' README.md \
		| diff -u - examples/readme-quickstart/src/main.rs \
		|| { printf "$(RED)README quickstart drifted from examples/readme-quickstart/src/main.rs$(NC)\n"; exit 1; }
	cargo check --package readme-quickstart
	@printf "$(GREEN)✓ README quickstart is in sync and compiles$(NC)\n"

# Prove that simulation code (the dev-tier `simulatable` contract) never
# reaches a production binary. `rand` is the tracer: it is reachable iff
# `simulatable` is enabled (aimdb-data-contracts/src/simulatable.rs).
# The guard must not fail open:
# "rand is absent" is accepted only when `cargo tree -i rand` fails with its
# specific "did not match any packages" error — any other failure (missing
# submodule, typo'd package name, registry trouble) aborts the check instead of
# passing it vacuously. A positive control per crate asserts the sim build
# DOES find `rand`, proving the tracer still traces. Also asserts `simulatable`
# is not a default feature of the contracts crate (which would pull `rand` into
# its own default graph). `--target all` keeps target-specific dependencies,
# such as the fixture's MCU-only Embassy wiring, in the graph.
SIM_CRATES := embedded-check-fixture
check-no-sim:
	@printf "$(GREEN)Proving production graphs are simulation-free...$(NC)\n"
	@tree_rand() { cargo tree -p "$$1" $$2 --target all -e normal -i rand 2>&1; }; \
	assert_rand_free() { \
		if out=$$(tree_rand "$$1" "$$2"); then \
			printf "$(RED)✗ $$3$(NC)\n"; \
			exit 1; \
		elif ! printf '%s\n' "$$out" | grep -q 'did not match any packages'; then \
			printf "$(RED)✗ cargo tree for '$$1' failed for a reason other than 'rand is absent' — refusing to pass vacuously:$(NC)\n"; \
			printf '%s\n' "$$out"; \
			exit 1; \
		fi; \
	}; \
	for bin in $(SIM_CRATES); do \
		assert_rand_free "$$bin" "" "'$$bin' (default/production, no sim) pulls in 'rand' — simulation code leaked into production"; \
		printf "$(BLUE)✓ $$bin production graph is rand-free$(NC)\n"; \
		if ! tree_rand "$$bin" "--features sim" >/dev/null; then \
			printf "$(RED)✗ positive control failed: '$$bin --features sim' does not pull 'rand' — the tracer no longer traces, so the rand-free results above prove nothing$(NC)\n"; \
			exit 1; \
		fi; \
		printf "$(BLUE)✓ $$bin sim graph finds rand (tracer positive control)$(NC)\n"; \
	done; \
	assert_rand_free "aimdb-data-contracts" "" "aimdb-data-contracts pulls 'rand' with default features — 'simulatable' must never be a default feature"; \
	printf "$(BLUE)✓ 'simulatable' is not a default feature of aimdb-data-contracts$(NC)\n"; \
	printf "$(GREEN)✓ Production is simulation-free$(NC)\n"

# No library crate may install a process-global on its host's behalf.
# Applications may, so `tools/` and `examples/` are not scanned. The one exception: the fork detector owns the runtime thread it
# protects. Syntax-aware fixtures verify production rejection and test exclusion.
GLOBALS_SCANNED := aimdb-core aimdb-build-info aimdb-cdr aimdb-data-contracts aimdb-derive aimdb-client \
	aimdb-tokio-adapter aimdb-embassy-adapter aimdb-wasm-adapter aimdb-sync \
	aimdb-persistence aimdb-persistence-sqlite aimdb-mqtt-connector \
	aimdb-zenoh-connector aimdb-knx-connector aimdb-websocket-connector aimdb-uds-connector \
	aimdb-serial-connector aimdb-tcp-connector
check-no-globals:
	@printf "$(GREEN)Checking that no library crate installs a process-global...$(NC)\n"
	cargo test --quiet --package check-no-globals
	cargo run --quiet --package check-no-globals -- $(addsuffix /src/lib.rs,$(GLOBALS_SCANNED))


# The devcontainer image builds from the .devcontainer/ context, so it cannot
# read rust-toolchain.toml and has to repeat the channel in ARG RUST_VERSION.
# Nothing else keeps the two honest. Every lookup is checked for emptiness so a
# parse that quietly returns nothing cannot make this pass vacuously.
check-toolchain-pin:
	@printf "$(GREEN)Checking the devcontainer agrees with rust-toolchain.toml...$(NC)\n"
	@pin=$$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' rust-toolchain.toml); \
	arg=$$(sed -n 's/^ARG RUST_VERSION=\(.*\)$$/\1/p' .devcontainer/Dockerfile); \
	if [ -z "$$pin" ]; then \
		printf "$(RED)✗ no [toolchain] channel found in rust-toolchain.toml$(NC)\n"; exit 1; \
	fi; \
	if [ -z "$$arg" ]; then \
		printf "$(RED)✗ no ARG RUST_VERSION found in .devcontainer/Dockerfile$(NC)\n"; exit 1; \
	fi; \
	if [ "$$pin" != "$$arg" ]; then \
		printf "$(RED)✗ compiler drift: rust-toolchain.toml pins $$pin, .devcontainer/Dockerfile builds $$arg$(NC)\n"; \
		printf "$(YELLOW)  Update ARG RUST_VERSION in .devcontainer/Dockerfile to $$pin.$(NC)\n"; \
		exit 1; \
	fi; \
	printf "$(BLUE)✓ compiler pinned to $$pin on both sides$(NC)\n"; \
	targets=$$(sed -n 's/^targets[[:space:]]*=[[:space:]]*\[\(.*\)\]/\1/p' rust-toolchain.toml | tr -d '"' | tr ',' ' '); \
	if [ -z "$$targets" ]; then \
		printf "$(RED)✗ no targets found in rust-toolchain.toml$(NC)\n"; exit 1; \
	fi; \
	for t in $$targets; do \
		if ! grep -q "rustup target add $$t" .devcontainer/Dockerfile; then \
			printf "$(RED)✗ '$$t' is pinned in rust-toolchain.toml but the devcontainer never installs it$(NC)\n"; \
			exit 1; \
		fi; \
		printf "$(BLUE)✓ $$t present in both$(NC)\n"; \
	done; \
	components=$$(sed -n 's/^components[[:space:]]*=[[:space:]]*\[\(.*\)\]/\1/p' rust-toolchain.toml | tr -d '"' | tr ',' ' '); \
	if [ -z "$$components" ]; then \
		printf "$(RED)✗ no components found in rust-toolchain.toml$(NC)\n"; exit 1; \
	fi; \
	for c in $$components; do \
		if ! grep -q -- "-c $$c" .devcontainer/Dockerfile; then \
			printf "$(RED)✗ '$$c' is pinned in rust-toolchain.toml but the devcontainer never installs it$(NC)\n"; \
			exit 1; \
		fi; \
		printf "$(BLUE)✓ $$c present in both$(NC)\n"; \
	done; \
	printf "$(GREEN)✓ Devcontainer and rust-toolchain.toml agree$(NC)\n"

## Convenience commands
check: check-toolchain-pin fmt-check clippy test test-embedded test-wasm deny readme-check check-no-sim check-no-globals
	@printf "$(GREEN)Comprehensive development checks completed!$(NC)\n"
	@printf "$(BLUE)✓ Code formatting verified$(NC)\n"
	@printf "$(BLUE)✓ Linter passed$(NC)\n"
	@printf "$(BLUE)✓ All valid feature combinations tested$(NC)\n"
	@printf "$(BLUE)✓ Embedded target compatibility verified$(NC)\n"
	@printf "$(BLUE)✓ WASM target compatibility verified$(NC)\n"
	@printf "$(BLUE)✓ Dependencies verified (deny)$(NC)\n"
	@printf "$(BLUE)✓ README quickstart in sync and compiling$(NC)\n"
	@printf "$(BLUE)✓ No library crate installs a process-global$(NC)\n"
	@printf "$(BLUE)✓ Devcontainer and CI pinned to the same compiler$(NC)\n"

## WASM commands
wasm:
	@printf "$(GREEN)Building WASM adapter with wasm-pack...$(NC)\n"
	@if ! command -v wasm-pack >/dev/null 2>&1; then \
		printf "$(YELLOW)  ⚠ wasm-pack not found, installing...$(NC)\n"; \
		cargo install wasm-pack --locked; \
	fi
	cd aimdb-wasm-adapter && wasm-pack build --target web --out-dir pkg
	@printf "$(GREEN)✓ WASM build complete! Output in aimdb-wasm-adapter/pkg/$(NC)\n"

wasm-test:
	@printf "$(GREEN)Running WASM tests in headless browser...$(NC)\n"
	@if ! command -v wasm-pack >/dev/null 2>&1; then \
		printf "$(YELLOW)  ⚠ wasm-pack not found, installing...$(NC)\n"; \
		cargo install wasm-pack --locked; \
	fi
	@if ! command -v google-chrome >/dev/null 2>&1 && ! command -v chromium >/dev/null 2>&1; then \
		printf "$(RED)  ✗ No Chrome/Chromium on PATH — headless WASM tests need a browser.$(NC)\n"; \
		printf "$(YELLOW)    Run 'make wasm-test-deps' (or rebuild the devcontainer).$(NC)\n"; \
		exit 1; \
	fi
	@if ! command -v chromedriver >/dev/null 2>&1; then \
		printf "$(RED)  ✗ chromedriver not on PATH.$(NC)\n"; \
		printf "$(YELLOW)    Run 'make wasm-test-deps' — the copy wasm-pack downloads itself$(NC)\n"; \
		printf "$(YELLOW)    tracks Chrome stable and drifts out of sync with the installed browser.$(NC)\n"; \
		exit 1; \
	fi
	cd aimdb-wasm-adapter && CHROMEDRIVER="$$(command -v chromedriver)" wasm-pack test --headless --chrome
	@printf "$(GREEN)✓ WASM tests passed!$(NC)\n"

# Installs Chrome plus the chromedriver build that matches its major version.
# wasm-pack downloads a chromedriver on its own, but always the newest one, which
# refuses to drive an older Chrome ("only supports Chrome version N").  Pinning the
# driver to the installed browser is what keeps wasm-test reproducible.
wasm-test-deps:
	@printf "$(GREEN)Installing headless WASM test dependencies...$(NC)\n"
	@if ! command -v google-chrome >/dev/null 2>&1; then \
		printf "$(YELLOW)  → Installing google-chrome-stable$(NC)\n"; \
		curl -fsSL https://dl.google.com/linux/linux_signing_key.pub \
			| sudo gpg --dearmor -o /usr/share/keyrings/google-chrome.gpg; \
		echo "deb [arch=$$(dpkg --print-architecture) signed-by=/usr/share/keyrings/google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main" \
			| sudo tee /etc/apt/sources.list.d/google-chrome.list >/dev/null; \
		sudo apt-get update -qq; \
		sudo apt-get install -y -qq google-chrome-stable unzip; \
	fi
	@printf "$(YELLOW)  → Installing matching chromedriver$(NC)\n"
	@set -e; \
	major="$$(google-chrome --version | sed -E 's/[^0-9]*([0-9]+).*/\1/')"; \
	url="$$(curl -fsSL https://googlechromelabs.github.io/chrome-for-testing/known-good-versions-with-downloads.json \
		| jq -r --arg m "$$major." '[.versions[] | select(.version | startswith($$m))] | last \
			| .downloads.chromedriver[] | select(.platform == "linux64") | .url')"; \
	if [ -z "$$url" ] || [ "$$url" = "null" ]; then \
		printf "$(RED)  ✗ No chromedriver published for Chrome $$major$(NC)\n"; exit 1; \
	fi; \
	tmp="$$(mktemp -d)"; \
	curl -fsSL -o "$$tmp/chromedriver.zip" "$$url"; \
	unzip -oq "$$tmp/chromedriver.zip" -d "$$tmp"; \
	sudo install -m 0755 "$$tmp/chromedriver-linux64/chromedriver" /usr/local/bin/chromedriver; \
	rm -rf "$$tmp"
	@printf "$(GREEN)✓ $$(google-chrome --version) / $$(chromedriver --version | cut -d' ' -f1-2)$(NC)\n"

all: build test examples
	@printf "$(GREEN)Build and test completed!$(NC)\n"

# Library destination combinations for the internal operational reporters.
# Run separately from embedded bundles: Cargo feature unification across a
# workspace-wide all-features invocation would mix std and Embassy runtimes.
# The build-info section in real linked binaries: fixture packages built with
# a nested cargo (slow, so `#[ignore]`d in plain `cargo test`).
.PHONY: test-build-info-link
test-build-info-link:
	@printf "$(YELLOW)  → Testing aimdb-build-info in linked fixture binaries$(NC)\n"
	cargo test --package aimdb-build-info $(call cargo-features,aimdb-build-info.build) --test host_link --test freshness -- --ignored

.PHONY: test-operational-events
test-operational-events:
	cargo test -p aimdb-persistence -p aimdb-persistence-sqlite $(call cargo-features,persistence.operational-events)
	cargo test -p aimdb-websocket-connector $(call cargo-features,aimdb-websocket-connector.server+client+tracing+log)
	cargo test -p aimdb-mqtt-connector $(call cargo-features,aimdb-mqtt-connector.std+tracing+log)
	cargo test -p aimdb-knx-connector $(call cargo-features,aimdb-knx-connector.std+tracing+log)
	cargo test -p aimdb-zenoh-connector $(call cargo-features,aimdb-zenoh-connector.std+tracing+log)
	cargo test -p aimdb-sync $(call cargo-features,aimdb-sync.tracing+log)
	cargo test -p aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+embassy-sync+embassy-time+log+tracing) --lib

.PHONY: clippy-operational-events
clippy-operational-events:
	cargo clippy -p aimdb-persistence -p aimdb-persistence-sqlite --all-targets $(call cargo-features,persistence.operational-events) -- -D warnings
	cargo clippy -p aimdb-websocket-connector --all-targets $(call cargo-features,aimdb-websocket-connector.server+client+tracing+log) -- -D warnings
	cargo clippy -p aimdb-mqtt-connector --all-targets $(call cargo-features,aimdb-mqtt-connector.std+tracing+log) -- -D warnings
	cargo clippy -p aimdb-knx-connector --all-targets $(call cargo-features,aimdb-knx-connector.std+tracing+log) -- -D warnings
	cargo clippy -p aimdb-zenoh-connector --all-targets $(call cargo-features,aimdb-zenoh-connector.std+tracing+log) -- -D warnings
	cargo clippy -p aimdb-sync --all-targets $(call cargo-features,aimdb-sync.tracing+log) -- -D warnings
	cargo clippy -p aimdb-embassy-adapter $(call cargo-features,aimdb-embassy-adapter.nodefault.alloc+embassy-sync+embassy-time+log+tracing) --lib -- -D warnings
