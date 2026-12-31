//! The limits a design is checked against, and where each one comes from.
//! Local figures first; the Model Building Bye-Laws 2016 where we hold none.

use std::sync::LazyLock;

use planner::vastu::Dir;
use serde::{Deserialize, Serialize};

use crate::setup::{Free, Own, Setup};

pub const MODEL: &str = "Model Building Bye-Laws 2016";
pub const MODEL_LINK: &str = "https://www.mohua.gov.in/static/uploads/2026/07/0e33558a9326c8a89f945cae00cc3647.pdf";

#[derive(Deserialize)]
struct Book {
    places: Vec<Place>,
}

/// What we know about one place.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing)]
    pub state: String,
    #[serde(skip_serializing)]
    pub states: Vec<String>,
    #[serde(skip_serializing)]
    pub cities: Vec<String>,
    pub office: String,
    pub portal: String,
    pub url: String,
    pub format: String,
    pub format_note: String,
    /// Colour number of a home in an eDCR file.
    pub colour: Option<u8>,
    pub signs: String,
    pub time: String,
    pub validity_years: Option<u32>,
    #[serde(skip_serializing)]
    height: Vec<HeightRow>,
    #[serde(skip_serializing)]
    height_source: String,
    #[serde(skip_serializing)]
    height_link: String,
    #[serde(skip_serializing)]
    cars: Vec<CarRow>,
    #[serde(skip_serializing)]
    car_per_m2: Option<f64>,
    #[serde(skip_serializing)]
    car_per_home_m2: Option<f64>,
    #[serde(skip_serializing)]
    car_house_most: Option<u32>,
    #[serde(skip_serializing)]
    car_house_plot: Option<f64>,
    #[serde(skip_serializing)]
    cars_source: String,
    #[serde(skip_serializing)]
    cars_link: String,
    #[serde(skip_serializing)]
    rwh_plot: Option<f64>,
    #[serde(skip_serializing)]
    rwh_source: String,
    #[serde(skip_serializing)]
    solar_plot: Option<f64>,
    #[serde(skip_serializing)]
    solar_home: Option<f64>,
    #[serde(skip_serializing)]
    solar_source: String,
    /// Papers asked for here besides the usual ones.
    pub papers: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct HeightRow {
    /// Plots up to this size, or roads below this width.
    plot: Option<f64>,
    road: Option<f64>,
    limit: f64,
    stilt_free: bool,
    stilt_limit: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CarRow {
    plot: f64,
    cars: u32,
}

static BOOK: LazyLock<Book> = LazyLock::new(|| serde_json::from_str(include_str!("../data/local.json")).expect("local.json"));

pub fn place(state: &str, city: &str) -> &'static Place {
    let (state, city) = (state.trim().to_uppercase(), city.trim().to_lowercase());
    let of = |p: &Place| p.state == state || p.states.contains(&state);
    let all = &BOOK.places;
    all.iter()
        .find(|p| of(p) && !city.starts_with("navi ") && p.cities.iter().any(|c| city.contains(c.as_str())))
        .or_else(|| all.iter().find(|p| p.cities.is_empty() && !p.state.is_empty() && of(p)))
        .unwrap_or_else(|| all.last().expect("the general entry"))
}

/// Where a limit comes from.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct From {
    pub text: String,
    pub link: String,
    /// "own", "local" or "model".
    pub kind: String,
    /// False: a general guide or a figure to confirm with the office.
    pub sure: bool,
}

impl From {
    pub fn own(o: &Own) -> From {
        From { text: if o.source.trim().is_empty() { "Entered by you".into() } else { o.source.trim().into() }, link: String::new(), kind: "own".into(), sure: true }
    }
    pub fn local(text: &str, link: &str, sure: bool) -> From {
        From { text: text.into(), link: link.into(), kind: "local".into(), sure }
    }
    pub fn model(clause: &str) -> From {
        From { text: format!("{MODEL}, {clause}"), link: MODEL_LINK.into(), kind: "model".into(), sure: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Limit {
    /// None: no limit here, or none known. `from` says which.
    pub value: Option<f64>,
    pub from: From,
    /// We hold no figure: somebody has to look it up.
    pub unknown: bool,
}

impl Limit {
    fn of(v: f64, from: From) -> Limit {
        Limit { value: Some(v), from, unknown: false }
    }
    fn none() -> Limit {
        Limit { value: None, from: From::default(), unknown: true }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Limits {
    /// Front, right, back, left.
    pub setbacks: [Limit; 4],
    pub far: Limit,
    pub cover: Limit,
    pub height: Limit,
    /// The stilt floor is not counted in the height.
    pub height_without_stilt: bool,
    pub cars: Limit,
    /// Plot size from which it is asked for; value 1 = needed here.
    pub rwh: Limit,
    pub solar: Limit,
    pub free: Free,
}

pub struct Site {
    pub plot: f64,
    pub width: f64,
    pub depth: f64,
    pub floors: u32,
    pub stilt: bool,
    /// Widest road, m.
    pub road: Option<f64>,
    /// Which way the front looks.
    pub facing: Dir,
    /// Front open space as designed, m.
    pub front: f64,
    pub built: f64,
    pub home: f64,
    pub single: bool,
}

pub fn limits(state: &str, city: &str, s: &Setup, t: &Site) -> Limits {
    let p = place(state, city);
    // its own corporation, not Mumbai
    let city = if city.trim().to_lowercase().starts_with("navi ") { "" } else { city };
    let own = From::own(&s.own);
    let usual = planner::rules::usual(state, city, t.width, t.depth, t.floors, t.facing, t.road);
    let r = |v: f64| (v * 100.0).round() / 100.0;
    let from = From::local(&usual.source, &usual.link, usual.sure);
    let sides = usual.setbacks.sides();
    let setbacks = std::array::from_fn(|i| s.own.setbacks[i].map_or_else(|| Limit::of(r(sides[i]), from.clone()), |v| Limit::of(v, own.clone())));
    let l = usual.limit.as_ref();
    let local = |l: &planner::rules::Limit| From::local(&l.source, &l.link, !l.road_assumed);
    let pick = |mine: Option<f64>, theirs: Option<f64>| match (mine, l) {
        (Some(v), _) => Limit::of(v, own.clone()),
        // the place is known and sets no such limit
        (None, Some(l)) => Limit { value: theirs, from: local(l), unknown: false },
        _ => Limit::none(),
    };
    let far = pick(s.own.far, l.and_then(|l| l.far));
    let cover = pick(s.own.cover, l.and_then(|l| l.cover));

    let row = p.height.iter().find(|h| h.plot.is_none_or(|q| t.plot <= q + 0.5) && h.road.is_none_or(|w| t.road.is_some_and(|r| r < w)));
    let mut without = false;
    let height = if let Some(v) = s.own.height {
        Limit::of(v, own.clone())
    } else if let Some(h) = row {
        without = h.stilt_free;
        Limit::of(h.stilt_limit.filter(|_| t.stilt).unwrap_or(h.limit), From::local(&p.height_source, &p.height_link, true))
    } else if let Some(w) = t.road {
        Limit::of(r(1.5 * (w + t.front)), From::model("4.29.2: 1.5 × (road width + front open space)"))
    } else {
        Limit::none()
    };

    let cars = if let Some(v) = s.own.cars {
        Limit::of(f64::from(v), own.clone())
    } else if let Some(per) = p.car_per_home_m2 {
        let n = if t.home > per { (t.home / per).ceil() } else { 0.0 };
        let homes = if t.single { 1.0 } else { f64::from(s.units.unwrap_or(1)) };
        let most = p.car_house_most.filter(|_| t.single && p.car_house_plot.is_some_and(|q| t.plot <= q + 0.5)).map_or(f64::MAX, f64::from);
        Limit::of((n * homes).min(most), From::local(&p.cars_source, &p.cars_link, true))
    } else if !p.cars.is_empty() && t.single {
        let v = p.cars.iter().find(|c| t.plot <= c.plot + 0.5).map_or_else(
            || {
                let last = p.cars.last().expect("not empty");
                f64::from(last.cars) + ((t.plot - last.plot) / p.car_per_m2.unwrap_or(100.0)).ceil()
            },
            |c| f64::from(c.cars),
        );
        Limit::of(v, From::local(&p.cars_source, &p.cars_link, true))
    } else if t.plot >= 250.0 && t.single {
        let v = if t.plot <= 300.5 { 2.0 } else { (t.built / 100.0).ceil() };
        Limit::of(v, From::model("Table 3.1"))
    } else if !t.single {
        Limit::of((t.built / 50.0).ceil(), From::model("Table 3.1: 2 car spaces for each 100 m² of floor"))
    } else {
        Limit::none()
    };

    let rwh = p.rwh_plot.map_or_else(
        || Limit::of(f64::from(t.plot >= 100.0), From::model("Table 9.1: plots from 100 m²")),
        |q| Limit::of(f64::from(t.plot >= q), From::local(&p.rwh_source, "", true)),
    );
    let solar = p.solar_plot.map_or_else(Limit::none, |q| Limit::of(f64::from(t.plot > q || p.solar_home.is_some_and(|h| t.home >= h)), From::local(&p.solar_source, "", true)));
    let free = Free {
        parking: Some(s.free.parking.unwrap_or(true)),
        stairs: Some(s.free.stairs.unwrap_or_else(|| l.is_some_and(|l| l.stairs_free))),
        balconies: Some(s.free.balconies.unwrap_or(false)),
    };
    Limits { setbacks, far, cover, height, height_without_stilt: without, cars, rwh, solar, free }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(plot: f64, road: Option<f64>) -> Site {
        Site { plot, width: 9.0, depth: plot / 9.0, floors: 2, stilt: false, road, facing: Dir::S, front: 1.0, built: plot * 1.4, home: plot * 1.4, single: true }
    }

    #[test]
    fn finds_the_place() {
        assert_eq!(place("KA", "Bengaluru").id, "bengaluru");
        assert_eq!(place("KA", "Mysuru").id, "india");
        assert_eq!(place("MH", "Navi Mumbai").id, "maharashtra");
        assert_eq!(place("MH", "Mumbai").id, "mumbai");
        assert_eq!(place("MH", "Pune").id, "maharashtra");
        assert_eq!(place("ML", "Shillong").format, "edcr");
        assert_eq!(place("XX", "").id, "india");
    }

    #[test]
    fn local_figures_win_and_your_own_win_over_them() {
        let s = Setup::default();
        let l = limits("KA", "Bengaluru", &s, &site(111.5, Some(9.0)));
        assert_eq!((l.height.value, l.height_without_stilt, l.cars.value, l.rwh.value), (Some(12.0), true, Some(1.0), Some(0.0)));
        assert_eq!(limits("KA", "Bengaluru", &s, &site(260.0, Some(9.0))).cars.value, Some(3.0));
        // 12 m plots rule does not hold there; the road is not below 9 m
        assert_eq!(limits("KA", "Bengaluru", &s, &site(260.0, Some(9.0))).height.from.kind, "model");
        assert_eq!(limits("KA", "Bengaluru", &s, &site(260.0, Some(8.0))).height.value, Some(15.0));
        let mine = Setup { own: Own { far: Some(1.5), cars: Some(2), setbacks: [Some(3.0), None, None, None], source: "Sanction letter".into(), ..Default::default() }, ..Default::default() };
        let l = limits("KA", "Bengaluru", &mine, &site(111.5, None));
        assert_eq!((l.far.value, l.cars.value, l.setbacks[0].value, l.setbacks[2].value), (Some(1.5), Some(2.0), Some(3.0), Some(0.7)));
        assert_eq!((l.far.from.kind.as_str(), l.far.from.text.as_str(), l.setbacks[2].from.kind.as_str()), ("own", "Sanction letter", "local"));
    }

    #[test]
    fn an_unknown_limit_says_so() {
        let l = limits("KL", "Kochi", &Setup::default(), &site(200.0, None));
        assert!(l.far.unknown && l.height.unknown && l.cars.unknown);
        let l = limits("TG", "Hyderabad", &Setup::default(), &site(200.0, None));
        assert!(!l.far.unknown && l.far.value.is_none(), "known to have none");
        let tn = limits("TN", "Chennai", &Setup::default(), &site(200.0, Some(6.0)));
        assert_eq!((tn.cars.value, tn.height.value, tn.rwh.value), (Some(2.0), Some(14.0), Some(1.0)));
        assert_eq!(limits("DL", "Delhi", &Setup::default(), &site(280.0, None)).cars.value, Some(2.0));
    }
}
