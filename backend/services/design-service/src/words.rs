//! The words Claude may use to describe a room, as the web app knows them
//! (`frontend/src/lib/design/room-design.ts`; a test compares the two). They
//! become the JSON schema of the reply, so nothing else can come back.

use geometry as g;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $($(#[$d:meta])* $v:ident),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$d])* $v),+ }
        impl $name {
            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$v),+];
            pub fn word(self) -> String {
                serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
            }
        }
    };
}

words!(WallMaterial { Paint, TexturePaint, Wallpaper, StoneSheet, Grasscloth, Walnut, Oak, Teak, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Brick, Stone, Linen, Tile });
words!(FloorMaterial { MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Granite, Vitrified, Planks, Herringbone });
words!(FurnitureMaterial { Linen, Weave, Boucle, Velvet, Leather, Walnut, Oak, Teak, Paint, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Metal, Rug });
words!(FeaturePlace { None, Tv, Sofa, Bed });
words!(FeatureStyle { Plain, Panels, Fluted, Moulding, Mural, Arch });
words!(CeilingStyle { Plain, Cove, Tray, Round });
words!(Tone { Warm, Neutral, Cool });
words!(Fixture { None, Pendant, Chandelier, Globes });
words!(CurtainStyle { None, Sheer, Drapes, Layered, Blinds, Slats });
words!(ItemStyle { Modern, Soft, Classic, Rectangle, Round, Floating, Standing, Open, Plain, Border, Shade, Leafy, Abstract, Wall, Gloss, Flush, Curve, Sliding, Niche, Desk, Lit, Cane, Panelled, Upholstered, Wave, Line, Drum, Arc, Leaf, Louvre, Cushioned, Blades, Capsule, Palm, Worn });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Item {
    #[serde(rename = "sofa-3")]
    Sofa3,
    #[serde(rename = "sofa-2")]
    Sofa2,
    #[serde(rename = "sofa-l")]
    SofaL,
    #[serde(rename = "armchair")]
    Armchair,
    #[serde(rename = "coffee-table")]
    CoffeeTable,
    #[serde(rename = "side-table")]
    SideTable,
    #[serde(rename = "tv-unit")]
    TvUnit,
    #[serde(rename = "bookshelf")]
    Bookshelf,
    #[serde(rename = "rug")]
    Rug,
    #[serde(rename = "floor-lamp")]
    FloorLamp,
    #[serde(rename = "potted-plant")]
    PottedPlant,
    #[serde(rename = "wall-art")]
    WallArt,
    #[serde(rename = "bed-king")]
    BedKing,
    #[serde(rename = "bed-queen")]
    BedQueen,
    #[serde(rename = "bed-single")]
    BedSingle,
    #[serde(rename = "wardrobe")]
    Wardrobe,
    #[serde(rename = "dresser")]
    Dresser,
    #[serde(rename = "nightstand")]
    Nightstand,
    #[serde(rename = "wall-light")]
    WallLight,
    #[serde(rename = "pouf")]
    Pouf,
    #[serde(rename = "shoe-rack")]
    ShoeRack,
    #[serde(rename = "storage-bench")]
    StorageBench,
    #[serde(rename = "ceiling-fan")]
    CeilingFan,
}

impl Item {
    #[cfg(test)]
    pub const ALL: &[Item] = &[Item::Sofa3, Item::Sofa2, Item::SofaL, Item::Armchair, Item::CoffeeTable, Item::SideTable, Item::TvUnit, Item::Bookshelf, Item::Rug, Item::FloorLamp, Item::PottedPlant, Item::WallArt, Item::BedKing, Item::BedQueen, Item::BedSingle, Item::Wardrobe, Item::Dresser, Item::Nightstand, Item::WallLight, Item::Pouf, Item::ShoeRack, Item::StorageBench, Item::CeilingFan];
    pub fn word(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Slab {
    pub material: WallMaterial,
    /// `#rrggbb`
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Feature {
    pub place: FeaturePlace,
    pub style: FeatureStyle,
    pub material: WallMaterial,
    pub color: String,
    /// A slab of another material in the middle of the wall, between the panelling.
    pub centre: Option<Slab>,
    /// Light strips hidden beside the slab.
    pub glow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Floor {
    pub material: FloorMaterial,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Furniture {
    pub item: Item,
    pub count: u32,
    pub style: ItemStyle,
    pub material: FurnitureMaterial,
    pub color: String,
    /// Colour of the shutters, bedding or headboard, for the pieces that have one.
    pub second: Option<String>,
}

/// The design as Claude describes it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reading {
    /// False when the pictures do not show the inside of a room.
    pub is_interior: bool,
    /// The look in one plain sentence of at most 25 words.
    pub summary: String,
    pub wall_material: WallMaterial,
    pub wall_color: String,
    pub feature: Feature,
    pub floor: Floor,
    pub ceiling_style: CeilingStyle,
    pub ceiling_color: String,
    /// Hidden light strips in the ceiling.
    pub ceiling_glow: bool,
    /// Small recessed ceiling lights.
    pub ceiling_spots: bool,
    pub light_tone: Tone,
    pub light_fixture: Fixture,
    pub curtain_style: CurtainStyle,
    pub curtain_color: String,
    /// Colour of the loose cushions.
    pub accent_color: String,
    pub furniture: Vec<Furniture>,
    /// Things in the picture that these words cannot describe, each in a few plain words. At most 5.
    pub not_covered: Vec<String>,
}

/// `#rrggbb` in lower case, or a neutral colour when it is something else.
fn colour(s: &str) -> String {
    let h = s.trim().trim_start_matches('#').to_ascii_lowercase();
    if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) { format!("#{h}") } else { "#d8d2c8".into() }
}

impl Reading {
    pub fn into_design(self) -> g::RoomDesign {
        g::RoomDesign {
            room_id: String::new(),
            summary: self.summary,
            references: Vec::new(),
            wall: g::DesignFinish { material: self.wall_material.word(), color: colour(&self.wall_color) },
            feature: g::FeatureWall {
                place: self.feature.place.word(),
                style: self.feature.style.word(),
                material: self.feature.material.word(),
                color: colour(&self.feature.color),
                centre: self.feature.centre.map(|c| g::DesignFinish { material: c.material.word(), color: colour(&c.color) }),
                glow: self.feature.glow,
            },
            floor: Some(g::DesignFinish { material: self.floor.material.word(), color: colour(&self.floor.color) }),
            ceiling: g::DesignCeiling { style: self.ceiling_style.word(), color: colour(&self.ceiling_color), glow: self.ceiling_glow, spots: self.ceiling_spots },
            light: g::DesignLight { tone: self.light_tone.word(), fixture: self.light_fixture.word() },
            curtain: g::DesignCurtain { style: self.curtain_style.word(), color: colour(&self.curtain_color) },
            accent: colour(&self.accent_color),
            furniture: self
                .furniture
                .into_iter()
                .take(20)
                .map(|f| g::DesignItem { item: f.item.word(), count: f.count.clamp(1, 4), style: f.style.word(), material: f.material.word(), color: colour(&f.color), second: f.second.as_deref().map(colour) })
                .collect(),
        }
    }
}

/// Second look: the reference next to the finished 3D room.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    /// What still differs, most visible first, each in one short plain sentence. At most 6.
    pub differences: Vec<String>,
    /// The whole description again, corrected so that the 3D room comes closer to the reference.
    pub corrected: Reading,
}
