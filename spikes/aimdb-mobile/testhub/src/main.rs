//! `testhub <broker-url>`: prints each new event as one JSON line and
//! acknowledges every copy. Just enough hub to test the SDK alone.
use aimdb_core::{buffer::BufferCfg, AimDbBuilder};
use aimdb_data_contracts::{publish, subscribe, Key};
use aimdb_mqtt_connector::{MqttConnector, MqttLinkExt};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use phone_contract::{Ack, PhoneEvent, ALL_EVENTS};
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::Arc;

const EVENTS: Key<PhoneEvent> = Key::new("hub.events");
const ACKS: Key<Ack> = Key::new("hub.acks");

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args()
        .nth(1)
        .unwrap_or("mqtt://127.0.0.1:1883".into());
    let mut builder = AimDbBuilder::new().runtime(Arc::new(TokioAdapter));
    let mqtt = builder.connect(MqttConnector::new(url));
    builder.configure(EVENTS, |reg| {
        reg.buffer(BufferCfg::SpmcRing { capacity: 256 })
            .input(subscribe(mqtt, ALL_EVENTS).with_qos(1));
    });
    builder.configure(ACKS, |reg| {
        reg.buffer(BufferCfg::SpmcRing { capacity: 256 }).output(
            publish(mqtt, "phones/unknown/acks")
                .with_topic_fn(96, |ack: &Ack, out| {
                    write!(out, "phones/{}/acks", ack.household)?;
                    Ok(true)
                })
                .with_qos(1),
        );
    });
    let (db, runner) = builder.build().await?;
    let acks = db.producer(ACKS)?;
    let mut events = db.subscribe(EVENTS)?;
    tokio::spawn(runner.run());
    let mut seen = HashSet::new();
    let mut copies = 0u32;
    loop {
        let Ok(event) = events.recv().await else {
            continue;
        };
        copies += 1;
        if seen.insert(event.value.event_id.clone()) {
            println!("{}", serde_json::to_string(&event.value)?);
        } else {
            eprintln!(
                "duplicate {} ({copies} received in total)",
                event.value.event_id
            );
        }
        acks.produce(Ack {
            event_id: event.value.event_id.clone(),
            household: event.value.household.clone(),
        });
    }
}
