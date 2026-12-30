//! Trends service – reads what design magazines publish, measures which
//! colours, materials, styles and countries they write about, and offers
//! photos of real homes with their source. It has no tables: what it knows is
//! two files, which can be deleted at any time and are then collected again.

mod collect;
mod eye;
mod feeds;
mod looks;
mod photos;
mod pulse;
mod robots;
mod topics;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use collect::Wall;
use feeds::{SOURCES, Visit};
use futures::{StreamExt, stream};
use looks::Ask;
use pulse::Article;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Keys, WithKeys, env_or};
use tokio::sync::{Mutex, RwLock};

/// Hours between two rounds, and between two looks for photos.
const EVERY: i64 = 6;
const WALL_EVERY: i64 = 24;
/// Days an article counts; two months are compared at most.
const KEEP: i64 = 120;
/// Minutes before "Read now" asks the magazines again.
const PAUSE: i64 = 15;

#[derive(Default, Serialize, Deserialize)]
struct Known {
    articles: Vec<Article>,
    visits: HashMap<String, Visit>,
    read_at: Option<DateTime<Utc>>,
}

struct Inner {
    keys: Keys,
    http: reqwest::Client,
    file: PathBuf,
    known: RwLock<Known>,
    /// Held during a round, so there is never more than one.
    round: Mutex<()>,
    pexels: Option<(String, String)>,
    wall: RwLock<Wall>,
    wall_file: PathBuf,
    /// Photos are recognised (TRENDS_VISION=off for a very small server).
    vision: bool,
    /// Only one round of photos at a time.
    hanging: Mutex<()>,
}

#[derive(Clone)]
struct App(Arc<Inner>);

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.0.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let folder = PathBuf::from(env_or("STORAGE_DIR", "./data/files")).join("trends");
    tokio::fs::create_dir_all(&folder).await?;
    let file = folder.join("known.json");
    let known = match tokio::fs::read(&file).await {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "what was collected cannot be read; starting again");
            Known::default()
        }),
        Err(_) => Known::default(),
    };
    let key = env_or("PEXELS_API_KEY", "");
    let pexels = (!key.is_empty()).then(|| (env_or("PEXELS_URL", "https://api.pexels.com"), key));
    let wall_file = folder.join("wall.json");
    let mut wall: Wall = tokio::fs::read(&wall_file).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    wall.sort();
    let app = App(Arc::new(Inner { keys, http: feeds::client()?, file, known: RwLock::new(known), round: Mutex::new(()), pexels, wall: RwLock::new(wall), wall_file, vision: env_or("TRENDS_VISION", "on") != "off", hanging: Mutex::new(()) }));

    let hanger = app.clone();
    tokio::spawn(async move {
        loop {
            let due = {
                let w = hanger.0.wall.read().await;
                w.more || w.read_at.is_none_or(|t| (Utc::now() - t).num_hours() >= WALL_EVERY)
            };
            if due {
                hanger.hang().await;
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });

    let worker = app.clone();
    tokio::spawn(async move {
        loop {
            let old = worker.0.known.read().await.read_at.is_none_or(|t| (Utc::now() - t).num_hours() >= EVERY);
            if old {
                worker.round().await;
            }
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });

    let router = Router::new().route("/api/v1/trends/pulse", get(read_pulse)).route("/api/v1/trends/looks", get(read_looks)).route("/api/v1/trends/looks/{id}/picture", get(picture)).route("/api/v1/trends/rooms", get(read_rooms)).route("/api/v1/trends/refresh", post(refresh)).with_state(app);
    service_kit::serve("trends", "TRENDS_PORT", 8112, router).await
}

/// Adds what is new; an article found in two feeds counts once.
fn merge(known: &mut Vec<Article>, new: Vec<Article>, now: DateTime<Utc>) {
    let mut seen: HashSet<String> = known.iter().map(|a| a.link.clone()).collect();
    known.extend(new.into_iter().filter(|a| seen.insert(a.link.clone())));
    known.retain(|a| (now - a.published).num_days() < KEEP);
}

impl App {
    async fn round(&self) {
        let Ok(_one) = self.0.round.try_lock() else { return };
        let first: HashSet<&str> = {
            let k = self.0.known.read().await;
            SOURCES.iter().map(|s| s.name).filter(|n| !k.visits.get(*n).is_some_and(|v| v.ok)).collect()
        };
        let http = &self.0.http;
        let mut answers = stream::iter(0..SOURCES.len())
            .map(|i| {
                let src = &SOURCES[i];
                let past = first.contains(src.name);
                async move { (src.name, feeds::read(http, src, past).await) }
            })
            .buffer_unordered(5);
        // each magazine counts as soon as it has answered
        while let Some((name, r)) = answers.next().await {
            let now = Utc::now();
            let mut k = self.0.known.write().await;
            let before = k.visits.get(name).cloned().unwrap_or_default();
            match r {
                Ok(list) => {
                    merge(&mut k.articles, list, now);
                    k.visits.insert(name.into(), Visit { at: Some(now), ok: true });
                }
                Err(e) => {
                    tracing::warn!(source = name, error = %e, "a magazine could not be read");
                    k.visits.insert(name.into(), Visit { ok: false, ..before });
                }
            }
        }
        let mut k = self.0.known.write().await;
        k.read_at = Some(Utc::now());
        tracing::info!(articles = k.articles.len(), "magazines read");
        if let Err(e) = save(&self.0.file, &*k).await {
            tracing::error!(error = %e, "what was collected could not be stored");
        }
    }

    async fn hang(&self) {
        let Ok(_one) = self.0.hanging.try_lock() else { return };
        let vision = if self.0.vision {
            let folder = self.0.wall_file.parent().unwrap_or(std::path::Path::new("."));
            eye::Vision::open(&self.0.http, folder).await.inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "photos are sorted by their captions for now")).ok()
        } else {
            None
        };
        collect::round(&self.0.http, self.0.pexels.as_ref(), vision, &self.0.wall, &self.0.wall_file).await;
    }

    /// Share of each topic in what is written, to put what is wanted first.
    async fn shares(&self, days: i64) -> HashMap<&'static str, f64> {
        let k = self.0.known.read().await;
        pulse::pulse(&k.articles, days, Utc::now()).topics.into_iter().map(|t| (t.id, t.share)).collect()
    }
}

/// Written beside and then renamed, so a stop in between loses nothing.
async fn save(file: &PathBuf, k: &impl Serialize) -> anyhow::Result<()> {
    let part = file.with_extension("part");
    tokio::fs::write(&part, serde_json::to_vec(k)?).await?;
    tokio::fs::rename(&part, file).await?;
    Ok(())
}

#[derive(Deserialize)]
struct Span {
    #[serde(default)]
    days: Option<i64>,
}

async fn read_pulse(State(s): State<App>, _u: AuthUser, Query(q): Query<Span>) -> ApiResult<Json<Value>> {
    let days = q.days.unwrap_or(30);
    if ![7, 30].contains(&days) {
        return Err(ApiError::validation("Choose 7 or 30 days."));
    }
    let k = s.0.known.read().await;
    let p = pulse::pulse(&k.articles, days, Utc::now());
    let sources: Vec<Value> = SOURCES
        .iter()
        .map(|m| {
            let v = k.visits.get(m.name).cloned().unwrap_or_default();
            json!({ "name": m.name, "site": m.site, "ok": v.ok, "read_at": v.at, "articles": k.articles.iter().filter(|a| a.source == m.name).count() })
        })
        .collect();
    Ok(Json(json!({ "read_at": k.read_at, "reading": s.0.round.try_lock().is_err(), "days": p.days, "articles": p.articles, "topics": p.topics, "sources": sources })))
}

async fn read_looks(State(s): State<App>, _u: AuthUser, Query(q): Query<Ask>) -> ApiResult<Json<Value>> {
    if q.page > 400 || [&q.q, &q.room, &q.topic, &q.colour, &q.also, &q.kind].iter().any(|v| v.len() > 120) || q.ids.len() > 8000 {
        return Err(ApiError::validation("That search is too long."));
    }
    let share = s.shares(30).await;
    let w = s.0.wall.read().await;
    let f = looks::search(&w.looks, &w.eyes, &q, &share, Utc::now());
    Ok(Json(json!({ "total": f.total, "page_size": looks::PAGE, "looks": f.looks.into_iter().map(looks::View::from).collect::<Vec<_>>(), "topics": f.topics, "countries": f.countries, "kinds": f.kinds, "places": f.places })))
}

async fn read_rooms(State(s): State<App>, _u: AuthUser, Query(q): Query<Span>) -> Json<Value> {
    let share = s.shares(30).await;
    let w = s.0.wall.read().await;
    let magazines = w.looks.iter().map(|l| l.source.as_str()).collect::<HashSet<_>>().len();
    Json(json!({ "total": w.looks.len(), "magazines": magazines, "hanging": s.0.hanging.try_lock().is_err(), "rooms": looks::rooms(&w.looks, &w.eyes, &share, q.days.unwrap_or(30), Utc::now()) }))
}

/// The picture itself, passed on for a room design that is read from it. Nothing is kept.
async fn picture(State(s): State<App>, u: AuthUser, Path(id): Path<String>) -> ApiResult<([(header::HeaderName, String); 2], Vec<u8>)> {
    u.require(Do::Projects)?;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "picture_gone", "This photo is no longer there. Choose another one.");
    let src = s.0.wall.read().await.looks.iter().find(|l| l.id == id).map(|l| l.src.clone()).ok_or_else(gone)?;
    let b = collect::bytes(&s.0.http, &src, collect::MAX_PICTURE).await.map_err(|_| gone())?;
    let kind = image::guess_format(&b).map_err(|_| gone())?.to_mime_type();
    Ok(([(header::CONTENT_TYPE, kind.into()), (header::CACHE_CONTROL, "private, max-age=600".into())], b))
}

async fn refresh(State(s): State<App>, u: AuthUser) -> ApiResult<StatusCode> {
    u.require(Do::Projects)?;
    if s.0.known.read().await.read_at.is_some_and(|t| (Utc::now() - t).num_minutes() < PAUSE) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "just_read", "The magazines were read a few minutes ago. Nothing new to fetch yet."));
    }
    tokio::spawn(async move { s.round().await });
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_article_counts_once_and_old_ones_leave() {
        let now = Utc::now();
        let a = |link: &str, days| Article { source: "m".into(), title: "t".into(), link: link.into(), published: now - chrono::Duration::days(days), topics: vec![] };
        let mut known = vec![a("https://x/1", 1), a("https://x/old", KEEP + 1)];
        merge(&mut known, vec![a("https://x/1", 1), a("https://x/2", 2), a("https://x/2", 2)], now);
        assert_eq!(known.iter().map(|a| a.link.as_str()).collect::<Vec<_>>(), ["https://x/1", "https://x/2"]);
    }
}
