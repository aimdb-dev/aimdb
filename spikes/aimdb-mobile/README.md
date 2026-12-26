# Spike: AimDB Mobile

Throw-away. Answers whether AimDB runs behind UniFFI and Kotlin Flow, and
whether an event survives offline periods with its ID and time.

| Path | What |
|---|---|
| `contract/` | Event format, identical in both spikes |
| `sdk/` | Rust library: `MobileNode`, persistent outbox |
| `kotlin/lib/` | `AimDbMobile`: Flow and suspend functions, no native handles |
| `testhub/` | Minimal hub and an in-memory broker |
| `android/` | AAR module and sample app. **Never compiled** |

## Run

```sh
export JNA_JAR=jna-5.17.0.jar COROUTINES_JAR=kotlinx-coroutines-core-jvm-1.10.2.jar
./acceptance.sh                          # JVM, needs cargo and kotlinc
android/build-native.sh                  # NDK and cargo-ndk
cd android && gradle :sample:installDebug # Gradle 8.14, not 9.6 or newer
```

Run a broker on port 1883 and `testhub` on the host for the sample.

## Findings

1. **The native MQTT backend loses its subscriptions after a reconnect.**
   `rumqttc` uses a clean session and `native.rs` subscribed only once. The
   Embassy backend already handles this. Fixed here in
   `aimdb-mqtt-connector/src/native.rs`; belongs on main with a test.
2. **Delivery needs an answer from the hub.** The connector hides PUBACK, so
   the hub acknowledges event IDs on `phones/<household>/acks`. Resends are
   normal; the hub drops duplicates.
3. **Kotlin sees one fixed event type.** UniFFI has no generics, so "typed
   records in Kotlin" needs codegen per contract, or a JSON API. Decide before
   calling the SDK reusable.
4. Observed and outbound are separate records. Otherwise resends would appear
   in the app's Flow.

## Left out

TLS, a bound on the outbox, several nodes on one outbox file, process death on
a real phone, CI.
