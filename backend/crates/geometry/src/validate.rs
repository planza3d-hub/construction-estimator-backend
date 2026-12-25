use shared::Issue;

use crate::model::FloorPlan;
use crate::primitives::area;

/// Structural sanity checks on a plan. Errors block estimation; warnings are shown.
pub fn validate_plan(plan: &FloorPlan) -> Vec<Issue> {
    let mut issues = Vec::new();
    let pid = &plan.id;

    if plan.walls.is_empty() {
        issues.push(Issue::error("plan.no_walls", format!("Plan '{}' has no walls.", plan.name)).on(pid.clone()));
    }
    if plan.levels == 0 {
        issues.push(Issue::error("plan.levels_zero", format!("Plan '{}' must apply to at least one storey.", plan.name)));
    }

    let mut ids = std::collections::HashSet::new();
    for w in &plan.walls {
        if !ids.insert(&w.id) {
            issues.push(Issue::error("wall.duplicate_id", format!("Duplicate wall id {}", w.id)).on(w.id.clone()));
        }
        if w.length() < 0.05 {
            issues.push(Issue::warn("wall.too_short", format!("Wall {} is shorter than 50 mm.", w.id)).on(w.id.clone()));
        }
        if !(0.05..=1.0).contains(&w.thickness) {
            issues.push(
                Issue::error("wall.bad_thickness", format!("Wall {} thickness {:.3} m is outside 0.05–1.0 m. Check the drawing scale.", w.id, w.thickness))
                    .on(w.id.clone()),
            );
        }
        if w.length() > 200.0 {
            issues.push(Issue::warn("wall.too_long", format!("Wall {} is {:.1} m long – is the drawing unit correct?", w.id, w.length())).on(w.id.clone()));
        }
    }

    for o in &plan.openings {
        let Some(w) = plan.wall(&o.wall_id) else {
            issues.push(Issue::error("opening.no_wall", format!("Opening {} refers to missing wall {}.", o.id, o.wall_id)).on(o.id.clone()));
            continue;
        };
        if o.width <= 0.0 {
            issues.push(Issue::error("opening.bad_width", format!("Opening {} has no width.", o.id)).on(o.id.clone()));
        }
        let half = o.width / 2.0;
        if o.position - half < -0.01 || o.position + half > w.length() + 0.01 {
            issues.push(Issue::warn("opening.outside_wall", format!("Opening {} extends beyond wall {}.", o.id, w.id)).on(o.id.clone()));
        }
    }
    // Overlapping openings on the same wall.
    for (i, a) in plan.openings.iter().enumerate() {
        for b in plan.openings.iter().skip(i + 1).filter(|b| b.wall_id == a.wall_id) {
            if (a.position - b.position).abs() < (a.width + b.width) / 2.0 - 0.01 {
                issues.push(Issue::warn("opening.overlap", format!("Openings {} and {} overlap.", a.id, b.id)).on(a.id.clone()));
            }
        }
    }

    for r in &plan.rooms {
        if r.polygon.len() < 3 || area(&r.polygon) < 0.1 {
            issues.push(Issue::warn("room.degenerate", format!("Room '{}' has no usable area.", r.name)).on(r.id.clone()));
        }
    }
    // Space inside the outer walls that belongs to no room is missing from the BOQ.
    if !plan.rooms.is_empty() {
        let m = crate::analyze(plan);
        let open: f64 = plan.rooms.iter().filter(|r| matches!(r.kind, crate::RoomKind::Balcony | crate::RoomKind::Terrace | crate::RoomKind::Verandah | crate::RoomKind::Parking)).map(|r| r.area()).sum();
        let extra = m.built_up_area - open - m.outline_area;
        if m.outline_area > 0.0 && extra > 2.0 && extra > 0.05 * m.outline_area {
            issues.push(Issue::warn(
                "plan.rooms_beyond_walls",
                format!("Plan '{}': the rooms cover {:.1} m² more than the walls enclose, so floor areas are too large. Run 'Detect rooms' to fit them to the walls again.", plan.name, extra),
            ));
        }
        let missing = m.outline_area - m.built_up_area;
        if missing > 2.0 && missing > 0.05 * m.outline_area {
            issues.push(Issue::warn(
                "plan.area_without_rooms",
                format!("Plan '{}': {:.1} m² inside the outer walls is not part of any room, so it is missing from the built-up area, slab and flooring. Run 'Detect rooms' or close the gaps in the walls.", plan.name, missing),
            ));
        }
    }
    if plan.rooms.is_empty() && !plan.walls.is_empty() {
        issues.push(Issue::warn(
            "plan.no_rooms",
            format!("Plan '{}' has no rooms – flooring, ceiling and internal finishes will use wall-based fallbacks. Run 'Detect rooms'.", plan.name),
        ));
    }
    issues
}
