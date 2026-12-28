//! Which rooms go on which floor, and how big each one should be.
//! Smallest sizes follow the National Building Code (2016); usual sizes are
//! those common in Indian homes.

use geometry::RoomKind;
use serde::{Deserialize, Serialize};

use crate::brief::{Brief, Dining, Parking, WishRoom};
use crate::vastu::Thing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum K {
    Living,
    LivingDining,
    Dining,
    Kitchen,
    Master,
    Bed,
    /// Attached to the bedroom `owner`.
    Bath,
    /// For everybody.
    Common,
    Pooja,
    Study,
    Utility,
    Store,
    Family,
    /// A room large homes have besides: theatre, gym, library.
    Den,
    /// Walk-in wardrobe of the bedroom `owner`.
    Dressing,
    Passage,
    /// Stairs, with the lift beside them.
    Core,
    Parking,
    Sitout,
    Balcony,
    Terrace,
}

impl K {
    /// Rooms you walk through to reach others.
    pub fn hub(self) -> bool {
        matches!(self, K::Living | K::LivingDining | K::Dining | K::Family | K::Passage)
    }
    /// No walls to the ceiling on the outside.
    pub fn open(self) -> bool {
        matches!(self, K::Parking | K::Sitout | K::Balcony | K::Terrace)
    }
    pub fn wet(self) -> bool {
        matches!(self, K::Bath | K::Common | K::Kitchen | K::Utility)
    }
    pub fn bath(self) -> bool {
        matches!(self, K::Bath | K::Common)
    }
    pub fn sleeps(self) -> bool {
        matches!(self, K::Master | K::Bed)
    }
    pub fn thing(self) -> Option<Thing> {
        Some(match self {
            K::Living | K::LivingDining | K::Family => Thing::Living,
            K::Dining => Thing::Dining,
            K::Kitchen => Thing::Kitchen,
            K::Master => Thing::Master,
            K::Bed => Thing::Bedroom,
            K::Bath | K::Common => Thing::Toilet,
            K::Pooja => Thing::Pooja,
            K::Study => Thing::Study,
            K::Utility => Thing::Utility,
            K::Store => Thing::Store,
            K::Core => Thing::Stairs,
            K::Parking => Thing::Parking,
            K::Sitout | K::Balcony | K::Terrace => Thing::Open,
            K::Passage | K::Den | K::Dressing => return None,
        })
    }
    pub fn kind(self) -> RoomKind {
        match self {
            K::Living | K::LivingDining => RoomKind::Living,
            K::Dining => RoomKind::Dining,
            K::Kitchen => RoomKind::Kitchen,
            K::Master | K::Bed => RoomKind::Bedroom,
            K::Bath | K::Common => RoomKind::Toilet,
            K::Pooja => RoomKind::Pooja,
            K::Study => RoomKind::Study,
            K::Utility => RoomKind::Utility,
            K::Store => RoomKind::Store,
            K::Family => RoomKind::Hall,
            K::Den | K::Dressing => RoomKind::Other,
            K::Passage => RoomKind::Passage,
            K::Core => RoomKind::Staircase,
            K::Parking => RoomKind::Parking,
            K::Sitout => RoomKind::Verandah,
            K::Balcony => RoomKind::Balcony,
            K::Terrace => RoomKind::Terrace,
        }
    }
}

impl K {
    /// The room a client means when wishing something for it.
    pub fn wish_room(self) -> Option<WishRoom> {
        match self {
            K::Living | K::LivingDining => Some(WishRoom::Living),
            K::Dining => Some(WishRoom::Dining),
            K::Kitchen => Some(WishRoom::Kitchen),
            K::Master => Some(WishRoom::MasterBedroom),
            K::Bed => Some(WishRoom::Bedrooms),
            K::Bath | K::Common => Some(WishRoom::Bathrooms),
            K::Pooja => Some(WishRoom::Pooja),
            K::Study => Some(WishRoom::Study),
            K::Utility => Some(WishRoom::Utility),
            K::Store => Some(WishRoom::Store),
            K::Family => Some(WishRoom::Family),
            K::Parking => Some(WishRoom::Parking),
            K::Balcony => Some(WishRoom::Balcony),
            K::Core => Some(WishRoom::Stairs),
            _ => None,
        }
    }
}

/// One room to place. Sizes are clear, inside the walls: m and m².
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub k: K,
    pub owner: Option<usize>,
    pub name: String,
    pub min_w: f32,
    pub min_a: f32,
    pub target: f32,
    pub max_a: f32,
    pub aspect: f32,
    /// Wanted side of the house (0 front, 1 right, 2 back, 3 left).
    pub side: Option<usize>,
}

pub const STAIR_W: f32 = 1.9;
/// Nine steps of 25 cm, the half landing and the landing in front.
pub const STAIR_L: f32 = 4.15;
/// One straight flight for narrow plots: 17 steps of 25 cm between two landings.
pub const FLIGHT_W: f32 = 1.0;
pub const FLIGHT_L: f32 = 6.05;
/// Lift and the space in front of it, beside the stairs.
pub const LIFT_W: f32 = 1.75;

fn spec(b: &Brief, k: K, name: &str) -> Spec {
    let (min_w, min_a, target, max_a, aspect) = match k {
        K::Living => (3.0, 11.0, 17.0, 34.0, 1.7),
        K::LivingDining => (3.0, 14.5, 22.0, 42.0, 2.0),
        K::Dining => (2.4, 7.5, 10.5, 18.0, 1.7),
        K::Kitchen => (2.1, 5.2, 8.0, 14.0, 1.9),
        K::Master => (3.0, 10.5, 14.5, 24.0, 1.55),
        K::Bed => (2.7, 9.6, 12.0, 19.0, 1.55),
        K::Bath => (1.25, 2.9, 3.8, 6.5, 2.4),
        K::Common => (1.25, 2.9, 3.4, 5.5, 2.4),
        K::Pooja => (1.0, 1.4, 2.4, 5.0, 1.8),
        K::Study => (2.1, 6.0, 8.0, 14.0, 1.7),
        K::Utility => (1.1, 1.8, 3.0, 6.0, 2.8),
        K::Store => (1.2, 2.2, 3.0, 6.0, 2.4),
        K::Family => (2.4, 7.5, 13.0, 26.0, 2.0),
        K::Den => (2.7, 9.0, 16.0, 28.0, 1.8),
        K::Dressing => (1.5, 3.2, 5.0, 9.0, 2.4),
        K::Passage => (1.05, 1.6, 3.5, 9.0, 9.0),
        K::Core => (STAIR_W, STAIR_W * STAIR_L, 8.1, 11.0, 9.0),
        K::Parking => match b.parking {
            Parking::TwoCars => (2.6, 24.0, 27.0, 36.0, 4.0),
            Parking::Bikes => (1.5, 3.4, 5.0, 9.0, 3.0),
            _ => (2.6, 12.9, 14.5, 21.0, 2.6),
        },
        K::Sitout => (1.3, 2.6, 4.5, 10.0, 3.5),
        K::Balcony => (1.1, 2.4, 4.5, 9.0, 5.0),
        K::Terrace => (1.5, 3.0, 9.0, 60.0, 5.0),
    };
    let mut s = Spec { k, owner: None, name: name.into(), min_w, min_a, target, max_a, aspect, side: None };
    if let Some(r) = k.wish_room() {
        let (size, side) = b.wish(r);
        s.side = side;
        if k != K::Core && k != K::Parking {
            let f = [0.85, 1.0, 1.25, 1.5][(size + 1) as usize];
            s.target = (s.target * f).max(s.min_a);
            s.max_a *= if size > 0 { f } else { 1.0 };
            if size > 0 {
                s.min_a = s.min_a.max(s.target * 0.8);
            }
            if size < 0 {
                s.max_a = s.target * 1.15;
            }
        }
    }
    if k == K::Core && b.lift {
        s.min_w += LIFT_W;
        s.min_a = s.min_w * STAIR_L;
        s.target = s.min_a * 1.02;
        s.max_a = s.min_a * 1.35;
    }
    s
}

/// The rooms of every floor. `yard`: the car stands in front of the house.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub floors: Vec<Vec<Spec>>,
    pub yard: bool,
    /// Rooms nobody asked for by name, put in because the home is that large.
    pub added: Vec<String>,
}

/// How a program may differ from another for the same brief.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Way {
    pub yard: bool,
    pub open_dining: bool,
    pub passage: bool,
    /// Bedrooms on the ground floor.
    pub ground: u32,
    /// Smaller rooms, for plots where the usual ones do not fit.
    #[serde(default)]
    pub compact: bool,
    /// One straight flight of stairs instead of two beside each other.
    #[serde(default)]
    pub straight: bool,
}

/// Bathrooms per floor. Every floor somebody sleeps or sits on gets one first.
fn share_baths(beds: &[u32], ground_living: bool, total: u32) -> Vec<u32> {
    let mut t = vec![0; beds.len()];
    let mut left = total;
    let mut give = |t: &mut Vec<u32>, i: usize| {
        if left > 0 {
            t[i] += 1;
            left -= 1;
        }
    };
    if ground_living {
        give(&mut t, 0);
    }
    for i in 0..beds.len() {
        if beds[i] > 0 && t[i] == 0 {
            give(&mut t, i);
        }
    }
    for round in 0..12 {
        for i in (0..beds.len()).rev() {
            let cap = beds[i] + u32::from((ground_living && i == 0) || (beds[i] > 0 && round > 5));
            if t[i] < cap {
                give(&mut t, i);
            }
        }
    }
    t
}

/// Still at or above the building code: other bedrooms from 7.5 m² and 2.1 m wide.
fn tighten(s: &mut Spec) {
    let (w, a) = match s.k {
        // a sitting room with a small table: 9.5 m² is the least the code allows
        K::LivingDining => (2.45, 9.8),
        K::Living => (2.45, 9.8),
        K::Kitchen => (1.85, 5.05),
        K::Master => (2.45, 9.6),
        K::Bed => (2.25, 8.0),
        K::Bath | K::Common => (1.22, 2.82),
        K::Pooja => (0.9, 1.05),
        K::Utility => (1.0, 1.4),
        K::Balcony => (0.95, 1.7),
        K::Parking if s.min_a < 20.0 && s.min_a > 10.0 => (2.55, 12.5),
        _ => return,
    };
    s.min_w = s.min_w.min(w);
    s.target = s.min_a.min(s.target);
    s.min_a = s.min_a.min(a);
}

pub fn program(b: &Brief, w: Way) -> Program {
    let n = b.floors as usize;
    let one = !b.home_per_floor;
    let beds: Vec<u32> = if !one || n == 1 {
        vec![b.bedrooms; n]
    } else {
        let up = b.bedrooms - w.ground.min(b.bedrooms);
        let k = (n - 1) as u32;
        std::iter::once(b.bedrooms - up).chain((0..k).map(|i| up / k + u32::from(i < up % k))).collect()
    };
    let baths = if one { share_baths(&beds, true, b.bathrooms) } else { beds.iter().map(|x| share_baths(&[*x], true, b.bathrooms)[0]).collect() };

    let mut bed_no = 0;
    let mut balconies = b.balconies;
    let mut floors = Vec::new();
    let master_floor = if one && n > 1 { (1..n).find(|i| beds[*i] > 0).unwrap_or(0) } else { 0 };
    for i in 0..n {
        let home = !one || i == 0; // living room and kitchen here
        let mut f: Vec<Spec> = Vec::new();
        let mut add = |k, name: &str| f.push(spec(b, k, name));
        if n > 1 || b.lift || b.roof_stairs {
            add(K::Core, if b.lift { "Stairs and lift" } else { "Stairs" });
        }
        if home {
            if w.open_dining {
                add(K::LivingDining, "Living and dining");
            } else {
                add(K::Living, "Living room");
                add(K::Dining, "Dining");
            }
            add(K::Kitchen, "Kitchen");
            if b.utility {
                add(K::Utility, "Utility");
            }
            if b.store {
                add(K::Store, "Store");
            }
            if b.pooja {
                add(K::Pooja, "Pooja");
            }
            if w.passage {
                add(K::Passage, "Passage");
            }
        }
        if i == 0 {
            if b.parking != Parking::None && !w.yard {
                add(K::Parking, if b.parking == Parking::Bikes { "Bike parking" } else { "Car parking" });
            }
            if b.sitout {
                add(K::Sitout, "Sit-out");
            }
        }
        // a study at the front is for visitors: downstairs, near the entrance
        let study_down = b.wish(WishRoom::Study).1 == Some(0);
        let study_here = b.study && if one { i == usize::from(n > 1 && !study_down) } else { true };
        if study_here {
            add(K::Study, "Study");
        }
        if !home || (!one && b.family) {
            if b.family && (i <= 1 || !one) {
                add(K::Family, "Family lounge");
                if w.passage && !home {
                    add(K::Passage, "Passage");
                }
            } else if !home {
                add(K::Passage, "Passage");
            }
        }
        if n == 1 && b.family {
            add(K::Family, "Family lounge");
        }
        // bedrooms, then their bathrooms
        let first = f.len();
        for j in 0..beds[i] {
            bed_no = if one { bed_no + 1 } else { j + 1 };
            let master = j == 0 && (!one || i == master_floor);
            let k = if master { K::Master } else { K::Bed };
            let name = if master {
                "Master bedroom".to_string()
            } else if one && n > 1 && i == 0 && b.bedrooms > 1 && j == 0 {
                "Parents' bedroom".to_string()
            } else {
                format!("Bedroom {bed_no}")
            };
            f.push(spec(b, k, &name));
        }
        // the common one comes first downstairs, and where there are too few for every bedroom
        let (t, sleepers) = (baths[i], beds[i]);
        let common = if t == 0 { 0 } else if home || t < sleepers { 1 } else { (t - sleepers).min(1) };
        for j in 0..t.saturating_sub(common).min(sleepers) {
            let owner = first + j as usize;
            let mut s = spec(b, K::Bath, &format!("{} toilet", f[owner].name));
            s.owner = Some(owner);
            f.push(s);
        }
        for c in 0..common + t.saturating_sub(common).saturating_sub(sleepers) {
            f.push(spec(b, K::Common, &if c == 0 { "Common toilet".to_string() } else { format!("Common toilet {}", c + 1) }));
        }
        if i > 0 && balconies > 0 && beds[i] + u32::from(!one) > 0 {
            let floors_left = (n - i) as u32;
            let here = balconies.div_ceil(floors_left).min(2);
            for c in 0..here {
                f.push(spec(b, K::Balcony, &if c == 0 { "Balcony".to_string() } else { format!("Balcony {}", c + 1) }));
            }
            balconies -= here;
            if !one {
                balconies = b.balconies;
            }
        }
        floors.push(f);
    }
    if w.straight {
        for s in floors.iter_mut().flatten().filter(|s| s.k == K::Core) {
            (s.min_w, s.min_a, s.target, s.max_a) = (FLIGHT_W, FLIGHT_W * FLIGHT_L, FLIGHT_W * FLIGHT_L * 1.03, 8.5);
        }
    }
    let added = enrich(&mut floors, b);
    if w.compact {
        floors.iter_mut().flatten().for_each(tighten);
    }
    Program { floors, yard: w.yard, added }
}

/// Most rooms of a floor that is filled up, so that the search stays good.
const FULL: usize = 15;
/// On one floor all bedrooms count too.
const FULL_FLAT: usize = 19;

/// The rooms asked for do not fill a very large home without becoming halls.
/// Such homes have more rooms, not only larger ones.
fn enrich(floors: &mut [Vec<Spec>], b: &Brief) -> Vec<String> {
    let Some(area) = b.built_up.map(|a| (a / b.floors as f64) as f32) else { return Vec::new() };
    let mut added = Vec::new();
    let mut robes = 0;
    let full = if floors.len() == 1 { FULL_FLAT } else { FULL };
    let mut dens = ["Home theatre", "Gym", "Home office", "Library", "Games room", "Music room", "Visitors' lounge", "Hobby room"].into_iter();
    // downstairs a room for work and guests, upstairs those of the family
    for i in (0..floors.len()).rev() {
        let one = !b.home_per_floor;
        while comfortable_most(&floors[i]) * 0.94 < area && floors[i].len() < full {
            let f = &mut floors[i];
            let bare = (0..f.len()).find(|j| f[*j].k.sleeps() && !f.iter().any(|s| s.k == K::Dressing && s.owner == Some(*j)));
            let lounge = one && i > 0 && !f.iter().any(|s| s.k == K::Family);
            let mut s = if lounge {
                spec(b, K::Family, if i == 1 { "Family lounge" } else { "Upper lounge" })
            } else if let Some(j) = bare.filter(|j| f[*j].k == K::Master || f.iter().any(|s| s.k == K::Den)) {
                robes += 1;
                let mut s = spec(b, K::Dressing, &format!("Walk-in wardrobe{}", if robes == 1 { String::new() } else { format!(" {robes}") }));
                s.owner = Some(j);
                s
            } else if one && f.iter().filter(|s| s.k == K::Den).count() < 4 && let Some(name) = dens.next() {
                spec(b, K::Den, name)
            } else {
                break;
            };
            if lounge {
                // the lounge is walked through: the passage stays only if there is one already
                s.target = s.target.max(16.0);
            }
            added.push(s.name.clone());
            f.push(s);
        }
    }
    // many rooms need a real corridor
    for f in floors.iter_mut() {
        let doors = f.iter().filter(|s| s.k.sleeps() || matches!(s.k, K::Den | K::Study | K::Common | K::Pooja)).count() as f32;
        if doors > 5.0 {
            if !f.iter().any(|s| s.k == K::Passage) {
                f.push(spec(b, K::Passage, "Passage"));
            }
            for s in f.iter_mut().filter(|s| s.k == K::Passage) {
                s.target = s.target.max(2.0 * doors);
                s.max_a = s.max_a.max(4.0 * doors);
                s.aspect = 14.0;
            }
        }
    }
    added
}

/// Walls and shapes that do not fit exactly take this share of a floor.
const WALLS: f32 = 1.13;

pub fn usual_area(f: &[Spec]) -> f32 {
    f.iter().map(|s| s.target).sum::<f32>() * WALLS
}
pub fn least_area(f: &[Spec]) -> f32 {
    f.iter().map(|s| s.min_a * 1.05).sum::<f32>() * WALLS
}
pub fn most_area(f: &[Spec]) -> f32 {
    f.iter().map(|s| s.max_a * 0.9).sum::<f32>() * WALLS
}

/// How far a room follows when the client wants a larger home than the rooms
/// usually need, and where it stops being comfortable (m²).
fn stretch(k: K) -> Option<(f32, f32)> {
    Some(match k {
        K::Living | K::Family => (1.3, 62.0),
        K::LivingDining => (1.3, 84.0),
        K::Dining => (1.0, 34.0),
        K::Kitchen => (0.8, 28.0),
        K::Master => (1.1, 44.0),
        K::Bed => (0.95, 34.0),
        K::Den => (1.1, 46.0),
        K::Dressing => (0.7, 14.0),
        K::Bath => (0.55, 10.0),
        K::Common => (0.4, 7.0),
        K::Pooja => (0.6, 9.0),
        K::Study => (0.85, 22.0),
        K::Utility => (0.6, 10.0),
        K::Store => (0.5, 9.0),
        K::Passage => (0.7, 20.0),
        K::Sitout => (0.8, 20.0),
        K::Balcony => (0.7, 13.0),
        K::Core | K::Parking | K::Terrace => return None,
    })
}

/// Rooms of a floor sized for a wanted floor area: the living rooms take more
/// of it than the bathrooms. Never makes a room smaller.
pub fn grow(f: &mut [Spec], area: f32) {
    let sized = |s: &Spec, by: f32| match stretch(s.k) {
        Some((share, cap)) => (s.target * (1.0 + share * by)).min(cap.max(s.target)),
        None => s.target,
    };
    let total = |by: f32| f.iter().map(|s| sized(s, by)).sum::<f32>() * WALLS;
    if total(0.0) >= area {
        return;
    }
    let (mut lo, mut hi) = (0.0f32, 12.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if total(mid) < area { lo = mid } else { hi = mid }
    }
    for s in f.iter_mut() {
        s.target = sized(s, lo);
        let cap = stretch(s.k).map_or(s.max_a, |x| x.1);
        s.max_a = s.max_a.max((s.target * 1.4).min(cap));
    }
}

/// The largest floor these rooms fill without becoming halls.
pub fn comfortable_most(f: &[Spec]) -> f32 {
    f.iter().map(|s| stretch(s.k).map_or(s.target, |x| x.1.max(s.target))).sum::<f32>() * WALLS
}

/// Fills an upper floor that needs less room than the one below with an open terrace.
pub fn fill(f: &mut Vec<Spec>, b: &Brief, area: f32) {
    let spare = area - f.iter().map(|s| s.target * 1.18).sum::<f32>() * WALLS;
    if spare > 6.0 {
        let mut s = spec(b, K::Terrace, "Open terrace");
        s.target = spare / WALLS;
        s.max_a = s.target * 1.8;
        s.min_a = (s.target * 0.4).max(3.0);
        f.push(s);
    }
}

pub fn dining_ways(b: &Brief) -> Vec<bool> {
    match b.dining {
        Dining::Auto => vec![true, false],
        Dining::Separate => vec![false],
        Dining::WithLiving => vec![true],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(p: &Program, f: impl Fn(K) -> bool) -> usize {
        p.floors.iter().flatten().filter(|s| f(s.k)).count()
    }

    /// Exactly the asked number of bedrooms and bathrooms, however they are spread.
    #[test]
    fn numbers_are_kept() {
        for floors in 1..=4 {
            for bedrooms in 1..=6u32 {
                for bathrooms in 1..=6u32 {
                    for ground in 0..=2 {
                        let b = Brief { floors, bedrooms, bathrooms, ..Brief::default() };
                        let p = program(&b, Way { yard: false, open_dining: true, passage: false, ground, compact: false, straight: false });
                        assert_eq!(count(&p, K::sleeps), bedrooms as usize);
                        // more than one spare toilet per floor is refused by `advice`
                        if bathrooms <= bedrooms + 1 {
                            assert_eq!(count(&p, K::bath), bathrooms as usize, "{b:?} {ground}");
                        }
                        assert_eq!(count(&p, |k| k == K::Master), 1);
                    }
                }
            }
        }
    }

    #[test]
    fn a_home_on_every_floor_has_everything() {
        let b = Brief { floors: 3, home_per_floor: true, bedrooms: 2, bathrooms: 2, ..Brief::default() };
        let p = program(&b, Way { yard: false, open_dining: false, passage: true, ground: 0, compact: false, straight: false });
        for f in &p.floors {
            assert_eq!(f.iter().filter(|s| s.k == K::Kitchen).count(), 1);
            assert_eq!(f.iter().filter(|s| s.k.sleeps()).count(), 2);
            assert_eq!(f.iter().filter(|s| s.k.bath()).count(), 2);
        }
    }
}
