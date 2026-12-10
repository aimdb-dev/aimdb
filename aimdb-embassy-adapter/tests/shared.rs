//! Two stages peek at a watch while its only receiver slot is in use.
#![cfg(all(feature = "embassy-sync", feature = "embassy-time"))]

use aimdb_core::{buffer::BufferCfg, AimDbBuilder, Name};
use aimdb_data_contracts::{Key, SchemaType, Shareable, ShareableExt};
use aimdb_embassy_adapter::{EmbassyAdapter, EmbassyBuffer};
use futures::{channel::oneshot, executor::block_on};
use std::sync::Arc;

aimdb_embassy_adapter::host_test_stubs!();

#[derive(Clone, Debug)]
struct State(u32);
impl SchemaType for State {
    const NAME: &'static str = "state";
}
impl Shareable for State {}

#[test]
fn shared_handles_leave_the_watch_slot_available() {
    const STATE: Key<State> = Key::new("state");
    const SAMPLE: Name<u32> = Name::new("sample");
    const EVENT: Name<u32> = Name::new("event");
    block_on(async {
        let mut b = AimDbBuilder::new().runtime(Arc::new(EmbassyAdapter::new()));
        b.configure(STATE, |r| {
            r.buffer_with_cfg(
                Box::new(EmbassyBuffer::<_, 1, 1, 1, 1>::new_watch()),
                BufferCfg::SingleLatest,
            )
            .single_writer();
        });
        let (tx, rx) = oneshot::channel();
        b.configure(SAMPLE, |r| {
            r.buffer_with_cfg(
                Box::new(EmbassyBuffer::<_, 1, 1, 1, 1>::new_watch()),
                BufferCfg::SingleLatest,
            )
            .shared(STATE)
            .source(|_, out, state| async move {
                out.produce(state.latest().unwrap().value.0);
            });
        });
        b.configure(EVENT, |r| {
            r.buffer_with_cfg(
                Box::new(EmbassyBuffer::<_, 1, 1, 1, 1>::new_watch()),
                BufferCfg::SingleLatest,
            )
            .shared(STATE)
            .tap(|_, mut reader, state| async move {
                tx.send((
                    reader.recv().await.unwrap().value,
                    state.latest().unwrap().value.0,
                ))
                .unwrap();
            });
        });
        let (db, runner) = b.build().await.unwrap();
        let mut reader = db.subscribe(STATE).unwrap();
        db.producer(STATE).unwrap().produce(State(42));
        assert_eq!(reader.recv().await.unwrap().value.0, 42);
        let mut sample = db.subscribe(SAMPLE).unwrap();
        db.produce(EVENT, 9).unwrap();
        runner.run().await;
        assert_eq!(sample.recv().await.unwrap().value, 42);
        assert_eq!(rx.await.unwrap(), (9, 42));
    });
}
