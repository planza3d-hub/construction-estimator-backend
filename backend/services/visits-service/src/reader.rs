//! Claude looks at pictures from the way through the house and says which room
//! begins where, so nobody has to mark the rooms by hand.

use anthropic::types::beta::messages::{
    BetaBase64ImageSourceMediaType as Media, BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaMessageParam, BetaOutputConfig, BetaStopReason, MessageCreateParams,
};
use axum::http::StatusCode;
use base64::Engine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

use crate::{App, files, wrong};

const MODEL: &str = "claude-opus-5-6";
const TASK: &str = "\
You see pictures taken one after another on a walk through one home, each with its number. Say which rooms the walk passes, in order. \
A room begins at the picture where the camera is in it, not where it is seen through a door. The same room visited twice is listed twice with the same name. \
Names: short and usual in India, such as Entrance, Living room, Dining, Kitchen, Utility, Balcony, Pooja room, Master bedroom, Bedroom 2, Bathroom, Attached bathroom, Terrace, Staircase, Outside. Use the same name only for the same room. \
best: the number of the picture that shows this room best. note: one short, true sentence for a visitor about what is there to see (materials, light, furniture, storage); no selling words, nothing you cannot see. \
about: two or three plain sentences about the whole home, only what the pictures show. Never state a size, price, brand or place.";

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Room {
    pub name: String,
    /// First picture in this room.
    pub from: usize,
    /// Last picture in this room.
    pub to: usize,
    pub best: usize,
    pub note: String,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct House {
    pub rooms: Vec<Room>,
    pub about: String,
}

pub async fn look(s: &App, scan: Uuid) -> ApiResult<House> {
    let c = s.claude.as_ref().ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claude_key", "Naming rooms needs a Claude API key in backend/.env."))?;
    let (home, result): (Uuid, Option<Value>) = sqlx::query_as("SELECT home_id, result FROM vst_scans WHERE id = $1").bind(scan).fetch_one(&s.db).await.map_err(wrong)?;
    let stills = result.as_ref().and_then(|r| r["stills"].as_array()).cloned().unwrap_or_default();
    if stills.is_empty() {
        return Err(ApiError::validation("There are no pictures of this home yet."));
    }
    let mut content = Vec::new();
    for (i, st) in stills.iter().enumerate() {
        let Some(name) = st["file"].as_str() else { continue };
        let bytes = tokio::fs::read(files::folder(s, home, scan).join(crate::rules::file_name(name)?)).await.map_err(ApiError::internal)?;
        content.push(BetaContentBlockParam::text(format!("Picture {i}:")));
        content.push(BetaImageBlockParam::from_base64(base64::engine::general_purpose::STANDARD.encode(bytes), Media::Jpeg).into());
    }
    let p = MessageCreateParams::new(MODEL, [BetaMessageParam::user(content)], 8000)
        .system(TASK.to_string())
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium))
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    let failed = |e: String| {
        tracing::error!(error = e, "Claude could not name the rooms");
        ApiError::new(StatusCode::BAD_GATEWAY, "claude_failed", "The rooms could not be named. You can try again or name them yourself.")
    };
    let r = c.beta().messages().parse::<House>(p).await.map_err(|e| failed(e.to_string()))?;
    if matches!(r.message.stop_reason, Some(BetaStopReason::Refusal | BetaStopReason::MaxTokens)) {
        return Err(failed("stopped".into()));
    }
    let mut h = r.parsed_output.map_err(|e| failed(e.to_string()))?;
    sound(&mut h, stills.len());
    Ok(h)
}

/// Rooms point at pictures that exist and follow each other.
fn sound(h: &mut House, n: usize) {
    h.rooms.retain(|r| r.from < n && r.from <= r.to && !r.name.trim().is_empty());
    h.rooms.sort_by_key(|r| r.from);
    for r in &mut h.rooms {
        r.to = r.to.min(n - 1);
        r.best = r.best.clamp(r.from, r.to);
        r.name = r.name.trim().chars().take(40).collect();
        r.note = r.note.trim().chars().take(240).collect();
    }
}

/// Put the names in, unless somebody has already done it.
pub async fn fill(s: &App, scan: Uuid) -> ApiResult<()> {
    let named: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vst_homes h JOIN vst_scans c ON c.home_id = h.id, jsonb_array_elements(COALESCE(h.data->'rooms', '[]')) r WHERE c.id = $1 AND r->>'scan' = $2)").bind(scan).bind(scan.to_string()).fetch_one(&s.db).await.map_err(wrong)?;
    if named {
        return Ok(());
    }
    let h = look(s, scan).await?;
    let (home, result): (Uuid, Value) = sqlx::query_as("SELECT home_id, result FROM vst_scans WHERE id = $1").bind(scan).fetch_one(&s.db).await.map_err(wrong)?;
    let rooms: Vec<Value> = h.rooms.iter().map(|r| {
        let at = |i: usize| (result["stills"][i]["part"].clone(), result["stills"][i]["at"].clone());
        let (part, best) = at(r.best);
        json!({ "id": Uuid::new_v4().simple().to_string()[..10], "name": r.name, "note": r.note, "scan": scan, "part": part, "from": at(r.from).1, "to": at(r.to).1, "best": best, "still": result["stills"][r.best]["file"] })
    }).collect();
    sqlx::query("UPDATE vst_homes SET data = data || jsonb_build_object('rooms', COALESCE(data->'rooms', '[]') || $2::jsonb) || CASE WHEN COALESCE(data->>'about', '') = '' THEN jsonb_build_object('about', $3::text) ELSE '{}' END, updated_at = now() WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(COALESCE(data->'rooms', '[]')) r WHERE r->>'scan' = $4)")
        .bind(home).bind(json!(rooms)).bind(&h.about).bind(scan.to_string()).execute(&s.db).await.map_err(wrong)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rooms_stay_inside_the_pictures() {
        let r = |f, t, b| Room { name: " Kitchen ".into(), from: f, to: t, best: b, note: String::new() };
        let mut h = House { rooms: vec![r(5, 40, 99), r(0, 4, 2), r(12, 13, 12)], about: String::new() };
        sound(&mut h, 10);
        assert_eq!(h.rooms.iter().map(|r| (r.from, r.to, r.best)).collect::<Vec<_>>(), [(0, 4, 2), (5, 9, 9)]);
        assert_eq!(h.rooms[0].name, "Kitchen");
    }
}
