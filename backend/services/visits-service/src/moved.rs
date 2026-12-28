//! A film was built again: the parts, their middle and their size are new. The
//! second of the film stays the same, so rooms, labels and the start move along.

use serde_json::{Value, json};
use uuid::Uuid;

type V3 = [f64; 3];
type Q = [f64; 4];

struct Pose {
    p: V3,
    q: Q,
}
fn nums<const N: usize>(v: &Value) -> Option<[f64; N]> {
    v.as_array()?.iter().filter_map(Value::as_f64).collect::<Vec<_>>().try_into().ok()
}
fn times(a: Q, b: Q) -> Q {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}
fn turned(q: Q, v: V3) -> V3 {
    let r = times(times(q, [v[0], v[1], v[2], 0.0]), [-q[0], -q[1], -q[2], q[3]]);
    [r[0], r[1], r[2]]
}
fn read(e: &Value) -> Option<(f64, Pose)> {
    Some((e["t"].as_f64()?, Pose { p: nums(&e["p"])?, q: nums(&e["q"])? }))
}
/// Part and pose at this second, unless nothing was placed near it.
fn at(result: &Value, t: f64) -> Option<(usize, Pose)> {
    let (part, (then, pose)) = result["parts"].as_array()?.iter().enumerate()
        .flat_map(|(i, p)| p["path"].as_array().into_iter().flatten().filter_map(move |e| Some((i, read(e)?))))
        .min_by(|a, b| (a.1.0 - t).abs().total_cmp(&(b.1.0 - t).abs()))?;
    ((then - t).abs() < 3.0).then_some((part, pose))
}
/// The second at which the camera stood closest to this point.
fn when(result: &Value, part: u64, p: V3) -> Option<f64> {
    let far = |a: V3| (0..3).map(|i| (a[i] - p[i]).powi(2)).sum::<f64>();
    result["parts"][part as usize]["path"].as_array()?.iter().filter_map(read).min_by(|a, b| far(a.1.p).total_cmp(&far(b.1.p))).map(|x| x.0)
}

struct Move {
    part: usize,
    old: V3,
    new: V3,
    turn: Q,
}
impl Move {
    fn of(old: &Value, new: &Value, spot: &Value) -> Option<Self> {
        let part = spot["part"].as_u64()?;
        let t = when(old, part, nums(&spot["p"])?)?;
        // the pose out of the same old part
        let was = old["parts"][part as usize]["path"].as_array()?.iter().filter_map(read).min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))?.1;
        let (part, is) = at(new, t)?;
        Some(Self { part, old: was.p, new: is.p, turn: times(is.q, [-was.q[0], -was.q[1], -was.q[2], was.q[3]]) })
    }
    fn point(&self, v: &Value) -> Option<Value> {
        let p: V3 = nums(v)?;
        let r = turned(self.turn, [p[0] - self.old[0], p[1] - self.old[1], p[2] - self.old[2]]);
        Some(json!([0, 1, 2].map(|i| ((r[i] + self.new[i]) * 1000.0).round() / 1000.0)))
    }
    fn spot(&self, s: &Value) -> Option<Value> {
        let yaw = s["yaw"].as_f64()?;
        let look = turned(self.turn, [-yaw.sin(), 0.0, -yaw.cos()]);
        let mut n = s.clone();
        n["part"] = json!(self.part);
        n["p"] = self.point(&s["p"])?;
        n["yaw"] = json!(((-look[0]).atan2(-look[2]) * 1000.0).round() / 1000.0);
        Some(n)
    }
}

/// What the home's details become. What has no place any more is left out.
pub fn along(data: &Value, scan: Uuid, old: &Value, new: &Value) -> Value {
    let id = scan.to_string();
    let mine = |v: &Value| v["scan"].as_str() == Some(id.as_str());
    let mut d = data.clone();
    if let Some(rooms) = d["rooms"].as_array_mut() {
        rooms.retain_mut(|r| {
            if !mine(r) {
                return true;
            }
            let Some(best) = r["best"].as_f64() else { return false };
            let Some((part, _)) = at(new, best) else { return false };
            r["part"] = json!(part);
            // the picture nearest in time
            if let Some(s) = new["stills"].as_array().and_then(|s| s.iter().min_by(|a, b| (a["at"].as_f64().unwrap_or(1e9) - best).abs().total_cmp(&(b["at"].as_f64().unwrap_or(1e9) - best).abs()))) {
                r["still"] = s["file"].clone();
            }
            true
        });
    }
    if let Some(tags) = d["tags"].as_array_mut() {
        tags.retain_mut(|t| {
            if !mine(t) {
                return true;
            }
            let Some(m) = Move::of(old, new, &t["from"]) else { return false };
            let (Some(p), Some(from)) = (m.point(&t["at"]), m.spot(&t["from"])) else { return false };
            t["part"] = json!(m.part);
            t["at"] = p;
            t["from"] = from;
            true
        });
    }
    if mine(&d["start"]) {
        match Move::of(old, new, &d["start"]).and_then(|m| m.spot(&d["start"])) {
            Some(s) => d["start"] = s,
            None => { d.as_object_mut().map(|o| o.remove("start")); }
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_moves_along() {
        let id = Uuid::new_v4();
        let h = std::f64::consts::FRAC_1_SQRT_2;
        // built again: a quarter turn to the left, 10 m further, another part
        let old = json!({ "parts": [{ "path": [{ "t": 1.0, "p": [0.0, 1.5, 0.0], "q": [0.0, 0.0, 0.0, 1.0] }, { "t": 2.0, "p": [0.0, 1.5, -1.0], "q": [0.0, 0.0, 0.0, 1.0] }] }] });
        let new = json!({ "parts": [{ "path": [] }, { "path": [{ "t": 1.0, "p": [10.0, 1.5, 0.0], "q": [0.0, h, 0.0, h] }, { "t": 2.0, "p": [9.0, 1.5, 0.0], "q": [0.0, h, 0.0, h] }] }], "stills": [{ "file": "a.jpg", "at": 9.0 }, { "file": "b.jpg", "at": 1.5 }] });
        let spot = json!({ "scan": id, "part": 0, "p": [0.0, 1.5, 0.0], "yaw": 0.0, "pitch": 0.0 });
        let d = json!({ "about": "x", "start": spot, "tags": [{ "scan": id, "part": 0, "at": [0.0, 1.0, -3.0], "from": spot }, { "scan": "other", "part": 7 }],
            "rooms": [{ "scan": id, "part": 0, "best": 1.4, "still": "old.jpg" }, { "scan": id, "part": 0, "best": 50.0 }, { "scan": "other", "part": 3, "best": 50.0 }] });
        let n = along(&d, id, &old, &new);
        assert_eq!(n["about"], "x");
        assert_eq!(n["tags"][0]["at"], json!([7.0, 1.0, 0.0]));
        assert_eq!((&n["tags"][0]["part"], &n["tags"][1]["part"]), (&json!(1), &json!(7)));
        assert_eq!(n["start"]["p"], json!([10.0, 1.5, 0.0]));
        assert!((n["start"]["yaw"].as_f64().unwrap() - 1.571).abs() < 0.001);
        assert_eq!(n["rooms"].as_array().unwrap().len(), 2);
        assert_eq!((&n["rooms"][0]["part"], &n["rooms"][0]["still"]), (&json!(1), &json!("b.jpg")));
    }
}
