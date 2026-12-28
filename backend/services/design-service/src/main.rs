//! Design service – turns reference pictures of an interior into a room design
//! by asking Claude. Stores nothing. Without an API key it still runs and says
//! so; nothing is sent anywhere.
#![cfg_attr(test, recursion_limit = "256")]

mod claude;
mod front;
mod words;

use std::time::Duration;

use anthropic::{Client, ClientBuilder};
use axum::extract::{Multipart, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use claude::Picture;
use geometry::RoomDesign;
use serde::Serialize;
use serde_json::{Value, json};
use service_kit::{Do, ApiError, ApiResult, AuthUser, Keys, WithKeys};

/// Pictures per question. More adds cost, not detail.
const MAX_PICTURES: usize = 6;
const MAX_PICTURE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone)]
struct App {
    keys: Keys,
    /// None until ANTHROPIC_API_KEY is set.
    claude: Option<Client>,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

fn router(app: App) -> Router {
    Router::new().route("/api/v1/designs/status", get(status)).route("/api/v1/designs/read", post(read)).route("/api/v1/designs/revise", post(revise)).route("/api/v1/designs/compare", post(compare)).route("/api/v1/designs/front/read", post(front::read)).route("/api/v1/designs/front/revise", post(front::revise)).route("/api/v1/designs/front/compare", post(front::compare)).with_state(app)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let claude = if service_kit::env_or("ANTHROPIC_API_KEY", "").is_empty() {
        tracing::warn!("ANTHROPIC_API_KEY is not set: reference pictures cannot be read yet");
        None
    } else {
        // the gateway gives up after 200 s
        Some(ClientBuilder::from_env().timeout(Duration::from_secs(170)).total_timeout(Duration::from_secs(190)).build()?)
    };
    service_kit::serve("design", "DESIGN_PORT", 8106, router(App { keys, claude })).await
}

async fn status(State(s): State<App>, _u: AuthUser) -> Json<Value> {
    Json(json!({ "ready": s.claude.is_some(), "max_pictures": MAX_PICTURES }))
}

#[derive(Default)]
struct Form {
    images: Vec<Picture>,
    views: Vec<Picture>,
    room: String,
    design: String,
    /// What the customer asks for, in their own words.
    wish: String,
    /// Their earlier requests for this room, one per line.
    earlier: String,
    /// Colours measured in the pictures, one block for each.
    tones: String,
}

/// Characters of a request; plenty for a paragraph.
const MAX_WISH: usize = 1500;

impl Form {
    async fn read(mut mp: Multipart) -> ApiResult<Self> {
        let mut f = Form::default();
        while let Some(part) = mp.next_field().await? {
            let name = part.name().unwrap_or_default().to_string();
            match name.as_str() {
                "image" | "view" => {
                    let bytes = part.bytes().await?.to_vec();
                    if bytes.len() > MAX_PICTURE_BYTES {
                        return Err(ApiError::validation("A picture is larger than 5 MB"));
                    }
                    let p = Picture::new(bytes).ok_or_else(|| ApiError::validation("Use JPG, PNG or WebP pictures"))?;
                    if name == "image" { f.images.push(p) } else { f.views.push(p) }
                }
                "room" => f.room = part.text().await?.chars().take(8000).collect(),
                "design" => f.design = part.text().await?.chars().take(120_000).collect(),
                "wish" => f.wish = part.text().await?.trim().chars().take(MAX_WISH).collect(),
                "earlier" => f.earlier = part.text().await?.trim().chars().take(2 * MAX_WISH).collect(),
                "tones" => f.tones = part.text().await?.trim().chars().take(12_000).collect(),
                _ => {}
            }
        }
        if f.images.is_empty() && f.wish.is_empty() {
            return Err(ApiError::bad_request("attach a picture or say what you would like"));
        }
        if f.images.len() > MAX_PICTURES || f.views.len() > MAX_PICTURES {
            return Err(ApiError::validation(format!("Use at most {MAX_PICTURES} pictures")));
        }
        Ok(f)
    }
}

fn client(s: &App) -> ApiResult<&Client> {
    s.claude.as_ref().ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claude_not_connected", "Reading pictures needs a Claude API key. Add ANTHROPIC_API_KEY to backend/.env and restart the services."))
}

#[derive(Serialize)]
struct Reply {
    design: RoomDesign,
    /// What the 3D library cannot show.
    not_covered: Vec<String>,
    differences: Vec<String>,
    /// What a request changed, in words for the customer.
    changes: Vec<String>,
    /// Requests that would suit next.
    ideas: Vec<String>,
    cost_usd: f64,
}

/// The design as sent by the web app, without what only matters there.
fn sent_design(json: &str) -> ApiResult<RoomDesign> {
    let mut d: RoomDesign = serde_json::from_str(json).map_err(|e| ApiError::bad_request(format!("design: {e}")))?;
    d.room_id.clear();
    d.references.clear();
    Ok(d)
}

/// Every question costs money, so only people who may edit can ask.
async fn read(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    let a = claude::read(claude, f.images, &f.tones, &f.room, &f.wish).await?;
    if !a.value.is_interior {
        return Err(ApiError::validation("These pictures do not show the inside of a room. Upload photos or a video of an interior."));
    }
    let mut reading = a.value;
    let not_covered = std::mem::take(&mut reading.not_covered);
    let ideas = std::mem::take(&mut reading.ideas);
    Ok(Json(Reply { design: reading.into_design(), not_covered, differences: Vec::new(), changes: Vec::new(), ideas, cost_usd: a.cost }))
}

/// "Make the shelves oak": changes that part and leaves the rest alone.
async fn revise(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    if f.wish.is_empty() {
        return Err(ApiError::bad_request("say what should change"));
    }
    let old = sent_design(&f.design)?;
    let a = claude::revise(claude, f.images, f.views, &f.room, &serde_json::to_string(&old).map_err(ApiError::internal)?, &f.earlier, &f.wish).await?;
    let r = a.value;
    let design = r.patch.apply(&old);
    // it may only say it changed something when it did
    let changes = if design == old { Vec::new() } else { r.changes };
    Ok(Json(Reply { design, not_covered: r.not_possible, differences: Vec::new(), changes, ideas: r.ideas, cost_usd: a.cost }))
}

async fn compare(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require(Do::Projects)?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    if f.views.is_empty() || f.images.is_empty() {
        return Err(ApiError::bad_request("attach the reference and a picture of the 3D room"));
    }
    // only the design itself goes out, in the known form
    let design = sent_design(&f.design)?;
    let mut shown = serde_json::to_string(&design).map_err(ApiError::internal)?;
    if !f.wish.is_empty() {
        shown.push_str(&format!("\n\nThe customer had asked for:\n<wishes>\n{}\n</wishes>\nWhere a wish differs from the reference, the wish counts and must stay fulfilled", f.wish));
    }
    let a = claude::compare(claude, f.images, f.views, &f.tones, &shown).await?;
    let corrected = a.value.patch.apply(&design);
    // nothing really corrected: it matches as well as it can
    let differences = if corrected == design { Vec::new() } else { a.value.differences };
    Ok(Json(Reply { design: corrected, not_covered: a.value.not_covered, differences, changes: Vec::new(), ideas: Vec::new(), cost_usd: a.cost }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anthropic::transport::mock::MockHttpClient;
    use anthropic::types::beta::messages::BetaMessage;
    use words::*;

    fn reading() -> Value {
        json!({
            "is_interior": true, "summary": "Warm modern room.", "wall_material": "paint", "wall_color": "#EFE7DA",
            "feature": { "place": "tv", "style": "fluted", "material": "walnut", "color": "7a5236", "centre": { "material": "marble_white", "color": "#eeeeee" }, "glow": true },
            "floor": { "material": "marble_beige", "color": "#e6dccd" }, "ceiling_style": "cove", "ceiling_color": "white", "ceiling_glow": true, "ceiling_spots": true,
            "light_tone": "warm", "light_level": "normal", "light_fixture": "none", "curtain_style": "layered", "curtain_color": "#cdbda6", "accent_color": "#a5673f",
            "furniture": [{ "item": "sofa-3", "count": 1, "style": "modern", "material": "linen", "color": "#e4dccf", "second": null }], "storage": [{ "place": "tv", "side": "left", "style": "open", "size": "small", "material": "walnut", "color": "#7a5236", "second": null, "glow": true }],
            "custom": [{ "name": "Wall clock", "near": "sofa-3", "x": 0.2, "y": 0, "turn": 0, "mount": "wall", "elevation": 1.7, "width": 0, "depth": 0, "height": 0, "model": "", "material": "metal", "color": "#2b2a29",
                "parts": [{ "shape": "ring", "x": 0, "y": 0, "z": 0, "w": 0.4, "h": 0.4, "d": 0.03, "tilt": 0, "turn": 0, "lean": 0, "material": "metal", "color": "#2B2A29" }] }],
            "moves": [{ "item": "sofa-3", "which": 1, "x": 2.0, "y": 0.5, "turn": 180, "width": 2.4, "depth": 0, "height": 0 }], "kitchen": null, "not_covered": ["a fireplace"], "ideas": ["Make the sofa green"]
        })
    }

    fn kitchen() -> Value {
        let mut r = reading();
        r["feature"]["place"] = json!("none");
        r["furniture"] = json!([]);
        r["kitchen"] = json!({
            "layout": "auto", "island": true, "tall": true, "front": "flat", "handle": "none", "metal": "#8c7352", "upper": "glass", "to_ceiling": true,
            "lower_finish": { "material": "walnut", "color": "#7b5438" }, "upper_finish": { "material": "gloss", "color": "#ece4d6" }, "tall_finish": { "material": "walnut", "color": "#7b5438" },
            "counter": { "material": "marble_white", "color": "#ece9e4" }, "splash": { "material": "marble_white", "color": "#ece9e4" }, "glow": true, "hood": "hidden", "appliance": "black"
        });
        r
    }

    fn reading_design() -> RoomDesign {
        serde_json::from_value::<Reading>(reading()).unwrap().into_design()
    }

    fn picture() -> Picture {
        Picture::new(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).unwrap()
    }

    #[tokio::test]
    async fn pictures_become_a_design() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock(reading().to_string()));
        let a = claude::read(&api.client(), vec![picture(), picture()], "#aabbcc #ddeeff", "5.3 × 5.0 m, 2.85 m high", "").await.unwrap_or_else(|e| panic!("{}", e.message));
        let sent = api.last_request().json();
        assert_eq!(sent["model"], "claude-opus-5-6");
        assert_eq!(sent["output_config"]["effort"], "medium");
        assert_eq!(sent["output_config"]["format"]["type"], "json_schema");
        assert_eq!(sent["fallbacks"], "default");
        assert!(sent.to_string().contains("#aabbcc #ddeeff"));
        assert_eq!(sent["messages"][0]["content"].as_array().unwrap().iter().filter(|b| b["type"] == "image").count(), 2);
        let d = a.value.into_design();
        assert_eq!(d.wall.color, "#efe7da");
        assert_eq!(d.feature.color, "#7a5236");
        assert_eq!(d.ceiling.color, "#d8d2c8", "not a colour code");
        assert_eq!(d.furniture[0].item, "sofa-3");
        assert_eq!((d.storage[0].place.as_str(), d.storage[0].side.as_str()), ("tv", "left"));
        assert_eq!((d.custom[0].parts[0].shape.as_str(), d.custom[0].parts[0].color.as_str(), d.moves[0].width), ("ring", "#2b2a29", 2.4));
    }

    #[tokio::test]
    async fn a_wrong_answer_is_an_error_not_a_design() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock("I see a nice room"));
        assert!(claude::read(&api.client(), vec![picture()], "", "", "").await.is_err());
    }

    #[tokio::test]
    async fn words_alone_make_a_kitchen() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock(kitchen().to_string()));
        let a = claude::read(&api.client(), vec![], "", "Kitchen, 2.8 × 3.6 m", "italian kitchen in walnut").await.unwrap_or_else(|e| panic!("{}", e.message));
        let sent = api.last_request().json().to_string();
        assert!(sent.contains("italian kitchen in walnut") && !sent.contains("Reference pictures:"));
        let k = a.value.into_design().kitchen.expect("kitchen");
        assert_eq!((k.lower_finish.material.as_str(), k.upper.as_str(), k.counter.material.as_str()), ("walnut", "glass", "marble_white"));
    }

    fn patch(with: Value) -> Value {
        let mut p = json!({ "summary": "Changed.", "wall": [], "feature": [], "floor": [], "ceiling": [], "light": [], "curtain": [], "accent_color": [], "furniture": [], "storage": [], "custom": [], "moves": [], "kitchen": [], "kitchen_parts": [], "removed": [] });
        p.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
        p
    }

    fn apply(old: &RoomDesign, with: Value) -> RoomDesign {
        serde_json::from_value::<Patch>(patch(with)).unwrap().apply(old)
    }

    /// Claude may repaint the whole kitchen in its answer; only what it lists as changed counts.
    #[tokio::test]
    async fn a_request_changes_only_what_it_names() {
        let old = serde_json::from_value::<Reading>(kitchen()).unwrap().into_design();
        let mut new = kitchen()["kitchen"].clone();
        new["upper"] = json!("shelves");
        new["lower_finish"] = json!({ "material": "matte", "color": "#8a9a7b" });
        new["counter"]["material"] = json!("granite");
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock(json!({ "changes": ["Base cabinets are sage green.", "Open shelves instead of glass."], "not_possible": [], "ideas": [], "patch": patch(json!({ "kitchen": [new], "kitchen_parts": ["base_colour", "wall_units"], "removed": ["wall CLOCK"] })) }).to_string()));
        let a = claude::revise(&api.client(), vec![], vec![picture()], "Kitchen", &serde_json::to_string(&old).unwrap(), "make it warmer", "green cabinets and open shelfs").await.unwrap_or_else(|e| panic!("{}", e.message));
        let sent = api.last_request().json();
        assert_eq!(sent["output_config"]["effort"], "medium");
        assert!(sent.to_string().contains("green cabinets and open shelfs") && sent.to_string().contains("make it warmer"));
        let d = a.value.patch.apply(&old);
        assert!(d.custom.is_empty(), "a removed piece is gone");
        let (k, was) = (d.kitchen.unwrap(), old.kitchen.unwrap());
        assert_eq!((k.lower_finish.color.as_str(), k.upper.as_str()), ("#8a9a7b", "shelves"));
        assert_eq!(k.counter, was.counter, "the worktop was not mentioned");
        assert_eq!(d.wall, old.wall, "nor the walls");
    }

    /// "Make the sofa blue" once lost the second sofa.
    #[test]
    fn other_pieces_stay() {
        let sofa = |item: &str, color: &str| json!({ "item": item, "count": 1, "style": "modern", "material": "linen", "color": color, "second": null });
        let old = apply(&reading_design(), json!({ "furniture": [sofa("sofa-2", "#73803f")] }));
        assert_eq!(old.furniture.len(), 2);
        let d = apply(&old, json!({ "furniture": [sofa("sofa-3", "#22345a")] }));
        assert_eq!(d.furniture.iter().map(|f| (f.item.as_str(), f.color.as_str())).collect::<Vec<_>>(), [("sofa-3", "#22345a"), ("sofa-2", "#73803f")]);
        let clock = reading()["custom"][0].clone();
        assert_eq!(apply(&old, json!({ "custom": [clock] })).custom.len(), 1, "the same name is the same piece");
        let d = apply(&old, json!({ "removed": ["sofa-3", "storage tv left"] }));
        assert_eq!((d.furniture.len(), d.moves.len(), d.storage.len(), d.custom.len()), (1, 0, 0, 1));
        assert_eq!(apply(&old, json!({})), old, "an empty answer changes nothing, not even the summary");
    }

    #[test]
    fn only_pictures_are_accepted() {
        assert!(Picture::new(b"<svg/>".to_vec()).is_none());
        assert!(Picture::new(b"RIFF1234WEBPxx".to_vec()).is_some());
    }

    /// Claude may only use words that the web app can draw, and may use all of them.
    #[test]
    fn same_words_as_the_web_app() {
        let ts = include_str!("../../../../frontend/src/lib/design/room-design.ts");
        let block = |name: &str| {
            let from = ts.find(&format!("export const {name}")).unwrap_or_else(|| panic!("{name} missing"));
            let body = &ts[from..];
            &body[..body.find("\n};").unwrap()]
        };
        let keys = |b: &str| -> Vec<String> {
            b.lines().skip(1).filter_map(|l| l.strip_prefix("  ")).filter(|l| !l.starts_with(' ') && l.contains(':')).map(|l| l.split(':').next().unwrap().trim_matches('"').to_string()).collect()
        };
        let same = |name: &str, mut mine: Vec<String>| {
            let mut theirs = keys(block(name));
            theirs.sort();
            mine.sort();
            assert_eq!(theirs, mine, "{name}");
        };
        same("WALL_MATERIALS", WallMaterial::ALL.iter().map(|w| w.word()).collect());
        same("FLOOR_MATERIALS", FloorMaterial::ALL.iter().map(|w| w.word()).collect());
        same("FURNITURE_MATERIALS", FurnitureMaterial::ALL.iter().map(|w| w.word()).collect());
        same("SHUTTER_MATERIALS", ShutterMaterial::ALL.iter().map(|w| w.word()).collect());
        same("COUNTER_MATERIALS", CounterMaterial::ALL.iter().map(|w| w.word()).collect());
        same("SPLASH_MATERIALS", SplashMaterial::ALL.iter().map(|w| w.word()).collect());
        let from = &ts[ts.find("export const KITCHEN_OPTIONS").expect("KITCHEN_OPTIONS missing")..];
        let options = &from[..from.find("} as const").unwrap()];
        for (name, mine) in [
            ("layout", KitchenLayout::ALL.iter().map(|w| w.word()).collect::<Vec<_>>()),
            ("front", ShutterStyle::ALL.iter().map(|w| w.word()).collect()),
            ("handle", Handle::ALL.iter().map(|w| w.word()).collect()),
            ("upper", WallUnits::ALL.iter().map(|w| w.word()).collect()),
            ("hood", Hood::ALL.iter().map(|w| w.word()).collect()),
            ("appliance", Appliance::ALL.iter().map(|w| w.word()).collect()),
        ] {
            let line = options.lines().find(|l| l.trim_start().starts_with(&format!("{name}: {{"))).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(line.matches("\", ").count() + 1, mine.len(), "{name}");
            for w in mine {
                assert!(line.contains(&format!("{w}: \"")), "{name} {w} is unknown to the web app");
            }
        }
        let from = &ts[ts.find("export const STORAGE_OPTIONS").expect("STORAGE_OPTIONS missing")..];
        let options = &from[..from.find("} as const").unwrap()];
        for (name, mine) in [
            ("place", StoragePlace::ALL.iter().map(|w| w.word()).collect::<Vec<_>>()),
            ("side", StorageSide::ALL.iter().map(|w| w.word()).collect()),
            ("style", StorageStyle::ALL.iter().map(|w| w.word()).collect()),
            ("size", StorageSize::ALL.iter().map(|w| w.word()).collect()),
        ] {
            let line = options.lines().find(|l| l.trim_start().starts_with(&format!("{name}: {{"))).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(line.matches("\", ").count() + 1, mine.len(), "{name}");
            assert!(mine.iter().all(|w| line.contains(&format!("{w}: \""))), "{name}");
        }
        let hard = ts.lines().find(|l| l.starts_with("const HARD = ")).expect("HARD missing");
        let hard: Vec<&str> = hard.split('"').skip(1).step_by(2).collect();
        assert_eq!(hard, StorageMaterial::ALL.iter().map(|w| w.word()).collect::<Vec<_>>(), "storage materials");
        let made = include_str!("../../../../frontend/src/lib/design/arrange-custom.ts");
        for (name, mine) in [("PART_SHAPES", Shape::ALL.iter().map(|w| w.word()).collect::<Vec<_>>()), ("PART_MATERIALS", PartMaterial::ALL.iter().map(|w| w.word()).collect())] {
            let line = made.lines().find(|l| l.starts_with(&format!("export const {name} = "))).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(line.split('"').skip(1).step_by(2).collect::<Vec<_>>(), mine, "{name}");
        }
        same("DESIGN_ITEMS", Item::ALL.iter().map(|w| w.word()).collect());
        let types = include_str!("../../../../frontend/src/lib/types.ts");
        for w in [FeatureStyle::ALL.iter().map(|w| w.word()).collect::<Vec<_>>(), FeaturePlace::ALL.iter().map(|w| w.word()).collect(), CeilingStyle::ALL.iter().map(|w| w.word()).collect(), Tone::ALL.iter().map(|w| w.word()).collect(), Fixture::ALL.iter().map(|w| w.word()).collect(), CurtainStyle::ALL.iter().map(|w| w.word()).collect()].concat() {
            assert!(types.contains(&format!("\"{w}\"")), "{w} is unknown to the web app");
        }
        for w in ItemStyle::ALL.iter().map(|w| w.word()) {
            assert!(ts.contains(&format!("{w}: \"")), "style {w} is unknown to the web app");
        }
    }
}
