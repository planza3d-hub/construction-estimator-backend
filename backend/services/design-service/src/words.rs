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
            #[allow(dead_code)]
            pub const ALL: &[Self] = &[$(Self::$v),+];
            #[allow(dead_code)]
            pub fn word(self) -> String {
                serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
            }
        }
    };
}

words!(WallMaterial { Paint, TexturePaint, Wallpaper, StoneSheet, Grasscloth, Walnut, Oak, Teak, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Brick, Stone, Linen, Tile });
words!(FloorMaterial { MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Granite, Vitrified, Planks, Herringbone, Terrazzo, Checker, PatternTile, Terracotta, Kota, Microcement, Hexagon, MatteTile, Pavers, Cobble, GrassPavers });
words!(FurnitureMaterial { Linen, Weave, Boucle, Velvet, Leather, Walnut, Oak, Teak, Paint, MarbleWhite, MarbleBeige, MarbleBlack, Travertine, Metal, Rug });
words!(FeaturePlace { None, Tv, Sofa, Bed });
words!(FeatureStyle { Plain, Panels, Fluted, Moulding, Mural, Arch });
words!(CeilingStyle { Plain, Cove, Tray, Round, Coffer, Slats, Beams, Panel, Lines });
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

/// The parts of a kitchen that can be changed on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KitchenPart { Layout, Island, TallUnit, ShutterStyle, Handles, Metal, WallUnits, BaseColour, WallUnitColour, LoftColour, TallUnitColour, Worktop, Splash, ShelfLight, Hood, Appliances }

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

fn finish(material: String, color: &str) -> g::DesignFinish {
    g::DesignFinish { material, color: colour(color) }
}

impl Feature {
    fn into_wall(self) -> g::FeatureWall {
        g::FeatureWall { place: self.place.word(), style: self.style.word(), material: self.material.word(), color: colour(&self.color), centre: self.centre.map(|c| finish(c.material.word(), &c.color)), glow: self.glow }
    }
}

impl Furniture {
    fn into_item(self) -> g::DesignItem {
        g::DesignItem { item: self.item.word(), count: self.count.clamp(1, 4), style: self.style.word(), material: self.material.word(), color: colour(&self.color), second: self.second.as_deref().map(colour) }
    }
}

impl Storage {
    fn into_group(self) -> g::StorageDesign {
        g::StorageDesign { place: self.place.word(), side: self.side.word(), style: self.style.word(), size: self.size.word(), material: self.material.word(), color: colour(&self.color), second: self.second.as_deref().map(colour), glow: self.glow }
    }
}

impl Move {
    fn into_move(self) -> g::DesignMove {
        g::DesignMove { item: self.item, which: self.which.max(1), x: self.x, y: self.y, turn: self.turn, width: self.width, depth: self.depth, height: self.height }
    }
}

impl Kitchen {
    fn into_kitchen(self) -> g::KitchenDesign {
        let f = |s: &Shutters| finish(s.material.word(), &s.color);
        g::KitchenDesign {
            layout: self.layout.word(),
            island: self.island,
            tall: self.tall,
            front: self.front.word(),
            handle: self.handle.word(),
            metal: colour(&self.metal),
            upper: self.upper.word(),
            to_ceiling: self.to_ceiling,
            lower_finish: f(&self.lower_finish),
            upper_finish: f(&self.upper_finish),
            loft_finish: self.loft_finish.as_ref().filter(|_| self.to_ceiling).map(f),
            tall_finish: f(&self.tall_finish),
            counter: finish(self.counter.material.word(), &self.counter.color),
            splash: finish(self.splash.material.word(), &self.splash.color),
            glow: self.glow,
            hood: self.hood.word(),
            appliance: self.appliance.word(),
        }
    }
}

impl Reading {
    pub fn into_design(self) -> g::RoomDesign {
        g::RoomDesign {
            room_id: String::new(),
            summary: self.summary,
            references: Vec::new(),
            wall: finish(self.wall_material.word(), &self.wall_color),
            feature: self.feature.into_wall(),
            floor: Some(finish(self.floor.material.word(), &self.floor.color)),
            ceiling: g::DesignCeiling { style: self.ceiling_style.word(), color: colour(&self.ceiling_color), glow: self.ceiling_glow, spots: self.ceiling_spots, finish: None },
            light: g::DesignLight { tone: self.light_tone.word(), fixture: self.light_fixture.word(), level: self.light_level.word() },
            curtain: g::DesignCurtain { style: self.curtain_style.word(), color: colour(&self.curtain_color) },
            accent: colour(&self.accent_color),
            furniture: self.furniture.into_iter().take(20).map(Furniture::into_item).collect(),
            storage: self.storage.into_iter().take(6).map(Storage::into_group).collect(),
            custom: self.custom.into_iter().take(12).map(Made::into_piece).collect(),
            moves: self.moves.into_iter().take(20).map(Move::into_move).collect(),
            kitchen: self.kitchen.map(Kitchen::into_kitchen),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ceiling {
    pub style: CeilingStyle,
    pub color: String,
    /// Hidden light strips.
    pub glow: bool,
    /// Small recessed lights.
    pub spots: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Light {
    pub tone: Tone,
    pub fixture: Fixture,
    pub level: Level,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Curtain {
    pub style: CurtainStyle,
    pub color: String,
}

/// Only what changes. A list that stays empty means: as it is now. Lists for one thing, such as wall or floor, hold at most one entry.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Patch {
    /// The look after the change in one plain sentence of at most 25 words.
    pub summary: String,
    pub wall: Vec<Slab>,
    pub feature: Vec<Feature>,
    pub floor: Vec<Floor>,
    pub ceiling: Vec<Ceiling>,
    pub light: Vec<Light>,
    pub curtain: Vec<Curtain>,
    /// Colour of the loose cushions.
    pub accent_color: Vec<String>,
    /// Only new and changed pieces, each whole. All others stay by themselves.
    pub furniture: Vec<Furniture>,
    /// Only new and changed groups; a group is known by its place and side.
    pub storage: Vec<Storage>,
    /// Only new and changed pieces, whole with all parts, under their old name when they change.
    pub custom: Vec<Made>,
    /// Only new and changed ones.
    pub moves: Vec<Move>,
    /// The whole kitchen when something in it changes; `kitchen_parts` names what.
    pub kitchen: Vec<Kitchen>,
    pub kitchen_parts: Vec<KitchenPart>,
    /// What shall go: names of `custom` pieces, item ids of furniture such as sofa-2, or "storage tv left" for a storage group with its place and side.
    pub removed: Vec<String>,
}

/// The new one takes the place of the old one it stands for, or comes last.
fn put<T>(list: &mut Vec<T>, new: T, same: impl Fn(&T, &T) -> bool) {
    match list.iter_mut().find(|x| same(x, &new)) {
        Some(x) => *x = new,
        None => list.push(new),
    }
}

impl Patch {
    /// Everything that is not named stays, so nothing else can drift or get lost.
    pub fn apply(self, old: &g::RoomDesign) -> g::RoomDesign {
        let mut d = old.clone();
        let goes = |name: &str| self.removed.iter().any(|r| r.trim().eq_ignore_ascii_case(name));
        d.custom.retain(|c| !goes(&c.name));
        d.furniture.retain(|f| !goes(&f.item));
        d.moves.retain(|m| !goes(&m.item));
        d.storage.retain(|s| !goes(&format!("storage {} {}", s.place, s.side)));
        if let Some(w) = self.wall.first() {
            d.wall = finish(w.material.word(), &w.color);
        }
        if let Some(f) = self.feature.into_iter().next() {
            d.feature = f.into_wall();
        }
        if let Some(f) = self.floor.first() {
            d.floor = Some(finish(f.material.word(), &f.color));
        }
        if let Some(c) = self.ceiling.first() {
            d.ceiling = g::DesignCeiling { style: c.style.word(), color: colour(&c.color), glow: c.glow, spots: c.spots, finish: d.ceiling.finish.take() };
        }
        if let Some(l) = self.light.first() {
            d.light = g::DesignLight { tone: l.tone.word(), fixture: l.fixture.word(), level: l.level.word() };
        }
        if let Some(c) = self.curtain.first() {
            d.curtain = g::DesignCurtain { style: c.style.word(), color: colour(&c.color) };
        }
        if let Some(c) = self.accent_color.first() {
            d.accent = colour(c);
        }
        for f in self.furniture.into_iter().take(20) {
            put(&mut d.furniture, f.into_item(), |a, b| a.item == b.item);
        }
        for s in self.storage.into_iter().take(6) {
            put(&mut d.storage, s.into_group(), |a, b| a.place == b.place && a.side == b.side);
        }
        for c in self.custom.into_iter().take(12) {
            put(&mut d.custom, c.into_piece(), |a, b| a.name.eq_ignore_ascii_case(&b.name));
        }
        for m in self.moves.into_iter().take(20) {
            put(&mut d.moves, m.into_move(), |a, b| a.item == b.item && a.which == b.which);
        }
        if let Some(n) = self.kitchen.into_iter().next().map(Kitchen::into_kitchen) {
            match d.kitchen.as_mut() {
                None => d.kitchen = Some(n),
                Some(k) => {
                    for p in &self.kitchen_parts {
                        match p {
                            KitchenPart::Layout => k.layout = n.layout.clone(),
                            KitchenPart::Island => k.island = n.island,
                            KitchenPart::TallUnit => k.tall = n.tall,
                            KitchenPart::ShutterStyle => k.front = n.front.clone(),
                            KitchenPart::Handles => k.handle = n.handle.clone(),
                            KitchenPart::Metal => k.metal = n.metal.clone(),
                            KitchenPart::WallUnits => (k.upper, k.to_ceiling) = (n.upper.clone(), n.to_ceiling),
                            KitchenPart::BaseColour => k.lower_finish = n.lower_finish.clone(),
                            KitchenPart::WallUnitColour => k.upper_finish = n.upper_finish.clone(),
                            KitchenPart::LoftColour => k.loft_finish = n.loft_finish.clone(),
                            KitchenPart::TallUnitColour => k.tall_finish = n.tall_finish.clone(),
                            KitchenPart::Worktop => k.counter = n.counter.clone(),
                            KitchenPart::Splash => k.splash = n.splash.clone(),
                            KitchenPart::ShelfLight => k.glow = n.glow,
                            KitchenPart::Hood => k.hood = n.hood.clone(),
                            KitchenPart::Appliances => k.appliance = n.appliance.clone(),
                        }
                    }
                }
            }
        }
        if d != *old {
            d.summary = self.summary;
        }
        d
    }
}

/// A change the customer asked for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Revision {
    /// What you change, each as one short plain sentence to the customer, such as "Base cabinets are now sage green." Empty when nothing can be changed. At most 6.
    pub changes: Vec<String>,
    /// Wishes that the software cannot show or that contradict the room, each with the nearest thing that is possible, in one short plain sentence. At most 4.
    pub not_possible: Vec<String>,
    pub patch: Patch,
    /// Three different small changes that would suit next, each as the customer would ask for it, in at most 7 words.
    pub ideas: Vec<String>,
}

/// Second look: the reference next to the finished 3D room.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    /// What still differs, most visible first, each in one short plain sentence. At most 6; empty when it matches.
    pub differences: Vec<String>,
    /// What corrects it, so that the 3D room comes closer to the reference.
    pub patch: Patch,
    /// What of the picture or of the customer's wishes is still missing after your correction because these words cannot describe it, each in a few plain words. Empty when nothing is missing. At most 4.
    pub not_covered: Vec<String>,
}
