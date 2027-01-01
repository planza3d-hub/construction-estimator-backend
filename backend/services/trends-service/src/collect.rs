//! Fills the wall of real photos: reads feeds about one room or another, then
//! looks at each picture once to learn its size and colours. Slowly, one
//! request at a time for each site, and only where robots.txt allows it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use futures::{StreamExt, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, Semaphore, mpsc};

use crate::eye::{Eye, Vision};
use crate::looks::{self, Look, Page, Seen};
use crate::robots::Robots;
use crate::{feeds, photos};

/// Most pictures kept; the oldest leave first.
const MOST: usize = 9000;
/// Pictures looked at from one server in one round.
const TURN: usize = 700;
pub const MAX_PICTURE: usize = 8 * 1024 * 1024;

// The compressed byte limit alone doesn't bound the size of a decoded feed
// image. This only affects background classification, never project uploads.
fn decode_picture(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

#[derive(Default, Serialize, Deserialize)]
pub struct Wall {
    pub looks: Vec<Look>,
    /// Pictures looked at before, also those that were no use.
    pub known: HashSet<String>,
    pub read_at: Option<chrono::DateTime<chrono::Utc>>,
    /// What each photo shows, as the recognition saw it.
    #[serde(default)]
    pub eyes: HashMap<String, Eye>,
    /// Some were left for the next round.
    pub more: bool,
}

impl Wall {
    /// Files every photo again, for when the sentences or the rules have changed.
    pub fn sort(&mut self) {
        let eyes = &self.eyes;
        self.looks.retain_mut(|l| {
            if REFUSED.contains(&l.source.as_str()) {
                return false;
            }
            if l.said.is_empty() && l.told.is_empty() && !eyes.contains_key(&l.id) {
                (l.said, l.told) = (l.rooms.clone(), l.topics.clone());
            }
            looks::file(l, eyes.get(&l.id))
        });
        let left: HashSet<&str> = self.looks.iter().map(|l| l.id.as_str()).collect();
        self.eyes.retain(|id, _| left.contains(id.as_str()));
        looks::grade(&mut self.looks);
    }
}

/// Sites read once that have since closed their pictures to other pages.
const REFUSED: &[&str] = &["Decoholic"];

/// Feeds of one site: name, address with `{}`, then what to put there, the
/// room it is about and the pages to read the first time.
type Shelf = (&'static str, &'static str, &'static [(&'static str, &'static str, u32)]);

const SHELVES: &[Shelf] = &[
    ("The Architects Diary", "https://thearchitectsdiary.com/tag/{}/feed/", &[("pooja-room", "pooja", 4), ("tv-unit", "tv", 1), ("false-ceiling", "ceiling", 1), ("ceiling-design", "ceiling", 1), ("wardrobe", "wardrobe", 2), ("wardrobe-design", "wardrobe", 1), ("elevation", "front", 3), ("facade", "front", 2), ("flooring", "floor", 2), ("marble", "floor", 1), ("tiles", "floor", 1), ("kitchen", "kitchen", 2), ("kitchen-design", "kitchen", 2), ("bathroom", "bath", 2), ("bedroom", "bedroom", 2), ("living-room", "tv", 2), ("dining-room", "dining", 2), ("staircase", "stairs", 2), ("balcony", "balcony", 2), ("terrace", "balcony", 1), ("courtyard", "balcony", 1), ("main-door", "door", 1), ("door-design", "door", 2), ("kids-room", "kids", 1), ("paint", "paint", 2), ("parking", "parking", 1), ("puja-room", "pooja", 1), ("prayer-room", "pooja", 1), ("modular-kitchen", "kitchen", 1), ("study-room", "study", 2), ("home-office", "study", 1), ("kids-bedroom", "kids", 2), ("wall-texture", "paint", 1), ("bungalow", "front", 4), ("villa", "front", 3), ("exterior", "front", 2), ("house-design", "front", 2), ("front-elevation", "front", 1), ("jaali", "front", 1), ("foyer", "door", 1), ("italian-marble", "floor", 1), ("swing", "balcony", 1), ("duplex-house", "front", 1)]),
    ("The Architects Diary", "https://thearchitectsdiary.com/{}/", &[("feed", "", 3)]),
    ("Dezeen", "https://www.dezeen.com/tag/{}/feed/", &[("kitchens", "kitchen", 2), ("bathrooms", "bath", 2), ("bedrooms", "bedroom", 2), ("living-rooms", "tv", 2), ("wardrobes", "wardrobe", 1), ("facades", "", 1), ("indian-houses", "front", 2), ("italian-houses", "front", 1), ("staircases", "stairs", 1), ("flooring", "floor", 2), ("tiles", "floor", 1), ("terrazzo", "floor", 1), ("marble", "", 1), ("travertine", "", 1), ("dining-rooms", "dining", 1), ("balconies", "balcony", 1), ("garages", "parking", 1), ("doors", "door", 1), ("apartments", "", 1), ("parquet", "floor", 1), ("home-offices", "study", 1), ("storage", "wardrobe", 1), ("colour", "", 1)]),
    ("Home Designing", "https://www.home-designing.com/category/{}/feed", &[("kitchen-designs", "kitchen", 4), ("bathroom-designs", "bath", 3), ("bedroom-designs", "bedroom", 4), ("living-room-design", "tv", 4), ("dining-room-designs", "dining", 3)]),
    ("Home Designing", "https://www.home-designing.com/tag/{}/feed", &[("exterior", "front", 3), ("kids-room", "kids", 2), ("home-office", "study", 2), ("marble", "", 1), ("wood", "", 1), ("luxury", "", 2), ("minimalist", "", 1), ("tiles", "floor", 1), ("italian", "", 1), ("entryway", "door", 1), ("bunk-beds", "kids", 1), ("laundry-room", "utility", 1), ("garage", "parking", 1)]),
    ("Ideal Home", "https://www.idealhome.co.uk/{}/feed", &[("bedroom", "bedroom", 1), ("living-room", "tv", 1), ("kitchen", "kitchen", 1), ("bathroom", "bath", 1), ("utility-room", "utility", 1), ("hallway", "stairs", 1), ("home-office", "study", 1), ("childrens-room", "kids", 1), ("conservatory", "balcony", 1)]),
    ("Homedit", "https://www.homedit.com/category/{}/feed/", &[("bedroom", "bedroom", 2), ("kitchen", "kitchen", 2), ("bathroom", "bath", 2)]),
    ("Design Milk", "https://design-milk.com/category/{}/feed/", &[("interior-design", "", 3), ("architecture", "", 3)]),
    ("Yellowtrace", "https://www.yellowtrace.com.au/category/{}/feed/", &[("architecture", "", 3)]),
    ("Arch2O", "https://www.arch2o.com/category/{}/feed/", &[("architecture", "", 2), ("interior-design", "", 2)]),
    ("Elle Decor India", "https://elledecor.in/category/{}/feed/", &[("homes", "", 3)]),
    ("Remodelista", "https://www.remodelista.com/{}/", &[("feed", "", 3)]),
    ("The Kitchen Think", "https://www.thekitchenthink.co.uk/{}/", &[("feed", "kitchen", 4)]),
    ("My Scandinavian Home", "https://www.myscandinavianhome.com/feeds/posts/{}?alt=rss", &[("default", "", 1)]),
    ("Architect and Interiors India", "https://www.architectandinteriorsindia.com/{}", &[("feed", "", 1)]),
    ("Sweeten", "https://sweeten.com/{}/", &[("feed", "", 2)]),
    ("Est Living", "https://estliving.com/{}/", &[("feed", "", 4)]),
    ("The Design Files", "https://thedesignfiles.net/{}", &[("feed", "", 3)]),
    ("Architecture & Design", "https://www.architecturendesign.net/{}/", &[("feed", "", 4)]),
    ("Homes to Love", "https://www.homestolove.com.au/{}/", &[("feed", "", 2)]),
    ("House & Home", "https://www.houseandhome.com/{}/", &[("feed", "", 3)]),
    ("Tiles of India", "https://www.thetilesofindia.com/{}/", &[("feed", "", 3)]),
    ("Coco Lapine Design", "https://cocolapinedesign.com/{}/", &[("feed", "", 3)]),
    ("Domino", "https://www.domino.com/{}/", &[("feed", "", 1)]),
    ("Dwell", "https://www.dwell.com/@dwell/{}", &[("rss", "", 1)]),
    ("Yatzer", "https://www.yatzer.com/{}.xml", &[("rss", "", 1)]),
    ("Architecture Art Designs", "https://www.architectureartdesigns.com/{}/", &[("feed", "", 8)]),
    ("Archiscene", "https://www.archiscene.net/{}/", &[("feed", "", 4)]),
    ("ArchEyes", "https://archeyes.com/{}/", &[("feed", "", 4)]),
    ("Gessato", "https://www.gessato.com/{}/", &[("feed", "", 3)]),
    ("Design Pataki", "https://www.designpataki.com/{}/", &[("feed", "", 5)]),
    ("Kerala House Designs", "https://www.keralahousedesigns.com/feeds/posts/{}?alt=rss", &[("default", "front", 1)]),
    ("Contemporist", "https://www.contemporist.com/category/{}/feed/", &[("interiors", "", 3), ("architecture", "", 3)]),
];

fn host(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.domain().map(str::to_string)).unwrap_or_default()
}

pub async fn bytes(http: &reqwest::Client, url: &str, most: usize) -> anyhow::Result<Vec<u8>> {
    let mut res = http.get(url).send().await?.error_for_status()?;
    let mut out = Vec::new();
    while let Some(part) = res.chunk().await? {
        anyhow::ensure!(out.len() + part.len() <= most, "too large");
        out.extend_from_slice(&part);
    }
    Ok(out)
}

/// A photo; nothing when its site keeps it for its own pages.
async fn photo(http: &reqwest::Client, url: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let mut res = http.get(url).send().await?;
    if matches!(res.status().as_u16(), 401 | 403 | 404 | 410) || res.headers().get("cross-origin-resource-policy").is_some_and(|v| v.as_bytes().starts_with(b"same")) {
        return Ok(None);
    }
    res = res.error_for_status()?;
    let mut out = Vec::new();
    while let Some(part) = res.chunk().await? {
        anyhow::ensure!(out.len() + part.len() <= MAX_PICTURE, "too large");
        out.extend_from_slice(&part);
    }
    Ok(Some(out))
}

/// The shelves of one site, one after the other.
async fn shelves(http: reqwest::Client, robots: Robots, list: Vec<(&'static str, String, &'static str, u32)>) -> Vec<Seen> {
    let mut out = Vec::new();
    for (source, url, about, pages) in list {
        for n in 1..=pages {
            let url = if n == 1 { url.clone() } else { format!("{url}?paged={n}") };
            let Some(pause) = robots.may(&http, &url).await else { break };
            tokio::time::sleep(pause).await;
            let got = match bytes(&http, &url, 20 * 1024 * 1024).await.and_then(|b| feeds::entries(source, &b)) {
                Ok(e) => e,
                Err(e) => {
                    tracing::info!(url, error = %e, "a shelf could not be read");
                    break;
                }
            };
            if got.is_empty() {
                break;
            }
            for (a, html) in got {
                out.extend(looks::pictures(&html, &Page { source, article: &a.title, link: &a.link, published: a.published, topics: &a.topics, about }));
            }
        }
    }
    out
}

/// Pictures in the feeds that nobody has looked at yet.
async fn gather(http: &reqwest::Client, robots: &Robots, first: bool, known: &HashSet<String>) -> Vec<Seen> {
    let mut sites: HashMap<String, Vec<(&'static str, String, &'static str, u32)>> = HashMap::new();
    for (name, address, list) in SHELVES {
        for (part, about, pages) in *list {
            let url = address.replace("{}", part);
            sites.entry(host(&url)).or_default().push((name, url, about, if first { *pages } else { 1 }));
        }
    }
    let mut sites = sites.into_values();
    let mut requests = FuturesUnordered::new();
    let mut once = HashSet::new();
    let mut all = Vec::new();
    loop {
        while requests.len() < 4 {
            let Some(list) = sites.next() else { break };
            requests.push(shelves(http.clone(), robots.clone(), list));
        }
        let Some(items) = requests.next().await else { break };
        all.extend(items.into_iter().filter(|s| !known.contains(&s.id) && once.insert(s.id.clone())));
    }
    all
}

/// Every room gets its turn, so no section waits for another.
fn by_turns(list: Vec<Seen>) -> VecDeque<Seen> {
    let mut rooms: HashMap<String, VecDeque<Seen>> = HashMap::new();
    for s in list {
        rooms.entry(s.rooms.first().cloned().unwrap_or_default()).or_default().push_back(s);
    }
    let mut out = VecDeque::new();
    while !rooms.is_empty() {
        for id in looks::ROOMS.iter().map(|r| r.0).chain([""]) {
            if let Some(q) = rooms.get_mut(id) {
                out.extend(q.pop_front());
                if q.is_empty() {
                    rooms.remove(id);
                }
            }
        }
    }
    out
}

async fn keep(wall: &RwLock<Wall>, file: &PathBuf) {
    if let Err(e) = crate::save(file, &*wall.read().await).await {
        tracing::error!(error = %e, "the photos could not be stored");
    }
}

/// One round; the wall is stored now and then.
pub async fn round(http: &reqwest::Client, pexels: Option<&(String, String)>, vision: Option<Vision>, wall: &RwLock<Wall>, file: &PathBuf) {
    let robots = Robots::default();
    let (first, known) = {
        let w = wall.read().await;
        (w.read_at.is_none() || w.more, w.known.clone())
    };
    let mut found = gather(http, &robots, first, &known).await;
    if let Some((base, key)) = pexels {
        found.extend(photos::all(http, base, key).await.into_iter().filter(|s| !known.contains(&s.id)));
    }
    // a photo without a caption needs somebody to look at it
    if vision.is_none() {
        found.retain(|s| !s.rooms.is_empty());
    } else {
        let w = wall.read().await;
        found.extend(w.looks.iter().filter(|l| !w.eyes.contains_key(&l.id)).map(|l| Seen { id: l.id.clone(), source: l.source.clone(), title: l.title.clone(), by: l.by.clone(), article: l.article.clone(), link: l.link.clone(), published: l.published, src: l.src.clone(), small: l.small.clone(), rooms: l.said.clone(), topics: l.told.clone() }));
    }
    tracing::info!(pictures = found.len(), "new pictures in the feeds");
    let mut servers: HashMap<String, Vec<Seen>> = HashMap::new();
    for s in by_turns(found) {
        servers.entry(host(&s.small)).or_default().push(s);
    }
    let more = servers.values().any(|l| l.len() > TURN);
    let (send, mut done) = mpsc::channel(32);
    // Bound queued downloads as well as decoders. Otherwise every host can
    // retain an 8 MiB picture while waiting for the same CPU slot.
    let downloads = Arc::new(Semaphore::new(4));
    let desks = Arc::new(Semaphore::new(std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4))));
    for list in servers.into_values() {
        let downloads = downloads.clone();
        let (http, robots, send, desks, vision) = (http.clone(), robots.clone(), send.clone(), desks.clone(), vision.clone());
        tokio::spawn(async move {
            for s in list.into_iter().take(TURN) {
                let id = s.id.clone();
                let answer = match robots.may(&http, &s.small).await {
                    None => (id, None),
                    Some(pause) => {
                        tokio::time::sleep(pause).await;
                        let Ok(_download) = downloads.acquire().await else { return };
                        match photo(&http, &s.small).await {
                            Ok(None) => (id, None),
                            Ok(Some(b)) => {
                                let desk = desks.clone().acquire_owned().await;
                                let vision = vision.clone();
                                let seen = tokio::task::spawn_blocking(move || {
                                    let _desk = desk;
                                    let img = decode_picture(&b)?;
                                    looks::look(&s, &img, || vision.as_ref()?.see(&img))
                                });
                                (id, seen.await.ok().flatten())
                            }
                            Err(_) => (String::new(), None),
                        }
                    }
                };
                if send.send(answer).await.is_err() {
                    return;
                }
            }
        });
    }
    drop(send);
    let mut n = 0;
    while let Some((id, look)) = done.recv().await {
        let mut w = wall.write().await;
        // one that did not answer is tried again next time
        if !id.is_empty() {
            w.looks.retain(|l| l.id != id);
            w.known.insert(id);
        }
        if let Some((l, eye)) = look
            && !looks::twin(&w.looks, &w.eyes, &l, eye.as_ref())
        {
            if let Some(e) = eye {
                w.eyes.insert(l.id.clone(), e);
            }
            w.looks.push(l);
        }
        drop(w);
        n += 1;
        if n % 150 == 0 {
            keep(wall, file).await;
        }
    }
    let mut w = wall.write().await;
    w.looks.sort_by_key(|l| std::cmp::Reverse(l.published));
    w.looks.truncate(MOST);
    w.sort();
    w.read_at = Some(chrono::Utc::now());
    w.more = more;
    tracing::info!(looks = w.looks.len(), "the wall is up to date");
    drop(w);
    keep(wall, file).await;
}

#[cfg(test)]
mod tests {
    use super::decode_picture;
    use image::{GrayImage, ImageFormat};
    use std::io::Cursor;

    #[test]
    fn background_decoder_accepts_thumbnails_but_rejects_oversized_dimensions() {
        for (width, allowed) in [(64, true), (8193, false)] {
            let mut encoded = Cursor::new(Vec::new());
            GrayImage::new(width, 4).write_to(&mut encoded, ImageFormat::Png).unwrap();
            assert_eq!(decode_picture(encoded.get_ref()).is_some(), allowed);
        }
    }
}
