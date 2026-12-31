//! Structural design of concrete frame buildings to the Indian codes.
//!
//! Plans go in; columns, beams, slabs, footings and stairs come out with their
//! steel, the checks they passed and a bar bending schedule.
//!
//! * [`basis`]: the values the design starts from and where each came from.
//! * [`layout`]: columns, beam lines and slab panels from the walls.
//! * [`loads`], [`lateral`]: weights, earthquake, wind and their combinations.
//! * [`frame`]: the forces in the building frame.
//! * [`sections`], [`design`]: strength and detailing of every member.
//! * [`engine`]: repeats all of it until every check passes.
//! * [`bbs`]: bars, cutting lengths and weights.
//!
//! The results are preliminary until a structural engineer approves them.

pub mod basis;
pub mod bbs;
pub mod codes;
pub mod design;
pub mod engine;
pub mod frame;
pub mod lateral;
pub mod layout;
pub mod loads;
pub mod model;
pub mod sections;

pub use basis::Settings;
pub use engine::run;
pub use model::Design;
