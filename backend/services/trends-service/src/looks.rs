//! Real rooms and houses, as magazines and architects show them in their
//! feeds. A picture is never copied: we keep its address, the page it belongs
//! to, what it shows and its colours, and the app shows it with its source.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use image::{DynamicImage, GenericImageView};
use serde::{Deserialize, Serialize};

use crate::eye::{Eye, judge};
use crate::topics::{TOPICS, found, plain, text_of};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Look {
    pub id: String,
    pub source: String,
    /// What the picture shows, in the words of its page.
    pub title: String,
    /// Who took it or whom the page thanks for it.
    #[serde(default)]
    pub by: String,
    pub article: String,
    pub link: String,
    pub published: DateTime<Utc>,
    pub src: String,
    pub small: String,
    pub w: u32,
    pub h: u32,
    /// Rooms and topics its words name.
    #[serde(default)]
    pub said: Vec<String>,
    #[serde(default)]
    pub told: Vec<String>,
    /// Rooms and parts it shows, the clearest first.
    pub rooms: Vec<String>,
    /// How clearly each of them is shown, 0 to 1.
    #[serde(default)]
    pub clear: Vec<f32>,
    pub topics: Vec<String>,
    /// `kitchen/island`, `floor/herringbone`.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Its place among photos of the same room, 0 to 1 the most attractive.
    #[serde(default)]
    pub good: f32,
    /// The colours that make the picture, with their share in 100.
    pub colours: Vec<(String, u8)>,
    pub hash: u64,
}

/// What the page gets to see of a photo.
#[derive(Debug, Serialize)]
pub struct View<'a> {
    pub id: &'a str,
    pub source: &'a str,
    pub title: &'a str,
    pub by: &'a str,
    pub article: &'a str,
    pub link: &'a str,
    pub published: DateTime<Utc>,
    pub src: &'a str,
    pub small: &'a str,
    pub w: u32,
    pub h: u32,
    pub rooms: &'a [String],
    pub topics: &'a [String],
    pub kinds: &'a [String],
    pub colours: &'a [(String, u8)],
}

impl<'a> From<&'a Look> for View<'a> {
    fn from(l: &'a Look) -> Self {
        View { id: &l.id, source: &l.source, title: &l.title, by: &l.by, article: &l.article, link: &l.link, published: l.published, src: &l.src, small: &l.small, w: l.w, h: l.h, rooms: &l.rooms, topics: &l.topics, kinds: &l.kinds, colours: &l.colours }
    }
}

/// Rooms and parts with the words that name them in a caption.
pub const ROOMS: &[(&str, &[&str])] = &[
    ("pooja", &["pooja", "puja", "mandir", "prayer room", "prayer area", "home temple", "home shrine", "devghar"]),
    ("wardrobe", &["wardrobe", "wardrobes", "closet", "closets", "dressing room", "dressing area", "dresser", "walk in robe"]),
    ("kitchen", &["kitchen", "kitchens", "kitchenette", "backsplash", "splashback", "worktop", "worktops", "countertop", "countertops"]),
    ("bath", &["bathroom", "bathrooms", "powder room", "shower", "ensuite", "en suite", "bathtub", "washroom", "vanity", "toilet", "wet room"]),
    ("tv", &["living room", "living rooms", "living area", "living space", "lounge", "sofa", "tv unit", "tv units", "tv wall", "media wall", "media unit", "family room", "drawing room", "sitting room", "fireplace", "tv cabinet"]),
    ("bedroom", &["bedroom", "bedrooms", "headboard", "bed"]),
    ("dining", &["dining room", "dining area", "dining table", "dining space", "breakfast nook", "dining"]),
    ("stairs", &["staircase", "staircases", "stair", "stairs", "stairwell", "stairway"]),
    ("door", &["front door", "main door", "entrance door", "entry door", "entryway", "foyer", "entrance hall", "door design", "wooden door", "double door", "doorway", "front entry"]),
    ("balcony", &["balcony", "balconies", "terrace", "patio", "verandah", "veranda", "courtyard", "roof terrace", "outdoor seating", "roof garden"]),
    ("parking", &["garage", "carport", "driveway", "car parking", "car park", "parking", "car porch", "paver", "pavers", "paving"]),
    ("utility", &["laundry", "laundry room", "utility room", "utility area", "mudroom", "mud room", "pantry", "washing machine"]),
    ("kids", &["kids room", "kids bedroom", "children s room", "children s bedroom", "nursery", "bunk bed", "bunk beds", "playroom", "kid s room", "kids"]),
    ("study", &["home office", "study room", "study area", "study table", "workspace", "home library", "reading nook"]),
    ("ceiling", &["ceiling", "ceilings", "coffered", "exposed beams", "wooden beams", "vaulted", "false ceiling"]),
    ("floor", &["flooring", "floor tile", "floor tiles", "tiled floor", "tiled floors", "wooden floor", "wooden floors", "wood floor", "wood floors", "marble floor", "marble floors", "terrazzo floor", "terrazzo flooring", "terrazzo", "parquet", "herringbone", "chevron floor", "checkerboard", "chequerboard", "stone floor", "stone flooring", "concrete floor", "concrete floors", "timber floor", "timber floors", "floorboards", "patterned tiles", "encaustic", "terracotta tiles", "terracotta floor", "cement tiles", "kota", "oxide floor", "athangudi"]),
    ("paint", &["painted", "paint", "wall colour", "wall color", "limewash", "accent wall", "feature wall", "wall texture", "textured wall", "textured walls", "colour drenched", "color drenched", "painted walls", "coloured walls", "colored walls", "colourful", "colorful", "plaster walls", "green walls", "blue walls", "pink walls", "yellow walls", "red walls", "mural"]),
    ("front", &["facade", "façade", "facades", "exterior", "exteriors", "elevation", "front elevation", "street view", "cladding", "clad house", "house front", "curb appeal", "kerb appeal"]),
];

/// Never a room of a home.
const NOT: &[&str] = &["logo", "headshot", "floor plan", "floor plans", "site plan", "plan of", "section of", "axonometric", "drawing", "drawings", "sketch", "diagram", "infographic", "chart", "map", "book cover", "author", "founder", "portrait", "christmas", "ornament", "ornaments", "recipe", "air fryer", "coffee machine", "vacuum cleaner", "advertisement", "banner", "newsletter", "screenshot", "shopping list", "mood board", "shutterstock", "before makeover", "before renovation", "price", "prices"];
/// Places people do not live in.
const PUBLIC: &[&str] = &["restaurant", "restaurants", "hotel", "hotels", "office", "offices", "store", "stores", "shop", "shops", "boutique", "museum", "school", "university", "college", "library", "hospital", "clinic", "airport", "station", "stadium", "church", "pavilion", "showroom", "cafe", "café", "bar", "salon", "skyscraper", "tower", "theatre", "gallery", "exhibition", "headquarters", "factory", "clubhouse", "spa", "gym", "bakery", "temple", "concert hall", "opera", "resort"];
const HOME: &[&str] = &["house", "houses", "home", "homes", "villa", "villas", "residence", "bungalow", "bungalows", "cottage", "cabin", "apartment", "apartments", "duplex", "farmhouse", "elevation", "townhouse", "flat", "flats", "extension", "bhk", "dwelling", "retreat"];

/// A picture found in a feed, before anybody has looked at it.
#[derive(Debug, Clone)]
pub struct Seen {
    pub id: String,
    pub source: String,
    pub title: String,
    pub by: String,
    pub article: String,
    pub link: String,
    pub published: DateTime<Utc>,
    pub src: String,
    pub small: String,
    pub rooms: Vec<String>,
    pub topics: Vec<String>,
}

/// Libraries whose pictures a page may use but nobody else.
const STOCK: &[&str] = &["istock", "freepik", "shutterstock", "getty", "adobe stock", "adobestock", "alamy", "pinterest", "dreamstime", "123rf", "depositphotos", "flickr", "google"];

/// A caption without its credit, and the credit: `The bath. (Image credit: Ann)`.
fn credit(text: &str) -> (String, String) {
    const SIGNS: &[&str] = &["image credit", "image source", "image courtesy", "images courtesy", "image by", "image via", "image:", "photo credit", "photo by", "photos by", "photo courtesy", "photo:", "photos:", "photography", "photographer:", "photographed by", "photographs by", "styling:", "picture credit", "credit:", "source:", "courtesy of", "©"];
    let low = text.to_ascii_lowercase();
    let word = |i: usize| low[..i].chars().last().is_none_or(|c| !c.is_alphanumeric());
    let at = SIGNS.iter().filter_map(|w| low.match_indices(w).map(|m| m.0).find(|i| word(*i))).min();
    let (own, by) = at.map_or((text, ""), |i| text.split_at(i));
    let by = by.split(')').next().unwrap_or_default();
    let by = match by.split_once(':') {
        Some((a, b)) if a.len() < 20 => b,
        _ => by.strip_prefix(|c: char| c == '©').unwrap_or(by),
    };
    let by = ["photo by ", "photos by ", "image by ", "photography by ", "photographs by ", "photographed by ", "image via ", "courtesy of "].iter().find_map(|w| by.get(..w.len()).filter(|s| s.eq_ignore_ascii_case(w)).map(|_| &by[w.len()..])).unwrap_or(by);
    let edge = |c: char| c.is_whitespace() || "([|,:–—-•*".contains(c);
    let own = own.trim_matches(edge);
    let own = ["(above)", "above)", "(below)", "below)", "(left)", "left)", "(right)", "right)"].iter().find_map(|w| own.get(..w.len()).filter(|s| s.eq_ignore_ascii_case(w)).map(|_| &own[w.len()..])).unwrap_or(own);
    // "3. More room"
    let own = own.trim_matches(edge);
    let own = own.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() < 3 && n.bytes().all(|b| b.is_ascii_digit())).map_or(own, |x| x.1);
    let mut c = own.chars();
    let own = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    (own, by.trim_matches(|c: char| edge(c) || ".)]".contains(c)).chars().take(90).collect())
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(&plain(w)))
}

/// Rooms named in a text, the first named first.
fn rooms_in(text: &str) -> Vec<String> {
    let t = plain(text);
    let mut at: Vec<(usize, &str)> = ROOMS.iter().filter_map(|(id, words)| words.iter().filter_map(|w| t.find(&plain(w))).min().map(|i| (i, *id))).collect();
    at.sort();
    at.into_iter().map(|(_, id)| id.to_string()).collect()
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = low[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before = low[..at].chars().last();
        let rest = tag[from..].trim_start();
        if !before.is_some_and(char::is_whitespace) || !rest.starts_with('=') {
            continue;
        }
        let v = rest[1..].trim_start();
        let q = v.chars().next()?;
        let v = if q == '"' || q == '\'' { v[1..].split(q).next()? } else { v.split(|c: char| c.is_whitespace() || c == '>').next()? };
        return Some(v.replace("&amp;", "&").replace("&#038;", "&").replace("&#8217;", "’").replace("&quot;", "\"").replace("&#39;", "'").trim().to_string());
    }
    None
}

/// Only ordinary pictures on ordinary servers.
fn good(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        let path = u.path().to_lowercase();
        u.scheme() == "https" && u.port().is_none() && u.domain().is_some_and(|d| d.contains('.')) && !path.ends_with(".gif") && !path.ends_with(".svg") && !path.contains("logo") && !path.contains("banner") && !path.contains("avatar")
    })
}

/// The picture for a card and the one for the full view.
fn sizes(tag: &str) -> Option<(String, String)> {
    let src = ["data-lazy-src", "data-src", "data-original", "src"].iter().filter_map(|n| attr(tag, n)).find(|u| good(u));
    let set = ["data-lazy-srcset", "data-srcset", "srcset"].iter().find_map(|n| attr(tag, n)).unwrap_or_default();
    let mut list: Vec<(u32, String)> = set.split(", ").filter_map(|p| p.trim().trim_end_matches(',').rsplit_once(' ')).filter_map(|(u, w)| Some((w.strip_suffix('w')?.parse().ok()?, u.trim().to_string()))).filter(|(_, u)| good(u)).collect();
    list.sort();
    let Some(widest) = list.last().map(|l| l.0) else { return src.clone().zip(src) };
    if widest < 640 {
        return src.clone().zip(src);
    }
    let large = list.iter().find(|(w, _)| *w >= 1200).or(list.last())?.1.clone();
    let small = list.iter().find(|(w, _)| *w >= 480).or(list.last())?.1.clone();
    Some((large, small))
}

fn id_of(src: &str) -> String {
    // FNV-1a: the same address has the same id on every computer
    let h = src.split('?').next().unwrap_or(src).bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{h:016x}")
}

/// Words of a file name, when it has any: `oak-kitchen-island-02.jpg`.
fn name_words(src: &str) -> String {
    let name = src.split('?').next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let name = name.rsplit_once('.').map_or(name, |n| n.0);
    name.split(['-', '_', '+', ' ']).filter(|w| w.len() > 2 && w.chars().all(char::is_alphabetic)).collect::<Vec<_>>().join(" ")
}

pub struct Page<'a> {
    pub source: &'a str,
    pub article: &'a str,
    pub link: &'a str,
    pub published: DateTime<Utc>,
    /// Topics of the whole article; only its countries are true for every picture.
    pub topics: &'a [String],
    /// The room this feed is about.
    pub about: &'a str,
}

/// Pictures of rooms and houses in the text of an article.
pub fn pictures(html: &str, p: &Page) -> Vec<Seen> {
    const EACH: usize = 24;
    let title = plain(p.article);
    if has(&title, PUBLIC) && !has(&title, HOME) || has(&title, &["christmas", "gift", "gifts", "deals", "horoscope", "recipe", "obituary", "exhibition", "furniture fair"]) {
        return vec![];
    }
    let about = rooms_in(p.article);
    let lived = has(&title, HOME) || !p.about.is_empty();
    let countries: Vec<String> = p.topics.iter().filter(|t| TOPICS.iter().any(|x| x.kind == "country" && x.id == *t)).cloned().collect();
    let mut out: Vec<Seen> = vec![];
    let mut heading = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        let low = tag.get(..4.min(tag.len())).unwrap_or_default().to_ascii_lowercase();
        let after = &rest[end + 1..];
        if matches!(low.get(..3), Some("<h2" | "<h3" | "<h4")) {
            heading = after.find("</h").map(|e| text_of(&after[..e])).unwrap_or_default();
        } else if low == "<img" && out.len() < EACH && let Some((src, small)) = sizes(tag) {
            // a caption belongs to the picture only when no other picture comes first
            let caption = after.find("<figcaption").filter(|c| !after[..*c].contains("<img") && !after[..*c].contains("</figure")).map(|c| &after[c..]).and_then(|c| c.split_once('>')).and_then(|(_, c)| c.find("</figcaption").map(|e| text_of(&c[..e]))).unwrap_or_default();
            let alt = attr(tag, "alt").map(|a| text_of(&a)).unwrap_or_default();
            let own = format!("{alt} . {caption} . {}", name_words(&src));
            let known = plain(&own);
            let mut rooms = rooms_in(&own);
            if rooms.is_empty() {
                rooms = rooms_in(&heading);
            }
            if rooms.is_empty() && !p.about.is_empty() && about.iter().any(|r| r == p.about) {
                rooms = vec![p.about.into()];
            }
            // a museum has a facade too
            if !has(&known, HOME) && !has(&title, HOME) {
                rooms.retain(|r| r != "front");
            }
            rooms.truncate(3);
            // a home without captions: its photos speak for themselves
            if rooms.is_empty() && !lived || has(&known, NOT) || out.iter().any(|s| s.src == src) {
                rest = after;
                continue;
            }
            let words = |t: &String| (12..=150).contains(&t.chars().count()) && t.contains(' ');
            let (caption, by) = credit(&caption);
            let shown = [&caption, &credit(&alt).0, &heading].into_iter().find(|t| words(t)).cloned().unwrap_or_else(|| p.article.to_string());
            let mut topics: Vec<String> = found(&format!("{own} . {heading}")).into_iter().filter(|t| TOPICS.iter().any(|x| x.id == *t && x.kind != "room")).collect();
            topics.extend(countries.iter().filter(|c| !topics.contains(c)).cloned().collect::<Vec<_>>());
            out.push(Seen { id: id_of(&src), source: p.source.into(), title: shown, by, article: p.article.into(), link: p.link.into(), published: p.published, src, small, rooms, topics });
        }
        rest = after;
    }
    out
}

type Lab = [f32; 3];

fn lab([r, g, b]: [u8; 3]) -> Lab {
    let l = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (l(r), l(g), l(b));
    let x = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let y = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let z = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * x + 0.793_617_8 * y - 0.004_072_047 * z, 1.977_998_5 * x - 2.428_592_2 * y + 0.450_593_7 * z, 0.025_904_037 * x + 0.782_771_77 * y - 0.808_675_77 * z]
}

/// Difference to the eye. Lightness counts less than colour.
fn far(a: Lab, b: Lab) -> f32 {
    (((a[0] - b[0]) * 0.6).powi(2) + ((a[1] - b[1]) * 1.6).powi(2) + ((a[2] - b[2]) * 1.6).powi(2)).sqrt()
}

/// More than an off-white or a grey.
fn strong(c: Lab) -> bool {
    c[1].hypot(c[2]) > 0.025
}

/// A grey is close to a soft green in numbers, but nobody calls it green.
fn tinted(a: Lab, wanted: Lab) -> bool {
    let much = wanted[1].hypot(wanted[2]);
    !strong(wanted) || (a[1] * wanted[1] + a[2] * wanted[2]) / much > much * 0.6
}

pub fn hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_start_matches('#');
    (s.len() == 6 && s.is_ascii()).then(|| [0, 2, 4].map(|i| u8::from_str_radix(&s[i..i + 2], 16))).and_then(|[r, g, b]| Some([r.ok()?, g.ok()?, b.ok()?]))
}

/// Up to six colours with their share, and small spots of a strong colour too.
fn colours(img: &DynamicImage) -> Vec<(String, u8)> {
    let px: Vec<[u8; 3]> = img.thumbnail_exact(56, 56).to_rgb8().pixels().map(|p| p.0).collect();
    let labs: Vec<Lab> = px.iter().map(|p| lab(*p)).collect();
    // begin with colours far from each other
    let mut mid: Vec<Lab> = vec![labs[labs.len() / 2]];
    while mid.len() < 8 {
        let next = labs.iter().max_by(|a, b| { let d = |x: &Lab| mid.iter().map(|m| far(*x, *m)).fold(f32::MAX, f32::min); d(a).total_cmp(&d(b)) }).copied().unwrap_or_default();
        mid.push(next);
    }
    let mut of = vec![0_usize; labs.len()];
    for _ in 0..10 {
        for (o, p) in of.iter_mut().zip(&labs) {
            *o = (0..mid.len()).min_by(|a, b| far(mid[*a], *p).total_cmp(&far(mid[*b], *p))).unwrap_or(0);
        }
        for (k, m) in mid.iter_mut().enumerate() {
            let mine: Vec<&Lab> = labs.iter().zip(&of).filter(|(_, o)| **o == k).map(|(p, _)| p).collect();
            if !mine.is_empty() {
                *m = [0, 1, 2].map(|c| mine.iter().map(|p| p[c]).sum::<f32>() / mine.len() as f32);
            }
        }
    }
    let mut out: Vec<(Lab, [u8; 3], usize)> = vec![];
    for (k, m) in mid.iter().enumerate() {
        let mine: Vec<[u8; 3]> = px.iter().zip(&of).filter(|(_, o)| **o == k).map(|(p, _)| *p).collect();
        if mine.is_empty() {
            continue;
        }
        let mean = [0, 1, 2].map(|c| (mine.iter().map(|p| u32::from(p[c])).sum::<u32>() / mine.len() as u32) as u8);
        match out.iter_mut().find(|o| far(o.0, *m) < 0.055) {
            Some(o) => o.2 += mine.len(),
            None => out.push((*m, mean, mine.len())),
        }
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.2));
    out.iter().take(6).map(|(_, [r, g, b], n)| (format!("#{r:02x}{g:02x}{b:02x}"), (*n * 100 / px.len()) as u8)).filter(|c| c.1 >= 2).collect()
}

/// Eight by eight steps of light and dark: nearly the same for the same photo in another size.
fn hash(img: &DynamicImage) -> u64 {
    let g = img.thumbnail_exact(9, 8).to_luma8();
    (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).fold(0, |h, (x, y)| (h << 1) | u64::from(g.get_pixel(x, y)[0] > g.get_pixel(x + 1, y)[0]))
}

/// Looks at the picture itself; nothing when it is no photo of a place.
pub fn look(s: &Seen, img: &DynamicImage, eye: impl FnOnce() -> Option<Eye>) -> Option<(Look, Option<Eye>)> {
    let (w, h) = img.dimensions();
    if w.max(h) < 460 || w.min(h) < 300 || !(0.45..=2.4).contains(&(f64::from(w) / f64::from(h))) {
        return None;
    }
    // without another size this is all there is
    if s.src == s.small && w.max(h) < 720 {
        return None;
    }
    let tiny = img.thumbnail_exact(64, 64).to_rgb8();
    let n = 64 * 64;
    let white = tiny.pixels().filter(|p| p.0.iter().all(|v| *v > 244)).count();
    // things cut out on white, drawings, graphics with few colours
    let edge = (0..64).flat_map(|i| [(i, 0), (i, 63), (0, i), (63, i)]).filter(|(x, y)| tiny.get_pixel(*x, *y).0.iter().all(|v| *v > 244)).count();
    let kinds = tiny.pixels().map(|p| p.0.map(|v| v >> 4)).collect::<HashSet<_>>().len();
    if white * 100 / n > 32 || edge > 150 || kinds < 60 {
        return None;
    }
    let s = s.clone();
    let mut l = Look { id: s.id, source: s.source, title: s.title, by: s.by, article: s.article, link: s.link, published: s.published, src: s.src, small: s.small, w, h, said: s.rooms, told: s.topics, rooms: vec![], clear: vec![], topics: vec![], kinds: vec![], good: 0.0, colours: colours(img), hash: hash(img) };
    let eye = eye();
    file(&mut l, eye.as_ref()).then_some((l, eye))
}

/// Names of colours a picture is full of.
const TONES: &[(&str, &str, u8)] = &[("sage", "#94a088", 12), ("olive", "#6f7650", 10), ("emerald", "#2f5a41", 8), ("aqua", "#85c3c8", 8), ("aqua", "#3f8a8c", 8), ("blue", "#2c4463", 9), ("blue", "#3f6ba8", 8), ("burgundy", "#642733", 7), ("terracotta", "#b4623f", 9), ("chocolate", "#4b3325", 22), ("butter", "#e6cb74", 8), ("blush", "#dba89f", 10), ("cream", "#ece2d2", 28), ("black", "#1f1f21", 24)];

/// Places that say where a home is. "French doors" and an "Italian kitchen" do not.
const LANDS: [(&str, &[&str]); 12] = [
    ("IN", &["india", "mumbai", "bangalore", "bengaluru", "delhi", "gujarat", "kerala", "hyderabad", "chennai", "pune", "ahmedabad", "surat", "vadodara", "rajkot", "jaipur", "kolkata", "goa", "kochi", "indore", "nashik", "nagpur", "coimbatore", "lucknow", "gurgaon", "gurugram", "noida", "chandigarh", "tamil nadu", "karnataka", "rajasthan", "maharashtra", "punjab", "alibag"]),
    ("IT", &["italy", "milan", "rome", "tuscany", "venice", "florence", "sicily", "puglia", "turin"]),
    ("JP", &["japan", "tokyo", "kyoto", "osaka", "nagoya", "hokkaido"]),
    ("DK", &["denmark", "copenhagen", "aarhus"]),
    ("GB", &["uk", "britain", "london", "england", "scotland", "wales", "cornwall", "edinburgh", "cotswolds"]),
    ("FR", &["france", "paris", "provence", "lyon", "bordeaux", "marseille"]),
    ("US", &["usa", "california", "new york", "los angeles", "texas", "brooklyn", "manhattan", "new jersey", "san francisco", "seattle", "chicago", "hudson valley", "oregon", "portland", "colorado", "florida", "miami", "austin"]),
    ("AE", &["uae", "dubai", "abu dhabi", "emirates"]),
    ("MA", &["morocco", "marrakech", "marrakesh", "casablanca", "tangier"]),
    ("MX", &["mexico", "oaxaca", "tulum", "merida", "guadalajara"]),
    ("BR", &["brazil", "sao paulo", "são paulo", "rio de janeiro", "curitiba"]),
    ("AU", &["australia", "melbourne", "sydney", "brisbane", "perth", "queensland", "tasmania", "byron bay", "adelaide"]),
];

/// Magazines that write about homes of their own country.
const NATIONAL: [(&str, &str); 8] = [("The Architects Diary", "IN"), ("Elle Decor India", "IN"), ("Architect and Interiors India", "IN"), ("Design Pataki", "IN"), ("Kerala House Designs", "IN"), ("Homes to Love", "AU"), ("Ideal Home", "GB"), ("Sweeten", "US")];

const PROJECTS: [&str; 6] = ["Dezeen", "Archiscene", "ArchEyes", "Yellowtrace", "Contemporist", "Gessato"];
const ELSEWHERE: &[&str] = &["moscow", "moscou", "russia", "amsterdam", "netherlands", "dutch", "spain", "spanish", "barcelona", "madrid", "mallorca", "portugal", "lisbon", "porto", "sweden", "stockholm", "norway", "oslo", "finland", "helsinki", "germany", "berlin", "belgium", "antwerp", "ghent", "brussels", "austria", "vienna", "switzerland", "swiss", "greece", "athens", "poland", "warsaw", "ukraine", "kyiv", "canada", "toronto", "montreal", "vancouver", "china", "beijing", "shanghai", "taiwan", "taipei", "korea", "seoul", "vietnam", "hanoi", "saigon", "ho chi minh", "thailand", "bangkok", "indonesia", "bali", "jakarta", "singapore", "malaysia", "sri lanka", "argentina", "buenos aires", "chile", "colombia", "ecuador", "peru", "turkey", "istanbul", "israel", "tel aviv", "lebanon", "iran", "tehran", "egypt", "south africa", "cape town", "new zealand", "ireland", "dublin", "czech", "prague"];

fn stands_in(l: &Look) -> Option<&'static str> {
    let named = |text: &str| {
        let text = plain(text);
        LANDS.iter().find(|(_, w)| has(&text, w)).map(|x| x.0)
    };
    let path = l.link.split('/').skip(3).collect::<Vec<_>>().join(" ");
    // project magazines say where a house stands; one country in the whole text is that one
    let told = || {
        let mut all = LANDS.iter().filter(|x| l.told.iter().any(|t| t == x.0));
        let one = all.next().filter(|_| all.next().is_none())?;
        (PROJECTS.contains(&l.source.as_str()) && !has(&plain(&format!("{} {} {path}", l.title, l.article)), ELSEWHERE)).then_some(one.0)
    };
    named(&l.title).or_else(|| named(&l.article)).or_else(|| named(&path)).or_else(|| NATIONAL.iter().find(|x| x.0 == l.source).map(|x| x.1)).or_else(told)
}

/// Files a photo by what is seen in it, or by its words while nobody has looked. False when it does not belong here.
pub fn file(l: &mut Look, eye: Option<&Eye>) -> bool {
    l.topics = l.told.clone();
    let place = stands_in(l);
    l.topics.retain(|t| !TOPICS.iter().any(|x| x.kind == "country" && x.id == t));
    l.topics.extend(place.map(String::from));
    let (own, by) = credit(&l.title);
    if l.by.is_empty() {
        l.by = by;
    }
    l.title = if own.chars().count() < 12 { l.article.clone() } else { own };
    let by = l.by.to_ascii_lowercase();
    if STOCK.iter().any(|s| by.contains(s)) {
        return false;
    }
    let seen = match eye {
        Some(e) => match judge(e, &l.said, &plain(&format!("{} {}", l.title, l.article))) {
            Some(s) => s,
            None => return false,
        },
        None => crate::eye::Seen { rooms: l.said.iter().enumerate().map(|(i, r)| (r.clone(), if i == 0 { 0.6 } else { 0.3 })).collect(), quality: 1.0, ..Default::default() },
    };
    if seen.rooms.is_empty() {
        return false;
    }
    (l.rooms, l.clear) = seen.rooms.into_iter().unzip();
    l.kinds = seen.kinds;
    // the paving of a car porch is what people look for under parking floors
    if l.kinds.iter().any(|k| k == "parking/paving") && !l.rooms.iter().any(|r| r == "floor") {
        l.rooms.push("floor".into());
        l.clear.push(0.3);
    }
    l.good = ((seen.quality - 1.0) / 6.0).clamp(0.0, 1.0);
    // words may name a colour that is only in the next picture; the palette knows
    if eye.is_some() {
        l.topics.retain(|t| TOPICS.iter().any(|x| x.id == t && x.kind != "colour"));
    }
    let tones = TONES.iter().filter(|(_, h, least)| hex(h).map(lab).is_some_and(|c| l.colours.iter().filter(|x| hex(&x.0).is_some_and(|h| far(lab(h), c) < 0.075)).map(|x| x.1).sum::<u8>() >= *least)).map(|t| t.0.to_string());
    for t in seen.topics.into_iter().chain(tones) {
        if !l.topics.contains(&t) {
            l.topics.push(t);
        }
    }
    true
}

/// Compares photos with others of the same room: a street always looks grander than a laundry.
pub fn grade(all: &mut [Look]) {
    let mut by: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, l) in all.iter().enumerate() {
        by.entry(l.rooms[0].clone()).or_default().push(i);
    }
    for mut list in by.into_values() {
        list.sort_by(|a, b| all[*a].good.total_cmp(&all[*b].good));
        let n = list.len().max(2) - 1;
        for (place, i) in list.into_iter().enumerate() {
            all[i].good = place as f32 / n as f32;
        }
    }
}

/// The same photo in another size or in another magazine, or the same corner once more.
pub fn twin(all: &[Look], eyes: &HashMap<String, Eye>, l: &Look, eye: Option<&Eye>) -> bool {
    all.iter().any(|o| {
        (o.hash ^ l.hash).count_ones() <= 5 || eye.zip(eyes.get(&o.id)).is_some_and(|(a, b)| a.near(b) > if o.link == l.link { 0.945 } else { 0.975 })
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub room: String,
    /// A second room in the same photo: floors of a kitchen.
    pub also: String,
    pub kind: String,
    pub topic: String,
    pub country: String,
    pub colour: String,
    pub q: String,
    pub source: String,
    /// More like this one.
    pub like: String,
    /// Several by id, for what was saved.
    pub ids: String,
    pub days: i64,
    pub page: usize,
}

#[derive(Debug, Serialize)]
pub struct Tick {
    pub id: String,
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct Found<'a> {
    pub total: usize,
    pub looks: Vec<&'a Look>,
    /// Ways to narrow it down, the most frequent first.
    pub topics: Vec<Tick>,
    pub countries: Vec<Tick>,
    pub kinds: Vec<Tick>,
    /// Rooms these floors, ceilings and walls are in.
    pub places: Vec<Tick>,
}

pub const PAGE: usize = 40;

/// Shown together with the room they are in.
const PARTS: [&str; 3] = ["floor", "ceiling", "paint"];

/// Rooms and topics in the words people search with.
fn names(l: &Look) -> String {
    let rooms = ROOMS.iter().filter(|(id, _)| l.rooms.iter().any(|r| r == id)).flat_map(|(id, w)| [*id].into_iter().chain(w.iter().copied()));
    let topics = TOPICS.iter().filter(|t| l.topics.iter().any(|x| x == t.id)).flat_map(|t| [t.id, t.name]);
    rooms.chain(topics).collect::<Vec<_>>().join(" ")
}

/// Nearness of the colours of two pictures, 0 the same.
fn palette_far(a: &Look, b: &Look) -> f32 {
    let of = |l: &Look| -> Vec<(Lab, f32)> { l.colours.iter().filter_map(|(c, n)| Some((lab(hex(c)?), f32::from(*n) / 100.0))).collect() };
    let (a, b) = (of(a), of(b));
    let way = |x: &[(Lab, f32)], y: &[(Lab, f32)]| x.iter().map(|(c, n)| n * y.iter().map(|(d, _)| far(*c, *d)).fold(1.0, f32::min)).sum::<f32>();
    way(&a, &b) + way(&b, &a)
}

pub fn search<'a>(all: &'a [Look], eyes: &HashMap<String, Eye>, ask: &Ask, share: &HashMap<&str, f64>, now: DateTime<Utc>) -> Found<'a> {
    let like = all.iter().find(|l| l.id == ask.like);
    let room = like.filter(|_| ask.room.is_empty()).map_or(ask.room.as_str(), |l| l.rooms[0].as_str());
    // one colour, or the two or three of a combination
    let want: Vec<Lab> = ask.colour.split(',').filter_map(|c| hex(c.trim())).take(3).map(lab).collect();
    let ids: Vec<&str> = ask.ids.split(',').filter(|s| !s.is_empty()).collect();
    let words = plain(&ask.q);
    let words: Vec<&str> = words.split_whitespace().take(8).collect();
    let days = if ask.days > 0 { ask.days } else { 30 };
    let top = share.values().copied().fold(1.0, f64::max);
    let mut list: Vec<(f64, &Look)> = all
        .iter()
        .filter(|l| ids.is_empty() || ids.contains(&l.id.as_str()))
        .filter(|l| room.is_empty() || l.rooms.iter().any(|r| r == room))
        .filter(|l| ask.also.is_empty() || l.rooms.contains(&ask.also))
        .filter(|l| ask.kind.is_empty() || l.kinds.contains(&ask.kind))
        .filter(|l| [&ask.topic, &ask.country].into_iter().all(|t| t.is_empty() || l.topics.contains(t)))
        .filter(|l| ask.source.is_empty() || l.source == ask.source)
        .filter(|l| like.is_none_or(|k| k.id != l.id))
        .filter(|l| {
            if words.is_empty() {
                return true;
            }
            let t = plain(&format!("{} {} {} {} {}", l.title, l.article, l.source, names(l), l.kinds.join(" ")));
            words.iter().all(|w| t.contains(&format!(" {w}")))
        })
        .filter_map(|l| {
            if let Some(k) = like {
                let look = eyes.get(&k.id).zip(eyes.get(&l.id)).map_or(0.0, |(a, b)| f64::from(a.near(b)));
                return Some((look * 2.0 - f64::from(palette_far(k, l)) * 0.5, l));
            }
            if !want.is_empty() {
                // each colour must be seen, and the more of it the better
                let mut sum = 0.0;
                for c in &want {
                    let (d, n) = l.colours.iter().filter_map(|(h, n)| Some((lab(hex(h)?), f64::from(*n)))).filter(|x| tinted(x.0, *c)).map(|x| (far(x.0, *c), x.1)).filter(|x| x.0 < if want.len() > 1 && !strong(*c) { 0.06 } else { 0.085 }).max_by(|a, b| a.1.total_cmp(&b.1))?;
                    if n < if want.len() > 1 { 9.0 } else { 5.0 } {
                        return None;
                    }
                    sum += n.min(45.0) / 45.0 - f64::from(d) * 4.0;
                }
                return Some((sum / want.len() as f64 + f64::from(l.good) * 0.4, l));
            }
            let age = (now - l.published).num_days().max(0);
            let fresh = if age <= days { 0.35 - 0.15 * age as f64 / days as f64 } else { 0.15 / (1.0 + age as f64 / 180.0) };
            let hot = l.topics.iter().filter_map(|t| share.get(t.as_str())).fold(0.0, |a: f64, b| a.max(*b)) / top * 0.25;
            // the clearest pictures of a room name it first
            let shown = l.rooms.iter().position(|r| if room.is_empty() { true } else { r == room }).unwrap_or(0);
            let clear = f64::from(l.clear.get(shown).copied().unwrap_or(0.3)) * 0.45;
            let good = f64::from(l.good) * 0.7;
            let size = f64::from(l.w.max(l.h).min(1400)) / 1400.0 * 0.1;
            // days shuffle what is equal, so there is something new every morning
            let mix = (l.hash ^ now.timestamp().div_euclid(86_400).unsigned_abs().wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xff51_afd7_ed55_8ccd) >> 48;
            Some((fresh + hot + clear + good + size + mix as f64 / 65_536.0 * 0.2, l))
        })
        .collect();
    let total = list.len();
    let ticks = |country: bool| {
        let mut t: Vec<Tick> = TOPICS.iter().filter(|t| if country { t.kind == "country" } else { matches!(t.kind, "colour" | "material" | "style" | "element") }).map(|t| Tick { id: t.id.into(), name: t.name.into(), count: list.iter().filter(|l| l.1.topics.iter().any(|x| x == t.id)).count() }).filter(|t| t.count >= 3).collect();
        t.sort_by_key(|t| std::cmp::Reverse(t.count));
        t
    };
    let (topics, countries) = (ticks(false), ticks(true));
    let count = |of: &dyn Fn(&Look) -> Vec<&str>| {
        let mut n: HashMap<&str, usize> = HashMap::new();
        list.iter().for_each(|l| of(l.1).into_iter().for_each(|k| *n.entry(k).or_default() += 1));
        let mut t: Vec<Tick> = n.into_iter().filter(|x| x.1 >= 4).map(|(k, n)| Tick { id: k.into(), name: String::new(), count: n }).collect();
        t.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.id.cmp(&b.id)));
        t
    };
    let start = format!("{room}/");
    let kinds = if room.is_empty() { vec![] } else { count(&|l| l.kinds.iter().filter(|k| k.starts_with(&start)).map(String::as_str).collect()) };
    let places = if PARTS.contains(&room) { count(&|l| l.rooms.iter().filter(|r| !PARTS.contains(&r.as_str())).map(String::as_str).collect()) } else { vec![] };
    list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    // one article or magazine must not fill the page
    let (mut per_link, mut per_source): (HashMap<&str, i32>, HashMap<&str, i32>) = Default::default();
    for (score, l) in &mut list {
        let a = per_link.entry(&l.link).or_default();
        let s = per_source.entry(&l.source).or_default();
        *score -= f64::from(*a) * 0.16 + f64::from(*s) * 0.012;
        (*a, *s) = (*a + 1, *s + 1);
    }
    list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    Found { total, looks: list.into_iter().skip(ask.page * PAGE).take(PAGE).map(|l| l.1).collect(), topics, countries, kinds, places }
}

#[derive(Debug, Serialize)]
pub struct RoomTick<'a> {
    pub id: &'a str,
    pub count: usize,
    pub covers: Vec<View<'a>>,
}

pub fn rooms<'a>(all: &'a [Look], eyes: &HashMap<String, Eye>, share: &HashMap<&str, f64>, days: i64, now: DateTime<Utc>) -> Vec<RoomTick<'a>> {
    let mut used: HashSet<&str> = HashSet::new();
    ROOMS
        .iter()
        .map(|(id, _)| {
            let f = search(all, eyes, &Ask { room: (*id).into(), days, ..Default::default() }, share, now);
            // each section opens with a picture of its own
            let covers: Vec<&Look> = f.looks.iter().filter(|l| (l.rooms[0] == *id || PARTS.contains(id)) && l.w > l.h && !used.contains(l.id.as_str())).take(5).copied().collect();
            used.extend(covers.iter().map(|l| l.id.as_str()));
            RoomTick { id, count: f.total, covers: covers.into_iter().map(View::from).collect() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn page<'a>(article: &'a str, about: &'a str) -> Page<'a> {
        Page { source: "M", article, link: "https://m.example/1", published: Utc::now(), topics: &[], about }
    }

    #[test]
    fn reads_what_a_picture_shows() {
        let html = r#"<p>x</p><figure><img width="852" src="https://i.example/a-300x200.jpg" srcset="https://i.example/a-300x200.jpg 300w, https://i.example/a-640.jpg 640w, https://i.example/a.jpg 1800w" alt="Walnut kitchen island with marble floor"><figcaption>The island is walnut</figcaption></figure>
          <img src="https://i.example/logo.png" alt="kitchen"><img src="https://i.example/p.jpg" alt="Kitchen floor plan"><h3>Carved teak mandir</h3><img data-src="https://i.example/2.jpg" src="data:image/gif;base64,x" alt=""><img src="http://127.0.0.1/kitchen.jpg" alt="kitchen">"#;
        let got = pictures(html, &page("A calm home", ""));
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].src.as_str(), got[0].small.as_str()), ("https://i.example/a.jpg", "https://i.example/a-640.jpg"));
        assert_eq!(got[0].rooms, ["kitchen", "floor"]);
        assert!(got[0].topics.contains(&"walnut".into()) && got[0].title == "The island is walnut");
        assert_eq!((got[1].rooms[0].as_str(), got[1].title.as_str()), ("pooja", "Carved teak mandir"));
    }

    #[test]
    fn a_museum_is_no_home() {
        let img = r#"<img src="https://i.example/f.jpg" alt="Brick facade">"#;
        assert!(pictures(img, &page("New museum in Oslo", "front")).is_empty());
        assert!(pictures(img, &page("Ten bridges", "")).is_empty());
        assert_eq!(pictures(img, &page("House in Pune", "")).len(), 1);
        // no caption: the picture is looked at when the article is about a home
        let bare = r#"<img src="https://i.example/001.jpg">"#;
        assert_eq!((pictures(bare, &page("House in Pune", "")).len(), pictures(bare, &page("Ten bridges", "")).len()), (1, 0));
    }

    fn shot(f: impl Fn(u32, u32) -> [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(900, 600, |x, y| Rgb(f(x, y))))
    }

    fn seen(id: &str) -> Seen {
        Seen { id: id.into(), source: "M".into(), title: "t".into(), by: String::new(), article: "a".into(), link: format!("l{id}"), published: Utc::now(), src: "s".into(), small: "s".into(), rooms: vec!["kitchen".into()], topics: vec![] }
    }

    #[test]
    fn french_doors_are_not_in_france() {
        let grain = |x: u32, y: u32, c: [u8; 3]| [0, 1, 2].map(|i| c[i].saturating_add(((x / 15 * (7 + i as u32 * 4) + y / 15 * 13) % 60) as u8));
        let (mut l, _) = look(&seen("1"), &shot(|x, y| grain(x, y, if x < 600 { [110, 140, 105] } else { [70, 40, 25] })), || None).unwrap();
        (l.source, l.link, l.article) = ("Dezeen".into(), "https://x.y/a-house".into(), "A calm house".into());
        l.title = "Kitchen with French doors".into();
        assert_eq!(stands_in(&l), None);
        l.article = "A tavern turned home in Paris".into();
        assert_eq!(stands_in(&l), Some("FR"));
    }

    #[test]
    fn a_grey_is_no_sage() {
        let c = |h| lab(hex(h).unwrap());
        assert!(!tinted(c("9a9d9b"), c("95a088")) && tinted(c("8c9a7e"), c("95a088")));
        assert!(tinted(c("e8e6e2"), c("efe6d8")));
    }

    #[test]
    fn finds_the_colours_and_refuses_graphics() {
        let grain = |x: u32, y: u32, c: [u8; 3]| [0, 1, 2].map(|i| c[i].saturating_add(((x / 15 * (7 + i as u32 * 4) + y / 15 * 13) % 60) as u8));
        let (l, _) = look(&seen("1"), &shot(|x, y| grain(x, y, if x < 600 { [110, 140, 105] } else { [70, 40, 25] })), || None).unwrap();
        let first = hex(&l.colours[0].0).unwrap();
        assert!(first[1] > first[0] && first[1] > first[2] && l.colours[0].1 > 30, "{:?}", l.colours);
        assert!(look(&seen("2"), &shot(|x, _| if x < 400 { [255, 0, 0] } else { [0, 0, 255] }), || None).is_none());
        assert!(look(&seen("3"), &shot(|x, y| grain(x, y, [230, 230, 230])), || None).is_none());
        let green = search(std::slice::from_ref(&l), &HashMap::new(), &Ask { colour: "8fa888".into(), ..Default::default() }, &HashMap::new(), Utc::now()).total;
        let blue = search(std::slice::from_ref(&l), &HashMap::new(), &Ask { colour: "#2040c0".into(), ..Default::default() }, &HashMap::new(), Utc::now()).total;
        assert_eq!((green, blue), (1, 0));
    }

    #[test]
    fn one_article_does_not_fill_the_page() {
        let mk = |i: u64, link: &str| Look { id: format!("{i}"), source: link.into(), title: "t".into(), by: String::new(), article: "a".into(), link: link.into(), published: Utc::now(), src: String::new(), small: String::new(), w: 1200, h: 800, said: vec![], told: vec![], rooms: vec!["kitchen".into()], clear: vec![0.6], topics: vec![], kinds: vec![], good: 0.5, colours: vec![], hash: i * 977 };
        let all: Vec<Look> = (0..30).map(|i| mk(i, "one")).chain((30..36).map(|i| mk(i, &format!("other{i}")))).collect();
        let f = search(&all, &HashMap::new(), &Ask::default(), &HashMap::new(), Utc::now());
        assert_eq!(f.total, 36);
        assert!(f.looks[..8].iter().filter(|l| l.link != "one").count() >= 5);
    }

    #[test]
    fn floors_are_found_by_the_room_they_are_in() {
        let l = |id: &str, rooms: &[&str], kinds: &[&str], good: f32| Look { id: id.into(), source: id.into(), title: "t".into(), by: String::new(), article: "a".into(), link: id.into(), published: Utc::now(), src: String::new(), small: String::new(), w: 1200, h: 800, said: vec![], told: vec![], rooms: rooms.iter().map(|r| r.to_string()).collect(), clear: vec![0.6; rooms.len()], topics: vec!["marble".into()], kinds: kinds.iter().map(|r| r.to_string()).collect(), good, colours: vec![], hash: 1 };
        let mut all = vec![l("a", &["kitchen", "floor"], &["floor/checker"], 0.1), l("b", &["bath", "floor"], &["floor/checker"], 0.3), l("c", &["kitchen"], &[], 0.2)];
        let get = |ask: Ask| search(&all, &HashMap::new(), &ask, &HashMap::new(), Utc::now()).looks.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        assert_eq!(get(Ask { room: "floor".into(), also: "kitchen".into(), ..Default::default() }), ["a"]);
        assert_eq!(get(Ask { kind: "floor/checker".into(), ..Default::default() }).len(), 2);
        assert_eq!(get(Ask { q: "bathroom marble".into(), ..Default::default() }), ["b"]);
        grade(&mut all);
        assert_eq!((all[0].good, all[1].good, all[2].good), (0.0, 0.0, 1.0));
    }

    #[test]
    fn takes_the_credit_out_of_the_caption() {
        let c = |t: &str| { let (a, b) = credit(t); (a, b) };
        let is = |t: &str, a: &str, b: &str| assert_eq!(c(t), (a.to_string(), b.to_string()));
        is("The main ensuite. (Photography: Simon W | Styling: Woods)", "The main ensuite.", "Simon W | Styling: Woods");
        is("(Image credit: Future PLC/David Giles)", "", "Future PLC/David Giles");
        is("Photo by Kevin Scott", "", "Kevin Scott");
        is("(Above) a marble mosaic in Nashville", "A marble mosaic in Nashville", "");
        is("3. More room for whimsy", "More room for whimsy", "");
        is("Image Credits: freepik.com", "", "freepik.com");
        is("Photograph showing a timber-clad house", "Photograph showing a timber-clad house", "");
        is("7 beautiful examples", "7 beautiful examples", "");
    }
}
