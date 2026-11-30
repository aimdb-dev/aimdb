# Embassy Rust on STM32: the cost of delivering one message to four readers

A sensor publishes one reading. If four tasks need it, how much of the microcontroller’s CPU budget goes into delivering that reading? Does each delivery touch the heap? This benchmark exercises the buffers in AimDB’s Rust Embassy adapter directly on an STM32H563ZI. It compares one reader with four on the same telemetry ring, then measures the cost of passing a state update or a command to a single reader.

## Inside the measurement loop

The [benchmark firmware](src/main.rs) runs the Cortex-M33 at 250 MHz. For each case, it creates the buffer, registers its readers and runs 200 warmup messages. It then resets the allocation counter and reads the Cortex-M hardware cycle counter (`DWT CYCCNT`) before and after a batch of 512 messages.

Each iteration constructs a payload, pushes it once and waits for every reader to receive it before producing the next message. The four-reader case therefore measures one push and four sequential reads, with at most one message in flight. Cycles per message include payload construction. Measuring task wakeups under load would require a different experiment.

A counting allocator wraps the board’s `embedded-alloc` heap. The firmware reports the total number of allocations in each measured batch and fails the run if it sees even one. Buffer setup, reader registration and warmup all happen before that count begins. This is tier B3 of the AimDB benchmark suite. The [host benchmarks](../../aimdb-bench) exercise the same buffer backend for allocations, latency and throughput.

The allocation count also depends on the payload your application publishes. The [telemetry reading](../../aimdb-bench/src/payloads.rs) contains only numbers, so cloning it copies those fields without allocating. If your reading holds a batch of samples in an `Arc<[u16; 256]>`, calling `Arc::new` once per batch adds one heap allocation. All readers then share the same samples. Cloning the handle for another reader adds no heap allocation and copies no samples.

## Run it on a Nucleo-H563ZI

Connect the board’s onboard ST-LINK probe over USB. With Rust and `probe-rs` installed, run these commands from the repository root. The example’s [Cargo configuration](.cargo/config.toml) selects the board target and probe runner.

```sh
cd examples/embassy-bench-stm32h5
rustup target add thumbv8m.main-none-eabihf
cargo run --release
```

The probe flashes the firmware and streams the results to your terminal over RTT on the same cable. Use a release build and keep the clock at 250 MHz when comparing with the baseline. CI also checks compilation for `thumbv7em-none-eabihf`; the board build uses `thumbv8m.main-none-eabihf`.

If you build in a container and the probe is on the host, run `cargo build --release` in the example directory. From that same directory on the host, run [`./flash.sh`](flash.sh) with the build output available. The script warns if it falls back to a debug binary. If the probe prints `invalid location: defmt frame-index` alongside readable results, update the host’s `probe-rs` for source-line decoding. The recorded counts are unaffected.

## Results on the STM32H563ZI

The [recorded release run](../../aimdb-bench/data/baselines/b3_cycles_stm32h5.json) on June 21, 2026 produced these counts. Each row averages 512 published messages. At 250 MHz, 250 cycles take one microsecond (µs).

| Profile | AimDB buffer | Embassy primitive | Readers | Cycles per message | Time per message (µs) | Allocations in batch |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Telemetry | `SpmcRing` | `PubSubChannel` | 1 | 2,013 | 8.05 | 0 |
| Telemetry | `SpmcRing` | `PubSubChannel` | 4 | 6,239 | 24.96 | 0 |
| State | `SingleLatest` | `Watch` | 1 | 2,009 | 8.04 | 0 |
| Command | `Mailbox` | `Channel` (one slot) | 1 | 1,661 | 6.64 | 0 |

One publish and all four telemetry reads together took about 25 µs on average (6,239 cycles). All four batches completed with zero heap allocations after warmup. These figures come from one board run. Repeat it two or three times before updating the regression baseline.
