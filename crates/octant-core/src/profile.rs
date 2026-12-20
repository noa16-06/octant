//! What Octant stores on disk.

use serde::{Deserialize, Serialize};

use crate::direction::{normalise, Gains, MAX_DEVIATION, NEUTRAL};
use crate::stats::Summary;

pub const DEFAULT_PROFILE: &str = "Default";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Result of the calibration, or set by hand.
    pub calibrated: Gains,
    /// The calibration plus what fine-tuning has changed since.
    pub current: Gains,
    /// How the player aimed during the calibration, with Octant off.
    #[serde(default)]
    pub baseline: Option<Summary>,
}

impl Profile {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            calibrated: NEUTRAL,
            current: NEUTRAL,
            baseline: None,
        }
    }

    /// Files can be edited by hand, so the limits are applied again on loading.
    pub fn checked(mut self) -> Self {
        self.calibrated = normalise(self.calibrated, MAX_DEVIATION);
        self.current = normalise(self.current, MAX_DEVIATION);
        self
    }
}

/// Profile names become file names, so only harmless characters are allowed.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.trim() == name
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseId {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The mouse to use. Without one, Octant takes the first that moves.
    pub mouse: Option<MouseId>,
    pub dpi: u32,
    pub fine_tuning: bool,
    pub profile: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mouse: None,
            dpi: 800,
            fine_tuning: true,
            profile: DEFAULT_PROFILE.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_leave_the_profile_folder() {
        assert!(valid_name("CS2 main_1"));
        for bad in ["", "../x", "a/b", ".hidden", " x", "a\0b", &"x".repeat(41)] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn edited_files_are_brought_back_into_bounds() {
        let mut profile = Profile::new("x");
        profile.current[0] = 50.0;
        assert!(profile.checked().current[0] <= 1.0 + MAX_DEVIATION + 1e-9);
    }
}
