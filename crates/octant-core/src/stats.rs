//! Figures shown to the player.

use serde::{Deserialize, Serialize};

use crate::direction::{nearest, DIRECTIONS};
use crate::flick::{Sample, CLEAN};
use crate::solve::median;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub flicks: usize,
    /// Shares of all flicks, adding up to 1.
    pub clean: f64,
    pub over: f64,
    pub under: f64,
    /// Typical size of the miss, whichever way it went.
    pub miss: f64,
    /// Median over- or undershoot per direction.
    pub by_direction: [Option<f64>; DIRECTIONS],
    pub flicks_by_direction: [usize; DIRECTIONS],
    pub correction_ms: f64,
    pub total_ms: f64,
    pub peak_mm_s: f64,
}

impl Summary {
    pub fn new<'a>(samples: impl IntoIterator<Item = &'a Sample>) -> Self {
        let samples: Vec<&Sample> = samples.into_iter().collect();
        if samples.is_empty() {
            return Self::default();
        }
        let total = samples.len() as f64;
        let share =
            |test: fn(f64) -> bool| samples.iter().filter(|s| test(s.error)).count() as f64 / total;
        let middle = |value: fn(&Sample) -> f64| {
            median(&mut samples.iter().map(|s| value(s)).collect::<Vec<_>>()).unwrap_or(0.0)
        };
        let mut groups: [Vec<f64>; DIRECTIONS] = Default::default();
        for sample in &samples {
            groups[nearest(sample.angle)].push(sample.error);
        }
        Self {
            flicks: samples.len(),
            clean: share(|e| e.abs() <= CLEAN),
            over: share(|e| e > CLEAN),
            under: share(|e| e < -CLEAN),
            miss: middle(|s| s.error.abs()),
            flicks_by_direction: std::array::from_fn(|i| groups[i].len()),
            by_direction: std::array::from_fn(|i| median(&mut groups[i])),
            correction_ms: middle(|s| s.correction_ms),
            total_ms: middle(|s| s.total_ms),
            peak_mm_s: middle(|s| s.peak_mm_s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_flicks_into_clean_over_and_under() {
        let sample = |error, angle| Sample {
            angle,
            error,
            ideal_gain: 1.0,
            correction_ms: 100.0,
            total_ms: 300.0,
            peak_mm_s: 400.0,
        };
        let summary = Summary::new(&[
            sample(0.2, 0.0),
            sample(0.1, 0.0),
            sample(-0.1, 3.1),
            sample(0.01, 3.1),
        ]);
        assert_eq!(
            (summary.clean, summary.over, summary.under),
            (0.25, 0.5, 0.25)
        );
        assert!((summary.by_direction[0].unwrap() - 0.15).abs() < 1e-9);
        assert_eq!(summary.by_direction[2], None);
        assert_eq!(Summary::new(&[]), Summary::default());
    }
}
