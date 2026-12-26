//! A hub that starts with the values a Zenoh storage holds, whichever version
//! of the message they were written in.
//!
//! `power@1` is in watts, `power@2` in milliwatts, with the same field name.
//! The stations use plain Zenoh and name the version in the encoding, for
//! example `application/json;power@1`. `legacy` names none, so the hub
//! declares what it sends.
//!
//! The router needs the storage manager plugin, which comes with the Zenoh
//! release's `standalone` archive.
//!
//! ```text
//! zenohd -c aimdb-zenoh-connector/examples/stored_versions.json5
//! alias run='cargo run -p aimdb-zenoh-connector --features std --example stored_versions --'
//! run station alpha 326 1
//! run station beta 326 2
//! run station gamma 326 3         # newer than the hub, which refuses it
//! run station legacy 326 none
//! run hub                         # start it last: the values are stored
//! run hub --ignore-versions       # what happens without the versions
//! ```

use std::sync::Arc;

use aimdb_core::{buffer::BufferCfg, AimDbBuilder, InboundLink, Name};
use aimdb_data_contracts::link_codecs::Json;
use aimdb_data_contracts::{
    migration_chain, ContractShape, EnvelopeLinkExt, LinkCodecBuilderExt, MigrationError,
    MigrationStep, SchemaType, VersionedInboundExt,
};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_zenoh_connector::{ZenohConnector, ZenohInboundExt, ZenohLinkExt};
use serde::{Deserialize, Serialize};

type Error = Box<dyn std::error::Error + Send + Sync>;

const ROUTER: &str = "tcp/127.0.0.1:7447";

/// `power@1`: watts.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct PowerV1 {
    power: u32,
}

/// `power@2`: milliwatts.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Power {
    power: u32,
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

struct WattsToMilliwatts;
impl MigrationStep for WattsToMilliwatts {
    type Older = PowerV1;
    type Newer = Power;
    const FROM_VERSION: u32 = 1;
    const TO_VERSION: u32 = 2;

    fn up(old: PowerV1) -> Result<Power, MigrationError> {
        let power = old.power.checked_mul(1000);
        let power = power.ok_or(MigrationError::ConversionFailed("overflow"))?;
        Ok(Power { power })
    }
    fn down(new: Power) -> Result<PowerV1, MigrationError> {
        Ok(PowerV1 {
            power: new.power / 1000,
        })
    }
}

migration_chain! {
    type Current = Power;
    steps { WattsToMilliwatts: PowerV1 => Power }
}

const ALPHA: Name<Power> = Name::new("alpha.power");
const BETA: Name<Power> = Name::new("beta.power");
const GAMMA: Name<Power> = Name::new("gamma.power");
const LEGACY: Name<Power> = Name::new("legacy.power");

async fn hub(ignore_versions: bool) -> Result<(), Error> {
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter::new()?))
        .with_connector(ZenohConnector::new(ROUTER));
    for (station, record) in [
        ("alpha", ALPHA),
        ("beta", BETA),
        ("gamma", GAMMA),
        ("legacy", LEGACY),
    ] {
        let link = InboundLink::<Power>::new(&format!("zenoh://plant/{station}/power"))
            .with_link_codec(Json)
            .with_stored_value();
        let link = match station {
            _ if ignore_versions => link,
            "legacy" => link.with_contract::<PowerV1>(),
            _ => link.with_version_in_encoding().accepts_from::<1>(),
        };
        builder.configure(record, |reg| {
            reg.buffer(BufferCfg::SingleLatest)
                .input(link)
                .tap(move |_, mut reader| async move {
                    while let Ok(sample) = reader.recv().await {
                        println!("{station:<7} {:>7} mW", sample.value.power);
                    }
                });
        });
    }
    Ok(builder.run().await?)
}

/// Sends one reading over plain Zenoh, without AimDB.
async fn station(name: &str, watts: u32, version: &str) -> Result<(), Error> {
    let (power, encoding) = match version {
        "none" => (watts, "application/json".to_owned()),
        "1" => (watts, "application/json;power@1".to_owned()),
        newer => (watts * 1000, format!("application/json;power@{newer}")),
    };
    let mut config = zenoh::Config::default();
    config.insert_json5("mode", r#""client""#)?;
    config.insert_json5("connect/endpoints", &format!(r#"["{ROUTER}"]"#))?;
    let session = zenoh::open(config).await?;
    let key = format!("plant/{name}/power");
    let payload = format!(r#"{{"power":{power}}}"#);
    println!("{key}  {encoding}  {payload}");
    session.put(key, payload).encoding(encoding).await?;
    session.close().await
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["hub"] => hub(false).await,
        ["hub", "--ignore-versions"] => hub(true).await,
        ["station", name, watts, version] => station(name, watts.parse()?, version).await,
        _ => Err("usage: hub [--ignore-versions] | station <name> <watts> <1|2|3|none>".into()),
    }
}
