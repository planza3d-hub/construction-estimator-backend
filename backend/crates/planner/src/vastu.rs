//! Vastu as most present-day guides give it: rooms by zone (a grid of nine
//! over the house), the main door by its part of the wall (32 parts).
//! Guides differ on toilets, dining and parking; `NOTE` says so to the user.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const NOTE: &str = "Vastu guides do not agree on every point. This follows what most of them share. Ask your own vastu adviser before you build.";

/// Clockwise, so that `+ 1` turns right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Dir {
    N,
    E,
    S,
    W,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::N, Dir::E, Dir::S, Dir::W];
    pub fn word(self) -> &'static str {
        ["north", "east", "south", "west"][self as usize]
    }
}

/// Which way a side of the plan looks. Sides: 0 front (the road, drawn at the
/// bottom), 1 right, 2 back, 3 left.
pub fn dir_of(facing: Dir, side: usize) -> Dir {
    Dir::ALL[(facing as usize + [0, 3, 2, 1][side]) % 4]
}

/// A point of the plan (0–1 across, 0–1 from the road) as (east, north), 0–1.
pub fn compass(facing: Dir, x: f32, y: f32) -> (f32, f32) {
    match facing {
        Dir::S => (x, y),
        Dir::N => (1.0 - x, 1.0 - y),
        Dir::E => (1.0 - y, x),
        Dir::W => (y, 1.0 - x),
    }
}

/// Rows south to north, columns west to east.
type Zones = [[f32; 3]; 3];

/// How well something suits each ninth of the house: 1 best, 0 avoid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    Kitchen,
    Master,
    Bedroom,
    Pooja,
    Living,
    Dining,
    Toilet,
    Stairs,
    Store,
    Study,
    Utility,
    Parking,
    Open,
}

pub fn zones(t: Thing) -> Zones {
    // south row: SW S SE; middle row: W C E; north row: NW N NE
    match t {
        Thing::Kitchen => [[0.0, 0.5, 1.0], [0.3, 0.0, 0.6], [0.75, 0.2, 0.0]],
        Thing::Master => [[1.0, 0.8, 0.1], [0.8, 0.3, 0.3], [0.35, 0.35, 0.0]],
        Thing::Bedroom => [[0.6, 0.8, 0.4], [1.0, 0.4, 0.7], [1.0, 0.8, 0.3]],
        Thing::Pooja => [[0.0, 0.0, 0.3], [0.4, 0.5, 0.85], [0.45, 0.85, 1.0]],
        Thing::Living => [[0.25, 0.5, 0.6], [0.6, 0.85, 1.0], [0.8, 1.0, 1.0]],
        Thing::Dining => [[0.45, 0.7, 0.6], [1.0, 0.75, 0.9], [0.7, 0.7, 0.5]],
        Thing::Toilet => [[0.35, 0.7, 0.6], [0.9, 0.0, 0.45], [1.0, 0.45, 0.0]],
        Thing::Stairs => [[1.0, 1.0, 0.65], [1.0, 0.0, 0.45], [0.65, 0.4, 0.0]],
        Thing::Store => [[1.0, 0.9, 0.5], [0.9, 0.3, 0.45], [0.9, 0.5, 0.1]],
        Thing::Study => [[0.5, 0.5, 0.5], [0.9, 0.5, 1.0], [0.6, 1.0, 1.0]],
        Thing::Utility => [[0.4, 0.7, 0.9], [0.7, 0.2, 0.6], [1.0, 0.5, 0.1]],
        Thing::Parking => [[0.4, 0.6, 1.0], [0.6, 0.2, 0.7], [1.0, 0.8, 0.45]],
        Thing::Open => [[0.4, 0.5, 0.6], [0.6, 0.5, 1.0], [0.8, 1.0, 1.0]],
    }
}

/// Average suitability of a rectangle given in compass fractions
/// (west, south, east, north).
pub fn suits(t: Thing, r: [f32; 4]) -> f32 {
    let z = zones(t);
    let (mut sum, mut all) = (0.0, 0.0);
    for (n, row) in z.iter().enumerate() {
        let h = (r[3].min((n as f32 + 1.0) / 3.0) - r[1].max(n as f32 / 3.0)).max(0.0);
        for (e, v) in row.iter().enumerate() {
            let w = (r[2].min((e as f32 + 1.0) / 3.0) - r[0].max(e as f32 / 3.0)).max(0.0);
            sum += w * h * v;
            all += w * h;
        }
    }
    if all > 0.0 { sum / all } else { 0.5 }
}

/// The zone the middle of a room lies in.
pub fn zone_name(e: f32, n: f32) -> &'static str {
    let i = |v: f32| ((v * 3.0) as usize).min(2);
    [["south-west", "south", "south-east"], ["west", "centre", "east"], ["north-west", "north", "north-east"]][i(n)][i(e)]
}

/// Door position: which eighth of the wall, counted clockwise from its first
/// corner. 1 good, 0.6 acceptable, less: avoid.
pub fn door(d: Dir, eighth: usize) -> f32 {
    match (d, eighth) {
        (Dir::N, 3..=5) | (Dir::E, 3 | 4) | (Dir::S, 3 | 4) | (Dir::W, 3 | 4) => 1.0,
        (Dir::N, 8) | (Dir::E, 5) | (Dir::W, 5) | (Dir::S, 2) => 0.6,
        (Dir::S, 8) | (Dir::W, 1) => 0.0,
        _ => 0.2,
    }
}

/// The eighth in which a door lies: `at` runs left to right on front and back,
/// front to back on the sides, 0–1.
pub fn eighth(side: usize, at: f32) -> usize {
    let clockwise = match side {
        0 | 1 => 1.0 - at,
        _ => at,
    };
    ((clockwise * 8.0) as usize).min(7) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_and_compass_agree() {
        assert_eq!([0, 1, 2, 3].map(|s| dir_of(Dir::S, s)), [Dir::S, Dir::E, Dir::N, Dir::W]);
        assert_eq!([0, 1, 2, 3].map(|s| dir_of(Dir::N, s)), [Dir::N, Dir::W, Dir::S, Dir::E]);
        for f in Dir::ALL {
            for (s, (x, y)) in [(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)].into_iter().enumerate() {
                let want = match dir_of(f, s) {
                    Dir::N => (0.5, 1.0),
                    Dir::E => (1.0, 0.5),
                    Dir::S => (0.5, 0.0),
                    Dir::W => (0.0, 0.5),
                };
                assert_eq!(compass(f, x, y), want, "{f:?} side {s}");
            }
        }
    }

    /// Parts are counted clockwise: on the north wall from west to east.
    #[test]
    fn door_parts_are_counted_clockwise() {
        // house facing south: north is at the back, drawn left (west) to right (east)
        assert_eq!(eighth(2, 0.3), 3);
        // facing north: the road side is drawn at the bottom, west is on the right
        assert_eq!(eighth(0, 0.95), 1);
        // facing south: S1 lies at the east end, right on the drawing
        assert_eq!(eighth(0, 0.99), 1);
        assert_eq!(door(Dir::S, eighth(0, 0.02)), 0.0); // S8, the south-west corner
    }
}
