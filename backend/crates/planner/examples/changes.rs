//! How often a change of one room does what was asked, on common plots:
//! `cargo run -p planner --example changes -- 30 40 2 3` (feet, floors, bedrooms)
use planner::brief::{Side, Wish, WishRoom as W};
use planner::{Brief, Choice, suggest_with};

fn mean(c: &Choice, word: &str) -> f64 {
    let v: Vec<f64> = c.plans.iter().flat_map(|p| &p.rooms).filter(|r| r.name.to_lowercase().contains(word) && !r.name.contains("toilet")).map(|r| r.area()).collect();
    v.iter().sum::<f64>() / v.len().max(1) as f64
}
/// Clear distance from the four outer walls: front, right, back, left.
fn gaps(c: &Choice, word: &str) -> Vec<[f64; 4]> {
    let h = &c.house;
    c.plans.iter().flat_map(|p| &p.rooms).filter(|r| r.name.to_lowercase().contains(word) && !r.name.contains("toilet")).map(|r| {
        let e = |f: fn(&geometry::Point) -> f64, a: fn(f64, f64) -> f64, s: f64| r.polygon.iter().map(f).fold(s, a);
        [e(|q| q.y, f64::min, 1e9) - h.y, h.x + h.width - e(|q| q.x, f64::max, -1e9), h.y + h.depth - e(|q| q.y, f64::max, -1e9), e(|q| q.x, f64::min, 1e9) - h.x]
    }).collect()
}

fn main() {
    let ft = 0.3048;
    let a: Vec<u32> = std::env::args().skip(1).filter_map(|x| x.parse().ok()).collect();
    let [w, d, floors, beds] = a[..] else { panic!("width depth floors bedrooms") };
    let (w, d) = (f64::from(w), f64::from(d));
    {
        let b = Brief { plot_width: w * ft, plot_depth: d * ft, floors, bedrooms: beds, bathrooms: beds, ..Brief::default() };
        let Some(old) = suggest_with(&b, 1, None, 200).unwrap().choices.into_iter().next() else { return };
        for (room, word) in [(W::Living, "living"), (W::Kitchen, "kitchen"), (W::MasterBedroom, "master"), (W::Pooja, "pooja"), (W::Utility, "utility")] {
            let t = std::time::Instant::now();
            let mut line = format!("{w}x{d} {word:8} {:5.1}", mean(&old, word));
            for size in [1, -1] {
                let s = suggest_with(&Brief { wishes: vec![Wish { room, size, side: None }], ..b.clone() }, 2, Some(&old.saved), 200).unwrap();
                line += &s.choices.first().map_or(" none".into(), |c| format!(" {size:+}:{:5.1}", mean(c, word)));
            }
            for (side, name) in [(Side::Front, "front"), (Side::Back, "back"), (Side::Left, "left"), (Side::Right, "right")] {
                let s = suggest_with(&Brief { wishes: vec![Wish { room, size: 0, side: Some(side) }], ..b.clone() }, 2, Some(&old.saved), 200).unwrap();
                let met = s.choices.first().is_some_and(|c| gaps(c, word).iter().any(|g| g[side as usize] < 0.4));
                line += &format!(" {name}:{}", if met { "ok" } else if s.advice.iter().any(|a| a.text.contains("found no plan")) { "said" } else { "NO" });
            }
            println!("{line} {:.0?}", t.elapsed());
        }
    }
}
