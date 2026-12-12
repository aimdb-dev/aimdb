//! Run each node in the same private directory. AimX is read-only.
//! Unix datagrams carry the demo data independently of the observer.
use aimdb_core::{
    buffer::BufferCfg,
    remote::{AimxConfig, SecurityPolicy},
    AimDbBuilder,
};
use aimdb_data_contracts::{Key, MigrationError, MigrationStep, SchemaType};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use aimdb_uds_connector::UdsServer;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::net::UnixDatagram;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Watts {
    sample: u64,
    watts: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Milliwatts {
    sample: u64,
    milliwatts: u32,
}
impl SchemaType for Watts {
    const NAME: &'static str = "power_reading";
    const VERSION: u32 = 1;
}
impl SchemaType for Milliwatts {
    const NAME: &'static str = "power_reading";
    const VERSION: u32 = 2;
}

struct Upgrade;
impl MigrationStep for Upgrade {
    type Older = Watts;
    type Newer = Milliwatts;
    const FROM_VERSION: u32 = 1;
    const TO_VERSION: u32 = 2;
    fn up(v: Watts) -> Result<Milliwatts, MigrationError> {
        Ok(Milliwatts {
            sample: v.sample,
            milliwatts: v
                .watts
                .checked_mul(1000)
                .ok_or(MigrationError::ConversionFailed("power overflow"))?,
        })
    }
    fn down(v: Milliwatts) -> Result<Watts, MigrationError> {
        if v.milliwatts % 1000 != 0 {
            return Err(MigrationError::ConversionFailed("fractional watts"));
        }
        Ok(Watts {
            sample: v.sample,
            watts: v.milliwatts / 1000,
        })
    }
}

#[derive(Serialize, Deserialize)]
enum Frame {
    V1(Watts),
    V2(Milliwatts),
}
const OLD: Key<Watts> = Key::new("power");
const NEW: Key<Milliwatts> = Key::new("power");
const OUTPUT: [Key<Milliwatts>; 3] = [Key::new("alpha"), Key::new("beta"), Key::new("gamma")];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("expected hub, alpha, beta or gamma")?;
    let index = match name.as_str() {
        "alpha" => 0,
        "beta" => 1,
        "gamma" => 2,
        "hub" => 3,
        _ => return Err("unknown node".into()),
    };
    let old = match args.next().as_deref() {
        Some("1") => true,
        Some("2") => false,
        None if index == 3 => false,
        _ => return Err("expected version 1 or 2".into()),
    };
    let cfg = AimxConfig::uds_default()
        .socket_path(
            std::env::current_dir()?
                .join(format!("{name}.sock"))
                .to_string_lossy(),
        )
        .security_policy(SecurityPolicy::read_only());
    let mut builder = AimDbBuilder::new()
        .runtime(Arc::new(TokioAdapter))
        .instance_name(name)
        .with_connector(UdsServer::from_config(cfg));
    if index == 3 {
        for key in OUTPUT {
            builder.configure(key, |r| {
                r.buffer(BufferCfg::SingleLatest).with_remote_access();
            });
        }
    } else if old {
        builder.configure(OLD, |r| {
            r.buffer(BufferCfg::SingleLatest).with_remote_access();
        });
    } else {
        builder.configure(NEW, |r| {
            r.buffer(BufferCfg::SingleLatest).with_remote_access();
        });
    }
    let (db, runner) = builder.build().await?;
    tokio::spawn(runner.run());
    if index == 3 {
        let bus = UnixDatagram::bind("readings")?;
        let mut buf = [0; 1024];
        loop {
            let n = bus.recv(&mut buf).await?;
            let Ok((i, frame)) = serde_json::from_slice::<(usize, Frame)>(&buf[..n]) else {
                continue;
            };
            let Some(&key) = OUTPUT.get(i) else { continue };
            let value = match frame {
                Frame::V1(v) => Upgrade::up(v).map_err(|e| e.to_string())?,
                Frame::V2(v) => v,
            };
            db.produce(key, value)?;
        }
    }
    let bus = UnixDatagram::unbound()?;
    let watts = [420, 315, 280][index];
    loop {
        let sample = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        let frame = if old {
            let reading = Watts { sample, watts };
            db.produce(OLD, reading.clone())?;
            Frame::V1(reading)
        } else {
            let reading = Milliwatts {
                sample,
                milliwatts: watts * 1000,
            };
            db.produce(NEW, reading.clone())?;
            Frame::V2(reading)
        };
        bus.send_to(&serde_json::to_vec(&(index, frame))?, "readings")
            .await?;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}
