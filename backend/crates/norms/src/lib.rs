//! Norms service – the "norms book": every coefficient used by the quantity
//! engine, in one versioned, serialisable structure.
//!
//! Values here are **engineering defaults** drawn from common Indian practice
//! (IS 1200, IS 456, CPWD analysis of rates conventions). They are marked
//! `reviewed: false` until the client's QS team approves them; the API exposes
//! the whole book so it can be reviewed screen by screen, and every estimate
//! records the norms version it used.

use std::collections::BTreeMap;

use geometry::RoomKind;
use intake::{
    ConcreteGrade, DoorFrame, DoorShutter, ExteriorPaint, FlooringMaterial, InteriorPaint, MasonryUnit, PropertyCategory,
    WaterproofingSystem, WindowMaterial,
};
use serde::{Deserialize, Serialize};

pub mod labour;
pub use labour::{ItemLabourRule, LabourMatch, LabourNorms, MaterialLabourRule};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormsBook {
    pub version: String,
    pub reviewed: bool,
    pub notes: String,
    pub masonry: BTreeMap<MasonryUnit, MasonryUnitNorm>,
    pub mortar: MortarNorms,
    pub concrete: ConcreteNorms,
    pub steel: SteelNorms,
    pub plaster: PlasterNorms,
    pub flooring: BTreeMap<FlooringMaterial, FlooringNorm>,
    pub wall_tile: WallTileNorm,
    pub paint: PaintNorms,
    pub foundation: FoundationNorms,
    pub structure: StructureNorms,
    pub joinery: JoineryNorms,
    pub services: ServiceNorms,
    pub wastage_pct: BTreeMap<String, f64>,
    pub transport_pct: TransportNorms,
    /// Labour output constants (man-days per unit of work, by trade).
    #[serde(default)]
    pub labour: LabourNorms,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MasonryUnitNorm {
    /// Unit size in mm: [length, height, width]. Width is ignored for blocks
    /// laid in a single leaf (the wall thickness is used instead).
    pub size_mm: [f64; 3],
    pub joint_mm: f64,
    pub bonding: Bonding,
    /// Material code used for pricing.
    pub material_code: String,
    /// How the unit is purchased: `nos`, or `m3` for AAC.
    pub priced_per_m3: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bonding {
    /// Cement-sand mortar joints.
    CementMortar,
    /// Thin-bed polymer adhesive (AAC); `adhesive_kg_per_m3` applies.
    ThinBedAdhesive { adhesive_kg_per_m3: f64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MortarNorms {
    /// Wet → dry volume factor for cement mortar (accounts for voids/bulking).
    pub dry_factor: f64,
    /// Extra mortar for frogs, joints and spillage, fraction of computed joint volume.
    pub extra_fraction: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConcreteMix {
    pub cement_kg: f64,
    pub sand_m3: f64,
    pub agg20_m3: f64,
    pub agg10_m3: f64,
    pub water_l: f64,
    pub admixture_kg: f64,
    /// "nominal 1:1.5:3" / "design mix (indicative)"
    pub basis: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConcreteNorms {
    /// Wet → dry factor for nominal mixes (IS practice ≈ 1.52–1.57).
    pub dry_factor: f64,
    /// Site-mix material per m³ of concrete, by grade.
    pub mixes: BTreeMap<ConcreteGrade, ConcreteMix>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteelNorms {
    /// Reinforcement kg per m³ of concrete, by element.
    pub kg_per_m3: BTreeMap<String, f64>,
    /// Multiplier by seismic zone (2..5).
    pub seismic_factor: BTreeMap<u8, f64>,
    /// Column steel multiplier by number of storeys (threshold → factor).
    pub height_factor: Vec<(u32, f64)>,
    /// Diameter split by element: dia mm → fraction (sums to 1).
    pub diameter_split: BTreeMap<String, BTreeMap<u8, f64>>,
    pub binding_wire_kg_per_tonne: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlasterNorms {
    /// Wet → dry factor for plaster mortar.
    pub dry_factor: f64,
    /// Extra for filling joints / uneven surfaces.
    pub joint_fill_fraction: f64,
    /// Gypsum plaster consumption, kg per m² per mm thickness.
    pub gypsum_kg_per_m2_mm: f64,
    /// IS 1200 (Part 12) deduction thresholds, m².
    pub no_deduction_upto_m2: f64,
    pub one_face_upto_m2: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlooringNorm {
    pub material_code: String,
    /// Tile size in mm (l × w) when the material is a tile; `None` for in-situ.
    pub tile_mm: Option<[f64; 2]>,
    pub bedding: Bedding,
    /// Neat cement slurry under tiles laid on mortar, kg/m².
    pub cement_slurry_kg_m2: f64,
    pub grout_kg_m2: f64,
    pub wastage_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bedding {
    Mortar { thickness_mm: f64, ratio: f64 },
    Adhesive { kg_m2: f64 },
    /// In-situ cement concrete topping (IPS) of the given thickness and grade.
    Concrete { thickness_mm: f64, grade: ConcreteGrade },
    /// Glued/floating (wood): no bedding material.
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallTileNorm {
    pub material_code: String,
    pub tile_mm: [f64; 2],
    pub adhesive_kg_m2: f64,
    pub grout_kg_m2: f64,
    pub wastage_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaintProduct {
    pub material_code: String,
    /// Consumption per m² for the full system (all coats).
    pub per_m2: f64,
    /// "l" or "kg".
    pub unit: String,
    pub coats: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaintNorms {
    pub putty: PaintProduct,
    pub interior_primer: PaintProduct,
    pub exterior_primer: PaintProduct,
    pub interior: BTreeMap<InteriorPaint, PaintProduct>,
    pub exterior: BTreeMap<ExteriorPaint, PaintProduct>,
    /// Putty is applied on these interior systems only.
    pub putty_on_distemper: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoundationNorms {
    /// Default safe bearing capacity by soil type, kN/m².
    pub sbc_kn_m2: BTreeMap<intake::SoilType, f64>,
    /// Total (dead + live) load per storey per m², kN/m², by category.
    pub load_kn_m2_per_storey: BTreeMap<PropertyCategory, f64>,
    /// Built-up area served by one column when the drawing has none, m².
    pub area_per_column_m2: BTreeMap<PropertyCategory, f64>,
    pub min_footing_m: f64,
    pub max_footing_m: f64,
    pub pcc_thickness: f64,
    pub pcc_offset: f64,
    pub working_space: f64,
    /// Raft projection beyond the building line, m.
    pub raft_projection: f64,
    /// Basement retaining wall thickness, m.
    pub retaining_wall_thickness: f64,
    /// Ground-floor bed concrete under flooring, m.
    pub floor_bed_thickness: f64,
    pub floor_bed_grade: ConcreteGrade,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructureNorms {
    /// Concrete per staircase per storey of 3.0 m, m³ (dog-legged, 1.2 m wide).
    pub staircase_m3_per_storey: f64,
    pub staircase_formwork_m2_per_storey: f64,
    pub sunshade_thickness_avg: f64,
    /// Sunshade extends beyond the opening on each side, m.
    pub sunshade_extra_each_side: f64,
    pub parapet_thickness: f64,
    pub coping_width: f64,
    pub coping_thickness: f64,
    /// Seismic band (load-bearing, zone ≥ III) depth, m.
    pub seismic_band_depth: f64,
    /// Load-bearing strip foundation average width, m.
    pub strip_footing_width: f64,
    /// PEB structural steel, kg per m² of covered area.
    pub peb_steel_kg_m2: f64,
    pub roof_sheeting_factor: f64,
    /// Waterproofing upturn on walls, m.
    pub wet_area_upturn: f64,
    pub terrace_upturn: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoineryNorms {
    pub frame: BTreeMap<DoorFrame, String>,
    pub shutter: BTreeMap<DoorShutter, String>,
    pub window: BTreeMap<WindowMaterial, String>,
    pub ventilator_code: String,
    pub hardware_code: String,
    pub grill_code: String,
    pub grill_kg_m2: f64,
    pub waterproofing: BTreeMap<WaterproofingSystem, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomPoints {
    pub light: u32,
    pub socket: u32,
    pub power: u32,
    pub ac: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceNorms {
    pub electrical_points: BTreeMap<RoomKind, RoomPoints>,
    /// Extra light points per m² for large open rooms (offices, halls, shops).
    pub open_area_light_per_m2: f64,
    pub cpvc_m_per_fixture_set: f64,
    pub swr_m_per_fixture_set: f64,
    pub fire_fighting_code: String,
    pub hvac_m2_per_tr: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportNorms {
    pub urban: f64,
    pub semi_urban: f64,
    pub rural: f64,
}

impl NormsBook {
    pub fn wastage(&self, code: &str) -> f64 {
        // Most specific key first: "cement_opc53" → "cement" → default.
        if let Some(w) = self.wastage_pct.get(code) {
            return *w;
        }
        let family = code.split('_').next().unwrap_or(code);
        *self.wastage_pct.get(family).or(self.wastage_pct.get("default")).unwrap_or(&0.0)
    }
}

fn nominal(parts: (f64, f64, f64), dry: f64, wc: f64, label: &str) -> ConcreteMix {
    let total = parts.0 + parts.1 + parts.2;
    let cement_m3 = dry * parts.0 / total;
    let cement_kg = cement_m3 * shared::units::CEMENT_DENSITY;
    let agg = dry * parts.2 / total;
    ConcreteMix {
        cement_kg,
        sand_m3: dry * parts.1 / total,
        agg20_m3: agg * 0.6,
        agg10_m3: agg * 0.4,
        water_l: cement_kg * wc,
        admixture_kg: 0.0,
        basis: label.to_string(),
    }
}

fn design(cement_kg: f64, sand_m3: f64, agg_m3: f64, wc: f64) -> ConcreteMix {
    ConcreteMix {
        cement_kg,
        sand_m3,
        agg20_m3: agg_m3 * 0.6,
        agg10_m3: agg_m3 * 0.4,
        water_l: cement_kg * wc,
        admixture_kg: cement_kg * 0.008,
        basis: "design mix – indicative; replace with the client's IS 10262 mix designs".into(),
    }
}

fn split(pairs: &[(u8, f64)]) -> BTreeMap<u8, f64> {
    pairs.iter().copied().collect()
}

fn paint(code: &str, per_m2: f64, unit: &str, coats: u8) -> PaintProduct {
    PaintProduct { material_code: code.into(), per_m2, unit: unit.into(), coats }
}

fn floor(code: &str, tile: Option<[f64; 2]>, bedding: Bedding, slurry: f64, grout: f64, wastage: f64) -> FlooringNorm {
    FlooringNorm { material_code: code.into(), tile_mm: tile, bedding, cement_slurry_kg_m2: slurry, grout_kg_m2: grout, wastage_pct: wastage }
}

impl Default for NormsBook {
    fn default() -> Self {
        use ConcreteGrade::*;
        let dry = 1.54;
        let mut mixes = BTreeMap::new();
        mixes.insert(M7_5, nominal((1.0, 4.0, 8.0), dry, 0.6, "nominal 1:4:8"));
        mixes.insert(M10, nominal((1.0, 3.0, 6.0), dry, 0.6, "nominal 1:3:6"));
        mixes.insert(M15, nominal((1.0, 2.0, 4.0), dry, 0.55, "nominal 1:2:4"));
        mixes.insert(M20, nominal((1.0, 1.5, 3.0), dry, 0.5, "nominal 1:1.5:3"));
        mixes.insert(M25, design(380.0, 0.44, 0.84, 0.45));
        mixes.insert(M30, design(400.0, 0.43, 0.83, 0.42));
        mixes.insert(M35, design(420.0, 0.42, 0.82, 0.40));
        mixes.insert(M40, design(440.0, 0.41, 0.81, 0.38));

        let masonry = BTreeMap::from([
            (MasonryUnit::RedClayBrick, MasonryUnitNorm { size_mm: [190.0, 90.0, 90.0], joint_mm: 10.0, bonding: Bonding::CementMortar, material_code: "brick_red_clay".into(), priced_per_m3: false }),
            (MasonryUnit::FlyAshBrick, MasonryUnitNorm { size_mm: [230.0, 75.0, 110.0], joint_mm: 10.0, bonding: Bonding::CementMortar, material_code: "brick_fly_ash".into(), priced_per_m3: false }),
            (MasonryUnit::AacBlock, MasonryUnitNorm { size_mm: [600.0, 200.0, 200.0], joint_mm: 3.0, bonding: Bonding::ThinBedAdhesive { adhesive_kg_per_m3: 30.0 }, material_code: "aac_block".into(), priced_per_m3: true }),
            (MasonryUnit::SolidConcreteBlock, MasonryUnitNorm { size_mm: [400.0, 200.0, 200.0], joint_mm: 10.0, bonding: Bonding::CementMortar, material_code: "concrete_block_solid".into(), priced_per_m3: false }),
            (MasonryUnit::HollowConcreteBlock, MasonryUnitNorm { size_mm: [400.0, 200.0, 200.0], joint_mm: 10.0, bonding: Bonding::CementMortar, material_code: "concrete_block_hollow".into(), priced_per_m3: false }),
            (MasonryUnit::LateriteStone, MasonryUnitNorm { size_mm: [390.0, 190.0, 190.0], joint_mm: 10.0, bonding: Bonding::CementMortar, material_code: "laterite_stone".into(), priced_per_m3: false }),
        ]);

        let kg_per_m3 = BTreeMap::from([
            ("footing".to_string(), 80.0),
            ("raft".to_string(), 110.0),
            ("pile".to_string(), 60.0),
            ("pile_cap".to_string(), 90.0),
            ("plinth_beam".to_string(), 120.0),
            ("column".to_string(), 180.0),
            ("beam".to_string(), 140.0),
            ("slab".to_string(), 90.0),
            ("lintel".to_string(), 60.0),
            ("sunshade".to_string(), 60.0),
            ("staircase".to_string(), 100.0),
            ("rcc_wall".to_string(), 55.0),
            ("retaining_wall".to_string(), 100.0),
            ("seismic_band".to_string(), 80.0),
            ("coping".to_string(), 30.0),
        ]);
        let diameter_split = BTreeMap::from([
            ("footing".to_string(), split(&[(10, 0.3), (12, 0.5), (16, 0.2)])),
            ("raft".to_string(), split(&[(12, 0.2), (16, 0.4), (20, 0.25), (25, 0.15)])),
            ("pile".to_string(), split(&[(8, 0.2), (16, 0.5), (20, 0.3)])),
            ("pile_cap".to_string(), split(&[(12, 0.3), (16, 0.5), (20, 0.2)])),
            ("plinth_beam".to_string(), split(&[(8, 0.2), (12, 0.5), (16, 0.3)])),
            ("column".to_string(), split(&[(8, 0.15), (12, 0.15), (16, 0.35), (20, 0.25), (25, 0.10)])),
            ("beam".to_string(), split(&[(8, 0.18), (12, 0.27), (16, 0.35), (20, 0.20)])),
            ("slab".to_string(), split(&[(8, 0.55), (10, 0.45)])),
            ("lintel".to_string(), split(&[(6, 0.3), (10, 0.3), (12, 0.4)])),
            ("sunshade".to_string(), split(&[(8, 0.6), (10, 0.4)])),
            ("staircase".to_string(), split(&[(8, 0.3), (10, 0.3), (12, 0.4)])),
            ("rcc_wall".to_string(), split(&[(8, 0.6), (10, 0.4)])),
            ("retaining_wall".to_string(), split(&[(10, 0.3), (12, 0.4), (16, 0.3)])),
            ("seismic_band".to_string(), split(&[(6, 0.3), (10, 0.7)])),
            ("coping".to_string(), split(&[(6, 1.0)])),
        ]);

        let flooring = BTreeMap::from([
            (FlooringMaterial::CeramicTile, floor("tile_ceramic", Some([300.0, 300.0]), Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.25, 6.0)),
            (FlooringMaterial::AntiSkidTile, floor("tile_antiskid", Some([300.0, 300.0]), Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.25, 6.0)),
            (FlooringMaterial::Vitrified600, floor("tile_vitrified_600", Some([600.0, 600.0]), Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.2, 6.0)),
            (FlooringMaterial::Vitrified800, floor("tile_vitrified_800", Some([800.0, 800.0]), Bedding::Adhesive { kg_m2: 5.0 }, 0.0, 0.2, 8.0)),
            (FlooringMaterial::LargeSlabTile, floor("tile_large_slab", Some([800.0, 1600.0]), Bedding::Adhesive { kg_m2: 6.0 }, 0.0, 0.15, 10.0)),
            (FlooringMaterial::Granite, floor("granite", None, Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.0, 8.0)),
            (FlooringMaterial::Marble, floor("marble", None, Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.0, 10.0)),
            (FlooringMaterial::KotaStone, floor("kota_stone", None, Bedding::Mortar { thickness_mm: 25.0, ratio: 4.0 }, 3.3, 0.0, 8.0)),
            (FlooringMaterial::Wooden, floor("wooden_flooring", None, Bedding::None, 0.0, 0.0, 7.0)),
            (FlooringMaterial::Terrazzo, floor("terrazzo_tile", Some([600.0, 600.0]), Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.2, 7.0)),
            (FlooringMaterial::PatternTile, floor("tile_patterned", Some([200.0, 200.0]), Bedding::Mortar { thickness_mm: 25.0, ratio: 4.0 }, 3.3, 0.3, 8.0)),
            (FlooringMaterial::TerracottaTile, floor("tile_terracotta", Some([300.0, 300.0]), Bedding::Mortar { thickness_mm: 20.0, ratio: 4.0 }, 3.3, 0.35, 8.0)),
            // dry on a sand bed, joints brushed with sand
            (FlooringMaterial::PaverBlock, floor("paver_block", Some([200.0, 100.0]), Bedding::None, 0.0, 0.0, 5.0)),
            (FlooringMaterial::CobbleStone, floor("cobble_stone", Some([100.0, 100.0]), Bedding::Mortar { thickness_mm: 40.0, ratio: 6.0 }, 0.0, 0.0, 5.0)),
            (FlooringMaterial::CementConcrete, floor("ips_flooring", None, Bedding::Concrete { thickness_mm: 50.0, grade: M15 }, 0.0, 0.0, 0.0)),
        ]);

        let paint = PaintNorms {
            putty: paint("wall_putty", 0.6, "kg", 2),
            interior_primer: paint("primer_interior", 0.11, "l", 1),
            exterior_primer: paint("primer_exterior", 0.12, "l", 1),
            interior: BTreeMap::from([
                (InteriorPaint::Distemper, paint("paint_distemper", 0.28, "kg", 2)),
                (InteriorPaint::Emulsion, paint("paint_emulsion", 0.17, "l", 2)),
                (InteriorPaint::PremiumEmulsion, paint("paint_premium_emulsion", 0.16, "l", 2)),
            ]),
            exterior: BTreeMap::from([
                (ExteriorPaint::CementPaint, paint("paint_cement", 0.45, "kg", 2)),
                (ExteriorPaint::ExteriorEmulsion, paint("paint_exterior_emulsion", 0.2, "l", 2)),
                (ExteriorPaint::PremiumExterior, paint("paint_premium_exterior", 0.2, "l", 2)),
            ]),
            putty_on_distemper: false,
        };

        use intake::SoilType::*;
        let foundation = FoundationNorms {
            sbc_kn_m2: BTreeMap::from([(Hard, 200.0), (Medium, 150.0), (Soft, 100.0), (BlackCotton, 100.0), (Rock, 400.0), (FilledUp, 75.0)]),
            load_kn_m2_per_storey: BTreeMap::from([
                (PropertyCategory::Residential, 12.0),
                (PropertyCategory::Commercial, 14.0),
                (PropertyCategory::Institutional, 14.0),
                (PropertyCategory::Industrial, 15.0),
                (PropertyCategory::MixedUse, 13.5),
            ]),
            area_per_column_m2: BTreeMap::from([
                (PropertyCategory::Residential, 14.0),
                (PropertyCategory::Commercial, 25.0),
                (PropertyCategory::Institutional, 20.0),
                (PropertyCategory::Industrial, 36.0),
                (PropertyCategory::MixedUse, 20.0),
            ]),
            min_footing_m: 1.2,
            max_footing_m: 4.5,
            pcc_thickness: 0.1,
            pcc_offset: 0.1,
            working_space: 0.3,
            raft_projection: 0.5,
            retaining_wall_thickness: 0.3,
            floor_bed_thickness: 0.1,
            floor_bed_grade: M10,
        };

        let structure = StructureNorms {
            staircase_m3_per_storey: 2.2,
            staircase_formwork_m2_per_storey: 12.0,
            sunshade_thickness_avg: 0.075,
            sunshade_extra_each_side: 0.15,
            parapet_thickness: 0.115,
            coping_width: 0.3,
            coping_thickness: 0.075,
            seismic_band_depth: 0.15,
            strip_footing_width: 0.9,
            peb_steel_kg_m2: 30.0,
            roof_sheeting_factor: 1.08,
            wet_area_upturn: 0.3,
            terrace_upturn: 0.3,
        };

        let joinery = JoineryNorms {
            frame: BTreeMap::from([
                (DoorFrame::SalWood, "door_frame_sal".into()),
                (DoorFrame::TeakWood, "door_frame_teak".into()),
                (DoorFrame::Wpc, "door_frame_wpc".into()),
                (DoorFrame::PressedSteel, "door_frame_steel".into()),
                (DoorFrame::Granite, "door_frame_granite".into()),
            ]),
            shutter: BTreeMap::from([
                (DoorShutter::FlushDoor, "door_shutter_flush".into()),
                (DoorShutter::PanelDoor, "door_shutter_panel".into()),
                (DoorShutter::TeakShutter, "door_shutter_teak".into()),
                (DoorShutter::WpcShutter, "door_shutter_wpc".into()),
                (DoorShutter::FireRated, "door_shutter_fire".into()),
            ]),
            window: BTreeMap::from([
                (WindowMaterial::Upvc, "window_upvc".into()),
                (WindowMaterial::Aluminium, "window_aluminium".into()),
                (WindowMaterial::Wood, "window_wood".into()),
                (WindowMaterial::Steel, "window_steel".into()),
            ]),
            ventilator_code: "ventilator_louvered".into(),
            hardware_code: "door_hardware_set".into(),
            grill_code: "ms_grill".into(),
            grill_kg_m2: 12.0,
            waterproofing: BTreeMap::from([
                (WaterproofingSystem::Cementitious, "waterproofing_cementitious".into()),
                (WaterproofingSystem::AppMembrane, "waterproofing_membrane".into()),
                (WaterproofingSystem::Polyurethane, "waterproofing_pu".into()),
                (WaterproofingSystem::Crystalline, "waterproofing_crystalline".into()),
            ]),
        };

        let pts = |light, socket, power, ac| RoomPoints { light, socket, power, ac };
        let electrical_points = BTreeMap::from([
            (RoomKind::Living, pts(4, 4, 1, 1)),
            (RoomKind::Dining, pts(2, 2, 0, 0)),
            (RoomKind::Bedroom, pts(3, 3, 1, 1)),
            (RoomKind::Kitchen, pts(2, 2, 3, 0)),
            (RoomKind::Toilet, pts(2, 1, 1, 0)),
            (RoomKind::Bathroom, pts(2, 1, 1, 0)),
            (RoomKind::Utility, pts(1, 1, 1, 0)),
            (RoomKind::Balcony, pts(1, 1, 0, 0)),
            (RoomKind::Verandah, pts(2, 1, 0, 0)),
            (RoomKind::Passage, pts(2, 1, 0, 0)),
            (RoomKind::Lobby, pts(3, 1, 0, 0)),
            (RoomKind::Staircase, pts(2, 0, 0, 0)),
            (RoomKind::Pooja, pts(1, 1, 0, 0)),
            (RoomKind::Store, pts(1, 1, 0, 0)),
            (RoomKind::Study, pts(2, 3, 0, 1)),
            (RoomKind::Office, pts(4, 6, 1, 1)),
            (RoomKind::Cabin, pts(2, 3, 0, 1)),
            (RoomKind::Conference, pts(4, 4, 1, 1)),
            (RoomKind::Shop, pts(4, 3, 1, 1)),
            (RoomKind::Hall, pts(6, 4, 1, 2)),
            (RoomKind::Parking, pts(2, 1, 0, 0)),
            (RoomKind::Other, pts(1, 1, 0, 0)),
        ]);

        let wastage_pct = BTreeMap::from([
            ("default".to_string(), 0.0),
            ("cement".to_string(), 2.0),
            ("sand".to_string(), 5.0),
            ("agg".to_string(), 5.0),
            ("steel".to_string(), 3.0),
            ("binding".to_string(), 0.0),
            ("rmc".to_string(), 2.0),
            ("brick".to_string(), 5.0),
            ("aac".to_string(), 3.0),
            ("concrete".to_string(), 4.0),
            ("laterite".to_string(), 5.0),
            ("wall".to_string(), 5.0),
            ("primer".to_string(), 5.0),
            ("paint".to_string(), 5.0),
            ("admixture".to_string(), 2.0),
            ("tile".to_string(), 3.0),
            ("gypsum".to_string(), 5.0),
        ]);

        NormsBook {
            version: "2026.12-default".into(),
            reviewed: false,
            notes: "Default engineering norms based on common Indian practice (IS 1200 measurement, IS 456, nominal mixes per IS 456 Table 9 conventions). Design-mix contents, steel ratios and services norms are indicative and must be approved by the client's QS / structural team before go-live.".into(),
            masonry,
            mortar: MortarNorms { dry_factor: 1.33, extra_fraction: 0.10 },
            concrete: ConcreteNorms { dry_factor: dry, mixes },
            steel: SteelNorms {
                kg_per_m3,
                seismic_factor: BTreeMap::from([(2, 1.0), (3, 1.05), (4, 1.10), (5, 1.15)]),
                height_factor: vec![(1, 1.0), (6, 1.08), (11, 1.15), (21, 1.30)],
                diameter_split,
                binding_wire_kg_per_tonne: 10.0,
            },
            plaster: PlasterNorms { dry_factor: 1.27, joint_fill_fraction: 0.20, gypsum_kg_per_m2_mm: 0.9, no_deduction_upto_m2: 0.5, one_face_upto_m2: 3.0 },
            flooring,
            wall_tile: WallTileNorm { material_code: "tile_wall".into(), tile_mm: [300.0, 600.0], adhesive_kg_m2: 4.0, grout_kg_m2: 0.25, wastage_pct: 7.0 },
            paint,
            foundation,
            structure,
            joinery,
            services: ServiceNorms {
                electrical_points,
                open_area_light_per_m2: 0.08,
                cpvc_m_per_fixture_set: 8.0,
                swr_m_per_fixture_set: 6.0,
                fire_fighting_code: "fire_fighting_system".into(),
                hvac_m2_per_tr: 14.0,
            },
            wastage_pct,
            transport_pct: TransportNorms { urban: 2.0, semi_urban: 3.0, rural: 5.0 },
            labour: LabourNorms::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m20_nominal_is_about_8_bags() {
        let n = NormsBook::default();
        let m = &n.concrete.mixes[&ConcreteGrade::M20];
        let bags = m.cement_kg / 50.0;
        assert!((bags - 8.06).abs() < 0.02, "{bags}");
        assert!((m.sand_m3 - 0.42).abs() < 0.01);
        assert!((m.agg20_m3 + m.agg10_m3 - 0.84).abs() < 0.01);
    }

    #[test]
    fn wastage_lookup_by_family() {
        let n = NormsBook::default();
        assert_eq!(n.wastage("cement_opc53"), 2.0);
        assert_eq!(n.wastage("brick_red_clay"), 5.0);
        assert_eq!(n.wastage("unknown_code"), 0.0);
    }

    #[test]
    fn serialises_for_api() {
        let json = serde_json::to_value(NormsBook::default()).unwrap();
        assert!(json["masonry"]["red_clay_brick"].is_object());
    }
}
