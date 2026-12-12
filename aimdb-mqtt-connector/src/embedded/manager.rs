//! Session cadence and the reasons a session ends.
//!
//! Time comes from core's
//! [`aimdb_core::session::Delay`], so nothing here names an executor.

use core::time::Duration;

use aimdb_core::InstanceClock;
use mountain_mqtt::client::ClientError;

/// Monotonic milliseconds. Only differences are meaningful.
pub(crate) fn now_ms(clock: &dyn InstanceClock) -> u64 {
    clock.now().as_nanos() / 1_000_000
}

/// Why a session ended.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Error {
    /// The MQTT client reported an error.
    Client(ClientError),
    /// No acknowledgement arrived within `connection_event_max_interval`.
    MqttServerUnresponsive,
}

impl From<ClientError> for Error {
    fn from(value: ClientError) -> Self {
        Self::Client(value)
    }
}

#[cfg(feature = "defmt")]
impl defmt::Format for Error {
    fn format(&self, f: defmt::Formatter) {
        match self {
            Error::Client(e) => defmt::write!(f, "Client({})", e),
            Error::MqttServerUnresponsive => defmt::write!(f, "MqttServerUnresponsive"),
        }
    }
}

/// Session cadence, derived from the keep-alive the CONNECT promises.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// What the CONNECT promises the broker, in seconds — its own unit.
    pub keep_alive_secs: u16,
    /// Minimum interval between pings. Half the keep-alive, so a lost ping
    /// still leaves a whole interval before anyone gives up.
    pub ping_interval: Duration,
    /// Maximum silence from the broker before the session is declared dead.
    /// One and a half keep-alives, mirroring the rule MQTT gives the *broker*
    /// for disconnecting a silent client, so the two sides give up together.
    pub connection_event_max_interval: Duration,
    /// Wait before the first redial after a failed dial or session.
    /// Consecutive failures double it, up to
    /// [`reconnection_delay_max`](Self::reconnection_delay_max). The count
    /// starts over when the broker accepts `CONNECT`, not when the transport
    /// connects, so a refused login keeps backing off. See
    /// [`aimdb_core::backoff`].
    pub reconnection_delay: Duration,
    /// Upper bound for the reconnect backoff. A value at or below
    /// [`reconnection_delay`](Self::reconnection_delay) keeps the delay fixed.
    pub reconnection_delay_max: Duration,
    /// Draw each reconnect delay uniformly from `[0, d)` (full jitter), from
    /// the runtime's [`random_u32`](aimdb_core::RuntimeOps::random_u32), so
    /// devices that lost the same broker don't redial it in lockstep. `false`
    /// waits exactly `d`.
    pub reconnection_jitter: bool,
    /// Maximum round-trip wait for a packet that expects one — CONNACK, SUBACK,
    /// or the PUBACK of a QoS 1 publish. A whole keep-alive, which puts it
    /// between the ping interval and the liveness window: a ping is never
    /// racing an outstanding acknowledgement, and the acknowledgement always
    /// gives up before the session does.
    pub response_timeout: Duration,
}

impl Settings {
    /// Derive the cadence from a keep-alive in seconds.
    ///
    /// The caller has already rejected values too small to halve — see
    /// `MqttConnector::with_keep_alive`.
    pub(crate) fn from_keep_alive_secs(keep_alive_secs: u16) -> Self {
        let keep_alive = Duration::from_secs(u64::from(keep_alive_secs));
        Self {
            keep_alive_secs,
            ping_interval: keep_alive / 2,
            connection_event_max_interval: keep_alive * 3 / 2,
            // Backoff between dials, not a cadence: nothing about the
            // keep-alive says how long to wait before trying again.
            reconnection_delay: Duration::from_millis(2_000),
            reconnection_delay_max: Duration::from_secs(30),
            reconnection_jitter: true,
            response_timeout: keep_alive,
        }
    }
}

impl Settings {
    /// Delay before the next redial, after `failures` consecutive failures
    /// (1-based), with `random` from the runtime.
    pub(crate) fn reconnect_delay(&self, failures: u32, random: u32) -> Duration {
        let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        let policy = aimdb_core::backoff::Backoff {
            base_ms: ms(self.reconnection_delay),
            max_ms: ms(self.reconnection_delay_max),
            jitter: self.reconnection_jitter,
        };
        Duration::from_millis(aimdb_core::backoff::delay_ms(failures, random, &policy))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::from_keep_alive_secs(crate::connector::KEEP_ALIVE_DEFAULT_SECS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three numbers move together, and in the order the protocol needs.
    #[test]
    fn the_cadence_is_derived_from_the_promise() {
        for secs in [10u16, 45, 60, 300, u16::MAX] {
            let s = Settings::from_keep_alive_secs(secs);
            let keep_alive = Duration::from_secs(u64::from(secs));

            assert_eq!(s.keep_alive_secs, secs, "the promise is sent verbatim");
            assert_eq!(s.ping_interval, keep_alive / 2);
            assert_eq!(s.connection_event_max_interval, keep_alive * 3 / 2);

            // What the derivation exists to guarantee: we always speak well
            // before the broker may hang up, and we never declare a session
            // dead before a ping has had a full interval to be answered.
            assert!(
                s.ping_interval < keep_alive,
                "a ping must land inside the keep-alive it promised"
            );
            assert!(
                s.connection_event_max_interval > s.ping_interval * 2,
                "one lost ping must not be enough to abandon the session"
            );
            // Strictly ordered, so no two deadlines can come due together: a
            // ping never races an outstanding acknowledgement, and that
            // acknowledgement gives up before the whole session does.
            assert!(
                s.ping_interval < s.response_timeout
                    && s.response_timeout < s.connection_event_max_interval,
                "ping < response < liveness must hold at every keep-alive"
            );
        }
    }

    #[test]
    fn reconnect_delay_doubles_up_to_the_cap_without_jitter() {
        let s = Settings {
            reconnection_delay: Duration::from_millis(500),
            reconnection_delay_max: Duration::from_millis(3_000),
            reconnection_jitter: false,
            ..Settings::default()
        };
        let delays: [u64; 5] =
            core::array::from_fn(|i| s.reconnect_delay(i as u32 + 1, 0).as_millis() as u64);
        assert_eq!(delays, [500, 1_000, 2_000, 3_000, 3_000]);
    }

    #[test]
    fn seeded_reconnect_jitter_stays_below_the_delay() {
        let s = Settings {
            reconnection_delay_max: Duration::from_millis(16_000),
            ..Settings::default()
        };
        // xorshift32 with a fixed seed: reproducible draws.
        let mut x: u32 = 0xC0DE;
        for failures in 1..=10 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let ceiling = Settings {
                reconnection_jitter: false,
                ..s
            }
            .reconnect_delay(failures, 0);
            assert!(s.reconnect_delay(failures, x) < ceiling);
        }
    }

    /// The default starts at 2 s, doubles to a 30 s cap, and jitters every
    /// delay over [0, d).
    #[test]
    fn the_default_reconnect_grows_from_two_to_thirty_seconds() {
        let s = Settings::default();
        assert!(s.reconnection_jitter);
        let fixed = Settings {
            reconnection_jitter: false,
            ..s
        };
        let ceilings: [u64; 6] =
            core::array::from_fn(|i| fixed.reconnect_delay(i as u32 + 1, 0).as_millis() as u64);
        assert_eq!(ceilings, [2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
        assert_eq!(s.reconnect_delay(1, u32::MAX), Duration::from_millis(1_999));
        assert_eq!(s.reconnect_delay(1, 0), Duration::ZERO);
    }

    /// The default is the same 60 s the CONNECT used to carry by accident.
    #[test]
    fn the_default_promises_sixty_seconds() {
        let s = Settings::default();
        assert_eq!(s.keep_alive_secs, 60);
        assert_eq!(s.ping_interval, Duration::from_secs(30));
        assert_eq!(s.response_timeout, Duration::from_secs(60));
        assert_eq!(s.connection_event_max_interval, Duration::from_secs(90));
    }
}
