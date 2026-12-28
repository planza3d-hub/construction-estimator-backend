use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::rules::Setbacks;
use crate::vastu::Dir;

/// Everything asked from the client. Lengths in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brief {
    /// Along the road.
    pub plot_width: f64,
    pub plot_depth: f64,
    /// The side of the plot where the road is.
    pub facing: Dir,
    pub state_code: String,
    pub city: String,
    /// Own figures instead of the usual ones for the city.
    pub setbacks: Option<Setbacks>,
    /// Width of the road in front, m; in some cities it sets the area limit.
    pub road_width: Option<f64>,
    /// Own floor area ratio and largest ground cover (%) instead of the usual ones.
    pub far: Option<f64>,
    pub cover: Option<f64>,
    pub floors: u32,
    /// A separate home on every floor (to rent out) instead of one home.
    pub home_per_floor: bool,
    /// Per home.
    pub bedrooms: u32,
    /// Per home, attached ones included.
    pub bathrooms: u32,
    /// One bedroom must be downstairs, for parents or guests. Otherwise
    /// whatever fits best.
    pub ground_bedroom: bool,
    /// Wanted built-up area of all floors together, m².
    pub built_up: Option<f64>,
    pub parking: Parking,
    pub vastu: bool,
    pub dining: Dining,
    pub pooja: bool,
    pub study: bool,
    pub utility: bool,
    pub store: bool,
    pub family: bool,
    pub sitout: bool,
    pub lift: bool,
    pub balconies: u32,
    /// Stairs go on to the roof.
    pub roof_stairs: bool,
    /// Compound wall, gates and paving on the plan.
    pub site_works: bool,
    /// "Bigger kitchen", "living room at the back".
    pub wishes: Vec<Wish>,
}

impl Default for Brief {
    fn default() -> Self {
        Self {
            plot_width: 9.144,
            plot_depth: 12.192,
            facing: Dir::E,
            state_code: String::new(),
            city: String::new(),
            setbacks: None,
            road_width: None,
            far: None,
            cover: None,
            floors: 2,
            home_per_floor: false,
            bedrooms: 3,
            bathrooms: 3,
            ground_bedroom: false,
            built_up: None,
            parking: Parking::Car,
            vastu: true,
            dining: Dining::Auto,
            pooja: true,
            study: false,
            utility: true,
            store: false,
            family: false,
            sitout: false,
            lift: false,
            balconies: 1,
            roof_stairs: true,
            site_works: true,
            wishes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Parking {
    None,
    Bikes,
    Car,
    TwoCars,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dining {
    /// Whatever fits best.
    Auto,
    Separate,
    WithLiving,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Wish {
    pub room: WishRoom,
    /// −1 smaller, 0 as usual, 1 bigger, 2 much bigger.
    #[serde(default)]
    pub size: i8,
    #[serde(default)]
    pub side: Option<Side>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WishRoom {
    Living,
    Dining,
    Kitchen,
    MasterBedroom,
    Bedrooms,
    Bathrooms,
    Pooja,
    Study,
    Utility,
    Store,
    Family,
    Parking,
    Balcony,
    Stairs,
}

/// Seen from the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Front,
    Right,
    Back,
    Left,
}

impl Brief {
    /// What is wrong with the figures themselves, in words for the client.
    pub fn problem(&self) -> Option<String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !ok(self.plot_width, 3.6, 60.0) || !ok(self.plot_depth, 6.0, 90.0) {
            return Some("Give a plot between 12 and 195 feet wide and between 20 and 295 feet deep.".into());
        }
        if !(1..=4).contains(&self.floors) {
            return Some("Choose 1 to 4 floors.".into());
        }
        if !(1..=8).contains(&self.bedrooms) || !(1..=10).contains(&self.bathrooms) {
            return Some("Choose 1 to 8 bedrooms and 1 to 10 bathrooms.".into());
        }
        if self.balconies > 6 || self.wishes.len() > 20 {
            return Some("Choose up to 6 balconies.".into());
        }
        if self.built_up.is_some_and(|a| !ok(a, 20.0, 10_000.0)) {
            return Some("The built-up area looks wrong. Give the total of all floors.".into());
        }
        if let Some(s) = &self.setbacks
            && ![s.front, s.back, s.left, s.right].iter().all(|v| ok(*v, 0.0, 30.0))
        {
            return Some("The open spaces must be between 0 and 30 m.".into());
        }
        if self.road_width.is_some_and(|v| !ok(v, 1.0, 120.0)) || self.far.is_some_and(|v| !ok(v, 0.1, 15.0)) || self.cover.is_some_and(|v| !ok(v, 5.0, 100.0)) {
            return Some("Check the road width, the FAR (0.1 to 15) and the ground coverage (5 to 100%).".into());
        }
        None
    }

    /// The area limits that count: own figures, else the usual ones of the place.
    pub fn limits(&self) -> (Option<f64>, Option<f64>) {
        let l = crate::rules::limit(&self.state_code, &self.city, self.plot_width * self.plot_depth, self.road_width);
        (self.far.or(l.as_ref().and_then(|l| l.far)), self.cover.or(l.and_then(|l| l.cover)))
    }
    /// Whether stairs and lifts stay out of the floor area ratio here.
    pub fn stairs_free(&self) -> bool {
        crate::rules::limit(&self.state_code, &self.city, self.plot_width * self.plot_depth, self.road_width).is_some_and(|l| l.stairs_free)
    }
    /// The most that may be built in all, without covered parking, m².
    pub fn allowed(&self) -> Option<f64> {
        self.limits().0.map(|f| f * self.plot_width * self.plot_depth)
    }

    pub fn wish(&self, r: WishRoom) -> (i8, Option<usize>) {
        self.wishes.iter().rev().find(|w| w.room == r).map_or((0, None), |w| (w.size.clamp(-1, 2), w.side.map(|s| s as usize)))
    }
}
