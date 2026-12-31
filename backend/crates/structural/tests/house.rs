//! Whole buildings from plan to finished design.

use geometry::model::*;
use geometry::{FloorPlan, Point};
use intake::ProjectIntake;
use structural::layout::{GivenColumn, PanelUse};
use structural::model::Weight;
use structural::{Design, Settings};

fn wall(id: &str, a: (f64, f64), b: (f64, f64), t: f64) -> Wall {
    Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: t, kind: if t > 0.2 { WallKind::External } else { WallKind::Internal }, height: None }
}

fn room(id: &str, kind: RoomKind, x: (f64, f64), y: (f64, f64)) -> Room {
    let p = 0.1;
    Room { id: id.into(), name: id.into(), kind, polygon: vec![Point::new(x.0 + p, y.0 + p), Point::new(x.1 - p, y.0 + p), Point::new(x.1 - p, y.1 - p), Point::new(x.0 + p, y.1 - p)] }
}

/// 8 × 9 m: living, stairs, bedroom, kitchen and bath, on `levels` equal floors.
fn plan(levels: u32) -> FloorPlan {
    let mut p: FloorPlan = serde_json::from_value(serde_json::json!({ "id": "a", "name": "Ground floor", "staircases": 1 })).unwrap();
    p.levels = levels;
    p.walls = vec![
        wall("s", (0.0, 0.0), (8.0, 0.0), 0.23),
        wall("e", (8.0, 0.0), (8.0, 9.0), 0.23),
        wall("n", (8.0, 9.0), (0.0, 9.0), 0.23),
        wall("w", (0.0, 9.0), (0.0, 0.0), 0.23),
        wall("m", (0.0, 4.5), (8.0, 4.5), 0.23),
        wall("v", (4.5, 0.0), (4.5, 9.0), 0.23),
        wall("b", (4.5, 6.8), (8.0, 6.8), 0.115),
    ];
    p.openings = vec![Opening { id: "d".into(), wall_id: "s".into(), kind: OpeningKind::Door, tag: Some("D1".into()), position: 2.2, width: 1.0, height: Some(2.1), sill: None }];
    p.rooms = vec![room("living", RoomKind::Living, (0.0, 4.5), (0.0, 4.5)), room("stairs", RoomKind::Staircase, (4.5, 8.0), (0.0, 4.5)), room("bed", RoomKind::Bedroom, (0.0, 4.5), (4.5, 9.0)), room("bath", RoomKind::Toilet, (4.5, 8.0), (4.5, 6.8)), room("kitchen", RoomKind::Kitchen, (4.5, 8.0), (6.8, 9.0))];
    p
}

fn intake() -> ProjectIntake {
    let mut i = ProjectIntake::default();
    i.location.state_code = "KA".into();
    i.location.city = "Bengaluru".into();
    i
}

fn run(levels: u32, s: Settings) -> Design {
    structural::run(&intake(), &[plan(levels)], &s, &norms::NormsBook::default()).unwrap()
}

/// What must hold for every design, whatever the building.
fn sound(d: &Design) {
    let b = &d.balance;
    assert!((b.applied - b.reactions).abs() < 1e-3 * b.applied, "loads do not reach the ground: {b:?}");
    assert!((b.sideways - b.sideways_reactions).abs() < 1e-3 * b.sideways.max(1.0), "{b:?}");
    let stops: Vec<_> = d.remarks.iter().filter(|r| r.weight == Weight::Stop).collect();
    assert_eq!(d.ok, stops.is_empty(), "{stops:?}");
    // the weight on the footings is the weight of the building
    let feet: f64 = d.footings.iter().map(|f| f.design.load).sum();
    assert!((feet - b.applied).abs() < 0.002 * b.applied, "{feet} {}", b.applied);
    for s in d.slabs.iter().filter(|s| s.usage == PanelUse::Stair) {
        let (mut x, mut y) = (0.0, 0.0);
        s.polygon.iter().for_each(|p| (x, y) = (x + p[0] / s.polygon.len() as f64, y + p[1] / s.polygon.len() as f64));
        assert!(structural::engine::off_beam(d, s.floor, Point::new(x, y)) > 0.8, "a beam crosses the stairs");
    }
    // the schedule and the totals agree
    let lines: f64 = d.bars.iter().map(|l| l.weight).sum();
    let parts: f64 = d.volumes.iter().map(|v| v.steel).sum();
    assert!((lines - parts).abs() < 0.1, "{lines} {parts}");
}

#[test]
fn a_two_storey_house_in_zone_two() {
    let d = run(2, Settings::default());
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    assert!(!d.basis.ductile);
    // by hand: slabs 72·(6.6 + 6.9) = 970, walls 2·51·15 = 1530, parapet 110,
    // beams 270, columns 100, tank 20 → 3000 kN
    assert!((2700.0..=3300.0).contains(&d.balance.applied), "{} kN", d.balance.applied);
    // the roof closes the well above the upper floor
    assert_eq!(d.stairs.len(), 1);
}

#[test]
fn the_same_house_in_zone_five_is_ductile_and_needs_more() {
    let (a, b) = (run(2, Settings::default()), run(2, Settings { zone: Some(5), ..Default::default() }));
    sound(&b);
    assert!(b.ok, "{:#?}", b.remarks);
    assert!(b.basis.ductile && !b.joints.is_empty());
    assert!(b.lateral.base[0] > 1.8 * a.lateral.base[0]);
    let steel = |d: &Design| d.steel.iter().map(|s| s.weight).sum::<f64>();
    assert!(steel(&b) > steel(&a));
    // cl. 7.1.1 and 7.2.1
    assert!(b.columns.iter().all(|c| c.bx.min(c.by) >= 300.0));
    assert!(b.columns.iter().flat_map(|c| &c.storeys).flat_map(|s| &s.design.checks).filter(|c| c.name.starts_with("Stronger")).all(|c| c.ratio <= 1.005));
}

#[test]
fn five_storeys() {
    let d = run(5, Settings { sbc: Some(200.0), ..Default::default() });
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    assert!(d.lateral.floors.iter().all(|f| f.drift_x <= 0.004 && f.drift_y <= 0.004));
    // columns carry more the lower they are
    let c = d.columns.iter().max_by(|a, b| a.storeys[0].design.act[0].total_cmp(&b.storeys[0].design.act[0])).unwrap();
    assert!(c.bx * c.by > 230.0 * 300.0);
}

#[test]
fn a_raft_when_asked_for() {
    let d = run(2, Settings { raft: Some(true), ..Default::default() });
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    assert_eq!(d.footings.len(), 1);
    assert!((300.0..=600.0).contains(&d.footings[0].design.depth), "{}", d.footings[0].design.depth);
}

#[test]
fn the_engineer_places_the_columns() {
    let columns: Vec<GivenColumn> = [0.0, 4.5, 8.0].iter().flat_map(|x| [0.0, 4.5, 9.0].map(|y| GivenColumn { x: *x, y, bx: Some(0.23), by: Some(0.45) })).collect();
    let d = run(2, Settings { columns, ..Default::default() });
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    assert_eq!(d.columns.len(), 9);
    assert!(d.columns.iter().all(|c| c.bx == 230.0 && c.by == 450.0));
}

#[test]
fn weak_soil_gives_larger_footings() {
    let area = |sbc| run(2, Settings { sbc: Some(sbc), raft: Some(false), ..Default::default() }).footings.iter().map(|f| f.design.lx * f.design.ly).sum::<f64>();
    assert!(area(100.0) > 1.6 * area(250.0));
}

#[test]
fn it_says_in_words_what_is_missing() {
    let norms = norms::NormsBook::default();
    let e = structural::run(&ProjectIntake::default(), &[plan(1)], &Settings::default(), &norms).unwrap_err();
    assert!(e.contains("state and city"), "{e}");
    let e = structural::run(&intake(), &[], &Settings::default(), &norms).unwrap_err();
    assert!(e.contains("plan"), "{e}");
}

#[test]
fn a_design_survives_storage() {
    let d = run(1, Settings::default());
    let stored = serde_json::to_value(&d).unwrap();
    let back: Design = serde_json::from_str(&stored.to_string()).unwrap();
    assert!(same(&stored, &serde_json::to_value(&back).unwrap()));
}

/// Equal, but for the last digit of numbers.
fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match (a, b) {
        (Number(x), Number(y)) => (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-9,
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Object(x), Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

#[test]
fn the_engineers_own_sizes_are_kept_and_checked() {
    let free = run(2, Settings::default());
    let b = free.beams.iter().filter(|b| b.floor == 1).max_by(|a, b| a.used.total_cmp(&b.used)).unwrap();
    let along_x = (b.b[0] - b.a[0]).abs() > (b.b[1] - b.a[1]).abs();
    let at = |depth: f64| structural::basis::GivenSize { floor: 1, x: (b.a[0] + b.b[0]) / 2.0, y: (b.a[1] + b.b[1]) / 2.0, along_x: Some(along_x), width: Some(300.0), depth };
    let s = free.slabs.iter().find(|s| s.floor == 1 && s.design.is_some()).unwrap();
    let n = s.polygon.len() as f64;
    let slab = structural::basis::GivenSize { floor: 1, x: s.polygon.iter().map(|p| p[0]).sum::<f64>() / n, y: s.polygon.iter().map(|p| p[1]).sum::<f64>() / n, along_x: None, width: None, depth: 175.0 };

    let d = run(2, Settings { sizes: vec![at(600.0), slab], ..Default::default() });
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    let mine = d.beams.iter().find(|x| x.floor == 1 && x.a == b.a && x.b == b.b).unwrap();
    assert_eq!((mine.width, mine.depth), (300.0, 600.0));
    assert_eq!(d.slabs.iter().find(|x| x.id == s.id).unwrap().design.as_ref().unwrap().thickness, 175.0);

    // too small: said, not silently made larger
    let d = run(2, Settings { sizes: vec![at(200.0)], ..Default::default() });
    sound(&d);
    assert!(!d.ok);
    let thin = d.beams.iter().find(|x| x.floor == 1 && x.a == b.a && x.b == b.b).expect("a failing beam stays in sight");
    assert_eq!(thin.depth, 200.0);
    assert!(d.beams.iter().any(|x| x.floor == 1 && x.depth == 200.0 && !x.ok));

    assert!(thin.design.checks.iter().any(|c| c.name == "Depth that passes every check" && !c.ok()));
    // the depth it names is enough
    let said: f64 = d.remarks[0].text.split("About ").nth(1).and_then(|t| t.split(' ').next()).unwrap().parse().unwrap();
    let d = run(2, Settings { sizes: vec![at(said + 25.0)], ..Default::default() });
    assert!(d.ok, "{:#?}", d.remarks);

    // columns put by hand where the app has them give the same building
    let same: Vec<_> = free.columns.iter().map(|c| structural::layout::GivenColumn { x: c.at[0], y: c.at[1], bx: None, by: None }).collect();
    let d = run(2, Settings { columns: same, ..Default::default() });
    assert_eq!(d.columns.len(), free.columns.len());
    for (a, b) in d.columns.iter().zip(&free.columns) {
        assert_eq!((&a.name, a.at, a.bx, a.by), (&b.name, b.at, b.bx, b.by));
    }
    assert_eq!(serde_json::to_value(&d.volumes).unwrap(), serde_json::to_value(&free.volumes).unwrap());
    // a size for a beam that is gone changes nothing
    let gone = structural::basis::GivenSize { x: 90.0, ..at(600.0) };
    let d = run(2, Settings { sizes: vec![gone], ..Default::default() });
    assert!(d.ok && d.remarks.iter().any(|r| r.text.contains("no longer there")));
}

#[test]
fn columns_put_by_hand_carry_or_say_why_not() {
    let free = run(2, Settings::default());
    let mut own: Vec<_> = free.columns.iter().map(|c| structural::layout::GivenColumn { x: c.at[0], y: c.at[1], bx: None, by: None }).collect();
    // in the middle of the largest slab: beams come to it from the walls
    let s = free.slabs.iter().filter(|s| s.floor == 1 && s.design.is_some()).max_by(|a, b| a.area.total_cmp(&b.area)).unwrap();
    let n = s.polygon.len() as f64;
    let mid = [s.polygon.iter().map(|p| p[0]).sum::<f64>() / n, s.polygon.iter().map(|p| p[1]).sum::<f64>() / n];
    own.push(structural::layout::GivenColumn { x: mid[0], y: mid[1], bx: None, by: None });
    let d = run(2, Settings { columns: own.clone(), ..Default::default() });
    sound(&d);
    assert!(d.ok, "{:#?}", d.remarks);
    let c = d.columns.iter().find(|c| (c.at[0] - mid[0]).hypot(c.at[1] - mid[1]) < 0.3).expect("the new column");
    let reach = d.beams.iter().filter(|b| b.floor == 1 && b.ends.contains(&c.id)).count();
    assert!(reach >= 2, "{reach} beams at the new column");
    assert!(c.storeys[0].design.act[0] > 20.0, "it carries some of the floor");

    // away from the building: said
    let far = own.len() - 1;
    own[far].x = free.columns.iter().map(|c| c.at[0]).fold(0.0, f64::max) + 3.0;
    let d = run(2, Settings { columns: own, ..Default::default() });
    assert!(!d.ok);
    assert!(d.remarks[0].text.contains("carries nothing"), "{:#?}", d.remarks);
}
