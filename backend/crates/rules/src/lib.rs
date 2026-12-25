//! Rules service – turns the raw intake answers + location into the
//! *effective specification* the quantity engine uses, applying code
//! requirements (IS 456 durability, structural-system effects) and recording
//! every automatic change as an issue so nothing is silent.

use geometry::FloorPlan;
use intake::{
    ConcreteGrade, ElementGrades, Exposure, FoundationType, ProjectIntake, PropertyCategory, StructuralSystem,
};
use location::{SandUnit, SiteContext};
use norms::NormsBook;
use serde::{Deserialize, Serialize};
use shared::Issue;

/// One storey of the building, produced by expanding plans by their `levels`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Storey {
    /// 0-based from the lowest basement.
    pub index: u32,
    pub plan_index: usize,
    pub kind: StoreyKind,
    /// Floor-to-floor height, m.
    pub height: f64,
    pub is_top: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreyKind {
    Basement,
    Ground,
    Upper,
}

/// The resolved basis an estimate is computed from (stored with the estimate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub site: SiteContext,
    pub exposure: Exposure,
    /// Concrete grades after durability upgrades.
    pub grades: ElementGrades,
    /// IS 456 Table 16 nominal cover for the exposure, mm.
    pub nominal_cover_mm: u32,
    pub category: PropertyCategory,
    pub system: StructuralSystem,
    pub foundation: FoundationType,
    pub sbc_kn_m2: f64,
    pub steel_seismic_factor: f64,
    pub column_steel_height_factor: f64,
    pub storeys: Vec<Storey>,
    pub total_storeys: u32,
    pub sand_unit: SandUnit,
    pub transport_pct: f64,
    /// Masonry walls are cast as RCC walls (aluminium formwork).
    pub walls_are_rcc: bool,
    pub has_frame: bool,
}

fn min_grade(exposure: Exposure) -> ConcreteGrade {
    // IS 456:2000 Table 5 – minimum grade for reinforced concrete.
    match exposure {
        Exposure::Mild => ConcreteGrade::M20,
        Exposure::Moderate => ConcreteGrade::M25,
        Exposure::Severe => ConcreteGrade::M30,
        Exposure::VerySevere => ConcreteGrade::M35,
        Exposure::Extreme => ConcreteGrade::M40,
    }
}

fn nominal_cover(exposure: Exposure) -> u32 {
    // IS 456:2000 Table 16.
    match exposure {
        Exposure::Mild => 20,
        Exposure::Moderate => 30,
        Exposure::Severe => 45,
        Exposure::VerySevere => 50,
        Exposure::Extreme => 75,
    }
}

/// Resolve the effective specification. Errors in `issues` mean the estimate
/// cannot be produced (e.g. unknown state).
pub fn resolve(i: &ProjectIntake, plans: &[FloorPlan], norms: &NormsBook) -> (Option<Resolved>, Vec<Issue>) {
    let mut issues = Vec::new();
    let Some((mut site, exact)) = location::db().resolve(&i.location.state_code, &i.location.city) else {
        issues.push(Issue::error("location.state_required", "Select a valid state / UT.").on("location.state_code"));
        return (None, issues);
    };
    if !exact {
        issues.push(Issue::warn(
            "location.city_defaults",
            format!("City '{}' not in database – site values default to {} unless overridden.", i.location.city, site.state_name),
        ));
    }
    if let Some(z) = i.location.seismic_zone {
        site.seismic_zone = z;
    }
    if let Some(w) = i.location.wind_speed {
        site.wind_speed = w;
    }
    if let Some(c) = i.location.coastal {
        site.coastal = c;
    }
    if !site.data_reviewed {
        issues.push(Issue::info(
            "location.seed_data",
            "Seismic zone / wind speed come from seed data pending engineering review – confirm for the site.",
        ));
    }

    let exposure = i.location.exposure.unwrap_or(if site.coastal { Exposure::Severe } else { Exposure::Moderate });

    // Durability: upgrade RCC grades below the IS 456 minimum for the exposure.
    let min = min_grade(exposure);
    let mut grades = i.materials.grades.clone();
    for (name, g) in [
        ("footing", &mut grades.footing),
        ("column", &mut grades.column),
        ("beam", &mut grades.beam),
        ("slab", &mut grades.slab),
        ("lintel", &mut grades.lintel),
    ] {
        if *g < min {
            issues.push(
                Issue::warn(
                    "exposure.grade_upgraded",
                    format!(
                        "{} concrete raised from {} to {} – IS 456 Table 5 minimum for {} exposure.",
                        capitalise(name),
                        g.label(),
                        min.label(),
                        exposure.label().split(" –").next().unwrap_or("this")
                    ),
                )
                .on(format!("materials.grades.{name}")),
            );
            *g = min;
        }
    }

    let s = &i.structure;
    let sbc = s.safe_bearing_capacity.unwrap_or_else(|| norms.foundation.sbc_kn_m2.get(&s.soil).copied().unwrap_or(150.0));
    if matches!(s.soil, intake::SoilType::BlackCotton | intake::SoilType::FilledUp) && s.foundation == FoundationType::Isolated {
        issues.push(Issue::warn(
            "structure.soil_foundation",
            "Isolated footings on black cotton / filled-up soil need special treatment (under-reamed piles, soil replacement). Confirm with the structural engineer.",
        ).on("structure.foundation"));
    }

    // Storeys bottom → top.
    let b = &i.building;
    let mut storeys = Vec::new();
    let mut idx = 0u32;
    for (pi, p) in plans.iter().enumerate() {
        for _ in 0..p.levels.max(1) {
            let kind = if idx < b.basements {
                StoreyKind::Basement
            } else if idx == b.basements {
                StoreyKind::Ground
            } else {
                StoreyKind::Upper
            };
            let height = match kind {
                StoreyKind::Basement => b.basement_height,
                StoreyKind::Ground => b.ground_floor_height,
                StoreyKind::Upper => b.typical_floor_height,
            };
            storeys.push(Storey { index: idx, plan_index: pi, kind, height, is_top: false });
            idx += 1;
        }
    }
    if let Some(last) = storeys.last_mut() {
        last.is_top = true;
    }
    let total_storeys = storeys.len() as u32;
    let above_ground = total_storeys.saturating_sub(b.basements);

    let steel_seismic_factor = norms.steel.seismic_factor.get(&site.seismic_zone).copied().unwrap_or(1.0);
    let column_steel_height_factor = norms
        .steel
        .height_factor
        .iter()
        .filter(|(n, _)| above_ground >= *n)
        .map(|(_, f)| *f)
        .last()
        .unwrap_or(1.0);

    let walls_are_rcc = s.system == StructuralSystem::AluminiumFormwork;
    if walls_are_rcc {
        issues.push(Issue::info(
            "structure.aluminium_formwork",
            "Aluminium formwork: walls are computed as RCC walls (no brick/block masonry, no plaster – putty/skim coat finish).",
        ));
    }
    let has_frame = matches!(s.system, StructuralSystem::RccFrame | StructuralSystem::Precast);
    if s.system == StructuralSystem::Precast {
        issues.push(Issue::info("structure.precast", "Precast system: frame quantities computed as cast-in-situ equivalents; supply rates should be precast element rates."));
    }
    if s.system == StructuralSystem::LoadBearing && site.seismic_zone >= 3 {
        issues.push(Issue::info("structure.seismic_bands", "Seismic zone III+ load-bearing building: plinth and lintel bands (IS 4326) are included; the RCC slab acts as the roof band."));
    }

    let transport_pct = if i.cost.include_transport {
        match i.location.site_setting {
            intake::SiteSetting::Urban => norms.transport_pct.urban,
            intake::SiteSetting::SemiUrban => norms.transport_pct.semi_urban,
            intake::SiteSetting::Rural => norms.transport_pct.rural,
        }
    } else {
        0.0
    };

    let resolved = Resolved {
        sand_unit: site.sand_unit,
        site,
        exposure,
        grades,
        nominal_cover_mm: nominal_cover(exposure),
        category: i.property.category,
        system: s.system,
        foundation: s.foundation,
        sbc_kn_m2: sbc,
        steel_seismic_factor,
        column_steel_height_factor,
        storeys,
        total_storeys,
        transport_pct,
        walls_are_rcc,
        has_frame,
    };
    (Some(resolved), issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(levels: u32) -> FloorPlan {
        FloorPlan { id: "p".into(), name: "p".into(), levels, ..Default::default() }
    }

    #[test]
    fn coastal_site_upgrades_grades() {
        let mut i = ProjectIntake::default();
        i.location.state_code = "MH".into();
        i.location.city = "Mumbai".into();
        i.materials.grades.slab = ConcreteGrade::M20;
        let (r, issues) = resolve(&i, &[plan(1)], &NormsBook::default());
        let r = r.unwrap();
        assert_eq!(r.exposure, Exposure::Severe);
        assert_eq!(r.grades.slab, ConcreteGrade::M30);
        assert_eq!(r.nominal_cover_mm, 45);
        assert!(issues.iter().any(|x| x.code == "exposure.grade_upgraded"));
    }

    #[test]
    fn storeys_expand_with_basement() {
        let mut i = ProjectIntake::default();
        i.location.state_code = "KA".into();
        i.location.city = "Bengaluru".into();
        i.building.basements = 1;
        i.building.floors_above_ground = 5;
        let (r, _) = resolve(&i, &[plan(1), plan(1), plan(4)], &NormsBook::default());
        let r = r.unwrap();
        assert_eq!(r.total_storeys, 6);
        assert_eq!(r.storeys[0].kind, StoreyKind::Basement);
        assert_eq!(r.storeys[1].kind, StoreyKind::Ground);
        assert!(r.storeys[5].is_top && r.storeys[5].plan_index == 2);
        assert_eq!(r.steel_seismic_factor, 1.0); // zone II
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
