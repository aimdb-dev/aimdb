//! One bounded subscription per local MCP call.
use crate::{
    connection::ConnectionPool,
    error::{McpError, McpResult},
};
use aimdb_client::{await_updates, WatchOutcome, WatchStatus};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::{timeout_at, Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    endpoint: Option<String>,
    record_name: String,
    count: Option<usize>,
    timeout_seconds: Option<u64>,
    #[serde(default)]
    new_only: bool,
}

/// Collect a snapshot and live updates, or only live updates when requested.
pub async fn watch(pool: &ConnectionPool, args: Option<Value>) -> McpResult<Value> {
    let request: Request = serde_json::from_value(args.unwrap_or_default())
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;
    let count = request.count.unwrap_or(1);
    let seconds = request.timeout_seconds.unwrap_or(10);
    let key = request.record_name;
    if key.trim().is_empty() || key.contains(['*', '#']) {
        return Err(McpError::InvalidParams(
            "Expected one exact record key".into(),
        ));
    }
    if !(1..=100).contains(&count) || !(1..=30).contains(&seconds) {
        return Err(McpError::InvalidParams(
            "Expected 1–100 updates and 1–30 seconds".into(),
        ));
    }
    let endpoint = super::resolve_endpoint(request.endpoint)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    // Release the pooled connection lock before waiting for a writer.
    let subscribe = async {
        let client = pool.get_client(&endpoint).await?;
        let conn = client.lock().await;
        // The subscription retries a missing record until the deadline, which
        // turns a mistyped key into a silent timeout. A record that exists now
        // and vanishes later is still retried.
        if !conn
            .list_records()
            .await?
            .iter()
            .any(|r| r.record_key == key)
        {
            return Err(aimdb_client::ClientError::ServerError {
                code: "not_found".into(),
                message: format!("record `{key}` not found; list_records shows the keys"),
                details: None,
            });
        }
        conn.watch_record(&key, request.new_only)
    };
    let mut updates = Vec::new();
    let result = match timeout_at(deadline, subscribe).await {
        Ok(stream) => {
            await_updates(stream?, None, count, Some(deadline), |update| {
                updates.push(json!({
                    "value": update.value,
                    "ts": update.ts.as_nanos(),
                    "skipped": update.skipped,
                    "snapshot_end": update.snapshot_end,
                }));
                Ok(())
            })
            .await?
        }
        Err(_) => WatchOutcome {
            outcome: WatchStatus::Timeout,
            received: 0,
            wanted: count,
            skipped: 0,
        },
    };
    let mut response = serde_json::to_value(result)?;
    response["endpoint"] = json!(endpoint);
    response["record_name"] = json!(key);
    response["updates"] = Value::Array(updates);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rejects_invalid_requests_before_connecting() {
        let pool = ConnectionPool::new();
        for mut args in [
            json!({"record_name":""}),
            json!({"record_name":"temp.#"}),
            json!({"record_name":"*"}),
            json!({"record_name":"a","count":0}),
            json!({"record_name":"a","count":101}),
            json!({"record_name":"a","timeout_seconds":0}),
            json!({"record_name":"a","timeout_seconds":31}),
            json!({"record_name":"a","write":true}),
        ] {
            args["endpoint"] = json!("/tmp/invalid.sock");
            assert!(matches!(
                watch(&pool, Some(args)).await,
                Err(McpError::InvalidParams(_))
            ));
        }
        assert_eq!(pool.connection_count().await, 0);
    }
}
