//! The MCP serve loop: JSON-RPC 2.0 over stdio, one request per line.
//!
//! Shared by `aimdb mcp` and the standalone `aimdb-mcp` binary; both parse
//! [`McpArgs`] and call [`run`].

use crate::events::{report, McpEvent};

use crate::protocol::{
    InitializeParams, JsonRpcError, JsonRpcErrorResponse, JsonRpcRequest, JsonRpcResponse,
    PromptsGetParams, ResourceReadParams, ToolCallParams,
};
use crate::{McpServer, StdioTransport};
use serde_json::Value;
use std::sync::Arc;
use tokio::task::{AbortHandle, JoinSet};
use tracing::{debug, info};

/// The flags of `aimdb mcp` and `aimdb-mcp`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct McpArgs {
    /// Public mode: read-only discovery, reads and bounded watches on the configured hub.
    /// Intended for untrusted / internet-facing endpoints.
    #[arg(long)]
    pub public: bool,

    /// Also offer the tools that change a running instance: set_record,
    /// reset_stage_profiling and reset_buffer_metrics. Off by default so an
    /// agent connected for introspection cannot write to a live system.
    /// Ignored with --public.
    #[arg(long)]
    pub allow_writes: bool,

    /// Default endpoint for AimDB connections: a `scheme://` URL (`unix://PATH`,
    /// `serial://DEVICE?baud=N`, `tcp://HOST:PORT`) or a bare path (the
    /// `unix://` shorthand). Tools use this instead of
    /// requiring an explicit `endpoint` argument. Equivalent to setting the
    /// AIMDB_CONNECT environment variable.
    #[arg(long, value_name = "ENDPOINT")]
    pub connect: Option<String>,
}

/// Serve MCP on stdin/stdout until stdin closes. Logs go to stderr
/// (`RUST_LOG`, default `info`).
pub async fn run(args: McpArgs) {
    if let Some(ref endpoint) = args.connect {
        crate::tools::set_default_endpoint(endpoint.clone());
    }

    // stdout is for JSON-RPC. `try_init`: the host may have installed one.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .try_init();

    info!("🚀 Starting AimDB MCP Server");
    info!("📡 Protocol: MCP 2025-06-18 over JSON-RPC 2.0");
    info!("🔌 Transport: stdio (NDJSON)");
    if args.public {
        info!("🔒 Public mode: only read-only tools are available");
    } else if args.allow_writes {
        info!("✏️  Write tools enabled (--allow-writes)");
    }
    if let Some(ref endpoint) = args.connect {
        info!("📎 Default endpoint: {}", endpoint);
    }

    let server = McpServer::new()
        .with_public_mode(args.public)
        .with_allow_writes(args.allow_writes);
    let mut transport = StdioTransport::new();

    run_server(&Arc::new(server), &mut transport).await;
}

/// Private I/O seam for testing failures without redirecting process stdio.
trait RequestTransport {
    async fn read_line(&mut self) -> crate::error::McpResult<Option<String>>;
    async fn write_line(&mut self, line: &str) -> crate::error::McpResult<()>;
}
impl RequestTransport for StdioTransport {
    async fn read_line(&mut self) -> crate::error::McpResult<Option<String>> {
        StdioTransport::read_line(self).await
    }
    async fn write_line(&mut self, line: &str) -> crate::error::McpResult<()> {
        StdioTransport::write_line(self, line).await
    }
}
const MAX_CALLS: usize = 16;

#[derive(Default)]
struct Calls {
    tasks: JoinSet<Result<Value, JsonRpcError>>,
    // At most MAX_CALLS entries. Match completions by task ID so a cancelled
    // task can never deliver a stale result, even if its request ID is reused.
    active: Vec<(Value, AbortHandle)>,
}

async fn call_tool(server: Arc<McpServer>, params: Option<Value>) -> Result<Value, JsonRpcError> {
    let params =
        serde_json::from_value::<ToolCallParams>(params.unwrap_or_default()).map_err(|e| {
            report(McpEvent::ToolCallParamsInvalid { error: &e });
            JsonRpcError::new(-32602, format!("Invalid params: {e}"), None)
        })?;
    let result = server.handle_tools_call(params).await.map_err(|e| {
        report(McpEvent::ToolCallFailed { error: &e });
        JsonRpcError::new(e.error_code(), e.message(), None)
    })?;
    serde_json::to_value(result).map_err(|e| {
        report(McpEvent::ToolCallEncodeFailed { error: &e });
        JsonRpcError::new(-32603, format!("Failed to encode response: {e}"), None)
    })
}

async fn run_server(server: &Arc<McpServer>, transport: &mut impl RequestTransport) {
    report(McpEvent::Ready);
    let mut calls = Calls::default();
    loop {
        let line = tokio::select! {
            input = transport.read_line() => match input {
                Ok(Some(line)) => line,
                Ok(None) => {
                    report(McpEvent::EndOfInput);
                    break;
                }
                Err(e) => {
                    report(McpEvent::InputFailed { error: &e });
                    break;
                }
            },
            Some(done) = calls.tasks.join_next_with_id(), if !calls.tasks.is_empty() => {
                let (task, result) = match done {
                    Ok(pair) => pair,
                    Err(e) => (e.id(), Err(JsonRpcError::new(-32603, "Tool task failed".into(), None))),
                };
                let Some(index) = calls.active.iter().position(|(_, handle)| handle.id() == task) else {
                    continue; // cancelled, including when completion raced with abort
                };
                let (id, _) = calls.active.swap_remove(index);
                let response = match result {
                    Ok(value) => serde_json::to_string(&JsonRpcResponse::new(id, value)),
                    Err(error) => serde_json::to_string(&JsonRpcErrorResponse::new(id, error)),
                };
                match response {
                    Ok(line) => if write_response_line(transport, &line).await.is_err() {
                        break;
                    },
                    Err(e) => report(McpEvent::ResponseEncodeFailed { error: &e }),
                }
                continue;
            }
        };
        if let Err(e) = process_request(server, transport, line, &mut calls).await {
            report(McpEvent::RequestProcessingFailed { error: e.as_ref() });
            break;
        }
    }
    calls.tasks.shutdown().await;
    report(McpEvent::Stopped);
}

async fn write_response_line(
    transport: &mut impl RequestTransport,
    line: &str,
) -> crate::error::McpResult<()> {
    transport
        .write_line(line)
        .await
        .inspect_err(|error| report(McpEvent::ResponseWriteFailed { error }))
}

/// Ignore serialization failures for error replies, but propagate transport errors.
async fn write_error_response(
    transport: &mut impl RequestTransport,
    id: Value,
    code: i32,
    message: String,
) -> crate::error::McpResult<()> {
    let error_response = JsonRpcErrorResponse::new(id, JsonRpcError::new(code, message, None));
    if let Ok(response_line) = serde_json::to_string(&error_response) {
        return write_response_line(transport, &response_line).await;
    }
    Ok(())
}

/// Process a single JSON-RPC request
async fn process_request(
    server: &Arc<McpServer>,
    transport: &mut impl RequestTransport,
    line: String,
    calls: &mut Calls,
) -> Result<(), Box<dyn std::error::Error>> {
    debug!("📨 Received: {}", line);

    // Parse JSON-RPC request
    let request: JsonRpcRequest = match serde_json::from_str(&line) {
        Ok(req) => req,
        Err(e) => {
            report(McpEvent::RequestParseFailed { error: &e });
            write_error_response(transport, Value::Null, -32700, "Parse error".to_string()).await?;
            return Ok(());
        }
    };

    let request_id = request.id.clone().unwrap_or(Value::Null);
    let method = request.method.clone();

    debug!("🎯 Method: {}, ID: {:?}", method, request_id);

    // Notifications never receive replies, including unknown cancellation IDs.
    if request.id.is_none() {
        if method == "notifications/cancelled" {
            if let Some(id) = request.params.as_ref().and_then(|p| p.get("requestId")) {
                if let Some(index) = calls.active.iter().position(|(active, _)| active == id) {
                    calls.active.swap_remove(index).1.abort();
                }
            }
        }
        return Ok(());
    }

    // Dispatch to handlers
    let response_value = match method.as_str() {
        "initialize" => {
            report(McpEvent::InitializeStarted);
            match serde_json::from_value::<InitializeParams>(request.params.unwrap_or(Value::Null))
            {
                Ok(params) => match server.handle_initialize(params).await {
                    Ok(result) => match serde_json::to_value(result) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            report(McpEvent::InitializeResultEncodeFailed { error: &e });
                            write_error_response(
                                transport,
                                request_id.clone(),
                                -32603,
                                format!("Failed to encode response: {e}"),
                            )
                            .await?;
                            return Ok(());
                        }
                    },
                    Err(e) => {
                        report(McpEvent::InitializeFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            e.error_code(),
                            e.message(),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::InitializeParamsInvalid { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        -32602,
                        format!("Invalid params: {}", e),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        "tools/list" => {
            debug!("🔧 Handling tools/list request");
            match server.handle_tools_list().await {
                Ok(result) => match serde_json::to_value(result) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        report(McpEvent::ToolsListEncodeFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            -32603,
                            format!("Failed to encode response: {e}"),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::ToolsListFailed { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        e.error_code(),
                        e.message(),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        "tools/call" => {
            // Never wait for capacity here: stdin must remain available for cancellation.
            if calls.active.iter().any(|(id, _)| id == &request_id) {
                write_error_response(transport, request_id, -32600, "Duplicate request ID".into())
                    .await?;
            } else if calls.tasks.len() >= MAX_CALLS {
                write_error_response(
                    transport,
                    request_id,
                    -32000,
                    "Too many active tool calls".into(),
                )
                .await?;
            } else {
                let handle = calls.tasks.spawn(call_tool(server.clone(), request.params));
                calls.active.push((request_id, handle));
            }
            return Ok(());
        }
        "resources/list" => {
            debug!("📋 Handling resources/list request");
            match server.handle_resources_list().await {
                Ok(result) => match serde_json::to_value(result) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        report(McpEvent::ResourcesListEncodeFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            -32603,
                            format!("Failed to encode response: {e}"),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::ResourcesListFailed { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        e.error_code(),
                        e.message(),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        "resources/read" => {
            debug!("📖 Handling resources/read request");
            match serde_json::from_value::<ResourceReadParams>(
                request.params.unwrap_or(Value::Null),
            ) {
                Ok(params) => match server.handle_resources_read(params).await {
                    Ok(result) => match serde_json::to_value(result) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            report(McpEvent::ResourceReadEncodeFailed { error: &e });
                            write_error_response(
                                transport,
                                request_id.clone(),
                                -32603,
                                format!("Failed to encode response: {e}"),
                            )
                            .await?;
                            return Ok(());
                        }
                    },
                    Err(e) => {
                        report(McpEvent::ResourceReadFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            e.error_code(),
                            e.message(),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::ResourceReadParamsInvalid { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        -32602,
                        format!("Invalid params: {}", e),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        "resources/subscribe" => {
            debug!("🔔 resources/subscribe not supported (use drain_record tool instead)");
            write_error_response(
                transport,
                request_id.clone(),
                -32601,
                "Resource subscriptions are not supported. Use the drain_record tool for batch data access.".to_string(),
            )
            .await?;
            return Ok(());
        }
        "resources/unsubscribe" => {
            debug!("🔕 resources/unsubscribe not supported (use drain_record tool instead)");
            write_error_response(
                transport,
                request_id.clone(),
                -32601,
                "Resource subscriptions are not supported. Use the drain_record tool for batch data access.".to_string(),
            )
            .await?;
            return Ok(());
        }
        "prompts/list" => {
            debug!("📋 Handling prompts/list request");
            match server.handle_prompts_list().await {
                Ok(result) => match serde_json::to_value(result) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        report(McpEvent::PromptsListEncodeFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            -32603,
                            format!("Failed to encode response: {e}"),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::PromptsListFailed { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        e.error_code(),
                        e.message(),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        "prompts/get" => {
            debug!("📝 Handling prompts/get request");
            match serde_json::from_value::<PromptsGetParams>(request.params.unwrap_or(Value::Null))
            {
                Ok(params) => match server.handle_prompts_get(params).await {
                    Ok(result) => match serde_json::to_value(result) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            report(McpEvent::PromptGetEncodeFailed { error: &e });
                            write_error_response(
                                transport,
                                request_id.clone(),
                                -32603,
                                format!("Failed to encode response: {e}"),
                            )
                            .await?;
                            return Ok(());
                        }
                    },
                    Err(e) => {
                        report(McpEvent::PromptGetFailed { error: &e });
                        write_error_response(
                            transport,
                            request_id.clone(),
                            e.error_code(),
                            e.message(),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::PromptGetParamsInvalid { error: &e });
                    write_error_response(
                        transport,
                        request_id.clone(),
                        -32602,
                        format!("Invalid params: {}", e),
                    )
                    .await?;
                    return Ok(());
                }
            }
        }
        _ => {
            report(McpEvent::UnknownMethod { method: &method });
            write_error_response(
                transport,
                request_id.clone(),
                -32601,
                format!("Method not found: {}", method),
            )
            .await?;
            return Ok(());
        }
    };

    // Send response if we have a result
    if let Some(result) = response_value {
        let response = JsonRpcResponse::new(request_id.clone(), result);
        match serde_json::to_string(&response) {
            Ok(response_line) => {
                write_response_line(transport, &response_line).await?;
                if method == "initialize" {
                    report(McpEvent::Initialized);
                }
            }
            Err(e) => {
                report(McpEvent::ResponseEncodeFailed { error: &e });
                write_error_response(
                    transport,
                    request_id,
                    -32603,
                    format!("Failed to encode response: {e}"),
                )
                .await?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod event_tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };
    #[derive(Default)]
    struct FakeTransport {
        input: VecDeque<crate::error::McpResult<Option<String>>>,
        output: Vec<serde_json::Value>,
        fail_write: bool,
    }
    impl RequestTransport for FakeTransport {
        async fn read_line(&mut self) -> crate::error::McpResult<Option<String>> {
            self.input.pop_front().unwrap_or(Ok(None))
        }
        async fn write_line(&mut self, line: &str) -> crate::error::McpResult<()> {
            if self.fail_write {
                return Err(std::io::Error::other("broken writer").into());
            }
            self.output.push(serde_json::from_str(line).unwrap());
            Ok(())
        }
    }
    #[tokio::test]
    async fn capacity_does_not_block_cancellation() {
        let server = Arc::new(McpServer::new());
        let mut io = FakeTransport::default();
        let mut calls = Calls::default();
        for n in 0..MAX_CALLS {
            let handle = calls.tasks.spawn(std::future::pending());
            calls.active.push((Value::from(n), handle));
        }

        process_request(
            &server,
            &mut io,
            r#"{"jsonrpc":"2.0","id":"extra","method":"tools/call"}"#.into(),
            &mut calls,
        )
        .await
        .unwrap();
        assert_eq!(io.output[0]["error"]["code"], -32000);
        process_request(
            &server,
            &mut io,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":0}}"#
                .into(),
            &mut calls,
        )
        .await
        .unwrap();
        assert!(calls
            .tasks
            .join_next()
            .await
            .unwrap()
            .unwrap_err()
            .is_cancelled());
        assert_eq!(calls.active.len(), MAX_CALLS - 1);
        assert_eq!(io.output.len(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn quiet_watch_allows_reads_and_releases_subscription_on_cancel() {
        use aimdb_core::{buffer::BufferCfg, remote::AimxConfig, AimDbBuilder, Name};
        use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
        use aimdb_uds_connector::UdsServer;
        use serde_json::json;
        use tokio::{
            sync::mpsc,
            time::{timeout, Duration},
        };

        struct ChannelIo {
            input: mpsc::UnboundedReceiver<Value>,
            output: mpsc::UnboundedSender<Value>,
        }
        impl RequestTransport for ChannelIo {
            async fn read_line(&mut self) -> crate::error::McpResult<Option<String>> {
                Ok(self.input.recv().await.map(|v| v.to_string()))
            }
            async fn write_line(&mut self, line: &str) -> crate::error::McpResult<()> {
                self.output.send(serde_json::from_str(line)?).unwrap();
                Ok(())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("aimdb.sock");
        let endpoint = socket.to_str().unwrap();
        let config = AimxConfig::uds_default()
            .socket_path(endpoint)
            .max_subs_per_connection(1);
        let mut builder = AimDbBuilder::new()
            .runtime(Arc::new(TokioAdapter))
            .with_connector(UdsServer::from_config(config));
        let key = Name::<u64>::new("temperature");
        builder.configure(key, |reg| {
            reg.buffer(BufferCfg::SingleLatest).with_remote_access();
        });
        let (db, runner) = builder.build().await.unwrap();
        tokio::spawn(runner.run());
        db.producer(key).unwrap().produce(7);

        let (send, input) = mpsc::unbounded_channel();
        let (output, mut replies) = mpsc::unbounded_channel();
        let mut io = ChannelIo { input, output };
        let server = Arc::new(McpServer::new());
        let client = async move {
            send.send(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})).unwrap();
            assert!(replies.recv().await.unwrap()["result"].is_object());
            let call = |id: &str, name: &str, args: Value| {
                send.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
            };
            let args = json!({"endpoint":endpoint,"record_name":"temperature"});
            let mut quiet = args.clone();
            quiet["new_only"] = json!(true);
            quiet["timeout_seconds"] = json!(30);
            // The first refusal proves the other watch owns the only slot.
            call("a", "watch_record", quiet.clone());
            call("b", "watch_record", quiet);
            let refused = replies.recv().await.unwrap();
            assert!(refused["error"].is_object(), "{refused}");
            let active = if refused["id"] == "a" { "b" } else { "a" };
            call("read", "get_record", args.clone());
            let read = replies.recv().await.unwrap();
            assert_eq!(read["id"], "read");
            assert_eq!(read["result"]["is_error"], false, "{read}");

            send.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":active}})).unwrap();
            loop {
                call("next", "watch_record", args.clone());
                let response = replies.recv().await.unwrap();
                assert_eq!(response["id"], "next", "{response}");
                if response["result"]["is_error"] == false {
                    break;
                }
            }
        };
        timeout(Duration::from_secs(5), async {
            tokio::join!(run_server(&server, &mut io), client);
        })
        .await
        .unwrap();
    }

    fn collector() -> (
        crate::events::capture::Observer,
        Arc<Mutex<Vec<&'static str>>>,
    ) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observer = {
            let seen = seen.clone();
            Arc::new(move |event: &McpEvent<'_>| {
                seen.lock().unwrap().push(match event {
                    McpEvent::Ready => "ready",
                    McpEvent::EndOfInput => "eof",
                    McpEvent::Stopped => "stopped",
                    McpEvent::RequestParseFailed { .. } => "parse",
                    McpEvent::UnknownMethod { method } => {
                        assert_eq!(*method, "unknown");
                        "method"
                    }
                    McpEvent::InputFailed { .. } => "input",
                    McpEvent::ResponseWriteFailed { .. } => "write",
                    McpEvent::RequestProcessingFailed { .. } => "processing",
                    other => panic!("unexpected {other:?}"),
                });
            })
        };
        (observer, seen)
    }
    #[tokio::test]
    async fn malformed_and_unknown_requests_keep_their_json_rpc_responses() {
        let server = Arc::new(McpServer::new());
        let mut io = FakeTransport {
            input: VecDeque::from([
                Ok(Some("invalid".into())),
                Ok(Some(
                    r#"{"jsonrpc":"2.0","id":1,"method":"unknown"}"#.into(),
                )),
            ]),
            ..Default::default()
        };
        let (observer, seen) = collector();
        crate::events::capture::future(observer, run_server(&server, &mut io)).await;
        assert_eq!(
            *seen.lock().unwrap(),
            ["ready", "parse", "method", "eof", "stopped"]
        );
        assert_eq!(io.output.len(), 2);
        assert_eq!(io.output[0]["error"]["code"], -32700);
        assert_eq!(io.output[1]["error"]["code"], -32601);
    }
    #[tokio::test]
    async fn error_replies_keep_their_exact_code_message_and_id() {
        use serde_json::json;
        let unsupported = "Resource subscriptions are not supported. Use the drain_record tool for batch data access.";
        // A fresh server is not initialized, so the list/read/get handlers fail.
        let cases = [
            ("invalid", json!(null), -32700, "Parse error".to_string()),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
                json!(1),
                -32602,
                "Invalid params: invalid type: null, expected struct InitializeParams".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":"v","method":"initialize","params":{"protocolVersion":"1999-01-01","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
                json!("v"),
                -32003,
                "Unsupported protocol version: 1999-01-01".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
                json!(2),
                -32002,
                "Protocol not initialized - call initialize first".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
                json!(3),
                -32002,
                "Protocol not initialized - call initialize first".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":"r","method":"resources/read"}"#,
                json!("r"),
                -32602,
                "Invalid params: invalid type: null, expected struct ResourceReadParams"
                    .to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"aimdb://x"}}"#,
                json!(4),
                -32002,
                "Protocol not initialized - call initialize first".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":5,"method":"resources/subscribe"}"#,
                json!(5),
                -32601,
                unsupported.to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":6,"method":"resources/unsubscribe"}"#,
                json!(6),
                -32601,
                unsupported.to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":7,"method":"prompts/list"}"#,
                json!(7),
                -32002,
                "Protocol not initialized - call initialize first".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":"p","method":"prompts/get","params":{}}"#,
                json!("p"),
                -32602,
                "Invalid params: missing field `name`".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":8,"method":"prompts/get","params":{"name":"x"}}"#,
                json!(8),
                -32002,
                "Protocol not initialized - call initialize first".to_string(),
            ),
            (
                r#"{"jsonrpc":"2.0","id":9,"method":"no/such"}"#,
                json!(9),
                -32601,
                "Method not found: no/such".to_string(),
            ),
        ];
        let server = Arc::new(McpServer::new());
        for (request, id, code, message) in cases {
            let mut io = FakeTransport::default();
            process_request(&server, &mut io, request.into(), &mut Calls::default())
                .await
                .unwrap();
            assert_eq!(
                io.output,
                [json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})],
                "{request}"
            );
        }
    }
    #[tokio::test]
    async fn initialize_writes_only_the_response() {
        let initialize = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"},
            },
        });
        let initialized = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
        });
        let mut io = FakeTransport {
            input: VecDeque::from([
                Ok(Some(initialize.to_string())),
                Ok(Some(initialized.to_string())),
            ]),
            ..Default::default()
        };

        run_server(&Arc::new(McpServer::new()), &mut io).await;

        assert_eq!(io.output.len(), 1, "unexpected output: {:?}", io.output);
        assert_eq!(io.output[0]["id"], 1);
        assert_eq!(io.output[0]["jsonrpc"], "2.0");
        assert!(io.output[0]["result"].is_object());
    }

    #[tokio::test]
    async fn initialized_is_reported_only_after_a_successful_write() {
        fn init_observer() -> (
            crate::events::capture::Observer,
            Arc<Mutex<Vec<&'static str>>>,
        ) {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let seen2 = seen.clone();
            let observer: crate::events::capture::Observer =
                Arc::new(move |event: &McpEvent<'_>| {
                    seen2.lock().unwrap().push(match event {
                        McpEvent::InitializeStarted => "started",
                        McpEvent::Initialized => "initialized",
                        McpEvent::ResponseWriteFailed { .. } => "write",
                        other => panic!("unexpected {other:?}"),
                    });
                });
            (observer, seen)
        }
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#.to_string();
        let server = Arc::new(McpServer::new());

        let mut io = FakeTransport::default();
        let (observer, seen) = init_observer();
        crate::events::capture::future(
            observer,
            process_request(&server, &mut io, request.clone(), &mut Calls::default()),
        )
        .await
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), ["started", "initialized"]);
        assert_eq!(io.output.len(), 1);

        // When the write itself fails, the handshake never finished, so
        // Initialized must not be reported.
        let mut io = FakeTransport {
            fail_write: true,
            ..Default::default()
        };
        let (observer, seen) = init_observer();
        let _ = crate::events::capture::future(
            observer,
            process_request(&server, &mut io, request, &mut Calls::default()),
        )
        .await;
        assert_eq!(*seen.lock().unwrap(), ["started", "write"]);
    }

    #[tokio::test]
    async fn error_response_helper_writes_a_json_rpc_error() {
        let mut io = FakeTransport::default();
        write_error_response(
            &mut io,
            serde_json::json!(7),
            -32603,
            "Failed to encode response: boom".into(),
        )
        .await
        .unwrap();
        assert_eq!(io.output.len(), 1);
        assert_eq!(io.output[0]["id"], 7);
        assert_eq!(io.output[0]["error"]["code"], -32603);
        assert_eq!(
            io.output[0]["error"]["message"],
            "Failed to encode response: boom"
        );
    }

    #[tokio::test]
    async fn input_failure_stops_with_a_typed_event() {
        let mut io = FakeTransport {
            input: VecDeque::from([Err(std::io::Error::other("broken reader").into())]),
            ..Default::default()
        };
        let (observer, seen) = collector();
        crate::events::capture::future(observer, run_server(&Arc::new(McpServer::new()), &mut io))
            .await;
        assert_eq!(*seen.lock().unwrap(), ["ready", "input", "stopped"]);
        assert!(io.output.is_empty());
    }

    #[tokio::test]
    async fn error_reply_write_failure_from_encode_error() {
        let mut io = FakeTransport {
            fail_write: true,
            ..Default::default()
        };
        let (observer, seen) = collector();
        let result = crate::events::capture::future(
            observer,
            write_error_response(
                &mut io,
                Value::Null,
                -32603,
                "Failed to encode response".into(),
            ),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(*seen.lock().unwrap(), ["write"]);
    }

    #[tokio::test]
    async fn error_reply_write_failure_propagates_and_reports_once() {
        let mut io = FakeTransport {
            fail_write: true,
            ..Default::default()
        };
        let (observer, seen) = collector();
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"unknown"}"#;
        let result = crate::events::capture::future(
            observer,
            process_request(
                &Arc::new(McpServer::new()),
                &mut io,
                request.into(),
                &mut Calls::default(),
            ),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(*seen.lock().unwrap(), ["method", "write"]);
    }

    #[tokio::test]
    async fn refused_tool_call_write_failure_propagates() {
        // The refusal for a full call table is an error reply like any other.
        let mut io = FakeTransport {
            fail_write: true,
            ..Default::default()
        };
        let mut calls = Calls::default();
        for n in 0..MAX_CALLS {
            let handle = calls.tasks.spawn(std::future::pending());
            calls.active.push((Value::from(n), handle));
        }
        let (observer, seen) = collector();
        let request = r#"{"jsonrpc":"2.0","id":"extra","method":"tools/call"}"#;
        let result = crate::events::capture::future(
            observer,
            process_request(
                &Arc::new(McpServer::new()),
                &mut io,
                request.into(),
                &mut calls,
            ),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(*seen.lock().unwrap(), ["write"]);
    }

    #[tokio::test]
    async fn response_write_failure_preserves_the_error_exit() {
        // initialize produces a successful response through the final write path.
        let mut io = FakeTransport {
            input: VecDeque::from([Ok(Some(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.into(),
            ))]),
            fail_write: true,
            ..Default::default()
        };
        let server = Arc::new(McpServer::new());
        let (observer, seen) = collector();
        // tools/list before initialization uses its existing error-response path,
        // so initialize first without capturing its informational events.
        let mut init = FakeTransport::default();
        process_request(&server, &mut init, r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#.into(), &mut Calls::default()).await.unwrap();
        crate::events::capture::future(observer, run_server(&server, &mut io)).await;
        assert_eq!(
            *seen.lock().unwrap(),
            ["ready", "write", "processing", "stopped"]
        );
    }
}
