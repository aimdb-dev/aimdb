//! Record-related tools (list_records, get_record, set_record, drain_record,
//! query_record)

use crate::error::{McpError, McpResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::debug;

/// Parameters for list_records tool
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListRecordsParams {
    /// Endpoint of the AimDB instance: a `scheme://` URL or bare path (falls back to AIMDB_CONNECT env).
    endpoint: Option<String>,
}

/// Parameters for get_record tool
#[derive(Debug, Clone, Serialize, Deserialize)]
struct GetRecordParams {
    /// Endpoint of the AimDB instance: a `scheme://` URL or bare path (falls back to AIMDB_CONNECT env).
    endpoint: Option<String>,
    /// Name of the record to retrieve
    record_name: String,
}

/// Parameters for set_record tool
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SetRecordParams {
    /// Endpoint of the AimDB instance: a `scheme://` URL or bare path (falls back to AIMDB_CONNECT env).
    endpoint: Option<String>,
    /// Name of the record to update
    record_name: String,
    /// New value for the record (JSON)
    value: Value,
}

/// Parameters for drain_record tool
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DrainRecordParams {
    /// Endpoint of the AimDB instance: a `scheme://` URL or bare path (falls back to AIMDB_CONNECT env).
    endpoint: Option<String>,
    /// Name of the record to drain
    record_name: String,
    /// Maximum number of values to drain (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
}

/// Parameters for query_record tool
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryRecordParams {
    /// Endpoint of the AimDB instance: a `scheme://` URL or bare path (falls back to AIMDB_CONNECT env).
    endpoint: Option<String>,
    /// Record name or pattern (`temp.*`, `#`)
    record_name: String,
    /// Start of the range: a duration back from now (`24h`) or RFC 3339
    since: Option<String>,
    /// End of the range: a duration back from now (`15m`) or RFC 3339
    until: Option<String>,
    /// Newest rows to keep per matching record (default 50)
    limit: Option<usize>,
}

/// Record information (MCP format)
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecordInfo {
    /// Record key (use this for get_record/set_record)
    record_key: String,
    /// Record type name
    name: String,
    /// TypeId as hexadecimal string
    type_id: String,
    /// Buffer type: "spmc_ring", "single_latest", "mailbox", or "none"
    buffer_type: String,
    /// Buffer capacity (if applicable)
    #[serde(skip_serializing_if = "Option::is_none")]
    buffer_capacity: Option<usize>,
    /// Number of producers
    producer_count: usize,
    /// Number of consumers
    consumer_count: usize,
    /// Whether write operations are permitted
    writable: bool,
    /// Number of outbound connector links
    outbound_connector_count: usize,
    /// Declared data-contract schema name, when the record was configured
    /// with one. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    schema_type: Option<String>,
    /// Version of the schema named by `schema_type`. Absent when the record
    /// declares no schema.
    #[serde(skip_serializing_if = "Option::is_none")]
    schema_version: Option<u32>,
    /// Write stamp of the current value, in nanoseconds on the instance
    /// clock. Only state has one: a written `single_latest`, or a `mailbox`
    /// while a value is pending. Absent for `spmc_ring` streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_write_ns: Option<u64>,
    /// Per-link ingress counters (accepted, upgraded and each rejection
    /// reason), one entry per inbound link. Absent when the record has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inbound_routes: Vec<aimdb_client::InboundRouteMetrics>,
}

/// List all records from a specific AimDB instance
///
/// Connects to the instance and retrieves the list of all
/// registered records with their metadata.
///
/// # Parameters
/// - `endpoint` (optional): endpoint URL (`unix://PATH`, `serial://DEVICE?baud=N`, `tcp://HOST:PORT`) or bare path; falls back to `--connect` / `AIMDB_CONNECT`
///
/// # Returns
/// - Array of records with metadata
pub async fn list_records(args: Option<Value>) -> McpResult<Value> {
    debug!("📋 list_records called with args: {:?}", args.as_ref());

    // Parse parameters
    let params: ListRecordsParams = serde_json::from_value(args.unwrap_or(Value::Null))
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;

    let endpoint = super::resolve_endpoint(params.endpoint)?;
    debug!("🔌 Connecting to {}", endpoint);

    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;

    // List records
    let records = client.list_records().await.map_err(McpError::Client)?;

    debug!("✅ Found {} record(s)", records.len());

    // Convert to MCP format
    let record_infos: Vec<RecordInfo> = records
        .into_iter()
        .map(|r| RecordInfo {
            record_key: r.record_key,
            name: r.name,
            type_id: r.type_id,
            buffer_type: r.buffer_type,
            buffer_capacity: r.buffer_capacity,
            producer_count: r.producer_count,
            consumer_count: r.consumer_count,
            writable: r.writable,
            outbound_connector_count: r.outbound_connector_count,
            schema_type: r.schema_type,
            schema_version: r.schema_version,
            latest_write_ns: r.latest_write_ns,
            inbound_routes: r.inbound_routes,
        })
        .collect();

    // Serialize to JSON value
    serde_json::to_value(record_infos)
        .map_err(|e| McpError::Internal(format!("JSON serialization failed: {}", e)))
}

/// Get the current value of a specific record
///
/// Connects to the instance and retrieves the current value
/// of the named record.
///
/// # Parameters
/// - `endpoint` (optional): endpoint URL (`unix://PATH`, `serial://DEVICE?baud=N`, `tcp://HOST:PORT`) or bare path; falls back to `--connect` / `AIMDB_CONNECT`
/// - `record_name` (required): Name of the record to retrieve
///
/// # Returns
/// - Current record value as JSON
pub async fn get_record(args: Option<Value>) -> McpResult<Value> {
    debug!("🔍 get_record called with args: {:?}", args.as_ref());

    // Parse parameters
    let params: GetRecordParams = serde_json::from_value(args.unwrap_or(Value::Null))
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;

    let endpoint = super::resolve_endpoint(params.endpoint)?;
    debug!(
        "🔌 Connecting to {} to get record '{}'",
        endpoint, params.record_name
    );

    // The persistent client `drain_record` uses: on serial a second connection
    // fails (the tty is open) or says `hello` again, which resets the board's
    // session and its drain cursors. Sharing is safe because `record.get` never
    // touches the drain cursor (the server keeps them apart).
    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;

    // One `record.get`, no retry. An unknown name or a record without remote access
    // returns `not_found`. Empty records return `no_value` and rings return `unsupported`.
    // Each error preserves the session. `get_client` replaces a stopped engine on the next call.
    let sample = client
        .get_record(&params.record_name)
        .await
        .map_err(McpError::Client)?;
    debug!("✅ Retrieved record '{}'", params.record_name);
    Ok(stamped_json(&sample))
}

/// Set the value of a writable record
///
/// Connects to the instance and updates the value of a writable record.
///
/// # Parameters
/// - `endpoint` (optional): endpoint URL (`unix://PATH`, `serial://DEVICE?baud=N`, `tcp://HOST:PORT`) or bare path; falls back to `--connect` / `AIMDB_CONNECT`
/// - `record_name` (required): Name of the record to update
/// - `value` (required): New value for the record (JSON)
///
/// # Returns
/// - Success confirmation
pub async fn set_record(args: Option<Value>) -> McpResult<Value> {
    debug!("✏️  set_record called with args: {:?}", args.as_ref());

    // Parse parameters
    let params: SetRecordParams = serde_json::from_value(args.unwrap_or(Value::Null))
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;

    let endpoint = super::resolve_endpoint(params.endpoint)?;
    debug!(
        "🔌 Connecting to {} to set record '{}'",
        endpoint, params.record_name
    );

    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;

    // Set record value
    let result = client
        .set_record(&params.record_name, params.value)
        .await
        .map_err(McpError::Client)?;

    debug!("✅ Updated record '{}'", params.record_name);

    Ok(result)
}

/// Drain all pending values from a record since the last drain call.
///
/// Returns values in chronological order. This is a destructive read —
/// drained values won't be returned again. Use this for batch analysis
/// of accumulated data.
///
/// # Parameters
/// - `endpoint` (optional): endpoint URL (`unix://PATH`, `serial://DEVICE?baud=N`, `tcp://HOST:PORT`) or bare path; falls back to `--connect` / `AIMDB_CONNECT`
/// - `record_name` (required): Name of the record to drain
/// - `limit` (optional): Maximum number of values to drain
///
/// # Returns
/// - Record name, values array, and count
pub async fn drain_record(args: Option<Value>) -> McpResult<Value> {
    debug!("🔄 drain_record called with args: {:?}", args.as_ref());

    // Parse parameters
    let params: DrainRecordParams = serde_json::from_value(args.unwrap_or(Value::Null))
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;

    let endpoint = super::resolve_endpoint(params.endpoint)?;
    debug!(
        "🔌 Connecting to {} to drain record '{}'",
        endpoint, params.record_name
    );

    // The server-side drain cursor lives in the persistent client's session,
    // so values accumulate between calls.
    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;

    // An error reply keeps the session (and its cursors); a stopped engine is
    // replaced by `get_client` on the next call.
    let response = match params.limit {
        Some(limit) => client
            .drain_record_with_limit(&params.record_name, limit)
            .await
            .map_err(McpError::Client)?,
        None => client
            .drain_record(&params.record_name)
            .await
            .map_err(McpError::Client)?,
    };

    debug!(
        "✅ Drained {} values from record '{}'",
        response.count, params.record_name
    );

    Ok(json!({
        "record_name": response.record_name,
        "values": response.values.iter().map(stamped_json).collect::<Vec<_>>(),
        "count": response.count,
    }))
}

/// Stored history of a record or pattern (`record.query`).
///
/// Needs `with_persistence()` on the instance; without it the tool answers
/// with [`aimdb_client::history::NOT_ENABLED`].
///
/// # Parameters
/// - `endpoint` (optional): endpoint URL or bare path; falls back to `--connect` / `AIMDB_CONNECT`
/// - `record_name` (required): record name or pattern
/// - `since` / `until` (optional): `24h`-style duration back from now, or RFC 3339
/// - `limit` (optional): newest rows per matching record, default 50
///
/// # Returns
/// - `{record_name, rows: [{topic, time, ts_ms, value}], count}`, oldest first
pub async fn query_record(args: Option<Value>) -> McpResult<Value> {
    debug!("🕰️  query_record called with args: {:?}", args.as_ref());

    let params: QueryRecordParams = serde_json::from_value(args.unwrap_or(Value::Null))
        .map_err(|e| McpError::InvalidParams(format!("Invalid parameters: {}", e)))?;
    let query = history_query(&params, aimdb_client::history::now_ms())?;

    let endpoint = super::resolve_endpoint(params.endpoint)?;
    debug!(
        "🔌 Connecting to {} to query history of '{}'",
        endpoint, params.record_name
    );

    // `record.query` touches no drain cursor, so the shared session is safe.
    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;
    let rows = client.history(&query).await.map_err(McpError::Client)?;

    debug!(
        "✅ {} history row(s) for '{}'",
        rows.len(),
        params.record_name
    );
    Ok(history_json(&params.record_name, &rows))
}

/// The client query for the tool's arguments; relative times count back from
/// `now_ms`.
fn history_query(params: &QueryRecordParams, now_ms: u64) -> McpResult<aimdb_client::HistoryQuery> {
    if params.limit == Some(0) {
        return Err(McpError::InvalidParams("limit must be at least 1".into()));
    }
    aimdb_client::HistoryQuery::from_args(
        params.record_name.as_str(),
        params.since.as_deref(),
        params.until.as_deref(),
        params.limit,
        now_ms,
    )
    .map_err(McpError::InvalidParams)
}

/// The tool's reply: each row with its storage time as RFC 3339 (UTC) and as
/// Unix milliseconds.
fn history_json(record_name: &str, rows: &[aimdb_client::QueryRecord]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "topic": row.topic,
                "time": rfc3339_utc(row.ts),
                "ts_ms": row.ts,
                "value": row.payload,
            })
        })
        .collect();
    json!({ "record_name": record_name, "count": rows.len(), "rows": rows })
}

/// Unix milliseconds as RFC 3339 in UTC, to the millisecond.
fn rfc3339_utc(ts_ms: u64) -> String {
    i64::try_from(ts_ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| ts_ms.to_string())
}

/// A value with its write stamp, as AimX 4.0 carries it: `{"value", "ts"}`,
/// `ts` in nanoseconds since the server instance started.
fn stamped_json(sample: &aimdb_client::Stamped<Value>) -> Value {
    json!({ "value": sample.value, "ts": sample.stamp().as_nanos() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `get_record` and every `drain_record` value: `{"value", "ts"}` with `ts`
    /// in integer nanoseconds (AimX 4.0).
    #[test]
    fn values_carry_their_write_stamp() {
        let sample = aimdb_client::Stamped::new(
            json!({"c": 21.5}),
            aimdb_client::WriteMetadata::from_wire_stamp(aimdb_client::Stamp::from_nanos(81)),
        );
        assert_eq!(
            stamped_json(&sample),
            json!({"value": {"c": 21.5}, "ts": 81})
        );
    }

    const NOW: u64 = 1_797_058_800_000; // 2026-12-12T07:00:00Z

    fn query_params(args: Value) -> QueryRecordParams {
        serde_json::from_value(args).unwrap()
    }

    /// Without `since` / `until` / `limit`: no range, the default limit.
    #[test]
    fn query_record_sends_the_default_limit() {
        let q = history_query(&query_params(json!({"record_name": "temp.*"})), NOW).unwrap();
        assert_eq!(
            q.params(),
            json!({"name": "temp.*", "limit": aimdb_client::history::DEFAULT_LIMIT})
        );
    }

    /// `since` / `until` take the CLI's forms; `limit` passes through.
    #[test]
    fn query_record_maps_time_and_limit() {
        let args = json!({
            "record_name": "temp.berlin",
            "since": "24h",
            "until": "2026-12-12T06:00:00Z",
            "limit": 200
        });
        let q = history_query(&query_params(args), NOW).unwrap();
        assert_eq!(
            q.params(),
            json!({
                "name": "temp.berlin",
                "limit": 200,
                "start": NOW - 86_400_000,
                "end": NOW - 3_600_000
            })
        );
    }

    #[test]
    fn query_record_refuses_bad_arguments() {
        for args in [
            json!({"record_name": "r", "since": "yesterday"}),
            json!({"record_name": "r", "since": "1h", "until": "2h"}),
            json!({"record_name": "r", "limit": 0}),
        ] {
            let err = history_query(&query_params(args.clone()), NOW).unwrap_err();
            assert!(matches!(err, McpError::InvalidParams(_)), "{args}: {err:?}");
        }
        // A missing record name or an unknown argument fails at parse time.
        for args in [json!({}), json!({"record_name": "r", "from": "1h"})] {
            assert!(serde_json::from_value::<QueryRecordParams>(args).is_err());
        }
    }

    /// Rows carry the storage time readable and as Unix milliseconds.
    #[test]
    fn query_record_reply_shape() {
        let rows = vec![aimdb_client::QueryRecord {
            topic: "temp.berlin".into(),
            payload: json!({"c": 21.5}),
            ts: NOW + 250,
        }];
        assert_eq!(
            history_json("temp.*", &rows),
            json!({
                "record_name": "temp.*",
                "count": 1,
                "rows": [{
                    "topic": "temp.berlin",
                    "time": "2026-12-12T07:00:00.250Z",
                    "ts_ms": NOW + 250,
                    "value": {"c": 21.5}
                }]
            })
        );
    }

    fn record_info(schema_type: Option<&str>, schema_version: Option<u32>) -> RecordInfo {
        RecordInfo {
            record_key: "temp.berlin".into(),
            name: "Temperature".into(),
            type_id: "0x1".into(),
            buffer_type: "single_latest".into(),
            buffer_capacity: None,
            producer_count: 1,
            consumer_count: 0,
            writable: false,
            outbound_connector_count: 0,
            schema_type: schema_type.map(str::to_string),
            schema_version,
            latest_write_ns: None,
            inbound_routes: Vec::new(),
        }
    }

    /// `list_records` carries the declared contract when there is one.
    #[test]
    fn record_info_includes_declared_schema() {
        let v = serde_json::to_value(record_info(Some("temperature"), Some(2))).unwrap();
        assert_eq!(v["schema_type"], json!("temperature"));
        assert_eq!(v["schema_version"], json!(2));
    }

    /// Records without a declared schema omit both fields.
    #[test]
    fn record_info_omits_absent_schema() {
        let v = serde_json::to_value(record_info(None, None)).unwrap();
        let obj = v.as_object().unwrap();
        assert!(!obj.contains_key("schema_type"));
        assert!(!obj.contains_key("schema_version"));
    }

    /// `list_records` passes each inbound link's admission counters through,
    /// so an agent can see why values were rejected (#494).
    #[test]
    fn record_info_includes_inbound_routes() {
        let mut info = record_info(None, None);
        info.latest_write_ns = Some(2_000);
        info.inbound_routes = vec![aimdb_client::InboundRouteMetrics {
            link: "mqtt://sensors/temp".into(),
            stats: aimdb_client::InboundRouteStats {
                accepted: 3,
                too_new: 1,
                last_admission: Some(aimdb_client::LastAdmission {
                    source_version: Some(1),
                    outcome: "upgraded".into(),
                    reason: None,
                    at_ns: 2_000,
                }),
                last_rejection: Some(aimdb_client::LastRejection {
                    reason: "too_new".into(),
                    at_ns: 1_500,
                    received_name_id: Some(7),
                    received_version: Some(3),
                    accepted_min: Some(1),
                    accepted_max: Some(2),
                    detail: "received temperature@3, accepts temperature@1..=2".into(),
                }),
                ..Default::default()
            },
        }];
        let v = serde_json::to_value(info).unwrap();
        assert_eq!(v["latest_write_ns"], json!(2_000));
        let route = &v["inbound_routes"][0];
        assert_eq!(route["link"], json!("mqtt://sensors/temp"));
        assert_eq!(route["stats"]["accepted"], json!(3));
        assert_eq!(route["stats"]["too_new"], json!(1));
        assert_eq!(
            route["stats"]["last_admission"],
            json!({
                "source_version": 1, "outcome": "upgraded", "at_ns": 2000
            })
        );
        let mut legacy = route.clone();
        legacy["stats"]
            .as_object_mut()
            .unwrap()
            .remove("last_admission");
        let decoded: aimdb_client::InboundRouteMetrics = serde_json::from_value(legacy).unwrap();
        assert!(decoded.stats.last_admission.is_none());
        assert_eq!(decoded.stats.accepted, 3);
        let last = &route["stats"]["last_rejection"];
        assert_eq!(last["reason"], json!("too_new"));
        assert_eq!(last["received_version"], json!(3));
        assert_eq!(last["accepted_max"], json!(2));
    }

    /// A record without inbound links omits the field, as the metadata does.
    #[test]
    fn record_info_omits_empty_inbound_routes() {
        let v = serde_json::to_value(record_info(None, None)).unwrap();
        assert!(!v.as_object().unwrap().contains_key("inbound_routes"));
    }

    /// `McpError::InvalidParams` adds the "Invalid parameters: " prefix itself, so a tool
    /// must not add it again (#619).
    #[tokio::test]
    async fn invalid_params_name_the_prefix_once() {
        let not_an_object = || Some(json!("not an object"));
        let errors = [
            list_records(not_an_object()).await.unwrap_err(),
            get_record(not_an_object()).await.unwrap_err(),
            set_record(not_an_object()).await.unwrap_err(),
            drain_record(not_an_object()).await.unwrap_err(),
            crate::tools::graph::graph_nodes(not_an_object())
                .await
                .unwrap_err(),
            crate::tools::graph::graph_edges(not_an_object())
                .await
                .unwrap_err(),
            crate::tools::graph::graph_topo_order(not_an_object())
                .await
                .unwrap_err(),
        ];
        for err in errors {
            let message = err.message();
            assert!(
                message.starts_with("Invalid parameters: invalid type"),
                "{message}"
            );
            assert_eq!(
                message.matches("Invalid parameters").count(),
                1,
                "{message}"
            );
        }
    }

    #[tokio::test]
    async fn test_list_records_missing_endpoint() {
        // Should fail without endpoint parameter
        let result = list_records(None).await;
        assert!(result.is_err());

        let err = result.unwrap_err();
        assert!(err.message().contains("Invalid parameters"));
    }

    #[tokio::test]
    async fn test_list_records_invalid_socket() {
        crate::tools::init_connection_pool(crate::connection::ConnectionPool::new());
        // Should fail with non-existent socket
        let params = json!({
            "endpoint": "/tmp/nonexistent.sock"
        });

        let result = list_records(Some(params)).await;
        assert!(result.is_err());

        let err = result.unwrap_err();
        assert!(
            err.message().contains("Connection failed") || err.message().contains("No such file")
        );
    }

    #[tokio::test]
    async fn test_get_record_missing_params() {
        // Should fail without required parameters
        let result = get_record(None).await;
        assert!(result.is_err());

        let err = result.unwrap_err();
        assert!(err.message().contains("Invalid parameters"));
    }

    #[tokio::test]
    async fn test_get_record_invalid_socket() {
        // Should fail with non-existent socket
        let params = json!({
            "endpoint": "/tmp/nonexistent.sock",
            "record_name": "TestRecord"
        });

        let result = get_record(Some(params)).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_set_record_missing_params() {
        // Should fail without required parameters
        let result = set_record(None).await;
        assert!(result.is_err());

        let err = result.unwrap_err();
        assert!(err.message().contains("Invalid parameters"));
    }

    #[tokio::test]
    async fn test_set_record_invalid_socket() {
        crate::tools::init_connection_pool(crate::connection::ConnectionPool::new());
        // Should fail with non-existent socket
        let params = json!({
            "endpoint": "/tmp/nonexistent.sock",
            "record_name": "TestRecord",
            "value": {"test": "value"}
        });

        let result = set_record(Some(params)).await;
        assert!(result.is_err());
    }
}
