//! Instance-related tools (discover_instances, get_instance_info)

use crate::error::McpResult;
use aimdb_client::protocol::InstanceInfoReply;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::debug;

/// One entry in `discover_instances`: a running instance on a Unix socket, or
/// a serial port an instance could be on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredInstance {
    /// `unix` or `serial`
    pub transport: String,
    /// The endpoint to pass to the other tools
    pub endpoint: String,
    /// Unix socket path (Unix sockets only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket_path: Option<String>,
    /// `running` (an instance answered), `not_probed` (a serial port nobody
    /// asked yet), `no_answer` (the port opened, nothing answered) or
    /// `unavailable` (the port would not open; see `reason`)
    pub status: String,
    /// Why a serial port is `unavailable`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Server version
    pub server_version: Option<String>,
    /// Protocol version
    pub protocol_version: Option<String>,
    /// Permissions granted to the client
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Names of writable records
    #[serde(default)]
    pub writable_records: Vec<String>,
    /// Maximum subscriptions allowed (if any)
    pub max_subscriptions: Option<usize>,
    /// Whether authentication is required
    #[serde(default)]
    pub authenticated: bool,
    /// Instance name given at startup (protocol 3.1); `null` when unset
    #[serde(default)]
    pub name: Option<String>,
    /// The serial port's USB identity (serial ports only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<Value>,
    /// Saved targets (`@NAME`) that point at this serial port
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

impl DiscoveredInstance {
    fn running(transport: &str, endpoint: String, welcome: aimdb_client::WelcomeMessage) -> Self {
        Self {
            transport: transport.to_string(),
            endpoint,
            socket_path: None,
            status: "running".to_string(),
            reason: None,
            server_version: Some(welcome.server),
            protocol_version: Some(welcome.version),
            permissions: welcome.permissions,
            writable_records: welcome.writable_records,
            max_subscriptions: welcome.max_subscriptions,
            authenticated: welcome.authenticated.unwrap_or(false),
            name: welcome.instance_name,
            port: None,
            targets: Vec::new(),
        }
    }
}

/// Parameters for discover_instances
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(not(feature = "transport-serial"), allow(dead_code))]
struct DiscoverParams {
    /// Ask each USB serial port for an AimX server
    #[serde(default)]
    probe_serial: bool,
    /// Baud for serial endpoints and probes
    #[serde(default)]
    baud: Option<u32>,
    /// Milliseconds to wait for each probed port
    #[serde(default)]
    probe_timeout_ms: Option<u64>,
}

/// Discover AimDB instances: the Unix sockets in /tmp and /var/run/aimdb
/// (each connected to), and, with `include_serial`, the USB serial ports.
///
/// Serial ports are listed without being opened unless `probe_serial` is set.
/// A port the connection pool already holds is reported from that connection
/// and never probed, and a probe that finds an instance leaves its connection
/// in the pool for the next call.
pub async fn discover_instances(args: Option<Value>, include_serial: bool) -> McpResult<Value> {
    debug!("🔍 Discovering AimDB instances...");
    let params: DiscoverParams = match args {
        Some(v) if !v.as_object().is_some_and(|o| o.is_empty()) => serde_json::from_value(v)
            .map_err(|e| {
                crate::error::McpError::InvalidParams(format!("discover_instances: {e}"))
            })?,
        _ => DiscoverParams::default(),
    };

    let sockets = match aimdb_client::discover_instances().await {
        Ok(found) => found,
        Err(aimdb_client::ClientError::NoInstancesFound) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let mut discovered: Vec<DiscoveredInstance> = sockets
        .into_iter()
        .map(|info| {
            let path = info.endpoint.display().to_string();
            let mut entry = DiscoveredInstance::running(
                "unix",
                format!("unix://{path}"),
                aimdb_client::WelcomeMessage {
                    version: info.protocol_version,
                    server: info.server_version,
                    permissions: info.permissions,
                    writable_records: info.writable_records,
                    max_subscriptions: info.max_subscriptions,
                    authenticated: Some(info.authenticated),
                    instance_name: info.name,
                },
            );
            entry.socket_path = Some(path);
            entry
        })
        .collect();

    if include_serial {
        discovered.extend(serial_entries(&params).await?);
    }

    debug!("✅ Found {} instance(s)", discovered.len());
    if discovered.is_empty() {
        return Err(aimdb_client::ClientError::NoInstancesFound.into());
    }
    Ok(serde_json::to_value(discovered)?)
}

#[cfg(feature = "transport-serial")]
async fn serial_entries(params: &DiscoverParams) -> McpResult<Vec<DiscoveredInstance>> {
    use aimdb_client::endpoint::{parse_endpoint, DEFAULT_SERIAL_BAUD};
    use aimdb_client::serial;
    use std::time::Duration;

    let baud = params.baud.unwrap_or(DEFAULT_SERIAL_BAUD);
    let timeout = Duration::from_millis(params.probe_timeout_ms.unwrap_or(1500));
    let pool = super::connection_pool();
    // Saved targets, by the serial device they dial. A broken targets file
    // only costs the names.
    let saved = aimdb_client::targets::Targets::load().ok();

    let mut entries = Vec::new();
    for port in serial::list_ports(false)? {
        let endpoint = port.endpoint(baud);
        let held = match pool {
            Some(pool) => pool.live_serial(&port.path).await,
            None => None,
        };
        let mut entry = if let Some((endpoint, welcome)) = held {
            DiscoveredInstance::running("serial", endpoint, welcome)
        } else if params.probe_serial {
            probe(pool, &port, &endpoint, baud, timeout).await
        } else {
            unanswered(endpoint, "not_probed", None)
        };
        entry.port = Some(serde_json::json!({
            "path": port.path,
            "kind": port.kind.as_str(),
            "usb_id": port.usb_id(),
            "vid": port.vid,
            "pid": port.pid,
            "serial_number": port.serial_number,
            "manufacturer": port.manufacturer,
            "product": port.product,
        }));
        if let Some(saved) = &saved {
            entry.targets = saved
                .iter()
                .filter(|(_, ep)| parse_endpoint(ep).is_ok_and(|p| p.target == port.path))
                .map(|(name, _)| format!("@{name}"))
                .collect();
        }
        entries.push(entry);
    }
    Ok(entries)
}

#[cfg(feature = "transport-serial")]
async fn probe(
    pool: Option<&crate::connection::ConnectionPool>,
    port: &aimdb_client::serial::SerialPortCandidate,
    endpoint: &str,
    baud: u32,
    timeout: std::time::Duration,
) -> DiscoveredInstance {
    let connected = match pool {
        Some(pool) => pool.get_client_within(endpoint, timeout).await.ok(),
        None => None,
    };
    if let Some(client) = connected {
        let welcome = client.lock().await.server_info().clone();
        return DiscoveredInstance::running("serial", endpoint.to_string(), welcome);
    }
    match aimdb_client::serial::open_failure(&port.path, baud).await {
        Some(why) => unanswered(endpoint.to_string(), "unavailable", Some(why)),
        None => unanswered(endpoint.to_string(), "no_answer", None),
    }
}

#[cfg(feature = "transport-serial")]
fn unanswered(endpoint: String, status: &str, reason: Option<String>) -> DiscoveredInstance {
    DiscoveredInstance {
        transport: "serial".to_string(),
        endpoint,
        socket_path: None,
        status: status.to_string(),
        reason,
        server_version: None,
        protocol_version: None,
        permissions: Vec::new(),
        writable_records: Vec::new(),
        max_subscriptions: None,
        authenticated: false,
        name: None,
        port: None,
        targets: Vec::new(),
    }
}

#[cfg(not(feature = "transport-serial"))]
async fn serial_entries(params: &DiscoverParams) -> McpResult<Vec<DiscoveredInstance>> {
    if params.probe_serial {
        return Err(crate::error::McpError::InvalidParams(
            "discover_instances: probe_serial needs the transport-serial feature".into(),
        ));
    }
    Ok(Vec::new())
}

/// Parameters for get_instance_info tool
#[derive(Debug, Deserialize)]
struct GetInstanceInfoParams {
    /// Endpoint URL or socket path of the AimDB instance (falls back to AIMDB_CONNECT env)
    endpoint: Option<String>,
}

/// Result from get_instance_info tool
#[derive(Debug, Serialize)]
pub struct InstanceInfoResult {
    /// Endpoint the instance was reached at
    pub endpoint: String,
    /// Server version
    pub server_version: String,
    /// Protocol version
    pub protocol_version: String,
    /// Permissions granted to the client
    pub permissions: Vec<String>,
    /// Names of writable records
    pub writable_records: Vec<String>,
    /// Maximum subscriptions allowed (if any)
    pub max_subscriptions: Option<usize>,
    /// Whether authentication is required
    pub authenticated: bool,
    /// `aimdb_version`, `instance` (name, UID) and `build` from
    /// `instance.info` (protocol 3.1); absent from a 3.0 server
    #[serde(flatten)]
    pub instance_info: Option<InstanceInfoReply>,
}

/// Get detailed information about a specific AimDB instance
///
/// Connects to the instance and retrieves server metadata from the welcome
/// message, plus its identity and build info from `instance.info`.
pub async fn get_instance_info(args: Option<Value>) -> McpResult<Value> {
    // Omitted args (or `{}`) is not an error here — it just means "no explicit
    // endpoint", so resolution can still fall back to `--connect` / AIMDB_CONNECT.
    let explicit = match args {
        Some(value) => {
            let params: GetInstanceInfoParams = serde_json::from_value(value).map_err(|e| {
                crate::error::McpError::InvalidParams(format!("get_instance_info: {e}"))
            })?;
            params.endpoint
        }
        None => None,
    };
    let endpoint = super::resolve_endpoint(explicit)?;

    debug!("🔍 Getting instance info for: {}", endpoint);

    let client = super::shared_client(&endpoint).await?;
    let client = client.lock().await;

    // Get server info from the welcome message
    let server_info = client.server_info();

    // Convert to result format
    let result = InstanceInfoResult {
        endpoint: endpoint.clone(),
        server_version: server_info.server.clone(),
        protocol_version: server_info.version.clone(),
        permissions: server_info.permissions.clone(),
        writable_records: server_info.writable_records.clone(),
        max_subscriptions: server_info.max_subscriptions,
        authenticated: server_info.authenticated.unwrap_or(false),
        instance_info: client.instance_info().await?,
    };

    debug!("✅ Retrieved instance info: {:?}", result);

    // Convert to JSON
    Ok(serde_json::to_value(result)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_discover_instances() {
        // Discovery should either succeed (if instances exist) or fail gracefully
        let result = discover_instances(None, true).await;

        match result {
            Ok(value) => {
                // If instances found, should be a valid JSON array
                assert!(value.is_array());
                println!("Found {} instance(s)", value.as_array().unwrap().len());
            }
            Err(err) => {
                // If no instances, should have appropriate error message
                assert!(err.message().contains("No running AimDB instances"));
            }
        }
    }

    fn info_result(instance_info: Option<InstanceInfoReply>) -> Value {
        serde_json::to_value(InstanceInfoResult {
            endpoint: "/tmp/aimdb.sock".to_string(),
            server_version: "aimdb".to_string(),
            protocol_version: "3.1".to_string(),
            permissions: vec!["read".to_string()],
            writable_records: vec![],
            max_subscriptions: Some(8),
            authenticated: false,
            instance_info,
        })
        .unwrap()
    }

    #[test]
    fn instance_info_fields_are_flattened_in() {
        let reply: InstanceInfoReply = serde_json::from_value(serde_json::json!({
            "aimdb_version": "2.1.0",
            "instance": { "name": "gateway-3", "uid": "00ff" },
            "build": {
                "format": 1,
                "info": { "schema": 1, "name": "app" },
                "post_link": { "state": "erased" },
            },
        }))
        .unwrap();
        let value = info_result(Some(reply));
        assert_eq!(value["endpoint"], "/tmp/aimdb.sock");
        assert_eq!(value["aimdb_version"], "2.1.0");
        assert_eq!(value["instance"]["uid"], "00ff");
        assert_eq!(value["build"]["info"]["name"], "app");
        assert_eq!(value["build"]["post_link"]["state"], "erased");
    }

    #[test]
    fn instance_info_fields_are_absent_from_a_3_0_server() {
        let value = info_result(None);
        for key in ["aimdb_version", "instance", "build"] {
            assert!(value.get(key).is_none(), "{key}: {value}");
        }
        assert_eq!(value["protocol_version"], "3.1");
    }

    #[test]
    fn discovered_instance_carries_the_name() {
        let mut entry = DiscoveredInstance::running(
            "unix",
            "unix:///tmp/aimdb.sock".to_string(),
            aimdb_client::WelcomeMessage {
                version: "3.1".to_string(),
                server: "aimdb".to_string(),
                permissions: vec![],
                writable_records: vec![],
                max_subscriptions: None,
                authenticated: None,
                instance_name: Some("gateway-3".to_string()),
            },
        );
        entry.socket_path = Some("/tmp/aimdb.sock".to_string());
        let value = serde_json::to_value(entry).unwrap();
        assert_eq!(value["name"], "gateway-3");
        assert_eq!(value["status"], "running");
        assert_eq!(value["socket_path"], "/tmp/aimdb.sock");
        // Serial-only fields stay out of a socket entry.
        assert!(value.get("port").is_none());
        assert!(value.get("targets").is_none());
    }

    #[tokio::test]
    async fn test_get_instance_info_missing_params() {
        let result = get_instance_info(None).await;
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.message().contains("Missing endpoint"));
    }

    #[tokio::test]
    async fn test_get_instance_info_invalid_socket() {
        crate::tools::init_connection_pool(crate::connection::ConnectionPool::new());
        let params = serde_json::json!({
            "endpoint": "/tmp/nonexistent.sock"
        });
        let result = get_instance_info(Some(params)).await;
        assert!(result.is_err());
    }
}
