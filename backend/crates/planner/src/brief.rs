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
        if !ok(self.plot_width, 4.5, 60.0) || !ok(self.plot_depth, 6.0, 90.0) {
            return Some("Give a plot between 15 and 195 feet wide and between 20 and 295 feet deep.".into());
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
        None
    }

    pub fn wish(&self, r: WishRoom) -> (i8, Option<usize>) {
        self.wishes.iter().rev().find(|w| w.room == r).map_or((0, None), |w| (w.size.clamp(-1, 2), w.side.map(|s| s as usize)))
    }
}
