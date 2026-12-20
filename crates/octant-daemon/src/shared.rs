//! The few values the mouse loop reads for every report. They are atomics, so
//! the mouse never has to wait for anything else Octant does.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use octant_core::{Gains, NEUTRAL};

pub struct Shared {
    /// Whether reports are scaled right now.
    active: AtomicBool,
    gains: [AtomicU64; 8],
    /// Asks the mouse loop to let go of the mouse and pick one again.
    pub reopen: AtomicBool,
    pub stop: AtomicBool,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            gains: NEUTRAL.map(|g| AtomicU64::new(g.to_bits())),
            reopen: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        }
    }

    pub fn publish(&self, active: bool, gains: &Gains) {
        for (slot, gain) in self.gains.iter().zip(gains) {
            slot.store(gain.to_bits(), Relaxed);
        }
        self.active.store(active, Relaxed);
    }

    /// Gains to apply, or nothing while scaling is off.
    pub fn gains(&self) -> Option<Gains> {
        self.active
            .load(Relaxed)
            .then(|| std::array::from_fn(|i| f64::from_bits(self.gains[i].load(Relaxed))))
    }
}
