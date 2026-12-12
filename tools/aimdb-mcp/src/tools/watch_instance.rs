//! Bounded instance observation, with one baseline per MCP session.
use crate::{
    connection::ConnectionPool,
    error::{McpError, McpResult},
};
use aimdb_client::watch_instance::InstanceWatch;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{
    sync::Mutex,
    time::{timeout, Duration},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    endpoints: Vec<String>,
    #[serde(default)]
    source_versions: bool,
    timeout_seconds: Option<u64>,
}

pub async fn watch(
    state: &Mutex<Option<InstanceWatch>>,
    pool: &ConnectionPool,
    args: Option<Value>,
) -> McpResult<Value> {
    let request: Request = serde_json::from_value(args.unwrap_or_default())
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;
    let seconds = request.timeout_seconds.unwrap_or(10);
    if !(2..=30).contains(&seconds) {
        return Err(McpError::InvalidParams("Expected 2–30 seconds".into()));
    }
    if !(1..=aimdb_client::watch_instance::MAX_ENDPOINTS).contains(&request.endpoints.len()) {
        return Err(McpError::InvalidParams(format!(
            "Expected 1–{} endpoints",
            aimdb_client::watch_instance::MAX_ENDPOINTS
        )));
    }
    let candidate = InstanceWatch::new(&request.endpoints)
        .map_err(|e| McpError::InvalidParams(e.to_string()))?
        .with_source_versions(request.source_versions);
    let mut slot = state
        .try_lock()
        .map_err(|_| McpError::InvalidParams("Watch already active".into()))?;
    if slot
        .as_ref()
        .is_some_and(|watch| !watch.same_targets(&candidate))
    {
        *slot = None;
    }
    let watch = slot.get_or_insert(candidate);
    let baseline = !watch.initialized();
    let (status, events) = match timeout(
        Duration::from_secs(seconds),
        watch.wait(|ep| pool.watch_records(ep)),
    )
    .await
    {
        Err(_) => ("timeout", vec![]),
        Ok(events) => (if baseline { "baseline" } else { "changed" }, events),
    };
    Ok(json!({"status":status,"events":events,"instances":watch.instances()}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn overlapping_watch_is_refused() {
        let state = Mutex::new(None);
        let _active = state.lock().await;
        let args = json!({"endpoints":["/tmp/a"]});
        let error = watch(&state, &ConnectionPool::new(), Some(args))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Watch already active"));
    }

    #[tokio::test]
    async fn rejects_invalid_requests_before_connecting() {
        for args in [
            json!({"endpoints":[]}),
            json!({"endpoints":["/tmp/a","/tmp/a"]}),
            json!({"endpoints":["/tmp/a"],"timeout_seconds":31}),
            json!({"endpoints":["/tmp/a"],"write":true}),
        ] {
            let state = Mutex::new(None);
            assert!(watch(&state, &ConnectionPool::new(), Some(args))
                .await
                .is_err());
            assert!(state.lock().await.is_none());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn changing_the_set_resets_the_session_but_reordering_does_not() {
        let pool = ConnectionPool::new();
        let state = Mutex::new(None);
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.sock");
        let b = dir.path().join("b.sock");
        let first = watch(&state, &pool, Some(json!({"endpoints":[a,b]})))
            .await
            .unwrap();
        assert_eq!(first["status"], "baseline");
        assert_eq!(first["events"], json!([]));
        let next = watch(&state, &pool, Some(json!({"endpoints":[b,a]})))
            .await
            .unwrap();
        assert_eq!(next["status"], "changed");
        assert_eq!(next["events"].as_array().unwrap().len(), 2);
        let reset = watch(&state, &pool, Some(json!({"endpoints":[a]})))
            .await
            .unwrap();
        assert_eq!(reset["status"], "baseline");
        assert_eq!(reset["instances"].as_array().unwrap().len(), 1);
    }
}
