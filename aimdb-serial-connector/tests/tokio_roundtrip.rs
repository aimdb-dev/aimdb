//! End-to-end AimX over the tokio serial transport, without hardware: the two
//! ends of a `tokio::io::duplex()` pipe stand in for a crossover serial cable.
//! The production server (`serve` + `AimxDispatch`) answers on one end; the
//! `run_client` engine drives RPC on the other — proving the COBS framing over
//! the adapter's byte stream carries the real protocol both directions.

#![cfg(feature = "std")]

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::remote::AimxConfig;
use aimdb_core::session::aimx::{AimxCodec, AimxDispatch};
use aimdb_core::session::{
    run_client, serve, ClientConfig, Connection, Dispatch, Payload, SessionConfig, SessionLimits,
};
use aimdb_core::session::{OneShotDialer, OneShotListener};
use aimdb_core::AimDbBuilder;
use aimdb_serial_connector::connector::framed;
use aimdb_tokio_adapter::net::TokioByteStream;
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A writable config-style record (SingleLatest, no producer → remotely settable).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Setting {
    level: u64,
}

#[tokio::test]
async fn aimx_roundtrips_over_the_serial_transport() {
    let key_setting_1 = aimdb_core::Name::<Setting>::new("setting");
    let (server_end, client_end) = tokio::io::duplex(8192);

    // A real server db with one remotely-readable record (no connector — we drive
    // `serve` directly over the duplex below).
    let mut builder = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    builder.configure(key_setting_1, |reg| {
        reg.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (db, runner) = builder.build().await.expect("build db");
    let db = Arc::new(db);
    tokio::spawn(runner.run());
    db.set_record_from_json("setting", json!({ "level": 42 }))
        .expect("seed setting");

    // Server: AimX dispatch over the server end of the pipe.
    let dispatch: Arc<dyn Dispatch> =
        Arc::new(AimxDispatch::new(db.clone(), AimxConfig::uds_default()));
    let session_config = SessionConfig {
        limits: SessionLimits {
            max_connections: 1,
            max_subs_per_connection: 8,
            ..Default::default()
        },
        reads_hello: false,
        acks_subscribe: false,
        reports_session: false,
    };
    tokio::spawn(serve(
        OneShotListener::new(framed(TokioByteStream(server_end))),
        Arc::new(AimxCodec),
        dispatch,
        session_config,
    ));

    // Client: the proactive engine over the client end.
    let client_config = ClientConfig {
        sends_hello: false,
        ..ClientConfig::default()
    };
    let ctx = aimdb_core::RuntimeContext::new(Arc::new(TokioAdapter));
    let (handle, engine) = run_client(
        OneShotDialer::new(framed(TokioByteStream(client_end))),
        AimxCodec,
        client_config,
        ctx,
    );
    tokio::spawn(engine);

    // RPC: record.get {name:"setting"} → the seeded value, carried over COBS frames.
    let params: Payload = serde_json::to_vec(&json!({ "name": "setting" }))
        .unwrap()
        .into();
    let reply = tokio::time::timeout(Duration::from_secs(5), handle.call("record.get", params))
        .await
        .expect("rpc within timeout")
        .expect("rpc ok");
    // AimX 4.0: `{"value": <value>, "ts": <write stamp>}`.
    let reply: serde_json::Value = serde_json::from_slice(&reply).expect("json reply");
    assert_eq!(reply["value"], json!({ "level": 42 }));
    assert!(
        reply["ts"].is_u64(),
        "the reply carries the write stamp: {reply}"
    );

    // A second RPC reuses the same framed connection (proves the stream re-syncs
    // frame-to-frame, not just on the first message).
    let list = tokio::time::timeout(
        Duration::from_secs(5),
        handle.call("record.list", Payload::from(&b"{}"[..])),
    )
    .await
    .expect("rpc within timeout")
    .expect("rpc ok");
    let records: serde_json::Value = serde_json::from_slice(&list).expect("json reply");
    assert!(
        records.as_array().is_some_and(|a| !a.is_empty()),
        "record.list returns the configured records: {records}"
    );
}

/// A chunk that fails to COBS-decode (line noise, or bytes from a session we
/// joined mid-stream) must not kill the connection: `recv` drops it and resyncs on
/// the next sentinel, yielding the following good frame instead of erroring.
#[tokio::test]
async fn recv_resyncs_past_a_corrupt_frame() {
    use aimdb_serial_connector::framing::{encode_frame, DELIM};
    use tokio::io::AsyncWriteExt;

    let (mut peer, conn_end) = tokio::io::duplex(1024);
    let mut conn = framed(TokioByteStream(conn_end));

    // `0x05` is a COBS code byte promising four more bytes that never arrive, so the
    // delimited chunk fails to decode; follow it with a valid frame.
    let mut wire = vec![0x05, DELIM];
    encode_frame(b"after-noise", &mut wire);
    peer.write_all(&wire).await.expect("write wire");

    let frame = conn
        .recv()
        .await
        .expect("recv must not error on a bad frame")
        .expect("a frame after the noise");
    assert_eq!(frame, b"after-noise");
}
