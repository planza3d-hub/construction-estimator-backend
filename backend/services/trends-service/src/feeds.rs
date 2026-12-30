//! Reads the public news feeds of design magazines: the files they publish for
//! news readers. Pages themselves are never opened.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::pulse::Article;
use crate::topics::{found, text_of};

pub struct Source {
    pub name: &'static str,
    pub site: &'static str,
    pub feed: &'static str,
    /// Older pages to read the first time, so a month is known from the start.
    pub past: u32,
}

const fn s(name: &'static str, site: &'static str, feed: &'static str, past: u32) -> Source {
    Source { name, site, feed, past }
}

pub const SOURCES: &[Source] = &[
    s("Dezeen", "https://www.dezeen.com", "https://www.dezeen.com/feed/", 8),
    s("Dezeen Interiors", "https://www.dezeen.com/interiors/", "https://www.dezeen.com/interiors/feed/", 1),
    s("ArchDaily", "https://www.archdaily.com", "https://www.archdaily.com/feed", 0),
    s("Designboom", "https://www.designboom.com", "https://www.designboom.com/feed/", 8),
    s("Design Milk", "https://design-milk.com", "https://design-milk.com/feed/", 8),
    s("Architectural Digest", "https://www.architecturaldigest.com", "https://www.architecturaldigest.com/feed/rss", 0),
    s("Homes & Gardens", "https://www.homesandgardens.com", "https://www.homesandgardens.com/feeds/all", 0),
    s("Livingetc", "https://www.livingetc.com", "https://www.livingetc.com/feeds/all", 0),
    s("Ideal Home", "https://www.idealhome.co.uk", "https://www.idealhome.co.uk/feeds/all", 0),
    s("Apartment Therapy", "https://www.apartmenttherapy.com", "https://www.apartmenttherapy.com/main.rss", 0),
    s("The Architects Diary", "https://thearchitectsdiary.com", "https://www.thearchitectsdiary.com/feed/", 8),
    s("Yellowtrace", "https://www.yellowtrace.com.au", "https://www.yellowtrace.com.au/feed/", 3),
    s("Yatzer", "https://www.yatzer.com", "https://www.yatzer.com/rss.xml", 0),
];

/// How the last visit went, shown to the user.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Visit {
    pub at: Option<DateTime<Utc>>,
    pub ok: bool,
}

const MAX_FEED: usize = 12 * 1024 * 1024;

pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().user_agent("TrendReader/1.0 (feed reader)").connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(40)).build()
}

/// Articles of one feed; `past` also reads its older pages, with a pause between them.
pub async fn read(http: &reqwest::Client, src: &Source, past: bool) -> anyhow::Result<Vec<Article>> {
    let mut out = page(http, src, src.feed).await?;
    if past {
        for n in 2..=src.past + 1 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            match page(http, src, &format!("{}?paged={n}", src.feed)).await {
                Ok(more) if !more.is_empty() => out.extend(more),
                _ => break,
            }
        }
    }
    Ok(out)
}

async fn page(http: &reqwest::Client, src: &Source, url: &str) -> anyhow::Result<Vec<Article>> {
    let mut res = http.get(url).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(part) = res.chunk().await? {
        anyhow::ensure!(body.len() + part.len() <= MAX_FEED, "the feed is too large");
        body.extend_from_slice(&part);
    }
    parse(src.name, &body)
}

fn parse(source: &str, body: &[u8]) -> anyhow::Result<Vec<Article>> {
    Ok(entries(source, body)?.into_iter().map(|e| e.0).collect())
}

/// The articles of a feed, each with its text as HTML.
pub fn entries(source: &str, body: &[u8]) -> anyhow::Result<Vec<(Article, String)>> {
    let now = Utc::now();
    let feed = feed_rs::parser::parse(body)?;
    Ok(feed
        .entries
        .into_iter()
        .filter_map(|e| {
            let title = text_of(&e.title.as_ref()?.content);
            let link = e.links.iter().find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate")).or(e.links.first())?.href.clone();
            // only ordinary web addresses may become links in the app
            if title.is_empty() || !(link.starts_with("https://") || link.starts_with("http://")) {
                return None;
            }
            let published = e.published.or(e.updated)?.min(now);
            let mut text = title.clone();
            let mut html = String::new();
            for part in [e.summary.map(|s| s.content), e.content.and_then(|c| c.body)].into_iter().flatten() {
                text.push(' ');
                text.push_str(&text_of(&part));
                html.push_str(&part);
                html.push(' ');
            }
            for c in &e.categories {
                text.push_str(" . ");
                text.push_str(c.label.as_deref().unwrap_or(&c.term));
            }
            // a picture sent along without any text shows what the headline says
            if !html.contains("<img") {
                for m in e.media.iter().flat_map(|m| &m.content) {
                    if let Some(u) = &m.url {
                        html.push_str(&format!("<img src=\"{}\" alt=\"{}\">", u.as_str().replace('&', "&amp;"), title.replace('"', "")));
                        break;
                    }
                }
            }
            Some((Article { source: source.into(), title: title.chars().take(220).collect(), link, published, topics: found(&text) }, html))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_feed_and_keeps_only_the_headline() {
        let xml = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>M</title><link>https://m.example</link><description>d</description>
          <item><title>Calm &amp; warm</title><link>https://m.example/1</link><pubDate>Mon, 28 Dec 2026 10:00:00 +0000</pubDate><category>Kitchens</category><description><![CDATA[<p>A <b>walnut</b> room in Milan</p>]]></description></item>
          <item><title>Bad</title><link>javascript:alert(1)</link><pubDate>Mon, 28 Dec 2026 10:00:00 +0000</pubDate></item>
        </channel></rss>"#;
        let a = parse("M", xml.as_bytes()).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "Calm & warm");
        assert_eq!(a[0].topics, ["walnut", "kitchen", "IT"]);
        assert!(!serde_json::to_string(&a[0]).unwrap().contains("room in"));
    }

    #[test]
    fn refuses_what_is_not_a_feed() {
        assert!(parse("M", b"<html>blocked</html>").is_err());
    }
}
