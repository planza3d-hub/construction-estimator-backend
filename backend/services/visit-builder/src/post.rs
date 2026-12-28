//! The connection to `visits-service`: ask for work, bring results back.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use futures_util::StreamExt;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::auth::INTERNAL_HEADER;
use service_kit::env_or;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Job {
    pub run: Uuid,
    pub ext: String,
    pub size: i64,
    pub quality: String,
}

#[derive(Clone)]
pub struct Post {
    http: Client,
    base: String,
    key: (&'static str, String),
}

impl Post {
    /// On a rented machine: `BUILDER_KEY` and the public address of the software.
    pub fn new(internal: Option<&str>) -> anyhow::Result<Self> {
        let own = Some(env_or("BUILDER_KEY", "")).filter(|k| !k.is_empty());
        // a film takes as long as it takes, but it must keep coming
        let http = Client::builder().connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(90)).no_proxy().build()?;
        Ok(Self { http, base: format!("{}{}", env_or("VISITS_URL", "http://127.0.0.1:8111").trim_end_matches('/'), if own.is_some() { "/api/v1/builder" } else { "/internal/builder" }), key: own.map_or_else(|| (INTERNAL_HEADER, internal.unwrap_or_default().to_string()), |k| ("x-builder-key", k)) })
    }
    fn ask(&self, m: Method, path: &str) -> RequestBuilder {
        self.http.request(m, format!("{}{path}", self.base)).header(self.key.0, &self.key.1)
    }
    async fn good(r: RequestBuilder) -> anyhow::Result<Response> {
        let r = r.send().await?;
        if r.status().is_success() {
            return Ok(r);
        }
        let s = r.status();
        bail!("visits-service answered {s}: {}", r.text().await.unwrap_or_default().chars().take(300).collect::<String>())
    }

    pub async fn claim(&self) -> anyhow::Result<Option<Job>> {
        let r = Self::good(self.ask(Method::POST, "/claim")).await?;
        if r.status() == StatusCode::NO_CONTENT { Ok(None) } else { Ok(Some(r.json().await?)) }
    }
    /// False: the work was stopped or given to someone else.
    pub async fn beat(&self, run: Uuid, step: &str, progress: f64) -> bool {
        match self.ask(Method::POST, &format!("/{run}/beat")).json(&json!({ "step": step, "progress": progress })).send().await {
            Ok(r) => r.status() != StatusCode::CONFLICT,
            // a short break in the connection is no reason to stop
            Err(_) => true,
        }
    }
    pub async fn film(&self, job: &Job, to: &Path, mut tell: impl FnMut(f64)) -> anyhow::Result<()> {
        let mut f = tokio::fs::File::create(to).await?;
        let mut pieces = Self::good(self.ask(Method::GET, &format!("/{}/film", job.run))).await?.bytes_stream();
        let mut got = 0i64;
        while let Some(p) = pieces.next().await {
            let p = p?;
            f.write_all(&p).await?;
            got += p.len() as i64;
            tell(got as f64 / job.size.max(1) as f64);
        }
        f.flush().await?;
        if got == job.size { Ok(()) } else { bail!("the film came with {got} of {} bytes", job.size) }
    }
    pub async fn send(&self, run: Uuid, file: &Path, name: &str) -> anyhow::Result<()> {
        const PIECE: u64 = 8 * 1024 * 1024;
        let mut f = tokio::fs::File::open(file).await.with_context(|| name.to_string())?;
        let size = f.metadata().await?.len();
        let mut at = 0;
        while at < size {
            let mut b = vec![0; PIECE.min(size - at) as usize];
            f.read_exact(&mut b).await?;
            let next = at + b.len() as u64;
            let b = bytes::Bytes::from(b);
            for again in 0.. {
                match Self::good(self.ask(Method::PUT, &format!("/{run}/files/{name}?at={at}&size={size}")).body(b.clone())).await {
                    Ok(_) => break,
                    Err(e) if again >= 5 => return Err(e),
                    Err(_) => tokio::time::sleep(Duration::from_secs(5 * (again + 1))).await,
                }
            }
            at = next;
        }
        Ok(())
    }
    pub async fn end(&self, run: Uuid, result: Option<Value>, message: &str) -> anyhow::Result<()> {
        for again in 0.. {
            match Self::good(self.ask(Method::POST, &format!("/{run}/end")).json(&json!({ "result": result, "message": message }))).await {
                Ok(_) => return Ok(()),
                Err(e) if again >= 5 => return Err(e),
                Err(_) => tokio::time::sleep(Duration::from_secs(10)).await,
            }
        }
        unreachable!()
    }
}
