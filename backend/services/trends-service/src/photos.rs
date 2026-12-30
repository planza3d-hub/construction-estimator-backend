//! Photos of real homes from Pexels, whose licence allows use in a commercial
//! product. Works with a free key (PEXELS_API_KEY); without one the wall is
//! filled from the magazines alone.

use chrono::Utc;
use serde_json::Value;

use crate::looks::{ROOMS, Seen};
use crate::topics::{TOPICS, found};

/// What to ask for, for each room.
const ASKS: &[(&str, &[&str])] = &[
    ("kitchen", &["luxury modern kitchen interior", "italian kitchen marble", "kitchen island"]),
    ("tv", &["modern living room tv wall", "luxury living room interior", "cozy living room"]),
    ("wardrobe", &["walk in wardrobe interior", "bedroom wardrobe"]),
    ("bedroom", &["luxury bedroom interior", "minimal bedroom"]),
    ("pooja", &["home temple mandir india"]),
    ("bath", &["luxury bathroom interior", "marble bathroom"]),
    ("front", &["modern house exterior", "contemporary villa facade"]),
    ("floor", &["marble floor interior", "patterned tile floor home", "wooden floor room"]),
    ("ceiling", &["modern ceiling design interior", "wooden ceiling interior"]),
    ("paint", &["colorful painted wall living room", "colored wall interior"]),
    ("dining", &["modern dining room interior"]),
    ("stairs", &["modern staircase interior house"]),
    ("balcony", &["balcony terrace design house"]),
    ("door", &["front door house entrance"]),
    ("parking", &["house garage driveway"]),
    ("utility", &["laundry room interior"]),
    ("kids", &["kids bedroom interior"]),
    ("study", &["home office interior"]),
];

/// A few pages of photos for every room.
pub async fn all(http: &reqwest::Client, base: &str, key: &str) -> Vec<Seen> {
    let mut out = Vec::new();
    for (room, asks) in ASKS {
        for words in *asks {
            match search(http, base, key, room, words).await {
                Ok(list) => out.extend(list),
                Err(e) => {
                    tracing::warn!(error = %e, "photos could not be fetched");
                    return out;
                }
            }
        }
    }
    out
}

async fn search(http: &reqwest::Client, base: &str, key: &str, room: &str, words: &str) -> anyhow::Result<Vec<Seen>> {
    let v: Value = http.get(format!("{base}/v1/search")).query(&[("query", words), ("per_page", "80"), ("size", "large")]).header("authorization", key).send().await?.error_for_status()?.json().await?;
    Ok(v["photos"].as_array().into_iter().flatten().filter_map(|p| read(p, room)).collect())
}

fn read(p: &Value, room: &str) -> Option<Seen> {
    let https = |v: &Value| v.as_str().filter(|u| u.starts_with("https://")).map(str::to_string);
    let alt: String = p["alt"].as_str().unwrap_or_default().chars().take(150).collect();
    let by = p["photographer"].as_str()?;
    debug_assert!(ROOMS.iter().any(|r| r.0 == room));
    Some(Seen {
        id: format!("px{}", p["id"].as_u64()?),
        source: "Pexels".into(),
        title: if alt.is_empty() { format!("Photo by {by}") } else { alt.clone() },
        by: by.into(),
        article: format!("Photo by {by}"),
        link: https(&p["url"])?,
        published: Utc::now() - chrono::Duration::days(60),
        src: https(&p["src"]["large2x"])?,
        small: https(&p["src"]["large"])?,
        rooms: vec![room.into()],
        topics: found(&alt).into_iter().filter(|t| TOPICS.iter().any(|x| x.id == *t && x.kind != "room")).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_the_photographer_and_the_page() {
        let mut p = json!({"id": 7, "url": "https://www.pexels.com/photo/7/", "photographer": "A", "alt": "Walnut kitchen", "src": {"large": "https://i.x/1", "large2x": "https://i.x/2"}});
        let got = read(&p, "kitchen").unwrap();
        assert_eq!((got.article.as_str(), got.rooms[0].as_str(), got.topics[0].as_str()), ("Photo by A", "kitchen", "walnut"));
        p["src"]["large"] = json!("http://i.x/1");
        assert!(read(&p, "kitchen").is_none());
    }

    #[test]
    fn asks_for_every_section() {
        assert!(ROOMS.iter().all(|r| ASKS.iter().any(|a| a.0 == r.0)));
    }
}
