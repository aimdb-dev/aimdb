//! # aimdb-websocket-connector
//!
//! First-class WebSocket connector for AimDB — real-time bidirectional streaming.
//!
//! Operational failures use internal typed events, forwarded through optional
//! `tracing` and `log` destinations. Their target is
//! `aimdb_websocket_connector::events`; both features forward to core.
//!
//! This crate provides two connector modes controlled by feature flags:
//!
//! - **`server`** (default) — Accepts incoming WebSocket connections via an
//!   Axum-based HTTP/WS server. Use `link_to("ws://topic")` to push data to
//!   browser clients.
//!
//! - **`client`** — Connects *out* to a remote WebSocket server (powered by
//!   `tokio-tungstenite`). Use `link_to("ws-client://host/topic")` and
//!   `link_from("ws-client://host/topic")` for direct AimDB-to-AimDB sync
//!   without an intermediary broker.
//!
//! Both modes speak **AimX** ([`aimdb_core::session::aimx`]) — the same NDJSON
//! tagged frames as the UDS/serial/TCP connectors, one frame per WS text
//! message. There is no separate WS wire protocol.
//!
//! ## Server Quick Start
//!
//! ```no_run
//! use aimdb_core::buffer::BufferCfg;
//! use aimdb_core::AimDbBuilder;
//! use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
//! use aimdb_websocket_connector::WebSocketConnector;
//! # use std::sync::Arc;
//! # #[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
//! # struct Temperature { celsius: f32 }
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! let mut builder = AimDbBuilder::new()
//!     .runtime(Arc::new(TokioAdapter::new()?))
//!     .with_connector(
//!         WebSocketConnector::new()
//!             .bind("0.0.0.0:8080")
//!             .path("/ws")
//!             .with_late_join(true),
//!     );
//! let record_1 = aimdb_core::Name::<Temperature>::new("sensors.temp.vienna");
//! builder.configure(record_1, |reg| {
//!     reg.buffer(BufferCfg::SpmcRing { capacity: 100 })
//!         .link_to("ws://sensors/temperature/vienna")
//!         .with_serializer(|_ctx, t: &Temperature| Ok(serde_json::to_vec(t).expect("serialize")))
//!         .finish();
//! });
//! let (db, runner) = builder.build().await?;
//! # Ok(())
//! # }
//! ```
//!
//! ## Client Quick Start
//!
//! ```no_run
//! use aimdb_core::buffer::BufferCfg;
//! use aimdb_core::AimDbBuilder;
//! use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
//! use aimdb_websocket_connector::WsClientConnector;
//! # use std::sync::Arc;
//! # #[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
//! # struct Temperature { celsius: f32 }
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! let mut builder = AimDbBuilder::new()
//!     .runtime(Arc::new(TokioAdapter::new()?))
//!     .with_connector(
//!         WsClientConnector::new("wss://cloud.example.com/ws"),
//!     );
//! let record_2 = aimdb_core::Name::<Temperature>::new("sensors.temp");
//! builder.configure(record_2, |reg| {
//!     reg.buffer(BufferCfg::SpmcRing { capacity: 100 })
//!         .link_to("ws-client://sensors/temp")
//!         .with_serializer(|_ctx, t: &Temperature| Ok(serde_json::to_vec(t).expect("serialize")))
//!         .finish()
//!         .link_from("ws-client://config/threshold")
//!         .with_deserializer(|_ctx, data| {
//!             serde_json::from_slice::<Temperature>(data).map_err(|e| e.to_string().into())
//!         })
//!         .finish();
//! });
//! let (db, runner) = builder.build().await?;
//! # Ok(())
//! # }
//! ```
//!
//! ## Wire Protocol
//!
//! AimX tagged frames — see [`aimdb_core::session::aimx`] for the frame set
//! (`req`/`reply`/`sub`/`subscribed`/`unsub`/`event`/`snap`/`write`/`ping`/
//! `pong`).
//!
//! ## Authentication (server only)
//!
//! See [`server::auth`] for the [`AuthHandler`] trait. The default accepts every
//! client.
//!
//! ## Browsers and other websites (server only)
//!
//! Only pages from the server itself may connect. Others are refused, because a
//! browser would let any website connect with the network access of its user.
//! If your page is served from elsewhere, or the server is behind a reverse
//! proxy, list the address of the page with
//! [`with_allowed_origins`](WebSocketConnector::with_allowed_origins).

// ════════════════════════════════════════════════════════════════════
// Server modules (feature = "server")
// ════════════════════════════════════════════════════════════════════

#[cfg(feature = "server")]
mod events;

#[cfg(feature = "server")]
pub mod server;

// ════════════════════════════════════════════════════════════════════
// Client module (feature = "client")
// ════════════════════════════════════════════════════════════════════

#[cfg(feature = "client")]
pub mod client;

// ════════════════════════════════════════════════════════════════════
// Shared session-engine glue (server and/or client)
// ════════════════════════════════════════════════════════════════════

/// WS transport adapters (`Connection`/`Dialer`) over a real WebSocket.
#[cfg(any(feature = "server", feature = "client"))]
pub mod transport;

// Real-socket integration tests live in `tests/e2e.rs` (black-box, public API).

// ════════════════════════════════════════════════════════════════════
// Public re-exports
// ════════════════════════════════════════════════════════════════════

/// The primary entry point for a WebSocket **server** connector.
///
/// This is a type alias for [`server::builder::WebSocketConnectorBuilder`].
#[cfg(feature = "server")]
pub type WebSocketConnector = server::builder::WebSocketConnectorBuilder;

#[cfg(feature = "server")]
pub use server::auth::{
    AuthError, AuthHandler, AuthRequest, ClientId, ClientInfo, NoAuth, Permissions, RecordsBits,
};
#[cfg(feature = "server")]
pub use server::client_manager::ClientManager;

/// The primary entry point for a WebSocket **client** connector.
///
/// This is a type alias for [`client::WsClientConnectorBuilder`].
#[cfg(feature = "client")]
pub type WsClientConnector = client::WsClientConnectorBuilder;

/// Canonical `record.query` result row (shared AimX vocabulary, from core).
///
/// Core's `remote` module comes in through `aimdb-core/std`, which only the
/// `server` and `client` features turn on.
#[cfg(any(feature = "server", feature = "client"))]
pub use aimdb_core::remote::QueryRecord;
