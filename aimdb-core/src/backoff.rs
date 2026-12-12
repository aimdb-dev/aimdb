//! Reconnect backoff shared by every connector: exponential growth from a
//! base delay, a cap, and optional full jitter.
//!
//! The policy is sans-IO. [`delay_ms`] is a pure function of the attempt
//! number, one random `u32` and a [`Backoff`]; it reads no clock and draws no
//! randomness itself. Callers take the random value from
//! [`RuntimeOps::random_u32`](crate::RuntimeOps::random_u32) (or a seeded
//! generator of their own) and sleep for the returned delay.
//!
//! # Why full jitter
//!
//! With full jitter the delay for an attempt is drawn uniformly from
//! `[0, d)`, where `d` is the capped exponential delay. A fleet of devices
//! that lost the same broker or gateway at the same instant therefore
//! spreads its redials over the whole window instead of returning in one
//! wave when the server recovers.
//!
//! - **Equal jitter** (`d/2 + random in [0, d/2)`) keeps a fixed floor of
//!   `d/2`. Every client still waits at least that long, so half of the
//!   window stays synchronized and the fleet takes longer to reconnect
//!   without spreading load any better.
//! - **Decorrelated jitter** derives each delay from the previous one, so the
//!   helper would need state carried between attempts and could no longer be
//!   a pure function of `(attempt, random)`.
//!
//! Full jitter spreads load the most and keeps the helper stateless. Its cost
//! is that an occasional delay lands near zero; the exponential growth of
//! `d` bounds how often that can repeat. Turn jitter off
//! ([`Backoff::jitter`] = `false`) for deterministic timing, e.g. in tests.

/// Exponential reconnect backoff with a cap and optional full jitter.
///
/// The `attempt`-th redial (1-based) waits
/// `d = min(max(max_ms, base_ms), base_ms * 2^(attempt - 1))`, or a value
/// drawn uniformly from `[0, d)` when [`jitter`](Self::jitter) is on.
///
/// # Example
///
/// ```
/// use aimdb_core::backoff::{delay_ms, Backoff};
///
/// let policy = Backoff::new(200, 30_000).without_jitter();
/// assert_eq!(delay_ms(1, 0, &policy), 200);
/// assert_eq!(delay_ms(3, 0, &policy), 800);
/// assert_eq!(delay_ms(20, 0, &policy), 30_000);
///
/// // With jitter the delay stays below the un-jittered one.
/// let jittered = Backoff::new(200, 30_000);
/// assert!(delay_ms(3, 0xDEAD_BEEF, &jittered) < 800);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// Delay (ms) before the first redial.
    pub base_ms: u64,
    /// Upper bound (ms) for the un-jittered delay. A value below
    /// [`base_ms`](Self::base_ms) acts as `base_ms` (a fixed delay).
    pub max_ms: u64,
    /// Draw the delay uniformly from `[0, d)` (full jitter). `false` returns
    /// `d` itself, for deterministic timing.
    pub jitter: bool,
}

impl Backoff {
    /// Exponential backoff from `base_ms` up to `max_ms`, with full jitter.
    pub const fn new(base_ms: u64, max_ms: u64) -> Self {
        Self {
            base_ms,
            max_ms,
            jitter: true,
        }
    }

    /// The same policy with jitter turned off.
    pub const fn without_jitter(self) -> Self {
        Self {
            jitter: false,
            ..self
        }
    }
}

/// Delay (ms) before the `attempt`-th redial (1-based; `0` counts as `1`).
///
/// `random` is one uniformly distributed `u32`; it is ignored when jitter is
/// off. The jittered delay is `(d * random) >> 32`, which maps `random` onto
/// `[0, d)` without the bias of `random % d`. The product is taken in `u128`,
/// so no `d` can overflow it.
///
/// Never panics or overflows: the exponential factor saturates at
/// `u64::MAX` and is then capped.
pub fn delay_ms(attempt: u32, random: u32, backoff: &Backoff) -> u64 {
    let base = backoff.base_ms;
    let cap = backoff.max_ms.max(base);
    let shift = attempt.saturating_sub(1);
    let factor = 1u64.checked_shl(shift).unwrap_or(u64::MAX);
    let d = base.saturating_mul(factor).min(cap);
    if !backoff.jitter {
        return d;
    }
    ((u128::from(d) * u128::from(random)) >> 32) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A seeded xorshift32, so jitter tests are reproducible.
    struct SeededRandom(u32);

    impl SeededRandom {
        fn next(&mut self) -> u32 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.0 = x;
            x
        }
    }

    #[test]
    fn grows_exponentially_up_to_the_cap() {
        let b = Backoff::new(100, 1_000).without_jitter();
        let delays: alloc::vec::Vec<u64> = (1..=6).map(|a| delay_ms(a, 0, &b)).collect();
        assert_eq!(delays, [100, 200, 400, 800, 1_000, 1_000]);
    }

    #[test]
    fn attempt_zero_counts_as_the_first() {
        let b = Backoff::new(100, 1_000).without_jitter();
        assert_eq!(delay_ms(0, 0, &b), delay_ms(1, 0, &b));
    }

    #[test]
    fn cap_below_base_is_a_fixed_delay() {
        let b = Backoff::new(5_000, 0).without_jitter();
        for attempt in [1, 2, 10, u32::MAX] {
            assert_eq!(delay_ms(attempt, 0, &b), 5_000);
        }
    }

    #[test]
    fn huge_attempts_and_values_do_not_overflow() {
        let b = Backoff::new(u64::MAX / 3, u64::MAX).without_jitter();
        assert_eq!(delay_ms(u32::MAX, 0, &b), u64::MAX);
        assert_eq!(delay_ms(64, 0, &b), u64::MAX);
        assert_eq!(delay_ms(65, 0, &b), u64::MAX);

        let j = Backoff::new(u64::MAX, u64::MAX);
        assert!(delay_ms(u32::MAX, u32::MAX, &j) < u64::MAX);
    }

    #[test]
    fn zero_base_is_zero() {
        let b = Backoff::new(0, 1_000);
        assert_eq!(delay_ms(5, u32::MAX, &b), 0);
        assert_eq!(delay_ms(5, u32::MAX, &b.without_jitter()), 0);
    }

    #[test]
    fn jitter_maps_the_random_range_onto_zero_to_d() {
        let b = Backoff::new(1_000, 1_000);
        assert_eq!(delay_ms(1, 0, &b), 0);
        assert_eq!(delay_ms(1, u32::MAX, &b), 999);
        assert_eq!(delay_ms(1, 1 << 31, &b), 500);
    }

    #[test]
    fn seeded_jitter_stays_below_the_unjittered_delay() {
        let b = Backoff::new(200, 30_000);
        let mut rng = SeededRandom(0x1234_5678);
        for attempt in 1..=40 {
            let ceiling = delay_ms(attempt, 0, &b.without_jitter());
            for _ in 0..50 {
                assert!(delay_ms(attempt, rng.next(), &b) < ceiling);
            }
        }
    }

    #[test]
    fn seeded_jitter_spreads_over_the_window() {
        // 4 000 draws over a 1 000 ms window: each quarter gets its share
        // (1 000 expected) within a generous margin.
        let b = Backoff::new(1_000, 1_000);
        let mut rng = SeededRandom(42);
        let mut quarters = [0u32; 4];
        for _ in 0..4_000 {
            let d = delay_ms(1, rng.next(), &b);
            quarters[(d / 250) as usize] += 1;
        }
        for q in quarters {
            assert!((800..=1_200).contains(&q), "uneven spread: {quarters:?}");
        }
    }

    #[test]
    fn same_seed_same_delays() {
        let b = Backoff::new(200, 30_000);
        let run = |seed| {
            let mut rng = SeededRandom(seed);
            (1..=10)
                .map(|a| delay_ms(a, rng.next(), &b))
                .collect::<alloc::vec::Vec<_>>()
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
    }
}
