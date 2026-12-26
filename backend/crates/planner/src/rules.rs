//! Open space to keep on each side of the house. The figures are starting
//! values from published summaries; the user can change every one.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::vastu::{Dir, dir_of};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Setbacks {
    pub front: f64,
    pub back: f64,
    /// Seen from the road.
    pub left: f64,
    pub right: f64,
}

impl Setbacks {
    /// Sides 0 front, 1 right, 2 back, 3 left.
    pub fn sides(&self) -> [f64; 4] {
        [self.front, self.right, self.back, self.left]
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Usual {
    pub setbacks: Setbacks,
    pub place: String,
    pub source: String,
    pub link: String,
    /// False when the source is a general guide or sources disagree.
    pub sure: bool,
}

#[derive(Deserialize)]
struct Book {
    areas: Vec<Area>,
}

#[derive(Deserialize)]
struct Area {
    id: String,
    name: String,
    state: String,
    #[serde(default)]
    states: Vec<String>,
    cities: Vec<String>,
    source: String,
    link: String,
    sure: bool,
    #[serde(default)]
    bands: Vec<Band>,
    by_height: Option<ByHeight>,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Band {
    up_to: Option<f64>,
    front: f64,
    back: f64,
    side1: f64,
    side2: f64,
    front_pct: f64,
    back_pct: f64,
    side_pct: f64,
}

#[derive(Deserialize)]
struct ByHeight {
    front: f64,
    low: Low,
    high: Low,
    narrow: f64,
}

#[derive(Deserialize)]
struct Low {
    back: f64,
    side: f64,
}

static BOOK: LazyLock<Book> = LazyLock::new(|| serde_json::from_str(include_str!("../data/setbacks.json")).expect("setbacks.json"));

pub fn usual(state: &str, city: &str, width: f64, depth: f64, floors: u32, facing: Dir) -> Usual {
    let city = city.trim().to_lowercase();
    let state = state.trim().to_uppercase();
    let area = BOOK
        .areas
        .iter()
        .find(|a| !a.cities.is_empty() && a.cities.iter().any(|c| city.contains(c.as_str())))
        .or_else(|| BOOK.areas.iter().find(|a| a.cities.is_empty() && !a.state.is_empty() && (a.state == state || a.states.contains(&state))))
        .unwrap_or_else(|| BOOK.areas.iter().find(|a| a.id == "india").expect("general rule"));
    let plot = width * depth;
    let (front, back, one, other) = if let Some(h) = &area.by_height {
        // up to two floors stay below 7 m
        let l = if floors <= 2 { &h.low } else { &h.high };
        (h.front, l.back, l.side, if width > h.narrow { l.side } else { 0.0 })
    } else {
        let b = area.bands.iter().find(|b| b.up_to.is_none_or(|u| plot <= u + 0.5)).expect("last band is open");
        if b.front_pct > 0.0 {
            (depth * b.front_pct / 100.0, depth * b.back_pct / 100.0, width * b.side_pct / 100.0, width * b.side_pct / 100.0)
        } else {
            (b.front, b.back, b.side1, b.side2)
        }
    };
    // the wider side goes north or east: more light there, and as vastu likes it
    let right_first = matches!(dir_of(facing, 1), Dir::N | Dir::E);
    let r = |v: f64| (v * 100.0).round() / 100.0;
    let (left, right) = if right_first { (other, one) } else { (one, other) };
    Usual {
        setbacks: Setbacks { front: r(front), back: r(back), left: r(left), right: r(right) },
        place: area.name.clone(),
        source: area.source.clone(),
        link: area.link.clone(),
        sure: area.sure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_city_then_the_state_then_the_country() {
        let blr = usual("KA", "Bengaluru", 9.144, 12.192, 2, Dir::S);
        assert_eq!((blr.setbacks.front, blr.setbacks.back, blr.setbacks.left, blr.setbacks.right), (0.9, 0.7, 0.0, 0.7));
        let big = usual("KA", "Bangalore South", 15.0, 24.0, 2, Dir::S);
        assert_eq!((big.setbacks.front, big.setbacks.left), (2.88, 1.2));
        assert_eq!(usual("DL", "New Delhi", 9.0, 18.0, 3, Dir::N).setbacks.front, 3.0);
        assert_eq!(usual("AP", "Guntur", 9.0, 18.0, 2, Dir::N).place, "Telangana and Andhra Pradesh");
        let tn = |w, f| usual("TN", "Chennai", w, 15.0, f, Dir::N).setbacks;
        assert_eq!((tn(12.0, 2).left, tn(12.0, 2).back, tn(12.0, 3).back), (1.0, 0.0, 1.5));
        assert_eq!(usual("KL", "Kochi", 9.0, 12.0, 1, Dir::W).place, "India, general");
    }
}
