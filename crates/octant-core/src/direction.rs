//! The eight directions and the gain curve that runs through them.

use std::f64::consts::TAU;

pub const DIRECTIONS: usize = 8;

/// One sensitivity multiplier per direction, in the order of [`NAMES`].
pub type Gains = [f64; DIRECTIONS];

pub const NEUTRAL: Gains = [1.0; DIRECTIONS];

pub const NAMES: [&str; DIRECTIONS] = [
    "Right",
    "Up-right",
    "Up",
    "Up-left",
    "Left",
    "Down-left",
    "Down",
    "Down-right",
];

/// No direction may differ from the normal sensitivity by more than this.
pub const MAX_DEVIATION: f64 = 0.15;

const SECTOR: f64 = TAU / DIRECTIONS as f64;

/// Angle of a movement, from 0 up to a full turn.
pub fn angle(dx: f64, dy: f64) -> f64 {
    (-dy).atan2(dx).rem_euclid(TAU)
}

/// Centre angle of a direction.
pub fn centre(direction: usize) -> f64 {
    direction as f64 * SECTOR
}

/// The direction an angle is closest to.
pub fn nearest(angle: f64) -> usize {
    (angle / SECTOR).round() as usize % DIRECTIONS
}

/// Gain for any angle. Each direction has exactly its own gain at its centre,
/// and the curve between two centres is smooth, so no edge can be felt.
pub fn gain_at(gains: &Gains, angle: f64) -> f64 {
    let position = angle.rem_euclid(TAU) / SECTOR;
    let index = position.floor() as usize % DIRECTIONS;
    let t = position.fract();
    let blend = t * t * (3.0 - 2.0 * t);
    let next = (index + 1) % DIRECTIONS;
    gains[index] + (gains[next] - gains[index]) * blend
}

/// Scales the gains so that they average 1 while each stays within
/// `limit` of 1. The player's overall sensitivity then stays what it was.
pub fn normalise(mut gains: Gains, limit: f64) -> Gains {
    for gain in &mut gains {
        if !gain.is_finite() {
            *gain = 1.0;
        }
    }
    for _ in 0..50 {
        let mean = gains.iter().sum::<f64>() / DIRECTIONS as f64;
        if mean <= 0.0 {
            return NEUTRAL;
        }
        for gain in &mut gains {
            *gain = (*gain / mean).clamp(1.0 - limit, 1.0 + limit);
        }
    }
    gains
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_axes_map_to_named_directions() {
        let named = |dx, dy| NAMES[nearest(angle(dx, dy))];
        assert_eq!(named(5.0, 0.0), "Right");
        assert_eq!(named(5.0, -5.0), "Up-right");
        assert_eq!(named(0.0, -5.0), "Up");
        assert_eq!(named(-5.0, 0.0), "Left");
        assert_eq!(named(0.0, 5.0), "Down");
        assert_eq!(named(5.0, 4.0), "Down-right");
        assert_eq!(named(50.0, 1.0), "Right");
    }

    #[test]
    fn curve_hits_every_centre_and_has_no_jumps() {
        let gains = [1.1, 0.9, 1.0, 1.05, 0.95, 1.0, 0.88, 1.12];
        for (i, gain) in gains.iter().enumerate() {
            assert!((gain_at(&gains, centre(i)) - gain).abs() < 1e-9);
        }
        let mut before = gain_at(&gains, 0.0);
        for step in 1..=3600 {
            let now = gain_at(&gains, step as f64 / 3600.0 * TAU);
            assert!((now - before).abs() < 0.002);
            before = now;
        }
    }

    #[test]
    fn normalised_gains_average_one_and_stay_in_bounds() {
        let gains = normalise([1.6, 0.4, 1.0, 1.0, 1.2, 1.0, 0.9, 1.0], MAX_DEVIATION);
        let mean = gains.iter().sum::<f64>() / 8.0;
        assert!((mean - 1.0).abs() < 1e-6, "mean {mean}");
        assert!(gains
            .iter()
            .all(|g| (0.85 - 1e-9..=1.15 + 1e-9).contains(g)));
        assert_eq!(normalise([f64::NAN; 8], 0.1), NEUTRAL);
    }
}
