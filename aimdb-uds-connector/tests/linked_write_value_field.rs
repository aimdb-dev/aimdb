//! An outbound link writes the serialized record as the write payload. A record
//! type with a field named `value` must arrive like any other: the server takes
//! the payload as the record value and never unwraps it.

use std::sync::Arc;
use std::time::Duration;

use aimdb_core::buffer::BufferCfg;
use aimdb_core::connector::SerializeError;
use aimdb_core::remote::{AimxConfig, SecurityPolicy};
use aimdb_core::session::ClientConfig;
use aimdb_core::{AimDbBuilder, Name};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_uds_connector::{UdsClient, UdsServer};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Gauge {
    id: u32,
    value: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Amount {
    id: u32,
    amount: u32,
}

const GAUGE: Name<Gauge> = Name::new("gauge");
const AMOUNT: Name<Amount> = Name::new("amount");

fn json<T: Serialize>(v: &T) -> Result<Vec<u8>, SerializeError> {
    serde_json::to_vec(v).map_err(|_| SerializeError::InvalidData)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn linked_record_with_a_value_field_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("peer.sock").to_string_lossy().into_owned();

    let mut policy = SecurityPolicy::read_write();
    policy.allow_write_key("gauge");
    policy.allow_write_key("amount");
    let mut server = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(UdsServer::from_config(
            AimxConfig::uds_default()
                .socket_path(&sock)
                .security_policy(policy),
        ));
    server.configure(GAUGE, |r| {
        r.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    server.configure(AMOUNT, |r| {
        r.buffer(BufferCfg::SingleLatest).with_remote_access();
    });
    let (server, runner) = server.build().await.unwrap();
    tokio::spawn(runner.run());

    let client = UdsClient::new(&sock).with_config(ClientConfig {
        sends_hello: false,
        ..ClientConfig::default()
    });
    let mut local = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .with_connector(client);
    local.configure(GAUGE, |r| {
        r.buffer(BufferCfg::SingleLatest)
            .link_to("uds://gauge")
            .with_serializer(|_, v: &Gauge| json(v))
            .finish();
    });
    local.configure(AMOUNT, |r| {
        r.buffer(BufferCfg::SingleLatest)
            .link_to("uds://amount")
            .with_serializer(|_, v: &Amount| json(v))
            .finish();
    });
    let (local, runner) = local.build().await.unwrap();
    tokio::spawn(runner.run());

    // Write until both arrive (the link connects asynchronously).
    let arrived = tokio::time::timeout(Duration::from_secs(5), async {
        for i in 0.. {
            local.produce(GAUGE, Gauge { id: i, value: 7 }).unwrap();
            local.produce(AMOUNT, Amount { id: i, amount: 7 }).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            let gauge = server.latest(GAUGE).unwrap();
            let amount = server.latest(AMOUNT).unwrap();
            if gauge.is_some() && amount.is_some() {
                return (gauge.unwrap().value, amount.unwrap().value);
            }
        }
        unreachable!()
    })
    .await;
    let (gauge, amount) = arrived.expect("both linked records arrive");
    assert_eq!(gauge.value, 7);
    assert_eq!(amount.amount, 7);
}
