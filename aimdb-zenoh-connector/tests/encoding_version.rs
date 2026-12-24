//! `with_version_in_encoding` and `with_stored_value` against a real Zenoh
//! router, in-process. A plain `zenoh` session is the remote side; its
//! queryable stands in for a storage.

#![cfg(feature = "std")]

use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::{AimDb, AimDbBuilder, EnvelopeCarrier, InboundLink, Name, OutboundLink};
use aimdb_data_contracts::link_codecs::Json;
use aimdb_data_contracts::{
    migration_chain, ContractShape, EnvelopeLinkExt, LinkCodecBuilderExt, MigrationError,
    MigrationStep, SchemaType, VersionedInboundExt, VersionedOutboundExt,
};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_zenoh_connector::{ZenohConnector, ZenohInboundExt, ZenohLinkExt};
use serde::{Deserialize, Serialize};
use zenoh::sample::Sample;
use zenoh::Session;

const WAIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PowerV1 {
    value: u32,
}
/// The same layout as version 1, in milliwatts.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Power {
    value: u32,
}
impl SchemaType for PowerV1 {
    const NAME: &'static str = "power";
}
impl SchemaType for Power {
    const NAME: &'static str = "power";
    const VERSION: u32 = 2;
}
impl ContractShape for PowerV1 {}
impl ContractShape for Power {}
struct ToMilliwatts;
impl MigrationStep for ToMilliwatts {
    type Older = PowerV1;
    type Newer = Power;
    const FROM_VERSION: u32 = 1;
    const TO_VERSION: u32 = 2;
    fn up(old: PowerV1) -> Result<Power, MigrationError> {
        Ok(Power {
            value: old.value * 1000,
        })
    }
    fn down(new: Power) -> Result<PowerV1, MigrationError> {
        Ok(PowerV1 {
            value: new.value / 1000,
        })
    }
}
migration_chain! {
    type Current = Power;
    steps { ToMilliwatts: PowerV1 => Power }
}

fn config(mode: &str, field: &str, endpoint: &str) -> zenoh::Config {
    let mut config = zenoh::Config::default();
    for (key, value) in [
        ("mode", format!(r#""{mode}""#)),
        ("scouting/multicast/enabled", "false".into()),
        (field, format!(r#"["{endpoint}"]"#)),
    ] {
        config.insert_json5(key, &value).unwrap();
    }
    config
}

struct Net {
    endpoint: String,
    _router: Session,
    remote: Session,
}

impl Net {
    async fn new() -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let endpoint = format!("tcp/127.0.0.1:{port}");
        let router = zenoh::open(config("router", "listen/endpoints", &endpoint));
        let router = router.await.unwrap();
        let remote = zenoh::open(config("client", "connect/endpoints", &endpoint));
        Self {
            remote: remote.await.unwrap(),
            endpoint,
            _router: router,
        }
    }

    fn builder(&self) -> AimDbBuilder {
        let config = config("client", "connect/endpoints", &self.endpoint);
        AimDbBuilder::new()
            .runtime(Arc::new(TokioAdapter::new().unwrap()))
            .with_connector(ZenohConnector::new(&self.endpoint).with_zenoh_config(config))
    }

    async fn put(&self, key: &str, payload: impl Into<Vec<u8>>, encoding: &str) {
        let put = self.remote.put(key, payload.into());
        put.encoding(encoding).await.unwrap();
    }
}

type Seen = Arc<Mutex<Vec<u32>>>;

/// A record that receives from `link`, and every value it took.
async fn hub(net: &Net, link: InboundLink<Power>) -> Seen {
    let seen = Seen::default();
    let values = seen.clone();
    let mut builder = net.builder();
    builder.configure(Name::<Power>::new("in"), |reg| {
        reg.buffer(BufferCfg::SpmcRing { capacity: 64 })
            .input(link)
            .tap(move |_, mut reader| async move {
                while let Ok(sample) = reader.recv().await {
                    values.lock().unwrap().push(sample.value.value);
                }
            });
    });
    let (_db, runner) = builder.build().await.expect("build");
    tokio::spawn(runner.run());
    seen
}

async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until the remote side has a subscriber on `key`.
async fn subscribed(net: &Net, key: &'static str) {
    let publisher = net.remote.declare_publisher(key).await.unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while !publisher.matching_status().await.unwrap().matching() {
        assert!(tokio::time::Instant::now() < deadline, "no subscriber");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn versioned(url: &str) -> InboundLink<Power> {
    InboundLink::new(url)
        .with_link_codec(Json)
        .with_version_in_encoding()
        .accepts_from::<1>()
}

async fn first_sent(link: impl Fn(&str) -> OutboundLink<Power>) -> Sample {
    let net = Net::new().await;
    let subscriber = net.remote.declare_subscriber("t/**").await.unwrap();
    let mut builder = net.builder();
    builder.configure(Name::<Power>::new("out"), |reg| {
        reg.buffer(BufferCfg::SingleLatest)
            .output(link("zenoh://t/power"));
    });
    let (db, runner): (AimDb, _) = builder.build().await.expect("build");
    tokio::spawn(runner.run());
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        db.produce(Name::<Power>::new("out"), Power { value: 326_000 })
            .unwrap();
        let sample = tokio::time::timeout(Duration::from_millis(200), subscriber.recv_async());
        if let Ok(Ok(sample)) = sample.await {
            return sample;
        }
        assert!(tokio::time::Instant::now() < deadline, "nothing sent");
    }
}

fn text(sample: &Sample) -> String {
    String::from_utf8(sample.payload().to_bytes().into_owned()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outbound_link_names_its_version_and_sends_the_bare_value() {
    let current = |url: &str| {
        OutboundLink::new(url)
            .with_link_codec(Json)
            .with_version_in_encoding()
    };
    let sample = first_sent(current).await;
    assert_eq!(sample.encoding().to_string(), "application/json;power@2");
    assert_eq!(text(&sample), r#"{"value":326000}"#);

    let sample = first_sent(|url| current(url).sends_as::<1>()).await;
    assert_eq!(sample.encoding().to_string(), "application/json;power@1");
    assert_eq!(text(&sample), r#"{"value":326}"#);

    // A written key takes the other publish path.
    let written = |url: &str| {
        current(url).with_topic_fn(16, |v: &Power, out| {
            use core::fmt::Write;
            write!(out, "t/{}", v.value)?;
            Ok(true)
        })
    };
    let sample = first_sent(written).await;
    assert_eq!(sample.key_expr().as_str(), "t/326000");
    assert_eq!(sample.encoding().to_string(), "application/json;power@2");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_links_send_what_they_sent_before() {
    let sample = first_sent(|url| OutboundLink::new(url).with_link_codec(Json)).await;
    assert_eq!(sample.encoding(), &zenoh::bytes::Encoding::default());
    assert_eq!(text(&sample), r#"{"value":326000}"#);

    let inline = |url: &str| {
        let link = OutboundLink::new(url).with_link_codec(Json);
        link.with_envelope(EnvelopeCarrier::Inline)
    };
    let sample = first_sent(inline).await;
    assert_eq!(sample.encoding(), &zenoh::bytes::Encoding::default());
    assert_eq!(sample.payload().to_bytes()[0], 0xA1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inbound_link_converts_known_versions_and_refuses_the_rest() {
    let net = Net::new().await;
    let seen = hub(&net, versioned("zenoh://t/{station}")).await;
    subscribed(&net, "t/a").await;
    let value = |n: u32| format!(r#"{{"value":{n}}}"#);
    // Refused: no version, a newer one, another contract, codec or media type.
    for encoding in [
        "zenoh/bytes",
        "application/json",
        "application/json;power@3",
        "application/json;power@0",
        "application/json;voltage@2",
        "application/postcard;power@2",
        "application/cbor;power@2",
    ] {
        net.put("t/a", value(1), encoding).await;
    }
    net.put("t/a", value(326), "application/json;power@1").await;
    net.put("t/b", value(315_000), "application/json;power@2")
        .await;
    // An AimDB peer that still sends the header in the payload.
    let framed = {
        use aimdb_core::envelope::{name_id, ContractRef, HeaderWriter, PayloadCodec};
        let mut header = [0; 32];
        let len = HeaderWriter::new(&mut header)
            .contract(ContractRef::new(name_id("power"), 1, None))
            .codec(PayloadCodec::Json)
            .finish()
            .unwrap();
        [&header[..len], value(5).as_bytes()].concat()
    };
    net.put("t/a", framed, "zenoh/bytes").await;
    eventually("three values", || seen.lock().unwrap().len() >= 3).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(*seen.lock().unwrap(), [326_000, 315_000, 5000]);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_accepts_from_only_the_current_version_is_taken() {
    let net = Net::new().await;
    let link = InboundLink::new("zenoh://t/a")
        .with_link_codec(Json)
        .with_version_in_encoding();
    let seen = hub(&net, link).await;
    subscribed(&net, "t/a").await;
    net.put("t/a", r#"{"value":1}"#, "application/json;power@1")
        .await;
    net.put("t/a", r#"{"value":7}"#, "application/json;power@2")
        .await;
    eventually("a value", || !seen.lock().unwrap().is_empty()).await;
    assert_eq!(*seen.lock().unwrap(), [7]);
}

/// Answers every query on `t/**` with a version 1 reading of 326 W, after
/// `before` has run.
async fn storage<F: std::future::Future<Output = ()> + Send>(
    net: &Net,
    before: impl Fn() -> F + Send + 'static,
) -> Arc<Mutex<u32>> {
    let queries = Arc::new(Mutex::new(0));
    let count = queries.clone();
    let queryable = net.remote.declare_queryable("t/**").await.unwrap();
    tokio::spawn(async move {
        while let Ok(query) = queryable.recv_async().await {
            *count.lock().unwrap() += 1;
            before().await;
            let reply = query.reply("t/a", r#"{"value":326}"#);
            reply.encoding("application/json;power@1").await.unwrap();
        }
    });
    queries
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_starts_with_the_stored_value() {
    let net = Net::new().await;
    storage(&net, || async {}).await;
    let seen = hub(&net, versioned("zenoh://t/*").with_stored_value()).await;
    eventually("the stored value", || !seen.lock().unwrap().is_empty()).await;
    net.put("t/a", r#"{"value":7}"#, "application/json;power@2")
        .await;
    eventually("the live value", || seen.lock().unwrap().len() == 2).await;
    assert_eq!(*seen.lock().unwrap(), [326_000, 7]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_value_does_not_replace_a_newer_live_one() {
    let net = Net::new().await;
    let remote = net.remote.clone();
    let queries = storage(&net, move || {
        let remote = remote.clone();
        async move {
            let put = remote.put("t/a", r#"{"value":7}"#);
            put.encoding("application/json;power@2").await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await;
    let seen = hub(&net, versioned("zenoh://t/*").with_stored_value()).await;
    eventually("the live value", || !seen.lock().unwrap().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(*queries.lock().unwrap(), 1);
    assert_eq!(*seen.lock().unwrap(), [7]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_links_that_ask_query_the_storage() {
    let net = Net::new().await;
    let queries = storage(&net, || async {}).await;
    let seen = hub(&net, versioned("zenoh://t/*")).await;
    subscribed(&net, "t/a").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(*queries.lock().unwrap(), 0);
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_storage_does_not_hold_up_publishing() {
    let net = Net::new().await;
    storage(&net, std::future::pending).await;
    let subscriber = net.remote.declare_subscriber("out").await.unwrap();
    let mut builder = net.builder();
    builder.configure(Name::<Power>::new("both"), |reg| {
        reg.buffer(BufferCfg::SingleLatest)
            .input(versioned("zenoh://t/a").with_stored_value())
            .output(OutboundLink::new("zenoh://out").with_link_codec(Json));
    });
    let (_db, runner) = builder.build().await.expect("build");
    tokio::spawn(runner.run());
    subscribed(&net, "t/a").await;
    net.put("t/a", r#"{"value":7}"#, "application/json;power@2")
        .await;
    let sent = tokio::time::timeout(Duration::from_secs(3), subscriber.recv_async());
    assert_eq!(
        text(&sent.await.expect("held up").unwrap()),
        r#"{"value":7}"#
    );
}

async fn build_error(links: Vec<InboundLink<Power>>) -> String {
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter::new().unwrap()))
        .with_connector(ZenohConnector::new("tcp/127.0.0.1:1"));
    for (i, link) in links.into_iter().enumerate() {
        let name = ["r0", "r1"][i];
        builder.configure(Name::<Power>::new(name), |reg| {
            reg.buffer(BufferCfg::SingleLatest).input(link);
        });
    }
    match builder.build().await {
        Ok(_) => String::new(),
        Err(e) => e.to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn contradictory_links_fail_the_build() {
    let plain = |url: &str| InboundLink::new(url).with_link_codec(Json);
    for other in [
        plain("zenoh://t/a"),
        versioned("zenoh://t/a").with_stored_value(),
    ] {
        let error = build_error(vec![versioned("zenoh://t/*"), other]).await;
        assert!(error.contains("can receive the same sample"), "{error}");
    }
    let apart = build_error(vec![versioned("zenoh://t/*"), plain("zenoh://u/a")]);
    assert_eq!(apart.await, "");
    let bound = versioned("zenoh://t/a").with_envelope(EnvelopeCarrier::Bound);
    assert_ne!(build_error(vec![bound]).await, "");
    let bound = plain("zenoh://t/a")
        .with_version_in_encoding()
        .with_envelope(EnvelopeCarrier::Bound);
    let error = build_error(vec![bound]).await;
    assert!(error.contains("bound envelope"), "{error}");
    let custom = InboundLink::new("zenoh://t/a")
        .with_deserializer(|_, _| Ok(Power { value: 0 }))
        .with_version_in_encoding();
    assert_ne!(build_error(vec![custom]).await, "");
}
