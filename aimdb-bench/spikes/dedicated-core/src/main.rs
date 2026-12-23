//! Spike: AimDB on a reserved core of a multi-core Linux box, MCUs attached
//! over serial. See README.md for the setup and results.
mod mcu;
mod spsc;

use aimdb_core::{buffer::BufferCfg, AimDbBuilder, DbError, Name};
use aimdb_serial_connector::SerialClient;
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// A sensor sample. `t` is CLOCK_MONOTONIC at the MCU, shared by both processes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Imu {
    pub t: u64,
    pub seq: u32,
    pub accel: [f32; 3],
    pub gyro: [f32; 3],
}
/// The app's answer to one `Imu`; `t` is copied from it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cmd {
    pub t: u64,
    pub torque: f32,
}
/// What the control loop publishes each tick.
#[derive(Clone, Debug, Serialize)]
pub struct State {
    t: u64,
    joint: u32,
    pos: f32,
    vel: f32,
    effort: f32,
}

pub const MCUS: usize = 4;
pub const MCU_HZ: u64 = 500;
const IMU: [Name<Imu>; MCUS] = [
    Name::new("mcu0.imu"),
    Name::new("mcu1.imu"),
    Name::new("mcu2.imu"),
    Name::new("mcu3.imu"),
];
const CMD: Name<Cmd> = Name::new("mcu0.cmd");
const STATE: Name<State> = Name::new("state");
const JOINTS: u32 = 4;
const TICK_NS: u64 = 1_000_000;
const WARMUP: Duration = Duration::from_millis(700);

pub fn now() -> u64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}
fn sleep_until(ns: u64) {
    let t = libc::timespec {
        tv_sec: (ns / 1_000_000_000) as _,
        tv_nsec: (ns % 1_000_000_000) as _,
    };
    unsafe {
        libc::clock_nanosleep(
            libc::CLOCK_MONOTONIC,
            libc::TIMER_ABSTIME,
            &t,
            std::ptr::null_mut(),
        )
    };
}
/// Affinity of the calling thread; threads it creates inherit it.
pub fn pin(cores: &[usize]) {
    unsafe {
        let mut s: libc::cpu_set_t = std::mem::zeroed();
        cores.iter().for_each(|&c| libc::CPU_SET(c, &mut s));
        assert_eq!(
            libc::sched_setaffinity(0, std::mem::size_of_val(&s), &s),
            0,
            "affinity"
        );
    }
}
fn app_thread(core: Option<usize>, fifo: bool) {
    if let Some(c) = core {
        pin(&[c])
    }
    unsafe {
        libc::prctl(libc::PR_SET_TIMERSLACK, 1);
        if fifo {
            let p = libc::sched_param { sched_priority: 50 };
            assert_eq!(
                libc::sched_setscheduler(0, libc::SCHED_FIFO, &p),
                0,
                "SCHED_FIFO needs CAP_SYS_NICE"
            );
        }
    }
}
/// Write system calls the calling thread has made.
fn thread_writes() -> u64 {
    let io = std::fs::read_to_string("/proc/thread-self/io").unwrap();
    io.lines()
        .find_map(|l| l.strip_prefix("syscw: "))
        .unwrap()
        .parse()
        .unwrap()
}
fn thread_cpu_ns(clock: libc::clockid_t) -> u64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(clock, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

#[derive(Clone, Copy)]
struct Layout {
    name: &'static str,
    pinned: bool,
    fifo: bool,
    spin: bool,
    ring: bool,
    timed: bool,
}
const LAYOUTS: [Layout; 8] = [
    Layout {
        name: "default",
        pinned: false,
        fifo: false,
        spin: false,
        ring: false,
        timed: false,
    },
    Layout {
        name: "default, app FIFO",
        pinned: false,
        fifo: true,
        spin: false,
        ring: false,
        timed: false,
    },
    Layout {
        name: "own core",
        pinned: true,
        fifo: true,
        spin: false,
        ring: false,
        timed: false,
    },
    Layout {
        name: "own core, SPSC",
        pinned: true,
        fifo: true,
        spin: false,
        ring: true,
        timed: false,
    },
    Layout {
        name: "own core, SPSC, 1 ms drain",
        pinned: true,
        fifo: true,
        spin: false,
        ring: true,
        timed: true,
    },
    Layout {
        name: "own core, 1 ms drain",
        pinned: true,
        fifo: true,
        spin: false,
        ring: false,
        timed: true,
    },
    Layout {
        name: "own core, spin",
        pinned: true,
        fifo: true,
        spin: true,
        ring: false,
        timed: false,
    },
    Layout {
        name: "own core, spin+SPSC",
        pinned: true,
        fifo: true,
        spin: true,
        ring: true,
        timed: false,
    },
];
/// Where a 2-3 ms encoding job runs every 20 ms.
#[derive(Clone, Copy, PartialEq)]
enum Job {
    None,
    InAimdb,
    OwnThread,
}
/// Each has two busy application threads. (An idle box is no easier here: a
/// halted virtual CPU takes longer to wake than a busy one takes to preempt.)
const LOADS: [(&str, Job); 3] = [
    ("busy", Job::None),
    ("busy, job in AimDB", Job::InAimdb),
    ("busy, job in own thread", Job::OwnThread),
];
const BURNERS: usize = 2;

fn encode_batch(batch: &[State]) {
    std::hint::black_box(serde_json::to_vec(batch).unwrap());
}
fn job_batch() -> Vec<State> {
    (0..12_000)
        .map(|i| State {
            t: now(),
            joint: i,
            pos: i as f32 * 0.37,
            vel: 1.5,
            effort: 0.25,
        })
        .collect()
}

/// The timer thread alone, pinned and FIFO, next to busy threads: the best
/// tick lateness this machine can give.
fn noise_floor(secs: f64) -> Vec<u64> {
    let stop = Arc::new(AtomicBool::new(false));
    let burn: Vec<_> = (0..BURNERS)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                pin(&[1, 2]);
                while !stop.load(Relaxed) {
                    std::hint::black_box(0);
                }
            })
        })
        .collect();
    let late = std::thread::spawn(move || {
        app_thread(Some(1), true);
        let mut next = now() + TICK_NS;
        (0..(secs * 1e3) as u64)
            .map(|_| {
                sleep_until(next);
                let l = now() - next;
                next += TICK_NS;
                l
            })
            .collect()
    })
    .join()
    .unwrap();
    stop.store(true, Relaxed);
    burn.into_iter().for_each(|b| b.join().unwrap());
    late
}

#[derive(Default)]
struct Out {
    late: Vec<u64>,
    push: Vec<u64>,
    writes: f64,
    inbound: Vec<u64>,
    round: Vec<u64>,
    lost: u64,
    cpu: f64,
    wire: f64,
    mcu_sent: u64,
    mcu_seen: u64,
}
fn run(l: Layout, job: Job, secs: f64) -> Out {
    // The MCUs: another process, on core 3, as hardware outside this box.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("mcu")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ports: Vec<String> = (0..MCUS).map(|_| lines.next().unwrap().unwrap()).collect();

    let stop = Arc::new(AtomicBool::new(false));
    let (from, until) = {
        let t = now() + WARMUP.as_nanos() as u64;
        (t, t + (secs * 1e9) as u64)
    };
    let (ring_tx, ring_rx) = spsc::channel::<State>(1024);
    let logged = Arc::new(AtomicU64::new(0));
    let (db_tx, db_rx) = mpsc::channel();

    // ── AimDB ──
    let (logged2, stop2) = (logged.clone(), stop.clone());
    let aimdb = std::thread::spawn(move || {
        if l.pinned {
            pin(&[0])
        }
        // The runner is one future: a multi-thread runtime moves it between
        // cores but never runs two of its tasks at once.
        let rt = if l.pinned {
            tokio::runtime::Builder::new_current_thread()
        } else {
            tokio::runtime::Builder::new_multi_thread()
        }
        .enable_all()
        .build()
        .unwrap();
        rt.block_on(async move {
            let mut b = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
            for (i, path) in ports.into_iter().enumerate() {
                b = b.with_connector(
                    SerialClient::over_port(path, 1_000_000).scheme(format!("mcu{i}")),
                );
            }
            for (i, key) in IMU.into_iter().enumerate() {
                b.configure(key, |r| {
                    r.buffer(BufferCfg::SpmcRing { capacity: 64 })
                        .link_from(&format!("mcu{i}://imu"))
                        .with_deserializer(|_, d: &[u8]| {
                            serde_json::from_slice::<Imu>(d)
                                .map_err(|e| aimdb_core::IngestError::from(e.to_string()))
                        })
                        .finish();
                });
            }
            b.configure(CMD, |r| {
                r.buffer(BufferCfg::SpmcRing { capacity: 64 })
                    .link_to("mcu0://cmd")
                    .with_serializer(|_, v: &Cmd| {
                        serde_json::to_vec(v)
                            .map_err(|_| aimdb_core::connector::SerializeError::InvalidData)
                    })
                    .finish();
            });
            b.configure(STATE, |r| {
                r.buffer(BufferCfg::SpmcRing { capacity: 1024 });
                if l.ring {
                    let mut rx = ring_rx;
                    r.source(move |_, p| async move {
                        loop {
                            if l.timed {
                                tokio::time::sleep(Duration::from_millis(1)).await
                            }
                            if l.spin || l.timed {
                                // Registers no waker, so the app's push makes no system call.
                                let _ = rx.poll_drain(
                                    &mut std::task::Context::from_waker(std::task::Waker::noop()),
                                    64,
                                    |v| p.produce(v),
                                );
                            } else {
                                std::future::poll_fn(|cx| rx.poll_drain(cx, 64, |v| p.produce(v)))
                                    .await;
                            }
                            tokio::task::yield_now().await;
                        }
                    });
                }
                // Stands in for a logger or uplink: encode every value.
                r.tap(move |_, mut rd| async move {
                    let mut buf = Vec::new();
                    loop {
                        // Today's buffer without a parked reader: nothing for the app to wake.
                        let next = if l.timed && !l.ring {
                            match rd.try_recv() {
                                Err(DbError::BufferEmpty) => {
                                    tokio::time::sleep(Duration::from_millis(1)).await;
                                    continue;
                                }
                                other => other,
                            }
                        } else {
                            rd.recv().await
                        };
                        match next {
                            Ok(v) => {
                                buf.clear();
                                serde_json::to_writer(&mut buf, &v.value).unwrap();
                                std::hint::black_box(&buf);
                                logged2.fetch_add(1, Relaxed);
                            }
                            Err(DbError::BufferLagged { .. }) => {}
                            Err(_) => break,
                        }
                    }
                });
            });
            if l.spin {
                b.on_start(|_| async {
                    loop {
                        tokio::task::yield_now().await
                    }
                });
            }
            if job == Job::InAimdb {
                b.on_start(|_| async {
                    let batch = job_batch();
                    loop {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        encode_batch(&batch);
                    }
                });
            }
            let (db, runner) = b.build().await.expect("build");
            db_tx.send(db).unwrap();
            let (run, handle) = runner.stoppable();
            let work = tokio::spawn(run);
            while !stop2.load(Relaxed) {
                tokio::time::sleep(Duration::from_millis(20)).await
            }
            handle.stop();
            work.await.unwrap();
        });
    });
    let aimdb_clock = {
        let mut c = 0;
        assert_eq!(
            unsafe {
                libc::pthread_getcpuclockid(
                    std::os::unix::thread::JoinHandleExt::as_pthread_t(&aimdb),
                    &mut c,
                )
            },
            0
        );
        c
    };
    let db = db_rx.recv().unwrap();

    // ── The application ──
    let mut burn: Vec<_> = (0..BURNERS)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                if l.pinned {
                    pin(&[1, 2])
                }
                let mut x = 1u64;
                while !stop.load(Relaxed) {
                    for _ in 0..1000 {
                        x = std::hint::black_box(
                            x.wrapping_mul(6364136223846793005).wrapping_add(1),
                        )
                    }
                }
            })
        })
        .collect();

    if job == Job::OwnThread {
        let stop = stop.clone();
        burn.push(std::thread::spawn(move || {
            if l.pinned {
                pin(&[1, 2])
            }
            let batch = job_batch();
            while !stop.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
                encode_batch(&batch)
            }
        }));
    }

    // 1 kHz control loop on core 1: publishes JOINTS values per tick.
    // The ring's source owns the record, so AimDB refuses a second producer.
    let state = (!l.ring).then(|| db.producer(STATE).unwrap());
    let mut ring = l.ring.then_some(ring_tx);
    let sent = Arc::new(AtomicU64::new(0));
    let sent2 = sent.clone();
    let control = std::thread::spawn(move || {
        app_thread(l.pinned.then_some(1), l.fifo);
        let (mut late, mut push, mut rejected, mut next) = (vec![], vec![], 0u64, now() + TICK_NS);
        while next < until {
            sleep_until(next);
            let woke = now();
            let a = now();
            for joint in 0..JOINTS {
                let v = State {
                    t: woke,
                    joint,
                    pos: joint as f32 * 0.5,
                    vel: 1.25,
                    effort: 0.1,
                };
                if let Some(tx) = &mut ring {
                    rejected += tx.try_push(v).is_err() as u64
                } else if let Some(p) = &state {
                    p.produce(v)
                }
            }
            if next >= from {
                push.push(now() - a)
            }
            sent2.fetch_add(JOINTS as u64, Relaxed);
            if next >= from {
                late.push(woke - next)
            }
            next += TICK_NS;
            // A missed tick is skipped, not replayed in a burst; it is still counted.
            while next < now() {
                if next >= from {
                    late.push(now() - next)
                }
                next += TICK_NS;
            }
        }
        (
            late,
            push,
            rejected,
            thread_writes() as f64 / (sent2.load(Relaxed) / JOINTS as u64) as f64,
        )
    });

    // Reflex on core 2: wakes on each mcu0 sample, answers it with a command.
    let (mut imu, cmd) = (db.subscribe(IMU[0]).unwrap(), db.producer(CMD).unwrap());
    let reflex = std::thread::spawn(move || {
        app_thread(l.pinned.then_some(2), l.fifo);
        let (mut inbound, mut lagged) = (vec![], 0);
        while now() < until {
            match futures::executor::block_on(imu.recv()) {
                Ok(s) => {
                    let t = s.value.t;
                    if t >= from {
                        inbound.push(now().saturating_sub(t))
                    }
                    cmd.produce(Cmd {
                        t,
                        torque: s.value.gyro[0] * 0.1,
                    });
                }
                Err(DbError::BufferLagged { lag_count, .. }) => lagged += lag_count,
                Err(e) => panic!("{e:?}"),
            }
        }
        (inbound, lagged)
    });

    sleep_until(from);
    let cpu0 = thread_cpu_ns(aimdb_clock);
    sleep_until(until);
    let cpu = thread_cpu_ns(aimdb_clock) - cpu0;
    let (late, push, rejected, writes) = control.join().unwrap();
    let (inbound, lagged) = reflex.join().unwrap();
    std::thread::sleep(Duration::from_millis(60));
    let unlogged = sent.load(Relaxed) - logged.load(Relaxed);
    stop.store(true, Relaxed);
    burn.into_iter().for_each(|b| b.join().unwrap());
    aimdb.join().unwrap();

    // Closing stdin asks the MCU process for its samples: `round trip` lines.
    drop(child.stdin.take());
    let mut o = Out {
        late,
        push,
        writes,
        inbound,
        lost: rejected + lagged + unlogged,
        cpu: cpu as f64 / secs / 1e9,
        ..Default::default()
    };
    for line in lines.map(|l| l.unwrap()) {
        let mut w = line.split(' ');
        match (w.next().unwrap(), w.next().unwrap(), w.next().unwrap()) {
            ("wire", bytes, _) => o.wire = bytes.parse().unwrap(),
            ("rtt", t, d) => {
                let t: u64 = t.parse().unwrap();
                if t >= from && t < until - 100_000_000 {
                    o.round.push(d.parse().unwrap())
                }
            }
            ("sent", t, _) => {
                let t: u64 = t.parse().unwrap();
                if t >= from && t < until - 100_000_000 {
                    o.mcu_sent += 1
                }
            }
            other => panic!("{other:?}"),
        }
    }
    child.wait().unwrap();
    o.mcu_seen = o.round.len() as u64;
    o
}

fn q(v: &[u64], p: f64) -> f64 {
    v[((v.len() - 1) as f64 * p) as usize] as f64 / 1e3
}
/// Pooled p50, p99 (lowest-highest round) and max.
fn us(rounds: &[Out], f: fn(&Out) -> &Vec<u64>) -> String {
    let sorted = |mut v: Vec<u64>| {
        assert!(!v.is_empty(), "no samples");
        v.sort_unstable();
        v
    };
    let all = sorted(rounds.iter().flat_map(|o| f(o).iter().copied()).collect());
    let p99: Vec<f64> = rounds
        .iter()
        .map(|o| q(&sorted(f(o).clone()), 0.99))
        .collect();
    format!(
        "{:.1} / {:.0} ({:.0}-{:.0}) / {:.0}",
        q(&all, 0.5),
        q(&all, 0.99),
        p99.iter().cloned().fold(f64::MAX, f64::min),
        p99.iter().cloned().fold(0., f64::max),
        q(&all, 1.0)
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "mcu") {
        pin(&[3]);
        return mcu::run();
    }
    let secs: f64 = args.get(1).map_or(2.5, |s| s.parse().unwrap());
    let rounds: usize = args.get(2).map_or(3, |s| s.parse().unwrap());
    // Optional comma-separated indices: which loads and layouts to run.
    let pick = |n: usize, len: usize| -> Vec<usize> {
        args.get(n).map_or((0..len).collect(), |s| {
            s.split(',').map(|i| i.parse().unwrap()).collect()
        })
    };
    let (loads, layouts) = (pick(3, LOADS.len()), pick(4, LAYOUTS.len()));
    pin(&[0, 1, 2]);
    // Rounds interleave the layouts, so drift in the host hits all of them.
    let mut floor = vec![];
    let mut all: Vec<Vec<Vec<Out>>> = LOADS
        .iter()
        .map(|_| LAYOUTS.iter().map(|_| vec![]).collect())
        .collect();
    for r in 0..rounds {
        floor.push(Out {
            late: noise_floor(secs),
            ..Default::default()
        });
        for &i in &loads {
            for k in 0..layouts.len() {
                let j = layouts[(k + r) % layouts.len()];
                all[i][j].push(run(LAYOUTS[j], LOADS[i].1, secs));
            }
        }
    }
    println!("{rounds} rounds of {secs} s. µs: p50 / p99 (lowest-highest round) / max\n");
    println!("tick lateness without AimDB: {}\n", us(&floor, |o| &o.late));
    println!("| load | layout | tick lateness | publish, per tick | writes per tick | MCU→app | MCU→app→MCU | lost | answered | AimDB core |\n|---|---|---|---|---|---|---|---|---|---|");
    for (i, load) in LOADS.iter().enumerate() {
        for (j, l) in LAYOUTS.iter().enumerate() {
            let o = &all[i][j];
            if o.is_empty() {
                continue;
            }
            let cpu = if l.pinned {
                format!(
                    "{:.0}%",
                    o.iter().map(|o| o.cpu).sum::<f64>() / rounds as f64 * 100.
                )
            } else {
                "-".into()
            };
            let sum = |f: fn(&Out) -> u64| o.iter().map(f).sum::<u64>();
            println!(
                "| {} | {} | {} | {} | {:.2} | {} | {} | {} | {}/{} | {} |",
                load.0,
                l.name,
                us(o, |o| &o.late),
                us(o, |o| &o.push),
                o.iter().map(|o| o.writes).sum::<f64>() / rounds as f64,
                us(o, |o| &o.inbound),
                us(o, |o| &o.round),
                sum(|o| o.lost),
                sum(|o| o.mcu_seen),
                sum(|o| o.mcu_sent),
                cpu
            );
        }
    }
    let wire = all.iter().flatten().flatten().next().unwrap().wire;
    println!(
        "\nwire: {wire:.0} bytes per IMU sample ({:.2} ms at 1 Mbaud 8N1)",
        wire * 10. / 1e3
    );
}
