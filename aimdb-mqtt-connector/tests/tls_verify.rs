//! Which brokers an `mqtts://` session trusts (`_test-tls-broker`): real TLS 1.3
//! handshakes against servers presenting different chains.
#![cfg(feature = "_test-tls-broker")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::SeedableRng as _;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384,
};
use tokio::net::TcpListener;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

mod common;
use common::{serve_stream, AfterSuback, Seen};

// Each test binary defines these exactly once.
#[defmt::global_logger]
struct HostTestLogger;
unsafe impl defmt::Logger for HostTestLogger {
    fn acquire() {}
    unsafe fn flush() {}
    unsafe fn release() {}
    unsafe fn write(_bytes: &[u8]) {}
}
#[defmt::panic_handler]
fn defmt_panic() -> ! {
    core::panic!("defmt panic in host test")
}
defmt::timestamp!("{=u64:us}", 0);

/// A certificate, its key, and the parameters to issue others from it.
struct Entity {
    params: CertificateParams,
    key: KeyPair,
    der: CertificateDer<'static>,
}

fn params(name: &str, sans: &[&str], is_ca: bool) -> CertificateParams {
    let sans: Vec<String> = sans.iter().map(|san| san.to_string()).collect();
    let mut params = CertificateParams::new(sans).expect("params");
    params.distinguished_name.push(DnType::CommonName, name);
    if is_ca {
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    }
    params
}

fn issue(params: CertificateParams, key: KeyPair, issuer: Option<&Entity>) -> Entity {
    let cert = match issuer {
        Some(by) => params.signed_by(&key, &Issuer::from_params(&by.params, &by.key)),
        None => params.self_signed(&key),
    }
    .expect("issue");
    Entity {
        der: cert.der().clone(),
        params,
        key,
    }
}

fn p256() -> KeyPair {
    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("P-256 key")
}

fn p384() -> KeyPair {
    KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).expect("P-384 key")
}

fn root(name: &str) -> Entity {
    issue(params(name, &[], true), p256(), None)
}

/// Whether a session to `mqtts://{host}` that trusts `root` reaches the broker
/// behind a server presenting `chain`, signing with `key`.
async fn connects(host: &str, root: &Entity, chain: &[&Entity], key: &KeyPair) -> bool {
    use aimdb_core::buffer::BufferCfg;
    use aimdb_core::AimDbBuilder;
    use aimdb_mqtt_connector::{MqttConnector, TlsOptions};
    use aimdb_tokio_adapter::net::TokioNet;
    use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};

    let chain = chain.iter().map(|entity| entity.der.clone()).collect();
    let key = PrivateKeyDer::try_from(key.serialize_der()).expect("server key");
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("server config");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Seen::default()));

    let refused = Arc::new(tokio::sync::Notify::new());
    let broker = {
        let (seen, refused) = (seen.clone(), refused.clone());
        async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let stream = acceptor.accept(socket).await;
                let after = AfterSuback {
                    hang_up: false,
                    push: Some(("probe", b"1")),
                };
                if let Ok(mut stream) = stream {
                    serve_stream(&mut stream, &seen, after).await;
                }
                refused.notify_one();
            }
        }
    };

    // `TlsOptions` holds `&'static mut` resources; one leak per session.
    let options = TlsOptions::new(
        Box::leak(Box::new(rand::rngs::StdRng::from_entropy())),
        Box::leak(root.der.to_vec().into_boxed_slice()),
        Box::leak(vec![0; 16_640].into_boxed_slice()),
        Box::leak(vec![0; 4_096].into_boxed_slice()),
    );
    let connector = MqttConnector::new(format!("mqtts://{host}:{port}"))
        .tls(TokioNet::tcp(), options)
        .with_client_id("tls-verify");
    let probe = aimdb_core::Name::<u64>::new("probe");
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(connector);
    builder.configure(probe, |reg| {
        reg.buffer(BufferCfg::SingleLatest)
            .link_from("mqtt://probe")
            .with_deserializer(|_ctx, _data: &[u8]| Ok(1u64))
            .finish();
    });
    let (db, runner) = builder.build().await.expect("build db");
    let mut received = db.consumer(probe).expect("probe").subscribe();

    let connected = tokio::select! {
        _ = runner.run() => panic!("the session loop returned"),
        _ = broker => unreachable!(),
        value = received.recv() => value.is_ok(),
        _ = refused.notified() => false,
        _ = tokio::time::sleep(Duration::from_secs(20)) => panic!("neither accepted nor refused"),
    };
    // A refused server must not have seen the CONNECT, which carries the password.
    assert_eq!(connected, seen.lock().unwrap().connects > 0);
    connected
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chain_through_an_intermediate_is_trusted() {
    let root = root("root");
    let ca = issue(params("ca", &[], true), p384(), Some(&root));
    let leaf = issue(params("leaf", &["localhost"], false), p256(), Some(&ca));
    assert!(connects("localhost", &root, &[&leaf, &ca], &leaf.key).await);
}

/// The shape broker.emqx.io serves: after the intermediate comes the trusted
/// root's own key and name again, signed by an older root the board lacks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cross_signed_root_at_the_end_of_the_chain_is_ignored() {
    let old = root("old root");
    let trusted = root("root");
    let key = KeyPair::try_from(trusted.key.serialize_der()).expect("same key");
    let cross = issue(params("root", &[], true), key, Some(&old));
    let ca = issue(params("ca", &[], true), p256(), Some(&trusted));
    let leaf = issue(params("leaf", &["localhost"], false), p256(), Some(&ca));
    assert!(connects("localhost", &trusted, &[&leaf, &ca, &cross], &leaf.key).await);
}

/// The holder of an ordinary certificate must not be able to issue others.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_certificate_issued_by_a_non_ca_is_refused() {
    let root = root("root");
    let someone = issue(
        params("someone", &["other.test"], false),
        p256(),
        Some(&root),
    );
    let forged = issue(
        params("forged", &["localhost"], false),
        p256(),
        Some(&someone),
    );
    assert!(!connects("localhost", &root, &[&forged, &someone], &forged.key).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_root_is_refused() {
    let leaf = issue(
        params("leaf", &["localhost"], false),
        p256(),
        Some(&root("root")),
    );
    assert!(!connects("localhost", &root("root"), &[&leaf], &leaf.key).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_certificate_for_another_host_is_refused() {
    let root = root("root");
    let leaf = issue(
        params("localhost", &["other.test"], false),
        p256(),
        Some(&root),
    );
    assert!(!connects("localhost", &root, &[&leaf], &leaf.key).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_certificate_is_refused() {
    let root = root("root");
    let mut expired = params("leaf", &["localhost"], false);
    expired.not_before = rcgen::date_time_ymd(2020, 1, 1);
    expired.not_after = rcgen::date_time_ymd(2021, 1, 1);
    let leaf = issue(expired, p256(), Some(&root));
    assert!(!connects("localhost", &root, &[&leaf], &leaf.key).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ip_address_must_be_an_ip_san() {
    let root = root("root");
    let leaf = issue(params("leaf", &["127.0.0.1"], false), p256(), Some(&root));
    assert!(connects("127.0.0.1", &root, &[&leaf], &leaf.key).await);
    let leaf = issue(
        params("127.0.0.1", &["localhost"], false),
        p256(),
        Some(&root),
    );
    assert!(!connects("127.0.0.1", &root, &[&leaf], &leaf.key).await);
}
