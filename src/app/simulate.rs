//! Synthetic readings for working on the widget without a band.
//!
//! The numbers follow a slow drift between resting and active ranges so the
//! graph looks like a real recording rather than noise.

use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tracing::debug;

use crate::app::state::AppState;
use miband_heart_rate::Link;
use miband_heart_rate::measurement::Contact;

/// Bands report about once a second.
const INTERVAL: Duration = Duration::from_secs(1);

const RESTING: f64 = 62.0;
const ACTIVE: f64 = 138.0;
/// How long the generator holds one target before drifting towards a new one.
const HOLD_TICKS: u64 = 14;
/// How quickly the current value closes the gap to the target each tick.
const EASING: f64 = 0.11;

/// A small linear congruential generator.
///
/// Seeded with a constant so a recording made for a screenshot looks the same
/// every time.
struct Lcg(u64);

impl Lcg {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A value in `0.0..1.0`.
    fn next_unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // The high bits of an LCG are the well-behaved ones.
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }

    fn next_in(&mut self, low: f64, high: f64) -> f64 {
        low + self.next_unit() * (high - low)
    }
}

/// Produces one plausible reading per call.
pub struct Generator {
    rng: Lcg,
    current: f64,
    target: f64,
    ticks: u64,
}

impl Default for Generator {
    fn default() -> Self {
        Self::new()
    }
}

impl Generator {
    pub fn new() -> Self {
        Self {
            rng: Lcg::new(0x5EED_1234_ABCD_0001),
            current: 74.0,
            target: 78.0,
            ticks: 0,
        }
    }

    pub fn next(&mut self) -> u16 {
        if self.ticks.is_multiple_of(HOLD_TICKS) {
            self.target = self.rng.next_in(RESTING, ACTIVE);
        }
        self.ticks = self.ticks.wrapping_add(1);

        // Ease towards the target, add a slow breathing swell, then a beat of
        // noise, so the trace reads as a recording rather than a ramp.
        self.current += (self.target - self.current) * EASING;
        let breathing = (self.ticks as f64 / 9.0).sin() * 1.6;
        let noise = self.rng.next_in(-0.9, 0.9);

        (self.current + breathing + noise)
            .round()
            .clamp(RESTING - 6.0, ACTIVE + 6.0) as u16
    }
}

/// Feeds synthetic readings into the shared state until told to stop.
pub async fn run(state: AppState, shutdown: CancellationToken) {
    debug!("using synthetic heart rate data");
    state.set_link(Link::Simulated);

    let mut generator = Generator::new();
    let mut ticker = tokio::time::interval(INTERVAL);

    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => {
                state.set_link(Link::Idle);
                return;
            }
            _ = ticker.tick() => {
                state.push_sample(generator.next(), Contact::Detected);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_a_believable_range() {
        let mut generator = Generator::new();
        for _ in 0..2_000 {
            let bpm = generator.next();
            assert!((50..=150).contains(&bpm), "{bpm} bpm is not believable");
        }
    }

    #[test]
    fn moves_gradually_rather_than_jumping() {
        let mut generator = Generator::new();
        let mut previous = generator.next();

        for _ in 0..2_000 {
            let bpm = generator.next();
            let jump = bpm.abs_diff(previous);
            assert!(jump <= 8, "jumped {jump} bpm in one second");
            previous = bpm;
        }
    }

    #[test]
    fn actually_varies() {
        let mut generator = Generator::new();
        let values: Vec<u16> = (0..300).map(|_| generator.next()).collect();
        let low = values.iter().copied().min().expect("values");
        let high = values.iter().copied().max().expect("values");
        assert!(
            high - low > 20,
            "the trace should move around, got {low}..{high}"
        );
    }

    #[test]
    fn repeats_exactly_so_screenshots_are_reproducible() {
        let first: Vec<u16> = (0..50).map(|_| Generator::new().next()).collect();
        let second: Vec<u16> = (0..50).map(|_| Generator::new().next()).collect();
        assert_eq!(first, second);
    }
}
