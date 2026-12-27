//! Puts planned posts on Facebook, Instagram and YouTube at their time.
//!
//! A post must never appear twice. So the call that makes it public is marked
//! before it is made (`last_step`): what breaks before may be tried again by
//! itself, what breaks during it needs a look by a person ("unsure").

use std::time::Duration as Wait;

use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use crate::App;
use crate::accounts::{self, ready};
use crate::remote::{Fault, Got, fault};
use crate::store::Db;

const LOCK: i64 = 710202;

pub fn start(app: App) {
    tokio::spawn(async move {
        // clips die with the service that was making them
        let _ = sqlx::query("UPDATE mkt_media SET status = 'failed', error = 'The software was restarted while this was made. Please try again.' WHERE status = 'making'").execute(&app.db).await;
        loop {
            if let Err(e) = turn(&app).await {
                tracing::error!(error = %e, "posting");
            }
            tokio::time::sleep(Wait::from_secs(app.pause.min(15))).await;
        }
    });
}

async fn turn(s: &App) -> Db<()> {
    let mut lock = s.db.acquire().await?;
    if !sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock($1)").bind(LOCK).fetch_one(&mut *lock).await? {
        return Ok(());
    }
    let r = steps(s).await;
    sqlx::query("SELECT pg_advisory_unlock($1)").bind(LOCK).execute(&mut *lock).await?;
    r
}

async fn steps(s: &App) -> Db<()> {
    // Whoever holds the lock is the only one posting: these were interrupted.
    sqlx::query("UPDATE mkt_posts SET status = 'unsure', error = 'The software stopped while this was being posted. Look on the network whether it is there before you post it again.', updated_at = now() WHERE status = 'posting' AND last_step").execute(&s.db).await?;
    sqlx::query("UPDATE mkt_posts SET status = 'waiting', updated_at = now() WHERE status = 'posting'").execute(&s.db).await?;
    // finished files are only needed until they are out
    sqlx::query("DELETE FROM mkt_media m WHERE origin = 'made' AND created_at < now() - interval '30 days' AND NOT EXISTS (SELECT 1 FROM mkt_posts p WHERE m.id = ANY(p.media) AND p.status IN ('waiting', 'posting', 'failed', 'unsure'))").execute(&s.db).await?;
    sqlx::query("DELETE FROM mkt_media WHERE origin = 'logo' AND created_at < now() - interval '1 day' AND id::text NOT IN (SELECT data->>'logo' FROM mkt_settings WHERE data->>'logo' IS NOT NULL)").execute(&s.db).await?;
    loop {
        let next: Option<Post> = sqlx::query_as("UPDATE mkt_posts SET status = 'posting', tries = tries + 1, updated_at = now() WHERE id = (SELECT id FROM mkt_posts WHERE status = 'waiting' AND due_at <= now() ORDER BY due_at LIMIT 1) RETURNING id, channel, form, media, title, caption, alt_text, ai, tries").fetch_optional(&s.db).await?;
        let Some(p) = next else { return Ok(()) };
        let r = one(s, &p).await;
        let last: bool = sqlx::query_scalar("SELECT last_step FROM mkt_posts WHERE id = $1").bind(p.id).fetch_one(&s.db).await?;
        match r {
            Ok(out) => {
                sqlx::query("UPDATE mkt_posts SET status = 'posted', link = NULLIF($2, ''), error = $3, posted_at = now(), updated_at = now() WHERE id = $1").bind(p.id).bind(out.link).bind(out.note).execute(&s.db).await?;
            }
            Err(f) => {
                tracing::warn!(post = %p.id, channel = p.channel, last, error = f.text, "not posted");
                let (status, text) = match (last, f.again) {
                    (true, true) => ("unsure", format!("The connection broke at the last moment. Look on {} whether the post is there before you post it again.", match p.channel.as_str() { "facebook" => "Facebook", "instagram" => "Instagram", _ => "YouTube" })),
                    (false, true) if p.tries < 4 => ("waiting", f.text.clone()),
                    _ => ("failed", f.text.clone()),
                };
                sqlx::query("UPDATE mkt_posts SET status = $2, error = $3, last_step = FALSE, due_at = CASE WHEN $2 = 'waiting' THEN $4 ELSE due_at END, updated_at = now() WHERE id = $1")
                    .bind(p.id)
                    .bind(status)
                    .bind(text)
                    .bind(Utc::now() + Duration::seconds((s.pause as i64 * 8).min(120) * i64::from(p.tries)))
                    .execute(&s.db)
                    .await?;
                if f.access {
                    accounts::failed(s, if p.channel == "youtube" { "youtube" } else { "meta" }, &f).await;
                }
            }
        }
    }
}

#[derive(sqlx::FromRow)]
struct Post {
    id: Uuid,
    channel: String,
    form: String,
    media: Vec<Uuid>,
    title: String,
    caption: String,
    alt_text: String,
    ai: bool,
    tries: i32,
}

struct Out {
    link: String,
    note: Option<String>,
}

fn out(link: String) -> Out {
    Out { link, note: None }
}

fn lost(e: sqlx::Error) -> Fault {
    tracing::error!(error = %e, "database");
    Fault { again: true, ..fault("The post could not be read. It will be tried again.") }
}

struct File {
    data: Vec<u8>,
    video: bool,
    address: String,
}

/// From here on the post may be public, whatever answer comes back.
async fn mark(s: &App, p: &Post) -> Got<()> {
    sqlx::query("UPDATE mkt_posts SET last_step = TRUE, updated_at = now() WHERE id = $1").bind(p.id).execute(&s.db).await.map_err(lost)?;
    Ok(())
}

async fn one(s: &App, p: &Post) -> Got<Out> {
    let mut files = vec![];
    for id in &p.media {
        let row: Option<(Option<Vec<u8>>, String, String)> = sqlx::query_as("SELECT data, kind, hook_key FROM mkt_media WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(lost)?;
        let Some((Some(data), kind, key)) = row else { return Err(fault("The finished picture is no longer there. Post the design again.")) };
        files.push(File { data, video: kind == "video", address: s.public.as_ref().map(|a| format!("{a}/hooks/media/{id}/{key}.jpg")).unwrap_or_default() });
    }
    let provider = if p.channel == "youtube" { "youtube" } else { "meta" };
    let a = ready(s, provider).await.ok_or_else(|| fault("This account is not connected any more. Connect it again under Set up, then post once more."))?;
    match p.channel.as_str() {
        "youtube" => youtube(s, p, &a, files).await,
        "instagram" => instagram(s, p, &a, files).await,
        _ => facebook(s, p, &a, files).await,
    }
}

/// Waits until a network has looked at a video: about ten minutes at most.
async fn wait_for<F: Future<Output = Got<Option<bool>>>>(pause: u64, who: &str, ask: impl Fn() -> F) -> Got<()> {
    for _ in 0..80 {
        match ask().await {
            Ok(Some(true)) => return Ok(()),
            Ok(Some(false)) => return Err(fault(format!("{who} could not use this file."))),
            Ok(None) => {}
            Err(f) if f.again => {}
            Err(f) => return Err(f),
        }
        tokio::time::sleep(Wait::from_secs(pause.min(8))).await;
    }
    Err(Fault { again: true, ..fault(format!("{who} takes longer than usual. It will be tried again.")) })
}

async fn facebook(s: &App, p: &Post, a: &accounts::Account, mut files: Vec<File>) -> Got<Out> {
    let page = a.get("page_id");
    let t = s.remote.page_token(a.key("token"), page).await?;
    let link = |id: String| if id.is_empty() { String::new() } else { format!("https://www.facebook.com/{id}") };
    match p.form.as_str() {
        "text" => {
            mark(s, p).await?;
            Ok(out(link(s.remote.page_post(page, &t, &p.caption, &[]).await?)))
        }
        "video" => {
            let id = s.remote.page_reel(page, &t, files.remove(0).data).await?;
            mark(s, p).await?;
            s.remote.page_reel_out(page, &t, &id, &p.caption, p.ai).await?;
            // It is out as far as we are concerned; a late refusal is still worth telling.
            let note = match wait_for(s.pause, "Facebook", || s.remote.page_reel_state(&t, &id)).await {
                Err(f) if !f.again => Some("Facebook took the reel but reported a problem with it. Please look there.".to_string()),
                _ => None,
            };
            Ok(Out { link: format!("https://www.facebook.com/reel/{id}"), note })
        }
        _ if files.len() == 1 => {
            mark(s, p).await?;
            let (_, post) = s.remote.page_photo(page, &t, &files[0].data, &p.caption, &p.alt_text, true).await?;
            Ok(out(link(post)))
        }
        _ => {
            let mut ids = vec![];
            for f in &files {
                ids.push(s.remote.page_photo(page, &t, &f.data, "", &p.alt_text, false).await?.0);
            }
            mark(s, p).await?;
            Ok(out(link(s.remote.page_post(page, &t, &p.caption, &ids).await?)))
        }
    }
}

async fn instagram(s: &App, p: &Post, a: &accounts::Account, mut files: Vec<File>) -> Got<Out> {
    let page = a.get("page_id");
    let t = s.remote.page_token(a.key("token"), page).await?;
    let (account, _) = s.remote.instagram(&t, page).await?.ok_or_else(|| fault("No Instagram business account is linked to your Facebook page."))?;
    if files.iter().any(|f| !f.video && f.address.is_empty()) {
        return Err(fault("Instagram fetches photos from a public internet address, and this server has none."));
    }
    let story = p.form == "story";
    let mut body = json!({ "is_ai_generated": p.ai });
    if !story {
        body["caption"] = json!(p.caption);
    }
    let container = if files.len() > 1 {
        let mut children: Vec<String> = vec![];
        for f in &files {
            children.push(s.remote.ig_prepare(&account, &t, json!({ "is_carousel_item": true, "image_url": f.address, "alt_text": p.alt_text })).await?);
        }
        for c in &children {
            wait_for(s.pause, "Instagram", || s.remote.ig_state(c, &t)).await?;
        }
        body["media_type"] = json!("CAROUSEL");
        body["children"] = json!(children.join(","));
        s.remote.ig_prepare(&account, &t, body).await?
    } else if files[0].video {
        body["media_type"] = json!(if story { "STORIES" } else { "REELS" });
        body["upload_type"] = json!("resumable");
        let id = s.remote.ig_prepare(&account, &t, body).await?;
        s.remote.ig_upload(&id, &t, files.remove(0).data).await?;
        id
    } else {
        body["image_url"] = json!(files[0].address);
        if story {
            body["media_type"] = json!("STORIES");
        } else {
            body["alt_text"] = json!(p.alt_text);
        }
        s.remote.ig_prepare(&account, &t, body).await?
    };
    wait_for(s.pause, "Instagram", || s.remote.ig_state(&container, &t)).await?;
    mark(s, p).await?;
    let id = s.remote.ig_out(&account, &t, &container).await?;
    Ok(out(s.remote.ig_link(&id, &t).await.unwrap_or_default()))
}

async fn youtube(s: &App, p: &Post, a: &accounts::Account, mut files: Vec<File>) -> Got<Out> {
    let t = accounts::fresh_google_key(s, a).await?.0;
    let file = files.remove(0).data;
    let to = s.remote.youtube_start(&t, &p.title, &p.caption, p.ai, file.len()).await?;
    mark(s, p).await?;
    let (id, public) = s.remote.youtube_send(&t, &to, file).await?;
    Ok(Out { link: format!("https://youtu.be/{id}"), note: (!public).then(|| "YouTube keeps this video private. Make it public in YouTube Studio; until Google has checked your Google Cloud project this can happen to every upload.".into()) })
}
