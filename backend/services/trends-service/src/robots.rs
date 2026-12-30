//! What a site allows programs to read (robots.txt, RFC 9309). Asked once for
//! each host and round; a site that cannot be asked is left alone.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

const ME: &str = "trendreader";

#[derive(Debug, Default, Clone)]
pub struct Rules {
    /// Path pattern and whether it is allowed.
    list: Vec<(String, bool)>,
    delay: Option<f32>,
}

impl Rules {
    fn parse(text: &str) -> Rules {
        let (mut mine, mut all) = (None::<Rules>, Rules::default());
        let (mut to_me, mut to_all, mut naming) = (false, false, false);
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else { continue };
            let (key, value) = (key.trim().to_lowercase(), value.trim());
            if key == "user-agent" {
                if !naming {
                    (to_me, to_all) = (false, false);
                }
                naming = true;
                let who = value.to_lowercase();
                to_all |= who == "*";
                if who == ME {
                    to_me = true;
                    mine.get_or_insert_default();
                }
                continue;
            }
            naming = false;
            let put = |r: &mut Rules| match key.as_str() {
                "allow" | "disallow" if !value.is_empty() => r.list.push((value.into(), key == "allow")),
                "crawl-delay" => r.delay = value.parse().ok(),
                _ => {}
            };
            if to_all {
                put(&mut all);
            }
            if to_me && let Some(m) = &mut mine {
                put(m);
            }
        }
        mine.unwrap_or(all)
    }

    /// The longest pattern that fits decides; between equals the friendlier one.
    pub fn allow(&self, path: &str) -> bool {
        self.list.iter().filter(|(p, _)| fits(p, path)).max_by_key(|(p, ok)| (p.len(), *ok)).is_none_or(|(_, ok)| *ok)
    }

    pub fn pause(&self) -> Duration {
        Duration::from_secs_f32(self.delay.unwrap_or(0.3).clamp(0.3, 5.0))
    }
}

/// `*` stands for anything, `$` at the end for the end of the address.
fn fits(pattern: &str, path: &str) -> bool {
    let (pattern, whole) = pattern.strip_suffix('$').map_or((pattern, false), |p| (p, true));
    let mut parts = pattern.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let parts: Vec<&str> = parts.collect();
    for (i, p) in parts.iter().enumerate() {
        if whole && i + 1 == parts.len() {
            return rest.ends_with(p);
        }
        let Some(at) = rest.find(p) else { return false };
        rest = &rest[at + p.len()..];
    }
    !whole || rest.is_empty()
}

/// The rules of the hosts met so far in this round.
#[derive(Default, Clone)]
pub struct Robots(Arc<Mutex<HashMap<String, Option<Arc<Rules>>>>>);

impl Robots {
    /// Pause to keep between two requests, or nothing when the address must not be read.
    pub async fn may(&self, http: &reqwest::Client, url: &str) -> Option<Duration> {
        let u = reqwest::Url::parse(url).ok()?;
        let origin = u.origin().ascii_serialization();
        let known = self.0.lock().await.get(&origin).cloned();
        let rules = match known {
            Some(r) => r,
            None => {
                let r = ask(http, &origin).await.map(Arc::new);
                self.0.lock().await.insert(origin, r.clone());
                r
            }
        }?;
        let path = u.query().map_or(u.path().to_string(), |q| format!("{}?{q}", u.path()));
        rules.allow(&path).then(|| rules.pause())
    }
}

async fn ask(http: &reqwest::Client, origin: &str) -> Option<Rules> {
    let r = http.get(format!("{origin}/robots.txt")).timeout(Duration::from_secs(15)).send().await.ok()?;
    match r.status().as_u16() {
        200..=299 => Some(Rules::parse(&r.text().await.ok()?)),
        // no such file: nothing is forbidden
        400..=499 => Some(Rules::default()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_longest_rule() {
        let r = Rules::parse("User-agent: Other\nDisallow: /\n\nUser-agent: *\nDisallow: /a/ # x\nAllow: /a/feed\nDisallow: /*?q=\nDisallow: /*.pdf$\nCrawl-delay: 1");
        assert!(r.allow("/b") && !r.allow("/a/1") && r.allow("/a/feed/"));
        assert!(!r.allow("/s?q=1") && !r.allow("/x/y.pdf") && r.allow("/x/y.pdf?z"));
        assert_eq!(r.pause(), Duration::from_secs(1));
    }

    #[test]
    fn a_group_for_us_counts_before_the_one_for_all() {
        let r = Rules::parse("User-agent: *\nDisallow: /\n\nUser-agent: Foo\nUser-agent: TrendReader\nDisallow: /private");
        assert!(r.allow("/feed") && !r.allow("/private/1"));
        assert!(!Rules::parse("User-agent: *\nDisallow: /").allow("/anything"));
        assert!(Rules::parse("User-agent: *\nDisallow:").allow("/anything"));
    }
}
