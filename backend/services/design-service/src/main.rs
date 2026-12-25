//! Design service – turns reference pictures of an interior into a room design
//! by asking Claude. Stores nothing. Without an API key it still runs and says
//! so; nothing is sent anywhere.

mod claude;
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
use service_kit::{ApiError, ApiResult, AuthUser, Keys, WithKeys};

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
    Router::new().route("/api/v1/designs/status", get(status)).route("/api/v1/designs/read", post(read)).route("/api/v1/designs/compare", post(compare)).with_state(app)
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
}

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
                "room" => f.room = part.text().await?.chars().take(1000).collect(),
                "design" => f.design = part.text().await?,
                _ => {}
            }
        }
        if f.images.is_empty() {
            return Err(ApiError::bad_request("attach at least one picture"));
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
    cost_usd: f64,
}

/// Every question costs money, so only people who may edit can ask.
async fn read(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require_edit()?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    let a = claude::read(claude, f.images, &f.room).await?;
    if !a.value.is_interior {
        return Err(ApiError::validation("These pictures do not show the inside of a room. Upload photos or a video of an interior."));
    }
    let mut reading = a.value;
    let not_covered = std::mem::take(&mut reading.not_covered);
    Ok(Json(Reply { design: reading.into_design(), not_covered, differences: Vec::new(), cost_usd: a.cost }))
}

async fn compare(State(s): State<App>, u: AuthUser, mp: Multipart) -> ApiResult<Json<Reply>> {
    u.require_edit()?;
    let claude = client(&s)?;
    let f = Form::read(mp).await?;
    if f.views.is_empty() {
        return Err(ApiError::bad_request("attach a picture of the 3D room"));
    }
    // only the design itself goes out, in the known form
    let mut design: RoomDesign = serde_json::from_str(&f.design).map_err(|e| ApiError::bad_request(format!("design: {e}")))?;
    design.room_id.clear();
    design.references.clear();
    let a = claude::compare(claude, f.images, f.views, &serde_json::to_string(&design).map_err(ApiError::internal)?).await?;
    let mut reading = a.value.corrected;
    let not_covered = std::mem::take(&mut reading.not_covered);
    Ok(Json(Reply { design: reading.into_design(), not_covered, differences: a.value.differences, cost_usd: a.cost }))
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
            "light_tone": "warm", "light_fixture": "none", "curtain_style": "layered", "curtain_color": "#cdbda6", "accent_color": "#a5673f",
            "furniture": [{ "item": "sofa-3", "count": 1, "style": "modern", "material": "linen", "color": "#e4dccf", "second": null }], "not_covered": ["a fireplace"]
        })
    }

    fn picture() -> Picture {
        Picture::new(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).unwrap()
    }

    #[tokio::test]
    async fn pictures_become_a_design() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock(reading().to_string()));
        let a = claude::read(&api.client(), vec![picture(), picture()], "5.3 × 5.0 m, 2.85 m high").await.unwrap_or_else(|e| panic!("{}", e.message));
        let sent = api.last_request().json();
        assert_eq!(sent["model"], "claude-opus-5-6");
        assert_eq!(sent["output_config"]["effort"], "high");
        assert_eq!(sent["output_config"]["format"]["type"], "json_schema");
        assert_eq!(sent["fallbacks"], "default");
        assert_eq!(sent["messages"][0]["content"].as_array().unwrap().iter().filter(|b| b["type"] == "image").count(), 2);
        let d = a.value.into_design();
        assert_eq!(d.wall.color, "#efe7da");
        assert_eq!(d.feature.color, "#7a5236");
        assert_eq!(d.ceiling.color, "#d8d2c8", "not a colour code");
        assert_eq!(d.furniture[0].item, "sofa-3");
    }

    #[tokio::test]
    async fn a_wrong_answer_is_an_error_not_a_design() {
        let api = MockHttpClient::new();
        api.push_message(BetaMessage::mock("I see a nice room"));
        assert!(claude::read(&api.client(), vec![picture()], "").await.is_err());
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
