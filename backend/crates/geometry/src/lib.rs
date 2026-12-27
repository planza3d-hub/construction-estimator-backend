//! Geometry service – the canonical building model.
//!
//! Every input route (DXF import, manual tracing in the editor, future PDF / AI
//! recognition) produces a [`FloorPlan`]. Every calculation downstream reads
//! only this model, never the original file. All lengths are in **metres**.

pub mod analysis;
pub mod design;
pub mod front;
pub mod model;
pub mod primitives;
pub mod rooms;
pub mod structure;
pub mod validate;

pub use analysis::{FloorMetrics, OpeningMetrics, RoomMetrics, WallMetrics, analyze};
pub use design::*;
pub use front::*;
pub use model::*;
pub use primitives::Point;
pub use rooms::{complete_rooms, detect_rooms, guess_room_kinds};
pub use validate::validate_plan;
