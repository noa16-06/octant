//! The target trainer: which targets appear, and what the clicks say.
//!
//! The player clicks a centre target, then one in some direction, then the
//! centre again. Both ways count, so every pair gives two flicks.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::direction::{centre, DIRECTIONS};
use crate::flick::{Flick, Sample};
use crate::stats::Summary;
use crate::Vec2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Octant is off, to measure how the player really aims.
    Calibrate,
    /// Octant switches on and off at random without telling the player. That
    /// is the fair way to find out whether the profile helps.
    BlindTest,
}

/// A click as the daemon saw it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Click {
    pub id: u64,
    pub t_us: u64,
    pub position: Vec2,
    pub flick: Option<Flick>,
}

#[derive(Debug, Clone, Copy)]
struct Spot {
    offset: Vec2,
    with_profile: bool,
}

#[derive(Debug, Clone, Copy)]
struct Shot {
    sample: Option<Sample>,
    with_profile: bool,
    time_ms: f64,
    first_try: bool,
}

/// Result for one half of a blind test, or for a whole calibration.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub summary: Summary,
    pub targets: usize,
    /// Average time from one target to the next.
    pub time_ms: f64,
    /// Uncertainty of that average (one standard error).
    pub time_error_ms: f64,
    pub first_try: f64,
}

#[derive(Debug)]
pub struct Trainer {
    mode: Mode,
    home: Vec2,
    radius: f64,
    spots: Vec<Spot>,
    index: usize,
    outbound: bool,
    missed: bool,
    last_hit: Option<u64>,
    shots: Vec<Shot>,
}

impl Trainer {
    /// `reach` is the largest target distance and `radius` the target size,
    /// both in counts.
    pub fn new(mode: Mode, home: Vec2, reach: f64, radius: f64, rounds: usize, seed: u64) -> Self {
        let mut random = Random(seed | 1);
        let mut spots = Vec::new();
        for _ in 0..rounds {
            // Each round holds every direction at two distances. In a blind
            // test each of those appears once with and once without profile.
            let mut round = Vec::new();
            for direction in 0..DIRECTIONS {
                for distance in [0.6, 0.9] {
                    let halves: &[bool] = match mode {
                        Mode::Calibrate => &[false],
                        Mode::BlindTest => &[false, true],
                    };
                    for &with_profile in halves {
                        let angle = centre(direction) + (random.unit() - 0.5) * TAU / 16.0;
                        let length = reach * (distance + (random.unit() - 0.5) * 0.2);
                        round.push(Spot {
                            offset: [angle.cos() * length, -angle.sin() * length],
                            with_profile,
                        });
                    }
                }
            }
            for i in (1..round.len()).rev() {
                round.swap(i, (random.unit() * (i + 1) as f64) as usize);
            }
            spots.extend(round);
        }
        Self {
            mode,
            home,
            radius,
            spots,
            index: 0,
            outbound: false,
            missed: false,
            last_hit: None,
            shots: Vec::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn radius(&self) -> f64 {
        self.radius
    }

    /// Current target, or nothing when all are done.
    pub fn target(&self) -> Option<Vec2> {
        let spot = self.spots.get(self.index)?;
        Some(if self.outbound {
            [self.home[0] + spot.offset[0], self.home[1] + spot.offset[1]]
        } else {
            self.home
        })
    }

    /// Whether the profile should act on the way to the current target.
    pub fn with_profile(&self) -> bool {
        self.spots.get(self.index).is_some_and(|s| s.with_profile)
    }

    /// Finished share, from 0 to 1.
    pub fn progress(&self) -> f64 {
        self.index as f64 / self.spots.len().max(1) as f64
    }

    /// Takes a click and returns whether it hit.
    pub fn click(&mut self, click: &Click) -> bool {
        let Some(target) = self.target() else {
            return false;
        };
        let miss = (click.position[0] - target[0]).hypot(click.position[1] - target[1]);
        let hit = miss <= self.radius;

        // The very first click only starts the run.
        if let Some(since) = self.last_hit {
            if !self.missed {
                self.shots.push(Shot {
                    sample: click.flick.and_then(|f| f.against(target)),
                    with_profile: self.with_profile(),
                    time_ms: 0.0,
                    first_try: hit,
                });
            }
            if hit {
                if let Some(shot) = self.shots.last_mut() {
                    shot.time_ms = click.t_us.saturating_sub(since) as f64 / 1000.0;
                }
            }
        }
        self.missed = !hit && self.last_hit.is_some();
        if hit {
            self.last_hit = Some(click.t_us);
            // The way out and the way back belong to one spot.
            if self.outbound {
                self.outbound = false;
                self.index += 1;
            } else {
                self.outbound = true;
            }
        }
        hit
    }

    pub fn samples(&self) -> impl Iterator<Item = &Sample> {
        self.shots.iter().filter_map(|s| s.sample.as_ref())
    }

    /// Score over the targets played with or without the profile.
    pub fn score(&self, with_profile: bool) -> Score {
        let shots: Vec<&Shot> = self
            .shots
            .iter()
            .filter(|s| s.with_profile == with_profile && s.time_ms > 0.0)
            .collect();
        let n = shots.len() as f64;
        let mean = |total: f64| if n > 0.0 { total / n } else { 0.0 };
        let time_ms = mean(shots.iter().map(|s| s.time_ms).sum());
        let variance = shots
            .iter()
            .map(|s| (s.time_ms - time_ms).powi(2))
            .sum::<f64>()
            / (n - 1.0).max(1.0);
        Score {
            summary: Summary::new(shots.iter().filter_map(|s| s.sample.as_ref())),
            targets: shots.len(),
            time_ms,
            time_error_ms: if n > 0.0 { (variance / n).sqrt() } else { 0.0 },
            first_try: mean(shots.iter().filter(|s| s.first_try).count() as f64),
        }
    }
}

struct Random(u64);

impl Random {
    /// Next number from 0 up to 1 (xorshift).
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direction::nearest;

    fn click_at(id: u64, position: Vec2) -> Click {
        Click {
            id,
            t_us: id * 500_000,
            position,
            flick: None,
        }
    }

    #[test]
    fn covers_every_direction_equally_and_finishes() {
        let mut trainer = Trainer::new(Mode::BlindTest, [10.0, 20.0], 300.0, 12.0, 2, 99);
        let mut seen = [[0; DIRECTIONS]; 2];
        let mut id = 0;
        while let Some(target) = trainer.target() {
            id += 1;
            assert!(id < 1000, "never finishes");
            if target != [10.0, 20.0] {
                let angle = crate::direction::angle(target[0] - 10.0, target[1] - 20.0);
                seen[usize::from(trainer.with_profile())][nearest(angle)] += 1;
            }
            assert!(trainer.click(&click_at(id, target)));
        }
        assert_eq!(seen, [[4; DIRECTIONS]; 2]);
        assert_eq!(trainer.progress(), 1.0);
        let (off, on) = (trainer.score(false), trainer.score(true));
        // The click that starts the run is not a shot.
        assert_eq!(off.targets + on.targets, 127);
        assert_eq!(on.time_ms, 500.0);
        assert_eq!(on.first_try, 1.0);
    }

    #[test]
    fn a_miss_keeps_the_target_and_counts_the_whole_time() {
        let mut trainer = Trainer::new(Mode::Calibrate, [0.0; 2], 300.0, 12.0, 1, 5);
        assert!(trainer.click(&click_at(1, [0.0; 2])));
        let target = trainer.target().unwrap();
        assert!(!trainer.click(&click_at(2, [target[0] + 50.0, target[1]])));
        assert!(!trainer.click(&click_at(3, [target[0] + 20.0, target[1]])));
        assert_eq!(trainer.target(), Some(target));
        assert!(trainer.click(&click_at(4, target)));
        let score = trainer.score(false);
        assert_eq!(
            (score.targets, score.time_ms, score.first_try),
            (1, 1500.0, 0.0)
        );
    }
}
