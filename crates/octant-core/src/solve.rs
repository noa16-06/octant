//! Works out the gains from a set of flicks.

use crate::direction::{nearest, normalise, Gains, DIRECTIONS, NEUTRAL};
use crate::flick::Sample;

/// Directions with fewer flicks than this are left alone.
pub const MIN_SAMPLES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solution {
    pub gains: Gains,
    /// The gain that would suit all directions at once. This is advice only:
    /// Octant never changes the overall sensitivity by itself.
    pub overall: f64,
}

/// Evens the directions out against each other.
///
/// Flicks vary a lot from one to the next, so each direction uses its median,
/// and a difference only counts as far as it stands out from its own spread.
/// A player without a real bias therefore stays near 1 in every direction.
pub fn solve<'a>(samples: impl IntoIterator<Item = &'a Sample>, limit: f64) -> Solution {
    let mut groups: [Vec<f64>; DIRECTIONS] = Default::default();
    for sample in samples {
        if sample.ideal_gain > 0.0 && sample.ideal_gain.is_finite() {
            groups[nearest(sample.angle)].push(sample.ideal_gain.ln());
        }
    }

    let centres: [Option<(f64, f64)>; DIRECTIONS] = std::array::from_fn(|i| {
        let group = &mut groups[i];
        if group.len() < MIN_SAMPLES {
            return None;
        }
        let middle = median(group)?;
        let mut distances: Vec<f64> = group.iter().map(|v| (v - middle).abs()).collect();
        // Spread of a normal distribution from its median distance, then the
        // standard error of a median.
        let spread = median(&mut distances)? * 1.4826;
        Some((middle, 1.2533 * spread / (group.len() as f64).sqrt()))
    });

    let known: Vec<f64> = centres.iter().flatten().map(|c| c.0).collect();
    if known.is_empty() {
        return Solution {
            gains: NEUTRAL,
            overall: 1.0,
        };
    }
    let overall = known.iter().sum::<f64>() / known.len() as f64;

    let mut gains = NEUTRAL;
    for (gain, centre) in gains.iter_mut().zip(centres) {
        let Some((middle, error)) = centre else {
            continue;
        };
        let difference = middle - overall;
        if difference.abs() > error {
            let trust = 1.0 - (error / difference).powi(2);
            *gain = (difference * trust).exp();
        }
    }
    Solution {
        gains: normalise(gains, limit),
        overall: overall.exp(),
    }
}

pub(crate) fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2.0
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::direction::{centre, gain_at, MAX_DEVIATION};

    /// Repeatable noise, roughly normal with a spread of 1.
    pub struct Noise(pub u64);
    impl Noise {
        pub fn next(&mut self) -> f64 {
            let mut total = 0.0;
            for _ in 0..12 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                total += (self.0 >> 11) as f64 / (1u64 << 53) as f64;
            }
            total - 6.0
        }
    }

    /// A player who reaches `bias` times as far as intended in each direction.
    pub fn player(
        bias: &Gains,
        gains: &Gains,
        per_direction: usize,
        noise: &mut Noise,
    ) -> Vec<Sample> {
        let mut samples = Vec::new();
        for (i, bias) in bias.iter().enumerate() {
            for _ in 0..per_direction {
                let angle = centre(i);
                let reach = bias * (1.0 + 0.08 * noise.next());
                samples.push(Sample {
                    angle,
                    error: reach * gain_at(gains, angle) - 1.0,
                    ideal_gain: 1.0 / reach,
                    correction_ms: 120.0,
                    total_ms: 400.0,
                    peak_mm_s: 500.0,
                });
            }
        }
        samples
    }

    #[test]
    fn evens_out_a_biased_player() {
        let bias = [1.08, 1.0, 0.92, 1.0, 1.06, 0.97, 1.0, 0.95];
        let mut noise = Noise(42);
        let solution = solve(&player(&bias, &NEUTRAL, 24, &mut noise), MAX_DEVIATION);
        let spread = |gains: &Gains| {
            let reach: Vec<f64> = (0..8).map(|i| bias[i] * gains[i]).collect();
            let mean = reach.iter().sum::<f64>() / 8.0;
            (reach.iter().map(|r| (r / mean - 1.0).powi(2)).sum::<f64>() / 8.0).sqrt()
        };
        let (before, after) = (spread(&NEUTRAL), spread(&solution.gains));
        assert!(after < before * 0.5, "before {before:.4}, after {after:.4}");
        assert!(solution.gains[0] < 0.97 && solution.gains[2] > 1.03);
    }

    #[test]
    fn leaves_an_unbiased_player_almost_alone() {
        let (mut total, mut runs) = (0.0, 0.0);
        for seed in 1..=100 {
            let mut noise = Noise(seed * 7919);
            let gains = solve(&player(&NEUTRAL, &NEUTRAL, 24, &mut noise), MAX_DEVIATION).gains;
            total += gains.iter().map(|g| (g - 1.0).abs()).sum::<f64>() / 8.0;
            runs += 1.0;
        }
        assert!(total / runs < 0.012, "average change {}", total / runs);
    }

    #[test]
    fn reports_a_general_overshoot_without_applying_it() {
        let mut noise = Noise(3);
        let solution = solve(&player(&[1.1; 8], &NEUTRAL, 30, &mut noise), MAX_DEVIATION);
        assert!((solution.overall - 1.0 / 1.1).abs() < 0.02);
        assert!((solution.gains.iter().sum::<f64>() / 8.0 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn needs_enough_flicks() {
        let mut noise = Noise(9);
        let few = player(
            &[1.2, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            &NEUTRAL,
            MIN_SAMPLES - 1,
            &mut noise,
        );
        assert_eq!(solve(&few, MAX_DEVIATION).gains, NEUTRAL);
        assert_eq!(solve(&[], MAX_DEVIATION).gains, NEUTRAL);
    }
}
