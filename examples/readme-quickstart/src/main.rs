use aimdb_core::{buffer::BufferCfg, AimDbBuilder, Name};
use aimdb_tokio_adapter::{TokioAdapter, TokioRecordRegistrarExt};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct PowerReading {
    pub power_mw: u32,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let power = Name::<PowerReading>::new("hub.power");
    let runtime = Arc::new(TokioAdapter::new()?);
    let mut builder = AimDbBuilder::new().runtime(runtime);

    builder.configure(power, |record| {
        record
            .buffer(BufferCfg::SpmcRing { capacity: 8 })
            .source(|ctx, producer| async move {
                let time = ctx.time();
                for power_mw in [326_000, 327_000, 325_000] {
                    producer.produce(PowerReading { power_mw });
                    time.sleep_secs(1).await;
                }
            })
            // The tap's reader is subscribed during build, so the ring
            // captures the first reading.
            .tap(|ctx, mut reader| async move {
                while let Ok(sample) = reader.recv().await {
                    ctx.log()
                        .info(&format!("hub.power: {} mW", sample.value.power_mw));
                }
            });
    });

    // Build the db and drive every source/tap future until shutdown.
    builder.run().await?;
    Ok(())
}
