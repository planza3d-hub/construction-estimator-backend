//! What the magazines write about more, or less, than before.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::topics::TOPICS;

/// One article. Only its headline and address are kept, never its text or pictures.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Article {
    pub source: String,
    pub title: String,
    pub link: String,
    pub published: DateTime<Utc>,
    pub topics: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Heat {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub articles: usize,
    pub publications: usize,
    /// Articles about it in 100.
    pub share: f64,
    /// Percent more or less than in the time before; null while too little is known.
    pub change: Option<f64>,
    /// Share in each of eight equal parts of the time, oldest first; null where too few were read.
    pub line: Vec<Option<f64>>,
    pub latest: Vec<Article>,
}

#[derive(Debug, Serialize)]
pub struct Pulse {
    pub days: i64,
    pub articles: usize,
    pub topics: Vec<Heat>,
}

/// Articles needed in both times before they are compared.
const ENOUGH: usize = 40;
/// Articles about a topic, both times together, before its change means anything.
const SIGNAL: usize = 10;
/// Articles a magazine needs in the time before to be compared with itself.
const STEADY: usize = 5;
const PARTS: i32 = 8;

fn share(n: usize, of: usize) -> f64 {
    if of == 0 { 0.0 } else { (n as f64 * 1000.0 / of as f64).round() / 10.0 }
}

/// Magazines whose feed reaches back far enough, with the articles of each in the
/// time now and before. Some feeds only list the last days: they count for what
/// is hot, but would make everything they like look new.
fn steady<'a>(all: &'a [Article], recent: &[&'a Article], before: &[&'a Article], reach: DateTime<Utc>) -> HashMap<&'a str, (usize, usize)> {
    let mut m: HashMap<&str, (usize, usize)> = HashMap::new();
    recent.iter().for_each(|a| m.entry(&a.source).or_default().0 += 1);
    before.iter().for_each(|a| m.entry(&a.source).or_default().1 += 1);
    let far: HashSet<&str> = all.iter().filter(|a| a.published <= reach).map(|a| a.source.as_str()).collect();
    m.retain(|s, (_, b)| *b >= STEADY && far.contains(s));
    m
}

pub fn pulse(all: &[Article], days: i64, now: DateTime<Utc>) -> Pulse {
    let span = Duration::days(days);
    let within = |from: DateTime<Utc>, to: DateTime<Utc>| all.iter().filter(move |a| a.published > from && a.published <= to);
    let recent: Vec<&Article> = within(now - span, now).collect();
    let before: Vec<&Article> = within(now - span * 2, now - span).collect();
    let own = steady(all, &recent, &before, now - span * 7 / 4);
    let compared = (own.values().map(|n| n.0).sum::<usize>(), own.values().map(|n| n.1).sum::<usize>());
    let part = span / PARTS;
    let parts: Vec<Vec<&Article>> = (0..PARTS).map(|i| within(now - span + part * i, now - span + part * (i + 1)).filter(|a| own.is_empty() || own.contains_key(a.source.as_str())).collect()).collect();

    let mut topics: Vec<Heat> = TOPICS
        .iter()
        .map(|t| {
            let about = |a: &&&Article| a.topics.iter().any(|x| x == t.id);
            let mut mine: Vec<&&Article> = recent.iter().filter(about).collect();
            mine.sort_by_key(|a| std::cmp::Reverse(a.published));
            // each magazine against itself: how many articles there would be had nothing changed
            let old: Vec<&&Article> = before.iter().filter(about).filter(|a| own.contains_key(a.source.as_str())).collect();
            let expected: f64 = old.iter().map(|a| own[a.source.as_str()]).map(|(now, before)| now as f64 / before as f64).sum();
            let found = mine.iter().filter(|a| own.contains_key(a.source.as_str())).count();
            let known = compared.0 >= ENOUGH && compared.1 >= ENOUGH && found + old.len() >= SIGNAL && expected > 0.0;
            Heat {
                id: t.id,
                name: t.name,
                kind: t.kind,
                articles: mine.len(),
                publications: mine.iter().map(|a| a.source.as_str()).collect::<HashSet<_>>().len(),
                share: share(mine.len(), recent.len()),
                change: known.then(|| ((found as f64 / expected - 1.0) * 100.0).round()),
                line: parts.iter().map(|p| (p.len() >= 5).then(|| share(p.iter().filter(about).count(), p.len()))).collect(),
                latest: mine.iter().take(4).map(|a| (**a).clone()).collect(),
            }
        })
        .collect();
    topics.sort_by(|a, b| b.share.total_cmp(&a.share));
    Pulse { days, articles: recent.len(), topics }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn article(day: i64, topics: &[&str], now: DateTime<Utc>) -> Article {
        Article { source: format!("m{}", day % 3), title: "t".into(), link: format!("https://x/{day}"), published: now - Duration::days(day) - Duration::hours(1), topics: topics.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn compares_shares_not_counts() {
        let now = Utc::now();
        // 50 articles this month, 10 about walnut; 100 the month before, 10 about walnut
        let mut all: Vec<Article> = (0..50).map(|i| article(i % 30, if i < 10 { &["walnut"] } else { &[] }, now)).collect();
        all.extend((0..100).map(|i| article(30 + i % 30, if i < 10 { &["walnut"] } else { &[] }, now)));
        let p = pulse(&all, 30, now);
        let w = p.topics.iter().find(|t| t.id == "walnut").unwrap();
        assert_eq!((p.articles, w.articles, w.publications, w.share), (50, 10, 3, 20.0));
        assert!((90.0..=110.0).contains(&w.change.unwrap()), "{:?}", w.change);
        assert_eq!(p.topics[0].id, "walnut");
    }

    #[test]
    fn says_nothing_about_change_without_a_past() {
        let now = Utc::now();
        let all: Vec<Article> = (0..60).map(|i| article(i % 7, &["oak"], now)).collect();
        let p = pulse(&all, 7, now);
        assert_eq!(p.topics[0].change, None);
        assert_eq!(p.topics[0].latest.len(), 4);
    }

    #[test]
    fn a_short_feed_makes_nothing_look_new() {
        let now = Utc::now();
        // walnut stays at one in ten; then a magazine that only writes about walnut lists its last week
        let mut all: Vec<Article> = (0..300).map(|i| article(i % 60, if i % 10 == 0 { &["walnut"] } else { &[] }, now)).collect();
        all.iter_mut().for_each(|a| a.source = "long".into());
        let was = pulse(&all, 30, now).topics.into_iter().find(|t| t.id == "walnut").unwrap();
        all.extend((0..40).map(|i| Article { source: "short".into(), ..article(i % 7, &["walnut"], now) }));
        let w = pulse(&all, 30, now).topics.into_iter().find(|t| t.id == "walnut").unwrap();
        assert!(w.share > was.share);
        assert_eq!(w.change, was.change);
        assert_eq!(w.line, was.line);
    }

    #[test]
    fn nothing_read_yet() {
        let p = pulse(&[], 30, Utc::now());
        assert_eq!((p.articles, p.topics.len(), p.topics[0].share), (0, TOPICS.len(), 0.0));
    }
}
