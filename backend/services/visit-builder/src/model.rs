//! Reads what COLMAP found (where each picture was taken from, and points on
//! the walls) and turns it into a house that stands upright, in metres.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Context;
use serde_json::{Value, json};

use crate::math::*;

/// How high a person holds the phone.
const HOLD: f64 = 1.5;

struct Cam {
    name: String,
    /// World to camera; the camera looks along +z with y down.
    r: M3,
    at: V3,
}

pub struct Part {
    cams: Vec<Cam>,
    points: Vec<V3>,
    /// Width, height, and the lens after straightening: focal lengths and middle.
    lens: (f64, f64, [f64; 4]),
    /// The lens of the film itself, with its bends: as shares of width and height.
    film: Vec<f64>,
}

pub struct Stood {
    pub turn: M3,
    pub scale: f64,
    /// Added after scaling, before turning.
    pub shift: V3,
    /// Is it clear what is up, 0 to 1.
    pub clear: f64,
}

impl Part {
    /// A model in COLMAP's text form.
    pub fn read(dir: &Path) -> anyhow::Result<Self> {
        let lines = |f: &str| -> anyhow::Result<Vec<String>> { Ok(std::fs::read_to_string(dir.join(f)).with_context(|| f.to_string())?.lines().filter(|l| !l.starts_with('#')).map(str::to_string).collect()) };
        let num = |s: &str| s.parse::<f64>().unwrap_or(0.0);
        let mut cams = Vec::new();
        // two lines for each picture; the second lists its points
        for l in lines("images.txt")?.iter().step_by(2) {
            let w: Vec<&str> = l.splitn(10, ' ').collect();
            if w.len() < 10 {
                continue;
            }
            let r = rows(num(w[1]), num(w[2]), num(w[3]), num(w[4]));
            let t = [num(w[5]), num(w[6]), num(w[7])];
            cams.push(Cam { name: w[9].trim().to_string(), at: mul(back(&r, t), -1.0), r });
        }
        cams.sort_by(|a, b| a.name.cmp(&b.name));
        let points = lines("points3D.txt")?.iter().filter_map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            // seen in few pictures or badly placed: not to be trusted
            (w.len() >= 14 && num(w[7]) < 2.0).then(|| [num(w[1]), num(w[2]), num(w[3])])
        }).collect();
        let c = lines("cameras.txt")?;
        let w: Vec<&str> = c.first().context("no camera")?.split(' ').collect();
        let one = usize::from(matches!(w[1], "SIMPLE_PINHOLE" | "SIMPLE_RADIAL" | "RADIAL"));
        let lens = (num(w[2]), num(w[3]), [num(w[4]), num(w[5 - one]), num(w[6 - one]), num(w[7 - one])]);
        Ok(Self { cams, points, lens, film: Vec::new() })
    }
    /// The camera as it was found, before the pictures were made straight (COLMAP's OPENCV model).
    pub fn film_lens(&mut self, cameras: &Path) -> anyhow::Result<()> {
        let c = std::fs::read_to_string(cameras)?;
        let v: Vec<f64> = c.lines().find(|l| !l.starts_with('#')).context("no camera")?.split(' ').skip(2).map(|v| v.parse().unwrap_or(0.0)).collect();
        anyhow::ensure!(v.len() == 10, "another kind of camera");
        self.film = vec![v[2] / v[0], v[3] / v[1], v[4] / v[0], v[5] / v[1], v[6], v[7], v[8], v[9]];
        Ok(())
    }
    pub fn film(&self) -> &[f64] {
        &self.film
    }
    pub fn flat(&self) -> [f64; 4] {
        let (w, h, [fx, fy, cx, cy]) = self.lens;
        [fx / w, fy / h, cx / w, cy / h]
    }
    /// Where each spot of a straight picture lies in the film's own picture, as shares of it.
    pub fn bend(&self, w: usize, h: usize) -> Vec<(f64, f64)> {
        let [fx, fy, cx, cy] = self.flat();
        let f = &self.film;
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| {
            let (x, y) = (((x as f64 + 0.5) / w as f64 - cx) / fx, ((y as f64 + 0.5) / h as f64 - cy) / fy);
            let r = x * x + y * y;
            let k = 1.0 + f[4] * r + f[5] * r * r;
            (f[0] * (x * k + 2.0 * f[6] * x * y + f[7] * (r + 2.0 * x * x)) + f[2], f[1] * (y * k + 2.0 * f[7] * x * y + f[6] * (r + 2.0 * y * y)) + f[3])
        }).collect()
    }
    /// The eyes of all pictures in metres, as the packed home stands.
    pub fn eyes(&self, s: &Stood) -> Vec<(&str, crate::deep::Eye)> {
        self.cams.iter().map(|c| (c.name.as_str(), crate::deep::Eye { r: c.r, at: add(mul(c.at, s.scale), s.shift), lens: self.flat() })).collect()
    }
    pub fn len(&self) -> usize {
        self.cams.len()
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.cams.iter().map(|c| c.name.as_str())
    }

    pub fn stand(&self) -> Stood {
        let rights: Vec<V3> = self.cams.iter().map(|c| c.r[0]).collect();
        let seen = unit(self.cams.iter().fold([0.0; 3], |a, c| sub(a, c.r[1])));
        let (up, clear) = least(&rights);
        let up = if dot(up, seen) < 0.0 { mul(up, -1.0) } else { up };
        // never far from what the pictures themselves call up
        let (up, clear) = if clear > 0.25 && dot(up, seen) > 0.75 { (up, clear) } else { (seen, 0.0) };
        // the first look is straight ahead
        let ahead = self.cams.iter().map(|c| c.r[2]).map(|f| sub(f, mul(up, dot(f, up)))).find(|f| len(*f) > 0.2).unwrap_or_else(|| cross(up, [0.31, 0.27, 0.91]));
        let z = mul(unit(ahead), -1.0);
        let turn = [unit(cross(up, z)), up, z];

        let height = |v: V3| dot(v, up);
        let mut all: Vec<f64> = self.points.iter().map(|p| height(*p)).collect();
        all.sort_by(f64::total_cmp);
        let at = |v: &[f64], k: f64| v[((v.len() - 1) as f64 * k) as usize];
        let cams = |f: &dyn Fn(&Cam) -> Option<f64>| {
            let mut h: Vec<f64> = self.cams.iter().filter_map(f).collect();
            h.sort_by(f64::total_cmp);
            (!h.is_empty()).then(|| at(&h, 0.5))
        };
        let mut hold = 1.0;
        let mut floor = 0.0;
        if all.len() > 50 {
            let low = at(&all, 0.02);
            hold = cams(&|c| Some(height(c.at) - low)).unwrap_or(1.0).max(1e-6);
            // then only what lies around each place, for homes with stairs and balconies
            for _ in 0..2 {
                let near = cams(&|c| {
                    let mut h: Vec<f64> = self.points.iter().filter(|p| { let d = sub(**p, c.at); let up = height(d); up < 0.0 && dot(d, d) - up * up < (2.2 * hold).powi(2) }).map(|p| -height(sub(*p, c.at))).collect();
                    h.sort_by(f64::total_cmp);
                    (h.len() > 25).then(|| at(&h, 0.96))
                });
                hold = near.unwrap_or(hold).max(1e-6);
            }
            floor = cams(&|c| Some(height(c.at))).unwrap_or(0.0) - hold;
        }
        let scale = HOLD / hold;
        let first = self.cams.first().map_or([0.0; 3], |c| c.at);
        // the start of the walk is at 0, 0 with the floor at 0
        let zero = add(sub(first, mul(up, height(first))), mul(up, floor));
        Stood { turn, scale, shift: mul(zero, -scale), clear }
    }

    /// The way that was walked: seconds, place, and where the camera looked,
    /// for a viewer with y up that looks along -z.
    pub fn path(&self, s: &Stood, times: &HashMap<String, f64>) -> Vec<Value> {
        let near = |v: f64, k: f64| (v * k).round() / k;
        self.cams.iter().filter_map(|c| {
            let t = times.get(&c.name)?;
            let p = apply(&s.turn, add(mul(c.at, s.scale), s.shift));
            // columns: right, up and back of the camera in the house
            let (x, y, z) = (apply(&s.turn, c.r[0]), apply(&s.turn, mul(c.r[1], -1.0)), apply(&s.turn, mul(c.r[2], -1.0)));
            let q = quat(&[[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]);
            Some(json!({ "t": near(*t, 100.0), "p": p.map(|v| near(v, 1000.0)), "q": q.map(|v| near(v, 100_000.0)), "f": c.name.trim_end_matches(".jpg") }))
        }).collect()
    }
    /// Places of the cameras in metres, not turned: as the packer sees them.
    pub fn places(&self, s: &Stood) -> Vec<V3> {
        self.cams.iter().map(|c| add(mul(c.at, s.scale), s.shift)).collect()
    }
    /// How much the lens sees from top to bottom, in degrees, and the shape of the picture.
    pub fn view(&self) -> (f64, f64) {
        let (w, h, [_, f, ..]) = self.lens;
        ((h / 2.0 / f).atan().to_degrees() * 2.0, w / h)
    }
}

fn back(r: &M3, v: V3) -> V3 {
    [r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2], r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2], r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A room 4 by 5 and 3 high, filmed at 1.5 while turning around, then put
    /// down crooked, elsewhere and at another size: it must stand up again.
    #[test]
    fn a_crooked_house_stands_up() {
        let tilt = rows(0.8, 0.3, -0.4, 0.2);
        let odd = |v: V3| add(mul(apply(&tilt, v), 0.37), [3.0, -8.0, 2.0]);
        let mut points = Vec::new();
        for i in 0..=20 {
            for j in 0..=20 {
                let (a, b) = (i as f64 / 20.0, j as f64 / 20.0);
                points.extend([[a * 4.0, 0.0, b * 5.0], [a * 4.0, 3.0, b * 5.0], [0.0, a * 3.0, b * 5.0], [4.0, a * 3.0, b * 5.0]].map(odd));
            }
        }
        let cams: Vec<Cam> = (0..30).map(|i| {
            let t = i as f64 * 0.2;
            let f = unit([t.sin(), -0.1, -t.cos()]);
            let right = unit(cross(f, [0.0, 1.0, 0.0]));
            let down = cross(f, right);
            let at = [1.0 + t * 0.3, 1.5, 1.0 + t * 0.4];
            Cam { name: format!("{i:03}.jpg"), r: [apply(&tilt, right), apply(&tilt, down), apply(&tilt, f)], at: odd(at) }
        }).collect();
        let p = Part { cams, points, lens: (1600.0, 900.0, [800.0, 800.0, 800.0, 450.0]), film: Vec::new() };
        let s = p.stand();
        assert!(s.clear > 0.5, "{}", s.clear);
        assert!((s.scale * 0.37 - 1.0).abs() < 0.03, "{}", s.scale * 0.37);
        let times = p.names().enumerate().map(|(i, n)| (n.to_string(), i as f64)).collect();
        let way = p.path(&s, &times);
        for w in &way {
            assert!((w["p"][1].as_f64().unwrap() - 1.5).abs() < 0.05, "{w}");
        }
        // it starts in the middle and looks along -z, almost level
        let q = &way[0]["q"];
        assert!(way[0]["p"][0].as_f64().unwrap().abs() < 0.01 && q[1].as_f64().unwrap().abs() < 0.02 && q[2].as_f64().unwrap().abs() < 0.02, "{}", way[0]);
        // four metres stay four metres
        let far = |a: usize, b: usize| (0..3).map(|k| (way[a]["p"][k].as_f64().unwrap() - way[b]["p"][k].as_f64().unwrap()).powi(2)).sum::<f64>().sqrt();
        assert!((far(0, 29) - 5.8 * 0.5).abs() < 0.1, "{}", far(0, 29));
        assert!((p.view().0 - 58.7).abs() < 0.2);
    }
}
