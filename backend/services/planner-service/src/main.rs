//! Planner service – suggests house plans for a plot and a wish list. The
//! plans come from `crates/planner`, which checks every one before it is
//! given out. Claude only turns the client's own words into settings; without
//! an API key everything else works. Stores nothing.

mod claude;

use std::sync::Arc;
use std::time::Duration;

use anthropic::{Client, ClientBuilder};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use planner::rules::{Usual, usual};
use planner::vastu::{Dir, NOTE};
use planner::{Brief, Saved, Suggestion};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Keys, WithKeys};
use tokio::sync::Semaphore;

/// One search at a time: each has a few seconds and uses most of the processor.
/// Two together find less, on narrow plots sometimes nothing.
const AT_ONCE: usize = 1;
const MAX_WORDS: usize = 1500;

#[derive(Clone)]
struct App {
    keys: Keys,
    /// None until ANTHROPIC_API_KEY is set.
    claude: Option<Client>,
    turn: Arc<Semaphore>,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let claude = if service_kit::env_or("ANTHROPIC_API_KEY", "").is_empty() {
        tracing::warn!("ANTHROPIC_API_KEY is not set: wishes in words cannot be read yet");
        None
    } else {
        // the gateway gives up after 200 s
        Some(ClientBuilder::from_env().timeout(Duration::from_secs(170)).total_timeout(Duration::from_secs(190)).build()?)
    };
    let app = App { keys, claude, turn: Arc::new(Semaphore::new(AT_ONCE)) };
    let router = Router::new()
        .route("/api/v1/planner/status", get(status))
        .route("/api/v1/planner/rules", post(rules))
        .route("/api/v1/planner/suggest", post(suggest))
        .route("/api/v1/planner/read", post(read))
        .with_state(app);
    service_kit::serve("planner", "PLANNER_PORT", 8109, router).await
}

async fn status(State(s): State<App>, _u: AuthUser) -> Json<Value> {
    Json(json!({ "words": s.claude.is_some(), "vastu_note": NOTE }))
}

#[derive(Deserialize)]
struct Place {
    state_code: String,
    city: String,
    plot_width: f64,
    plot_depth: f64,
    floors: u32,
    facing: Dir,
    #[serde(default)]
    road_width: Option<f64>,
}

/// The usual open space for a plot, to fill in the form.
async fn rules(_u: AuthUser, Json(p): Json<Place>) -> ApiResult<Json<Usual>> {
    let b = Brief { plot_width: p.plot_width, plot_depth: p.plot_depth, floors: p.floors, ..Brief::default() };
    if let Some(e) = b.problem() {
        return Err(ApiError::validation(e));
    }
    Ok(Json(usual(&p.state_code, &p.city, p.plot_width, p.plot_depth, p.floors, p.facing, p.road_width)))
}

#[derive(Deserialize)]
struct Ask {
    brief: Brief,
    /// Another number gives other plans.
    #[serde(default)]
    seed: u64,
    /// Start from this option and stay close to it.
    #[serde(default)]
    from: Option<Saved>,
}

async fn suggest(State(s): State<App>, u: AuthUser, Json(a): Json<Ask>) -> ApiResult<Json<Suggestion>> {
    u.require(Do::Projects)?;
    let _turn = tokio::time::timeout(Duration::from_secs(100), s.turn.acquire())
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "planner_busy", "Many plans are being made right now. Try again in a minute."))?
        .map_err(ApiError::internal)?;
    let t = std::time::Instant::now();
    let out = tokio::task::spawn_blocking(move || planner::suggest(&a.brief, a.seed, a.from.as_ref())).await.map_err(ApiError::internal)?.map_err(ApiError::validation)?;
    tracing::info!(choices = out.choices.len(), tried = out.tried, ms = t.elapsed().as_millis() as u64, "plans made");
    Ok(Json(out))
}

#[derive(Deserialize)]
struct Words {
    brief: Brief,
    words: String,
}

#[derive(Serialize)]
struct Understood {
    brief: Brief,
    /// What was changed, in words for the client.
    understood: Vec<String>,
    not_possible: Vec<String>,
}

/// "Bigger kitchen, no lift, pooja near the entrance" as settings.
async fn read(State(s): State<App>, u: AuthUser, Json(w): Json<Words>) -> ApiResult<Json<Understood>> {
    u.require(Do::Projects)?;
    let words = w.words.trim();
    if words.is_empty() || words.chars().count() > MAX_WORDS {
        return Err(ApiError::validation("Write what you would like, in up to 1500 letters."));
    }
    let claude = s
        .claude
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claude_not_connected", "Reading wishes in words needs a Claude API key. Add ANTHROPIC_API_KEY to backend/.env and restart the services."))?;
    let a = claude::read(claude, &w.brief, words).await?;
    let (brief, understood) = a.apply(&w.brief);
    if let Some(e) = brief.problem() {
        return Err(ApiError::validation(e));
    }
    Ok(Json(Understood { brief, understood, not_possible: a.not_possible }))
}
