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
use tracing::{debug, info};

/// The flags of `aimdb mcp` and `aimdb-mcp`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct McpArgs {
    /// Public mode: expose only read-only tools (discover_instances, list_records, get_record).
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

    run_server(&server, &mut transport).await;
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
async fn run_server(server: &McpServer, transport: &mut impl RequestTransport) {
    report(McpEvent::Ready);

    // Main event loop
    loop {
        let line = match transport.read_line().await {
            Ok(Some(line)) => line,
            Ok(None) => {
                report(McpEvent::EndOfInput);
                break;
            }
            Err(e) => {
                report(McpEvent::InputFailed { error: &e });
                break;
            }
        };

        // Process the request
        if let Err(e) = process_request(server, transport, line).await {
            report(McpEvent::RequestProcessingFailed { error: e.as_ref() });
            break;
        }
    }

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
    server: &McpServer,
    transport: &mut impl RequestTransport,
    line: String,
) -> Result<(), Box<dyn std::error::Error>> {
    debug!("📨 Received: {}", line);

    // Parse JSON-RPC request
    let request: JsonRpcRequest = match serde_json::from_str(&line) {
        Ok(req) => req,
        Err(e) => {
            report(McpEvent::RequestParseFailed { error: &e });
            let error_response = JsonRpcErrorResponse::new(
                Value::Null,
                JsonRpcError::new(-32700, "Parse error".to_string(), None),
            );
            if let Ok(response_line) = serde_json::to_string(&error_response) {
                write_response_line(transport, &response_line).await?;
            }
            return Ok(());
        }
    };

    let request_id = request.id.clone().unwrap_or(Value::Null);
    let method = request.method.clone();

    debug!("🎯 Method: {}, ID: {:?}", method, request_id);

    // A JSON-RPC notification has no `id` and MUST NOT receive a response — e.g.
    // the client's `notifications/initialized` after the handshake. Acknowledge by
    // ignoring it; replying (even with an error) violates the spec and trips strict
    // clients. The server is already Ready post-`initialize`, so none of the
    // notifications we currently receive need server-side handling.
    if request.id.is_none() {
        debug!("Ignoring notification: {}", method);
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
                        let error_response = JsonRpcErrorResponse::new(
                            request_id.clone(),
                            JsonRpcError::new(e.error_code(), e.message(), None),
                        );
                        if let Ok(response_line) = serde_json::to_string(&error_response) {
                            write_response_line(transport, &response_line).await?;
                        }
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::InitializeParamsInvalid { error: &e });
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(-32602, format!("Invalid params: {}", e), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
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
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(e.error_code(), e.message(), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
                    return Ok(());
                }
            }
        }
        "tools/call" => {
            debug!("🛠️  Handling tools/call request");
            match serde_json::from_value::<ToolCallParams>(request.params.unwrap_or(Value::Null)) {
                Ok(params) => match server.handle_tools_call(params).await {
                    Ok(result) => match serde_json::to_value(result) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            report(McpEvent::ToolCallEncodeFailed { error: &e });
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
                        report(McpEvent::ToolCallFailed { error: &e });
                        let error_response = JsonRpcErrorResponse::new(
                            request_id.clone(),
                            JsonRpcError::new(e.error_code(), e.message(), None),
                        );
                        if let Ok(response_line) = serde_json::to_string(&error_response) {
                            write_response_line(transport, &response_line).await?;
                        }
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::ToolCallParamsInvalid { error: &e });
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(-32602, format!("Invalid params: {}", e), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
                    return Ok(());
                }
            }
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
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(e.error_code(), e.message(), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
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
                        let error_response = JsonRpcErrorResponse::new(
                            request_id.clone(),
                            JsonRpcError::new(e.error_code(), e.message(), None),
                        );
                        if let Ok(response_line) = serde_json::to_string(&error_response) {
                            write_response_line(transport, &response_line).await?;
                        }
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::ResourceReadParamsInvalid { error: &e });
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(-32602, format!("Invalid params: {}", e), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
                    return Ok(());
                }
            }
        }
        "resources/subscribe" => {
            debug!("🔔 resources/subscribe not supported (use drain_record tool instead)");
            let error_response = JsonRpcErrorResponse::new(
                request_id.clone(),
                JsonRpcError::new(
                    -32601,
                    "Resource subscriptions are not supported. Use the drain_record tool for batch data access.".to_string(),
                    None,
                ),
            );
            if let Ok(response_line) = serde_json::to_string(&error_response) {
                write_response_line(transport, &response_line).await?;
            }
            return Ok(());
        }
        "resources/unsubscribe" => {
            debug!("🔕 resources/unsubscribe not supported (use drain_record tool instead)");
            let error_response = JsonRpcErrorResponse::new(
                request_id.clone(),
                JsonRpcError::new(
                    -32601,
                    "Resource subscriptions are not supported. Use the drain_record tool for batch data access.".to_string(),
                    None,
                ),
            );
            if let Ok(response_line) = serde_json::to_string(&error_response) {
                write_response_line(transport, &response_line).await?;
            }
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
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(e.error_code(), e.message(), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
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
                        let error_response = JsonRpcErrorResponse::new(
                            request_id.clone(),
                            JsonRpcError::new(e.error_code(), e.message(), None),
                        );
                        if let Ok(response_line) = serde_json::to_string(&error_response) {
                            write_response_line(transport, &response_line).await?;
                        }
                        return Ok(());
                    }
                },
                Err(e) => {
                    report(McpEvent::PromptGetParamsInvalid { error: &e });
                    let error_response = JsonRpcErrorResponse::new(
                        request_id.clone(),
                        JsonRpcError::new(-32602, format!("Invalid params: {}", e), None),
                    );
                    if let Ok(response_line) = serde_json::to_string(&error_response) {
                        write_response_line(transport, &response_line).await?;
                    }
                    return Ok(());
                }
            }
        }
        _ => {
            report(McpEvent::UnknownMethod { method: &method });
            let error_response = JsonRpcErrorResponse::new(
                request_id.clone(),
                JsonRpcError::new(-32601, format!("Method not found: {}", method), None),
            );
            if let Ok(response_line) = serde_json::to_string(&error_response) {
                write_response_line(transport, &response_line).await?;
            }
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
        let server = McpServer::new();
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

        run_server(&McpServer::new(), &mut io).await;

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
        let server = McpServer::new();

        let mut io = FakeTransport::default();
        let (observer, seen) = init_observer();
        crate::events::capture::future(
            observer,
            process_request(&server, &mut io, request.clone()),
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
        let _ =
            crate::events::capture::future(observer, process_request(&server, &mut io, request))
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
        crate::events::capture::future(observer, run_server(&McpServer::new(), &mut io)).await;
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
            process_request(&McpServer::new(), &mut io, request.into()),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(*seen.lock().unwrap(), ["method", "write"]);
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
        let server = McpServer::new();
        let (observer, seen) = collector();
        // tools/list before initialization uses its existing error-response path,
        // so initialize first without capturing its informational events.
        let mut init = FakeTransport::default();
        process_request(&server, &mut init, r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#.into()).await.unwrap();
        crate::events::capture::future(observer, run_server(&server, &mut io)).await;
        assert_eq!(
            *seen.lock().unwrap(),
            ["ready", "write", "processing", "stopped"]
        );
    }
}
