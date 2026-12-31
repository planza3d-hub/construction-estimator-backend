//! Fingerprints of what a design was made from. When a wall, a load or a
//! setting changes afterwards, the design says so by name.

use std::collections::BTreeMap;

use geometry::FloorPlan;
use intake::ProjectIntake;
use serde_json::{Value, json};
use structural::Settings;

pub type Marks = BTreeMap<String, String>;

/// FNV-1a: the same on every machine and in every release.
fn print(v: &Value) -> String {
    let h = v.to_string().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

pub fn of(i: &ProjectIntake, plans: &[FloorPlan], s: &Settings) -> Marks {
    let mut m = Marks::new();
    m.insert("engine".into(), structural::engine::VERSION.to_string());
    let own = s.columns.is_empty();
    for (k, p) in plans.iter().enumerate() {
        // furniture, colours and notes do not matter to the structure
        let columns = if own { json!(p.columns) } else { Value::Null };
        m.insert(format!("plan:{k}:{}", p.name), print(&json!([p.levels, p.walls, p.openings, p.rooms.iter().map(|r| json!([r.kind, r.polygon])).collect::<Vec<_>>(), columns, p.staircases])));
    }
    let t = &i.structure;
    m.insert("building".into(), print(&json!([i.building, i.property])));
    m.insert("place".into(), print(&json!(i.location)));
    m.insert("materials".into(), print(&json!(i.materials)));
    m.insert("structure".into(), print(&json!([t.system, t.foundation, t.soil, t.safe_bearing_capacity, t.foundation_depth, t.max_column_span, t.beam_width, t.column_width, t.slab_thickness])));
    let mut s = s.clone();
    // confirming a value does not change the design
    s.confirmed.clear();
    m.insert("settings".into(), print(&json!(s)));
    m
}

/// What is different now, in words.
pub fn changed(then: &Marks, now: &Marks) -> Vec<String> {
    let mut out = Vec::new();
    let name = |k: &str| match k {
        "engine" => "The way the app calculates got better".to_string(),
        "building" => "Heights or floors in the requirements changed".into(),
        "place" => "The place of the project changed".into(),
        "materials" => "Materials in the requirements changed".into(),
        "structure" => "Structure or soil in the requirements changed".into(),
        "settings" => "The engineer's settings changed".into(),
        k => format!("The plan “{}” changed", k.splitn(3, ':').nth(2).unwrap_or(k)),
    };
    for (k, v) in now {
        match then.get(k) {
            Some(o) if o == v => {}
            None if k.starts_with("plan:") => out.push(format!("The plan “{}” is new or was moved", k.splitn(3, ':').nth(2).unwrap_or(k))),
            _ => out.push(name(k)),
        }
    }
    for k in then.keys().filter(|k| k.starts_with("plan:") && !now.contains_key(*k)) {
        out.push(format!("The plan “{}” is gone or was moved", k.splitn(3, ':').nth(2).unwrap_or(k)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(name: &str) -> FloorPlan {
        serde_json::from_value(json!({ "id": "p", "name": name })).unwrap()
    }

    #[test]
    fn names_what_changed() {
        let i = ProjectIntake::default();
        let a = of(&i, &[plan("Ground floor")], &Settings::default());
        assert!(changed(&a, &a).is_empty());
        let mut j = i.clone();
        j.building.plinth_height += 0.15;
        let mut p = plan("Ground floor");
        p.staircases = 1;
        let b = of(&j, &[p], &Settings { zone: Some(4), ..Default::default() });
        let c = changed(&a, &b);
        assert_eq!(c.len(), 3, "{c:?}");
        assert!(c.iter().any(|t| t.contains("Ground floor")));
    }

    #[test]
    fn furniture_and_confirmations_do_not_matter() {
        let i = ProjectIntake::default();
        let mut p = plan("Ground floor");
        let a = of(&i, &[p.clone()], &Settings::default());
        p.north = Some(30.0);
        let b = of(&i, &[p], &Settings { confirmed: vec!["sbc".into()], ..Default::default() });
        assert!(changed(&a, &b).is_empty());
    }

    #[test]
    fn a_plan_that_moved_is_named() {
        let i = ProjectIntake::default();
        let a = of(&i, &[plan("A"), plan("B")], &Settings::default());
        let b = of(&i, &[plan("A")], &Settings::default());
        assert_eq!(changed(&a, &b), vec!["The plan “B” is gone or was moved"]);
    }
}
