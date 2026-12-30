//! Interior design of a room: finishes, ceiling, light, curtains and the list
//! of furniture it asks for. The furniture itself is placed on the plan.
//! Names of materials and items are data shared with the web app
//! (`frontend/src/lib/design/room-design.ts`).

use serde::{Deserialize, Serialize};

/// A library material in a chosen colour (`#rrggbb`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignFinish {
    pub material: String,
    pub color: String,
}

/// The wall behind the television, sofa or bed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FeatureWall {
    /// none, tv, sofa, bed
    pub place: String,
    /// plain, panels, fluted, moulding, mural, arch
    pub style: String,
    pub material: String,
    pub color: String,
    /// Slab in the middle, between the panelling.
    #[serde(default)]
    pub centre: Option<DesignFinish>,
    /// Hidden light strips beside the slab.
    #[serde(default)]
    pub glow: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignCeiling {
    /// plain, cove, tray, round, coffer (grid of beams), slats (wood between a
    /// lower border), beams (wood below the slab), panel (one floating board),
    /// lines (light lines in a flat board)
    pub style: String,
    pub color: String,
    #[serde(default)]
    pub glow: bool,
    #[serde(default)]
    pub spots: bool,
    /// Wood of the slats or beams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<DesignFinish>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignLight {
    /// warm, neutral, cool
    pub tone: String,
    /// none, pendant, chandelier, globes
    pub fixture: String,
    /// dim, normal, bright; empty = normal
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignCurtain {
    /// none, sheer, drapes, layered, blinds, slats
    pub style: String,
    pub color: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignItem {
    pub item: String,
    #[serde(default = "one")]
    pub count: u32,
    #[serde(default)]
    pub style: String,
    pub material: String,
    pub color: String,
    /// Colour of the shutters, bedding or headboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
}

fn one() -> u32 {
    1
}

/// One simple shape of a piece made to order, in metres and degrees.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPart {
    pub shape: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
    pub h: f64,
    pub d: f64,
    pub tilt: f64,
    pub turn: f64,
    pub lean: f64,
    pub material: String,
    pub color: String,
}

/// Anything the furniture list does not have: a ready model or a piece built
/// from simple shapes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPiece {
    pub name: String,
    /// Item it belongs to, or room.
    pub near: String,
    pub x: f64,
    pub y: f64,
    pub turn: f64,
    /// floor, wall, ceiling, on
    pub mount: String,
    pub elevation: f64,
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    pub model: String,
    pub material: String,
    pub color: String,
    pub parts: Vec<CustomPart>,
}

/// A piece at another place or size than the software chose; 0 keeps a size.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignMove {
    pub item: String,
    pub which: u32,
    pub x: f64,
    pub y: f64,
    pub turn: f64,
    pub width: f64,
    pub depth: f64,
    pub height: f64,
}

/// Storage fixed to the wall beside or above a piece of furniture. The boxes
/// themselves stand on the plan (`wall-storage`); this says what was wanted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageDesign {
    /// tv, sofa, bed, wall
    pub place: String,
    /// left, right, both, above
    pub side: String,
    /// open, cubes, mixed, closed, boards
    pub style: String,
    /// small, medium, large
    pub size: String,
    pub material: String,
    pub color: String,
    /// Doors, or the back of open boxes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    #[serde(default)]
    pub glow: bool,
}

/// A fitted kitchen. Its units stand on the plan like other furniture; this
/// says how they look.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KitchenDesign {
    /// auto, straight, l, parallel, u
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub island: bool,
    /// Full-height unit with oven and microwave.
    #[serde(default)]
    pub tall: bool,
    /// flat, shaker, fluted
    #[serde(default)]
    pub front: String,
    /// none, bar, knob, edge
    #[serde(default)]
    pub handle: String,
    /// Colour of handles, tap and lamp metal.
    #[serde(default)]
    pub metal: String,
    /// cabinets, glass, shelves, mixed, none
    #[serde(default)]
    pub upper: String,
    #[serde(default)]
    pub to_ceiling: bool,
    pub lower_finish: DesignFinish,
    pub upper_finish: DesignFinish,
    /// The top row up to the ceiling, when it differs from the wall cabinets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loft_finish: Option<DesignFinish>,
    pub tall_finish: DesignFinish,
    pub counter: DesignFinish,
    /// The wall between worktop and wall cabinets.
    pub splash: DesignFinish,
    /// Light strips under the wall cabinets and shelves.
    #[serde(default)]
    pub glow: bool,
    /// chimney, box, hidden
    #[serde(default)]
    pub hood: String,
    /// steel, black, white
    #[serde(default)]
    pub appliance: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoomDesign {
    pub room_id: String,
    #[serde(default)]
    pub summary: String,
    /// Ids of the uploaded reference pictures.
    #[serde(default)]
    pub references: Vec<String>,
    pub wall: DesignFinish,
    pub feature: FeatureWall,
    /// None keeps the floor chosen in the requirements.
    #[serde(default)]
    pub floor: Option<DesignFinish>,
    pub ceiling: DesignCeiling,
    pub light: DesignLight,
    pub curtain: DesignCurtain,
    /// Colour of loose cushions.
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub furniture: Vec<DesignItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage: Vec<StorageDesign>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomPiece>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<DesignMove>,
    /// Cabinets, worktop and appliances; only for kitchens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kitchen: Option<KitchenDesign>,
}
