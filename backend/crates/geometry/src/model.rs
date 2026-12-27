use serde::{Deserialize, Serialize};

use crate::primitives::{self, Point};

/// One drawing of one storey type. `levels` tells how many storeys share it
/// (e.g. a "Typical floor" plan used for floors 1–11 has `levels = 11`).
/// Plans are ordered bottom → top; the first plan is the ground floor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FloorPlan {
    pub id: String,
    pub name: String,
    #[serde(default = "one")]
    pub levels: u32,
    #[serde(default)]
    pub walls: Vec<Wall>,
    #[serde(default)]
    pub openings: Vec<Opening>,
    #[serde(default)]
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub columns: Vec<Column>,
    /// Number of staircases rising from this floor.
    #[serde(default)]
    pub staircases: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PlanSource>,
    /// Raster/PDF image shown under the editor for manual tracing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underlay: Option<Underlay>,
    /// Things placed from the design library: furniture, sanitary fittings,
    /// gates, cars, trees, tanks… Drawn in 2D/3D and
    /// priced by the takeoff (`takeoff/data/library_items.csv`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<PlacedObject>,
    /// Drafting notes: dimension lines and free text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    /// Interior design per room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub designs: Vec<crate::RoomDesign>,
    /// Front elevation; only on the lowest plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<crate::FrontDesign>,
    /// Where north lies: degrees clockwise from "up" on the drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub north: Option<f64>,
}

/// One library item placed on a plan. `item` is the catalogue id
/// (e.g. "car-sedan"); `width` runs along the item's local X before rotation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedObject {
    pub id: String,
    pub item: String,
    pub x: f64,
    pub y: f64,
    /// Degrees, anticlockwise.
    #[serde(default)]
    pub rotation: f64,
    pub width: f64,
    pub depth: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Height of the object's base above the floor (wall-hung items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// CSS colour overriding the catalogue's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Finish and shape variant given by a room design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Second colour of a designed item (shutters, bedding, headboard).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    #[serde(default)]
    pub mirrored: bool,
    /// Shapes of a piece made to order for a room design.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<crate::design::CustomPart>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Dimension,
    Text,
}

/// A dimension line from `a` to `b`, or a text note at `a`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub kind: AnnotationKind,
    pub a: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Text height in metres (paper-independent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// Dimension offset from the measured line, metres (signed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallKind {
    /// Outer envelope wall (external plaster + paint on one face).
    External,
    /// Main internal wall, usually carried by a beam.
    Internal,
    /// Light partition (half-brick / 100 mm block), may sit directly under the slab.
    Partition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub id: String,
    /// Centre-line start, metres.
    pub start: Point,
    /// Centre-line end, metres.
    pub end: Point,
    /// Finished masonry thickness without plaster, metres (e.g. 0.23, 0.2, 0.115).
    pub thickness: f64,
    pub kind: WallKind,
    /// Optional per-wall height override (metres); otherwise derived from storey height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
}

impl Wall {
    pub fn length(&self) -> f64 {
        self.start.dist(self.end)
    }
    pub fn dir(&self) -> Point {
        self.end.sub(self.start).unit()
    }
    /// Point at `s` metres along the centre-line from `start`.
    pub fn at(&self, s: f64) -> Point {
        self.start.add(self.dir().scale(s))
    }
    pub fn is_horizontal(&self) -> bool {
        let d = self.end.sub(self.start);
        d.x.abs() >= d.y.abs()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    Window,
    /// Small toilet/kitchen ventilator.
    Ventilator,
    /// Sliding / French door to balcony.
    SlidingDoor,
    /// Opening without shutter (arch / passage). Deducted, but no joinery.
    Opening,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub id: String,
    pub wall_id: String,
    pub kind: OpeningKind,
    /// Schedule tag from the drawing, e.g. "D1", "W2", "V".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Distance from the wall's start point to the opening's centre, metres.
    pub position: f64,
    pub width: f64,
    /// Height; if absent the door/window schedule or defaults from intake apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Sill height above floor; if absent, defaults from intake apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sill: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    Living,
    Dining,
    Bedroom,
    Kitchen,
    Toilet,
    Bathroom,
    Utility,
    Balcony,
    Verandah,
    Passage,
    Lobby,
    Staircase,
    Lift,
    Pooja,
    Store,
    Study,
    Office,
    Cabin,
    Conference,
    Shop,
    Hall,
    Parking,
    Terrace,
    Duct,
    Other,
}

impl RoomKind {
    pub const ALL: [RoomKind; 25] = [
        RoomKind::Living,
        RoomKind::Dining,
        RoomKind::Bedroom,
        RoomKind::Kitchen,
        RoomKind::Toilet,
        RoomKind::Bathroom,
        RoomKind::Utility,
        RoomKind::Balcony,
        RoomKind::Verandah,
        RoomKind::Passage,
        RoomKind::Lobby,
        RoomKind::Staircase,
        RoomKind::Lift,
        RoomKind::Pooja,
        RoomKind::Store,
        RoomKind::Study,
        RoomKind::Office,
        RoomKind::Cabin,
        RoomKind::Conference,
        RoomKind::Shop,
        RoomKind::Hall,
        RoomKind::Parking,
        RoomKind::Terrace,
        RoomKind::Duct,
        RoomKind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RoomKind::Living => "Living / Drawing",
            RoomKind::Dining => "Dining",
            RoomKind::Bedroom => "Bedroom",
            RoomKind::Kitchen => "Kitchen",
            RoomKind::Toilet => "Toilet / WC",
            RoomKind::Bathroom => "Bathroom",
            RoomKind::Utility => "Utility / Wash",
            RoomKind::Balcony => "Balcony",
            RoomKind::Verandah => "Verandah / Sit-out",
            RoomKind::Passage => "Passage / Corridor",
            RoomKind::Lobby => "Lobby / Foyer",
            RoomKind::Staircase => "Staircase",
            RoomKind::Lift => "Lift shaft",
            RoomKind::Pooja => "Pooja",
            RoomKind::Store => "Store",
            RoomKind::Study => "Study",
            RoomKind::Office => "Office / Workstation",
            RoomKind::Cabin => "Cabin",
            RoomKind::Conference => "Conference",
            RoomKind::Shop => "Shop / Retail",
            RoomKind::Hall => "Hall",
            RoomKind::Parking => "Parking",
            RoomKind::Terrace => "Open terrace",
            RoomKind::Duct => "Duct / Shaft",
            RoomKind::Other => "Other",
        }
    }

    /// Wet areas get waterproofing, dado tiles and anti-skid flooring.
    pub fn is_wet(self) -> bool {
        matches!(self, RoomKind::Toilet | RoomKind::Bathroom | RoomKind::Utility)
    }

    /// Open to sky / external – no ceiling plaster or internal paint.
    pub fn is_open(self) -> bool {
        matches!(self, RoomKind::Terrace | RoomKind::Duct | RoomKind::Lift)
    }

    /// Guess a room kind from a drawing label ("M.BED", "TOI", "KIT" …).
    pub fn from_label(label: &str) -> RoomKind {
        let l = label.to_ascii_uppercase();
        let has = |k: &str| l.contains(k);
        let word = |k: &str| l.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == k);
        if has("BALC") || has("DECK") {
            // before the room it belongs to: "MASTER BED BALCONY"
            RoomKind::Balcony
        } else if has("TOI") || has("W.C") || word("WC") || has("LAV") || has("WASHROOM") || has("WASH ROOM") || has("POWDER") || has("RESTROOM") {
            RoomKind::Toilet
        } else if has("PARKING") || has("GARAGE") || has("CAR PORCH") || has("STILT") {
            RoomKind::Parking
        } else if has("BATH") {
            RoomKind::Bathroom
        } else if has("KIT") {
            RoomKind::Kitchen
        } else if has("BED") || has("BR") && l.len() <= 4 || has("MASTER") || has("GUEST") || has("KIDS") || {
            // Indian residential plans: "ROOM 1", "ROOM-2", "ROOM" alone is a bedroom
            let t = l.trim();
            t == "ROOM" || t.strip_prefix("ROOM").is_some_and(|r| { let r = r.trim_start_matches([' ', '-', '_']); !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()) })
        } {
            RoomKind::Bedroom
        } else if has("LIV") || has("DRAW") || has("FAMILY") || has("SITTING") {
            RoomKind::Living
        } else if has("DIN") {
            RoomKind::Dining
        } else if has("UTIL") || has("WASH") {
            RoomKind::Utility
        } else if has("VERAN") || has("SITOUT") || has("SIT OUT") || has("SIT-OUT") || word("SIT") || has("PORCH") {
            RoomKind::Verandah
        } else if has("PASS") || has("CORR") {
            RoomKind::Passage
        } else if has("LOBBY") || has("FOYER") || has("ENTR") {
            RoomKind::Lobby
        } else if has("STAIR") {
            RoomKind::Staircase
        } else if has("LIFT") || has("ELEV") {
            RoomKind::Lift
        } else if has("POOJA") || has("PUJA") || has("PRAYER") {
            RoomKind::Pooja
        } else if has("STORE") {
            RoomKind::Store
        } else if has("STUDY") {
            RoomKind::Study
        } else if has("CABIN") {
            RoomKind::Cabin
        } else if has("CONF") || has("MEETING") {
            RoomKind::Conference
        } else if has("OFFICE") || has("WORK") {
            RoomKind::Office
        } else if has("SHOP") || has("RETAIL") || has("SHOW") {
            RoomKind::Shop
        } else if has("PARK") {
            RoomKind::Parking
        } else if has("TERR") {
            RoomKind::Terrace
        } else if has("DUCT") || has("SHAFT") || has("O.T.S") || word("OTS") {
            RoomKind::Duct
        } else if has("HALL") {
            RoomKind::Hall
        } else {
            RoomKind::Other
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    /// Polygon along the inner (finished) faces of the surrounding walls.
    pub polygon: Vec<Point>,
}

impl Room {
    pub fn area(&self) -> f64 {
        primitives::area(&self.polygon)
    }
    pub fn perimeter(&self) -> f64 {
        primitives::perimeter(&self.polygon)
    }
}

/// RCC column in plan. `width` runs along X, `depth` along Y.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub id: String,
    pub center: Point,
    pub width: f64,
    pub depth: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanSource {
    pub kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    /// Unit detected in the source file (mm, m, ft …) before conversion to metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_unit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Dxf,
    Dwg,
    Pdf,
    Image,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Underlay {
    pub file_id: String,
    /// Metres per image pixel, set by two-point calibration in the editor.
    pub metres_per_pixel: f64,
    /// Plan coordinate (metres) of the image's top-left corner.
    pub origin: Point,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
}

fn default_opacity() -> f64 {
    0.5
}

impl FloorPlan {
    pub fn wall(&self, id: &str) -> Option<&Wall> {
        self.walls.iter().find(|w| w.id == id)
    }

    /// Bounding box (min, max) of all wall centre-lines.
    pub fn bounds(&self) -> Option<(Point, Point)> {
        let mut it = self.walls.iter().flat_map(|w| [w.start, w.end]);
        let first = it.next()?;
        let (mut lo, mut hi) = (first, first);
        for p in it {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        Some((lo, hi))
    }
}
