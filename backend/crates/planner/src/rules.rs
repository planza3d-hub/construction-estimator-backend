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

/// How much may be built on the plot in all.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limit {
    /// Floor area of all floors ÷ plot area. None: the place sets no such limit.
    pub far: Option<f64>,
    /// Largest share of the plot under the house, %.
    pub cover: Option<f64>,
    pub place: String,
    pub source: String,
    pub link: String,
    /// The road counts here and its width was not given: a narrow one was assumed.
    pub road_assumed: bool,
    /// Stairs and lifts are not counted.
    pub stairs_free: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Usual {
    /// None: we hold no figure for this place.
    pub limit: Option<Limit>,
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

#[derive(Deserialize)]
struct FarBook {
    places: Vec<FarPlace>,
}

#[derive(Deserialize)]
struct FarPlace {
    name: String,
    state: String,
    #[serde(default)]
    states: Vec<String>,
    cities: Vec<String>,
    source: String,
    link: String,
    /// A larger plot never gets less than the largest one of the band before.
    #[serde(default)]
    carry: bool,
    #[serde(default)]
    stairs_free: bool,
    plot: Vec<FarBand>,
    /// By road width, m. The lower of the two counts.
    #[serde(default)]
    road: Vec<FarBand>,
}

#[derive(Deserialize)]
struct FarBand {
    up_to: Option<f64>,
    far: Option<f64>,
    cover: Option<f64>,
}

static FAR: LazyLock<FarBook> = LazyLock::new(|| serde_json::from_str(include_str!("../data/far.json")).expect("far.json"));

/// The floor area limit of a place, where we hold one. `plot` in m², `road` in m.
pub fn limit(state: &str, city: &str, plot: f64, road: Option<f64>) -> Option<Limit> {
    let city = city.trim().to_lowercase();
    let state = state.trim().to_uppercase();
    let p = FAR
        .places
        .iter()
        .find(|p| p.cities.iter().any(|c| city.contains(c.as_str())))
        .or_else(|| FAR.places.iter().find(|p| p.cities.is_empty() && (p.state == state || p.states.contains(&state))))?;
    let row = |list: &[FarBand], v: f64| list.iter().position(|b| b.up_to.is_none_or(|u| v <= u + 0.5));
    let i = row(&p.plot, plot)?;
    let b = &p.plot[i];
    let (mut far, mut cover) = (b.far, b.cover);
    if p.carry
        && let Some(was) = i.checked_sub(1).map(|i| &p.plot[i])
        && let Some(edge) = was.up_to
    {
        far = far.zip(was.far).map(|(f, w)| f.max(w * edge / plot));
        cover = cover.zip(was.cover).map(|(f, w)| f.max(w * edge / plot));
    }
    if !p.road.is_empty() {
        // 9 m is the usual road in a layout
        let by_road = row(&p.road, road.unwrap_or(9.0)).and_then(|i| p.road[i].far);
        far = far.zip(by_road).map(|(a, b)| a.min(b));
    }
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    Some(Limit {
        far: far.map(r),
        cover: cover.map(r),
        place: p.name.clone(),
        source: p.source.clone(),
        link: p.link.clone(),
        stairs_free: p.stairs_free,
        road_assumed: !p.road.is_empty() && road.is_none(),
    })
}

static BOOK: LazyLock<Book> = LazyLock::new(|| serde_json::from_str(include_str!("../data/setbacks.json")).expect("setbacks.json"));

pub fn usual(state: &str, city: &str, width: f64, depth: f64, floors: u32, facing: Dir, road: Option<f64>) -> Usual {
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
        limit: limit(&state, &city, plot, road),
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
        let blr = usual("KA", "Bengaluru", 9.144, 12.192, 2, Dir::S, None);
        assert_eq!((blr.setbacks.front, blr.setbacks.back, blr.setbacks.left, blr.setbacks.right), (0.9, 0.7, 0.0, 0.7));
        let big = usual("KA", "Bangalore South", 15.0, 24.0, 2, Dir::S, None);
        assert_eq!((big.setbacks.front, big.setbacks.left), (2.88, 1.2));
        assert_eq!(usual("DL", "New Delhi", 9.0, 18.0, 3, Dir::N, None).setbacks.front, 3.0);
        assert_eq!(usual("AP", "Guntur", 9.0, 18.0, 2, Dir::N, None).place, "Telangana and Andhra Pradesh");
        let tn = |w, f| usual("TN", "Chennai", w, 15.0, f, Dir::N, None).setbacks;
        assert_eq!((tn(12.0, 2).left, tn(12.0, 2).back, tn(12.0, 3).back), (1.0, 0.0, 1.5));
        assert_eq!(usual("KL", "Kochi", 9.0, 12.0, 1, Dir::W, None).place, "India, general");
    }

    #[test]
    fn the_smaller_of_plot_and_road_limits_the_area() {
        let far = |s, c, plot, road| limit(s, c, plot, road).and_then(|l| l.far);
        assert_eq!(far("KA", "Bengaluru", 111.5, None), Some(1.75));
        assert_eq!(far("KA", "Bengaluru", 600.0, None), Some(1.75), "a narrow road holds a large plot down");
        assert!(limit("KA", "Bengaluru", 600.0, None).unwrap().road_assumed);
        assert_eq!(far("KA", "Bengaluru", 600.0, Some(12.19)), Some(1.75), "a 40 ft road counts as 12 m");
        assert_eq!(far("KA", "Bengaluru", 600.0, Some(15.0)), Some(2.25));
        assert_eq!(far("KA", "Bengaluru", 300.0, Some(30.0)), Some(1.75));
        // a plot just over the edge does not lose what a smaller one gets
        assert_eq!(far("DL", "New Delhi", 101.0, None), Some(3.465));
        assert_eq!(limit("DL", "", 200.0, None).unwrap().cover, Some(75.0));
        assert_eq!(far("TG", "Hyderabad", 200.0, None), None);
        assert!(limit("TG", "Hyderabad", 200.0, None).is_some() && limit("KL", "Kochi", 200.0, None).is_none());
        assert!(limit("KA", "Mysuru", 200.0, None).is_none(), "no figure is better than a wrong one");
    }
}
