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
            #[allow(dead_code)]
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

words!(ShutterMaterial { Matte, Gloss, Walnut, Oak, Teak });
words!(CounterMaterial { Quartz, Granite, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Oak });
words!(SplashMaterial { Tile, Quartz, Granite, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, StoneSheet, Brick, Paint });
words!(KitchenLayout { Auto, Straight, L, Parallel, U });
words!(ShutterStyle { Flat, Shaker, Fluted });
words!(Handle { None, Bar, Knob, Edge });
words!(WallUnits { Cabinets, Glass, Shelves, Mixed, None });
words!(Hood { Chimney, Box, Hidden });
words!(Appliance { Steel, Black, White });
words!(StoragePlace { Tv, Sofa, Bed, Wall });
words!(StorageSide { Left, Right, Both, Above });
words!(StorageStyle { Open, Cubes, Mixed, Closed, Boards });
words!(StorageSize { Small, Medium, Large });
words!(StorageMaterial { Walnut, Oak, Teak, Paint, MarbleWhite, MarbleBeige, MarbleBlack, Travertine });
words!(Level { Dim, Normal, Bright });
words!(Mount { Floor, Wall, Ceiling, On });
words!(Shape { Box, Soft, Cylinder, Cone, Sphere, Ring, Frame, Slats, Grid });
words!(PartMaterial { Linen, Weave, Boucle, Velvet, Leather, Walnut, Oak, Teak, Paint, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Metal, Rug, Brick, Stone, Gloss, Glass, Mirror, Light });
pub(crate) use words as word_list;

/// The parts of a design that can be changed on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Part { Wall, Feature, Floor, Ceiling, Light, Curtain, Accent, Furniture, Storage, Custom, Moves, KitchenLayout, Island, TallUnit, ShutterStyle, Handles, Metal, WallUnits, BaseColour, WallUnitColour, LoftColour, TallUnitColour, Worktop, Splash, ShelfLight, Hood, Appliances }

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

/// Storage fixed to the wall.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Storage {
    /// What it hangs beside or above; wall = any free wall.
    pub place: StoragePlace,
    /// As seen when facing that wall.
    pub side: StorageSide,
    pub style: StorageStyle,
    pub size: StorageSize,
    pub material: StorageMaterial,
    pub color: String,
    /// Colour of the doors, or of the back of open boxes, when it differs.
    pub second: Option<String>,
    /// Hidden light strips.
    pub glow: bool,
}

/// One simple shape of a piece made to order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MadePart {
    pub shape: Shape,
    /// Middle of the part, metres to the right of the piece's middle.
    pub x: f64,
    /// Underside of the part, metres above the piece's base.
    pub y: f64,
    /// Middle of the part, metres in front of the piece's middle.
    pub z: f64,
    /// Width, height and depth in metres, before turning.
    pub w: f64,
    pub h: f64,
    pub d: f64,
    /// Degrees about the part's middle: tilt = top comes forwards, turn = around the upright, lean = top goes left.
    pub tilt: f64,
    pub turn: f64,
    pub lean: f64,
    pub material: PartMaterial,
    pub color: String,
}

/// Anything the other fields do not have.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Made {
    /// What it is, in 1 to 4 words; different for every piece.
    pub name: String,
    /// The item it belongs to, by its id such as tv-unit, or "room" for a place measured on the room sketch.
    pub near: String,
    pub x: f64,
    pub y: f64,
    pub turn: f64,
    pub mount: Mount,
    /// Height of its base above the floor in metres.
    pub elevation: f64,
    /// Size of a ready model in metres, 0 for its usual size. For a piece made of parts the parts count.
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    /// Id of a ready model, or empty when it is made of parts.
    pub model: String,
    pub material: PartMaterial,
    pub color: String,
    pub parts: Vec<MadePart>,
}

/// A piece at another place or size than the software chose.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Move {
    /// Item id as in the room sketch.
    pub item: String,
    /// Its number in the room sketch.
    pub which: u32,
    /// Where its middle shall be, on the room sketch.
    pub x: f64,
    pub y: f64,
    pub turn: f64,
    /// New size in metres; 0 keeps the present one.
    pub width: f64,
    pub depth: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Shutters {
    pub material: ShutterMaterial,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Worktop {
    pub material: CounterMaterial,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Splash {
    pub material: SplashMaterial,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kitchen {
    /// auto unless the customer asks for a shape; the pictures show another room.
    pub layout: KitchenLayout,
    pub island: bool,
    /// A full-height unit with built-in oven and microwave.
    pub tall: bool,
    pub front: ShutterStyle,
    pub handle: Handle,
    /// Colour of handles, tap and lamp metal.
    pub metal: String,
    /// What hangs on the wall above the worktop.
    pub upper: WallUnits,
    /// The wall units reach the ceiling.
    pub to_ceiling: bool,
    pub lower_finish: Shutters,
    pub upper_finish: Shutters,
    /// The loft: a separate top row above the wall units, up to the ceiling. Null when it has the wall units' finish or there is none.
    pub loft_finish: Option<Shutters>,
    pub tall_finish: Shutters,
    pub counter: Worktop,
    /// The wall between worktop and wall units.
    pub splash: Splash,
    /// Light strips under the wall units and shelves.
    pub glow: bool,
    pub hood: Hood,
    pub appliance: Appliance,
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
    /// Brightness of the lamps.
    pub light_level: Level,
    pub curtain_style: CurtainStyle,
    pub curtain_color: String,
    /// Colour of the loose cushions.
    pub accent_color: String,
    pub furniture: Vec<Furniture>,
    /// Boxes, cabinets and shelves fixed to the wall, at most 6; one entry for each side. Empty in a kitchen.
    pub storage: Vec<Storage>,
    /// Anything else that is wanted, made to order. Usually empty.
    pub custom: Vec<Made>,
    /// Pieces that shall stand elsewhere or have another size. Empty unless the customer asked.
    pub moves: Vec<Move>,
    /// Only for a kitchen, null for every other room.
    pub kitchen: Option<Kitchen>,
    /// Things in the picture that these words cannot describe, each in a few plain words. At most 5.
    pub not_covered: Vec<String>,
    /// Three different small changes that would suit this design, each as the customer would ask for it, in at most 7 words.
    pub ideas: Vec<String>,
}

/// `#rrggbb` in lower case, or a neutral colour when it is something else.
pub(crate) fn colour(s: &str) -> String {
    let h = s.trim().trim_start_matches('#').to_ascii_lowercase();
    if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) { format!("#{h}") } else { "#d8d2c8".into() }
}

impl Made {
    fn into_piece(self) -> g::CustomPiece {
        g::CustomPiece {
            name: self.name.chars().take(60).collect(),
            near: self.near,
            x: self.x,
            y: self.y,
            turn: self.turn,
            mount: self.mount.word(),
            elevation: self.elevation,
            width: self.width,
            depth: self.depth,
            height: self.height,
            model: self.model,
            material: self.material.word(),
            color: colour(&self.color),
            parts: self
                .parts
                .into_iter()
                .take(80)
                .map(|p| g::CustomPart { shape: p.shape.word(), x: p.x, y: p.y, z: p.z, w: p.w, h: p.h, d: p.d, tilt: p.tilt, turn: p.turn, lean: p.lean, material: p.material.word(), color: colour(&p.color) })
                .collect(),
        }
    }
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
            light: g::DesignLight { tone: self.light_tone.word(), fixture: self.light_fixture.word(), level: self.light_level.word() },
            curtain: g::DesignCurtain { style: self.curtain_style.word(), color: colour(&self.curtain_color) },
            accent: colour(&self.accent_color),
            furniture: self
                .furniture
                .into_iter()
                .take(20)
                .map(|f| g::DesignItem { item: f.item.word(), count: f.count.clamp(1, 4), style: f.style.word(), material: f.material.word(), color: colour(&f.color), second: f.second.as_deref().map(colour) })
                .collect(),
            storage: self
                .storage
                .into_iter()
                .take(6)
                .map(|s| g::StorageDesign { place: s.place.word(), side: s.side.word(), style: s.style.word(), size: s.size.word(), material: s.material.word(), color: colour(&s.color), second: s.second.as_deref().map(colour), glow: s.glow })
                .collect(),
            custom: self.custom.into_iter().take(12).map(Made::into_piece).collect(),
            moves: self
                .moves
                .into_iter()
                .take(20)
                .map(|m| g::DesignMove { item: m.item, which: m.which.max(1), x: m.x, y: m.y, turn: m.turn, width: m.width, depth: m.depth, height: m.height })
                .collect(),
            kitchen: self.kitchen.map(|k| {
                let f = |m: String, c: &str| g::DesignFinish { material: m, color: colour(c) };
                g::KitchenDesign {
                    layout: k.layout.word(),
                    island: k.island,
                    tall: k.tall,
                    front: k.front.word(),
                    handle: k.handle.word(),
                    metal: colour(&k.metal),
                    upper: k.upper.word(),
                    to_ceiling: k.to_ceiling,
                    lower_finish: f(k.lower_finish.material.word(), &k.lower_finish.color),
                    upper_finish: f(k.upper_finish.material.word(), &k.upper_finish.color),
                    loft_finish: k.loft_finish.as_ref().filter(|_| k.to_ceiling).map(|l| f(l.material.word(), &l.color)),
                    tall_finish: f(k.tall_finish.material.word(), &k.tall_finish.color),
                    counter: f(k.counter.material.word(), &k.counter.color),
                    splash: f(k.splash.material.word(), &k.splash.color),
                    glow: k.glow,
                    hood: k.hood.word(),
                    appliance: k.appliance.word(),
                }
            }),
        }
    }
}

/// A change the customer asked for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Revision {
    /// What you change, each as one short plain sentence to the customer, such as "Base cabinets are now sage green." Empty when nothing can be changed. At most 6.
    pub changes: Vec<String>,
    /// Wishes that the software cannot show or that contradict the room, each with the nearest thing that is possible, in one short plain sentence. At most 4.
    pub not_possible: Vec<String>,
    /// Every part you changed and no other. Parts not named here stay as they are, whatever `design` says.
    pub changed: Vec<Part>,
    /// Names of `custom` pieces that shall go.
    pub removed: Vec<String>,
    /// The whole design after the change; `custom` holds only new and changed pieces.
    pub design: Reading,
}

/// Takes over only the parts that were changed, so nothing else can drift.
pub fn merge(old: &g::RoomDesign, new: g::RoomDesign, changed: &[Part], removed: &[String]) -> g::RoomDesign {
    let mut d = old.clone();
    d.custom.retain(|c| !removed.iter().any(|r| r.eq_ignore_ascii_case(&c.name)));
    if changed.is_empty() {
        return d;
    }
    d.summary = new.summary;
    let nk = new.kitchen;
    for p in changed {
        match p {
            Part::Wall => d.wall = new.wall.clone(),
            Part::Feature => d.feature = new.feature.clone(),
            Part::Floor => d.floor = new.floor.clone(),
            Part::Ceiling => d.ceiling = new.ceiling.clone(),
            Part::Light => d.light = new.light.clone(),
            Part::Curtain => d.curtain = new.curtain.clone(),
            Part::Accent => d.accent = new.accent.clone(),
            // pieces are known by their name; the others stay as they are
            Part::Custom => {
                for c in &new.custom {
                    match d.custom.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&c.name)) {
                        Some(x) => *x = c.clone(),
                        None => d.custom.push(c.clone()),
                    }
                }
            }
            Part::Moves => d.moves = new.moves.clone(),
            Part::Storage => d.storage = new.storage.clone(),
            Part::Furniture => d.furniture = new.furniture.clone(),
            _ => {
                let (Some(k), Some(n)) = (d.kitchen.as_mut(), nk.as_ref()) else { continue };
                match p {
                    Part::KitchenLayout => k.layout = n.layout.clone(),
                    Part::Island => k.island = n.island,
                    Part::TallUnit => k.tall = n.tall,
                    Part::ShutterStyle => k.front = n.front.clone(),
                    Part::Handles => k.handle = n.handle.clone(),
                    Part::Metal => k.metal = n.metal.clone(),
                    Part::WallUnits => (k.upper, k.to_ceiling) = (n.upper.clone(), n.to_ceiling),
                    Part::BaseColour => k.lower_finish = n.lower_finish.clone(),
                    Part::WallUnitColour => k.upper_finish = n.upper_finish.clone(),
                    Part::LoftColour => k.loft_finish = n.loft_finish.clone(),
                    Part::TallUnitColour => k.tall_finish = n.tall_finish.clone(),
                    Part::Worktop => k.counter = n.counter.clone(),
                    Part::Splash => k.splash = n.splash.clone(),
                    Part::ShelfLight => k.glow = n.glow,
                    Part::Hood => k.hood = n.hood.clone(),
                    Part::Appliances => k.appliance = n.appliance.clone(),
                    _ => {}
                }
            }
        }
    }
    d
}

/// Second look: the reference next to the finished 3D room.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    /// What still differs, most visible first, each in one short plain sentence. At most 6.
    pub differences: Vec<String>,
    /// The whole description again, corrected so that the 3D room comes closer to the reference.
    pub corrected: Reading,
}
