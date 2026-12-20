//! The logic behind Octant, without any input or output, so all of it can be
//! tested without a mouse.
//!
//! Positions are in mouse counts. `x` grows to the right and `y` grows
//! downwards, as mice report it. Angles are the everyday way round: 0 is right
//! and a quarter turn is up.

pub mod direction;
pub mod engine;
pub mod flick;
pub mod profile;
pub mod solve;
pub mod stats;
pub mod trainer;
pub mod tuner;

pub use direction::{Gains, DIRECTIONS, NAMES, NEUTRAL};

pub type Vec2 = [f64; 2];
