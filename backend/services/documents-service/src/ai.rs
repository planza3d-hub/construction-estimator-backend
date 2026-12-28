//! The writing assistant, as the web app sees it.

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use crate::claude::{self, Attachment, Changed, Edits, Order, Review};
use crate::rules::{needed, text};
use crate::{App, rules};

const LONG: usize = 200_000;

fn client<'a>(s: &'a App, u: &AuthUser) -> ApiResult<&'a anthropic::Client> {
    u.require(Do::Documents)?;
    s.claude
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claude_not_connected", "The writing assistant needs a Claude API key. Add ANTHROPIC_API_KEY to backend/.env and restart the services. Templates and the editor work without it."))
}

pub async fn status(State(s): State<App>, _u: AuthUser) -> Json<Value> {
    Json(json!({ "ready": s.claude.is_some() }))
}

#[derive(Deserialize)]
pub struct Write {
    kind: String,
    wish: String,
    #[serde(default)]
    facts: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    files: Vec<Attachment>,
}

/// The paper as it is written. A problem after the start comes as a last
/// comment, `<!--problem: …-->`, since the answer has begun by then.
pub async fn write(State(s): State<App>, u: AuthUser, Json(b): Json<Write>) -> ApiResult<Response> {
    let claude = client(&s, &u)?.clone();
    rules::kind(&b.kind)?;
    let wish = if b.files.is_empty() { needed(&b.wish, "what the document is for", 8000)? } else { text(&b.wish, "the wish", 8000)? };
    let (facts, model) = (text(&b.facts, "the facts", LONG)?, text(&b.model, "the example", LONG)?);
    if b.files.len() > 6 {
        return Err(ApiError::validation("At most 6 files at once."));
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel::<ApiResult<String>>(64);
    tokio::spawn(async move {
        let order = Order { kind: &b.kind.replace('_', " "), wish: &wish, facts: &facts, model: &model, files: &b.files };
        if let Err(e) = claude::write(&claude, order, &tx).await {
            let _ = tx.send(Err(e)).await;
        }
    });
    // a problem before the first word is a plain error
    let first = match rx.recv().await {
        Some(Ok(t)) => t,
        Some(Err(e)) => return Err(e),
        None => return Err(ApiError::new(StatusCode::BAD_GATEWAY, "claude_failed", "Claude gave no answer. Please try again.")),
    };
    let rest = ReceiverStream::new(rx).map(|p| p.unwrap_or_else(|e| format!("\n<!--problem: {}-->", e.message)));
    let all = tokio_stream::once(first).chain(rest).map(|t| Ok::<_, std::convert::Infallible>(Bytes::from(t)));
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], Body::from_stream(all)).into_response())
}

#[derive(Deserialize)]
pub struct Piece {
    text: String,
    how: String,
    #[serde(default)]
    facts: String,
}

pub async fn change(State(s): State<App>, u: AuthUser, Json(b): Json<Piece>) -> ApiResult<Json<Changed>> {
    let c = client(&s, &u)?;
    Ok(Json(claude::change(c, &needed(&b.text, "the text to change", 40_000)?, &needed(&b.how, "what to do", 2000)?, &text(&b.facts, "the facts", LONG)?).await?))
}

#[derive(Deserialize)]
pub struct Edit {
    paper: String,
    wish: String,
    #[serde(default)]
    facts: String,
    #[serde(default)]
    talk: String,
}

/// Changes must point at blocks that exist, each block once.
fn sound(changes: &mut Vec<claude::Change>, blocks: usize) {
    let mut seen = std::collections::HashSet::new();
    changes.retain(|c| {
        let there = c.block <= blocks && (c.block > 0 || c.op == claude::Op::After);
        let says = c.op == claude::Op::Remove || !c.html.trim().is_empty();
        there && says && (c.op == claude::Op::After || seen.insert(c.block))
    });
}

pub async fn edit(State(s): State<App>, u: AuthUser, Json(b): Json<Edit>) -> ApiResult<Json<Edits>> {
    let c = client(&s, &u)?;
    let paper = text(&b.paper, "the document", LONG)?;
    let mut e = claude::edit(c, &paper, &needed(&b.wish, "what to change", 4000)?, &text(&b.facts, "the facts", LONG)?, &text(&b.talk, "the talk", 20_000)?).await?;
    let asked = e.changes.len();
    sound(&mut e.changes, paper.matches("data-n=\"").count());
    if asked > 0 && e.changes.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "claude_failed", "The changes did not fit the document. Please try again."));
    }
    Ok(Json(e))
}

#[derive(Deserialize)]
pub struct Check {
    kind: String,
    paper: String,
    #[serde(default)]
    facts: String,
    #[serde(default)]
    side: String,
}

pub async fn check(State(s): State<App>, u: AuthUser, Json(b): Json<Check>) -> ApiResult<Json<Review>> {
    let c = client(&s, &u)?;
    rules::kind(&b.kind)?;
    let paper = needed(&b.paper, "the document", LONG)?;
    let blocks = paper.matches("data-n=\"").count();
    let mut r = claude::check(c, &b.kind.replace('_', " "), &paper, &text(&b.facts, "the facts", LONG)?, &text(&b.side, "the note", 1000)?).await?;
    for f in &mut r.findings {
        f.block = f.block.filter(|n| (1..=blocks).contains(n));
        if let Some(fix) = f.fix.take() {
            let mut one = vec![fix];
            sound(&mut one, blocks);
            f.fix = one.pop();
        }
    }
    Ok(Json(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{Change, Op};

    #[test]
    fn changes_that_point_nowhere_are_dropped() {
        let c = |op, block, html: &str| Change { op, block, html: html.into(), what: String::new() };
        let mut v = vec![c(Op::Replace, 1, "<p>a</p>"), c(Op::Replace, 1, "<p>b</p>"), c(Op::Replace, 9, "<p>c</p>"), c(Op::After, 0, "<p>d</p>"), c(Op::Remove, 0, ""), c(Op::Replace, 2, " "), c(Op::Remove, 3, "")];
        sound(&mut v, 3);
        assert_eq!(v.iter().map(|x| (x.op, x.block)).collect::<Vec<_>>(), [(Op::Replace, 1), (Op::After, 0), (Op::Remove, 3)]);
    }
}
