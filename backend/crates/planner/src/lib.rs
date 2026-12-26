//! House plans from a plot and a wish list.
//!
//! * [`brief`]: what the client asked for, with limits and advice.
//! * [`rules`]: open space to keep around the house, by city.
//! * [`vastu`]: directions, zones and door positions.
//! * [`program`]: which rooms go on which floor.
//! * [`engine`]: finds the arrangement (slicing tree + simulated annealing).
//! * [`build`]: turns an arrangement into real floor plans and a site plan.
//! * [`check`]: measures the finished plans again, on its own. A plan that
//!   fails any check is never shown.

pub mod brief;
pub mod build;
pub mod check;
pub mod engine;
pub mod program;
pub mod rules;
pub mod suggest;
pub mod vastu;

pub use brief::*;
pub use suggest::{Advice, Choice, Saved, Suggestion, suggest, suggest_with};
