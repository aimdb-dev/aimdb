//! The broker session loop for the [`Embedded`](crate::connector::Embedded)
//! backend: dial, run one MQTT session over the stream's two halves, wait,
//! repeat.
//!
//! Built on core's [`ByteStream`](aimdb_core::session::ByteStream) alone: any
//! runtime that can dial a
//! [`StreamDialer`](aimdb_core::session::StreamDialer) can speak MQTT.

use alloc::{string::String, sync::Arc, vec::Vec};
use core::future::Future;

use aimdb_core::{InboundDispatch, InstanceClock, OutboundRoutes, RuntimeOps};
use mountain_mqtt::client::ConnectionSettings;
use mountain_mqtt::data::quality_of_service::QualityOfService;

use super::manager::Settings;
use super::session_loop::{run_session, SessionContext};
use super::write_ring::WriteRing;
use crate::events::{report, MqttEvent};
use crate::publish_opts::PublishOpts;
use crate::subscribe_qos::Subscription;

/// Asserts that a broker session future is `Send`.
///
/// Everything the session holds is `Send` — [`StreamDialer`] guarantees
/// `Stream: Send`, the channels use `CriticalSectionRawMutex` — but
/// `embedded-io-async` puts no `Send` bound on its futures, and naming that
/// bound through a generic transport needs return-type notation, unstable on
/// the pinned toolchain.
pub(crate) struct SendSession<F>(F);

// SAFETY: upheld by the caller of `SendSession::new`.
unsafe impl<F> Send for SendSession<F> {}

impl<F> SendSession<F> {
    /// # Safety
    ///
    /// Every value `f` holds across a suspend point must actually be `Send`.
    pub(crate) unsafe fn new(f: F) -> Self {
        Self(f)
    }
}

impl<F: Future> Future for SendSession<F> {
    type Output = F::Output;

    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<F::Output> {
        // SAFETY: a transparent projection; `SendSession` is never moved out of.
        unsafe { self.map_unchecked_mut(|s| &mut s.0) }.poll(cx)
    }
}

/// MQTT configuration and routes retained across broker reconnects.
pub(super) struct BrokerSession {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) topics: Vec<Subscription>,
    pub(super) connection_settings: ConnectionSettings<'static>,
    pub(super) settings: Settings,
    pub(super) inbound: InboundDispatch,
    pub(super) outbound: OutboundRoutes,
    pub(super) opts: Vec<PublishOpts>,
    pub(super) write_buffer: usize,
    pub(super) clock: Arc<dyn InstanceClock>,
    /// Source of reconnect jitter.
    pub(super) runtime: Arc<dyn RuntimeOps>,
}

/// Convert the configured topics once, before the reconnect loop.
pub(super) fn subscription_filters(topics: &[Subscription]) -> Vec<(&str, QualityOfService)> {
    topics
        .iter()
        .map(|s| (s.filter.as_str(), super::mountain_qos(s.qos)))
        .collect()
}

/// Dial, run one session, wait, repeat. Never returns.
///
/// The dialer supplies both the stream and the clock. `topics` is re-subscribed
/// on each connection, so inbound routing survives a reconnect.
pub(super) async fn run_sessions<D>(dialer: D, session: BrokerSession) -> !
where
    D: aimdb_core::session::StreamDialer + aimdb_core::session::Delay,
{
    use aimdb_core::session::{ByteStream, Delay};
    let BrokerSession {
        host,
        port,
        topics,
        connection_settings,
        settings,
        inbound,
        mut outbound,
        opts,
        write_buffer,
        clock,
        runtime,
    } = session;

    // Consecutive failed attempts; drives the backoff. The session resets it
    // when the broker accepts `CONNECT`, not when TCP connects.
    let mut failures: u32 = 0;
    let backoff = |failures: &mut u32| {
        *failures = failures.saturating_add(1);
        settings.reconnect_delay(*failures, runtime.random_u32())
    };

    // Built once and borrowed for the loop; re-sent on every connection.
    let subscribe_topics = subscription_filters(&topics);

    // Allocated once and reused by every session.
    let ring = WriteRing::new(write_buffer);

    loop {
        let mut stream = match dialer.connect(&host, port).await {
            Ok(stream) => stream,
            Err(_e) => {
                report(MqttEvent::ConnectFailed);
                Delay::sleep(&dialer, backoff(&mut failures)).await;
                continue;
            }
        };

        // The halves live exactly as long as the session that reads and writes
        // them, which is why borrowed halves are enough.
        let (rx, tx) = stream.split();
        let error = run_session(
            rx,
            tx,
            SessionContext {
                connection_settings: &connection_settings,
                subscribe_topics: &subscribe_topics,
                dispatch: &inbound,
                outbound: &mut outbound,
                opts: &opts,
                ring: &ring,
                settings: &settings,
                delay: &dialer,
                clock: clock.as_ref(),
                failures: &mut failures,
            },
        )
        .await;

        report(MqttEvent::SessionFailed { error });

        Delay::sleep(&dialer, backoff(&mut failures)).await;
    }
}
