//! Countable ingress outcomes and shared, per-link statistics.

use crate::clock::Stamp;
use crate::envelope::{ContractRef, EnvelopeError, PayloadCodec};
use alloc::{borrow::Cow, boxed::Box, string::String, vec::Vec};
use core::sync::atomic::{
    fence, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

/// Stable rejection categories, in admission precedence order (design 062 §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[non_exhaustive]
pub enum Rejection {
    Malformed,
    UnsupportedFormat,
    ContractMismatch,
    TooNew,
    TooOld,
    ShapeMismatch,
    CodecMismatch,
    DecodeError,
}
impl Rejection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::UnsupportedFormat => "unsupported_format",
            Self::ContractMismatch => "contract_mismatch",
            Self::TooNew => "too_new",
            Self::TooOld => "too_old",
            Self::ShapeMismatch => "shape_mismatch",
            Self::CodecMismatch => "codec_mismatch",
            Self::DecodeError => "decode_error",
        }
    }
}
impl core::fmt::Display for Rejection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a rejected frame claimed and what its link accepts.
///
/// Plain data: [`IngestError`] formats the diagnostic text only when it is
/// displayed, so rejecting a frame on an admitting link does not allocate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionContext {
    /// The frame's contract; `None` when its header did not parse.
    pub received: Option<ContractRef>,
    pub accepted_name: &'static str,
    pub accepted_name_id: u32,
    pub accepted_min: u32,
    pub accepted_max: u32,
    pub detail: AdmissionDetail,
}

/// The specific finding of an admission rejection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdmissionDetail {
    /// The error's [`message`](IngestError::message) says the rest.
    Message,
    /// The envelope header did not parse.
    Header(EnvelopeError),
    /// The frame names another contract.
    Name,
    Shape {
        received: u64,
        expected: u64,
    },
    Codec {
        received: PayloadCodec,
        expected: PayloadCodec,
    },
}

/// A deserialization/admission failure with a countable reason and diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestError {
    reason: Rejection,
    message: Cow<'static, str>,
    admission: Option<AdmissionContext>,
}
impl IngestError {
    pub fn new(reason: Rejection, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            reason,
            message: message.into(),
            admission: None,
        }
    }
    /// A rejection by an admitting link. A `&'static str` message, or none
    /// with a structured [`AdmissionDetail`], keeps this allocation-free.
    pub fn rejected(
        reason: Rejection,
        admission: AdmissionContext,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            reason,
            message: message.into(),
            admission: Some(admission),
        }
    }
    pub const fn reason(&self) -> Rejection {
        self.reason
    }
    /// The free-text part of the diagnostic. [`detail`](Self::detail) and
    /// `Display` add the admission context, when there is one.
    pub fn message(&self) -> &str {
        &self.message
    }
    pub const fn admission(&self) -> Option<&AdmissionContext> {
        self.admission.as_ref()
    }
    /// The full diagnostic without the reason, formatted on display.
    pub const fn detail(&self) -> IngestDetail<'_> {
        IngestDetail(self)
    }
}

/// Displays an [`IngestError`]'s diagnostic; see [`IngestError::detail`].
#[derive(Clone, Copy, Debug)]
pub struct IngestDetail<'a>(&'a IngestError);

impl core::fmt::Display for IngestDetail<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Some(admission) = &self.0.admission else {
            return f.write_str(&self.0.message);
        };
        let accepts = |f: &mut core::fmt::Formatter<'_>| {
            write!(
                f,
                "accepts {}@{}..={}",
                admission.accepted_name, admission.accepted_min, admission.accepted_max
            )
        };
        let Some(received) = admission.received else {
            match admission.detail {
                AdmissionDetail::Header(error) => write!(f, "invalid envelope header ({error}), ")?,
                _ => f.write_str("no contract received, ")?,
            }
            return accepts(f);
        };
        if received.name_id() == admission.accepted_name_id {
            write!(f, "received {}", admission.accepted_name)?;
        } else {
            write!(f, "received name_id {:#010x}", received.name_id())?;
        }
        write!(f, "@{}, ", received.version())?;
        accepts(f)?;
        f.write_str(": ")?;
        match admission.detail {
            AdmissionDetail::Message => f.write_str(&self.0.message),
            AdmissionDetail::Header(error) => write!(f, "invalid envelope header ({error})"),
            AdmissionDetail::Name => {
                write!(f, "expected name_id {:#010x}", admission.accepted_name_id)
            }
            AdmissionDetail::Shape { received, expected } => {
                write!(
                    f,
                    "received shape {received:#018x}, expected {expected:#018x}"
                )
            }
            AdmissionDetail::Codec { received, expected } => {
                write!(f, "received codec {received:?}, expected {expected:?}")
            }
        }
    }
}

#[cfg(feature = "defmt")]
impl defmt::Format for IngestDetail<'_> {
    fn format(&self, f: defmt::Formatter<'_>) {
        defmt::write!(f, "{}", defmt::Display2Format(self));
    }
}

impl From<String> for IngestError {
    fn from(message: String) -> Self {
        Self::new(Rejection::DecodeError, message)
    }
}
impl From<&'static str> for IngestError {
    fn from(message: &'static str) -> Self {
        Self::new(Rejection::DecodeError, message)
    }
}
impl core::fmt::Display for IngestError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.reason, self.detail())
    }
}
impl core::error::Error for IngestError {}

/// Successful fused ingest result. Reported only after the value was produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IngestOutcome {
    source_version: Option<u32>,
    upgraded: bool,
}
impl IngestOutcome {
    pub const fn current() -> Self {
        Self {
            source_version: None,
            upgraded: false,
        }
    }
    pub const fn upgraded(from: u32) -> Self {
        Self {
            source_version: Some(from),
            upgraded: true,
        }
    }
    pub const fn upgraded_from(self) -> Option<u32> {
        if self.upgraded {
            self.source_version
        } else {
            None
        }
    }
}

/// A decoded value and its admission outcome, fused with production by core.
#[derive(Debug)]
pub struct IngestValue<T> {
    pub(crate) value: T,
    pub(crate) outcome: IngestOutcome,
}
impl<T> IngestValue<T> {
    /// The admitted value, before core stamps and produces it.
    pub fn value(&self) -> &T {
        &self.value
    }
    pub const fn outcome(&self) -> IngestOutcome {
        self.outcome
    }
    pub fn into_value(self) -> T {
        self.value
    }

    pub fn current(value: T) -> Self {
        Self {
            value,
            outcome: IngestOutcome::current(),
        }
    }
    /// A directly accepted value with a known source version.
    pub fn current_version(value: T, version: u32) -> Self {
        Self {
            value,
            outcome: IngestOutcome {
                source_version: Some(version),
                upgraded: false,
            },
        }
    }
    pub fn upgraded(value: T, from: u32) -> Self {
        Self {
            value,
            outcome: IngestOutcome::upgraded(from),
        }
    }
}

/// Successful upgrades from a source version declared at registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
pub struct UpgradeCount {
    pub from: u32,
    pub count: u64,
}

/// Point-in-time ingress counters for one registered link.
/// Inspection may allocate the upgrade list; recording never allocates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
pub struct InboundRouteStats {
    pub accepted: u64,
    pub malformed: u64,
    pub unsupported_format: u64,
    pub contract_mismatch: u64,
    pub too_new: u64,
    pub too_old: u64,
    pub shape_mismatch: u64,
    pub codec_mismatch: u64,
    pub decode_error: u64,
    pub upgraded: Vec<UpgradeCount>,
    /// Custom ingest callbacks that reported a version not declared at registration.
    pub untracked_upgrades: u64,
    /// The link's most recent rejection; `None` before the first.
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub last_rejection: Option<LastRejection>,
    /// Best effort, like last_rejection. Populated by observable instances.
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub last_admission: Option<LastAdmission>,
}

/// Latest decision on this link, independent of the current record value.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
pub struct LastAdmission {
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub source_version: Option<u32>,
    /// accepted, upgraded or rejected.
    pub outcome: String,
    /// Rejection counter name, only for rejected values.
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub reason: Option<String>,
    /// Nanoseconds since instance start. Multiple decisions can share a stamp.
    pub at_ns: u64,
}

/// The most recent rejection on one link: when, why, and what the value
/// claimed. Recorded as fixed-size plain data, without allocating.
///
/// Best effort: of two rejections recorded on the same link at the same
/// moment (concurrent dispatchers, or a preempting executor), one may be
/// kept and the other dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
pub struct LastRejection {
    /// The counter it went to: [`Rejection::as_str`] (`too_new`, ...).
    pub reason: String,
    /// When, on the instance clock (nanoseconds since the instance started).
    pub at_ns: u64,
    /// The contract the value claimed; `None` when its envelope header did
    /// not parse, or the link does not admit by contract.
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub received_name_id: Option<u32>,
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub received_version: Option<u32>,
    /// The versions the link accepts, when it admits by contract.
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub accepted_min: Option<u32>,
    #[cfg_attr(
        feature = "remote",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub accepted_max: Option<u32>,
    /// The diagnostic the router logs ([`IngestError::detail`]), cut after
    /// [`REJECTION_DETAIL_CAPACITY`] bytes; a cut text ends in `…`.
    pub detail: String,
}

/// How many bytes of diagnostic text a [`LastRejection`] keeps.
pub const REJECTION_DETAIL_CAPACITY: usize = 96;

/// One link's counters in the existing record metadata/metrics response.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "remote", derive(serde::Serialize, serde::Deserialize))]
pub struct InboundRouteMetrics {
    pub link: String,
    pub stats: InboundRouteStats,
}

/// One always-on counter, on native atomics only: recording never takes a
/// lock, so dispatch from an executor of any priority cannot block on it.
///
/// Where the target has native 64-bit atomics the counter is 64 bits wide.
/// Elsewhere (e.g. thumbv7em) it is 32 bits wide and stops at `u32::MAX`
/// rather than wrapping: a lock-based 64-bit fallback could hang a
/// higher-priority executor that preempts an update.
#[cfg(target_has_atomic = "64")]
#[derive(Default)]
struct Counter(core::sync::atomic::AtomicU64);

#[cfg(target_has_atomic = "64")]
impl Counter {
    fn increment(&self) {
        self.0.fetch_add(1, Relaxed);
    }
    fn get(&self) -> u64 {
        self.0.load(Relaxed)
    }
}

#[cfg(not(target_has_atomic = "64"))]
type Counter = NarrowCounter;

/// The 32-bit, saturating [`Counter`] of targets without 64-bit atomics.
#[cfg(any(test, not(target_has_atomic = "64")))]
#[derive(Default)]
struct NarrowCounter(core::sync::atomic::AtomicU32);

#[cfg(any(test, not(target_has_atomic = "64")))]
impl NarrowCounter {
    fn increment(&self) {
        // `Err` is the counter already at its maximum.
        let _ = self
            .0
            .fetch_update(Relaxed, Relaxed, |count| count.checked_add(1));
    }
    fn get(&self) -> u64 {
        u64::from(self.0.load(Relaxed))
    }
}

/// A few words written and read whole, on 32-bit atomics only (a seqlock).
///
/// Never blocks: a write that finds another in progress is dropped, and a
/// read that keeps racing writes gives up after [`READ_ATTEMPTS`]. Either
/// side may run on an executor that preempts the other.
struct SeqSlot<const N: usize> {
    /// Even: stable; odd: a write is in progress; `0`: never written.
    seq: AtomicU32,
    words: [AtomicU32; N],
}

const READ_ATTEMPTS: usize = 8;

impl<const N: usize> Default for SeqSlot<N> {
    fn default() -> Self {
        Self {
            seq: AtomicU32::new(0),
            words: core::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

impl<const N: usize> SeqSlot<N> {
    fn write(&self, words: &[u32; N]) {
        let seq = self.seq.load(Relaxed);
        if seq & 1 == 1
            || self
                .seq
                .compare_exchange(seq, seq.wrapping_add(1), Acquire, Relaxed)
                .is_err()
        {
            return;
        }
        // Orders the odd sequence before the words: a reader that sees a
        // new word then sees the sequence changed.
        fence(Release);
        for (slot, word) in self.words.iter().zip(words) {
            slot.store(*word, Relaxed);
        }
        // Skips `0`, which means "never written".
        let next = match seq.wrapping_add(2) {
            0 => 2,
            next => next,
        };
        self.seq.store(next, Release);
    }

    /// `None` before the first write, or when writes kept racing the read.
    fn read(&self) -> Option<[u32; N]> {
        for _ in 0..READ_ATTEMPTS {
            let before = self.seq.load(Acquire);
            if before == 0 {
                return None;
            }
            if before & 1 == 0 {
                let words = core::array::from_fn(|i| self.words[i].load(Relaxed));
                fence(Acquire);
                if self.seq.load(Relaxed) == before {
                    return Some(words);
                }
            }
            core::hint::spin_loop();
        }
        None
    }
}

/// [`LastRejection`] as words: a header (reason, flags, text length), the
/// stamp, the received contract, the accepted range, then the text.
const DETAIL_WORDS: usize = REJECTION_DETAIL_CAPACITY / 4;
// Whole words, and a length that fits the header's 8 bits.
const _: () =
    assert!(REJECTION_DETAIL_CAPACITY.is_multiple_of(4) && REJECTION_DETAIL_CAPACITY <= 255);
const REJECTION_WORDS: usize = 7 + DETAIL_WORDS;
const HAS_RECEIVED: u32 = 1 << 4;
const HAS_ACCEPTED: u32 = 1 << 5;
const CUT: u32 = 1 << 6;

/// Diagnostic text in a fixed buffer, cut on a character boundary.
struct DetailText {
    bytes: [u8; REJECTION_DETAIL_CAPACITY],
    len: usize,
    cut: bool,
}

impl core::fmt::Write for DetailText {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut take = s.len().min(REJECTION_DETAIL_CAPACITY - self.len);
        while !s.is_char_boundary(take) {
            take -= 1;
        }
        self.bytes[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
        self.len += take;
        if take < s.len() {
            self.cut = true;
            // Stops formatting: nothing more fits.
            return Err(core::fmt::Error);
        }
        Ok(())
    }
}

fn encode_rejection(error: &IngestError, at: Stamp) -> [u32; REJECTION_WORDS] {
    use core::fmt::Write;
    let mut text = DetailText {
        bytes: [0; REJECTION_DETAIL_CAPACITY],
        len: 0,
        cut: false,
    };
    let _ = write!(text, "{}", error.detail());

    let mut words = [0u32; REJECTION_WORDS];
    let mut header = rejection_index(error.reason()) as u32 | (text.len as u32) << 8;
    if text.cut {
        header |= CUT;
    }
    let ns = at.as_nanos();
    words[1] = ns as u32;
    words[2] = (ns >> 32) as u32;
    if let Some(admission) = error.admission() {
        if let Some(received) = admission.received {
            header |= HAS_RECEIVED;
            words[3] = received.name_id();
            words[4] = received.version();
        }
        header |= HAS_ACCEPTED;
        words[5] = admission.accepted_min;
        words[6] = admission.accepted_max;
    }
    words[0] = header;
    for (word, chunk) in words[7..].iter_mut().zip(text.bytes.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*chunk);
    }
    words
}

fn decode_rejection(words: &[u32; REJECTION_WORDS]) -> LastRejection {
    let header = words[0];
    let mut bytes = [0u8; REJECTION_DETAIL_CAPACITY];
    for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&words[7..]) {
        *chunk = word.to_le_bytes();
    }
    let len = ((header >> 8) as usize).min(REJECTION_DETAIL_CAPACITY);
    let mut detail = String::from_utf8_lossy(&bytes[..len]).into_owned();
    if header & CUT != 0 {
        detail.push('…');
    }
    let received = header & HAS_RECEIVED != 0;
    let accepted = header & HAS_ACCEPTED != 0;
    LastRejection {
        reason: REJECTIONS_BY_INDEX[(header & 0xf) as usize % REJECTIONS]
            .as_str()
            .into(),
        at_ns: u64::from(words[2]) << 32 | u64::from(words[1]),
        received_name_id: received.then_some(words[3]),
        received_version: received.then_some(words[4]),
        accepted_min: accepted.then_some(words[5]),
        accepted_max: accepted.then_some(words[6]),
        detail,
    }
}

/// Lifetime follows the registered link, not a connection or dispatcher.
///
/// Lock-free: one native atomic [`Counter`] per value, recorded with relaxed
/// ordering. Recording never allocates, locks, or calls user code, so
/// dispatch from executors of any priority cannot block on it. On targets
/// without native 64-bit atomics each counter saturates at `u32::MAX`.
///
/// A snapshot reads each counter independently: during concurrent dispatch it
/// may already count a message in `accepted` but not yet in its upgrade
/// counter. Once dispatch is idle, a snapshot is exact.
///
/// The most recent rejection is kept in fixed atomic words.
pub(crate) struct InboundStats {
    accepted: Counter,
    /// Indexed by [`rejection_index`].
    rejected: [Counter; REJECTIONS],
    untracked_upgrades: Counter,
    /// Sorted by source version, fixed at registration.
    upgraded: Box<[(u32, Counter)]>,
    #[cfg(feature = "observability")]
    last_admission: SeqSlot<4>,
    last_rejection: SeqSlot<REJECTION_WORDS>,
}

const REJECTIONS: usize = 8;
// Rejection indices and two success codes share the low bits of the header.
#[cfg(feature = "observability")]
const ACCEPTED: u32 = REJECTIONS as u32;
#[cfg(feature = "observability")]
const UPGRADED: u32 = ACCEPTED + 1;
#[cfg(feature = "observability")]
const _: () = assert!(UPGRADED < HAS_RECEIVED);

/// The inverse of [`rejection_index`].
const REJECTIONS_BY_INDEX: [Rejection; REJECTIONS] = [
    Rejection::Malformed,
    Rejection::UnsupportedFormat,
    Rejection::ContractMismatch,
    Rejection::TooNew,
    Rejection::TooOld,
    Rejection::ShapeMismatch,
    Rejection::CodecMismatch,
    Rejection::DecodeError,
];

const fn rejection_index(reason: Rejection) -> usize {
    match reason {
        Rejection::Malformed => 0,
        Rejection::UnsupportedFormat => 1,
        Rejection::ContractMismatch => 2,
        Rejection::TooNew => 3,
        Rejection::TooOld => 4,
        Rejection::ShapeMismatch => 5,
        Rejection::CodecMismatch => 6,
        Rejection::DecodeError => 7,
    }
}

impl InboundStats {
    pub(crate) fn new(versions: &[u32]) -> Self {
        let mut sorted: Vec<u32> = versions.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        Self {
            accepted: Counter::default(),
            rejected: Default::default(),
            untracked_upgrades: Counter::default(),
            upgraded: sorted
                .into_iter()
                .map(|from| (from, Counter::default()))
                .collect(),
            #[cfg(feature = "observability")]
            last_admission: SeqSlot::default(),
            last_rejection: SeqSlot::default(),
        }
    }
    pub(crate) fn snapshot(&self) -> InboundRouteStats {
        let rejected = |reason| self.rejected[rejection_index(reason)].get();
        // No `..`: a new counter must be read here explicitly.
        InboundRouteStats {
            accepted: self.accepted.get(),
            malformed: rejected(Rejection::Malformed),
            unsupported_format: rejected(Rejection::UnsupportedFormat),
            contract_mismatch: rejected(Rejection::ContractMismatch),
            too_new: rejected(Rejection::TooNew),
            too_old: rejected(Rejection::TooOld),
            shape_mismatch: rejected(Rejection::ShapeMismatch),
            codec_mismatch: rejected(Rejection::CodecMismatch),
            decode_error: rejected(Rejection::DecodeError),
            upgraded: self
                .upgraded
                .iter()
                .map(|(from, count)| UpgradeCount {
                    from: *from,
                    count: count.get(),
                })
                .collect(),
            untracked_upgrades: self.untracked_upgrades.get(),
            #[cfg(not(feature = "observability"))]
            last_admission: None,
            #[cfg(feature = "observability")]
            last_admission: self.last_admission.read().map(|[header, version, lo, hi]| {
                let code = header & !HAS_RECEIVED;
                let (outcome, reason) = match code {
                    ACCEPTED => ("accepted", None),
                    UPGRADED => ("upgraded", None),
                    i => (
                        "rejected",
                        Some(REJECTIONS_BY_INDEX[i as usize].as_str().into()),
                    ),
                };
                LastAdmission {
                    source_version: (header & HAS_RECEIVED != 0).then_some(version),
                    outcome: outcome.into(),
                    reason,
                    at_ns: u64::from(hi) << 32 | u64::from(lo),
                }
            }),
            last_rejection: self.last_rejection.read().map(|w| decode_rejection(&w)),
        }
    }
    #[cfg(feature = "observability")]
    fn record_admission(&self, version: Option<u32>, code: u32, at: Stamp) {
        let header = if version.is_some() {
            code | HAS_RECEIVED
        } else {
            code
        };
        let ns = at.as_nanos();
        self.last_admission.write(&[
            header,
            version.unwrap_or_default(),
            ns as u32,
            (ns >> 32) as u32,
        ]);
    }
    pub(crate) fn accept(
        &self,
        outcome: IngestOutcome,
        #[cfg(feature = "observability")] at: Stamp,
    ) {
        #[cfg(feature = "observability")]
        self.record_admission(
            outcome.source_version,
            if outcome.upgraded { UPGRADED } else { ACCEPTED },
            at,
        );
        self.accepted.increment();
        if let Some(from) = outcome.upgraded_from() {
            match self.upgraded.binary_search_by_key(&from, |(v, _)| *v) {
                Ok(i) => self.upgraded[i].1.increment(),
                Err(_) => self.untracked_upgrades.increment(),
            };
        }
    }
    /// Counts a rejection at `at` and keeps it as the most recent one.
    /// Formats its diagnostic into fixed storage; never allocates.
    pub(crate) fn reject(&self, error: &IngestError, at: Stamp) {
        self.rejected[rejection_index(error.reason())].increment();
        #[cfg(feature = "observability")]
        self.record_admission(
            error
                .admission()
                .and_then(|a| a.received)
                .map(|r| r.version()),
            rejection_index(error.reason()) as u32,
            at,
        );
        self.last_rejection.write(&encode_rejection(error, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn an_admission_rejection_formats_its_context_on_display() {
        let admission = AdmissionContext {
            received: Some(ContractRef::new(7, 3, None)),
            accepted_name: "temperature",
            accepted_name_id: 7,
            accepted_min: 1,
            accepted_max: 2,
            detail: AdmissionDetail::Message,
        };
        let error = IngestError::rejected(Rejection::TooNew, admission, "no downgrade");
        assert_eq!(error.message(), "no downgrade");
        assert_eq!(
            error.to_string(),
            "too_new: received temperature@3, accepts temperature@1..=2: no downgrade"
        );
        let other = AdmissionContext {
            received: Some(ContractRef::new(9, 1, None)),
            detail: AdmissionDetail::Name,
            ..admission
        };
        assert_eq!(
            IngestError::rejected(Rejection::ContractMismatch, other, "")
                .detail()
                .to_string(),
            "received name_id 0x00000009@1, accepts temperature@1..=2: \
             expected name_id 0x00000007"
        );
        let header = AdmissionContext {
            received: None,
            detail: AdmissionDetail::Header(EnvelopeError::Malformed),
            ..admission
        };
        assert_eq!(
            IngestError::rejected(Rejection::Malformed, header, "")
                .detail()
                .to_string(),
            "invalid envelope header (Malformed), accepts temperature@1..=2"
        );
        // Without a context the message is the whole diagnostic.
        assert_eq!(IngestError::from("bad").to_string(), "decode_error: bad");
    }

    #[test]
    fn the_narrow_counter_stops_at_its_maximum() {
        let counter = NarrowCounter::default();
        counter.increment();
        assert_eq!(counter.get(), 1);
        counter.0.store(u32::MAX - 1, Relaxed);
        counter.increment();
        counter.increment();
        assert_eq!(counter.get(), u64::from(u32::MAX));
    }

    #[test]
    fn snapshot_copies_every_counter() {
        let stats = InboundStats::new(&[3, 1, 3]);
        let at = Stamp::from_nanos;
        let accept = |outcome| {
            stats.accept(
                outcome,
                #[cfg(feature = "observability")]
                at(30),
            )
        };
        accept(IngestOutcome::current());
        #[cfg(feature = "observability")]
        assert_eq!(
            stats.snapshot().last_admission.unwrap().source_version,
            None
        );
        accept(IngestOutcome::upgraded(1));
        accept(IngestOutcome::upgraded(2)); // not declared
        stats.reject(&IngestError::new(Rejection::TooNew, "newer"), at(40));
        stats.reject(&IngestError::from("bad"), at(50));
        let snapshot = stats.snapshot();
        assert_eq!(
            snapshot,
            InboundRouteStats {
                accepted: 3,
                too_new: 1,
                decode_error: 1,
                upgraded: alloc::vec![
                    UpgradeCount { from: 1, count: 1 },
                    UpgradeCount { from: 3, count: 0 },
                ],
                untracked_upgrades: 1,
                #[cfg(feature = "observability")]
                last_admission: Some(LastAdmission {
                    source_version: None,
                    outcome: "rejected".into(),
                    reason: Some("decode_error".into()),
                    at_ns: 50
                }),
                last_rejection: Some(LastRejection {
                    reason: "decode_error".into(),
                    at_ns: 50,
                    received_name_id: None,
                    received_version: None,
                    accepted_min: None,
                    accepted_max: None,
                    detail: "bad".into(),
                }),
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_fresh_link_has_no_rejection() {
        assert_eq!(InboundStats::new(&[]).snapshot().last_rejection, None);
    }

    #[test]
    fn the_last_rejection_keeps_what_the_sender_claimed() {
        let stats = InboundStats::new(&[]);
        let admission = AdmissionContext {
            received: Some(ContractRef::new(7, 3, Some(0xabc))),
            accepted_name: "temperature",
            accepted_name_id: 7,
            accepted_min: 1,
            accepted_max: 2,
            detail: AdmissionDetail::Message,
        };
        let error = IngestError::rejected(Rejection::TooNew, admission, "no downgrade");
        stats.reject(&error, Stamp::from_nanos(u64::MAX - 1));
        assert_eq!(
            stats.snapshot().last_rejection,
            Some(LastRejection {
                reason: "too_new".into(),
                at_ns: u64::MAX - 1,
                received_name_id: Some(7),
                received_version: Some(3),
                accepted_min: Some(1),
                accepted_max: Some(2),
                detail: error.detail().to_string(),
            })
        );

        // A header that did not parse claims no contract.
        let header = AdmissionContext {
            received: None,
            detail: AdmissionDetail::Header(EnvelopeError::Malformed),
            ..admission
        };
        stats.reject(
            &IngestError::rejected(Rejection::Malformed, header, ""),
            Stamp::from_nanos(5),
        );
        let last = stats.snapshot().last_rejection.unwrap();
        assert_eq!(last.reason, "malformed");
        assert_eq!((last.received_name_id, last.received_version), (None, None));
        assert_eq!((last.accepted_min, last.accepted_max), (Some(1), Some(2)));
        assert_eq!(stats.snapshot().malformed, 1);
        assert_eq!(stats.snapshot().too_new, 1);
    }

    #[test]
    fn a_long_detail_is_cut_on_a_character_boundary() {
        let stats = InboundStats::new(&[]);
        // 'é' is two bytes: an odd prefix puts the cut inside one.
        let long = alloc::format!("x{}", "é".repeat(REJECTION_DETAIL_CAPACITY));
        stats.reject(&IngestError::from(long.clone()), Stamp::from_nanos(1));
        let detail = stats.snapshot().last_rejection.unwrap().detail;
        let kept = detail.strip_suffix('…').expect("a cut text ends in …");
        assert!(long.starts_with(kept));
        assert_eq!(kept.len(), REJECTION_DETAIL_CAPACITY - 1);

        // Exactly the capacity fits uncut.
        let exact = "y".repeat(REJECTION_DETAIL_CAPACITY);
        stats.reject(&IngestError::from(exact.clone()), Stamp::from_nanos(2));
        assert_eq!(stats.snapshot().last_rejection.unwrap().detail, exact);
    }

    #[test]
    fn rejection_indices_round_trip() {
        for (i, reason) in REJECTIONS_BY_INDEX.iter().enumerate() {
            assert_eq!(rejection_index(*reason), i);
        }
    }

    #[test]
    fn a_seq_slot_drops_a_write_that_races_another_and_skips_zero() {
        let slot = SeqSlot::<1>::default();
        assert_eq!(slot.read(), None);
        slot.write(&[1]);
        assert_eq!(slot.read(), Some([1]));
        // A write in progress: a second write is dropped, a read gives up.
        let seq = slot.seq.load(Relaxed);
        slot.seq.store(seq + 1, Relaxed);
        slot.write(&[2]);
        assert_eq!(slot.read(), None);
        slot.seq.store(seq, Relaxed);
        assert_eq!(slot.read(), Some([1]));
        // Wrapping past `u32::MAX` never reads as "never written".
        slot.seq.store(u32::MAX - 1, Relaxed);
        slot.write(&[3]);
        assert_eq!(slot.seq.load(Relaxed), 2);
        assert_eq!(slot.read(), Some([3]));
    }

    #[cfg(feature = "std")]
    #[test]
    fn concurrent_writes_never_tear_a_read() {
        use std::sync::Arc;
        let slot = Arc::new(SeqSlot::<4>::default());
        let writers: alloc::vec::Vec<_> = (0..4u32)
            .map(|t| {
                let slot = slot.clone();
                std::thread::spawn(move || {
                    for i in 0..20_000u32 {
                        let v = t << 24 | i;
                        slot.write(&[v; 4]);
                    }
                })
            })
            .collect();
        while writers.iter().any(|w| !w.is_finished()) {
            if let Some(words) = slot.read() {
                assert!(words.iter().all(|w| *w == words[0]), "torn: {words:?}");
            }
        }
        for w in writers {
            w.join().unwrap();
        }
        assert!(slot.read().is_some());
    }
}
