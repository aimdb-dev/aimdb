//! Regression: the reconnect backoff restarts when the broker accepts
//! `CONNECT`, not when the transport (TCP, TLS) comes up.
//!
//! A loopback broker takes every connection but refuses the login three times
//! with `Bad User Name or Password`, accepts the fourth, then drops the
//! session once the client subscribes. With jitter off the client must wait
//! 2, 4 and 8 seconds, then 2 again after the accepted login. Resetting the
//! count at transport setup would give 2, 2, 2, 2.

extern crate std;

use alloc::{string::ToString, sync::Arc, vec, vec::Vec};
use core::time::Duration;
use std::sync::Mutex;

use aimdb_core::session::{Delay, StreamDialer, TransportResult};
use aimdb_core::{InboundDispatch, OutboundRoutes, RuntimeOps};
use aimdb_tokio_adapter::net::{TokioNet, TokioTcpDialer};
use aimdb_tokio_adapter::TokioAdapter;
use mountain_mqtt::client::ConnectionSettings;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use super::manager::Settings;
use super::session::BrokerSession;
use crate::subscribe_qos::Subscription;

/// The delays the client must request: three refused logins, then a session
/// that was accepted and dropped.
const EXPECTED: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(2),
];

/// MQTT 5 CONNACK: no session present, `reason`, no properties.
fn connack(reason: u8) -> [u8; 5] {
    [0x20, 0x03, 0x00, reason, 0x00]
}

/// `Bad User Name or Password`.
const BAD_CREDENTIALS: u8 = 0x86;

/// Read one MQTT packet and return its type nibble, or `None` on EOF.
async fn read_packet<S: AsyncRead + Unpin>(s: &mut S) -> Option<u8> {
    let first = s.read_u8().await.ok()?;
    let mut len = 0usize;
    let mut shift = 0;
    loop {
        let b = s.read_u8().await.ok()?;
        len |= usize::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).await.ok()?;
    Some(first >> 4)
}

/// Serve one connection: refuse the login, or accept it and drop the
/// session once `SUBSCRIBE` arrives (proof the client handled the CONNACK).
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, accept: bool) {
    if read_packet(s).await != Some(1) {
        return; // not a CONNECT
    }
    let reason = if accept { 0x00 } else { BAD_CREDENTIALS };
    if s.write_all(&connack(reason)).await.is_err() || s.flush().await.is_err() {
        return;
    }
    if accept {
        while let Some(kind) = read_packet(s).await {
            if kind == 8 {
                break; // SUBSCRIBE
            }
        }
    }
    let _ = s.shutdown().await;
}

/// Records every reconnect delay and returns at once; longer sleeps (the
/// session's keep-alive deadlines) really wait, so they never fire here.
#[derive(Clone)]
struct RecordingDialer {
    delays: Arc<Mutex<Vec<Duration>>>,
    cap: Duration,
}

impl StreamDialer for RecordingDialer {
    type Stream = <TokioTcpDialer as StreamDialer>::Stream;

    async fn connect(&self, host: &str, port: u16) -> TransportResult<Self::Stream> {
        TokioNet::tcp().connect(host, port).await
    }
}

impl Delay for RecordingDialer {
    fn sleep(&self, d: Duration) -> impl core::future::Future<Output = ()> + Send {
        let delays = self.delays.clone();
        let cap = self.cap;
        async move {
            if d <= cap {
                delays.lock().unwrap().push(d);
                tokio::task::yield_now().await;
            } else {
                tokio::time::sleep(d).await;
            }
        }
    }
}

/// A session with one subscription and jitter off. The keep-alive is long, so
/// every session deadline sleeps far past the backoff cap.
async fn session(port: u16) -> (BrokerSession, Settings) {
    let runtime: Arc<dyn RuntimeOps> = Arc::new(TokioAdapter);
    let (db, _runner) = aimdb_core::AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .build()
        .await
        .expect("empty database");
    let settings = Settings {
        reconnection_jitter: false,
        ..Settings::from_keep_alive_secs(600)
    };
    let session = BrokerSession {
        host: "localhost".to_string(),
        port,
        topics: vec![Subscription {
            filter: "t".to_string(),
            qos: 0,
        }],
        connection_settings: ConnectionSettings::authenticated("backoff-probe", "u", b"p"),
        settings,
        inbound: InboundDispatch::new(&db, "mqtt", &crate::MqttGrammar).expect("no links"),
        outbound: OutboundRoutes::new(&db, "mqtt").expect("no links"),
        opts: Vec::new(),
        write_buffer: 1024,
        clock: runtime.new_clock(),
        runtime,
    };
    (session, settings)
}

/// Drive `manager` until four delays are recorded, then return them.
async fn first_four_delays<F: core::future::Future>(
    manager: F,
    delays: &Mutex<Vec<Duration>>,
) -> Vec<Duration> {
    let done = async {
        loop {
            if delays.lock().unwrap().len() >= EXPECTED.len() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        _ = manager => panic!("the reconnect loop returned"),
        () = done => {}
        () = tokio::time::sleep(Duration::from_secs(20)) => panic!("timed out: {:?}", delays.lock().unwrap()),
    }
    delays.lock().unwrap()[..EXPECTED.len()].to_vec()
}

#[tokio::test]
async fn a_refused_login_keeps_backing_off_over_tcp() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for attempt in 1.. {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            serve(&mut socket, attempt == 4).await;
        }
    });

    let (session, settings) = session(port).await;
    let delays = Arc::new(Mutex::new(Vec::new()));
    let dialer = RecordingDialer {
        delays: delays.clone(),
        cap: settings.reconnection_delay_max,
    };
    let manager = super::session::run_sessions(dialer, session);
    assert_eq!(first_four_delays(manager, &delays).await, EXPECTED);
}

#[cfg(feature = "embedded-tls")]
#[tokio::test]
async fn a_refused_login_keeps_backing_off_over_tls() {
    use rand::SeedableRng as _;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::TlsAcceptor;

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("self-signed certificate");
    let der = cert.cert.der().to_vec();
    let key = PrivateKeyDer::try_from(cert.signing_key.serialize_der()).expect("server key");
    let ca_der: &'static [u8] = alloc::boxed::Box::leak(der.clone().into_boxed_slice());
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(der)], key)
        .expect("server config");
    let acceptor = TlsAcceptor::from(Arc::new(server_config));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for attempt in 1.. {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut stream) = acceptor.accept(socket).await else {
                continue;
            };
            serve(&mut stream, attempt == 4).await;
        }
    });

    let rng: &'static mut (dyn embedded_tls::CryptoRngCore + Send) =
        alloc::boxed::Box::leak(alloc::boxed::Box::new(rand::rngs::StdRng::seed_from_u64(7)));
    let read_buf: &'static mut [u8] = alloc::boxed::Box::leak(vec![0u8; 16_640].into_boxed_slice());
    let write_buf: &'static mut [u8] = alloc::boxed::Box::leak(vec![0u8; 4_096].into_boxed_slice());
    let options = super::tls::TlsOptions::new(rng, ca_der, read_buf, write_buf);

    let (session, settings) = session(port).await;
    let delays = Arc::new(Mutex::new(Vec::new()));
    let dialer = RecordingDialer {
        delays: delays.clone(),
        cap: settings.reconnection_delay_max,
    };
    let manager = super::tls::run_tls(dialer.clone(), options, session, dialer);
    assert_eq!(first_four_delays(manager, &delays).await, EXPECTED);
}
