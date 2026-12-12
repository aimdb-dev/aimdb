//! Every `aimdb-mcp` tool shares one serial session (#451).
//!
//! A UART never closes, so a board learns of a new client only from a `hello`,
//! and a `hello` resets its session, drain cursors included. If a tool opened
//! its own connection, it would either fail (the tty is already open) or say
//! `hello` again and lose the cursor `drain_record` reads.
//!
//! The board is a `SerialServer` behind a pty; `aimdb-mcp` opens the other
//! side as `serial://…`. A relay between the pty and the board counts the
//! `hello`s the board receives.

#![cfg(all(feature = "transport-serial", target_os = "linux"))]

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::remote::SecurityPolicy;
use aimdb_core::AimDbBuilder;
use aimdb_mcp::tools;
use aimdb_serial_connector::framing::FrameAccumulator;
use aimdb_serial_connector::SerialServer;
use aimdb_tokio_adapter::net::TokioByteStream;
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Reading {
    n: u64,
}

/// A pty pair: the master (the board's wire) and the slave's path (the
/// host's tty). The slave fd is held open so the master never sees a
/// hang-up between host opens.
struct Pty {
    master: File,
    path: String,
    _slave: OwnedFd,
}

fn openpty() -> Pty {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: `openpty` writes two fresh fds; null name/termios/winsize are
    // allowed.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
    // SAFETY: both fds were just returned by `openpty` and are owned here.
    let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let path = std::fs::read_link(format!("/proc/self/fd/{}", {
        use std::os::fd::AsRawFd;
        slave.as_raw_fd()
    }))
    .unwrap()
    .to_string_lossy()
    .into_owned();
    Pty {
        master,
        path,
        _slave: slave,
    }
}

/// Relay bytes between the pty master and the board's end of a duplex,
/// counting the `hello` requests on the way to the board. Blocking pty I/O
/// runs on plain threads, so nothing left blocked can stall the runtime.
fn relay(master: File, board_line: tokio::io::DuplexStream, hellos: Arc<AtomicUsize>) {
    let (mut line_rd, mut line_wr) = tokio::io::split(board_line);
    let mut master_wr = master.try_clone().unwrap();
    let mut master_rd = master;

    // host → board
    let (to_board, mut to_board_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut frames = FrameAccumulator::new();
        let mut buf = [0u8; 512];
        while let Ok(n) = master_rd.read(&mut buf) {
            if n == 0 {
                break;
            }
            frames.push_bytes(&buf[..n]);
            while let Some(frame) = frames.next_frame() {
                let Ok(frame) = frame else { continue };
                let msg: Value = serde_json::from_slice(&frame).unwrap_or(Value::Null);
                if msg["method"] == "hello" {
                    hellos.fetch_add(1, SeqCst);
                }
            }
            if to_board.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(bytes) = to_board_rx.recv().await {
            if line_wr.write_all(&bytes).await.is_err() {
                break;
            }
        }
    });

    // board → host
    let (to_host, to_host_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok(n) = line_rd.read(&mut buf).await {
            if n == 0 || to_host.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Ok(bytes) = to_host_rx.recv() {
            if master_wr.write_all(&bytes).is_err() {
                break;
            }
        }
    });
}

type Board = aimdb_core::AimDb;

/// A board behind a pty: a ring of events, a state record and a writable
/// record.
async fn board_on(master: File, hellos: Arc<AtomicUsize>) -> Board {
    let key_events_1 = aimdb_core::Name::<Reading>::new("events");
    let key_state_2 = aimdb_core::Name::<Reading>::new("state");
    let key_config_3 = aimdb_core::Name::<Reading>::new("config");
    let (board_end, line_end) = tokio::io::duplex(64 * 1024);
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(
            SerialServer::new(TokioByteStream(board_end))
                .security_policy(SecurityPolicy::read_write().with_writable_key("config")),
        );
    builder.configure(key_events_1, |reg| {
        reg.buffer(BufferCfg::SpmcRing { capacity: 16 })
            .with_remote_access();
    });
    builder.configure(key_state_2, |reg| {
        reg.buffer(BufferCfg::SingleLatest)
            .with_remote_access()
            .link_from("serial://reading")
            .with_admitting_deserializer(&[1], |_, _, bytes| {
                Ok(aimdb_core::IngestValue::upgraded(
                    Reading { n: bytes[0] as u64 },
                    1,
                ))
            })
            .finish();
    });
    builder.configure(key_config_3, |reg| {
        reg.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (board, runner) = builder.build().await.expect("build board");
    tokio::spawn(runner.run());
    aimdb_core::InboundDispatch::new(&board, "serial", &aimdb_core::ExactGrammar)
        .unwrap()
        .dispatch("reading", &[42]);

    relay(master, line_end, hellos);
    board
}

async fn start_board() -> (Board, String, Arc<AtomicUsize>) {
    let pty = openpty();
    let hellos = Arc::new(AtomicUsize::new(0));
    let board = board_on(pty.master, hellos.clone()).await;
    // The relay threads keep their ends; the slave must outlive the test.
    std::mem::forget(pty._slave);

    tools::init_connection_pool(aimdb_mcp::connection::ConnectionPool::new());
    let endpoint = format!("serial://{}?baud=115200", pty.path);
    (board, endpoint, hellos)
}

#[tokio::test]
async fn get_record_shares_the_drain_session_over_serial() {
    let key_events_4 = aimdb_core::Name::<Reading>::new("events");
    let (board, endpoint, hellos) = start_board().await;
    let drain = || {
        tools::drain_record(Some(
            json!({ "endpoint": endpoint, "record_name": "events" }),
        ))
    };
    let get =
        |name: &str| tools::get_record(Some(json!({ "endpoint": endpoint, "record_name": name })));

    // 1. Open the ring's drain cursor.
    let first = drain().await.expect("first drain");
    assert_eq!(first["count"], 0);

    // 2. The board publishes events.
    let events = board.producer(key_events_4).unwrap();
    for n in 1..=3 {
        events.produce(Reading { n });
    }

    // 3. Read other records on the same session, misses included.
    let got = get("state").await.expect("get_record over serial");
    assert_eq!(got["value"], json!({ "n": 42 }));
    let err = get("missing")
        .await
        .expect_err("unknown record")
        .to_string();
    assert!(err.contains("not_found"), "{err}");
    let err = get("events").await.expect_err("a ring").to_string();
    assert!(err.contains("unsupported"), "{err}");
    // An error reply from drain keeps the session too.
    let err = tools::drain_record(Some(
        json!({ "endpoint": endpoint, "record_name": "missing" }),
    ))
    .await
    .expect_err("unknown record")
    .to_string();
    assert!(err.contains("not_found"), "{err}");
    // Let any deferred cleanup run before the session is used again.
    tokio::time::sleep(Duration::from_millis(50)).await;

    // 4. The cursor survived: the drain returns the queued events.
    let mut ns = Vec::new();
    for _ in 0..100 {
        let page = drain().await.expect("drain");
        ns.extend(
            page["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["value"]["n"].clone()),
        );
        if ns.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(ns, [1, 2, 3]);

    // 5. One session the whole time, still usable.
    let got = get("state").await.expect("get_record after the drains");
    assert_eq!(got["value"], json!({ "n": 42 }));
    assert_eq!(
        hellos.load(SeqCst),
        1,
        "the board received exactly one hello"
    );
}

#[tokio::test]
async fn every_tool_shares_the_drain_session_over_serial() {
    let key_events_5 = aimdb_core::Name::<Reading>::new("events");
    let (board, endpoint, hellos) = start_board().await;
    let at = |extra: Value| {
        let mut args = json!({ "endpoint": endpoint });
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        Some(args)
    };
    let drain = || tools::drain_record(at(json!({ "record_name": "events" })));

    // 1. Open the ring's drain cursor.
    let first = drain().await.expect("first drain");
    assert_eq!(first["count"], 0);

    // 2. The board publishes events.
    let events = board.producer(key_events_5).unwrap();
    for n in 1..=3 {
        events.produce(Reading { n });
    }

    // 3. Call each tool once on the same session.
    let listed = tools::list_records(at(json!({})))
        .await
        .expect("list_records");
    let records = listed.as_array().unwrap();
    assert_eq!(records.len(), 3);
    let state = records.iter().find(|r| r["record_key"] == "state").unwrap();
    let last = &state["inbound_routes"][0]["stats"]["last_admission"];
    assert_eq!(last["source_version"], 1);
    assert_eq!(last["outcome"], "upgraded");
    assert!(last["at_ns"].is_u64());
    tools::set_record(at(json!({ "record_name": "config", "value": { "n": 7 } })))
        .await
        .expect("set_record");
    let info = tools::get_instance_info(at(json!({})))
        .await
        .expect("get_instance_info");
    assert_eq!(info["endpoint"], json!(endpoint));
    tools::graph_nodes(at(json!({})))
        .await
        .expect("graph_nodes");
    tools::graph_edges(at(json!({})))
        .await
        .expect("graph_edges");
    tools::graph_topo_order(at(json!({})))
        .await
        .expect("graph_topo_order");
    // This tool matches the record type name, not its key.
    let metrics = tools::get_buffer_metrics(at(json!({ "record_key": "Reading" })))
        .await
        .expect("get_buffer_metrics");
    assert_eq!(metrics["found"], true);
    tools::reset_buffer_metrics(at(json!({})))
        .await
        .expect("reset_buffer_metrics");
    let profiling = tools::get_stage_profiling(at(json!({ "record_key": "events" })))
        .await
        .expect("get_stage_profiling");
    assert_eq!(profiling["found"], true);
    tools::reset_stage_profiling(at(json!({})))
        .await
        .expect("reset_stage_profiling");
    let got = tools::get_record(at(json!({ "record_name": "state" })))
        .await
        .expect("get_record");
    assert_eq!(got["value"], json!({ "n": 42 }));

    // Error replies keep the session too.
    let err = tools::drain_record(at(json!({ "record_name": "missing" })))
        .await
        .expect_err("unknown record")
        .to_string();
    assert!(err.contains("not_found"), "{err}");
    tools::set_record(at(json!({ "record_name": "state", "value": { "n": 0 } })))
        .await
        .expect_err("a record that is not writable");
    // Let any deferred cleanup run before the session is used again.
    tokio::time::sleep(Duration::from_millis(50)).await;

    // 4. The cursor survived: the drain returns the queued events.
    let mut ns = Vec::new();
    for _ in 0..100 {
        let page = drain().await.expect("drain");
        ns.extend(
            page["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["value"]["n"].clone()),
        );
        if ns.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(ns, [1, 2, 3]);

    // 5. One session the whole time.
    assert_eq!(
        hellos.load(SeqCst),
        1,
        "the board received exactly one hello"
    );
}

/// Parallel first calls wait for one connect: racing their own would find the
/// tty busy.
#[tokio::test]
async fn concurrent_first_calls_open_one_session() {
    let (_board, endpoint, hellos) = start_board().await;
    let list = || tools::list_records(Some(json!({ "endpoint": endpoint })));

    let (a, b, c, d) = tokio::join!(list(), list(), list(), list());
    for result in [a, b, c, d] {
        result.expect("list_records");
    }
    assert_eq!(hellos.load(SeqCst), 1, "one connect, one hello");
}

/// A port the pool holds is found by its device, whatever the endpoint's
/// spelling, without a second `hello`; and anyone else opening it is told it
/// is in use.
#[tokio::test]
async fn a_held_port_is_reported_and_not_reopened() {
    let (_board, endpoint, hellos) = start_board().await;
    let path = aimdb_client::parse_endpoint(&endpoint).unwrap().target;
    let pool = aimdb_mcp::connection::ConnectionPool::new();
    pool.get_client(&endpoint).await.expect("connect");

    // `discover_instances` reports the canonical endpoint without the default baud.
    let (held_as, welcome) = pool.live_serial(&path).await.expect("held");
    assert_eq!(held_as, format!("serial://{path}"));
    assert!(welcome.permissions.iter().any(|p| p == "read"));
    // The default baud left out is the same port, the same session.
    pool.get_client(&held_as).await.expect("same client");
    assert_eq!(hellos.load(SeqCst), 1, "one connect, one hello");

    // Ports open exclusively: a second opener gets the reason.
    let why = aimdb_client::serial::open_failure(&path, 115_200)
        .await
        .expect("the port is held");
    assert!(why.contains("in use"), "{why}");
    let err = aimdb_client::AimxConnection::connect(&endpoint)
        .await
        .err()
        .expect("the port is held")
        .to_string();
    assert!(err.contains("in use"), "{err}");
    assert_eq!(hellos.load(SeqCst), 1, "the failed open sent nothing");
}

/// Keep the master open in the parent across both board processes so the
/// client cannot detect a hangup. Only the new board knows it lost the session.
#[tokio::test]
async fn serial_watch_detects_board_restart() {
    use aimdb_client::{await_updates, WatchStatus};
    use aimdb_mcp::{connection::ConnectionPool, tools::watch_record::watch};
    use std::os::fd::AsFd;
    use std::process::{Child, Command};
    use tokio::time::Instant;

    const CHILD: &str = "AIMDB_TEST_BOARD";
    if std::env::var_os(CHILD).is_some() {
        let master = std::io::stdin().as_fd().try_clone_to_owned().unwrap();
        let _board = board_on(master.into(), Arc::default()).await;
        tokio::time::sleep(Duration::from_secs(20)).await;
        return;
    }

    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let pty = openpty();
    let boot = || {
        Server(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "serial_watch_detects_board_restart"])
                .env(CHILD, "1")
                .stdin(pty.master.try_clone().unwrap())
                .spawn()
                .unwrap(),
        )
    };
    let server = boot();
    let endpoint = format!("serial://{}", pty.path);
    let pool = ConnectionPool::new();
    let client = pool.get_client(&endpoint).await.unwrap();
    // Exercise the CLI's one-shot subscription alongside MCP's durable watch.
    let mut stream = client.lock().await.subscribe("state").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let first = await_updates(&mut stream, None, 1, Some(deadline), |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(first.outcome, WatchStatus::Ok);

    let args = json!({"endpoint": endpoint, "record_name": "state", "count": 12});
    let mcp = watch(&pool, Some(args));
    tokio::pin!(mcp);

    // Silence alone must not end a watch. Let a healthy board answer a ping.
    let interval = aimdb_serial_connector::connector::SERIAL_KEEPALIVE_MS;
    tokio::select! {
        result = &mut mcp => panic!("watch ended before reset: {result:?}"),
        _ = tokio::time::sleep(Duration::from_millis(interval + 250)) => {}
    }
    client.lock().await.get_record("state").await.unwrap();
    drop(client);

    drop(server);
    let _restarted = boot();
    let result = await_updates(stream, None, 11, Some(deadline), |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(result.received, 0);
    assert_eq!(result.outcome, WatchStatus::Disconnected);
    let result = mcp.await.unwrap();
    assert_eq!(result["received"], 1);
    assert_eq!(result["outcome"], "disconnected");

    // The pool must replace the stale connection on the next call.
    let args = json!({"endpoint": endpoint, "record_name": "state"});
    let fresh = watch(&pool, Some(args)).await.unwrap();
    assert_eq!(fresh["outcome"], "ok");
}
