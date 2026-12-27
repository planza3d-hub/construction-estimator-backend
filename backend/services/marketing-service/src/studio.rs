//! Pictures and videos for social media: the photos, the designs and the posts.
//! The web app draws the designs; here they are kept, written by Claude,
//! filled with AI photos, film clips and voices, and queued for posting.

use anthropic::Client;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::{get, post}};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use uuid::Uuid;

use crate::accounts::{self, ready};
use crate::director::{self, Change, Job, Photo, Plan};
use crate::rules::{self, india};
use crate::{App, about_company, art, audit, settings, vault, writer, wrong};

pub fn routes() -> Router<App> {
    let p = |x: &str| format!("/api/v1/marketing/studio/{x}");
    Router::new()
        .route(&p("media"), get(media_list).post(add_media))
        .route(&p("media/{id}"), get(media).delete(delete_media))
        .route(&p("media/{id}/small"), post(add_small))
        .route(&p("pieces"), get(pieces).post(save_piece))
        .route(&p("pieces/{id}"), get(piece).delete(delete_piece))
        .route(&p("pieces/{id}/cover"), get(cover))
        .route(&p("plan"), post(plan))
        .route(&p("compose"), post(compose))
        .route(&p("change"), post(change))
        .route(&p("translate"), post(translate))
        .route(&p("ideas"), post(ideas))
        .route(&p("review"), post(review))
        .route(&p("picture"), post(ai_picture))
        .route(&p("clip"), post(ai_clip))
        .route(&p("voice"), post(ai_voice))
        .route(&p("targets"), get(targets))
        .route(&p("posts"), get(posts).post(add_post))
        .route(&p("posts/{id}"), axum::routing::patch(move_post).delete(stop_post))
}

// ── photos, clips and voices ──


/// What the bytes really are; names and headers can say anything.
fn sniff(b: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(match b {
        [0xFF, 0xD8, 0xFF, ..] => ("image", "image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => ("image", "image/png"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ("image", "image/webp"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => ("audio", "audio/wav"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => ("video", "video/mp4"),
        _ => return None,
    })
}

pub struct New<'a> {
    pub origin: &'a str,
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub small: Option<&'a [u8]>,
    pub size: (i32, i32),
    pub seconds: Option<f64>,
    pub prompt: Option<&'a str>,
    pub by: &'a str,
}

async fn keep(s: &App, n: New<'_>) -> ApiResult<Uuid> {
    let (kind, mime) = sniff(n.bytes).ok_or_else(|| ApiError::validation("Use a JPG, PNG or WebP photo, or an MP4 video."))?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO mkt_media (id, kind, origin, name, mime, data, small, width, height, seconds, prompt, hook_key, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)")
        .bind(id)
        .bind(kind)
        .bind(n.origin)
        .bind(n.name.chars().take(120).collect::<String>())
        .bind(mime)
        .bind(n.bytes)
        .bind(n.small)
        .bind(n.size.0)
        .bind(n.size.1)
        .bind(n.seconds)
        .bind(n.prompt)
        .bind(vault::random_word())
        .bind(n.by)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    Ok(id)
}

async fn media_list(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar("SELECT COALESCE(jsonb_agg(to_jsonb(m) ORDER BY created_at DESC), '[]') FROM (SELECT id, kind, origin, name, width, height, seconds, status, error, prompt, created_at FROM mkt_media WHERE origin NOT IN ('made', 'logo') AND kind <> 'audio' ORDER BY created_at DESC LIMIT 300) m")
        .fetch_one(&s.db)
        .await
        .map_err(wrong)?;
    Ok(Json(v))
}

/// `file`, and for photos `small`: the same at most 1024 px wide, as JPEG.
async fn add_media(State(s): State<App>, u: AuthUser, mut mp: Multipart) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let (mut file, mut small, mut name) = (vec![], None, String::new());
    let (mut w, mut h, mut seconds, mut origin) = (0i32, 0i32, None, "upload");
    while let Some(f) = mp.next_field().await? {
        match f.name().unwrap_or_default() {
            "file" => {
                name = f.file_name().unwrap_or("").to_string();
                file = f.bytes().await?.to_vec();
            }
            "small" => small = Some(f.bytes().await?.to_vec()),
            "width" => w = f.text().await?.parse().unwrap_or(0),
            "height" => h = f.text().await?.parse().unwrap_or(0),
            "seconds" => seconds = f.text().await?.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0),
            "origin" => {
                origin = match f.text().await?.as_str() {
                    "made" => "made",
                    "logo" => "logo",
                    _ => "upload",
                }
            }
            _ => {}
        }
    }
    if small.as_deref().is_some_and(|b| b.len() > 1024 * 1024 || sniff(b).is_none_or(|k| k.1 != "image/jpeg")) {
        return Err(ApiError::validation("The small copy of the photo is not a JPEG."));
    }
    if file.len() > service_kit::max_upload_bytes().map_err(ApiError::internal)? {
        return Err(ApiError::validation("The file is too large."));
    }
    let id = keep(&s, New { origin, name: &name, bytes: &file, small: small.as_deref(), size: (w.clamp(0, 20000), h.clamp(0, 20000)), seconds, prompt: None, by: &u.name }).await?;
    Ok(Json(one_media(&s, id).await?))
}

#[derive(Deserialize)]
struct Small {
    /// base64 JPEG
    small: String,
    width: i32,
    height: i32,
}

/// Only for what an AI made; uploads bring theirs along.
async fn add_small(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Small>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let small = STANDARD.decode(&b.small).ok().filter(|c| c.len() < 1024 * 1024 && sniff(c).is_some_and(|k| k.1 == "image/jpeg")).ok_or_else(|| ApiError::validation("The small copy of the photo is not a JPEG."))?;
    sqlx::query("UPDATE mkt_media SET small = $2, width = $3, height = $4 WHERE id = $1 AND origin = 'ai' AND small IS NULL").bind(id).bind(small).bind(b.width.clamp(0, 20000)).bind(b.height.clamp(0, 20000)).execute(&s.db).await.map_err(wrong)?;
    Ok(Json(one_media(&s, id).await?))
}

async fn one_media(s: &App, id: Uuid) -> ApiResult<Value> {
    sqlx::query_scalar("SELECT to_jsonb(m) FROM (SELECT id, kind, origin, name, width, height, seconds, status, error, prompt, created_at FROM mkt_media WHERE id = $1) m").bind(id).fetch_optional(&s.db).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("photo"))
}

#[derive(Deserialize)]
struct Size {
    #[serde(default)]
    small: bool,
    #[serde(default)]
    info: bool,
}

fn bytes(mime: &str, data: Vec<u8>, cache: &str) -> Response {
    ([(header::CONTENT_TYPE, mime.to_string()), (header::CACHE_CONTROL, cache.to_string()), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into())], data).into_response()
}

async fn media(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Query(q): Query<Size>) -> ApiResult<Response> {
    u.require(Do::SeeMarketing)?;
    if q.info {
        return Ok(Json(one_media(&s, id).await?).into_response());
    }
    let row: Option<(String, Option<Vec<u8>>, bool)> =
        sqlx::query_as("SELECT mime, CASE WHEN $2 AND small IS NOT NULL THEN small ELSE data END, $2 AND small IS NOT NULL FROM mkt_media WHERE id = $1").bind(id).bind(q.small).fetch_optional(&s.db).await.map_err(wrong)?;
    let (mime, Some(data), small) = row.ok_or_else(|| ApiError::not_found("photo"))? else { return Err(ApiError::not_found("photo")) };
    Ok(bytes(if small { "image/jpeg" } else { &mime }, data, "private, max-age=86400"))
}

/// Instagram fetches a photo itself, from an address with an unguessable key.
/// Only while a post with it is open.
pub async fn public_media(State(s): State<App>, Path((id, key)): Path<(Uuid, String)>) -> ApiResult<Response> {
    let row: Option<(String, Option<Vec<u8>>, String)> =
        sqlx::query_as("SELECT mime, data, hook_key FROM mkt_media WHERE id = $1 AND kind = 'image' AND EXISTS (SELECT 1 FROM mkt_posts WHERE mkt_media.id = ANY(media) AND status IN ('waiting', 'posting'))").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    match row {
        Some((mime, Some(data), want)) if vault::same(key.trim_end_matches(".jpg"), &want) => Ok(bytes(&mime, data, "no-store")),
        _ => Err(ApiError::not_found("photo")),
    }
}

async fn delete_media(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let used: Option<String> = sqlx::query_scalar("SELECT name FROM mkt_pieces WHERE position($1 in data::text) > 0 LIMIT 1").bind(id.to_string()).fetch_optional(&s.db).await.map_err(wrong)?;
    if let Some(n) = used {
        return Err(ApiError::validation(format!("The design \"{n}\" uses this photo. Change or delete that design first.")));
    }
    sqlx::query("DELETE FROM mkt_media WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

// ── designs ──

async fn pieces(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'name', name, 'kind', kind, 'language', data->>'language', 'format', data->>'format', 'created_by', created_by, 'updated_at', updated_at, \
           'posted', (SELECT count(*) FROM mkt_posts p WHERE p.piece_id = x.id AND p.status = 'posted')) ORDER BY updated_at DESC), '[]') FROM (SELECT * FROM mkt_pieces ORDER BY updated_at DESC LIMIT 200) x",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(v))
}

async fn piece(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Option<Value> = sqlx::query_scalar("SELECT data || jsonb_build_object('id', id, 'name', name, 'kind', kind) FROM mkt_pieces WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    v.map(Json).ok_or_else(|| ApiError::not_found("design"))
}

async fn cover(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    u.require(Do::SeeMarketing)?;
    let b: Option<Option<Vec<u8>>> = sqlx::query_scalar("SELECT cover FROM mkt_pieces WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    b.flatten().map(|b| bytes("image/jpeg", b, "private, max-age=86400")).ok_or_else(|| ApiError::not_found("picture"))
}

#[derive(Deserialize)]
struct Draft {
    id: Uuid,
    name: String,
    kind: String,
    data: Value,
    /// base64 JPEG
    #[serde(default)]
    cover: String,
}

async fn save_piece(State(s): State<App>, u: AuthUser, Json(b): Json<Draft>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    if !matches!(b.kind.as_str(), "image" | "carousel" | "video") || !b.data["scenes"].is_array() || b.data.to_string().len() > 200_000 {
        return Err(ApiError::validation("This design cannot be saved."));
    }
    let cover = STANDARD.decode(&b.cover).ok().filter(|c| c.len() < 400_000 && sniff(c).is_some_and(|k| k.1 == "image/jpeg"));
    let name: String = b.name.trim().chars().take(80).collect();
    sqlx::query(
        "INSERT INTO mkt_pieces (id, name, kind, data, cover, created_by) VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (id) DO UPDATE SET name = $2, kind = $3, data = $4, cover = COALESCE($5, mkt_pieces.cover), updated_at = now()",
    )
    .bind(b.id)
    .bind(if name.is_empty() { "New design" } else { &name })
    .bind(&b.kind)
    .bind(&b.data)
    .bind(cover)
    .bind(&u.name)
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

/// What was posted stays on the networks and in the list of posts.
async fn delete_piece(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let open: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mkt_posts WHERE piece_id = $1 AND status IN ('waiting', 'posting'))").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if open {
        return Err(ApiError::validation("A post with this design is planned. Cancel it under Posts first."));
    }
    sqlx::query("DELETE FROM mkt_pieces WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Claude ──

#[derive(Deserialize)]
struct Choice {
    media: Option<Uuid>,
    #[serde(default)]
    about: String,
    /// A ready-made photo as base64 JPEG, when its look matters.
    #[serde(default)]
    jpeg: String,
}

#[derive(Deserialize)]
struct Ask {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    format: String,
    language: String,
    #[serde(default)]
    wish: String,
    #[serde(default)]
    photos: Vec<Choice>,
    /// The design that is open.
    #[serde(default)]
    now: Option<Change>,
    /// The scene the user looks at.
    #[serde(default)]
    scene: Option<usize>,
    /// Finished pages as base64 JPEG, for the check; for a change the page the user sees.
    #[serde(default)]
    pages: Vec<String>,
    /// Their words; for a composition the facts about colours and sender.
    #[serde(default)]
    words: String,
    /// What the web app measured in the drawn design.
    #[serde(default)]
    faults: String,
    /// Compose only these scenes.
    #[serde(default)]
    only: Vec<usize>,
}

const MAX_PHOTOS: usize = 24;

impl Ask {
    fn check(&self, wish_needed: bool) -> ApiResult<()> {
        if !rules::LANGUAGES.contains(&self.language.as_str()) {
            return Err(ApiError::validation("Choose a language from the list."));
        }
        if wish_needed && self.wish.trim().chars().count() < 3 {
            return Err(ApiError::validation("Say in a few words what you would like."));
        }
        if self.wish.chars().count() > 2000 || self.photos.len() > MAX_PHOTOS || self.words.len() + self.faults.len() > 20_000 {
            return Err(ApiError::validation("This is too much at once. Use a shorter text or fewer photos."));
        }
        Ok(())
    }

    fn job<'a>(&'a self, company: &'a str, today: &'a str) -> Job<'a> {
        Job { kind: &self.kind, format: &self.format, language: &self.language, company, today, wish: self.wish.trim() }
    }

    async fn photos(&self, s: &App) -> ApiResult<Vec<Photo>> {
        let mut out = vec![];
        for c in &self.photos {
            let about: String = c.about.chars().take(300).collect();
            out.push(match c.media {
                None => Photo { about: format!("READY-MADE photo, described: {about}"), jpeg: jpeg(&c.jpeg) },
                Some(id) => {
                    let row: Option<(String, Option<Vec<u8>>)> = sqlx::query_as("SELECT origin, small FROM mkt_media WHERE id = $1 AND kind = 'image'").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
                    let (origin, small) = row.ok_or_else(|| ApiError::validation("One of the photos was deleted. Choose the photos again."))?;
                    Photo { about: if origin == "ai" { "an AI photo".into() } else { "the company's own photo".into() }, jpeg: small }
                }
            });
        }
        Ok(out)
    }
}

fn jpeg(b64: &str) -> Option<Vec<u8>> {
    STANDARD.decode(b64).ok().filter(|p| sniff(p).is_some_and(|k| k.1 == "image/jpeg"))
}

fn today() -> String {
    Utc::now().with_timezone(&india()).format("%A, %-d %B %Y").to_string()
}

/// Everything a request to Claude needs, after the checks.
async fn prepare<'a>(s: &'a App, u: &AuthUser, b: &Ask, wish: bool) -> ApiResult<(&'a Client, String, String)> {
    u.require(Do::Marketing)?;
    b.check(wish)?;
    Ok((writer(s)?, about_company(&settings(s).await?), today()))
}

async fn plan(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<Plan>> {
    let (c, company, day) = prepare(&s, &u, &b, true).await?;
    Ok(Json(director::plan(c, &b.job(&company, &day), &b.photos(&s).await?).await?))
}

/// The free design of one version. With `pages`: the next round, after looking at them.
async fn compose(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<art::Art>> {
    let (c, _, day) = prepare(&s, &u, &b, false).await?;
    let now = b.now.as_ref().ok_or_else(|| ApiError::bad_request("the design is missing"))?;
    let design = art::words(&now.version).map_err(ApiError::internal)?;
    let job = b.job("", &day);
    let only: Vec<usize> = b.only.iter().copied().filter(|i| *i < now.version.scenes.len()).collect();
    let v = art::Canvas { job: &job, design: &design, facts: &b.words, scenes: now.version.scenes.len(), only: &only };
    let (photos, pages) = (b.photos(&s).await?, b.pages.iter().take(8).filter_map(|p| jpeg(p)).collect::<Vec<_>>());
    Ok(Json(if pages.is_empty() { art::compose(c, &v, &photos).await? } else { art::improve(c, &v, &photos, &pages, &b.faults).await? }))
}

async fn change(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<Change>> {
    let (c, company, day) = prepare(&s, &u, &b, true).await?;
    let now = b.now.as_ref().ok_or_else(|| ApiError::bad_request("the design is missing"))?;
    let now = serde_json::to_string(now).map_err(ApiError::internal)?;
    let seen = b.pages.first().and_then(|p| jpeg(p));
    Ok(Json(director::change(c, &b.job(&company, &day), &now, &b.photos(&s).await?, b.scene, seen.as_deref()).await?))
}

async fn translate(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<Change>> {
    let (c, company, day) = prepare(&s, &u, &b, false).await?;
    let now = b.now.as_ref().ok_or_else(|| ApiError::bad_request("the design is missing"))?;
    Ok(Json(director::translate(c, &b.job(&company, &day), now).await?))
}

async fn ideas(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<director::Ideas>> {
    let (c, company, day) = prepare(&s, &u, &b, false).await?;
    Ok(Json(director::ideas(c, &b.job(&company, &day)).await?))
}

async fn review(State(s): State<App>, u: AuthUser, Json(b): Json<Ask>) -> ApiResult<Json<director::Review>> {
    let (c, company, day) = prepare(&s, &u, &b, false).await?;
    let pages: Vec<Vec<u8>> = b.pages.iter().take(8).filter_map(|p| jpeg(p)).collect();
    if pages.is_empty() {
        return Err(ApiError::bad_request("the pictures are missing"));
    }
    Ok(Json(director::review(c, &b.job(&company, &day), &b.words, &pages).await?))
}

// ── AI photos, clips and voices ──

fn not_connected(what: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "not_connected", format!("{what} are not connected yet. An admin can do it under Marketing, Set up."))
}

#[derive(Deserialize)]
struct Wanted {
    prompt: String,
    format: String,
    /// Start from this photo: improve it, or bring it to life.
    #[serde(default)]
    base: Option<Uuid>,
    #[serde(default)]
    seconds: f64,
}

async fn base_photo(s: &App, id: Option<Uuid>) -> ApiResult<Option<(String, Vec<u8>)>> {
    let Some(id) = id else { return Ok(None) };
    let row: Option<(String, Option<Vec<u8>>)> = sqlx::query_as("SELECT mime, data FROM mkt_media WHERE id = $1 AND kind = 'image'").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    match row {
        Some((mime, Some(data))) => Ok(Some((mime, data))),
        _ => Err(ApiError::validation("This photo was deleted. Choose another one.")),
    }
}

/// One photo from Google's picture model. Costs the company money at Google.
/// The browser sends the small copy afterwards (`media/{id}/small`).
async fn ai_picture(State(s): State<App>, u: AuthUser, Json(b): Json<Wanted>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let prompt = prompt(&b)?;
    let a = ready(&s, "pictures").await.ok_or_else(|| not_connected("AI photos"))?;
    let base = base_photo(&s, b.base).await?;
    let ask = if base.is_some() {
        format!("Edit this photo: {prompt}. Keep the building, its proportions and everything else exactly as they are. Photorealistic. Add no text, letters, logos or watermarks.")
    } else {
        format!("{prompt}. Photorealistic professional architecture photograph, natural light, straight verticals, believable materials and proportions. No text, letters, logos or watermarks anywhere.")
    };
    let shape = match b.format.as_str() {
        "story" => "9:16",
        "portrait" => "3:4",
        "wide" => "16:9",
        _ => "1:1",
    };
    let data = s.remote.ai_picture(a.key("api_key"), &ask, shape, base).await?;
    if sniff(&data).is_none_or(|k| k.0 != "image") {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "picture_unreadable", "Google's answer was not a photo. Please try again."));
    }
    let id = keep(&s, New { origin: "ai", name: "AI photo", bytes: &data, small: None, size: (0, 0), seconds: None, prompt: Some(&prompt), by: &u.name }).await?;
    audit(&s, &u, "create", "ai_picture", &id.to_string(), Value::Null).await;
    Ok(Json(one_media(&s, id).await?))
}

fn prompt(b: &Wanted) -> ApiResult<String> {
    let p = b.prompt.trim().trim_end_matches('.').to_string();
    if !(3..=1500).contains(&p.chars().count()) { Err(ApiError::validation("Describe the photo in a few words.")) } else { Ok(p) }
}

/// A film clip takes minutes, so it is made in the background; the list of
/// photos shows when it is ready.
async fn ai_clip(State(s): State<App>, u: AuthUser, Json(b): Json<Wanted>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let prompt = prompt(&b)?;
    let a = ready(&s, "pictures").await.ok_or_else(|| not_connected("AI film clips"))?;
    let base = base_photo(&s, b.base).await?;
    let running: i64 = sqlx::query_scalar("SELECT count(*) FROM mkt_media WHERE status = 'making'").fetch_one(&s.db).await.map_err(wrong)?;
    if running >= 4 {
        return Err(ApiError::validation("Four clips are being made already. Wait until one is ready."));
    }
    let seconds = if b.seconds.is_finite() { b.seconds.clamp(3.0, 10.0).ceil() as u8 } else { 5 };
    let wide = matches!(b.format.as_str(), "wide");
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO mkt_media (id, kind, origin, name, status, prompt, seconds, hook_key, created_by) VALUES ($1, 'video', 'ai', 'AI clip', 'making', $2, $3, $4, $5)")
        .bind(id)
        .bind(&prompt)
        .bind(f64::from(seconds))
        .bind(vault::random_word())
        .bind(&u.name)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    audit(&s, &u, "create", "ai_clip", &id.to_string(), json!({ "seconds": seconds })).await;
    let (app, key) = (s.clone(), a.key("api_key").to_string());
    tokio::spawn(async move {
        let ask = format!("{prompt}. Smooth slow professional camera movement, photorealistic, straight verticals, the building and its materials do not change. No text, no logos, no people talking, no music.");
        let made = app.remote.ai_clip(&key, &ask, if wide { "16:9" } else { "9:16" }, seconds, base).await;
        let r = match made {
            Ok(d) if sniff(&d).is_some_and(|k| k.0 == "video") => sqlx::query("UPDATE mkt_media SET status = 'ready', mime = 'video/mp4', data = $2 WHERE id = $1").bind(id).bind(d).execute(&app.db).await,
            other => {
                let why = other.err().map(|f| f.text).unwrap_or_else(|| "Google's answer was not a video. Please try again.".into());
                sqlx::query("UPDATE mkt_media SET status = 'failed', error = $2 WHERE id = $1").bind(id).bind(why).execute(&app.db).await
            }
        };
        if let Err(e) = r {
            tracing::error!(error = %e, "clip was not saved");
        }
    });
    Ok(Json(one_media(&s, id).await?))
}

#[derive(Deserialize)]
struct Speak {
    text: String,
    language: String,
    speaker: String,
}

pub const SPEAKERS: [&str; 8] = ["priya", "kavitha", "ritu", "shreya", "shubh", "rahul", "vijay", "aditya"];

async fn ai_voice(State(s): State<App>, u: AuthUser, Json(b): Json<Speak>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let text = b.text.trim();
    if text.is_empty() || text.chars().count() > 600 {
        return Err(ApiError::validation("The spoken text must have 1 to 600 characters."));
    }
    let code = match rules::LANGUAGES.iter().position(|l| *l == b.language) {
        Some(i) => ["hi-IN", "en-IN", "kn-IN", "ta-IN", "te-IN", "ml-IN", "mr-IN", "gu-IN", "bn-IN", "pa-IN", "od-IN", ""][i],
        None => "",
    };
    if code.is_empty() {
        return Err(ApiError::validation(format!("Sarvam has no voice for {} yet. The video works without a voice.", b.language)));
    }
    if !SPEAKERS.contains(&b.speaker.as_str()) {
        return Err(ApiError::validation("Choose a voice from the list."));
    }
    let a = ready(&s, "voice").await.ok_or_else(|| not_connected("Voices"))?;
    let data = s.remote.speak(a.key("api_key"), text, code, &b.speaker).await?;
    let id = keep(&s, New { origin: "ai", name: "Voice", bytes: &data, small: None, size: (0, 0), seconds: None, prompt: Some(text), by: &u.name }).await?;
    Ok(Json(json!({ "id": id })))
}

// ── posting ──

/// The accounts a post can go to, and why one is missing.
async fn targets(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let tool = |a: Option<accounts::Account>| a.is_some();
    let mut out = json!({
        "facebook": Value::Null, "instagram": Value::Null, "youtube": Value::Null,
        "public": s.public.is_some(), "writer": s.claude.is_some(), "speakers": SPEAKERS,
        "pictures": tool(ready(&s, "pictures").await), "voice": tool(ready(&s, "voice").await),
    });
    if let Some(a) = ready(&s, "meta").await.filter(|a| !a.get("page_id").is_empty()) {
        out["facebook"] = json!(a.get("page_name"));
        match s.remote.instagram(a.key("token"), a.get("page_id")).await {
            Ok(Some((_, name))) => out["instagram"] = json!(name),
            Ok(None) => out["instagram_note"] = json!("No Instagram business account is linked to your Facebook page."),
            Err(f) => out["instagram_note"] = json!(f.text),
        }
    }
    if let Some(a) = ready(&s, "youtube").await {
        out["youtube"] = json!(a.get("channel"));
    }
    Ok(Json(out))
}

async fn posts(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'piece_id', piece_id, 'channel', channel, 'form', form, 'title', title, 'caption', caption, 'due_at', due_at, 'status', status, 'error', error, 'link', link, \
           'created_by', created_by, 'posted_at', posted_at, 'name', (SELECT name FROM mkt_pieces p WHERE p.id = x.piece_id)) ORDER BY due_at DESC), '[]') FROM (SELECT * FROM mkt_posts WHERE status <> 'cancelled' ORDER BY due_at DESC LIMIT 300) x",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewPost {
    piece: Option<Uuid>,
    channel: String,
    form: String,
    #[serde(default)]
    media: Vec<Uuid>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    caption: String,
    #[serde(default)]
    alt_text: String,
    #[serde(default)]
    ai: bool,
    /// Empty: now.
    at: Option<DateTime<Utc>>,
}

/// None: the network takes it. Otherwise the reason for the user.
pub fn post_problem(channel: &str, form: &str, kinds: &[(String, i32, i32, Option<f64>)], title: &str, caption: &str) -> Option<&'static str> {
    let images = kinds.iter().filter(|k| k.0 == "image").count();
    let video = kinds.len() == 1 && kinds[0].0 == "video";
    let fits = match form {
        "text" => channel == "facebook" && kinds.is_empty(),
        "photo" => channel != "youtube" && images == 1 && kinds.len() == 1,
        "carousel" => channel != "youtube" && (2..=10).contains(&images) && images == kinds.len(),
        "story" => channel == "instagram" && (video || (images == 1 && kinds.len() == 1)),
        "video" => video,
        _ => false,
    };
    if !fits {
        return Some("This network does not take this kind of post.");
    }
    let long = caption.chars().count();
    if form == "text" && caption.trim().is_empty() {
        return Some("Write the text of the post first.");
    }
    if channel == "instagram" && (long > 2200 || caption.matches('#').count() > 30) {
        return Some("Instagram takes at most 2,200 characters and 30 hashtags.");
    }
    if channel == "youtube" && (title.trim().is_empty() || title.chars().count() > 100 || caption.len() > 5000 || title.contains(['<', '>']) || caption.contains(['<', '>'])) {
        return Some("YouTube needs a title of at most 100 characters and a text of at most 5,000, both without < and >.");
    }
    if long > 20_000 {
        return Some("The text is too long.");
    }
    if video {
        let (w, h, secs) = (kinds[0].1, kinds[0].2, kinds[0].3.unwrap_or(0.0));
        if channel == "facebook" && (w * 16 != h * 9 || !(3.0..=90.0).contains(&secs)) {
            return Some("Facebook takes reels in the tall 9:16 shape, 3 to 90 seconds long.");
        }
        if form == "story" && !(3.0..=60.0).contains(&secs) {
            return Some("A story video has 3 to 60 seconds.");
        }
        if channel == "instagram" && secs < 3.0 {
            return Some("A reel needs at least 3 seconds.");
        }
    }
    None
}

async fn add_post(State(s): State<App>, u: AuthUser, Json(b): Json<NewPost>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let mut kinds = vec![];
    for id in &b.media {
        let row: Option<(String, i32, i32, Option<f64>, String)> = sqlx::query_as("SELECT kind, width, height, seconds, mime FROM mkt_media WHERE id = $1 AND origin = 'made' AND data IS NOT NULL").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
        let (k, w, h, sec, mime) = row.ok_or_else(|| ApiError::validation("The finished picture is missing. Please try again."))?;
        if !matches!(mime.as_str(), "image/jpeg" | "video/mp4") {
            return Err(ApiError::validation("Posts need JPG pictures or MP4 videos."));
        }
        kinds.push((k, w, h, sec));
    }
    if let Some(p) = post_problem(&b.channel, &b.form, &kinds, &b.title, &b.caption) {
        return Err(ApiError::validation(p));
    }
    let provider = if b.channel == "youtube" { "youtube" } else { "meta" };
    ready(&s, provider).await.ok_or_else(|| ApiError::validation("Connect this account first, under Set up."))?;
    if b.channel == "instagram" && kinds.iter().any(|k| k.0 == "image") && s.public.is_none() {
        return Err(ApiError::validation("Instagram fetches photos from a public internet address, and this server has none yet. Download the picture and post it from your phone."));
    }
    let at = b.at.unwrap_or_else(Utc::now);
    if at < Utc::now() - Duration::minutes(5) || at > Utc::now() + Duration::days(180) {
        return Err(ApiError::validation("Choose a time from now up to six months ahead."));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO mkt_posts (id, piece_id, channel, form, media, title, caption, alt_text, ai, due_at, created_by) VALUES ($1, (SELECT id FROM mkt_pieces WHERE id = $2), $3, $4, $5, $6, $7, $8, $9, $10, $11)")
        .bind(id)
        .bind(b.piece)
        .bind(&b.channel)
        .bind(&b.form)
        .bind(&b.media)
        .bind(b.title.trim())
        .bind(b.caption.trim())
        .bind(b.alt_text.trim().chars().take(900).collect::<String>())
        .bind(b.ai)
        .bind(at)
        .bind(&u.name)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    audit(&s, &u, "post", &b.channel, &id.to_string(), json!({ "form": b.form, "at": at })).await;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
struct Later {
    at: Option<DateTime<Utc>>,
}

/// Another time, or once more after a failure. After "unsure" only a person
/// can know that the post did not appear, so this is how they say it.
async fn move_post(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Later>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let at = b.at.unwrap_or_else(Utc::now).max(Utc::now());
    let n = sqlx::query("UPDATE mkt_posts SET due_at = $2, status = 'waiting', tries = 0, last_step = FALSE, error = NULL, updated_at = now() WHERE id = $1 AND status IN ('waiting', 'failed', 'unsure')").bind(id).bind(at).execute(&s.db).await.map_err(wrong)?.rows_affected();
    if n == 0 { Err(ApiError::validation("This post is on its way or already out.")) } else { Ok(StatusCode::NO_CONTENT) }
}

async fn stop_post(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let n = sqlx::query("UPDATE mkt_posts SET status = 'cancelled', updated_at = now() WHERE id = $1 AND status IN ('waiting', 'failed', 'unsure')").bind(id).execute(&s.db).await.map_err(wrong)?.rows_affected();
    if n == 0 { Err(ApiError::validation("This post is on its way or already out. Delete it on the network itself.")) } else { Ok(StatusCode::NO_CONTENT) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_files_by_their_bytes() {
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0rest"), Some(("image", "image/jpeg")));
        assert_eq!(sniff(b"RIFF1234WAVEfmt "), Some(("audio", "audio/wav")));
        assert_eq!(sniff(b"\0\0\0\x18ftypisom"), Some(("video", "video/mp4")));
        assert_eq!(sniff(b"<svg onload=x>"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn networks_take_only_what_fits() {
        let img = |n| vec![("image".to_string(), 1080, 1080, None); n];
        let vid = |w, h, s| vec![("video".to_string(), w, h, Some(s))];
        let ok = |c, f, k: &[_]| post_problem(c, f, k, "Title", "Text").is_none();
        assert!(ok("facebook", "photo", &img(1)) && ok("instagram", "carousel", &img(5)) && ok("facebook", "text", &[]));
        assert!(!ok("instagram", "text", &[]) && !ok("youtube", "photo", &img(1)) && !ok("instagram", "carousel", &img(1)) && !ok("instagram", "carousel", &img(11)));
        assert!(ok("facebook", "video", &vid(1080, 1920, 20.0)) && !ok("facebook", "video", &vid(1080, 1080, 20.0)) && !ok("facebook", "video", &vid(1080, 1920, 95.0)));
        assert!(ok("instagram", "story", &vid(1080, 1920, 60.0)) && !ok("instagram", "story", &vid(1080, 1920, 61.0)));
        assert!(post_problem("youtube", "video", &vid(1080, 1920, 20.0), "", "x").is_some());
        assert!(post_problem("instagram", "photo", &img(1), "", &"#a ".repeat(31)).is_some());
        assert!(post_problem("instagram", "photo", &img(1), "", &"ಕ".repeat(2200)).is_none());
    }
}
