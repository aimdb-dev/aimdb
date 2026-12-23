# Spike: AimDB on a reserved core

Question: on multi-core Linux with MCUs attached over serial, what do we gain
by giving AimDB its own core and sharing values through a ring?

**Status:** throwaway measurement code, 2026-12-23. Not in the workspace or CI.

## Answer

1. **A reserved core pays off when there is other heavy work on the box**, and
   only if that work stays off AimDB's thread. With a 2-3 ms job running every
   20 ms beside AimDB, p99 MCU→app fell from 2061 to 629 µs. Without the job,
   an unpinned AimDB with a `SCHED_FIFO` application was as good (518 against
   554 µs).
2. **Work inside AimDB delays every link.** `AimDbRunner::run()` is one future.
   With the same job in an AimDB task, p99 MCU→app is 2.2-2.8 ms in every
   layout, pinned or not.
3. **The publish cost is the wake-up, not the buffer.** An SPSC ring with a
   parked reader costs the same as today's buffer, one `write` system call per
   tick. Reading today's buffer on a 1 ms timer removes it: 14.4 → 2.1 µs per
   tick, with no change to AimDB. SPSC and the same timer: 0.4 µs.
4. **Spinning AimDB's core** roughly halves the median MCU→app latency (about
   200 → 101-127 µs) for a whole core. p99 did not improve beyond the spread between rounds.
5. **The UART outweighs all of this.** One IMU sample is 141 bytes on the wire,
   1.41 ms at 1 Mbaud.

## Setup

- Cores 0-2 are the Linux box; core 3 is a separate process with 4 emulated
  MCUs, each its own AimDB behind the real `SerialServer` on a PTY, 500 Hz each.
- Control loop: an application thread at 1 kHz that publishes 4 values per tick
  into a ring; an AimDB tap encodes each as JSON.
- Reflex: an application thread that blocks on `mcu0.imu` and answers each
  sample with a command, linked back to the MCU.
- Two threads burn CPU throughout. In the pinned layouts AimDB has core 0 (a
  current-thread runtime), the application cores 1 and 2.

Limits: a noisy 4-vCPU VM without `isolcpus` (compare the lateness without
AimDB, and the range between rounds); a wake-up costs more in a VM than on
hardware; the MCUs run on Tokio, not Embassy; a PTY has no bit timing, so MCU
latencies exclude the wire. Maxima are the VM's, not the layout's.

## Run

Needs Linux, 4 cores and `CAP_SYS_NICE`. Arguments: seconds, rounds, then
optional indices of loads and layouts (`LOADS`, `LAYOUTS` in `src/main.rs`).

```sh
cd aimdb-bench/spikes/dedicated-core
cargo test --release
cargo run --release -- 2.5 3          # everything, about 4 min
cargo run --release -- 2.5 5 0 2,4,5  # run 3
```

## Results

"lost" counts values rejected, lagged or never encoded; "answered" is commands
back at the MCU per IMU sample sent.

### Run 1: layouts and loads

3 rounds of 2.5 s. µs: p50 / p99 (lowest-highest round) / max

tick lateness without AimDB: 22.3 / 188 (167-227) / 2097

| load | layout | tick lateness | publish, per tick | MCU→app | MCU→app→MCU | lost | answered | AimDB core |
|---|---|---|---|---|---|---|---|---|
| busy | default | 65.8 / 366 (268-458) / 1914 | 11.6 / 103 (72-113) / 347 | 191.6 / 599 (556-699) / 1921 | 304.5 / 840 (789-907) / 3152 | 0 | 3599/3599 | - |
| busy | default, app FIFO | 18.6 / 247 (61-441) / 7333 | 12.2 / 39 (26-44) / 334 | 191.3 / 518 (450-555) / 2422 | 307.2 / 799 (775-812) / 2580 | 0 | 3599/3599 | - |
| busy | own core | 20.7 / 118 (113-118) / 3567 | 12.9 / 36 (27-45) / 2173 | 196.9 / 554 (521-564) / 2938 | 347.0 / 848 (761-909) / 3087 | 0 | 3599/3599 | 11% |
| busy | own core, SPSC | 22.1 / 104 (87-112) / 1143 | 12.1 / 37 (21-44) / 1197 | 200.1 / 576 (547-597) / 2506 | 343.9 / 931 (795-969) / 2737 | 0 | 3600/3600 | 11% |
| busy | own core, spin | 29.3 / 202 (72-428) / 8300 | 4.3 / 32 (29-38) / 219 | 109.1 / 607 (415-632) / 7081 | 217.5 / 981 (847-1158) / 7260 | 0 | 3601/3601 | 98% |
| busy | own core, spin+SPSC | 24.5 / 83 (66-124) / 2053 | 0.7 / 2 (2-2) / 88 | 127.4 / 614 (464-1133) / 11828 | 235.2 / 1225 (897-1798) / 12026 | 0 | 3598/3598 | 98% |
| busy, job in AimDB | default | 67.6 / 2083 (1957-2243) / 3768 | 12.0 / 94 (80-101) / 2888 | 215.9 / 2720 (2537-2858) / 4114 | 331.8 / 2937 (2705-3107) / 4352 | 0 | 3600/3600 | - |
| busy, job in AimDB | default, app FIFO | 53.8 / 241 (230-254) / 2524 | 8.0 / 24 (23-25) / 177 | 218.0 / 2803 (2737-2857) / 4524 | 353.0 / 3009 (2976-3038) / 4262 | 0 | 3600/3600 | - |
| busy, job in AimDB | own core | 24.2 / 99 (68-170) / 2107 | 14.1 / 44 (39-46) / 1349 | 237.3 / 2724 (2342-2916) / 5966 | 394.6 / 3036 (2443-3335) / 5081 | 0 | 3601/3601 | 21% |
| busy, job in AimDB | own core, SPSC | 22.0 / 135 (62-492) / 2604 | 11.9 / 30 (28-31) / 413 | 240.5 / 2749 (2712-2818) / 4815 | 390.8 / 3071 (2945-3110) / 9157 | 0 | 3601/3601 | 21% |
| busy, job in AimDB | own core, spin | 27.4 / 159 (65-222) / 2159 | 3.8 / 29 (20-37) / 796 | 110.8 / 2412 (2053-2766) / 6551 | 212.0 / 2650 (2321-3074) / 6725 | 0 | 3599/3599 | 98% |
| busy, job in AimDB | own core, spin+SPSC | 23.6 / 75 (64-98) / 1505 | 0.7 / 2 (2-2) / 15 | 112.2 / 2214 (1889-2475) / 3581 | 213.3 / 2408 (2093-2602) / 3757 | 0 | 3599/3599 | 98% |
| busy, job in own thread | default | 85.3 / 2349 (2313-2354) / 13857 | 11.1 / 124 (112-133) / 3005 | 198.4 / 2438 (2379-2438) / 12688 | 314.9 / 2979 (2833-3077) / 12906 | 0 | 3600/3600 | - |
| busy, job in own thread | default, app FIFO | 34.5 / 243 (144-303) / 3106 | 11.8 / 32 (27-36) / 1203 | 247.6 / 2061 (1221-2343) / 4637 | 393.7 / 2494 (1557-2705) / 4906 | 0 | 3602/3602 | - |
| busy, job in own thread | own core | 23.5 / 100 (88-106) / 2606 | 13.5 / 47 (26-50) / 165 | 208.8 / 629 (574-659) / 1932 | 342.0 / 1070 (941-1146) / 2206 | 0 | 3600/3600 | 10% |
| busy, job in own thread | own core, SPSC | 23.4 / 113 (69-132) / 1169 | 13.0 / 37 (22-45) / 1434 | 206.2 / 630 (494-677) / 2813 | 345.2 / 1172 (812-1469) / 3079 | 0 | 3599/3599 | 11% |
| busy, job in own thread | own core, spin | 22.5 / 90 (77-116) / 2585 | 2.9 / 25 (23-28) / 719 | 115.3 / 501 (345-658) / 2853 | 223.6 / 790 (558-1295) / 3983 | 0 | 3599/3599 | 98% |
| busy, job in own thread | own core, spin+SPSC | 25.0 / 118 (88-130) / 1318 | 0.8 / 2 (2-3) / 48 | 103.4 / 497 (453-511) / 5090 | 204.3 / 805 (731-921) / 5184 | 0 | 3599/3599 | 98% |

wire: 141 bytes per IMU sample (1.41 ms at 1 Mbaud 8N1)

### Run 2: is it the wake-up?

3 rounds of 2.5 s. µs: p50 / p99 (lowest-highest round) / max

tick lateness without AimDB: 29.6 / 127 (101-160) / 4001

| load | layout | tick lateness | publish, per tick | writes per tick | MCU→app | MCU→app→MCU | lost | answered | AimDB core |
|---|---|---|---|---|---|---|---|---|---|
| busy | own core | 22.1 / 97 (67-105) / 1329 | 13.2 / 45 (31-50) / 370 | 0.89 | 210.7 / 606 (517-657) / 2929 | 353.3 / 936 (881-984) / 3201 | 0 | 3601/3601 | 11% |
| busy | own core, SPSC | 25.5 / 98 (71-167) / 2969 | 11.5 / 29 (20-35) / 203 | 0.91 | 201.6 / 630 (537-721) / 3778 | 338.5 / 913 (843-1163) / 3997 | 0 | 3600/3600 | 11% |
| busy | own core, SPSC, 1 ms drain | 31.2 / 164 (53-1239) / 7282 | 0.5 / 4 (1-16) / 2434 | 0.00 | 231.5 / 1295 (578-4179) / 9958 | 368.1 / 2030 (1016-5399) / 10332 | 0 | 3602/3602 | 11% |
| busy | own core, spin+SPSC | 29.0 / 94 (46-111) / 2399 | 0.7 / 14 (2-16) / 20 | 0.00 | 100.9 / 526 (265-1822) / 5341 | 195.6 / 910 (433-2494) / 5582 | 0 | 3598/3598 | 98% |

wire: 141 bytes per IMU sample (1.41 ms at 1 Mbaud 8N1)

### Run 3: does it need the SPSC ring?

5 rounds of 2.5 s. µs: p50 / p99 (lowest-highest round) / max

tick lateness without AimDB: 19.6 / 120 (57-178) / 1961

| load | layout | tick lateness | publish, per tick | writes per tick | MCU→app | MCU→app→MCU | lost | answered | AimDB core |
|---|---|---|---|---|---|---|---|---|---|
| busy | own core | 27.3 / 109 (63-231) / 4207 | 14.4 / 38 (28-43) / 1982 | 0.90 | 211.1 / 613 (497-690) / 7768 | 348.5 / 1079 (705-1242) / 8121 | 0 | 5998/5998 | 11% |
| busy | own core, SPSC, 1 ms drain | 19.6 / 148 (114-216) / 2192 | 0.4 / 15 (1-20) / 29 | 0.00 | 219.2 / 595 (523-630) / 6030 | 355.8 / 904 (834-1052) / 6222 | 0 | 5999/5999 | 11% |
| busy | own core, 1 ms drain | 26.6 / 108 (80-176) / 2587 | 2.1 / 18 (5-20) / 479 | 0.00 | 226.3 / 704 (566-952) / 2990 | 359.4 / 1090 (889-1313) / 4113 | 0 | 6000/6000 | 11% |

wire: 141 bytes per IMU sample (1.41 ms at 1 Mbaud 8N1)
