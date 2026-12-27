//! Talks to the picture, voice and social networks: Google's models, Sarvam's
//! speech, Facebook, Instagram and YouTube.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use web::{Method, RequestBuilder};

use crate::remote::{Fault, Got, Remote, explain, fault, s};

const LONG: Duration = Duration::from_secs(300);
const BOUNDARY: &str = "----planza-form-7f3a91c2";

/// A form with one file, as browsers send it.
fn form(fields: &[(&str, &str)], file: (&str, &str, &[u8])) -> Vec<u8> {
    let mut b = vec![];
    for (k, v) in fields {
        b.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").bytes());
    }
    b.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"photo.jpg\"\r\nContent-Type: {}\r\n\r\n", file.0, file.1).bytes());
    b.extend(file.2);
    b.extend(format!("\r\n--{BOUNDARY}--\r\n").bytes());
    b
}

/// The first picture or film in the answer of Google's models.
fn made(v: &Value, kind: &str) -> Got<Vec<u8>> {
    let part = v["steps"].as_array().into_iter().flatten().filter(|x| x["type"] == "model_output").flat_map(|x| x["content"].as_array().into_iter().flatten()).find(|c| c["type"] == kind);
    let data = part.map(|p| s(&p["data"])).unwrap_or_default();
    if data.is_empty() {
        return Err(fault("Google made nothing for this description, often because of its safety rules. Describe it in other words."));
    }
    STANDARD.decode(data).map_err(|_| fault("Google's answer could not be read. Please try again."))
}

impl Remote {
    // ── Google's picture and film models ──

    pub async fn gemini_check(&self, key: &str) -> Got<Value> {
        self.send("Google AI", self.http.get(format!("{}/models", self.gemini)).query(&[("pageSize", "1")]).header("x-goog-api-key", key)).await
    }

    fn interaction(&self, key: &str, body: &Value) -> RequestBuilder {
        self.http.post(format!("{}/interactions", self.gemini)).header("x-goog-api-key", key).header("Api-Revision", "2026-05-20").json(body)
    }

    pub async fn ai_picture(&self, key: &str, prompt: &str, shape: &str, base: Option<(String, Vec<u8>)>) -> Got<Vec<u8>> {
        let mut input = vec![json!({ "type": "text", "text": prompt })];
        input.extend(base.map(|(mime, b)| json!({ "type": "image", "mime_type": mime, "data": STANDARD.encode(b) })));
        let body = json!({ "model": self.picture_model, "input": input, "response_format": { "type": "image", "aspect_ratio": shape, "image_size": "2K", "mime_type": "image/jpeg" } });
        // the gateway gives up after 200 s
        made(&self.send("Google AI", self.interaction(key, &body).timeout(Duration::from_secs(180))).await?, "image")
    }

    pub async fn ai_clip(&self, key: &str, prompt: &str, shape: &str, seconds: u8, base: Option<(String, Vec<u8>)>) -> Got<Vec<u8>> {
        let mut input: Vec<Value> = base.map(|(mime, b)| json!({ "type": "image", "mime_type": mime, "data": STANDARD.encode(b) })).into_iter().collect();
        input.push(json!({ "type": "text", "text": prompt }));
        let body = json!({ "model": self.film_model, "input": input, "response_format": { "type": "video", "aspect_ratio": shape, "duration": format!("{seconds}s"), "resolution": "1080p" } });
        made(&self.send("Google AI", self.interaction(key, &body).timeout(Duration::from_secs(900))).await?, "video")
    }

    // ── Sarvam's speech ──

    pub async fn speak(&self, key: &str, text: &str, code: &str, speaker: &str) -> Got<Vec<u8>> {
        let body = json!({ "text": text, "language_code": code, "model": "bulbul:v3", "speaker": speaker, "speech_sample_rate": 24000, "output_audio_codec": "wav" });
        let v = self.send("Sarvam", self.http.post(format!("{}/text-to-speech", self.speech)).header("api-subscription-key", key).json(&body)).await?;
        STANDARD.decode(s(&v["audios"][0])).ok().filter(|a| !a.is_empty()).ok_or_else(|| fault("Sarvam sent no sound. Please try again."))
    }

    // ── Facebook ──

    pub async fn page_photo(&self, page: &str, token: &str, jpeg: &[u8], caption: &str, alt: &str, published: bool) -> Got<(String, String)> {
        let body = form(&[("caption", caption), ("alt_text_custom", alt), ("published", if published { "true" } else { "false" })], ("source", "image/jpeg", jpeg));
        let req = self.graph(Method::POST, &format!("{page}/photos"), token).header("content-type", format!("multipart/form-data; boundary={BOUNDARY}")).timeout(LONG).body(body);
        let v = self.send("Facebook", req).await?;
        Ok((s(&v["id"]), s(&v["post_id"])))
    }

    /// Text alone, or with photos uploaded before.
    pub async fn page_post(&self, page: &str, token: &str, text: &str, photos: &[String]) -> Got<String> {
        let mut b = json!({ "message": text });
        if !photos.is_empty() {
            b["attached_media"] = photos.iter().map(|p| json!({ "media_fbid": p })).collect();
        }
        Ok(s(&self.send("Facebook", self.graph(Method::POST, &format!("{page}/feed"), token).json(&b)).await?["id"]))
    }

    async fn push(&self, who: &str, url: String, token: &str, file: Vec<u8>) -> Got<Value> {
        let size = file.len();
        self.send(who, self.http.post(url).header("Authorization", format!("OAuth {token}")).header("offset", "0").header("file_size", size.to_string()).header("content-type", "application/octet-stream").timeout(LONG).body(file)).await
    }

    /// Uploads a reel that nobody sees yet.
    pub async fn page_reel(&self, page: &str, token: &str, mp4: Vec<u8>) -> Got<String> {
        let v = self.send("Facebook", self.graph(Method::POST, &format!("{page}/video_reels"), token).json(&json!({ "upload_phase": "start" }))).await?;
        let id = s(&v["video_id"]);
        if id.is_empty() {
            return Err(fault("Facebook did not accept the start of the upload."));
        }
        self.push("Facebook", format!("{}/video-upload/{}/{id}", self.meta_upload, self.meta_version()), token, mp4).await?;
        Ok(id)
    }

    pub async fn page_reel_out(&self, page: &str, token: &str, video: &str, text: &str, ai: bool) -> Got<Value> {
        self.send("Facebook", self.graph(Method::POST, &format!("{page}/video_reels"), token).json(&json!({ "upload_phase": "finish", "video_id": video, "video_state": "PUBLISHED", "description": text, "is_ai_generated": ai }))).await
    }

    /// None while Facebook still works on it.
    pub async fn page_reel_state(&self, token: &str, video: &str) -> Got<Option<bool>> {
        let v = self.send("Facebook", self.graph(Method::GET, video, token).query(&[("fields", "status")])).await?;
        Ok(match s(&v["status"]["video_status"]).as_str() {
            "ready" => Some(true),
            "error" | "expired" | "upload_failed" => Some(false),
            _ => None,
        })
    }

    // ── Instagram ──

    /// Id and name of the Instagram account behind the Facebook page.
    pub async fn instagram(&self, token: &str, page: &str) -> Got<Option<(String, String)>> {
        let v = self.send("Meta", self.graph(Method::GET, page, token).query(&[("fields", "instagram_business_account{id,username}")])).await?;
        let a = &v["instagram_business_account"];
        Ok(Some((s(&a["id"]), s(&a["username"]))).filter(|x| !x.0.is_empty()))
    }

    pub async fn ig_prepare(&self, account: &str, token: &str, body: Value) -> Got<String> {
        let id = s(&self.send("Instagram", self.graph(Method::POST, &format!("{account}/media"), token).json(&body)).await?["id"]);
        if id.is_empty() { Err(fault("Instagram did not accept the post.")) } else { Ok(id) }
    }

    pub async fn ig_upload(&self, container: &str, token: &str, mp4: Vec<u8>) -> Got<Value> {
        self.push("Instagram", format!("{}/ig-api-upload/{}/{container}", self.meta_upload, self.meta_version()), token, mp4).await
    }

    /// None while Instagram still works on it.
    pub async fn ig_state(&self, container: &str, token: &str) -> Got<Option<bool>> {
        let v = self.send("Instagram", self.graph(Method::GET, container, token).query(&[("fields", "status_code")])).await?;
        Ok(match s(&v["status_code"]).as_str() {
            "FINISHED" => Some(true),
            "ERROR" | "EXPIRED" => Some(false),
            _ => None,
        })
    }

    pub async fn ig_out(&self, account: &str, token: &str, container: &str) -> Got<String> {
        Ok(s(&self.send("Instagram", self.graph(Method::POST, &format!("{account}/media_publish"), token).json(&json!({ "creation_id": container }))).await?["id"]))
    }

    pub async fn ig_link(&self, media: &str, token: &str) -> Got<String> {
        Ok(s(&self.send("Instagram", self.graph(Method::GET, media, token).query(&[("fields", "permalink")])).await?["permalink"]))
    }

    // ── YouTube ──

    /// Name of the channel this sign-in belongs to.
    pub async fn channel(&self, token: &str) -> Got<String> {
        let v = self.send("YouTube", self.http.get(format!("{}/youtube/v3/channels", self.youtube)).query(&[("part", "snippet"), ("mine", "true")]).bearer_auth(token)).await?;
        let name = s(&v["items"][0]["snippet"]["title"]);
        if name.is_empty() { Err(fault("This Google sign-in has no YouTube channel. Create the channel first.")) } else { Ok(name) }
    }

    /// Announces the video; gives the address for the file. Nothing is visible yet.
    pub async fn youtube_start(&self, token: &str, title: &str, text: &str, ai: bool, size: usize) -> Got<String> {
        let body = json!({ "snippet": { "title": title, "description": text }, "status": { "privacyStatus": "public", "selfDeclaredMadeForKids": false, "containsSyntheticMedia": ai } });
        let res = self
            .http
            .post(format!("{}/upload/youtube/v3/videos", self.youtube))
            .query(&[("uploadType", "resumable"), ("part", "snippet,status")])
            .bearer_auth(token)
            .header("X-Upload-Content-Type", "video/mp4")
            .header("X-Upload-Content-Length", size.to_string())
            .json(&body)
            .send()
            .await
            .map_err(|_| Fault { again: true, ..fault("YouTube could not be reached. It will be tried again.") })?;
        if !res.status().is_success() {
            let status = res.status();
            return Err(explain("YouTube", status, &res.json().await.unwrap_or(Value::Null)));
        }
        let to = res.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        // the file and the token only ever go to YouTube itself
        let host = |u: &str| web::Url::parse(u).ok().and_then(|u| Some((u.scheme().to_string(), u.host_str()?.to_string(), u.port())));
        let known = host(&to).is_some_and(|h| Some(&h) == host(&self.youtube).as_ref() || (h.0 == "https" && h.1.ends_with(".googleapis.com")));
        if known { Ok(to) } else { Err(fault("YouTube gave no address for the video.")) }
    }

    /// Id of the video and whether everybody can see it.
    pub async fn youtube_send(&self, token: &str, to: &str, mp4: Vec<u8>) -> Got<(String, bool)> {
        let v = self.send("YouTube", self.http.put(to).bearer_auth(token).header("content-type", "video/mp4").timeout(LONG).body(mp4)).await?;
        Ok((s(&v["id"]), v["status"]["privacyStatus"] == "public"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_google_made() {
        let v = json!({ "steps": [{ "type": "thought", "content": [{ "type": "image", "data": "eA==" }] }, { "type": "model_output", "content": [{ "type": "text", "text": "here" }, { "type": "image", "data": "aGk=" }] }] });
        assert_eq!(made(&v, "image").unwrap(), b"hi");
        assert!(made(&v, "video").is_err());
        assert!(made(&json!({}), "image").is_err());
    }

    #[test]
    fn writes_a_form() {
        let f = String::from_utf8(form(&[("caption", "ಮನೆ")], ("source", "image/jpeg", b"JPG"))).unwrap();
        assert!(f.starts_with("------planza") && f.contains("name=\"caption\"\r\n\r\nಮನೆ\r\n") && f.contains("image/jpeg\r\n\r\nJPG\r\n--") && f.ends_with("--\r\n"));
    }
}
