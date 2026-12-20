//! Slow fine-tuning while playing.
//!
//! In a game Octant cannot see the target, so a single flick says little. The
//! tuner waits for many, moves in tiny steps and never strays far from the
//! calibration. That keeps the aim steady enough for muscle memory.

use std::collections::VecDeque;

use crate::direction::{nearest, normalise, Gains, DIRECTIONS, MAX_DEVIATION};
use crate::flick::Sample;
use crate::solve::solve;

/// Flicks remembered per direction.
const MEMORY: usize = 40;
/// New flicks needed before the next step.
const FLICKS_PER_STEP: usize = 20;
/// Largest change of one direction in one step.
pub const STEP: f64 = 0.005;
/// Largest distance from the calibrated gain.
pub const RANGE: f64 = 0.05;

#[derive(Debug, Default)]
pub struct Tuner {
    memory: [VecDeque<Sample>; DIRECTIONS],
    fresh: usize,
}

impl Tuner {
    /// Adds a flick. Returns new gains when it is time for a step.
    pub fn add(&mut self, sample: Sample, calibrated: &Gains, current: &Gains) -> Option<Gains> {
        let group = &mut self.memory[nearest(sample.angle)];
        if group.len() == MEMORY {
            group.pop_front();
        }
        group.push_back(sample);
        self.fresh += 1;
        if self.fresh < FLICKS_PER_STEP {
            return None;
        }
        self.fresh = 0;

        let goal = solve(self.memory.iter().flatten(), MAX_DEVIATION).gains;
        let mut next: Gains = std::array::from_fn(|i| {
            // Too few flicks in this direction: stay put.
            if self.memory[i].len() < MEMORY / 4 {
                return current[i];
            }
            let step = (goal[i] - current[i]).clamp(-STEP, STEP);
            (current[i] + step).clamp(calibrated[i] - RANGE, calibrated[i] + RANGE)
        });
        next = normalise(next, MAX_DEVIATION);
        (next != *current).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direction::NEUTRAL;
    use crate::solve::tests::{player, Noise};

    #[test]
    fn moves_slowly_towards_the_bias_and_stays_near_the_calibration() {
        let bias = [1.12, 1.0, 1.0, 1.0, 0.9, 1.0, 1.0, 1.0];
        let mut noise = Noise(11);
        let mut tuner = Tuner::default();
        let mut gains = NEUTRAL;
        for _ in 0..60 {
            let mut round = player(&bias, &gains, 5, &mut noise);
            round.rotate_left(3);
            for sample in round {
                if let Some(next) = tuner.add(sample, &NEUTRAL, &gains) {
                    for i in 0..DIRECTIONS {
                        // Keeping the average at 1 can add a little to a step.
                        assert!((next[i] - gains[i]).abs() < STEP * 2.0);
                    }
                    gains = next;
                }
            }
        }
        assert!(gains[0] < 0.97 && gains[4] > 1.03, "{gains:?}");
        assert!(
            gains.iter().all(|g| (g - 1.0).abs() < RANGE + STEP * 2.0),
            "{gains:?}"
        );
    }
}
