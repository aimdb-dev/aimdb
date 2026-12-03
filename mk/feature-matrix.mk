# Named Cargo feature combinations shared by the Make targets.
# Target triples, test selection, and linter flags belong to the calling recipe.
cargo-features = $(or $(feature-set.$(1)),$(error Unknown Cargo feature set '$(1)'))

# Feature coverage checks run before each pull request build.
feature-set.host.compatibility := --features "aimdb-core/test-utils,aimdb-client/observability,aimdb-data-contracts/settable,aimdb-tokio-adapter/log,aimdb-tokio-adapter/test-utils"
feature-set.host.connector-logging := --features "aimdb-serial-connector/log,aimdb-serial-connector/tracing,aimdb-tcp-connector/log,aimdb-tcp-connector/tracing,aimdb-uds-connector/log,aimdb-uds-connector/tracing"
feature-set.aimdb-embassy-adapter.nodefault.embassy-runtime+defmt := --no-default-features --features "embassy-runtime,defmt"

# aimdb-build-info
feature-set.aimdb-build-info.build := --features build

# aimdb-cli
feature-set.aimdb-cli.transport-serial := --features "transport-serial"
feature-set.aimdb-cli.transport-tcp := --features "transport-tcp"
feature-set.aimdb-cli.yaml := --features yaml

# aimdb-client
feature-set.aimdb-client.nodefault.transport-serial := --no-default-features --features "transport-serial"
feature-set.aimdb-client.nodefault.transport-tcp := --no-default-features --features "transport-tcp"
feature-set.aimdb-client.transport-serial+transport-tcp := --features "transport-serial,transport-tcp"

# aimdb-core
feature-set.aimdb-core.nodefault.alloc := --no-default-features --features alloc
feature-set.aimdb-core.nodefault.alloc+connector-session := --no-default-features --features "alloc,connector-session"
feature-set.aimdb-core.nodefault.alloc+connector-session+remote := --no-default-features --features "alloc,connector-session,remote"
feature-set.aimdb-core.nodefault.alloc+connector-session+remote+defmt := --no-default-features --features "alloc,connector-session,remote,defmt"
feature-set.aimdb-core.nodefault.alloc+defmt := --no-default-features --features "alloc,defmt"
feature-set.aimdb-core.nodefault.alloc+log := --no-default-features --features "alloc,log"
feature-set.aimdb-core.nodefault.alloc+observability := --no-default-features --features "alloc,observability"
feature-set.aimdb-core.nodefault.alloc+remote := --no-default-features --features "alloc,remote"
feature-set.aimdb-core.nodefault.alloc+start-order-seed := --no-default-features --features "alloc,start-order-seed"
feature-set.aimdb-core.std := --features "std"
feature-set.aimdb-core.std+connector-session := --features "std,connector-session"
feature-set.aimdb-core.std+log := --features "std,log"
feature-set.aimdb-core.std+log+tracing := --features "std,log,tracing"
feature-set.aimdb-core.std+start-order-seed := --features "std,start-order-seed"
feature-set.aimdb-core.std+tracing := --features "std,tracing"
feature-set.aimdb-core.std+tracing+observability := --features "std,tracing,observability"

# aimdb-data-contracts
feature-set.aimdb-data-contracts.nodefault.alloc := --no-default-features --features alloc
feature-set.aimdb-data-contracts.nodefault.alloc+linkable := --no-default-features --features alloc,linkable
feature-set.aimdb-data-contracts.nodefault.alloc+linkable-cdr := --no-default-features --features alloc,linkable-cdr
feature-set.aimdb-data-contracts.nodefault.alloc+linkable-json+migratable := --no-default-features --features alloc,linkable-json,migratable
feature-set.aimdb-data-contracts.nodefault.alloc+linkable-postcard := --no-default-features --features alloc,linkable-postcard
feature-set.aimdb-data-contracts.nodefault.alloc+ros2 := --no-default-features --features alloc,ros2
feature-set.aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2 := --features "std,simulatable,migratable,observable,linkable-json,linkable-postcard,linkable-cdr,ros2"
feature-set.aimdb-data-contracts.std+simulatable+migratable+observable+linkable-json+linkable-postcard+linkable-cdr+ros2+lock := --features "std,simulatable,migratable,observable,linkable-json,linkable-postcard,linkable-cdr,ros2,lock"

# aimdb-embassy-adapter
feature-set.aimdb-embassy-adapter.embassy-runtime := --features "embassy-runtime"
feature-set.aimdb-embassy-adapter.embassy-runtime+embassy-net-support := --features "embassy-runtime,embassy-net-support"
feature-set.aimdb-embassy-adapter.embassy-runtime+net := --features "embassy-runtime,net"
feature-set.aimdb-embassy-adapter.nodefault.alloc+embassy-sync+embassy-time+connectors := --no-default-features --features "alloc,embassy-sync,embassy-time,connectors"
feature-set.aimdb-embassy-adapter.nodefault.alloc+embassy-sync+embassy-time+log+tracing := --no-default-features --features alloc,embassy-sync,embassy-time,log,tracing
feature-set.aimdb-embassy-adapter.nodefault.alloc+net := --no-default-features --features "alloc,net"
feature-set.aimdb-embassy-adapter.nodefault.alloc+net+embassy-runtime := --no-default-features --features "alloc,net,embassy-runtime"
feature-set.aimdb-embassy-adapter.nodefault.alloc+net+embassy-sync+embassy-time := --no-default-features --features "alloc,net,embassy-sync,embassy-time"
feature-set.aimdb-embassy-adapter.nodefault.embassy-runtime := --no-default-features --features "embassy-runtime"
feature-set.aimdb-embassy-adapter.nodefault.embassy-runtime+connector-io := --no-default-features --features "embassy-runtime,connector-io"
feature-set.aimdb-embassy-adapter.nodefault.embassy-runtime+embassy-net-support := --no-default-features --features "embassy-runtime,embassy-net-support"
feature-set.aimdb-embassy-adapter.nodefault.embassy-runtime+observability := --no-default-features --features "embassy-runtime,observability"

# aimdb-knx-connector
feature-set.aimdb-knx-connector.nodefault.connector := --no-default-features --features "connector"
feature-set.aimdb-knx-connector.nodefault.connector+defmt := --no-default-features --features "connector,defmt"
feature-set.aimdb-knx-connector.nodefault.std := --no-default-features --features "std"
feature-set.aimdb-knx-connector.std+tracing+log := --features std,tracing,log

# aimdb-mcp
feature-set.aimdb-mcp.transport-serial := --features "transport-serial"

# aimdb-mqtt-connector
feature-set.aimdb-mqtt-connector.nodefault._test-backend-parity := --no-default-features --features "_test-backend-parity"
feature-set.aimdb-mqtt-connector.nodefault._test-embassy-broker := --no-default-features --features "_test-embassy-broker"
feature-set.aimdb-mqtt-connector.nodefault._test-tls-broker := --no-default-features --features "_test-tls-broker"
feature-set.aimdb-mqtt-connector.nodefault._test-tokio-broker := --no-default-features --features "_test-tokio-broker"
feature-set.aimdb-mqtt-connector.nodefault.embassy-runtime := --no-default-features --features "embassy-runtime"
feature-set.aimdb-mqtt-connector.nodefault.embassy-runtime+defmt := --no-default-features --features "embassy-runtime,defmt"
feature-set.aimdb-mqtt-connector.nodefault.embassy-runtime+embassy-tls := --no-default-features --features "embassy-runtime,embassy-tls"
feature-set.aimdb-mqtt-connector.nodefault.embassy-runtime+embassy-tls+defmt := --no-default-features --features "embassy-runtime,embassy-tls,defmt"
feature-set.aimdb-mqtt-connector.nodefault.embassy-tls := --no-default-features --features "embassy-tls"
feature-set.aimdb-mqtt-connector.nodefault.embedded := --no-default-features --features "embedded"
feature-set.aimdb-mqtt-connector.nodefault.embedded-tls := --no-default-features --features "embedded-tls"
feature-set.aimdb-mqtt-connector.nodefault.embedded-tls+critical-section-std-impl := --no-default-features --features "embedded-tls,critical-section-std-impl"
feature-set.aimdb-mqtt-connector.std := --features "std"
feature-set.aimdb-mqtt-connector.std+tokio-native-tls := --features "std,tokio-native-tls"
feature-set.aimdb-mqtt-connector.std+tokio-rustls := --features "std,tokio-rustls"
feature-set.aimdb-mqtt-connector.std+tracing+log := --features std,tracing,log

# aimdb-serial-connector
feature-set.aimdb-serial-connector.nodefault._test-embassy := --no-default-features --features "_test-embassy"
feature-set.aimdb-serial-connector.nodefault._test-embassy+defmt := --no-default-features --features "_test-embassy,defmt"
feature-set.aimdb-serial-connector.nodefault.connector := --no-default-features --features "connector"
feature-set.aimdb-serial-connector.nodefault.std := --no-default-features --features "std"

# aimdb-sync
feature-set.aimdb-sync.data-contracts := --features data-contracts
feature-set.aimdb-sync.log := --features log
feature-set.aimdb-sync.tracing+log := --features tracing,log

# aimdb-tcp-connector
feature-set.aimdb-tcp-connector.nodefault._test-embassy-loopback := --no-default-features --features "_test-embassy-loopback"
feature-set.aimdb-tcp-connector.nodefault._test-tokio := --no-default-features --features "_test-tokio"
feature-set.aimdb-tcp-connector.nodefault.connector := --no-default-features --features "connector"
feature-set.aimdb-tcp-connector.nodefault.connector+defmt := --no-default-features --features "connector,defmt"
feature-set.aimdb-tcp-connector.nodefault.std := --no-default-features --features "std"

# aimdb-tokio-adapter
feature-set.aimdb-tokio-adapter.embedded-io := --features "embedded-io"
feature-set.aimdb-tokio-adapter.net := --features "net"
feature-set.aimdb-tokio-adapter.tokio-runtime+tracing := --features "tokio-runtime,tracing"
feature-set.aimdb-tokio-adapter.tokio-runtime+tracing+observability := --features "tokio-runtime,tracing,observability"
feature-set.aimdb-tokio-adapter.tokio-runtime+tracing+observability+net+embedded-io := --features "tokio-runtime,tracing,observability,net,embedded-io"

# aimdb-wasm-adapter
feature-set.aimdb-wasm-adapter.nodefault.observability := --no-default-features --features observability
feature-set.aimdb-wasm-adapter.wasm-runtime := --features "wasm-runtime"

# aimdb-websocket-connector
feature-set.aimdb-websocket-connector.nodefault.client := --no-default-features --features "client"
feature-set.aimdb-websocket-connector.server := --features "server"
feature-set.aimdb-websocket-connector.server+client := --features "server,client"
feature-set.aimdb-websocket-connector.server+client+tracing+log := --features server,client,tracing,log

# aimdb-zenoh-connector
feature-set.aimdb-zenoh-connector.nodefault.embedded := --no-default-features --features "embedded"
feature-set.aimdb-zenoh-connector.nodefault.embedded+defmt := --no-default-features --features "embedded,defmt"
feature-set.aimdb-zenoh-connector.std := --features "std"
feature-set.aimdb-zenoh-connector.std+tracing+log := --features std,tracing,log
feature-set.aimdb-zenoh-connector.std+tracing+transport-tls+transport-quic+transport-ws+auth-usrpwd := --features "std,tracing,transport-tls,transport-quic,transport-ws,auth-usrpwd"

# embedded-check-fixture
feature-set.embedded-check-fixture.sim := --features sim

# mqtt-connector-demo-common
feature-set.mqtt-connector-demo-common.std := --features std

# persistence
feature-set.persistence.operational-events := --features aimdb-persistence/tracing,aimdb-persistence/log,aimdb-persistence-sqlite/tracing,aimdb-persistence-sqlite/log
