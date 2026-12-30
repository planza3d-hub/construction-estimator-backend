//! Choice lists used by the intake wizard. Each enum exposes `ALL` and
//! `label()` so the frontend can render options straight from the API.

use serde::{Deserialize, Serialize};

macro_rules! labeled_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $label:expr),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn label(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }
            /// `[{ value, label }]` for the options API.
            pub fn options() -> serde_json::Value {
                serde_json::Value::Array(Self::ALL.iter().map(|v| serde_json::json!({
                    "value": serde_json::to_value(v).unwrap(),
                    "label": v.label(),
                })).collect())
            }
        }
    };
}

labeled_enum!(SiteSetting { Urban => "Urban / Metro", SemiUrban => "Semi-urban / Town", Rural => "Rural" });

labeled_enum!(
    /// IS 456 Table 3 exposure condition.
    Exposure {
        Mild => "Mild – protected, inland",
        Moderate => "Moderate – sheltered from heavy rain, buried in non-aggressive soil",
        Severe => "Severe – coastal environment, heavy rain, alternate wetting/drying",
        VerySevere => "Very severe – exposed to sea-water spray, aggressive soil",
        Extreme => "Extreme – tidal zone / in contact with aggressive chemicals",
    }
);

labeled_enum!(PropertyCategory {
    Residential => "Residential",
    Commercial => "Commercial",
    Institutional => "Institutional",
    Industrial => "Industrial",
    MixedUse => "Mixed use",
});

labeled_enum!(PropertySubtype {
    IndependentHouse => "Independent house / Villa",
    RowHouse => "Row house",
    ApartmentLowRise => "Apartment – low rise (≤ G+4)",
    ApartmentMidRise => "Apartment – mid rise (G+5 to G+14)",
    ApartmentHighRise => "Apartment – high rise (G+15 and above)",
    AffordableHousing => "Affordable / EWS housing",
    Office => "Office building",
    Retail => "Retail / Showroom",
    Mall => "Shopping mall",
    Hotel => "Hotel",
    Hospital => "Hospital",
    School => "School / College",
    Hostel => "Hostel",
    Warehouse => "Warehouse",
    Factory => "Factory",
});

impl PropertySubtype {
    pub fn category(self) -> PropertyCategory {
        use PropertySubtype::*;
        match self {
            IndependentHouse | RowHouse | ApartmentLowRise | ApartmentMidRise | ApartmentHighRise | AffordableHousing => {
                PropertyCategory::Residential
            }
            Office | Retail | Mall | Hotel => PropertyCategory::Commercial,
            Hospital | School | Hostel => PropertyCategory::Institutional,
            Warehouse | Factory => PropertyCategory::Industrial,
        }
    }
}

labeled_enum!(StructuralSystem {
    RccFrame => "RCC frame with masonry infill",
    LoadBearing => "Load-bearing masonry",
    AluminiumFormwork => "Monolithic RCC – aluminium formwork (Mivan type)",
    Precast => "Precast concrete",
    SteelPeb => "Structural steel / PEB",
});

labeled_enum!(SoilType {
    Hard => "Hard soil / murrum",
    Medium => "Medium soil",
    Soft => "Soft soil / clay",
    BlackCotton => "Black cotton (expansive) soil",
    Rock => "Rock",
    FilledUp => "Filled-up ground",
});

labeled_enum!(FoundationType {
    Isolated => "Isolated footings",
    Combined => "Combined footings",
    Strip => "Strip / wall footing",
    Raft => "Raft / mat",
    Pile => "Pile foundation",
});

labeled_enum!(ConcreteSupply { ReadyMix => "Ready-mix concrete (RMC)", SiteMix => "Site-mixed concrete" });

labeled_enum!(CementType {
    Opc43 => "OPC 43 grade",
    Opc53 => "OPC 53 grade",
    Ppc => "PPC (Portland Pozzolana)",
    Psc => "PSC (Portland Slag)",
});

labeled_enum!(ConcreteGrade {
    M7_5 => "M7.5",
    M10 => "M10",
    M15 => "M15",
    M20 => "M20",
    M25 => "M25",
    M30 => "M30",
    M35 => "M35",
    M40 => "M40",
});

impl ConcreteGrade {
    pub fn mpa(self) -> f64 {
        match self {
            ConcreteGrade::M7_5 => 7.5,
            ConcreteGrade::M10 => 10.0,
            ConcreteGrade::M15 => 15.0,
            ConcreteGrade::M20 => 20.0,
            ConcreteGrade::M25 => 25.0,
            ConcreteGrade::M30 => 30.0,
            ConcreteGrade::M35 => 35.0,
            ConcreteGrade::M40 => 40.0,
        }
    }
}

labeled_enum!(SteelGrade { Fe500 => "Fe 500", Fe500D => "Fe 500D", Fe550D => "Fe 550D" });

labeled_enum!(MasonryUnit {
    RedClayBrick => "Red clay brick",
    FlyAshBrick => "Fly-ash brick",
    AacBlock => "AAC block",
    SolidConcreteBlock => "Solid concrete block",
    HollowConcreteBlock => "Hollow concrete block",
    LateriteStone => "Laterite stone",
});

labeled_enum!(SandType { MSand => "Manufactured sand (M-sand / P-sand)", RiverSand => "River sand" });

labeled_enum!(WaterproofingSystem {
    Cementitious => "Cementitious coating",
    AppMembrane => "APP / SBS membrane",
    Polyurethane => "Polyurethane (PU) coating",
    Crystalline => "Crystalline admixture / coating",
});

labeled_enum!(FinishPackage {
    Economy => "Economy",
    Standard => "Standard",
    Premium => "Premium",
    Luxury => "Luxury",
});

labeled_enum!(FlooringMaterial {
    CeramicTile => "Ceramic tile 300×300",
    AntiSkidTile => "Anti-skid ceramic tile 300×300",
    Vitrified600 => "Vitrified tile 600×600",
    Vitrified800 => "Vitrified tile 800×800",
    LargeSlabTile => "Large-format slab tile 800×1600",
    Granite => "Granite 18 mm",
    Marble => "Marble 18 mm",
    KotaStone => "Kota stone 25 mm",
    Wooden => "Engineered wood",
    CementConcrete => "IPS / cement concrete floor",
    Terrazzo => "Terrazzo tile 600×600",
    PatternTile => "Patterned cement tile 200×200",
    TerracottaTile => "Terracotta tile 300×300",
    PaverBlock => "Interlocking paver block 60 mm",
    CobbleStone => "Granite cobble stone 100×100",
});

labeled_enum!(InteriorPaint {
    Distemper => "Oil-bound distemper",
    Emulsion => "Acrylic emulsion",
    PremiumEmulsion => "Premium / luxury emulsion",
});

labeled_enum!(ExteriorPaint {
    CementPaint => "Cement paint",
    ExteriorEmulsion => "Exterior acrylic emulsion",
    PremiumExterior => "Premium weather-proof exterior",
});

labeled_enum!(DoorFrame {
    SalWood => "Sal wood",
    TeakWood => "Teak wood",
    Wpc => "WPC",
    PressedSteel => "Pressed steel",
    Granite => "Granite frame",
});

labeled_enum!(DoorShutter {
    FlushDoor => "Flush door (BWP)",
    PanelDoor => "Panelled door",
    TeakShutter => "Teak wood shutter",
    WpcShutter => "WPC shutter",
    FireRated => "Fire-rated door",
});

labeled_enum!(WindowMaterial {
    Upvc => "uPVC",
    Aluminium => "Aluminium",
    Wood => "Wood",
    Steel => "MS steel",
});

labeled_enum!(RateSource {
    CompanyRates => "Company procurement rates",
    StateSor => "State PWD Schedule of Rates",
    CpwdDsr => "CPWD DSR with cost index",
});
