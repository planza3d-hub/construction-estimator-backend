use geometry::FloorPlan;
use shared::Issue;

use crate::{FoundationType, ProjectIntake, PropertySubtype, StructuralSystem};

/// Validate intake answers on their own and against the uploaded plans.
/// Errors block estimation; warnings are shown on the estimate.
pub fn validate(i: &ProjectIntake, plans: &[FloorPlan]) -> Vec<Issue> {
    let mut v = Vec::new();
    let loc = &i.location;

    match location::db().state(&loc.state_code) {
        None => v.push(Issue::error("location.state_required", "Select the state / UT of the site.").on("location.state_code")),
        Some(st) => {
            if loc.city.trim().is_empty() {
                v.push(Issue::error("location.city_required", "Enter the city / town of the site.").on("location.city"));
            } else if !st.cities.iter().any(|c| c.name.eq_ignore_ascii_case(loc.city.trim()))
                && (loc.seismic_zone.is_none() || loc.wind_speed.is_none())
            {
                v.push(
                    Issue::warn(
                        "location.city_not_in_db",
                        format!(
                            "'{}' is not in the city list – confirm the seismic zone and wind speed for the site (values from {} are used until you do).",
                            loc.city, st.cities[0].name
                        ),
                    )
                    .on("location.seismic_zone"),
                );
            }
        }
    }
    if let Some(z) = loc.seismic_zone {
        if !(2..=5).contains(&z) {
            v.push(Issue::error("location.bad_zone", "Seismic zone must be II, III, IV or V.").on("location.seismic_zone"));
        }
    }
    if let Some(p) = &loc.pincode {
        if p.len() != 6 || !p.chars().all(|c| c.is_ascii_digit()) {
            v.push(Issue::warn("location.bad_pincode", "PIN code should be 6 digits.").on("location.pincode"));
        }
    }

    if i.property.subtype.category() != i.property.category {
        v.push(Issue::warn("property.category_mismatch", "Property sub-type does not belong to the selected category.").on("property.subtype"));
    }

    let b = &i.building;
    if b.floors_above_ground == 0 {
        v.push(Issue::error("building.floors", "Number of floors must be at least 1 (ground floor).").on("building.floors_above_ground"));
    }
    for (name, h) in [("ground_floor_height", b.ground_floor_height), ("typical_floor_height", b.typical_floor_height)] {
        if !(2.4..=12.0).contains(&h) {
            v.push(Issue::error("building.height", format!("{name} of {h} m is outside 2.4–12 m.")).on(format!("building.{name}")));
        }
    }
    let high_rise = b.floors_above_ground >= 15
        || matches!(i.property.subtype, PropertySubtype::ApartmentHighRise);
    if high_rise && !i.structure.structural_drawings_available {
        v.push(Issue::warn(
            "structure.drawings_recommended",
            "High-rise building: steel and concrete from thumb rules can be ±20 % or more. Upload structural drawings for an accurate estimate.",
        ).on("structure.structural_drawings_available"));
    }
    if b.floors_above_ground > 4 && b.lifts == 0 {
        v.push(Issue::info("building.no_lifts", "More than G+3 with no lifts – confirm.").on("building.lifts"));
    }

    let s = &i.structure;
    if !(0.1..=0.3).contains(&s.slab_thickness) {
        v.push(Issue::warn("structure.slab", "Slab thickness is unusual (expected 100–300 mm).").on("structure.slab_thickness"));
    }
    if s.beam_depth <= s.slab_thickness {
        v.push(Issue::error("structure.beam", "Beam depth must be greater than slab thickness.").on("structure.beam_depth"));
    }
    if s.system == StructuralSystem::LoadBearing && b.floors_above_ground > 3 {
        v.push(Issue::warn("structure.load_bearing_height", "Load-bearing masonry above G+2 needs engineering confirmation.").on("structure.system"));
    }
    if !s.soil_report_available {
        v.push(Issue::info(
            "structure.no_soil_report",
            "No soil report – foundation sizes use the default bearing capacity for the soil type (Estimated).",
        ).on("structure.soil_report_available"));
    }
    if s.foundation == FoundationType::Pile && s.piles_per_column == 0 {
        v.push(Issue::error("structure.piles", "Piles per column must be at least 1.").on("structure.piles_per_column"));
    }

    let m = &i.materials;
    if !(3.0..=8.0).contains(&m.mortar_ratio) {
        v.push(Issue::warn("materials.mortar", "Masonry mortar ratio is usually between 1:3 and 1:8.").on("materials.mortar_ratio"));
    }

    // Plans vs building configuration.
    if !plans.is_empty() {
        let storeys: u32 = plans.iter().map(|p| p.levels).sum();
        let expected = b.floors_above_ground + b.basements;
        if storeys != expected {
            v.push(Issue::warn(
                "plans.storey_mismatch",
                format!("Plans cover {storeys} storeys but the building has {expected} (floors + basements). Set 'applies to N storeys' on each plan."),
            ));
        }
        if let Some(declared) = b.declared_built_up_area {
            let measured = geometry::analyze(&plans[0]).built_up_area;
            if declared > 0.0 && ((measured - declared) / declared).abs() > 0.10 {
                v.push(Issue::warn(
                    "plans.area_mismatch",
                    format!(
                        "Built-up area measured from '{}' is {:.1} m² but {:.1} m² was declared (>10 % difference). Check the drawing scale/unit.",
                        plans[0].name, measured, declared
                    ),
                ));
            }
        }
    } else {
        v.push(Issue::error("plans.none", "Upload or draw at least one floor plan."));
    }
    v
}
