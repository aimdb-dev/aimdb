//! `#[derive(Shareable)]` emits `impl Shareable for T {}`, with the type's
//! generics. Under `tests/` because the derive emits absolute
//! `::aimdb_data_contracts::...` paths (see `linkable_derive.rs`).

#![cfg(feature = "shareable")]

use core::marker::PhantomData;

use aimdb_data_contracts::{SchemaType, Shareable};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Shareable)]
enum SysState {
    Priming,
    Ready,
}

impl SchemaType for SysState {
    const NAME: &'static str = "sys_state";
}

/// A generic contract: the derive carries its parameters and bounds.
#[derive(Clone, Debug, Shareable)]
struct Setpoint<U: Clone + 'static> {
    value: f32,
    _unit: PhantomData<U>,
}

impl<U: Clone + 'static> SchemaType for Setpoint<U> {
    const NAME: &'static str = "setpoint";
}

#[derive(Clone, Debug)]
struct Celsius;

fn shareable<T: Shareable>() -> &'static str {
    T::NAME
}

#[test]
fn derives_the_marker() {
    assert_eq!(shareable::<SysState>(), "sys_state");
    assert_ne!(SysState::Priming, SysState::Ready);
}

#[test]
fn derives_the_marker_for_a_generic_type() {
    assert_eq!(shareable::<Setpoint<Celsius>>(), "setpoint");
    let s = Setpoint::<Celsius> {
        value: 21.5,
        _unit: PhantomData,
    };
    assert_eq!(s.value, 21.5);
}
