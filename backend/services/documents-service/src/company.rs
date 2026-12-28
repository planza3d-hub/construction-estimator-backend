//! What belongs to the whole company: letterhead, own templates and clauses, pictures.

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Role};
use sqlx::PgPool;
use uuid::Uuid;

use crate::rules::{self, check_data, needed, text};
use crate::{App, wrong};

/// `null` until it is filled in.
pub async fn load(db: &PgPool) -> ApiResult<Value> {
    Ok(sqlx::query_scalar("SELECT data FROM doc_company").fetch_optional(db).await.map_err(wrong)?.unwrap_or(Value::Null))
}

pub async fn read(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(load(&s.db).await?))
}

pub async fn save(State(s): State<App>, u: AuthUser, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    u.require_admin()?;
    let o = b.as_object().ok_or_else(|| ApiError::validation("This is not a letterhead."))?;
    needed(b["name"].as_str().unwrap_or(""), "the name of the company", 160)?;
    if b.to_string().len() > 64 * 1024 || o.len() > 60 {
        return Err(ApiError::validation("The letterhead is too long."));
    }
    for (k, p) in b["numbers"].as_object().into_iter().flatten() {
        rules::kind(k)?;
        if let Some(p) = p.as_str().filter(|p| !p.is_empty()) {
            rules::check_pattern(p)?;
        }
    }
    sqlx::query("INSERT INTO doc_company (id, data) VALUES (1, $1) ON CONFLICT (id) DO UPDATE SET data = $1, updated_at = now()").bind(&b).execute(&s.db).await.map_err(wrong)?;
    Ok(Json(b))
}

pub async fn templates(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    let rows = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', id, 'kind', kind, 'name', name, 'about', about, 'data', data, 'by_name', by_name, 'mine', created_by = $1, 'updated_at', updated_at) FROM doc_templates \
         WHERE $2 OR guard = 'open' OR (guard = 'money' AND $3) OR (guard = 'people' AND created_by = $1) ORDER BY updated_at DESC",
    )
    .bind(u.id).bind(u.role == Role::Admin).bind(u.role.may(Do::SeeCost)).fetch_all(&s.db).await.map_err(wrong)?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct Template {
    kind: String,
    name: String,
    #[serde(default)]
    about: String,
    data: Value,
}

pub async fn add_template(State(s): State<App>, u: AuthUser, Json(b): Json<Template>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Documents)?;
    check_data(&b.data)?;
    let k = rules::kind(&b.kind)?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO doc_templates (id, kind, guard, name, about, data, created_by, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
        .bind(id).bind(k.0).bind(k.2).bind(needed(&b.name, "a name for the template", 120)?).bind(text(&b.about, "the description", 300)?).bind(&b.data).bind(u.id).bind(&u.name)
        .execute(&s.db).await.map_err(wrong)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

/// Whoever made it, or an administrator.
async fn own(s: &App, u: &AuthUser, sql: &'static str, id: Uuid) -> ApiResult<()> {
    u.require(Do::Documents)?;
    let by: Uuid = sqlx::query_scalar(sql).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if by == u.id { Ok(()) } else { u.require_admin() }
}

pub async fn change_template(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Template>) -> ApiResult<StatusCode> {
    own(&s, &u, "SELECT created_by FROM doc_templates WHERE id = $1", id).await?;
    check_data(&b.data)?;
    let k = rules::kind(&b.kind)?;
    sqlx::query("UPDATE doc_templates SET kind = $2, guard = $3, name = $4, about = $5, data = $6, updated_at = now() WHERE id = $1")
        .bind(id).bind(k.0).bind(k.2).bind(needed(&b.name, "a name for the template", 120)?).bind(text(&b.about, "the description", 300)?).bind(&b.data)
        .execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_template(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    own(&s, &u, "SELECT created_by FROM doc_templates WHERE id = $1", id).await?;
    sqlx::query("DELETE FROM doc_templates WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn clauses(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(sqlx::query_scalar("SELECT to_jsonb(c) - 'created_by' FROM doc_clauses c ORDER BY topic, name").fetch_all(&s.db).await.map_err(wrong)?))
}

#[derive(Deserialize)]
pub struct Clause {
    #[serde(default)]
    topic: String,
    name: String,
    content: Value,
}

pub async fn add_clause(State(s): State<App>, u: AuthUser, Json(b): Json<Clause>) -> ApiResult<StatusCode> {
    u.require(Do::Documents)?;
    if !b.content.as_array().is_some_and(|a| !a.is_empty()) {
        return Err(ApiError::validation("Select the text of the clause first."));
    }
    sqlx::query("INSERT INTO doc_clauses (id, topic, name, content, created_by, by_name) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(Uuid::new_v4()).bind(text(&b.topic, "the topic", 60)?).bind(needed(&b.name, "a name for the clause", 120)?).bind(&b.content).bind(u.id).bind(&u.name)
        .execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_clause(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    own(&s, &u, "SELECT created_by FROM doc_clauses WHERE id = $1", id).await?;
    sqlx::query("DELETE FROM doc_clauses WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

fn picture(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

pub async fn add_file(State(s): State<App>, u: AuthUser, mut form: Multipart) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Documents)?;
    while let Some(f) = form.next_field().await? {
        if f.name() != Some("file") {
            continue;
        }
        let data = f.bytes().await?;
        let mime = picture(&data).ok_or_else(|| ApiError::validation("Use a JPG, PNG or WebP picture."))?;
        if data.len() > 5 * 1024 * 1024 {
            return Err(ApiError::validation("The picture is too large (at most 5 MB)."));
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO doc_files (id, mime, data, created_by) VALUES ($1, $2, $3, $4)").bind(id).bind(mime).bind(&data[..]).bind(u.id).execute(&s.db).await.map_err(wrong)?;
        return Ok((StatusCode::CREATED, Json(json!({ "id": id }))));
    }
    Err(ApiError::validation("Choose a picture."))
}

pub async fn send_file(s: &App, id: Uuid) -> ApiResult<impl IntoResponse + use<>> {
    let (mime, data): (String, Vec<u8>) = sqlx::query_as("SELECT mime, data FROM doc_files WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "private, max-age=31536000, immutable".into()), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into())], data))
}

pub async fn file(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<impl IntoResponse> {
    send_file(&s, id).await
}
