//! Fingerprints of what a drawing set was made from. When a wall or the plot
//! changes afterwards, the set says so by name.

use std::collections::BTreeMap;

use geometry::FloorPlan;
use intake::ProjectIntake;
use permit::Setup;
use serde_json::{Value, json};

pub type Marks = BTreeMap<String, String>;

/// FNV-1a: the same on every machine and in every release.
fn print(v: &Value) -> String {
    let h = v.to_string().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

pub fn of(i: &ProjectIntake, plans: &[FloorPlan], s: &Setup) -> Marks {
    let mut m = Marks::new();
    for (k, p) in plans.iter().enumerate() {
        // furniture and colours are not on the drawings for the office
        let rooms: Vec<_> = p.rooms.iter().map(|r| json!([r.name, r.kind, r.polygon])).collect();
        m.insert(format!("plan:{k}:{}", p.name), print(&json!([p.levels, p.walls, p.openings, rooms, p.columns])));
    }
    m.insert("building".into(), print(&json!([i.building, i.structure.slab_thickness, i.openings])));
    m.insert("place".into(), print(&json!([i.location.state_code, i.location.city])));
    m.insert("plot".into(), print(&json!([s.plot, s.deed_area, s.roads, s.turn, s.at])));
    m.insert("site".into(), print(&json!([s.marks, s.water, s.drain, s.rwh_litres, s.tank_litres, s.solar, s.mumty, s.mumty_height, s.line])));
    m.insert("rules".into(), print(&json!([s.own, s.free, s.usage, s.units])));
    m.insert("details".into(), print(&json!([s.ids, s.owner, s.architect, s.engineer, s.neighbours, s.landmarks, s.north, s.notes])));
    m
}

/// What is different now, in words.
pub fn changed(then: &Marks, now: &Marks) -> Vec<String> {
    let plan = |k: &str| k.splitn(3, ':').nth(2).unwrap_or(k).to_string();
    let name = |k: &str| match k {
        "building" => "Heights or floors in the requirements changed".to_string(),
        "place" => "The place of the project changed".into(),
        "plot" => "The plot or the position of the house changed".into(),
        "site" => "Something on the site plan changed".into(),
        "rules" => "The limits or the use changed".into(),
        "details" => "Names, numbers or notes changed".into(),
        k => format!("The plan “{}” changed", plan(k)),
    };
    let mut out = Vec::new();
    for (k, v) in now {
        match then.get(k) {
            Some(o) if o == v => {}
            None if k.starts_with("plan:") => out.push(format!("The plan “{}” is new or was moved", plan(k))),
            _ => out.push(name(k)),
        }
    }
    out.extend(then.keys().filter(|k| k.starts_with("plan:") && !now.contains_key(*k)).map(|k| format!("The plan “{}” is gone or was moved", plan(k))));
    out
}

/// Only what is built counts once the drawings are approved.
pub fn built(changes: &[String]) -> Vec<String> {
    changes.iter().filter(|c| !c.starts_with("Names") && !c.starts_with("The limits")).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_changed() {
        let i = ProjectIntake::default();
        let p: FloorPlan = serde_json::from_value(json!({ "id": "p", "name": "Ground floor" })).unwrap();
        let a = of(&i, std::slice::from_ref(&p), &Setup::default());
        assert!(changed(&a, &a).is_empty());
        let s = Setup { at: Some((1.0, 2.0)), notes: vec!["x".into()], ..Default::default() };
        let c = changed(&a, &of(&i, &[FloorPlan { staircases: 2, ..p.clone() }], &s));
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(built(&c), vec!["The plot or the position of the house changed"]);
        assert_eq!(changed(&a, &of(&i, &[], &Setup::default())), vec!["The plan “Ground floor” is gone or was moved"]);
    }
}
