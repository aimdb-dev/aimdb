//! MCP server implementation
//!
//! Handles MCP protocol lifecycle, tool dispatch, and resource management.

use crate::connection::ConnectionPool;
use crate::error::{McpError, McpResult};
use crate::protocol::{
    InitializeParams, InitializeResult, PromptsCapability, PromptsGetParams, PromptsGetResult,
    PromptsListResult, ResourceReadParams, ResourceReadResult, ResourcesCapability,
    ResourcesListResult, ServerCapabilities, ServerInfo, Tool, ToolCallParams, ToolCallResult,
    ToolContent, ToolsCapability, ToolsListResult, MCP_PROTOCOL_VERSION,
    SUPPORTED_PROTOCOL_VERSIONS,
};
use crate::{prompts, resources, tools};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::debug;

/// Tools exposed in public mode (read-only, safe for untrusted clients).
const PUBLIC_TOOLS: &[&str] = &[
    "watch_record",
    "watch_instance",
    "discover_instances",
    "list_records",
    "get_record",
];

/// Tools that change a running instance. Advertised and callable only with
/// `--allow-writes`, so an agent connected for introspection cannot write to
/// a live system on its own initiative.
const WRITE_TOOLS: &[&str] = &[
    "set_record",
    "reset_stage_profiling",
    "reset_buffer_metrics",
];

/// MCP server state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerState {
    /// Server created but not initialized
    Uninitialized,
    /// Server initialized and ready to handle requests
    Ready,
    /// Server closed
    Closed,
}

/// MCP server
pub struct McpServer {
    instance_watch: Mutex<Option<aimdb_client::watch_instance::InstanceWatch>>,
    state: Arc<Mutex<ServerState>>,
    connection_pool: ConnectionPool,
    /// When true, only PUBLIC_TOOLS are advertised and callable.
    public_mode: bool,
    /// When true, WRITE_TOOLS are advertised and callable (ignored in public mode).
    allow_writes: bool,
}

impl McpServer {
    /// Create a new MCP server
    pub fn new() -> Self {
        Self {
            instance_watch: Mutex::default(),
            state: Arc::new(Mutex::new(ServerState::Uninitialized)),
            connection_pool: ConnectionPool::new(),
            public_mode: false,
            allow_writes: false,
        }
    }

    /// Enable public mode: only read-only tools are available.
    pub fn with_public_mode(mut self, enabled: bool) -> Self {
        self.public_mode = enabled;
        self
    }

    /// Returns true if the server is in public (restricted) mode.
    pub fn is_public(&self) -> bool {
        self.public_mode
    }

    /// Offer the tools that change a running instance (`WRITE_TOOLS`).
    /// Public mode still wins: it never offers them.
    pub fn with_allow_writes(mut self, enabled: bool) -> Self {
        self.allow_writes = enabled;
        self
    }

    /// Returns true if the tools that change a running instance are offered.
    pub fn allows_writes(&self) -> bool {
        self.allow_writes && !self.public_mode
    }

    /// Get the connection pool
    pub fn connection_pool(&self) -> &ConnectionPool {
        &self.connection_pool
    }

    /// Get current server state
    pub async fn state(&self) -> ServerState {
        *self.state.lock().await
    }

    /// Check if server is ready
    pub async fn is_ready(&self) -> bool {
        self.state().await == ServerState::Ready
    }

    /// Set server state (internal use)
    pub(crate) async fn set_state(&self, new_state: ServerState) {
        *self.state.lock().await = new_state;
    }

    /// Handle MCP initialize request
    ///
    /// This is the first method that must be called by the client.
    /// It negotiates protocol version and capabilities.
    pub async fn handle_initialize(&self, params: InitializeParams) -> McpResult<InitializeResult> {
        // Verify protocol version - support multiple versions for compatibility
        if !SUPPORTED_PROTOCOL_VERSIONS.contains(&params.protocol_version.as_str()) {
            return Err(McpError::UnsupportedProtocol(params.protocol_version));
        }

        // Set server to ready state
        self.set_state(ServerState::Ready).await;

        // Initialize connection pool for tools (if not already done)
        tools::init_connection_pool(self.connection_pool.clone());

        // Build server capabilities — in public mode, only tools are available
        let capabilities = ServerCapabilities {
            tools: Some(ToolsCapability {
                list_changed: Some(false),
            }),
            resources: if self.public_mode {
                None
            } else {
                Some(ResourcesCapability {
                    subscribe: Some(false),
                })
            },
            prompts: if self.public_mode {
                None
            } else {
                Some(PromptsCapability {
                    list_changed: Some(false),
                })
            },
        };

        // Build server info (version from Cargo.toml). Advertise the prompts that
        // `prompts/list` actually returns, derived from the same source rather than
        // a hand-maintained list — empty in public mode, where prompts are disabled.
        let prompts_available: Vec<String> = if self.public_mode {
            Vec::new()
        } else {
            prompts::list_prompts()
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        let server_info = ServerInfo {
            name: "aimdb-mcp".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            metadata: Some(json!({
                "prompts_available": prompts_available,
            })),
        };

        Ok(InitializeResult {
            protocol_version: MCP_PROTOCOL_VERSION.to_string(),
            capabilities,
            server_info,
        })
    }

    /// Handle tools/list request
    ///
    /// Returns the list of available tools with their schemas.
    pub async fn handle_tools_list(&self) -> McpResult<ToolsListResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }

        debug!("📋 Listing available tools");

        let mut tools = vec![
            Tool {
                name: "watch_record".into(),
                description: "Watch one exact record for a bounded number of value updates. The current snapshot counts unless new_only is true. Each call opens a fresh subscription. Check outcome and skipped for timeout, disconnect or lost updates.".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["record_name"],
                    "additionalProperties": false,
                    "properties": {
                        "endpoint": {"type": "string", "minLength": 1, "description": "AimX endpoint or @target. Defaults to --connect or AIMDB_CONNECT."},
                        "record_name": {"type": "string", "minLength": 1, "description": "Exact record key without wildcards."},
                        "count": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1},
                        "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 30, "default": 10},
                        "new_only": {"type": "boolean", "default": false}
                    }
                }),
            },
            Tool {
                name: "watch_instance".into(),
                description: "Read-only. First call returns a baseline. Repeat with the same endpoints to wait for reachability or declared record schema changes. Changing the endpoint set resets the baseline. Two consecutive failed reads signal unreachable. A restart cannot be inferred. No background notifications.".into(),
                input_schema: json!({
                    "type":"object","required":["endpoints"],"additionalProperties":false,
                    "properties":{
                        "source_versions":{"type":"boolean","default":false,"description":"Also report fresh inbound source version changes per record and link, with admission outcome. Changing this flag resets the baseline."},
                        "endpoints":{"type":"array","minItems":1,"maxItems":16,"uniqueItems":true,"items":{"type":"string","minLength":1}},
                        "timeout_seconds":{"type":"integer","minimum":2,"maximum":30,"default":10}
                    }
                }),
            },
            Tool {
                name: "discover_instances".to_string(),
                description: "Discover AimDB instances on this host. Connects to each Unix socket in /tmp/*.sock and /var/run/aimdb/*.sock, \
                    and lists the USB serial ports a board could be on (with USB vendor/product IDs). Each entry has a transport \
                    (unix or serial), the endpoint to pass to the other tools, and a status: running, not_probed, no_answer or \
                    unavailable (with a reason, such as the port being in use or a missing permission). Serial ports are not \
                    opened unless probe_serial is true: a probe writes one hello to each port, and opening a port can reset a \
                    board, so probe only when the user expects a board on serial. A port this server already has a connection \
                    to is reported from that connection, never probed again. Running entries carry the instance name, if one was given.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "probe_serial": {
                            "type": "boolean",
                            "description": "Ask each USB serial port for an AimX server (default false)"
                        },
                        "baud": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Baud for serial endpoints and probes (default 115200)"
                        },
                        "probe_timeout_ms": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "How long to wait for each probed port, in milliseconds (default 1500)"
                        }
                    },
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "list_records".to_string(),
                description: "List all records from a specific AimDB instance. Returns metadata including buffer type, capacity, producer/consumer counts, \
                    and the declared data contract as schema_type and schema_version. Those two fields \
                    are absent when the record was configured without a schema. Records with inbound \
                    links also carry inbound_routes: per-link counters of accepted, upgraded and \
                    rejected values (too_new, shape_mismatch, malformed, decode_error, ...), \
                    optional last_admission with source_version when known, outcome (accepted, upgraded or rejected), \
                    reason for rejections and at_ns since instance start (multiple decisions may share a timestamp), \
                    and last_rejection: the most recent rejection's reason, \
                    at_ns, the contract the value claimed (received_name_id, received_version), \
                    the accepted range and a detail text. latest_write_ns is the write stamp of \
                    the record's current value, in nanoseconds since instance start. Only state \
                    has one (single_latest, or a mailbox while a value is pending); spmc_ring \
                    streams never carry it. To tell whether a sender went quiet, compare two \
                    list_records calls: latest_write_ns unchanged for state, or a link's \
                    accepted counter unchanged for a stream. Use get_record to see an \
                    observed value.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "required": [],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "get_record".to_string(),
                description: "Get the current value of a specific record from an AimDB instance. \
                    Returns {\"value\": <the record's JSON value>, \"ts\": <write time>}, where ts is \
                    nanoseconds since the AimDB instance started (not wall-clock time; only comparable \
                    within one instance lifetime). Answers at once. On not_found, check the record name. If it is \
                    correct, check that the application enabled .with_remote_access() for that record. \
                    An empty single_latest or mailbox record returns no_value. A ring buffer (spmc_ring) returns unsupported. \
                    Use drain_record for its unread events.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_name": {
                            "type": "string",
                            "description": "Name of the record to retrieve (e.g., server::Temperature)"
                        }
                    },
                    "required": ["record_name"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "set_record".to_string(),
                description: "Set the value of a writable record in an AimDB instance. Only works for records with write permissions.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_name": {
                            "type": "string",
                            "description": "Name of the record to update (must be writable)"
                        },
                        "value": {
                            "description": "New value for the record (must match record's type schema)"
                        }
                    },
                    "required": ["record_name", "value"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "get_instance_info".to_string(),
                description: "Get detailed information about a specific AimDB instance. Returns server version, protocol, permissions and capabilities, and from protocol 3.1 servers the AimDB version, the instance name and UID, and the build info embedded in the binary (application, version, git revision, uncommitted changes, kind, config hash, profile, target, post-link region state).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "required": [],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "drain_record".to_string(),
                description: "Drain all pending values from a record since the last drain call. \
                    Returns values in chronological order, each as {\"value\", \"ts\"} with ts the write \
                    time in nanoseconds since the AimDB instance started (not wall-clock time). \
                    This is a destructive read — \
                    drained values won't be returned again. Use this for batch analysis \
                    of accumulated data (e.g., time-series analysis, trend detection). \
                    The first drain call creates a reader and returns empty (cold start). \
                    Subsequent calls return all values accumulated since the previous drain.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_name": {
                            "type": "string",
                            "description": "Name of the record to drain (e.g., temp.berlin)"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of values to drain. Optional, defaults to all pending.",
                            "minimum": 1
                        }
                    },
                    "required": ["record_name"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "query_record".to_string(),
                description: "Get the stored history of a record, or of every record matching a pattern \
                    (temp.*, #), from an instance with persistence (with_persistence). Returns \
                    {\"record_name\", \"count\", \"rows\"}, rows oldest first, each as {\"topic\": the record \
                    the row belongs to, \"time\": storage time in RFC 3339 UTC, \"ts_ms\": the same as Unix \
                    milliseconds, \"value\"}. Unlike get_record and drain_record, these times are wall-clock. \
                    limit keeps the NEWEST rows of the range per matching record (default 50), \
                    not rows spread across it: to see older rows, move until back. Only records the \
                    application persists (.persist()) have history. An instance without persistence \
                    answers not_found with \"history is not enabled on this instance\".".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_name": {
                            "type": "string",
                            "description": "Record name (e.g. temp.berlin) or pattern: * matches one dot-separated segment, # any number"
                        },
                        "since": {
                            "type": "string",
                            "description": "Start of the range, inclusive: a duration back from now (90s, 15m, 24h, 7d) or an RFC 3339 timestamp (2026-12-12T08:00:00Z). Omit for all stored history."
                        },
                        "until": {
                            "type": "string",
                            "description": "End of the range, inclusive, in the same forms as since. Omit for now."
                        },
                        "limit": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Rows per matching record, the newest ones in the range (default 50). The default fits one record with small values in a serial frame (8 KiB). A larger limit, or a pattern matching several records, makes a larger reply: frame limits are UDS none, TCP 64 KiB, serial 8 KiB. A reply over the limit is not delivered: internal over TCP, a timeout over serial."
                        }
                    },
                    "required": ["record_name"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "graph_nodes".to_string(),
                description: "Get all nodes in the dependency graph. Returns metadata for all records as graph nodes, including origin (source/link/transform/passive), schema (name and version), buffer configuration, tap count, and the address of each outbound link. Useful for understanding database topology and data flow.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "required": [],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "graph_edges".to_string(),
                description: "Get all edges in the dependency graph. Returns directed edges representing data flow between records. Shows how data flows from sources through transforms to consumers.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "required": [],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "graph_topo_order".to_string(),
                description: "Get the topological ordering of records in the dependency graph. Returns record keys ordered so all dependencies appear before their dependents. Reflects the spawn/initialization order used by AimDB.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "required": [],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "get_buffer_metrics".to_string(),
                description: "Get live buffer metrics for records matching a key string from a running AimDB instance.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_key": {
                            "type": "string",
                            "description": "Substring to match against record names (e.g., 'Temperature')"
                        }
                    },
                    "required": ["record_key"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "get_stage_profiling".to_string(),
                description: "Get automatic stage profiling (per-`.source()`/`.tap()`/`.link()` callback wall-clock timing) for records matching a key from a running AimDB instance, including the slowest stage ('bottleneck'). Requires the instance to be built with the `profiling` feature.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        },
                        "record_key": {
                            "type": "string",
                            "description": "Substring to match against record names/keys (e.g., 'Temperature')"
                        }
                    },
                    "required": ["record_key"],
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "reset_stage_profiling".to_string(),
                description: "Reset stage profiling counters for every record on a running AimDB instance (requires write permission and the `profiling` feature).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "additionalProperties": false
                }),
            },
            Tool {
                name: "reset_buffer_metrics".to_string(),
                description: "Reset buffer introspection counters (produced/consumed/dropped/occupancy) for every record on a running AimDB instance (requires write permission and the `metrics` feature).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "endpoint": {
                            "type": "string",
                            "description": "Endpoint URL (unix://PATH, serial://DEVICE?baud=N, tcp://HOST:PORT) or a bare path. Falls back to AIMDB_CONNECT env var if omitted."
                        }
                    },
                    "additionalProperties": false
                }),
            },
        ];

        // In public mode, only expose the allowlisted tools
        if self.public_mode {
            tools.retain(|t| PUBLIC_TOOLS.contains(&t.name.as_str()));
            for tool in &mut tools {
                if let Some(properties) = tool.input_schema["properties"].as_object_mut() {
                    properties.remove("endpoint");
                    properties.remove("endpoints");
                }
                if tool.name == "watch_instance" {
                    tool.input_schema["required"] = json!([]);
                    tool.description = "Watch this session’s hub. First call establishes a baseline. Repeat with the same options to wait for reachability, declared schema or optional inbound source version changes. No background notifications.".into();
                }
            }
        }

        // Tools that change a running instance are opt-in
        if !self.allows_writes() {
            tools.retain(|t| !WRITE_TOOLS.contains(&t.name.as_str()));
        }

        Ok(ToolsListResult { tools })
    }

    /// Handle tools/call request
    ///
    /// Dispatches tool calls to the appropriate handler.
    pub async fn handle_tools_call(&self, params: ToolCallParams) -> McpResult<ToolCallResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }

        debug!("🛠️  Calling tool: {}", params.name);

        // Reject non-public tools in public mode (defense in depth)
        if self.public_mode && !PUBLIC_TOOLS.contains(&params.name.as_str()) {
            return Err(McpError::MethodNotFound(format!(
                "Unknown tool: {}",
                params.name
            )));
        }

        // Reject tools that change a running instance unless opted in, naming
        // the flag so the user knows how to enable them.
        if !self.allows_writes() && WRITE_TOOLS.contains(&params.name.as_str()) {
            return Err(McpError::MethodNotFound(format!(
                "Tool '{}' changes the running instance and is not offered; \
                 start aimdb-mcp with --allow-writes to enable it",
                params.name
            )));
        }

        // In public mode, strip any client-supplied endpoint so
        // resolve_endpoint falls back to the server-pinned --connect flag
        // or the AIMDB_CONNECT env var (never a client-chosen path).
        // This prevents clients from probing arbitrary Unix sockets on the host.
        let arguments = if self.public_mode
            && matches!(params.name.as_str(), "watch_instance" | "watch_record")
        {
            let mut args = params.arguments.unwrap_or_else(|| json!({}));
            let obj = args
                .as_object_mut()
                .ok_or_else(|| McpError::InvalidParams("Expected watch options".into()))?;
            if obj.contains_key("endpoint") || obj.contains_key("endpoints") {
                return Err(McpError::InvalidParams(
                    "Public watches use only the configured connection".into(),
                ));
            }
            if params.name == "watch_instance" {
                obj.insert("endpoints".into(), json!([tools::resolve_endpoint(None)?]));
            }
            Some(args)
        } else if self.public_mode {
            params.arguments.map(|mut v| {
                if let Some(obj) = v.as_object_mut() {
                    obj.remove("endpoint");
                }
                v
            })
        } else {
            params.arguments
        };
        let params = ToolCallParams {
            name: params.name,
            arguments,
        };

        let result = match params.name.as_str() {
            // Public mode lists sockets only: a client must not open, or even
            // enumerate, the host's serial ports.
            "discover_instances" if self.public_mode => {
                tools::discover_instances(None, false).await
            }
            "discover_instances" => tools::discover_instances(params.arguments, true).await,
            "watch_record" => {
                tools::watch_record::watch(&self.connection_pool, params.arguments).await
            }
            "watch_instance" => {
                tools::watch_instance::watch(
                    &self.instance_watch,
                    &self.connection_pool,
                    params.arguments,
                )
                .await
            }
            "list_records" => tools::list_records(params.arguments).await,
            "get_record" => tools::get_record(params.arguments).await,
            "set_record" => tools::set_record(params.arguments).await,
            "get_instance_info" => tools::get_instance_info(params.arguments).await,
            "drain_record" => tools::drain_record(params.arguments).await,
            "query_record" => tools::query_record(params.arguments).await,
            "graph_nodes" => tools::graph_nodes(params.arguments).await,
            "graph_edges" => tools::graph_edges(params.arguments).await,
            "graph_topo_order" => tools::graph_topo_order(params.arguments).await,
            "get_buffer_metrics" => tools::get_buffer_metrics(params.arguments).await,
            "reset_buffer_metrics" => tools::reset_buffer_metrics(params.arguments).await,
            "get_stage_profiling" => tools::get_stage_profiling(params.arguments).await,
            "reset_stage_profiling" => tools::reset_stage_profiling(params.arguments).await,
            _ => {
                return Err(McpError::MethodNotFound(format!(
                    "Unknown tool: {}",
                    params.name
                )));
            }
        };

        if self.public_mode && matches!(params.name.as_str(), "watch_instance" | "watch_record") {
            return tool_call_result(result.map(public_watch_result));
        }
        tool_call_result(result)
    }

    /// Handle resources/list request
    ///
    /// Returns the list of available resources.
    pub async fn handle_resources_list(&self) -> McpResult<ResourcesListResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }
        if self.public_mode {
            return Err(McpError::MethodNotFound("resources/list".to_string()));
        }

        debug!("📋 Handling resources/list");
        resources::list_resources().await
    }

    /// Handle resources/read request
    ///
    /// Reads the content of a specific resource by URI.
    pub async fn handle_resources_read(
        &self,
        params: ResourceReadParams,
    ) -> McpResult<ResourceReadResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }
        if self.public_mode {
            return Err(McpError::MethodNotFound("resources/read".to_string()));
        }

        debug!("📖 Handling resources/read: {}", params.uri);
        resources::read_resource(&params.uri).await
    }

    /// Handle prompts/list request
    ///
    /// Returns the list of available prompts.
    pub async fn handle_prompts_list(&self) -> McpResult<PromptsListResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }
        if self.public_mode {
            return Err(McpError::MethodNotFound("prompts/list".to_string()));
        }

        debug!("📋 Listing available prompts");

        let prompts = prompts::list_prompts();

        Ok(PromptsListResult { prompts })
    }

    /// Handle prompts/get request
    ///
    /// Returns a specific prompt with its messages.
    pub async fn handle_prompts_get(
        &self,
        params: PromptsGetParams,
    ) -> McpResult<PromptsGetResult> {
        if !self.is_ready().await {
            return Err(McpError::NotInitialized);
        }
        if self.public_mode {
            return Err(McpError::MethodNotFound("prompts/get".to_string()));
        }

        debug!("📝 Getting prompt: {}", params.name);

        let messages = prompts::get_prompt(&params.name)
            .ok_or_else(|| McpError::InvalidParams(format!("Unknown prompt: {}", params.name)))?;

        Ok(PromptsGetResult {
            description: Some(format!("Prompt: {}", params.name)),
            messages,
        })
    }
}

impl Default for McpServer {
    fn default() -> Self {
        Self::new()
    }
}

/// A timeout as the agent reads it. A `query_record` reply too large for a
/// serial frame is never sent, so it times out too: say so (#580).
fn timeout_text(e: &aimdb_client::ClientError) -> String {
    match e {
        aimdb_client::ClientError::Timeout { method, .. } if method == "record.query" => {
            format!(
                "{e}. Likely cause: {}",
                aimdb_client::history::TOO_LARGE_HINT
            )
        }
        e => e.to_string(),
    }
}

/// Wrap a tool's outcome in a [`ToolCallResult`].
///
/// A request the instance did not answer in time is a tool error
/// (`isError: true`) the agent sees and can act on — retry, or report the
/// instance as unresponsive — not a JSON-RPC protocol error. Every other error
/// stays a protocol error, as before.
fn tool_call_result(result: McpResult<serde_json::Value>) -> McpResult<ToolCallResult> {
    let (text, is_error) = match result {
        Ok(value) => (serde_json::to_string_pretty(&value)?, false),
        Err(McpError::Client(e @ aimdb_client::ClientError::Timeout { .. })) => {
            (timeout_text(&e), true)
        }
        Err(e) => return Err(e),
    };
    Ok(ToolCallResult {
        content: vec![ToolContent::Text { text }],
        is_error: Some(is_error),
    })
}

// A relay socket path can contain the visitor's private session code.
// Only replace transport metadata, never fields in a user record's value.
fn public_watch_result(mut reply: serde_json::Value) -> serde_json::Value {
    if reply.get("endpoint").is_some() {
        reply["endpoint"] = json!("session");
    }
    for key in ["events", "instances"] {
        if let Some(items) = reply.get_mut(key).and_then(|v| v.as_array_mut()) {
            for item in items {
                item["endpoint"] = json!("session");
            }
        }
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_watch_masks_only_transport_metadata() {
        let response = public_watch_result(
            json!({"endpoint":"private","updates":[{"value":{"endpoint":"user data"}}]}),
        );
        assert_eq!(response["endpoint"], "session");
        assert_eq!(response["updates"][0]["value"]["endpoint"], "user data");
        let response = public_watch_result(
            json!({"events":[{"endpoint":"private"}],"instances":[{"endpoint":"private"}]}),
        );
        assert!(!response.to_string().contains("private"));
    }

    #[test]
    fn public_tools_allowlist_is_valid() {
        // Ensure the allowlist only contains tool names that actually exist in the
        // dispatch table, catching typos when tools are renamed. This list is a
        // snapshot — keep it in sync with the match arms in handle_tools_call().
        let known_tools = [
            "watch_record",
            "watch_instance",
            "discover_instances",
            "list_records",
            "get_record",
            "set_record",
            "get_instance_info",
            "drain_record",
            "query_record",
            "graph_nodes",
            "graph_edges",
            "graph_topo_order",
            "get_buffer_metrics",
            "reset_buffer_metrics",
            "get_stage_profiling",
            "reset_stage_profiling",
        ];
        for tool in PUBLIC_TOOLS {
            assert!(
                known_tools.contains(tool),
                "PUBLIC_TOOLS contains unknown tool: {tool}"
            );
        }
        for tool in WRITE_TOOLS {
            assert!(
                known_tools.contains(tool),
                "WRITE_TOOLS contains unknown tool: {tool}"
            );
        }
    }

    /// `query_schema` was retired (#420): it is offered in no mode and a call
    /// to it is an unknown tool.
    #[tokio::test]
    async fn query_schema_is_retired() {
        for server in [
            McpServer::new(),
            McpServer::new().with_allow_writes(true),
            McpServer::new().with_public_mode(true),
        ] {
            let names = tool_names(&server).await;
            assert!(!names.iter().any(|n| n == "query_schema"), "{names:?}");

            let params = ToolCallParams {
                name: "query_schema".to_string(),
                arguments: Some(json!({ "record_name": "r" })),
            };
            let err = server.handle_tools_call(params).await.unwrap_err();
            let McpError::MethodNotFound(message) = err else {
                panic!("expected MethodNotFound, got: {err:?}");
            };
            assert!(message.contains("Unknown tool: query_schema"), "{message}");
        }
    }

    async fn tool_names(server: &McpServer) -> Vec<String> {
        server.set_state(ServerState::Ready).await;
        let result = server.handle_tools_list().await.unwrap();
        result.tools.into_iter().map(|t| t.name).collect()
    }

    #[tokio::test]
    async fn default_mode_offers_reads_but_no_writes() {
        let names = tool_names(&McpServer::new()).await;
        for tool in WRITE_TOOLS {
            assert!(
                !names.iter().any(|n| n == tool),
                "{tool} offered by default"
            );
        }
        for tool in [
            "get_record",
            "graph_nodes",
            "get_buffer_metrics",
            "drain_record",
            "query_record",
        ] {
            assert!(names.iter().any(|n| n == tool), "{tool} missing by default");
        }
    }

    /// A timed-out `query_record` names the frame limit; other tools do not.
    #[test]
    fn query_record_timeout_names_the_frame_limit() {
        let after = std::time::Duration::from_secs(5);
        for (method, hinted) in [("record.query", true), ("record.get", false)] {
            let err = McpError::Client(aimdb_client::ClientError::timeout(method, after));
            let result = tool_call_result(Err(err)).unwrap();
            assert_eq!(result.is_error, Some(true));
            let ToolContent::Text { text } = &result.content[0] else {
                panic!("text content expected");
            };
            assert_eq!(text.contains("frame limit"), hinted, "{text}");
        }
    }

    /// `query_record` (#580): a read, offered by default, with the CLI's
    /// arguments and the newest-rows rule spelled out.
    #[tokio::test]
    async fn query_record_schema() {
        let server = McpServer::new();
        server.set_state(ServerState::Ready).await;
        let tools = server.handle_tools_list().await.unwrap().tools;
        let tool = tools
            .iter()
            .find(|t| t.name == "query_record")
            .expect("query_record offered by default");
        let schema = &tool.input_schema;
        assert_eq!(schema["required"], json!(["record_name"]));
        assert_eq!(schema["additionalProperties"], json!(false));
        let props = schema["properties"].as_object().unwrap();
        let mut names: Vec<_> = props.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["endpoint", "limit", "record_name", "since", "until"]
        );
        assert_eq!(props["limit"]["minimum"], json!(1));
        for text in [
            tool.description.as_str(),
            props["limit"]["description"].as_str().unwrap(),
        ] {
            assert!(text.contains("default 50"), "{text}");
        }
        assert!(tool.description.contains("NEWEST"), "{}", tool.description);
        assert!(props["since"]["description"]
            .as_str()
            .unwrap()
            .contains("24h"));
    }

    #[tokio::test]
    async fn allow_writes_offers_write_tools() {
        let names = tool_names(&McpServer::new().with_allow_writes(true)).await;
        for tool in WRITE_TOOLS {
            assert!(
                names.iter().any(|n| n == tool),
                "{tool} missing with --allow-writes"
            );
        }
    }

    #[tokio::test]
    async fn default_mode_rejects_write_tool_naming_the_flag() {
        let server = McpServer::new();
        server.set_state(ServerState::Ready).await;
        for tool in WRITE_TOOLS {
            let params = ToolCallParams {
                name: tool.to_string(),
                arguments: None,
            };
            let err = server.handle_tools_call(params).await.unwrap_err();
            let McpError::MethodNotFound(message) = err else {
                panic!("expected MethodNotFound for {tool}, got: {err:?}");
            };
            assert!(message.contains("--allow-writes"), "{message}");
        }
    }

    #[tokio::test]
    async fn allow_writes_passes_write_tool_to_its_handler() {
        // No endpoint configured: the handler itself refuses with
        // InvalidParams, which shows the gate let the call through.
        std::env::remove_var("AIMDB_CONNECT");
        let server = McpServer::new().with_allow_writes(true);
        server.set_state(ServerState::Ready).await;
        let params = ToolCallParams {
            name: "set_record".to_string(),
            arguments: Some(json!({ "record_name": "r", "value": 1 })),
        };
        let result = server.handle_tools_call(params).await;
        assert!(
            !matches!(result, Err(McpError::MethodNotFound(_))),
            "set_record blocked despite --allow-writes: {result:?}"
        );
    }

    /// A request timeout reaches the agent as a tool error (#474); other
    /// failures stay protocol errors.
    #[test]
    fn a_request_timeout_is_a_tool_error() {
        let timeout =
            aimdb_client::ClientError::timeout("record.get", std::time::Duration::from_secs(5));
        let result = tool_call_result(Err(McpError::Client(timeout))).unwrap();
        assert_eq!(result.is_error, Some(true));
        let ToolContent::Text { text } = &result.content[0] else {
            panic!("expected text content");
        };
        assert!(text.contains("record.get"), "{text}");
        assert!(text.contains("did not answer"), "{text}");

        let ok = tool_call_result(Ok(json!({ "n": 1 }))).unwrap();
        assert_eq!(ok.is_error, Some(false));

        let other = tool_call_result(Err(McpError::Client(
            aimdb_client::ClientError::NoInstancesFound,
        )));
        assert!(matches!(other, Err(McpError::Client(_))));
    }

    #[tokio::test]
    async fn public_mode_wins_over_allow_writes() {
        let server = McpServer::new()
            .with_public_mode(true)
            .with_allow_writes(true);
        assert!(!server.allows_writes());
        assert_eq!(tool_names(&server).await, PUBLIC_TOOLS);
    }

    #[test]
    fn public_mode_defaults_to_off() {
        let server = McpServer::new();
        assert!(!server.is_public());
    }

    #[test]
    fn public_mode_can_be_enabled() {
        let server = McpServer::new().with_public_mode(true);
        assert!(server.is_public());
    }

    #[tokio::test]
    async fn public_mode_filters_tools_list() {
        let server = McpServer::new().with_public_mode(true);
        server.set_state(ServerState::Ready).await;
        let result = server.handle_tools_list().await.unwrap();
        let names: Vec<&str> = result.tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, PUBLIC_TOOLS);
        for tool in server.handle_tools_list().await.unwrap().tools {
            let props = &tool.input_schema["properties"];
            assert!(props.get("endpoint").is_none() && props.get("endpoints").is_none());
        }
    }

    #[tokio::test]
    async fn public_mode_rejects_non_public_tool() {
        let server = McpServer::new().with_public_mode(true);
        server.set_state(ServerState::Ready).await;
        let params = ToolCallParams {
            name: "set_record".to_string(),
            arguments: None,
        };
        let err = server.handle_tools_call(params).await.unwrap_err();
        assert!(matches!(err, McpError::MethodNotFound(_)));
    }

    #[tokio::test]
    async fn public_mode_blocks_watch_targets() {
        let server = McpServer::new().with_public_mode(true);
        server.set_state(ServerState::Ready).await;
        for (name, args) in [
            (
                "watch_instance",
                json!({"endpoints":["/tmp/arbitrary.sock"]}),
            ),
            (
                "watch_record",
                json!({"endpoint":"/tmp/arbitrary.sock","record_name":"temperature"}),
            ),
        ] {
            let params = ToolCallParams {
                name: name.into(),
                arguments: Some(args),
            };
            assert!(matches!(
                server.handle_tools_call(params).await,
                Err(McpError::InvalidParams(_))
            ));
        }
        assert_eq!(server.connection_pool.connection_count().await, 0);
        assert!(server.instance_watch.lock().await.is_none());
    }

    // Helper: assert that an explicit endpoint is stripped in public mode.
    // The stripping is confirmed by getting InvalidParams (no socket configured)
    // rather than a connection error to the attacker-supplied path.
    async fn assert_endpoint_stripped(tool: &str) {
        // Clear env so it doesn't interfere with the expected InvalidParams result.
        std::env::remove_var("AIMDB_CONNECT");

        let server = McpServer::new().with_public_mode(true);
        server.set_state(ServerState::Ready).await;
        let params = ToolCallParams {
            name: tool.to_string(),
            arguments: Some(json!({ "endpoint": "/tmp/evil.sock" })),
        };
        let err = server.handle_tools_call(params).await.unwrap_err();
        assert!(
            matches!(err, McpError::InvalidParams(_)),
            "expected InvalidParams for {tool}, got: {err:?}"
        );
    }

    #[tokio::test]
    async fn public_mode_strips_endpoint_list_records() {
        assert_endpoint_stripped("list_records").await;
    }

    #[tokio::test]
    async fn public_mode_strips_endpoint_get_record() {
        assert_endpoint_stripped("get_record").await;
    }

    #[tokio::test]
    async fn public_mode_strips_endpoint_discover_instances() {
        // discover_instances scans the filesystem directly — it doesn't call
        // resolve_endpoint, so stripping endpoint doesn't cause InvalidParams.
        // The expected outcome is that the tool runs normally (no instances found in
        // the test environment), confirming the evil endpoint was not connected to.
        let server = McpServer::new().with_public_mode(true);
        server.set_state(ServerState::Ready).await;
        let params = ToolCallParams {
            name: "discover_instances".to_string(),
            arguments: Some(json!({ "endpoint": "/tmp/evil.sock" })),
        };
        let result = server.handle_tools_call(params).await;
        // The tool is allowed (not MethodNotFound) and does not attempt to connect
        // to the evil socket. Either Ok or a no-instances error are both acceptable.
        assert!(
            !matches!(result, Err(McpError::MethodNotFound(_))),
            "discover_instances should not be blocked in public mode"
        );
    }

    #[tokio::test]
    async fn normal_mode_lists_all_tools() {
        let server = McpServer::new();
        server.set_state(ServerState::Ready).await;
        let result = server.handle_tools_list().await.unwrap();
        assert!(result.tools.len() > PUBLIC_TOOLS.len());
    }

    #[tokio::test]
    async fn public_mode_suppresses_resources_and_prompts() {
        let server = McpServer::new().with_public_mode(true);
        let params = InitializeParams {
            protocol_version: MCP_PROTOCOL_VERSION.to_string(),
            capabilities: crate::protocol::ClientCapabilities { sampling: None },
            client_info: crate::protocol::ClientInfo {
                name: "test".to_string(),
                version: "0.1".to_string(),
            },
        };
        let result = server.handle_initialize(params).await.unwrap();
        assert!(result.capabilities.tools.is_some());
        assert!(result.capabilities.resources.is_none());
        assert!(result.capabilities.prompts.is_none());
    }
}
