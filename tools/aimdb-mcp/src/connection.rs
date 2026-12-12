//! Persistent AimX clients, one per endpoint.
//!
//! Every tool and resource reaches an AimDB instance through this pool, so an
//! endpoint only ever has one connection.

use aimdb_client::endpoint::{parse_endpoint, serial_endpoint, Scheme, DEFAULT_SERIAL_BAUD};
use aimdb_client::{AimxConnection, ClientError, WelcomeMessage};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tracing::debug;

/// A persistent client. Lock it for the duration of one call.
pub type SharedClient = Arc<Mutex<AimxConnection>>;

/// An endpoint's client, or `None` before the first connect. Its lock is held
/// across `connect` so an endpoint only ever has one attempt in flight.
type ClientSlot = Arc<Mutex<Option<SharedClient>>>;

/// Pool of persistent AimDB clients
#[derive(Clone)]
pub struct ConnectionPool {
    /// Key: [`pool_key`] of the endpoint
    clients: Arc<Mutex<HashMap<String, ClientSlot>>>,
}

impl std::fmt::Debug for ConnectionPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionPool")
            .field("clients", &"<...>")
            .finish()
    }
}

impl ConnectionPool {
    /// Read the metadata used by both CLI and MCP instance watches.
    pub async fn watch_records(
        &self,
        endpoint: String,
    ) -> Option<Vec<aimdb_client::RecordMetadata>> {
        let client = self.get_client(&endpoint).await.ok()?;
        let connection = client.lock().await;
        connection.list_records().await.ok()
    }
    /// Create a new connection pool
    pub fn new() -> Self {
        Self {
            clients: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Get or create the persistent client for an endpoint.
    ///
    /// One connection per endpoint, kept across calls and shared by every tool;
    /// callers take its lock for each call. Keeping it open matters twice: the
    /// server's drain cursor lives in the session, so values accumulate between
    /// drains, and on serial a second connection either fails (the tty is open)
    /// or sends a new `hello` that resets the board's session and discards that
    /// cursor. For the same reason concurrent first calls wait for one connect
    /// instead of racing their own.
    ///
    /// The client is replaced only once its engine has stopped
    /// ([`AimxConnection::is_closed`]), never because a call returned an error:
    /// `not_found`, `denied` and even `internal` are replies on a healthy
    /// session. A client busy with a call is returned as is; if its engine has
    /// stopped, the next call replaces it.
    pub async fn get_client(&self, endpoint: &str) -> Result<SharedClient, ClientError> {
        self.get_client_within(endpoint, aimdb_client::engine::DEFAULT_CONNECT_TIMEOUT)
            .await
    }

    /// [`get_client`](Self::get_client), with `connect_timeout` bounding a
    /// new connection's handshake. A probe uses a short one. A client that
    /// connects stays in the pool, so the next call reuses its session instead
    /// of sending a second `hello`.
    pub async fn get_client_within(
        &self,
        endpoint: &str,
        connect_timeout: Duration,
    ) -> Result<SharedClient, ClientError> {
        let slot = {
            let mut clients = self.clients.lock().await;
            Arc::clone(clients.entry(pool_key(endpoint)).or_default())
        };
        let mut slot = slot.lock().await;

        if let Some(client) = slot.as_ref() {
            if !client.try_lock().is_ok_and(|c| c.is_closed()) {
                debug!("♻️  Reusing persistent client for {}", endpoint);
                return Ok(Arc::clone(client));
            }
            debug!(
                "🔁 Persistent client for {} has stopped, reconnecting",
                endpoint
            );
            *slot = None;
        }

        debug!("🔌 Creating persistent client for {}", endpoint);
        let client = Arc::new(Mutex::new(
            AimxConnection::connect_with_timeout(endpoint, connect_timeout).await?,
        ));
        *slot = Some(Arc::clone(&client));
        Ok(client)
    }

    /// The `welcome` of a live client this pool holds on the serial device
    /// `path`, at any baud, with its endpoint in canonical spelling. Waits for a
    /// call or connect in flight on it.
    ///
    /// A port the pool holds must not be probed: the open would fail (ports
    /// open exclusively), and if it did not, the `hello` would reset the
    /// session this client relies on.
    pub async fn live_serial(&self, path: &str) -> Option<(String, WelcomeMessage)> {
        let slots: Vec<(String, ClientSlot)> = {
            let clients = self.clients.lock().await;
            clients
                .iter()
                .filter(|(key, _)| {
                    parse_endpoint(key)
                        .is_ok_and(|p| p.scheme == Scheme::Serial && p.target == path)
                })
                .map(|(key, slot)| (key.clone(), Arc::clone(slot)))
                .collect()
        };
        for (key, slot) in slots {
            let Some(client) = slot.lock().await.clone() else {
                continue;
            };
            let client = client.lock().await;
            if !client.is_closed() {
                return Some((key, client.server_info().clone()));
            }
        }
        None
    }

    /// Forget every client
    pub async fn clear(&self) {
        self.clients.lock().await.clear();
        debug!("🧹 Cleared connection pool");
    }

    /// Number of endpoints the pool has been asked to connect to
    pub async fn connection_count(&self) -> usize {
        self.clients.lock().await.len()
    }
}

/// The pool's key for `endpoint`. A serial endpoint is keyed in its canonical
/// spelling (the default baud left out), so `serial:///dev/ttyACM0` and the
/// same device with `?baud=115200` share one connection; two would contend for
/// the port. The key doubles as the endpoint [`live_serial`](ConnectionPool::live_serial)
/// reports.
fn pool_key(endpoint: &str) -> String {
    match parse_endpoint(endpoint) {
        Ok(p) if p.scheme == Scheme::Serial => {
            serial_endpoint(&p.target, p.baud.unwrap_or(DEFAULT_SERIAL_BAUD))
        }
        _ => endpoint.to_string(),
    }
}

impl Default for ConnectionPool {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_pool_creation() {
        let pool = ConnectionPool::new();
        assert_eq!(pool.connection_count().await, 0);
    }

    #[test]
    fn spellings_of_one_serial_port_share_a_key() {
        assert_eq!(
            pool_key("serial:///dev/ttyACM0"),
            pool_key("serial:///dev/ttyACM0?baud=115200")
        );
        assert_eq!(pool_key("serial:///dev/ttyACM0"), "serial:///dev/ttyACM0");
        assert_ne!(
            pool_key("serial:///dev/ttyACM0"),
            pool_key("serial:///dev/ttyACM0?baud=9600")
        );
        assert_eq!(pool_key("/tmp/a.sock"), "/tmp/a.sock");
    }

    #[tokio::test]
    async fn no_live_client_on_a_port_the_pool_never_opened() {
        let pool = ConnectionPool::new();
        assert!(pool.live_serial("/dev/ttyACM0").await.is_none());
    }

    #[tokio::test]
    async fn test_pool_clear() {
        let pool = ConnectionPool::new();
        pool.clear().await;
        assert_eq!(pool.connection_count().await, 0);
    }
}
