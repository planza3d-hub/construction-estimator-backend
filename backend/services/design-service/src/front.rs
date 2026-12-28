//! The front elevation: Claude reads a picture of a house front, or the
//! customer's words, into architectural parts placed on the customer's own
//! house. The web app fits them to its walls and openings and measures them.
//! The words are those of `frontend/src/lib/design/front-words.ts`; a test
//! compares the two.

use anthropic::Client;
use anthropic::types::beta::messages::BetaEffortLevel;
use axum::Json;
use axum::extract::{Multipart, State};
use geometry as g;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use service_kit::{ApiError, ApiResult, AuthUser, Do};

use crate::claude::{Answer, Picture, ask_as, measured, text};
use crate::words::{colour, word_list};
use crate::{App, Form, client};

word_list!(Material { Paint, TexturePaint, Concrete, Stone, Granite, Travertine, MarbleWhite, Brick, Teak, Walnut, Oak, Metal, Glass, RoofTile, Leaf });
word_list!(Kind { Cladding, Grooves, Frame, Fins, Louvres, Screen, Band, Cornice, Canopy, Balcony, Pergola, Roof, Pediment, Arch, Column, Dome, Planter, Lamp, Strip, Plate, Block });
word_list!(Style { Plain, Planks, Boards, Fluted, Panels, Blocks, Horizontal, Vertical, Grid, Full, OpenBottom, OpenTop, LLeft, LRight, CLeft, CRight, Straight, Turned, Round, Diamond, Star, Circles, Leaf, Brick, Stepped, Brackets, Slab, Glass, Wedge, Bars, Lines, Jaali, Solid, Beams, Lean, Gable, Hip, Triangle, Curve, Flat, Pointed, Lobed, Square, Classic, Tapered, Dome, Chhatri, Box, UpDown, Lantern, Globe, Spot, Line, Cylinder, SlopeLeft, SlopeRight });
word_list!(Bars { None, Grid, Vertical, Horizontal });
word_list!(Surround { None, Flat, Box, Arch });
word_list!(Shade { None, Slab, Tiled });
word_list!(DoorStyle { Flush, Panel, Slats, Glass });
word_list!(Railing { Solid, Glass, Bars, Lines, Jaali });
word_list!(Parapet { Solid, Glass, Bars, Lines, Jaali, None });
word_list!(Gate { Bars, Slats, Solid, Jaali });
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Finish {
    pub material: Material,
    /// `#rrggbb`
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Leaf<S> {
    pub style: S,
    pub material: Material,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Rail<S> {
    pub style: S,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Windows {
    /// Colour of the window frames.
    pub frame: String,
    pub bars: Bars,
    pub surround: Surround,
    pub surround_color: String,
    pub shade: Shade,
}

/// One part of the front, placed in metres on the customer's own house.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Element {
    /// A short name the customer understands, different for every element.
    pub name: String,
    pub kind: Kind,
    pub style: Style,
    pub x0: f64,
    pub x1: f64,
    pub z0: f64,
    pub z1: f64,
    /// How far it stands out from the wall, metres.
    pub out: f64,
    /// Thickness of a frame, width of a fin, louvre or column; 0 = usual.
    pub size: f64,
    /// Spacing of fins, louvres, brackets, grooves or the pattern; 0 = usual.
    pub pitch: f64,
    /// Number of lamps or columns, spread from x0 to x1; else 1.
    pub count: u32,
    pub material: Material,
    pub color: String,
    /// Second colour where the kind has one, else empty.
    pub second: String,
    /// Hidden light in a frame or lamps under a canopy.
    pub glow: bool,
    /// Letters on a name plate, only when the customer gave them; else empty.
    pub text: String,
}

/// A window or door of the front in another size.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Opening {
    /// The id from the list of the house.
    pub id: String,
    pub width: f64,
    pub height: f64,
    /// Height of its lower edge above the floor of its storey.
    pub sill: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reading {
    /// Whether the pictures show the outside of a building (true when there are no pictures).
    pub is_exterior: bool,
    /// What makes the front in the picture, before you place anything: its composition from left to right and from bottom to top, the proportion of each part, materials with their colours, what stands out and what lies back. For your own planning, in at most 120 words.
    pub seen: String,
    /// The finished front in one or two plain sentences for the customer.
    pub summary: String,
    /// All outside walls.
    pub wall: Finish,
    /// Only when the whole ground floor has another finish.
    pub ground: Option<Finish>,
    pub plinth: Finish,
    /// Colour of copings and floor bands.
    pub trim: String,
    pub windows: Windows,
    pub door: Leaf<DoorStyle>,
    pub railing: Rail<Railing>,
    pub parapet: Rail<Parapet>,
    pub gate: Leaf<Gate>,
    pub compound: Finish,
    /// From the wall outwards; a later cladding covers an earlier one. At most 30.
    pub elements: Vec<Element>,
    /// Windows to make larger or smaller; usually empty.
    pub openings: Vec<Opening>,
    /// What cannot be shown with these parts, each in a few plain words. At most 4.
    pub not_covered: Vec<String>,
    /// Three small changes that would suit, each as the customer would ask for it, in at most 7 words.
    pub ideas: Vec<String>,
}

/// Only what changes. A list that stays empty means: as it is now. Lists for one thing, such as wall or door, hold at most one entry.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Patch {
    /// The front after the change in one or two plain sentences for the customer.
    pub summary: String,
    pub wall: Vec<Finish>,
    pub ground: Vec<Finish>,
    /// The ground floor gets the finish of the other walls again.
    pub ground_like_wall: bool,
    pub plinth: Vec<Finish>,
    pub trim: Vec<String>,
    pub windows: Vec<Windows>,
    pub door: Vec<Leaf<DoorStyle>>,
    pub railing: Vec<Rail<Railing>>,
    pub parapet: Vec<Rail<Parapet>>,
    pub gate: Vec<Leaf<Gate>>,
    pub compound: Vec<Finish>,
    /// Only new and changed ones, each whole, under their old name when they change. All others stay by themselves.
    pub elements: Vec<Element>,
    /// Names of elements that shall go.
    pub removed: Vec<String>,
    /// Only windows that get another size now.
    pub openings: Vec<Opening>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Revision {
    /// What you change, each as one short plain sentence to the customer. Empty when nothing can be changed. At most 6.
    pub changes: Vec<String>,
    /// Wishes that cannot be shown, each with the nearest thing that is possible, in one short plain sentence. At most 4.
    pub not_possible: Vec<String>,
    pub patch: Patch,
    /// Three small changes that would suit next, each as the customer would ask for it, in at most 7 words.
    pub ideas: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    /// What still differs or looks wrong, most visible first, each in one short plain sentence. Empty when it is right. At most 6.
    pub differences: Vec<String>,
    /// What corrects it.
    pub patch: Patch,
    /// What of the picture or of the customer's wishes is still missing after your correction because these words cannot describe it, each in a few plain words. Empty when nothing is missing. At most 4.
    pub not_covered: Vec<String>,
}

const SYSTEM: &str = "\
You are an architect who designs front elevations of houses in India. From pictures of a house front, or from words, \
you design the same look for the front of the customer's own house. Software then builds your description in 3D at true \
size, so every number counts.

The customer's house is given as a measured list and as a picture taken straight from the street. Its rooms, floors, \
width and balconies stay. x is metres from the left end of the front as seen from the street, z is metres above the \
ground. Place everything in these measures. Never copy sizes from the reference: carry over its composition - what is \
heavy and light, which bay is the tower, where a frame runs, which area has wood, which openings share one frame - and \
lay it on the bays, floors and openings of this house. If the main feature of the reference is on the left but this \
house has its suitable bay on the right, mirror it. A narrower house gets fewer parts, not thinner ones. When the \
reference has more or fewer floors, keep the character of its ground floor, of its upper floor and of its roof line.

Base finishes:
- wall: all outside walls. Use the colour that covers most of the reference's wall. ground: only when the whole ground \
floor differs. plinth: the base below the floor level. compound and gate: the wall and gate at the street; when the \
reference does not show them, choose ones that match.
- Colours are the material's own colour in neutral daylight, not the shaded or sunset colour of the photo. White walls \
are about #f4f2ec, warm wood #9a6238 to #b07a48, dark stone #5a5753, sandstone #d8b482.
- windows.surround: flat = plain trim, box = a frame standing 0.3 m out, arch = arch and sill. shade: slab = the usual \
concrete sunshade; modern fronts often have none. railing: on the balconies this house has. parapet: solid unless the \
reference shows an open one; none under a sloped roof.

Elements (kind: styles, and how the numbers are used). x0-x1 and z0-z1 are the rectangle they fill:
- cladding: plain, planks (level wood boards), boards (upright wood boards), fluted (fine upright ribs), panels (large \
sheets with joints), blocks (cut stone in courses). Covers the wall surfaces inside the rectangle, also those lying \
further back, and leaves out windows and doors by itself. out 0.03; 0.1 to 0.4 makes that part of the wall a volume \
that stands forward. This is the most important kind: large calm areas of two or three materials make the look.
- grooves: horizontal, vertical, grid; pitch = spacing.
- frame: full, open_bottom, open_top, l_left / l_right (top and one side), c_left / c_right (open on the other side). \
The bold white or stone box frames of modern fronts. size = width of its members 0.15 to 0.4, out 0.3 to 0.6; glow = \
light under the top. Run its members between windows, never across one.
- fins: upright louvres; louvres: level ones. size 0.04 to 0.1, pitch 0.12 to 0.3, out 0.1 to 0.35. They may pass \
before windows and balconies.
- screen: jaali or breeze blocks: grid, diamond, star, circles, leaf, brick; pitch = size of one pattern 0.15 to 0.35.
- band: a level strip following the wall. cornice: stepped or with brackets.
- canopy: slab, glass, wedge; z1 = its top, z1-z0 = thickness 0.1 to 0.3, out 0.6 to 1.5; second = colour of a wooden \
underside; glow = lamps below.
- balcony: a ledge with a railing in front of an upper window where the house has no balcony; z0 = floor, z1 = z0 + 1; \
out 0.4 to 1. styles as for railings.
- pergola: beams, from the wall or, with z1 above the roof, standing on the terrace.
- roof: lean (strip of sloping tiles against the wall or over the parapet), gable (triangle to the street), hip (over \
the whole house, sloping to the street). z0 = eaves, z1 = ridge, out = overhang. Over the whole house set parapet none \
and start at the roof slab level; material roof_tile.
- pediment, arch (round, flat, pointed, lobed: a plate around an opening, z0 at the ground or sill, z1 above it), \
column (square, round, classic, tapered; count of them), dome (dome, chhatri).
- planter (z0-z1 the box, plants come by themselves); green walls are cladding with material leaf.
- lamp: up_down, lantern, globe, spot; count spread from x0 to x1, z the height. strip: a thin line of light. plate: a \
name plate; text only when the customer gave the name.
- block: any other volume: box, cylinder, slope_left / slope_right (a triangle, its high side right / left). A raised \
panel or tower above the parapet is a block or a cladding with a block on top.

Good fronts:
- Work with the lines of the house: a cladding ends at a floor, an edge of a room, beside a window or at the corner - \
not in the middle of an opening. Neighbouring parts meet exactly or are at least 0.2 m apart.
- Heavy and dark materials below or in one upright tower, lighter ones above. Two or three materials, one accent.
- One main idea that is seen at once from across the street, then a few details. 6 to 16 elements are usual.
- Nothing before the car way, the main door or the way to it. Below z 2.2 parts stand out at most 0.6 m, above at most \
as far as the open ground allows.
- openings: change a window only when the look depends on it (a large glass front instead of a small window) or the \
customer asks. Toilets keep small high windows. Width may grow only within its room; the top stays at least 0.35 m \
under the ceiling.

All texts for the customer are in simple English, without the words x, z, element or cladding.
";

impl Finish {
    fn made(&self) -> g::DesignFinish {
        g::DesignFinish { material: self.material.word(), color: colour(&self.color) }
    }
}

impl Windows {
    fn made(&self) -> g::FrontWindows {
        g::FrontWindows { frame: colour(&self.frame), bars: self.bars.word(), surround: self.surround.word(), surround_color: colour(&self.surround_color), shade: self.shade.word() }
    }
}

fn leaf<S: Copy>(l: &Leaf<S>, word: impl Fn(S) -> String) -> g::FrontLeaf {
    g::FrontLeaf { style: word(l.style), material: l.material.word(), color: colour(&l.color) }
}

fn rail<S: Copy>(r: &Rail<S>, word: impl Fn(S) -> String) -> g::FrontRailing {
    g::FrontRailing { style: word(r.style), color: colour(&r.color) }
}

impl Element {
    fn made(self) -> g::FrontElement {
        g::FrontElement {
            name: self.name.chars().take(60).collect(),
            kind: self.kind.word(),
            style: self.style.word(),
            x0: self.x0,
            x1: self.x1,
            z0: self.z0,
            z1: self.z1,
            out: self.out,
            size: self.size,
            pitch: self.pitch,
            count: self.count.clamp(1, 30).into(),
            material: self.material.word(),
            color: colour(&self.color),
            second: Some(self.second.trim()).filter(|s| s.starts_with('#')).map(colour),
            glow: self.glow,
            text: self.text.chars().take(28).collect(),
        }
    }
}

impl Opening {
    fn made(self) -> g::FrontOpening {
        g::FrontOpening { id: self.id, width: self.width, height: self.height, sill: self.sill, position: None }
    }
}

impl Reading {
    pub fn into_design(self, side: g::FrontSide) -> g::FrontDesign {
        g::FrontDesign {
            summary: self.summary,
            references: Vec::new(),
            side,
            made_for: Default::default(),
            wall: self.wall.made(),
            ground: self.ground.map(|f| f.made()),
            plinth: self.plinth.made(),
            trim: colour(&self.trim),
            windows: self.windows.made(),
            door: leaf(&self.door, DoorStyle::word),
            railing: rail(&self.railing, Railing::word),
            parapet: rail(&self.parapet, Parapet::word),
            gate: leaf(&self.gate, Gate::word),
            compound: self.compound.made(),
            elements: self.elements.into_iter().take(40).map(Element::made).collect(),
            openings: self.openings.into_iter().take(20).map(Opening::made).collect(),
            before: Vec::new(),
            measured: Vec::new(),
        }
    }
}

impl Patch {
    /// Everything that is not named stays, so nothing else can drift.
    pub fn apply(self, old: &g::FrontDesign) -> g::FrontDesign {
        let mut d = old.clone();
        d.elements.retain(|e| !self.removed.iter().any(|r| r.trim().eq_ignore_ascii_case(&e.name)));
        if let Some(f) = self.wall.first() {
            d.wall = f.made();
        }
        if self.ground_like_wall {
            d.ground = None;
        } else if let Some(f) = self.ground.first() {
            d.ground = Some(f.made());
        }
        if let Some(f) = self.plinth.first() {
            d.plinth = f.made();
        }
        if let Some(c) = self.trim.first() {
            d.trim = colour(c);
        }
        if let Some(w) = self.windows.first() {
            d.windows = w.made();
        }
        if let Some(l) = self.door.first() {
            d.door = leaf(l, DoorStyle::word);
        }
        if let Some(r) = self.railing.first() {
            d.railing = rail(r, Railing::word);
        }
        if let Some(r) = self.parapet.first() {
            d.parapet = rail(r, Parapet::word);
        }
        if let Some(l) = self.gate.first() {
            d.gate = leaf(l, Gate::word);
        }
        if let Some(f) = self.compound.first() {
            d.compound = f.made();
        }
        for e in self.elements.into_iter().take(40).map(Element::made) {
            match d.elements.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&e.name)) {
                Some(x) => *x = e,
                None => d.elements.push(e),
            }
        }
        for o in self.openings.into_iter().take(20).map(Opening::made) {
            match d.openings.iter_mut().find(|x| x.id == o.id) {
                Some(x) => *x = o,
                None => d.openings.push(o),
            }
        }
        if d != *old {
            d.summary = self.summary;
        }
        d
    }
}

async fn ask_read(client: &Client, references: Vec<Picture>, views: Vec<Picture>, tones: &str, house: &str, wish: &str) -> Result<Answer<Reading>, ApiError> {
    let mut content = Vec::new();
    let pictures = !references.is_empty();
    if pictures {
        content.push(text("Reference pictures of a house front, all of the same design:"));
        content.extend(references.into_iter().map(Picture::block));
    }
    if !views.is_empty() {
        content.push(text("The customer's own house, straight from the street, as it is now:"));
        content.extend(views.into_iter().map(Picture::block));
    }
    content.extend(measured(tones));
    let wishes = if wish.is_empty() { String::new() } else { format!("\n\nThe customer's words; they count more than the picture:\n<wishes>\n{wish}\n</wishes>") };
    content.push(text(format!(
        "The customer's house, measured:\n{house}{wishes}\n\n{}",
        if pictures {
            "Give this house the front of the reference. Someone who sees both must say at once that it is the same design: the same main idea, materials, colours and special details, laid out for this house."
        } else {
            "There is no reference picture; is_exterior is true. Design this front from the customer's words, complete and beautiful, with everything they name."
        }
    )));
    ask_as(client, SYSTEM, content, BetaEffortLevel::Medium).await
}

async fn ask_revise(client: &Client, f: Form, design: &str) -> Result<Answer<Revision>, ApiError> {
    let mut content = Vec::new();
    if !f.images.is_empty() {
        content.push(text("Pictures the customer attached to this request:"));
        content.extend(f.images.into_iter().map(Picture::block));
    }
    if !f.views.is_empty() {
        content.push(text("The front as the customer sees it now:"));
        content.extend(f.views.into_iter().map(Picture::block));
    }
    let before = if f.earlier.is_empty() { String::new() } else { format!("\n\nEarlier requests, already done, oldest first:\n<earlier>\n{}\n</earlier>", f.earlier) };
    content.push(text(format!(
        "The house, measured:\n{}\n\nIts front now: {design}{before}\n\nThe customer asks for this change:\n<request>\n{}\n</request>\n\n\
         Change exactly what was asked and keep everything else word for word, also when you would choose differently. Left and right are as seen from the street. \
         \"Lighter\", \"darker\", \"bigger\" are a clearly visible step. When something new needs the place of an element, remove or shorten that one and say so. \
         Go through the request wish by wish: each one must show in the design, or be named in not_possible; describe in `changes` only what the new design really contains. In `patch` give only what changes; everything you leave out stays as it is, so never repeat it. \
         A picture attached here shows the thing the request talks about; only when they ask for the whole look of the picture, change every part to it.",
        f.room, f.wish
    )));
    ask_as(client, SYSTEM, content, BetaEffortLevel::Medium).await
}

async fn ask_compare(client: &Client, references: Vec<Picture>, views: Vec<Picture>, tones: &str, house: &str, design: &str) -> Result<Answer<Check>, ApiError> {
    let mut content = Vec::new();
    if !references.is_empty() {
        content.push(text("Reference pictures:"));
        content.extend(references.into_iter().map(Picture::block));
    }
    content.push(text("The front the software built from your description:"));
    content.extend(views.into_iter().map(Picture::block));
    content.extend(measured(tones));
    content.push(text(format!(
        "The house, measured:\n{house}\n\nYour description: {design}\n\nLook at what was built as a critical architect and correct the description where \
         - the main idea, a material, a colour or a special detail of the reference is missing or weaker than there; \
         - parts end at odd places, cross windows, float without support, hide each other or leave an ugly gap; \
         - proportions are clumsy or a large area looks empty. \
         The house's shape and the scenery around it are fixed, so leave those out. \
         What counts is how a colour appears in what was built: when a surface looks greyer, darker or stronger there than in the reference, move its described colour the other way by about that much. \
         In `patch` give only what you correct; everything you leave out stays as it is. Small differences that nobody sees from across the street need no correction."
    )));
    ask_as(client, SYSTEM, content, BetaEffortLevel::Medium).await
}

#[derive(Serialize)]
pub struct Reply {
    design: g::FrontDesign,
    not_covered: Vec<String>,
    differences: Vec<String>,
    changes: Vec<String>,
    ideas: Vec<String>,
    cost_usd: f64,
}

/// The design as sent by the web app, and as Claude sees it: without what only matters here.
fn sent(json: &str) -> ApiResult<(g::FrontDesign, String)> {
    let mut d: g::FrontDesign = serde_json::from_str(json).map_err(|e| ApiError::bad_request(format!("design: {e}")))?;
    d.references.clear();
    let mut v = serde_json::to_value(&d).map_err(ApiError::internal)?;
    if let Some(o) = v.as_object_mut() {
        for k in ["references", "measured", "made_for", "before", "side"] {
            o.remove(k);
        }
    }
    Ok((d, v.to_string()))
}

pub async fn read(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    let a = ask_read(claude, f.images, f.views, &f.tones, &f.room, &f.wish).await?;
    if !a.value.is_exterior {
        return Err(ApiError::validation("These pictures do not show the outside of a building. Upload photos of a house front."));
    }
    let mut r = a.value;
    tracing::info!(seen = %r.seen, elements = r.elements.len(), "front read");
    let (not_covered, ideas) = (std::mem::take(&mut r.not_covered), std::mem::take(&mut r.ideas));
    Ok(Json(Reply { design: r.into_design(Default::default()), not_covered, differences: Vec::new(), changes: Vec::new(), ideas, cost_usd: a.cost }))
}

pub async fn revise(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    if f.wish.is_empty() {
        return Err(ApiError::bad_request("say what should change"));
    }
    let (old, shown) = sent(&f.design)?;
    let a = ask_revise(claude, f, &shown).await?;
    let r = a.value;
    let design = r.patch.apply(&old);
    // it may only say it changed something when it did
    let changes = if design == old { Vec::new() } else { r.changes };
    Ok(Json(Reply { design, not_covered: r.not_possible, differences: Vec::new(), changes, ideas: r.ideas, cost_usd: a.cost }))
}

/// Looks at the built front, beside the reference when there is one, and corrects it.
pub async fn compare(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    if f.views.is_empty() {
        return Err(ApiError::bad_request("attach a picture of the built front"));
    }
    let (old, shown) = sent(&f.design)?;
    let shown = if f.wish.is_empty() { shown } else { format!("{shown}\n\nThe customer had asked for:\n<wishes>\n{}\n</wishes>\nEvery wish must stay fulfilled", f.wish) };
    let a = ask_compare(claude, f.images, f.views, &f.tones, &f.room, &shown).await?;
    let design = a.value.patch.apply(&old);
    // nothing really corrected: it matches as well as it can
    let differences = if design == old { Vec::new() } else { a.value.differences };
    Ok(Json(Reply { design, not_covered: a.value.not_covered, differences, changes: Vec::new(), ideas: Vec::new(), cost_usd: a.cost }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anthropic::transport::mock::MockHttpClient;
    use anthropic::types::beta::messages::BetaMessage;
    use serde_json::{Value, json};

    fn reading() -> Value {
        let el = |name: &str, kind: &str, style: &str| json!({ "name": name, "kind": kind, "style": style, "x0": 0.0, "x1": 3.0, "z0": 0.45, "z1": 7.0, "out": 0.1, "size": 0, "pitch": 0, "count": 1, "material": "stone", "color": "#5D5A56", "second": "", "glow": false, "text": "" });
        json!({
            "is_exterior": true, "seen": "White box, stone tower.", "summary": "A white frame beside a stone tower.",
            "wall": { "material": "paint", "color": "#F3F1EC" }, "ground": null, "plinth": { "material": "granite", "color": "#555" }, "trim": "#ffffff",
            "windows": { "frame": "#222222", "bars": "none", "surround": "box", "surround_color": "#ffffff", "shade": "none" },
            "door": { "style": "slats", "material": "teak", "color": "#8a5630" }, "railing": { "style": "glass", "color": "#222222" }, "parapet": { "style": "solid", "color": "#222222" },
            "gate": { "style": "slats", "material": "metal", "color": "#222222" }, "compound": { "material": "paint", "color": "#eeeeee" },
            "elements": [el("Stone tower", "cladding", "blocks"), el("Box frame", "frame", "l_left")],
            "openings": [{ "id": "o1", "width": 1.8, "height": 1.6, "sill": 0.6 }], "not_covered": ["a waterfall"], "ideas": ["Darker stone"]
        })
    }

    fn picture() -> Picture {
        Picture::new(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).unwrap()
    }

    #[tokio::test]
    async fn a_picture_is_laid_on_the_house() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock(reading().to_string()));
        let a = ask_read(&api.client(), vec![picture()], vec![picture()], "#aabbcc", "Front 9.1 m wide", "").await.unwrap_or_else(|e| panic!("{}", e.message));
        let sent = api.last_request().json();
        assert!(sent["system"].to_string().contains("front elevations") && sent.to_string().contains("Front 9.1 m wide"));
        assert_eq!(sent["messages"][0]["content"].as_array().unwrap().iter().filter(|b| b["type"] == "image").count(), 2);
        let d = a.value.into_design(g::FrontSide::Top);
        assert_eq!((d.side, d.wall.color.as_str(), d.elements[0].color.as_str()), (g::FrontSide::Top, "#f3f1ec", "#5d5a56"));
        assert_eq!((d.elements[1].style.as_str(), d.elements[1].second.as_ref()), ("l_left", None));
    }

    #[test]
    fn a_request_changes_only_what_it_names() {
        let old = serde_json::from_value::<Reading>(reading()).unwrap().into_design(g::FrontSide::Left);
        let apply = |with: Value| {
            let mut p = json!({ "summary": "Changed.", "wall": [], "ground": [], "ground_like_wall": false, "plinth": [], "trim": [], "windows": [], "door": [], "railing": [], "parapet": [], "gate": [], "compound": [], "elements": [], "removed": [], "openings": [] });
            p.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
            serde_json::from_value::<Patch>(p).unwrap().apply(&old)
        };
        let brick = json!({ "name": "stone TOWER", "kind": "cladding", "style": "plain", "x0": 0, "x1": 2, "z0": 0, "z1": 7, "out": 0.1, "size": 0, "pitch": 0, "count": 1, "material": "brick", "color": "#a65a40", "second": "", "glow": false, "text": "" });
        let d = apply(json!({ "elements": [brick], "removed": ["box frame"] }));
        assert_eq!(d.elements.len(), 1, "the frame is gone, the tower replaced, not doubled");
        assert_eq!((d.elements[0].material.as_str(), &d.wall, d.side, &d.openings), ("brick", &old.wall, old.side, &old.openings));
        assert_eq!(apply(json!({ "wall": [{ "material": "paint", "color": "#aa0000" }] })).wall.color, "#aa0000");
        assert_eq!(apply(json!({})), old);
    }

    #[test]
    fn what_is_only_for_us_is_not_sent() {
        let mut d = serde_json::from_value::<Reading>(reading()).unwrap().into_design(g::FrontSide::Bottom);
        d.references.push("file".into());
        d.measured.push(g::FrontQuantity { code: "fe_stone".into(), quantity: 3.0 });
        let (d, shown) = sent(&serde_json::to_string(&d).unwrap()).unwrap_or_else(|e| panic!("{}", e.message));
        assert!(d.references.is_empty() && !d.measured.is_empty());
        assert!(!shown.contains("measured") && !shown.contains("made_for") && shown.contains("Stone tower"));
    }

    /// Claude may only use words that the web app can draw, and may use all of them.
    #[test]
    fn same_words_as_the_web_app() {
        let ts = include_str!("../../../../frontend/src/lib/design/front-words.ts");
        let block = |name: &str| {
            let from = &ts[ts.find(&format!("export const {name}")).unwrap_or_else(|| panic!("{name} missing"))..];
            &from[..from.find("\n}").unwrap()]
        };
        let keys = |b: &str| b.lines().skip(1).filter_map(|l| l.trim().split_once(':')).map(|(k, _)| k.to_string()).collect::<Vec<_>>();
        assert_eq!(keys(block("FRONT_MATERIALS")), Material::ALL.iter().map(|w| w.word()).collect::<Vec<_>>());
        assert_eq!(keys(block("FRONT_KINDS")), Kind::ALL.iter().map(|w| w.word()).collect::<Vec<_>>());
        let styles = block("FRONT_STYLES");
        let mut theirs: Vec<&str> = styles.split('"').skip(1).step_by(2).collect();
        theirs.sort_unstable();
        theirs.dedup();
        let mut mine: Vec<String> = Style::ALL.iter().map(|w| w.word()).collect();
        mine.sort();
        assert_eq!(theirs, mine);
        let choices = block("FRONT_CHOICES");
        for (name, mine) in [
            ("bars", Bars::ALL.iter().map(|w| w.word()).collect::<Vec<_>>()),
            ("surround", Surround::ALL.iter().map(|w| w.word()).collect()),
            ("shade", Shade::ALL.iter().map(|w| w.word()).collect()),
            ("door", DoorStyle::ALL.iter().map(|w| w.word()).collect()),
            ("railing", Railing::ALL.iter().map(|w| w.word()).collect()),
            ("parapet", Parapet::ALL.iter().map(|w| w.word()).collect()),
            ("gate", Gate::ALL.iter().map(|w| w.word()).collect()),
        ] {
            let line = choices.lines().find(|l| l.trim_start().starts_with(&format!("{name}: {{"))).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(line.matches(": \"").count(), mine.len(), "{name}");
            assert!(mine.iter().all(|w| line.contains(&format!(" {w}: \""))), "{name}");
        }
    }
}
