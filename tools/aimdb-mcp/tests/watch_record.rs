//! Exercise the MCP watcher against a live AimX connection.
#![cfg(unix)]
use std::sync::Arc;
use std::time::Duration;

use aimdb_core::{buffer::BufferCfg, remote::AimxConfig, AimDbBuilder, Name};
use aimdb_mcp::{connection::ConnectionPool, tools::watch_record::watch};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_uds_connector::UdsServer;
use serde_json::json;

#[tokio::test]
async fn snapshot_live_updates_and_partial_timeout_share_a_session() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("aimdb.sock");
    let endpoint = socket.to_str().unwrap();
    let config = AimxConfig::uds_default().socket_path(endpoint);
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(UdsServer::from_config(config));
    let key = Name::<u64>::new("temperature");
    builder.configure(key, |reg| {
        reg.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (db, runner) = builder.build().await.unwrap();
    tokio::spawn(runner.run());
    let producer = db.producer(key).unwrap();
    producer.produce(7);
    let pool = ConnectionPool::new();
    let args = json!({"endpoint":endpoint,"record_name":"temperature"});
    let first = watch(&pool, Some(args.clone())).await.unwrap();
    assert_eq!(first["outcome"], "ok");
    assert_eq!(first["updates"][0]["value"], 7);
    assert_eq!(first["updates"][0]["snapshot_end"], true);

    let mut live = args.clone();
    live["new_only"] = json!(true);
    live["count"] = json!(2);
    live["timeout_seconds"] = json!(3);
    let writes = async {
        let mut n = 8;
        loop {
            tokio::time::sleep(Duration::from_millis(25)).await;
            producer.produce(n);
            n += 1;
        }
    };
    let result = tokio::select! {
        result = watch(&pool,Some(live)) => result.unwrap(),
        _ = writes => unreachable!(),
    };
    assert_eq!(result["outcome"], "ok");
    assert_eq!(result["received"], 2);
    assert_eq!(result["updates"].as_array().unwrap().len(), 2);
    assert!(result["updates"][0]["value"].as_u64().unwrap() > 7);
    assert_eq!(result["updates"][0]["snapshot_end"], false);

    let mut partial = args;
    partial["count"] = json!(2);
    partial["timeout_seconds"] = json!(1);
    let result = watch(&pool, Some(partial)).await.unwrap();
    assert_eq!(result["outcome"], "timeout");
    assert_eq!(result["received"], 1);
    assert_eq!(result["updates"].as_array().unwrap().len(), 1);
    assert_eq!(pool.connection_count().await, 1);

    // A key the instance does not serve fails at once instead of timing out.
    let started = std::time::Instant::now();
    let missing = json!({"endpoint":endpoint,"record_name":"temprature","timeout_seconds":5});
    let err = watch(&pool, Some(missing)).await.unwrap_err();
    assert!(err.to_string().contains("not_found"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(2));
}
