//! A `SerialServer` that restarts while the client keeps the line open (#612).
//!
//! A UART never closes, so a client cannot see the board behind it reset: the
//! line stays up, and the board comes back with no session. Without a way to
//! notice, the client's subscriptions are gone for good and its mirrored
//! records keep their last value. The server reports in its `Pong` whether it
//! holds a session opened by a `hello`; a client that greeted and hears "no"
//! starts a new session on the same line and subscribes again.

#![cfg(feature = "std")]

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::session::ClientConfig;
use aimdb_core::{AimDb, AimDbBuilder};
use aimdb_serial_connector::{SerialClient, SerialServer};
use aimdb_tokio_adapter::net::TokioByteStream;
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Temp {
    c: u64,
}

/// Where bytes the client sends go: the board running now, or nowhere while
/// it reboots.
type BoardSink = Arc<tokio::sync::Mutex<Option<WriteHalf<DuplexStream>>>>;

/// One boot of the board: its database and the task carrying its bytes to the line.
struct Board {
    db: Arc<AimDb>,
    runner: JoinHandle<()>,
    uplink: JoinHandle<()>,
}

impl Board {
    /// Reset: everything the board held is gone, and it says nothing first.
    async fn reset(self, sink: &BoardSink) {
        self.runner.abort();
        self.uplink.abort();
        *sink.lock().await = None;
    }

    fn set(&self, c: u64) {
        let key = aimdb_core::Name::<Temp>::new("temp");
        self.db.produce(key, Temp { c }).expect("produce");
    }
}

/// Boot the board with `temp` already at `c`.
async fn boot(
    sink: &BoardSink,
    line_wr: &Arc<tokio::sync::Mutex<WriteHalf<DuplexStream>>>,
    c: u64,
) -> Board {
    let key = aimdb_core::Name::<Temp>::new("temp");
    let (board_end, relay_end) = tokio::io::duplex(64 * 1024);
    let (mut relay_rd, relay_wr) = tokio::io::split(relay_end);
    *sink.lock().await = Some(relay_wr);
    let line_wr = line_wr.clone();
    let uplink = tokio::spawn(async move {
        let mut buf = [0u8; 256];
        while let Ok(n) = relay_rd.read(&mut buf).await {
            if n == 0 || line_wr.lock().await.write_all(&buf[..n]).await.is_err() {
                break;
            }
        }
    });

    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(SerialServer::new(TokioByteStream(board_end)));
    builder.configure(key, |reg| {
        reg.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (db, runner) = builder.build().await.expect("build board db");
    let board = Board {
        db: Arc::new(db),
        runner: tokio::spawn(runner.run()),
        uplink,
    };
    board.set(c);
    board
}

/// The latest `temp` the client has mirrored, if any.
fn mirrored(db: &AimDb) -> Option<u64> {
    db.try_latest_as_json("temp")
        .and_then(|s| s.value["c"].as_u64())
}

/// Wait up to `within` for the client to mirror `want`.
async fn reaches(db: &AimDb, want: u64, within: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + within;
    while tokio::time::Instant::now() < deadline {
        if mirrored(db) == Some(want) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn a_mirror_resumes_after_the_board_resets() {
    resumes_after(Duration::from_millis(150)).await;
}

/// A slow reboot, down for eight keepalive windows. The client cannot redial a
/// line it was handed, so it must keep pinging instead of giving up on the
/// silent board (#638), or nobody is there to greet the next boot.
#[tokio::test]
async fn a_mirror_resumes_after_a_slow_reboot() {
    resumes_after(Duration::from_millis(800)).await;
}

/// Reset the board twice, `down` for that long each time, and expect the mirror
/// to carry on over the same line.
async fn resumes_after(down: Duration) {
    let key = aimdb_core::Name::<Temp>::new("temp");
    // The line: the client holds one end for its whole life.
    let (client_end, line_end) = tokio::io::duplex(64 * 1024);

    // The board side of the line, which outlives every boot.
    let (mut line_rd, line_wr): (ReadHalf<DuplexStream>, _) = tokio::io::split(line_end);
    let line_wr = Arc::new(tokio::sync::Mutex::new(line_wr));
    let sink: BoardSink = Arc::new(tokio::sync::Mutex::new(None));
    {
        let sink = sink.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            while let Ok(n) = line_rd.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut sink = sink.lock().await;
                if let Some(board) = sink.as_mut() {
                    if board.write_all(&buf[..n]).await.is_err() {
                        *sink = None;
                    }
                }
            }
        });
    }

    let mut board = boot(&sink, &line_wr, 1).await;

    // A short keepalive keeps the test quick; `SerialClient` defaults to
    // `SERIAL_KEEPALIVE_MS`.
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(
            SerialClient::new(TokioByteStream(client_end)).with_config(ClientConfig {
                reconnect: false,
                sends_hello: true,
                keepalive_interval: Some(100),
                ..ClientConfig::default()
            }),
        );
    builder.configure(key, |reg| {
        reg.buffer(BufferCfg::SingleLatest)
            .with_remote_access()
            .link_from("serial://temp")
            .with_deserializer(|_ctx, d: &[u8]| {
                serde_json::from_slice::<Temp>(d)
                    .map_err(|e| aimdb_core::IngestError::from(e.to_string()))
            })
            .finish();
    });
    let (client, runner) = builder.build().await.expect("build client db");
    tokio::spawn(runner.run());

    assert!(
        reaches(&client, 1, Duration::from_secs(3)).await,
        "first boot"
    );

    for generation in 2..=3u64 {
        board.reset(&sink).await;
        tokio::time::sleep(down).await;
        // The new boot already has a value: the client catches up from the
        // snapshot of its new subscription, without a further write.
        let base = generation * 100;
        board = boot(&sink, &line_wr, base).await;
        assert!(
            reaches(&client, base, Duration::from_secs(3)).await,
            "boot {generation}: no snapshot after the reset (latest: {:?})",
            mirrored(&client)
        );
        board.set(base + 1);
        assert!(
            reaches(&client, base + 1, Duration::from_secs(3)).await,
            "boot {generation}: no live update after the reset (latest: {:?})",
            mirrored(&client)
        );
    }
}
