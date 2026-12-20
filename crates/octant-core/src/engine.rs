//! Turns each mouse report into a scaled one. This runs for every report, so it
//! neither allocates nor waits.

use crate::direction::{angle, gain_at, Gains};

/// How long past movement counts towards the current heading.
const HEADING_MEMORY_US: f64 = 12_000.0;

/// After this long without movement the old heading means nothing.
const HEADING_EXPIRES_US: u64 = 60_000;

#[derive(Debug, Default)]
pub struct Engine {
    heading: [f64; 2],
    last_us: u64,
    remainder: [f64; 2],
}

impl Engine {
    /// Scales one report by the gain for the direction the hand is moving in.
    ///
    /// A single report is often just one count, so its own angle is only ever a
    /// multiple of 45°. The gain therefore follows a short average. The
    /// movement itself is never delayed or smoothed.
    pub fn process(&mut self, dx: i32, dy: i32, now_us: u64, gains: &Gains) -> (i32, i32) {
        if dx == 0 && dy == 0 {
            return (0, 0);
        }
        let (x, y) = (f64::from(dx), f64::from(dy));
        let elapsed = now_us.saturating_sub(self.last_us);
        self.last_us = now_us;

        let turned_back = self.heading[0] * x + self.heading[1] * y < 0.0;
        if turned_back || elapsed > HEADING_EXPIRES_US {
            self.heading = [x, y];
        } else {
            let keep = (-(elapsed as f64) / HEADING_MEMORY_US).exp();
            self.heading = [self.heading[0] * keep + x, self.heading[1] * keep + y];
        }

        let gain = gain_at(gains, angle(self.heading[0], self.heading[1]));
        (self.emit(0, x * gain), self.emit(1, y * gain))
    }

    /// Forgets leftovers, for when scaling is switched off.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Mice report whole counts, so the fraction is carried to the next report.
    fn emit(&mut self, axis: usize, value: f64) -> i32 {
        let total = value + self.remainder[axis];
        let whole = total.round();
        self.remainder[axis] = total - whole;
        whole as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direction::NEUTRAL;

    /// Sends a straight line in whole counts and returns (sent, received).
    fn line(gains: &Gains, degrees: f64, counts: f64, steps: u64) -> ([f64; 2], [f64; 2]) {
        let mut engine = Engine::default();
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (mut sent, mut got) = ([0.0; 2], [0.0; 2]);
        for step in 1..=steps {
            let along = counts * step as f64 / steps as f64;
            let dx = (along * cos - sent[0]).round();
            let dy = (-along * sin - sent[1]).round();
            let out = engine.process(dx as i32, dy as i32, step * 1000, gains);
            sent = [sent[0] + dx, sent[1] + dy];
            got = [got[0] + f64::from(out.0), got[1] + f64::from(out.1)];
        }
        (sent, got)
    }

    #[test]
    fn neutral_gains_change_nothing() {
        let mut engine = Engine::default();
        for (i, (dx, dy)) in [(1, 0), (-3, 7), (0, 0), (120, -44), (-1, -1)]
            .into_iter()
            .enumerate()
        {
            assert_eq!(engine.process(dx, dy, i as u64 * 125, &NEUTRAL), (dx, dy));
        }
    }

    #[test]
    fn slow_movement_loses_no_counts() {
        let mut gains = NEUTRAL;
        gains[0] = 0.9;
        // One count per report: rounding each on its own would undo the gain.
        let (_, got) = line(&gains, 0.0, 1000.0, 1000);
        assert!((got[0] - 900.0).abs() <= 1.0, "{got:?}");
    }

    #[test]
    fn in_between_angles_get_the_in_between_gain() {
        let gains = [1.1, 0.9, 1.1, 0.9, 1.1, 0.9, 1.1, 0.9];
        for degrees in [0.0, 22.5, 45.0, 100.0, 200.0, 315.0] {
            let expected = gain_at(&gains, f64::to_radians(degrees));
            let (sent, got) = line(&gains, degrees, 800.0, 160);
            let ratio = got[0].hypot(got[1]) / sent[0].hypot(sent[1]);
            assert!(
                (ratio - expected).abs() < 0.015,
                "{degrees}°: {ratio} vs {expected}"
            );
        }
    }

    #[test]
    fn turning_back_switches_the_gain_at_once() {
        let mut gains = NEUTRAL;
        gains[0] = 1.1;
        gains[4] = 0.9;
        let mut engine = Engine::default();
        for i in 0..50 {
            engine.process(20, 0, i * 1000, &gains);
        }
        let out: i32 = (50..60)
            .map(|i| engine.process(-20, 0, i * 1000, &gains).0)
            .sum();
        assert!((out + 180).abs() <= 1, "{out}");
    }
}
