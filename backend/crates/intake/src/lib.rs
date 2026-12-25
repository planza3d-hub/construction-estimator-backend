//! Intake service – the questionnaire answered for every project before any
//! calculation. Every answer is stored with the project as the versioned
//! "estimate basis"; changing an answer and re-running produces a new
//! estimate revision that can be compared with the previous one.

pub mod enums;
mod validate;

use std::collections::BTreeMap;

use geometry::RoomKind;
use serde::{Deserialize, Serialize};

pub use enums::*;
pub use validate::validate;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectIntake {
    pub location: LocationInput,
    pub property: PropertyInput,
    pub building: BuildingInput,
    pub structure: StructureInput,
    pub materials: MaterialInput,
    pub finishes: FinishInput,
    pub openings: OpeningDefaults,
    pub services: ServicesScope,
    pub cost: CostSettings,
}

// ───────────────────────────── Step 1: location ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocationInput {
    /// Two-letter state / UT code, e.g. "MH".
    pub state_code: String,
    pub city: String,
    pub district: Option<String>,
    pub pincode: Option<String>,
    pub site_setting: SiteSetting,
    /// Overrides – when `None` the value comes from the location database.
    pub seismic_zone: Option<u8>,
    pub wind_speed: Option<u16>,
    pub coastal: Option<bool>,
    /// IS 456 exposure; when `None` it is derived (coastal → severe, else moderate).
    pub exposure: Option<Exposure>,
}

impl Default for LocationInput {
    fn default() -> Self {
        Self {
            state_code: String::new(),
            city: String::new(),
            district: None,
            pincode: None,
            site_setting: SiteSetting::Urban,
            seismic_zone: None,
            wind_speed: None,
            coastal: None,
            exposure: None,
        }
    }
}

// ───────────────────────────── Step 2: property ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropertyInput {
    pub category: PropertyCategory,
    pub subtype: PropertySubtype,
    /// Number of dwelling units / shops – used for per-unit services norms.
    pub units: Option<u32>,
}

impl Default for PropertyInput {
    fn default() -> Self {
        Self { category: PropertyCategory::Residential, subtype: PropertySubtype::ApartmentLowRise, units: None }
    }
}

// ──────────────────────────── Step 3: building ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildingInput {
    /// Storeys above ground including the ground floor (G+3 → 4).
    pub floors_above_ground: u32,
    pub basements: u32,
    pub stilt_parking: bool,
    /// Floor-to-floor heights, metres.
    pub ground_floor_height: f64,
    pub typical_floor_height: f64,
    pub basement_height: f64,
    /// Plinth height above natural ground level, metres.
    pub plinth_height: f64,
    pub parapet_height: f64,
    pub lifts: u32,
    /// Built-up area per floor as declared by the client, m² – cross-checks drawing scale.
    pub declared_built_up_area: Option<f64>,
}

impl Default for BuildingInput {
    fn default() -> Self {
        Self {
            floors_above_ground: 1,
            basements: 0,
            stilt_parking: false,
            ground_floor_height: 3.0,
            typical_floor_height: 3.0,
            basement_height: 3.3,
            plinth_height: 0.45,
            parapet_height: 1.0,
            lifts: 0,
            declared_built_up_area: None,
        }
    }
}

// ─────────────────────────── Step 4: structure ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StructureInput {
    pub system: StructuralSystem,
    pub soil: SoilType,
    pub soil_report_available: bool,
    /// Safe bearing capacity, kN/m². `None` → default for the soil type.
    pub safe_bearing_capacity: Option<f64>,
    pub foundation: FoundationType,
    /// Depth of foundation below ground level, metres.
    pub foundation_depth: f64,
    pub structural_drawings_available: bool,
    pub slab_thickness: f64,
    /// Overall beam depth including slab, metres.
    pub beam_depth: f64,
    /// Beam width; `None` → external wall thickness.
    pub beam_width: Option<f64>,
    /// Default column size where the drawing shows no columns, metres (b × d).
    pub column_width: f64,
    pub column_depth: f64,
    pub plinth_beam_width: f64,
    pub plinth_beam_depth: f64,
    /// Lintel depth over openings, metres.
    pub lintel_depth: f64,
    /// Lintel bearing on each side of an opening, metres.
    pub lintel_bearing: f64,
    pub provide_sunshades: bool,
    pub sunshade_projection: f64,
    /// Pile inputs (only when foundation = pile).
    pub pile_diameter: f64,
    pub pile_depth: f64,
    pub piles_per_column: u32,
    /// Raft thickness (only when foundation = raft).
    pub raft_thickness: f64,
    /// Aluminium formwork: RCC wall thickness.
    pub rcc_wall_thickness: f64,
    /// Largest centre-to-centre column spacing along a beam when columns are
    /// laid out automatically, metres.
    pub max_column_span: f64,
    /// Structural engineer who reviewed the frame (name / registration), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_by: Option<String>,
}

impl Default for StructureInput {
    fn default() -> Self {
        Self {
            system: StructuralSystem::RccFrame,
            soil: SoilType::Medium,
            soil_report_available: false,
            safe_bearing_capacity: None,
            foundation: FoundationType::Isolated,
            foundation_depth: 1.5,
            structural_drawings_available: false,
            slab_thickness: 0.125,
            beam_depth: 0.45,
            beam_width: None,
            column_width: 0.23,
            column_depth: 0.45,
            plinth_beam_width: 0.23,
            plinth_beam_depth: 0.35,
            lintel_depth: 0.15,
            lintel_bearing: 0.15,
            provide_sunshades: true,
            sunshade_projection: 0.6,
            pile_diameter: 0.5,
            pile_depth: 12.0,
            piles_per_column: 2,
            raft_thickness: 0.6,
            rcc_wall_thickness: 0.15,
            max_column_span: 4.5,
            reviewed_by: None,
        }
    }
}

// ─────────────────────────── Step 5: materials ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ElementGrades {
    pub pcc: ConcreteGrade,
    pub footing: ConcreteGrade,
    pub column: ConcreteGrade,
    pub beam: ConcreteGrade,
    pub slab: ConcreteGrade,
    pub lintel: ConcreteGrade,
}

impl Default for ElementGrades {
    fn default() -> Self {
        Self {
            pcc: ConcreteGrade::M10,
            footing: ConcreteGrade::M25,
            column: ConcreteGrade::M25,
            beam: ConcreteGrade::M25,
            slab: ConcreteGrade::M25,
            lintel: ConcreteGrade::M20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasonrySpec {
    pub unit: MasonryUnit,
    /// Unit size override in mm (length, height, width). `None` → catalogue default.
    #[serde(default)]
    pub size_mm: Option<[f64; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlasterSpec {
    pub internal_mm: f64,
    /// Cement : sand ratio as 1 : N.
    pub internal_ratio: f64,
    pub external_mm: f64,
    pub external_ratio: f64,
    pub ceiling_mm: f64,
    pub ceiling_ratio: f64,
    /// Use gypsum plaster on internal walls instead of cement plaster.
    pub gypsum_internal: bool,
}

impl Default for PlasterSpec {
    fn default() -> Self {
        Self {
            internal_mm: 12.0,
            internal_ratio: 6.0,
            external_mm: 20.0,
            external_ratio: 4.0,
            ceiling_mm: 6.0,
            ceiling_ratio: 3.0,
            gypsum_internal: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialInput {
    pub concrete_supply: ConcreteSupply,
    pub cement_type: CementType,
    pub grades: ElementGrades,
    pub steel_grade: SteelGrade,
    pub external_masonry: MasonrySpec,
    pub internal_masonry: MasonrySpec,
    pub partition_masonry: MasonrySpec,
    /// Masonry mortar, cement : sand = 1 : N.
    pub mortar_ratio: f64,
    pub sand_type: SandType,
    pub plaster: PlasterSpec,
    pub waterproofing: WaterproofingSystem,
    pub anti_termite_treatment: bool,
}

impl Default for MaterialInput {
    fn default() -> Self {
        Self {
            concrete_supply: ConcreteSupply::ReadyMix,
            cement_type: CementType::Opc53,
            grades: ElementGrades::default(),
            steel_grade: SteelGrade::Fe500D,
            external_masonry: MasonrySpec { unit: MasonryUnit::RedClayBrick, size_mm: None },
            internal_masonry: MasonrySpec { unit: MasonryUnit::RedClayBrick, size_mm: None },
            partition_masonry: MasonrySpec { unit: MasonryUnit::RedClayBrick, size_mm: None },
            mortar_ratio: 6.0,
            sand_type: SandType::MSand,
            plaster: PlasterSpec::default(),
            waterproofing: WaterproofingSystem::Cementitious,
            anti_termite_treatment: true,
        }
    }
}

// ──────────────────────────── Step 6: finishes ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishInput {
    pub package: FinishPackage,
    /// Per-room-type flooring overrides; unspecified rooms follow the package.
    pub flooring: BTreeMap<RoomKind, FlooringMaterial>,
    pub skirting_height: f64,
    pub toilet_dado_height: f64,
    pub kitchen_dado_height: f64,
    pub interior_paint: Option<InteriorPaint>,
    pub exterior_paint: Option<ExteriorPaint>,
    pub door_frame: Option<DoorFrame>,
    pub door_shutter: Option<DoorShutter>,
    pub window_material: Option<WindowMaterial>,
    pub window_grills: bool,
    pub false_ceiling_rooms: Vec<RoomKind>,
    /// Kitchen granite platform length per kitchen, metres.
    pub kitchen_platform_length: f64,
}

impl Default for FinishInput {
    fn default() -> Self {
        Self {
            package: FinishPackage::Standard,
            flooring: BTreeMap::new(),
            skirting_height: 0.1,
            toilet_dado_height: 2.1,
            kitchen_dado_height: 0.6,
            interior_paint: None,
            exterior_paint: None,
            door_frame: None,
            door_shutter: None,
            window_material: None,
            window_grills: true,
            false_ceiling_rooms: Vec::new(),
            kitchen_platform_length: 3.0,
        }
    }
}

impl FinishInput {
    /// Flooring for a room type: explicit override, else the package default.
    pub fn flooring_for(&self, kind: RoomKind) -> Option<FlooringMaterial> {
        if let Some(f) = self.flooring.get(&kind) {
            return Some(*f);
        }
        if matches!(kind, RoomKind::Lift | RoomKind::Duct) {
            return None;
        }
        use FinishPackage::*;
        use FlooringMaterial::*;
        Some(match (self.package, kind) {
            (_, k) if k.is_wet() || matches!(k, RoomKind::Balcony | RoomKind::Terrace) => AntiSkidTile,
            (_, RoomKind::Parking) => CementConcrete,
            (_, RoomKind::Staircase) => Granite,
            (Economy, _) => CeramicTile,
            (Standard, _) => Vitrified600,
            (Premium, _) => Vitrified800,
            (Luxury, RoomKind::Bedroom) => Wooden,
            (Luxury, _) => Marble,
        })
    }

    pub fn interior_paint(&self) -> InteriorPaint {
        self.interior_paint.unwrap_or(match self.package {
            FinishPackage::Economy => InteriorPaint::Distemper,
            FinishPackage::Standard => InteriorPaint::Emulsion,
            _ => InteriorPaint::PremiumEmulsion,
        })
    }

    pub fn exterior_paint(&self) -> ExteriorPaint {
        self.exterior_paint.unwrap_or(match self.package {
            FinishPackage::Economy => ExteriorPaint::CementPaint,
            FinishPackage::Standard => ExteriorPaint::ExteriorEmulsion,
            _ => ExteriorPaint::PremiumExterior,
        })
    }

    pub fn door_frame(&self) -> DoorFrame {
        self.door_frame.unwrap_or(match self.package {
            FinishPackage::Economy => DoorFrame::PressedSteel,
            FinishPackage::Standard => DoorFrame::SalWood,
            _ => DoorFrame::TeakWood,
        })
    }

    pub fn door_shutter(&self) -> DoorShutter {
        self.door_shutter.unwrap_or(match self.package {
            FinishPackage::Economy | FinishPackage::Standard => DoorShutter::FlushDoor,
            FinishPackage::Premium => DoorShutter::PanelDoor,
            FinishPackage::Luxury => DoorShutter::TeakShutter,
        })
    }

    pub fn window_material(&self) -> WindowMaterial {
        self.window_material.unwrap_or(match self.package {
            FinishPackage::Economy => WindowMaterial::Steel,
            FinishPackage::Standard => WindowMaterial::Aluminium,
            _ => WindowMaterial::Upvc,
        })
    }
}

// ─────────────────────── Door / window schedule ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    /// Tag as written on the drawing ("D", "D1", "W2", "V").
    pub tag: String,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub sill: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpeningDefaults {
    pub door_height: f64,
    pub window_height: f64,
    pub window_sill: f64,
    pub ventilator_height: f64,
    pub ventilator_sill: f64,
    /// Schedule from the drawing; matched by opening tag.
    pub schedule: Vec<ScheduleEntry>,
}

impl Default for OpeningDefaults {
    fn default() -> Self {
        Self {
            door_height: 2.1,
            window_height: 1.2,
            window_sill: 0.9,
            ventilator_height: 0.45,
            ventilator_sill: 1.8,
            schedule: Vec::new(),
        }
    }
}

// ──────────────────────────── Step 7: services ──────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServicesScope {
    pub electrical: bool,
    pub plumbing: bool,
    pub fire_fighting: bool,
    pub hvac: bool,
    pub external_development: bool,
    /// Price the furniture, kitchen units and site items placed from the
    /// design library. Intakes saved before this existed get `true`.
    pub interiors: bool,
}

impl Default for ServicesScope {
    fn default() -> Self {
        Self { electrical: true, plumbing: true, fire_fighting: false, hvac: false, external_development: false, interiors: true }
    }
}

// ──────────────────────────── Step 8: cost ──────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CostSettings {
    pub rate_source: RateSource,
    /// Rates effective on this date are used (ISO date). `None` → today.
    pub rate_date: Option<chrono::NaiveDate>,
    /// Escalation applied per year from the rate date to construction mid-point.
    pub escalation_pct_per_year: f64,
    pub months_to_construction_midpoint: u32,
    pub include_gst: bool,
    pub include_transport: bool,
    pub contingency_pct: f64,
    /// Overrides of norm wastage percentages by material code.
    pub wastage_overrides: BTreeMap<String, f64>,
    /// Price labour (man-day norms × trade day rates). Default on; stored
    /// intakes without the field get `true` via `#[serde(default)]`.
    pub include_labour: bool,
    /// Labour contractor's overhead & profit on the labour cost, %. Default 0:
    /// the sample day rates are contractor all-in rates. Set ~10–15 when the
    /// labour rates are bare wages (e.g. statutory minimum wages).
    pub labour_overhead_pct: f64,
}

impl Default for CostSettings {
    fn default() -> Self {
        Self {
            rate_source: RateSource::CompanyRates,
            rate_date: None,
            escalation_pct_per_year: 0.0,
            months_to_construction_midpoint: 0,
            include_gst: true,
            include_transport: true,
            contingency_pct: 3.0,
            wastage_overrides: BTreeMap::new(),
            include_labour: true,
            labour_overhead_pct: 0.0,
        }
    }
}

impl Default for ProjectIntake {
    fn default() -> Self {
        Self {
            location: LocationInput::default(),
            property: PropertyInput::default(),
            building: BuildingInput::default(),
            structure: StructureInput::default(),
            materials: MaterialInput::default(),
            finishes: FinishInput::default(),
            openings: OpeningDefaults::default(),
            services: ServicesScope::default(),
            cost: CostSettings::default(),
        }
    }
}

impl ProjectIntake {
    /// Sensible starting answers for a property type; the wizard pre-fills
    /// these and the user changes what differs.
    pub fn defaults_for(subtype: PropertySubtype) -> Self {
        use PropertySubtype::*;
        let mut i = ProjectIntake::default();
        i.property.subtype = subtype;
        i.property.category = subtype.category();
        let b = &mut i.building;
        let s = &mut i.structure;
        match subtype {
            IndependentHouse | RowHouse => {
                b.floors_above_ground = 2;
                s.foundation = FoundationType::Isolated;
                i.materials.concrete_supply = ConcreteSupply::SiteMix;
                i.materials.grades.footing = ConcreteGrade::M20;
                i.materials.grades.column = ConcreteGrade::M20;
                i.materials.grades.beam = ConcreteGrade::M20;
                i.materials.grades.slab = ConcreteGrade::M20;
            }
            AffordableHousing => {
                b.floors_above_ground = 5;
                i.finishes.package = FinishPackage::Economy;
                i.materials.external_masonry.unit = MasonryUnit::FlyAshBrick;
                i.materials.internal_masonry.unit = MasonryUnit::FlyAshBrick;
                i.materials.partition_masonry.unit = MasonryUnit::FlyAshBrick;
            }
            ApartmentLowRise => {
                b.floors_above_ground = 5;
                b.stilt_parking = true;
                b.lifts = 1;
            }
            ApartmentMidRise => {
                b.floors_above_ground = 12;
                b.stilt_parking = true;
                b.basements = 1;
                b.lifts = 2;
                s.foundation = FoundationType::Raft;
                s.column_depth = 0.6;
                s.beam_depth = 0.6;
                i.materials.grades.column = ConcreteGrade::M30;
                i.materials.external_masonry.unit = MasonryUnit::AacBlock;
                i.materials.internal_masonry.unit = MasonryUnit::AacBlock;
                i.materials.partition_masonry.unit = MasonryUnit::AacBlock;
            }
            ApartmentHighRise => {
                b.floors_above_ground = 25;
                b.basements = 2;
                b.lifts = 4;
                b.typical_floor_height = 3.0;
                s.system = StructuralSystem::AluminiumFormwork;
                s.foundation = FoundationType::Raft;
                s.raft_thickness = 1.5;
                i.materials.grades.column = ConcreteGrade::M40;
                i.materials.grades.slab = ConcreteGrade::M30;
                i.materials.grades.beam = ConcreteGrade::M30;
                i.materials.grades.footing = ConcreteGrade::M35;
                i.services.fire_fighting = true;
            }
            Office | Mall | Hotel | Hospital => {
                b.floors_above_ground = 6;
                b.basements = 1;
                b.ground_floor_height = 4.5;
                b.typical_floor_height = 3.9;
                b.lifts = 3;
                s.foundation = FoundationType::Raft;
                s.slab_thickness = 0.15;
                s.beam_depth = 0.6;
                s.column_width = 0.45;
                s.column_depth = 0.6;
                i.materials.grades.column = ConcreteGrade::M30;
                i.finishes.package = FinishPackage::Premium;
                i.materials.external_masonry.unit = MasonryUnit::AacBlock;
                i.materials.internal_masonry.unit = MasonryUnit::AacBlock;
                i.materials.partition_masonry.unit = MasonryUnit::AacBlock;
                i.services.fire_fighting = true;
                i.services.hvac = true;
            }
            Retail => {
                b.floors_above_ground = 3;
                b.ground_floor_height = 4.5;
                b.typical_floor_height = 3.6;
                s.slab_thickness = 0.15;
            }
            School | Hostel => {
                b.floors_above_ground = 4;
                b.typical_floor_height = 3.6;
                b.ground_floor_height = 3.6;
                s.slab_thickness = 0.15;
                i.services.fire_fighting = true;
            }
            Warehouse | Factory => {
                b.floors_above_ground = 1;
                b.ground_floor_height = 9.0;
                s.system = StructuralSystem::SteelPeb;
                i.finishes.package = FinishPackage::Economy;
                i.materials.external_masonry.unit = MasonryUnit::SolidConcreteBlock;
                i.materials.internal_masonry.unit = MasonryUnit::SolidConcreteBlock;
                i.materials.partition_masonry.unit = MasonryUnit::SolidConcreteBlock;
            }
        }
        i
    }
}

/// All choice lists for the wizard, keyed by field.
pub fn options() -> serde_json::Value {
    let room_kinds: Vec<_> = RoomKind::ALL
        .iter()
        .map(|k| serde_json::json!({ "value": serde_json::to_value(k).unwrap(), "label": k.label() }))
        .collect();
    let subtypes: Vec<_> = PropertySubtype::ALL
        .iter()
        .map(|s| {
            serde_json::json!({
                "value": serde_json::to_value(s).unwrap(),
                "label": s.label(),
                "category": serde_json::to_value(s.category()).unwrap(),
            })
        })
        .collect();
    serde_json::json!({
        "site_setting": SiteSetting::options(),
        "exposure": Exposure::options(),
        "property_category": PropertyCategory::options(),
        "property_subtype": subtypes,
        "structural_system": StructuralSystem::options(),
        "soil_type": SoilType::options(),
        "foundation_type": FoundationType::options(),
        "concrete_supply": ConcreteSupply::options(),
        "cement_type": CementType::options(),
        "concrete_grade": ConcreteGrade::options(),
        "steel_grade": SteelGrade::options(),
        "masonry_unit": MasonryUnit::options(),
        "sand_type": SandType::options(),
        "waterproofing": WaterproofingSystem::options(),
        "finish_package": FinishPackage::options(),
        "flooring_material": FlooringMaterial::options(),
        "interior_paint": InteriorPaint::options(),
        "exterior_paint": ExteriorPaint::options(),
        "door_frame": DoorFrame::options(),
        "door_shutter": DoorShutter::options(),
        "window_material": WindowMaterial::options(),
        "rate_source": RateSource::options(),
        "room_kind": room_kinds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_fills_defaults() {
        let i: ProjectIntake =
            serde_json::from_str(r#"{"location":{"state_code":"KA","city":"Bengaluru"},"building":{"floors_above_ground":4}}"#)
                .unwrap();
        assert_eq!(i.building.floors_above_ground, 4);
        assert_eq!(i.building.typical_floor_height, 3.0);
        assert_eq!(i.materials.mortar_ratio, 6.0);
    }

    #[test]
    fn package_flooring() {
        let f = FinishInput::default();
        assert_eq!(f.flooring_for(RoomKind::Toilet), Some(FlooringMaterial::AntiSkidTile));
        assert_eq!(f.flooring_for(RoomKind::Bedroom), Some(FlooringMaterial::Vitrified600));
        assert_eq!(f.flooring_for(RoomKind::Duct), None);
    }

    #[test]
    fn high_rise_defaults_to_aluminium_formwork() {
        let i = ProjectIntake::defaults_for(PropertySubtype::ApartmentHighRise);
        assert_eq!(i.structure.system, StructuralSystem::AluminiumFormwork);
        assert_eq!(i.property.category, PropertyCategory::Residential);
    }
}
