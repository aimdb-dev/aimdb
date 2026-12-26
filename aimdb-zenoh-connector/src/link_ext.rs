//! ROS 2 QoS overrides over core's generic link builders.
//!
//! ```rust,ignore
//! reg.link_to("ros2://cell4/temperature")
//!     .with_link_codec(link_codecs::Default)
//!     .with_depth(1)
//!     .with_reliability(Reliability::BestEffort)
//!     .finish();
//! ```

use std::string::ToString;

use aimdb_core::{EnvelopeCarrier, InboundLinkBuilder, OutboundLinkBuilder};
use aimdb_data_contracts::{EnvelopeLinkExt, MigrationChain};
use core::fmt::Debug;

use crate::native::STORED_KEY;
use crate::ros2::{DEPTH_KEY, RELIABILITY_KEY};
use crate::wire_version::CONTRACT_KEY;
use crate::Reliability;

/// The QoS a `ros2://` link advertises, beyond the rmw default profile
/// (`KEEP_LAST` 10, `RELIABLE`, `VOLATILE`).
pub trait Ros2LinkExt: Sized {
    /// `KEEP_LAST` with this depth (at least 1).
    fn with_depth(self, depth: u32) -> Self;

    /// The advertised reliability. The token carries it; this connector
    /// sends over Zenoh's default reliable path either way.
    fn with_reliability(self, reliability: Reliability) -> Self;
}

impl<T, R> Ros2LinkExt for OutboundLinkBuilder<T, R>
where
    T: Send + Sync + 'static + Debug + Clone,
{
    fn with_depth(self, depth: u32) -> Self {
        self.with_config(DEPTH_KEY, &depth.to_string())
    }

    fn with_reliability(self, reliability: Reliability) -> Self {
        self.with_config(RELIABILITY_KEY, reliability.as_str())
    }
}

impl<T, R> Ros2LinkExt for InboundLinkBuilder<T, R>
where
    T: Send + Sync + 'static + Debug + Clone,
{
    fn with_depth(self, depth: u32) -> Self {
        self.with_config(DEPTH_KEY, &depth.to_string())
    }

    fn with_reliability(self, reliability: Reliability) -> Self {
        self.with_config(RELIABILITY_KEY, reliability.as_str())
    }
}

/// Options of a `zenoh://` link to or from a versioned contract.
pub trait ZenohLinkExt: Sized {
    /// Carries the contract's name and version in the Zenoh encoding, for
    /// example `application/postcard;power@2`, and the bare value as payload.
    ///
    /// Any Zenoh peer can read or write such an encoding, and Zenoh storages
    /// keep it. It replaces the header that an inline envelope puts in front
    /// of the payload, so the link needs a versioned codec like one, and takes
    /// `accepts_from` and `sends_as`. A later `with_envelope` fails `build()`.
    ///
    /// Inbound, a sample that names no contract is rejected, unless it starts
    /// with an inline envelope header.
    ///
    /// Experimental: the format may still change.
    fn with_version_in_encoding(self) -> Self;
}

/// Options of an inbound `zenoh://` link.
pub trait ZenohInboundExt: Sized {
    /// Queries the link's key once at startup, so the record starts with the
    /// value a Zenoh storage holds instead of waiting for the next one.
    ///
    /// A stored value never replaces a live one that arrived first. It is
    /// stamped on arrival like any other, so it looks newer than it is. Do not
    /// use it for commands: the last one would run again on every start.
    ///
    /// Experimental: the option may still change.
    fn with_stored_value(self) -> Self;
}

impl<T, R> ZenohLinkExt for OutboundLinkBuilder<T, R>
where
    T: MigrationChain + Send + Sync + 'static + Debug + Clone,
{
    fn with_version_in_encoding(self) -> Self {
        self.with_envelope(EnvelopeCarrier::Inline)
            .with_config(CONTRACT_KEY, T::NAME)
    }
}

impl<T, R> ZenohLinkExt for InboundLinkBuilder<T, R>
where
    T: MigrationChain + Send + Sync + 'static + Debug + Clone,
{
    fn with_version_in_encoding(self) -> Self {
        self.with_envelope(EnvelopeCarrier::Inline)
            .with_config(CONTRACT_KEY, T::NAME)
    }
}

impl<T, R> ZenohInboundExt for InboundLinkBuilder<T, R>
where
    T: Send + Sync + 'static + Debug + Clone,
{
    fn with_stored_value(self) -> Self {
        self.with_config(STORED_KEY, "true")
    }
}
