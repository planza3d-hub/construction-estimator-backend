//! Walking together: the company leads, the visitor's screen follows, or the
//! other way round. Nothing of it is stored.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use tokio::sync::{broadcast, mpsc};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;
use uuid::Uuid;

use crate::{App, tour, wrong};

/// Per link: what the host sends and what the guest sends.
#[derive(Clone, Default)]
pub struct Live(Arc<Mutex<HashMap<(Uuid, bool), broadcast::Sender<String>>>>);

impl Live {
    fn line(&self, link: Uuid, host: bool) -> broadcast::Sender<String> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|k, v| v.receiver_count() > 0 || *k == (link, host));
        m.entry((link, host)).or_insert_with(|| broadcast::channel(32).0).clone()
    }
}

/// One line of JSON after another; an empty line now and then keeps it open.
fn hear(from: broadcast::Sender<String>, before_end: impl FnOnce() + Send + 'static) -> impl IntoResponse {
    let mut rx = from.subscribe();
    drop(from);
    let (tx, out) = mpsc::channel::<Bytes>(8);
    tokio::spawn(async move {
        // the gateway ends a request after 200 s; the page opens it again
        let end = tokio::time::Instant::now() + Duration::from_secs(170);
        let mut say = Bytes::from_static(b"\n");
        while tokio::time::Instant::now() < end && tx.send(say).await.is_ok() {
            say = match tokio::time::timeout(Duration::from_secs(8), rx.recv()).await {
                Ok(Ok(t)) => Bytes::from(t + "\n"),
                Ok(Err(broadcast::error::RecvError::Closed)) => break,
                _ => Bytes::from_static(b"\n"),
            };
        }
        before_end();
    });
    ([(header::CONTENT_TYPE, "application/x-ndjson"), (header::CACHE_CONTROL, "no-store")], Body::from_stream(ReceiverStream::new(out).map(Ok::<_, Infallible>)))
}

fn small(v: &Value) -> ApiResult<String> {
    let t = v.to_string();
    if t.len() > 2000 || !v.is_object() { Err(ApiError::validation("This cannot be passed on.")) } else { Ok(t) }
}

async fn known(s: &App, id: Uuid) -> ApiResult<()> {
    let _: Uuid = sqlx::query_scalar("SELECT id FROM vst_links WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(())
}

pub async fn host_says(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(mut b): Json<Value>) -> ApiResult<Json<Value>> {
    u.require(Do::Customer)?;
    b["by"] = json!(u.name);
    let n = s.live.line(id, true).send(small(&b)?).unwrap_or(0);
    Ok(Json(json!({ "there": n > 0 })))
}
pub async fn host_hears(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<impl IntoResponse> {
    u.require(Do::Customer)?;
    known(&s, id).await?;
    Ok(hear(s.live.line(id, false), || {}))
}
pub async fn guest_says(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Value>) -> ApiResult<StatusCode> {
    if let Some(l) = tour::find(&s, &key).await?.link {
        let _ = s.live.line(l, false).send(small(&b)?);
    }
    Ok(StatusCode::NO_CONTENT)
}
pub async fn guest_hears(State(s): State<App>, Path(key): Path<String>) -> ApiResult<impl IntoResponse> {
    let l = tour::find(&s, &key).await?.link()?;
    let host = s.live.line(l, false);
    let _ = host.send(json!({ "came": true }).to_string());
    Ok(hear(s.live.line(l, true), move || { let _ = host.send(json!({ "left": true }).to_string()); }))
}
