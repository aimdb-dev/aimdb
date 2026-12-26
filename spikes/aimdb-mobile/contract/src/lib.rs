//! The event format both projects share. This crate is byte-identical on the
//! two spike branches; agreeing on it is the job of the bonding week.

use aimdb_data_contracts::{Linkable, SchemaType};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Raw charger state: Project 1's example. The hub acknowledges these but
    /// never correlates them.
    ExternalPowerLost,
    ExternalPowerRestored,
    /// The phone's own conclusion: Project 2's summary.
    PossibleOutage,
    PossibleOutageEnded,
}

/// The only thing a phone ever shares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Linkable)]
pub struct PhoneEvent {
    pub event_id: String,
    /// Pseudonymous.
    pub household: String,
    /// Coarse, for example a postcode.
    pub area: String,
    pub kind: EventKind,
    /// Phone clock, Unix milliseconds. Set once, never rewritten on resend.
    pub observed_at_ms: u64,
}

impl SchemaType for PhoneEvent {
    const NAME: &'static str = "phone.event";
}

/// Hub to phone: the event is stored, stop resending it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Linkable)]
pub struct Ack {
    pub event_id: String,
    pub household: String,
}

impl SchemaType for Ack {
    const NAME: &'static str = "phone.ack";
}

pub fn events_topic(household: &str) -> String {
    format!("phones/{household}/events")
}

pub fn acks_topic(household: &str) -> String {
    format!("phones/{household}/acks")
}

pub const ALL_EVENTS: &str = "phones/+/events";

/// Topic levels come from user configuration, so keep `/`, `+` and `#` out.
pub fn valid_household(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
