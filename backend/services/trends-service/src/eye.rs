//! Recognises what a photo really shows. A vision model (OpenAI CLIP, MIT)
//! turns each picture into 512 numbers; those are compared with the sentences
//! of `words.json`, so a kitchen is filed as a kitchen whatever its caption
//! says, and portraits, products and building sites stay out.
//!
//! The model is fetched once and only loaded while photos are collected.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::DynamicImage;
use image::imageops::FilterType;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::ops::source::Source;

const MODEL: &str = "https://huggingface.co/Xenova/clip-vit-base-patch16/resolve/main/onnx/vision_model.onnx";
const SHA256: &str = "b5170b47c0ecc667c9af5b42ed460c341377706d1466d177798c65fe49ea1e6b";
const SIDE: usize = 224;
const LEN: usize = 512;

/// What a picture shows, as numbers in 1/400.
#[derive(Clone)]
pub struct Eye(pub [i8; LEN]);

impl Serialize for Eye {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(self.0.map(i8::cast_unsigned)))
    }
}

impl<'de> Deserialize<'de> for Eye {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let b = STANDARD.decode(String::deserialize(d)?).map_err(serde::de::Error::custom)?;
        let b: [u8; LEN] = b.try_into().map_err(|_| serde::de::Error::custom("wrong length"))?;
        Ok(Eye(b.map(u8::cast_signed)))
    }
}

impl Eye {
    fn of(v: &[f32]) -> Option<Eye> {
        let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        (v.len() == LEN && long.is_finite() && long > 0.0).then(|| Eye(std::array::from_fn(|i| (v[i] / long * 400.0).round().clamp(-127.0, 127.0) as i8)))
    }

    fn unit(&self) -> [f32; LEN] {
        let v = self.0.map(f32::from);
        let long = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.0);
        v.map(|x| x / long)
    }

    /// 1 for the same picture; about 0.5 for two that have nothing in common.
    pub fn near(&self, o: &Eye) -> f32 {
        let (mut ab, mut aa, mut bb) = (0_i32, 0_i32, 0_i32);
        for (a, b) in self.0.iter().zip(&o.0) {
            let (a, b) = (i32::from(*a), i32::from(*b));
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        ab as f32 / ((aa as f32) * (bb as f32)).sqrt().max(1.0)
    }
}

type Model = TypedRunnableModel<TypedModel>;

/// The model, ready to look.
#[derive(Clone)]
pub struct Vision(Arc<Model>);

impl Vision {
    /// Fetches the model the first time and loads it.
    pub async fn open(http: &reqwest::Client, folder: &Path) -> anyhow::Result<Vision> {
        let file = folder.join("vision.onnx");
        if !tokio::fs::try_exists(&file).await? {
            fetch(http, &file).await.context("the picture recognition could not be fetched")?;
        }
        tokio::task::spawn_blocking(move || Ok(Vision(Arc::new(load(&file)?)))).await?
    }

    pub fn see(&self, img: &DynamicImage) -> Option<Eye> {
        const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
        const SPREAD: [f32; 3] = [0.268_629_54, 0.261_302_6, 0.275_777_1];
        // the whole picture squeezed to a square, so floor and ceiling stay in it
        let small = img.resize_exact(SIDE as u32, SIDE as u32, FilterType::CatmullRom).to_rgb8();
        let x: Tensor = tract_ndarray::Array4::from_shape_fn((1, 3, SIDE, SIDE), |(_, c, y, x)| (f32::from(small.get_pixel(x as u32, y as u32)[c]) / 255.0 - MEAN[c]) / SPREAD[c]).into();
        let out = self.0.run(tvec!(x.into())).ok()?;
        Eye::of(out[0].to_array_view::<f32>().ok()?.as_slice()?)
    }
}

async fn fetch(http: &reqwest::Client, file: &Path) -> anyhow::Result<()> {
    tracing::info!("fetching the picture recognition (345 MB, only once)");
    let part = file.with_extension("part");
    let mut res = http.get(MODEL).timeout(std::time::Duration::from_secs(1800)).send().await?.error_for_status()?;
    let mut out = tokio::fs::File::create(&part).await?;
    let mut sum = Sha256::new();
    while let Some(b) = res.chunk().await? {
        sum.update(&b);
        out.write_all(&b).await?;
    }
    out.flush().await?;
    drop(out);
    let got: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != SHA256 {
        tokio::fs::remove_file(&part).await.ok();
        anyhow::bail!("the file is not the expected one");
    }
    tokio::fs::rename(&part, file).await?;
    Ok(())
}

fn load(file: &Path) -> anyhow::Result<Model> {
    let mut m = tract_onnx::onnx().model_for_path(file)?;
    // one picture at a time: forget the open sizes the file declares
    for i in 0..m.nodes().len() {
        if !m.node(i).op_is::<Source>() {
            for o in 0..m.node(i).outputs.len() {
                m.set_outlet_fact(OutletId::new(i, o), InferenceFact::default())?;
            }
        }
    }
    m.with_input_fact(0, f32::fact([1, 3, SIDE, SIDE]).into())?.into_optimized()?.into_runnable()
}

type Lines = Vec<(String, std::ops::Range<usize>)>;

struct Words {
    /// Group, then what is named, then its sentences.
    groups: HashMap<String, Lines>,
    rows: Vec<[f32; LEN]>,
    /// How well photos usually fit a name, and how much that varies (tools/fit.py).
    usual: HashMap<String, (f32, f32)>,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| {
    let bin = include_bytes!("../words.bin");
    let rows: Vec<[f32; LEN]> = bin.as_chunks::<4>().0.as_chunks::<LEN>().0.iter().map(|r| r.map(f32::from_le_bytes)).collect();
    // the order of the file is the order of the rows
    let mut at = 0;
    let named: Ordered<Ordered<Vec<String>>> = serde_json::from_str(include_str!("../words.json")).expect("words.json");
    let groups = named.0.into_iter().map(|(g, m)| {
        let lines = m.0.into_iter().map(|(k, l)| {
            let from = at;
            at += l.len();
            (k, from..at)
        });
        (g, lines.collect())
    });
    Words { groups: groups.collect(), rows, usual: serde_json::from_str(include_str!("../words.fit.json")).expect("words.fit.json") }
});

/// A JSON object in the order it is written.
struct Ordered<T>(Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for V<T> {
            type Value = Ordered<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(e) = m.next_entry()? {
                    out.push(e);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V(std::marker::PhantomData))
    }
}

/// How well a picture fits each name of a group: its best sentence.
fn fits(eye: &[f32; LEN], group: &str) -> Vec<(&'static str, f32)> {
    let w = &*WORDS;
    let dot = |r: &[f32; LEN]| r.iter().zip(eye).map(|(a, b)| a * b).sum::<f32>();
    w.groups.get(group).into_iter().flatten().map(|(k, r)| (k.as_str(), w.rows[r.clone()].iter().map(dot).fold(-1.0, f32::max))).collect()
}

/// Better than usual, in steps of the usual difference.
fn above(key: &str, s: f32) -> f32 {
    WORDS.usual.get(key).map_or(0.0, |(m, d)| (s - m) / d)
}

/// Names of a group that fit clearly better than usual and are not far from the best, the best first.
fn stands_out(eye: &[f32; LEN], group: &str, least: f32, most: usize, words: &str) -> Vec<String> {
    let l = fits(eye, group);
    let top = l.iter().map(|x| x.1).fold(-1.0, f32::max);
    let mut z: Vec<(&str, f32)> = l.into_iter().filter(|x| !x.0.is_empty() && x.1 > top - 0.035).map(|(k, s)| (k, above(&format!("{group}/{k}"), s) + if named(group, k, words) { 1.5 } else { 0.0 })).filter(|x| x.1 >= least).collect();
    z.sort_by(|a, b| b.1.total_cmp(&a.1));
    z.into_iter().take(most).map(|x| x.0.to_string()).collect()
}

/// The caption says so too.
fn named(group: &str, kind: &str, words: &str) -> bool {
    const SAID: &[(&str, &str, &[&str])] = &[
        ("kitchen", "island", &["island"]), ("kitchen", "shaker", &["shaker"]), ("kitchen", "galley", &["galley", "parallel"]), ("kitchen", "l-shape", &["l shaped"]), ("kitchen", "handleless", &["handleless", "italian"]), ("kitchen", "open-shelves", &["open shelves", "open shelving"]),
        ("wardrobe", "walk-in", &["walk in"]), ("wardrobe", "sliding", &["sliding"]), ("wardrobe", "glass", &["glass"]), ("wardrobe", "dresser", &["dressing table", "vanity"]),
        ("pooja", "marble", &["marble"]), ("pooja", "wood", &["teak", "wooden", "carved"]), ("pooja", "backlit", &["backlit", "back lit"]), ("pooja", "doors", &["door", "doors"]),
        ("stairs", "floating", &["floating", "cantilevered"]), ("stairs", "spiral", &["spiral", "curved", "helical"]), ("stairs", "glass-rail", &["glass"]),
        ("floor", "herringbone", &["herringbone", "chevron", "parquet"]), ("floor", "checker", &["checkerboard", "chequerboard", "checkered"]), ("floor", "terrazzo-floor", &["terrazzo"]), ("floor", "terracotta-floor", &["terracotta"]), ("floor", "marble-floor", &["marble"]), ("floor", "pattern-tile", &["patterned tiles", "encaustic", "athangudi", "cement tiles"]), ("floor", "concrete-floor", &["concrete floor"]),
        ("ceiling", "beams", &["beams"]), ("ceiling", "coffered", &["coffered"]), ("ceiling", "vault", &["vaulted"]), ("ceiling", "cove", &["false ceiling", "cove"]),
        ("tv", "tv-wall", &["tv unit", "tv wall", "media wall", "tv cabinet"]), ("tv", "fireplace", &["fireplace"]), ("tv", "bookcase", &["bookcase", "bookshelves"]), ("tv", "double-height", &["double height"]),
        ("bath", "tub", &["bathtub", "tub"]), ("bath", "powder", &["powder room"]), ("bath", "shower", &["shower"]), ("door", "carved", &["carved"]), ("kids", "bunk", &["bunk"]), ("kids", "nursery", &["nursery"]),
        ("balcony", "courtyard", &["courtyard"]), ("balcony", "pergola", &["pergola"]), ("balcony", "pool", &["pool"]), ("parking", "carport", &["carport", "car porch"]), ("parking", "paving", &["driveway", "pavers", "paving"]),
        ("front", "screen", &["jaali", "jali", "louvres", "louvers", "screen"]), ("front", "brick-front", &["brick"]), ("front", "stone-front", &["stone"]), ("front", "concrete-front", &["concrete"]), ("front", "wood-front", &["timber", "wood", "larch", "cedar"]),
    ];
    SAID.iter().any(|(g, k, w)| *g == group && *k == kind && w.iter().any(|w| words.contains(&format!(" {w} "))))
}

fn mean(eye: &[f32; LEN], group: &str) -> f32 {
    let w = &*WORDS;
    let r = w.groups[group][0].1.clone();
    let n = r.len() as f32;
    w.rows[r].iter().map(|r| r.iter().zip(eye).map(|(a, b)| a * b).sum::<f32>()).sum::<f32>() / n
}

/// Chances that add up to 1, the likeliest first.
fn chances(mut l: Vec<(&'static str, f32)>) -> Vec<(&'static str, f32)> {
    let top = l.iter().map(|x| x.1).fold(f32::MIN, f32::max);
    l.iter_mut().for_each(|x| x.1 = ((x.1 - top) * 100.0).exp());
    let all: f32 = l.iter().map(|x| x.1).sum();
    l.iter_mut().for_each(|x| x.1 /= all);
    l.sort_by(|a, b| b.1.total_cmp(&a.1));
    l
}

#[derive(Debug, Default, Clone)]
pub struct Seen {
    /// Room or part and how clearly it is shown (0 to 1), the clearest room first.
    pub rooms: Vec<(String, f32)>,
    pub topics: Vec<String>,
    /// Kinds of that room or part: `kitchen/island`.
    pub kinds: Vec<String>,
    /// How attractive, about -2 to 8.
    pub quality: f32,
}

const OUTSIDE: [&str; 3] = ["front", "balcony", "parking"];

/// Reads a picture; `said` are the rooms its caption names and `words` the caption
/// itself, in plain form. Nothing for what is no place in a home.
pub fn judge(eye: &Eye, said: &[String], words: &str) -> Option<Seen> {
    let e = eye.unit();
    let caption = |r: &str| said.iter().any(|s| s == r);
    let mut all: Vec<(&str, f32)> = fits(&e, "room").into_iter().map(|(r, s)| (r, if caption(r) { s + 0.012 } else { s })).collect();
    let rooms: Vec<&str> = all.iter().map(|r| r.0).collect();
    all.extend(fits(&e, "junk"));
    let p = chances(all);
    let junk: f32 = p.iter().filter(|x| !rooms.contains(&x.0)).map(|x| x.1).sum();
    let quality = (mean(&e, "good") - mean(&e, "bad")) * 100.0;
    let (first, sure) = p[0];
    if !rooms.contains(&first) || sure < 0.42 || junk > 0.45 || quality < 1.0 {
        return None;
    }
    let plain: HashMap<&str, f32> = fits(&e, "plain").into_iter().collect();
    let part: HashMap<&str, f32> = fits(&e, "part").into_iter().map(|(k, s)| (k, s - plain[k])).collect();
    if part["collage"] > -0.012 {
        return None;
    }
    let mut out = Seen { rooms: vec![(first.into(), sure)], quality, ..Default::default() };
    out.rooms.extend(p.iter().skip(1).filter(|x| x.1 > 0.22 && rooms.contains(&x.0)).map(|x| (x.0.into(), x.1)));
    for id in ["floor", "ceiling", "paint"] {
        let z = above(&format!("part/{id}"), part[id] + if caption(id) { 0.012 } else { 0.0 });
        if z >= 1.0 && !OUTSIDE.contains(&first) {
            out.rooms.push((id.into(), (z / 3.0).min(1.0)));
        }
    }
    for (group, least, most) in [("style", 1.1, 1), ("material", 1.3, 2), ("element", 1.3, 2)] {
        out.topics.extend(stands_out(&e, group, least, most, words));
    }
    for (room, _) in &out.rooms {
        out.kinds.extend(stands_out(&e, room, 0.9, 2, words).into_iter().map(|k| format!("{room}/{k}")));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn like(group: &str, name: &str) -> Eye {
        let w = &*WORDS;
        let r = w.groups[group].iter().find(|x| x.0 == name).unwrap().1.start;
        // a sentence and a picture never come close; leaning towards what is good is enough here
        let good = &w.rows[w.groups["good"][0].1.start];
        Eye::of(&std::array::from_fn::<f32, LEN, _>(|i| w.rows[r][i] + good[i] * 0.4)).unwrap()
    }

    #[test]
    fn every_sentence_has_its_numbers() {
        let w = &*WORDS;
        assert_eq!(w.groups.values().flatten().map(|l| l.1.len()).sum::<usize>(), w.rows.len());
        assert!(w.rows.iter().all(|r| (r.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 0.01));
        assert!(w.groups["part"].iter().all(|p| w.groups["plain"].iter().any(|q| q.0 == p.0)));
        // every topic it can name is a topic of the page
        for g in ["style", "material", "element"] {
            assert!(w.groups[g].iter().all(|(k, _)| k.is_empty() || crate::topics::TOPICS.iter().any(|t| t.id == k && t.kind == g)), "{g}");
        }
        for (r, _) in crate::looks::ROOMS {
            assert!(w.groups[*r].iter().all(|(k, _)| w.usual.contains_key(&format!("{r}/{k}"))), "{r}: run tools/fit.py");
        }
        assert!(crate::looks::ROOMS.iter().all(|(r, _)| w.groups.contains_key(*r)));
    }

    #[test]
    fn a_kitchen_is_a_kitchen_and_a_portrait_is_nothing() {
        let k = judge(&like("room", "kitchen"), &[], "").unwrap();
        assert_eq!(k.rooms[0].0, "kitchen");
        // the caption helps where two kinds look alike
        assert!(judge(&like("kitchen", "island"), &[], " a red island ").unwrap().kinds.contains(&"kitchen/island".to_string()));
        assert!(judge(&like("junk", "people"), &["kitchen".into()], "").is_none());
        assert!(judge(&like("bad", ""), &["kitchen".into()], "").is_none());
    }

    #[test]
    fn is_stored_as_short_text() {
        let e = like("room", "bath");
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.len() < 700);
        let back: Eye = serde_json::from_str(&s).unwrap();
        assert!((back.near(&e) - 1.0).abs() < 1e-4 && e.near(&like("room", "front")) < 0.95);
        assert!(serde_json::from_str::<Eye>("\"AAAA\"").is_err());
    }
}
