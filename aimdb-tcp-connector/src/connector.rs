//! Runtime-neutral TCP client and server sugar.
//!
//! Both are generic over core's [`StreamDialer`] / [`StreamListener`], so the
//! socket comes from an adapter and this crate contributes only the
//! length-prefix [`LengthFramer`](crate::framing::LengthFramer), bounded by a
//! [`LengthFramers`] factory so the cap stays settable.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::future::Future;
use core::pin::Pin;

use aimdb_core::connector::ConnectorBuilder;
use aimdb_core::remote::{AimxConfig, SecurityPolicy};
use aimdb_core::session::aimx::{AimxCodec, AimxDispatch};
use aimdb_core::session::{
    ClientConfig, Dispatch, FramingDialer, FramingListener, OneShot, SessionClientConnector,
    SessionConfig, SessionLimits, SessionServerConnector, StreamDialer, StreamListener,
};
use aimdb_core::{AimDb, DbError, DbResult};

// The `host:port` grammar lives in core: `aimdb-client` resolves `tcp://`
// URLs whether or not this crate is compiled in, so both need it and
// neither can depend on the other. Re-exported here as the crate's own API.
pub use aimdb_core::session::{split_host_port, split_host_port_opt, EndpointError};

use crate::framing::{LengthFramers, DEFAULT_MAX_FRAME};
use crate::DEFAULT_SCHEME;

type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
type BuildFuture<'a> = Pin<Box<dyn Future<Output = DbResult<Vec<BoxFuture>>> + Send + 'a>>;

/// Per-`read` chunk handed to the byte stream.
pub const READ_CHUNK: usize = 1024;
/// Per-`write_all` chunk.
pub const WRITE_CHUNK: usize = 1024;

/// The dialer half, framed.
pub type TcpFramingDialer<D> = FramingDialer<D, LengthFramers, READ_CHUNK, WRITE_CHUNK>;
/// The listener half, framed.
pub type TcpFramingListener<L> = FramingListener<L, LengthFramers, READ_CHUNK, WRITE_CHUNK>;

/// Port used when an endpoint names only a host.
pub const DEFAULT_PORT: u16 = 7001;

/// Frame an adapter's dialer for a `host:port` endpoint.
///
/// The split-then-dial sugar every caller wants; use [`framed_dialer`] directly
/// when host and port are already separate.
pub fn framed_dialer_at<D: StreamDialer>(
    dialer: D,
    endpoint: &str,
) -> Result<TcpFramingDialer<D>, EndpointError> {
    let (host, port) = split_host_port(endpoint, DEFAULT_PORT)?;
    Ok(framed_dialer(dialer, host, port))
}

/// Frame an adapter's dialer for `host:port` with length-prefix framing,
/// bounded by [`DEFAULT_MAX_FRAME`].
pub fn framed_dialer<D: StreamDialer>(
    dialer: D,
    host: impl Into<String>,
    port: u16,
) -> TcpFramingDialer<D> {
    framed_dialer_bounded(dialer, host, port, DEFAULT_MAX_FRAME)
}

/// As [`framed_dialer`], capping an inbound frame at `max_frame` payload bytes.
pub fn framed_dialer_bounded<D: StreamDialer>(
    dialer: D,
    host: impl Into<String>,
    port: u16,
    max_frame: usize,
) -> TcpFramingDialer<D> {
    FramingDialer::new(dialer, LengthFramers::new(max_frame), host, port)
}

/// Frame an adapter's listener with length-prefix framing, bounded by
/// [`DEFAULT_MAX_FRAME`].
pub fn framed_listener<L: StreamListener>(listener: L) -> TcpFramingListener<L> {
    framed_listener_bounded(listener, DEFAULT_MAX_FRAME)
}

/// As [`framed_listener`], capping an inbound frame at `max_frame` payload bytes.
pub fn framed_listener_bounded<L: StreamListener>(
    listener: L,
    max_frame: usize,
) -> TcpFramingListener<L> {
    FramingListener::new(listener, LengthFramers::new(max_frame))
}

/// How long a [`TcpClient`] waits without hearing from the server before it
/// pings it, in ms. After two unanswered pings and one more window it redials,
/// so a peer that vanished without closing the socket (a reset board, a pulled
/// cable) is noticed after about 6 s.
pub const TCP_KEEPALIVE_MS: u64 = 2_000;

/// Constructs a TCP session client connector over an adapter's dialer.
pub struct TcpClient;

impl TcpClient {
    /// Mirror records to and from an AimX peer at `host:port`.
    ///
    /// `dialer` comes from an adapter (`TokioNet::tcp()`, `EmbassyNet::tcp(..)`),
    /// which also resolves the host.
    ///
    /// The client pings a silent peer every [`TCP_KEEPALIVE_MS`] and redials when
    /// it stops answering. `.with_config(...)` replaces the whole config: set
    /// `keepalive_interval` there to keep this, because `ClientConfig::default()`
    /// leaves it off and a mirror that only listens then never notices that its
    /// peer restarted.
    #[allow(clippy::new_ret_no_self)]
    pub fn new<D: StreamDialer>(
        dialer: D,
        host: impl Into<String>,
        port: u16,
    ) -> SessionClientConnector<TcpFramingDialer<D>, AimxCodec> {
        Self::bounded(dialer, host, port, DEFAULT_MAX_FRAME)
    }

    /// As [`new`](Self::new), capping an inbound frame at `max_frame` payload
    /// bytes rather than [`DEFAULT_MAX_FRAME`].
    pub fn bounded<D: StreamDialer>(
        dialer: D,
        host: impl Into<String>,
        port: u16,
        max_frame: usize,
    ) -> SessionClientConnector<TcpFramingDialer<D>, AimxCodec> {
        SessionClientConnector::new(
            framed_dialer_bounded(dialer, host, port, max_frame),
            AimxCodec,
        )
        .scheme(DEFAULT_SCHEME)
        .with_config(ClientConfig {
            keepalive_interval: Some(TCP_KEEPALIVE_MS),
            ..ClientConfig::default()
        })
    }
}

/// Accepts AimX connections over an adapter's TCP listener.
///
/// The listener is moved in, so it is taken once at `build`; a second `build`
/// fails rather than silently serving nothing.
pub struct TcpServer<L> {
    listener: OneShot<L>,
    config: AimxConfig,
    scheme: String,
    max_frame: usize,
}

impl<L> TcpServer<L> {
    /// Serve AimX on an already-bound listener.
    ///
    /// Prefer loopback bind addresses unless the deployment provides its own
    /// network-layer protection.
    pub fn new(listener: L) -> Self {
        Self {
            listener: OneShot::new(listener),
            config: AimxConfig::uds_default(),
            scheme: DEFAULT_SCHEME.to_string(),
            max_frame: DEFAULT_MAX_FRAME,
        }
    }

    /// Cap an inbound frame at `max_frame` payload bytes.
    ///
    /// The default is [`DEFAULT_MAX_FRAME`]. Lower it on a memory-constrained
    /// target, or on a port reachable by peers you do not control: it bounds
    /// what one connection can make the receiver buffer.
    pub fn max_frame(mut self, max_frame: usize) -> Self {
        self.max_frame = max_frame;
        self
    }

    /// Use a prepared [`AimxConfig`] for limits and security policy.
    pub fn with_config(mut self, config: AimxConfig) -> Self {
        self.config = config;
        self
    }

    /// Set the security policy.
    pub fn security_policy(mut self, policy: SecurityPolicy) -> Self {
        self.config = self.config.security_policy(policy);
        self
    }

    /// Maximum concurrently served connections.
    pub fn max_connections(mut self, max: usize) -> Self {
        self.config = self.config.max_connections(max);
        self
    }

    /// Maximum live subscriptions per connection.
    pub fn max_subs_per_connection(mut self, max: usize) -> Self {
        self.config = self.config.max_subs_per_connection(max);
        self
    }

    /// Subscription updates a connection may hold for a slow client (default
    /// 256). Each connection allocates all of them when it opens, about 14 KB on
    /// a 32-bit target by default, so lower it on a device with a small heap.
    pub fn event_queue(mut self, updates: usize) -> Self {
        self.config = self.config.event_queue(updates);
        self
    }

    /// Override the scheme this connector registers.
    pub fn scheme(mut self, scheme: impl Into<String>) -> Self {
        self.scheme = scheme.into();
        self
    }
}

impl<L> ConnectorBuilder for TcpServer<L>
where
    L: StreamListener + Send + 'static,
    L::Stream: 'static,
{
    fn build<'a>(&'a self, db: &'a AimDb) -> BuildFuture<'a> {
        let config = self.config.clone();
        let scheme = self.scheme.clone();
        Box::pin(async move {
            // Taken on first poll, not at call time: a `build()` future dropped
            // before it is polled must leave the listener where it was, or a
            // later build fails having never served anything.
            let listener = self
                .listener
                .take()
                .ok_or_else(|| DbError::InvalidOperation {
                    operation: "TcpServer::build".to_string(),
                    reason: "the moved-in listener was already taken; build() ran twice"
                        .to_string(),
                })?;
            let session_config = SessionConfig {
                limits: SessionLimits {
                    max_connections: config.max_connections,
                    max_subs_per_connection: config.max_subs_per_connection,
                    event_queue: config.event_queue,
                },
                reads_hello: false,
                acks_subscribe: false,
                reports_session: false,
            };
            let framed = OneShot::new(framed_listener_bounded(listener, self.max_frame));
            let dispatch_config = config;
            let connector = SessionServerConnector::new(
                move || {
                    framed.take().ok_or_else(|| DbError::InvalidOperation {
                        operation: "TcpServer::build".to_string(),
                        reason: "the moved-in listener was already taken".to_string(),
                    })
                },
                AimxCodec,
                move |db: &AimDb| -> Arc<dyn Dispatch> {
                    crate::apply_writable(db, &dispatch_config);
                    Arc::new(AimxDispatch::new(
                        Arc::new(db.clone()),
                        dispatch_config.clone(),
                    ))
                },
                session_config,
            )
            .scheme(scheme);
            connector.build(db).await
        })
    }

    fn scheme(&self) -> &str {
        &self.scheme
    }

    fn writable_keys(&self) -> Vec<String> {
        self.config.security_policy.writable_records()
    }
}
