//! What the design starts from: the engineer's settings, and for each value
//! where it came from and whether the site has to confirm it.

use std::collections::BTreeMap;

use geometry::model::RoomKind;
use intake::{MasonryUnit, ProjectIntake, PropertyCategory, SoilType, SteelGrade};
use rules::Resolved;
use serde::{Deserialize, Serialize};

use crate::codes;
use crate::layout::GivenColumn;

/// A beam or slab with a size of the engineer's own. Named by a place on it, so
/// that it is found again after the frame changed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GivenSize {
    pub floor: usize,
    pub x: f64,
    pub y: f64,
    /// The way a beam runs; empty for a slab.
    #[serde(default)]
    pub along_x: Option<bool>,
    /// Width of a beam, mm.
    #[serde(default)]
    pub width: Option<f64>,
    /// Depth of a beam or thickness of a slab, mm.
    pub depth: f64,
}

/// Everything the engineer can set. Empty means: work it out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sbc: Option<f64>,
    /// 1 rock or hard, 2 medium, 3 soft (IS 1893-1 Table 4).
    pub soil: Option<u8>,
    pub foundation_depth: Option<f64>,
    pub raft: Option<bool>,
    pub zone: Option<u8>,
    pub importance: Option<f64>,
    /// Ductile frame of IS 13920.
    pub ductile: Option<bool>,
    pub wind_speed: Option<f64>,
    pub terrain: Option<u8>,
    pub fck_footing: Option<f64>,
    pub fck_column: Option<f64>,
    pub fck_beam: Option<f64>,
    pub fy: Option<f64>,
    pub cover: Option<f64>,
    pub live: BTreeMap<RoomKind, f64>,
    pub roof_live: Option<f64>,
    pub floor_finish: Option<f64>,
    pub roof_finish: Option<f64>,
    pub sunken: Option<f64>,
    pub tank_litres: Option<f64>,
    pub max_span: Option<f64>,
    pub beam_width: Option<f64>,
    pub column_width: Option<f64>,
    pub slab: Option<f64>,
    /// Columns placed by the engineer; empty: the app places them.
    pub columns: Vec<GivenColumn>,
    /// Beams and slabs with a fixed size.
    pub sizes: Vec<GivenSize>,
    /// Keys of the values the engineer confirmed for the site.
    pub confirmed: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Set on this page.
    Engineer,
    /// From the project's own answers and plans.
    Project,
    /// Taken from the code.
    Code,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub key: String,
    pub label: String,
    pub value: f64,
    pub text: String,
    pub source: Source,
    pub clause: String,
    /// Why somebody has to confirm it for this site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

/// The values used, in kN, m and MPa (cover and bars in mm).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Basis {
    pub sbc: f64,
    pub soil: u8,
    pub foundation_depth: f64,
    pub plinth: f64,
    pub raft: bool,
    /// The engineer has not said no to a raft.
    pub raft_may: bool,
    pub zone: u8,
    pub importance: f64,
    pub ductile: bool,
    pub response: f64,
    pub wind_speed: f64,
    pub terrain: u8,
    pub fck_footing: f64,
    pub fck_column: f64,
    pub fck_beam: f64,
    pub fy: f64,
    pub cover: f64,
    pub live: BTreeMap<RoomKind, f64>,
    pub roof_live: f64,
    pub floor_finish: f64,
    pub roof_finish: f64,
    pub sunken: f64,
    pub tank: f64,
    pub parapet: f64,
    pub max_span: f64,
    pub beam_width: f64,
    pub column_width: f64,
    pub slab: f64,
    /// kN/m³ of the outer, inner and light walls.
    pub masonry: [f64; 3],
    pub items: Vec<Item>,
}

/// Live load of a room, kN/m² (IS 875-2 Table 1).
fn live(kind: RoomKind, category: PropertyCategory) -> f64 {
    use RoomKind::*;
    let home = category == PropertyCategory::Residential;
    match kind {
        Living | Dining | Bedroom | Kitchen | Toilet | Bathroom | Pooja | Study => 2.0,
        Utility | Store if home => 2.0,
        Utility => 3.0,
        Store => 5.0,
        Balcony | Verandah | Passage | Lobby | Staircase => if home { 3.0 } else { 4.0 },
        Office | Cabin => 2.5,
        Conference | Shop => 4.0,
        Hall => if home { 2.0 } else { 5.0 },
        Parking => 5.0,
        Terrace => 1.5,
        Lift => 10.0,
        Duct => 0.0,
        Other => match category {
            PropertyCategory::Residential => 2.0,
            PropertyCategory::Industrial => 5.0,
            _ => 3.0,
        },
    }
}

fn density(u: MasonryUnit) -> f64 {
    // IS 875-1 Table 1, with mortar
    match u {
        MasonryUnit::RedClayBrick => 20.0,
        MasonryUnit::FlyAshBrick => 19.0,
        MasonryUnit::AacBlock => 7.5,
        MasonryUnit::SolidConcreteBlock => 22.0,
        MasonryUnit::HollowConcreteBlock => 15.0,
        MasonryUnit::LateriteStone => 22.0,
    }
}

impl Basis {
    pub fn new(i: &ProjectIntake, r: &Resolved, s: &Settings, height: f64) -> Basis {
        let mut items = Vec::new();
        let mut put = |key: &str, label: &str, set: Option<f64>, or: f64, from: Source, text: &dyn Fn(f64) -> String, clause: &str, confirm: Option<&str>| -> f64 {
            let v = set.unwrap_or(or);
            items.push(Item {
                key: key.into(),
                label: label.into(),
                value: v,
                text: text(v),
                source: if set.is_some() { Source::Engineer } else { from },
                clause: clause.into(),
                confirm: confirm.map(Into::into),
            });
            v
        };
        let p = Source::Project;
        let c = Source::Code;

        let sbc = put("sbc", "Safe bearing capacity (net)", s.sbc, r.sbc_kn_m2, p, &|v| format!("{v:.0} kN/m²"), "IS 1904, IS 6403", Some("Only a soil test at the site gives this. The size of every footing follows from it."));
        let soil = match i.structure.soil {
            SoilType::Hard | SoilType::Rock => 1.0,
            SoilType::Medium => 2.0,
            _ => 3.0,
        };
        let soil = put("soil", "Soil for earthquake", s.soil.map(f64::from), soil, p, &|v| ["Rock or hard", "Medium", "Soft"][v as usize - 1].into(), "IS 1893-1 Table 4", Some("The soil report says which type the site is (from the SPT values).")) as u8;
        let foundation_depth = put("foundation_depth", "Depth of foundation below ground", s.foundation_depth, i.structure.foundation_depth, p, &|v| format!("{v:.2} m"), "IS 1904", Some("It has to reach firm soil. Check it in the trial pit."));
        let raft = s.raft.unwrap_or(r.foundation == intake::FoundationType::Raft);

        let zone = put("zone", "Earthquake zone", s.zone.map(f64::from), r.site.seismic_zone as f64, p, &|v| format!("Zone {}", ["II", "II", "II", "III", "IV", "V"][(v as usize).min(5)]), "IS 1893-1:2016 Annex E", Some("The zone comes from our city list. Check it on the current zone map of IS 1893.")) as u8;
        let imp = match r.category {
            PropertyCategory::Institutional => 1.5,
            _ => 1.0,
        };
        let importance = put("importance", "Importance factor", s.importance, imp, c, &|v| format!("{v:.1}"), "IS 1893-1:2016 Table 8", Some("1.5 for hospitals, schools and other vital buildings, 1.2 where more than 200 people live or work, 1.0 for the rest."));
        let must = zone >= 3;
        let ductile = put("ductile", "Frame type", s.ductile.map(|d| if d || must { 1.0 } else { 0.0 }), if must { 1.0 } else { 0.0 }, c, &|v| if v > 0.5 { "Ductile frame (SMRF)".into() } else { "Ordinary frame (OMRF)".into() }, "IS 1893-1:2016 Table 9, IS 13920", None) > 0.5;
        let response = put("response", "Response reduction factor", None, if ductile { 5.0 } else { 3.0 }, c, &|v| format!("{v:.0}"), "IS 1893-1:2016 Table 9", None);

        let wind_speed = put("wind_speed", "Basic wind speed", s.wind_speed, r.site.wind_speed as f64, p, &|v| format!("{v:.0} m/s"), "IS 875-3:2015 Annex A", Some("It comes from our city list. Check it on the wind map."));
        let terrain = put("terrain", "Terrain category", s.terrain.map(f64::from), if i.location.site_setting == intake::SiteSetting::Rural { 2.0 } else { 3.0 }, p, &|v| format!("Category {v:.0}"), "IS 875-3:2015 cl. 6.3.2", None) as u8;

        let floor = |g: f64| if height > 15.0 && zone >= 3 { g.max(25.0) } else { g.max(20.0) };
        let grade = |v: f64| format!("M{v:.0}");
        let fck_column = floor(put("fck_column", "Concrete of columns", s.fck_column, r.grades.column.mpa().max(20.0), p, &grade, "IS 456 Table 5", None));
        let fck_beam = floor(put("fck_beam", "Concrete of beams and slabs", s.fck_beam, r.grades.beam.mpa().min(r.grades.slab.mpa()).max(20.0), p, &grade, "IS 456 Table 5", None));
        let fck_footing = floor(put("fck_footing", "Concrete of footings", s.fck_footing, r.grades.footing.mpa().max(20.0), p, &grade, "IS 456 Table 5", None));
        let fy = match i.materials.steel_grade {
            SteelGrade::Fe550D => 550.0,
            _ => 500.0,
        };
        let fy = put("fy", "Reinforcing steel", s.fy, fy, p, &|v| format!("Fe {v:.0}{}", if v > 415.0 { "D" } else { "" }), "IS 1786", None);
        let cover = put("cover", "Cover for the exposure", s.cover, r.nominal_cover_mm as f64, c, &|v| format!("{v:.0} mm"), "IS 456 Table 16", None);

        let floor_finish = put("floor_finish", "Floor finish and ceiling plaster", s.floor_finish, 1.5, c, &|v| format!("{v:.2} kN/m²"), "IS 875-1", None);
        let roof_finish = put("roof_finish", "Roof waterproofing and finish", s.roof_finish, 2.25, c, &|v| format!("{v:.2} kN/m²"), "IS 875-1", None);
        let roof_live = put("roof_live", "Live load on the roof", s.roof_live, 1.5, c, &|v| format!("{v:.2} kN/m²"), "IS 875-2 Table 2", None);
        let sunken = put("sunken", "Sunken slab in toilets", s.sunken, 200.0, c, &|v| if v > 0.0 { format!("{v:.0} mm, filled") } else { "Not sunken".into() }, "Site practice", Some("Toilets are taken as sunken and filled. Set 0 if pipes run below the slab."));
        let tank = put("tank_litres", "Water tank on the roof", s.tank_litres, if r.total_storeys <= 3 { 2000.0 } else { 5000.0 }, c, &|v| format!("{v:.0} litres"), "IS 875-2", Some("The tank is taken to stand over the stairs. Tell the engineer if it goes elsewhere."));
        let max_span = put("max_span", "Longest beam between columns", s.max_span, i.structure.max_column_span.max(5.0), p, &|v| format!("{v:.1} m"), "Layout", None);
        let beam_width = put("beam_width", "Beam width", s.beam_width.or(i.structure.beam_width.map(|b| b * 1000.0)), 230.0, c, &|v| format!("{v:.0} mm"), if ductile { "IS 13920 cl. 6.1.2 (200 mm at least)" } else { "IS 456" }, None);
        let least = if ductile { 300.0 } else { 200.0 };
        let column_width = put("column_width", "Narrow side of columns", s.column_width.map(|w| w.max(least)), if ductile { 300.0 } else { (i.structure.column_width * 1000.0).max(200.0) }, if ductile { c } else { p }, &|v| format!("{v:.0} mm or more"), if ductile { "IS 13920 cl. 7.1.1 (300 mm at least)" } else { "IS 456 cl. 25" }, None);
        let slab = put("slab", "Slab thickness", s.slab, i.structure.slab_thickness * 1000.0, p, &|v| format!("{v:.0} mm or more"), "IS 456 cl. 23.2", None);

        let mut loads: BTreeMap<RoomKind, f64> = RoomKind::ALL.iter().map(|k| (*k, live(*k, r.category))).collect();
        loads.extend(s.live.iter().map(|(k, v)| (*k, *v)));
        let wall = |u| if r.walls_are_rcc { codes::RCC } else { density(u) };
        Basis {
            sbc,
            soil,
            foundation_depth,
            plinth: i.building.plinth_height,
            raft,
            raft_may: s.raft.is_none(),
            zone,
            importance,
            ductile,
            response,
            wind_speed,
            terrain,
            fck_footing,
            fck_column,
            fck_beam,
            fy,
            cover,
            live: loads,
            roof_live,
            floor_finish,
            roof_finish,
            sunken,
            tank: tank / 1000.0 * 9.81,
            parapet: i.building.parapet_height,
            max_span,
            beam_width,
            column_width,
            slab,
            masonry: [wall(i.materials.external_masonry.unit), wall(i.materials.internal_masonry.unit), wall(i.materials.partition_masonry.unit)],
            items,
        }
    }

    /// Cover of each kind of member, mm (IS 456 cl. 26.4).
    pub fn beam_cover(&self) -> f64 {
        self.cover.max(25.0)
    }
    pub fn slab_cover(&self) -> f64 {
        self.cover.max(20.0)
    }
    /// To the ties. Clause 26.4.2.1 asks for 40 mm to the main bars; sites work with 40 mm to the ties.
    pub fn column_cover(&self) -> f64 {
        self.cover.max(40.0)
    }
    pub fn footing_cover(&self) -> f64 {
        self.cover.max(50.0)
    }
}
