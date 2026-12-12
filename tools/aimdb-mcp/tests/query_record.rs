//! `query_record` against a real AimX server over a Unix socket (#580): it
//! sends the default limit, returns the stored rows, and explains a server
//! without persistence.

use std::sync::{Arc, Mutex};

use aimdb_core::buffer::BufferCfg;
use aimdb_core::remote::AimxConfig;
use aimdb_core::AimDbBuilder;
use aimdb_mcp::tools;
use aimdb_persistence::{
    AimDbBuilderPersistExt, BoxFuture, PersistenceBackend, PersistenceError, QueryParams,
    StoredValue,
};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_uds_connector::UdsServer;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Reading {
    c: f64,
}

/// Returns two fixed rows and remembers what it was asked.
#[derive(Default)]
struct MockBackend {
    asked: Mutex<Vec<(String, QueryParams)>>,
}

impl PersistenceBackend for MockBackend {
    fn store<'a>(
        &'a self,
        _record_name: &'a str,
        _value: &'a Value,
        _timestamp: u64,
    ) -> BoxFuture<'a, Result<(), PersistenceError>> {
        Box::pin(async { Ok(()) })
    }

    fn query<'a>(
        &'a self,
        record_pattern: &'a str,
        params: QueryParams,
    ) -> BoxFuture<'a, Result<Vec<StoredValue>, PersistenceError>> {
        self.asked
            .lock()
            .unwrap()
            .push((record_pattern.to_string(), params));
        Box::pin(async {
            Ok(vec![
                StoredValue {
                    record_name: "temp.berlin".into(),
                    value: json!({"c": 18.0}),
                    stored_at: 1_797_058_800_000,
                },
                StoredValue {
                    record_name: "temp.berlin".into(),
                    value: json!({"c": 18.5}),
                    stored_at: 1_797_058_860_000,
                },
            ])
        })
    }

    fn cleanup(&self, _older_than: u64) -> BoxFuture<'_, Result<u64, PersistenceError>> {
        Box::pin(async { Ok(0) })
    }
}

/// Start a UDS server, with `backend` as its persistence if given.
async fn serve(sock: &std::path::Path, backend: Option<Arc<MockBackend>>) -> String {
    let endpoint = sock.to_str().unwrap().to_string();
    let config = AimxConfig::uds_default().socket_path(&endpoint);
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(UdsServer::from_config(config));
    if let Some(backend) = backend {
        builder = builder.with_persistence(backend, std::time::Duration::from_secs(3600));
    }
    builder.configure(aimdb_core::Name::<Reading>::new("temp.berlin"), |reg| {
        reg.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (_db, runner) = builder.build().await.expect("build db");
    tokio::spawn(runner.run());
    endpoint
}

#[tokio::test]
async fn query_record_returns_history_and_explains_a_server_without_it() {
    tools::init_connection_pool(aimdb_mcp::connection::ConnectionPool::new());
    let dir = tempfile::tempdir().unwrap();

    let backend = Arc::new(MockBackend::default());
    let endpoint = serve(&dir.path().join("with.sock"), Some(backend.clone())).await;
    let reply = tools::query_record(Some(
        json!({ "endpoint": endpoint, "record_name": "temp.*", "since": "24h" }),
    ))
    .await
    .expect("query_record");
    assert_eq!(reply["count"], 2);
    assert_eq!(
        reply["rows"][1],
        json!({
            "topic": "temp.berlin",
            "time": "2026-12-12T07:01:00.000Z",
            "ts_ms": 1_797_058_860_000_u64,
            "value": {"c": 18.5}
        })
    );
    let asked = backend.asked.lock().unwrap().clone();
    let [(pattern, params)] = asked.as_slice() else {
        panic!("one query expected, got {asked:?}");
    };
    assert_eq!(pattern, "temp.*");
    // The front end's default, not the server's newest-row-only default.
    assert_eq!(params.limit_per_record, Some(50));
    assert!(params.start_time.is_some());
    assert_eq!(params.end_time, None);

    let endpoint = serve(&dir.path().join("without.sock"), None).await;
    let err = tools::query_record(Some(
        json!({ "endpoint": endpoint, "record_name": "temp.berlin" }),
    ))
    .await
    .expect_err("no persistence")
    .to_string();
    assert!(
        err.contains("history is not enabled on this instance"),
        "{err}"
    );
}
