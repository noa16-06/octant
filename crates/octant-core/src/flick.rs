//! Finds the flick that led to a click.
//!
//! A flick has two parts: one fast main movement, then small corrections until
//! the click. How far the main movement lands past or short of the target says
//! whether the player overshoots or undershoots in that direction.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::direction::angle;
use crate::Vec2;

const WINDOW_US: u64 = 1_000_000;
const BIN_US: u64 = 2_000;
const BINS: usize = (WINDOW_US / BIN_US) as usize;
/// Width of the smoothing for the speed curve, in bins.
const SMOOTHING: f64 = 4.0;

/// Slower or shorter than this is not a flick.
const MIN_PEAK_MM_S: f64 = 80.0;
const MIN_DISTANCE_MM: f64 = 4.0;
const PRIMARY_MS: std::ops::RangeInclusive<f64> = 30.0..=450.0;
const MAX_CORRECTION_MS: f64 = 600.0;

/// Slower than this is standing still, and standing still for this long
/// separates one movement from the next.
const REST_MM_S: f64 = 8.0;
const PAUSE_MS: usize = 200;

/// Overshooting or undershooting by less than this counts as a clean flick.
pub const CLEAN: f64 = 0.05;

/// One mouse report: what the hand did and what the game received.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub t_us: u64,
    pub hand: Vec2,
    pub out: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Flick {
    /// Cursor position where the flick began.
    pub start: Vec2,
    /// Cursor position at the click.
    pub click: Vec2,
    /// Main movement, as the hand made it and as the game received it.
    pub primary_hand: Vec2,
    pub primary_out: Vec2,
    pub peak_mm_s: f64,
    pub correction_ms: f64,
    pub total_ms: f64,
}

/// What one flick says about the player's aim.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub angle: f64,
    /// Share of the distance overshot (positive) or undershot (negative).
    pub error: f64,
    /// The gain with which the same hand movement would have landed exactly.
    pub ideal_gain: f64,
    pub correction_ms: f64,
    pub total_ms: f64,
    pub peak_mm_s: f64,
}

impl Flick {
    /// Judges the flick against a target. While playing, the target is unknown
    /// and the click position stands in for it.
    pub fn against(&self, target: Vec2) -> Option<Sample> {
        let wanted = [target[0] - self.start[0], target[1] - self.start[1]];
        let distance = wanted[0].hypot(wanted[1]);
        let landed = self.primary_out[0].hypot(self.primary_out[1]);
        if distance < 1.0 || landed < 1.0 {
            return None;
        }
        let unit = [wanted[0] / distance, wanted[1] / distance];
        let along = |v: Vec2| v[0] * unit[0] + v[1] * unit[1];
        let (out, hand) = (along(self.primary_out), along(self.primary_hand));
        let aimed_elsewhere = out / landed < 0.87; // more than 30° off
        let reach = out / distance;
        if aimed_elsewhere || hand <= 0.0 || !(0.5..=1.5).contains(&reach) {
            return None;
        }
        Some(Sample {
            angle: angle(wanted[0], wanted[1]),
            error: reach - 1.0,
            ideal_gain: distance / hand,
            correction_ms: self.correction_ms,
            total_ms: self.total_ms,
            peak_mm_s: self.peak_mm_s,
        })
    }
}

/// Remembers the last second of movement.
#[derive(Debug)]
pub struct Detector {
    mm_per_count: f64,
    reports: VecDeque<Report>,
    position: Vec2,
}

impl Detector {
    pub fn new(dpi: u32) -> Self {
        Self {
            mm_per_count: 25.4 / f64::from(dpi.max(1)),
            reports: VecDeque::new(),
            position: [0.0; 2],
        }
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.mm_per_count = 25.4 / f64::from(dpi.max(1));
        self.reports.clear();
    }

    /// Where the cursor is, counted from the first report.
    pub fn position(&self) -> Vec2 {
        self.position
    }

    pub fn push(&mut self, report: Report) {
        self.position[0] += report.out[0];
        self.position[1] += report.out[1];
        self.reports.push_back(report);
        while let Some(first) = self.reports.front() {
            if report.t_us.saturating_sub(first.t_us) <= WINDOW_US {
                break;
            }
            self.reports.pop_front();
        }
    }

    /// Current hand speed in mm/s, averaged over the last 50 ms.
    pub fn speed(&self, now_us: u64) -> f64 {
        const SPAN_US: u64 = 50_000;
        let counts: f64 = self
            .reports
            .iter()
            .rev()
            .take_while(|r| now_us.saturating_sub(r.t_us) < SPAN_US)
            .map(|r| r.hand[0].hypot(r.hand[1]))
            .sum();
        counts * self.mm_per_count / (SPAN_US as f64 / 1e6)
    }

    /// Looks back from a click. Returns nothing if no clean flick led to it,
    /// for example while tracking, spraying or still moving.
    pub fn click(&self, now_us: u64) -> Option<Flick> {
        let begin = now_us.saturating_sub(WINDOW_US);
        let mut hand = vec![[0.0; 2]; BINS];
        let mut out = vec![[0.0; 2]; BINS];
        for report in &self.reports {
            if report.t_us < begin || report.t_us > now_us {
                continue;
            }
            let bin = (((report.t_us - begin) / BIN_US) as usize).min(BINS - 1);
            for axis in 0..2 {
                hand[bin][axis] += report.hand[axis];
                out[bin][axis] += report.out[axis];
            }
        }

        let velocity = smooth(&hand);
        let speed: Vec<f64> = velocity.iter().map(|v| v[0].hypot(v[1])).collect();
        let begin = last_movement(
            &speed,
            REST_MM_S / self.mm_per_count * (BIN_US as f64 / 1e6),
        )?;
        let fastest = speed[begin..].iter().copied().fold(0.0, f64::max);
        // Flicks can also follow each other without a pause. The last strong
        // one belongs to this click; corrections are less than half as fast.
        let peak = (begin..BINS).rev().find(|&i| {
            speed[i] >= fastest * 0.5
                && (i == 0 || speed[i] >= speed[i - 1])
                && (i + 1 == BINS || speed[i] >= speed[i + 1])
        })?;
        let top = speed[peak];
        let peak_mm_s = top * self.mm_per_count / (BIN_US as f64 / 1e6);
        if peak_mm_s < MIN_PEAK_MM_S {
            return None;
        }

        let unit = [velocity[peak][0] / top, velocity[peak][1] / top];
        let forward = |i: usize| velocity[i][0] * unit[0] + velocity[i][1] * unit[1];
        let first = (0..peak).rev().find(|&i| forward(i) < top * 0.05)? + 1;
        // Without an end before the click, the player clicked mid-movement.
        let last = (peak..BINS).find(|&i| forward(i) < top * 0.10)?;

        let ms = |bins: usize| bins as f64 * BIN_US as f64 / 1000.0;
        let correction_ms = ms(BINS - last);
        let primary_hand = sum(&hand[first..last]);
        let distance_mm = primary_hand[0].hypot(primary_hand[1]) * self.mm_per_count;
        if !PRIMARY_MS.contains(&ms(last - first))
            || correction_ms > MAX_CORRECTION_MS
            || distance_mm < MIN_DISTANCE_MM
        {
            return None;
        }

        let since_start = sum(&out[first..]);
        Some(Flick {
            start: [
                self.position[0] - since_start[0],
                self.position[1] - since_start[1],
            ],
            click: self.position,
            primary_hand,
            primary_out: sum(&out[first..last]),
            peak_mm_s,
            correction_ms,
            total_ms: ms(BINS - first),
        })
    }
}

/// Where the movement before the click began, ignoring everything that came
/// before a pause. Nothing if the mouse did not move at all.
fn last_movement(speed: &[f64], rest: f64) -> Option<usize> {
    let pause = PAUSE_MS * 1000 / BIN_US as usize;
    let mut begin = speed.iter().rposition(|s| *s > rest)?;
    for i in (0..begin).rev() {
        if speed[i] > rest {
            begin = i;
        } else if begin - i >= pause {
            break;
        }
    }
    Some(begin)
}

fn sum(bins: &[Vec2]) -> Vec2 {
    bins.iter()
        .fold([0.0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
}

/// Gaussian smoothing, so single-count reports become a usable speed curve.
fn smooth(bins: &[Vec2]) -> Vec<Vec2> {
    let reach = (SMOOTHING * 3.0) as usize;
    let weights: Vec<f64> = (0..=reach)
        .map(|d| (-0.5 * (d as f64 / SMOOTHING).powi(2)).exp())
        .collect();
    (0..bins.len())
        .map(|i| {
            let (mut total, mut weight_sum) = ([0.0; 2], 0.0);
            let range = i.saturating_sub(reach)..(i + reach + 1).min(bins.len());
            for j in range {
                let weight = weights[i.abs_diff(j)];
                total[0] += bins[j][0] * weight;
                total[1] += bins[j][1] * weight;
                weight_sum += weight;
            }
            [total[0] / weight_sum, total[1] / weight_sum]
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Smooth start-to-stop movement, the usual model for a human reach.
    fn reach(t: f64) -> f64 {
        t.powi(3) * (10.0 - 15.0 * t + 6.0 * t * t)
    }

    /// Plays whole-count movements into a detector: (counts x, counts y, ms).
    pub fn play(detector: &mut Detector, t: &mut u64, parts: &[(f64, f64, u64)], every_us: u64) {
        for &(x, y, ms) in parts {
            let steps = ms * 1000 / every_us;
            let mut sent = [0.0; 2];
            for step in 1..=steps {
                *t += every_us;
                let share = reach(step as f64 / steps as f64);
                let delta = [(x * share - sent[0]).round(), (y * share - sent[1]).round()];
                sent = [sent[0] + delta[0], sent[1] + delta[1]];
                if delta != [0.0; 2] {
                    detector.push(Report {
                        t_us: *t,
                        hand: delta,
                        out: delta,
                    });
                }
            }
        }
    }

    fn flick(parts: &[(f64, f64, u64)], every_us: u64) -> Option<Flick> {
        let mut detector = Detector::new(800);
        let mut t = 5_000_000;
        play(&mut detector, &mut t, parts, every_us);
        detector.click(t)
    }

    #[test]
    fn measures_overshoot_and_undershoot_at_common_report_rates() {
        for every_us in [125, 1000, 2000, 8000] {
            let over = flick(
                &[(440.0, 0.0, 160), (-40.0, 0.0, 120), (0.0, 0.0, 60)],
                every_us,
            )
            .unwrap();
            let error = over.against(over.click).unwrap().error;
            assert!((error - 0.10).abs() < 0.025, "{every_us} µs: {error}");

            let under = flick(
                &[
                    (0.0, -360.0, 160),
                    (0.0, 0.0, 40),
                    (0.0, -40.0, 100),
                    (0.0, 0.0, 60),
                ],
                every_us,
            )
            .unwrap();
            let sample = under.against(under.click).unwrap();
            assert!(
                (sample.error + 0.10).abs() < 0.025,
                "{every_us} µs: {}",
                sample.error
            );
            assert_eq!(crate::direction::nearest(sample.angle), 2);
        }
    }

    #[test]
    fn uses_the_last_of_two_flicks() {
        let found = flick(
            &[
                (500.0, 0.0, 150),
                (0.0, 0.0, 120),
                (0.0, 400.0, 150),
                (0.0, 0.0, 60),
            ],
            1000,
        )
        .unwrap();
        assert_eq!(
            crate::direction::nearest(found.against(found.click).unwrap().angle),
            6
        );
    }

    #[test]
    fn a_fast_turn_before_the_flick_does_not_hide_it() {
        let found = flick(
            &[
                (1500.0, 0.0, 150),
                (0.0, 0.0, 300),
                (0.0, 440.0, 160),
                (0.0, -40.0, 120),
                (0.0, 0.0, 60),
            ],
            1000,
        )
        .unwrap();
        let sample = found.against(found.click).unwrap();
        assert_eq!(crate::direction::nearest(sample.angle), 6);
        assert!((sample.error - 0.10).abs() < 0.025, "{}", sample.error);
    }

    #[test]
    fn ignores_clicks_without_a_finished_flick() {
        assert!(flick(&[(0.0, 0.0, 300)], 1000).is_none(), "standing still");
        assert!(flick(&[(60.0, 0.0, 900)], 1000).is_none(), "slow tracking");
        let mut detector = Detector::new(800);
        let mut t = 5_000_000;
        play(&mut detector, &mut t, &[(400.0, 0.0, 160)], 1000);
        assert!(detector.click(t - 80_000).is_none(), "clicked mid-movement");
    }

    #[test]
    fn ignores_flicks_that_went_somewhere_else() {
        let found = flick(&[(400.0, 0.0, 160), (0.0, 0.0, 60)], 1000).unwrap();
        assert!(found.against([0.0, -400.0]).is_none());
    }
}
