use geometry::{Opening, OpeningKind, Room, RoomKind, Wall, WallKind};
use planner::{Brief, suggest_with};

use super::*;
use crate::setup::Own;

/// A house of 8 × 10 m outside, two rooms and a stair, walls 0.2 m.
fn plan(id: &str) -> FloorPlan {
    let w = |id: &str, a: (f64, f64), b: (f64, f64), kind| Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: 0.2, kind, height: None };
    let e = WallKind::External;
    let room = |id: &str, name: &str, kind, x: f64, y: f64, x2: f64, y2: f64| Room { id: id.into(), name: name.into(), kind, polygon: vec![Point::new(x, y), Point::new(x2, y), Point::new(x2, y2), Point::new(x, y2)] };
    let o = |id: &str, wall: &str, kind, position: f64, width: f64| Opening { id: id.into(), wall_id: wall.into(), kind, tag: None, position, width, height: None, sill: None };
    FloorPlan {
        id: id.into(),
        name: id.into(),
        levels: 1,
        walls: vec![
            w("a", (0.1, 0.1), (7.9, 0.1), e),
            w("b", (7.9, 0.1), (7.9, 9.9), e),
            w("c", (7.9, 9.9), (0.1, 9.9), e),
            w("d", (0.1, 9.9), (0.1, 0.1), e),
            w("m", (0.1, 5.0), (7.9, 5.0), WallKind::Internal),
            w("s", (5.0, 5.0), (5.0, 9.9), WallKind::Internal),
        ],
        rooms: vec![room("r1", "Living", RoomKind::Living, 0.2, 0.2, 7.8, 4.9), room("r2", "Bedroom", RoomKind::Bedroom, 0.2, 5.1, 4.9, 9.8), room("r3", "Staircase", RoomKind::Staircase, 5.1, 5.1, 7.8, 9.8)],
        openings: vec![o("d1", "a", OpeningKind::Door, 2.0, 1.0), o("w1", "a", OpeningKind::Window, 5.0, 2.4), o("w2", "d", OpeningKind::Window, 2.0, 1.5), o("w3", "d", OpeningKind::Window, 7.0, 2.4), o("d2", "m", OpeningKind::Door, 3.0, 0.9), o("p", "m", OpeningKind::Opening, 6.4, 1.2)],
        ..Default::default()
    }
}

fn intake(state: &str, city: &str) -> ProjectIntake {
    let mut i = ProjectIntake::defaults_for(PropertySubtype::IndependentHouse);
    (i.location.state_code, i.location.city) = (state.into(), city.into());
    i.building.floors_above_ground = 2;
    i
}

fn plot(w: f64, d: f64) -> Option<Plot> {
    Some(Plot { shape: "rect".into(), sizes: vec![w, d], corners: vec![Point::new(0.0, 0.0), Point::new(w, 0.0), Point::new(w, d), Point::new(0.0, d)], sides: vec![0, 1, 2, 3] })
}

fn find<'a>(f: &'a Facts, key: &str) -> &'a Check {
    f.checks.iter().find(|c| c.key == key).unwrap_or_else(|| panic!("no check {key}: {:?}", f.checks.iter().map(|c| &c.key).collect::<Vec<_>>()))
}

fn near(a: f64, b: f64, e: f64) -> bool {
    (a - b).abs() <= e
}

#[test]
fn measures_a_simple_house_exactly() {
    let s = Setup { plot: plot(12.0, 18.0), at: Some((2.0, 3.0)), ..Default::default() };
    let f = facts(&intake("KA", "Bengaluru"), &[plan("a"), plan("b")], &s).unwrap();
    assert_eq!(f.size, [8.0, 10.0]);
    assert_eq!((f.plot.area, f.totals.ground, f.totals.covered), (216.0, 80.0, 160.0));
    let have: Vec<_> = f.spaces.iter().map(|q| q.have.unwrap()).collect();
    assert_eq!(have, [3.0, 2.0, 5.0, 2.0], "front, right, back, left");
    // stairs are free in Bengaluru: 2.7 × 4.7 m each
    assert!(near(f.totals.counted, 160.0 - 2.0 * 12.69, 0.02), "{}", f.totals.counted);
    assert!(near(f.totals.far, (160.0 - 25.38) / 216.0, 0.001));
    assert!(near(f.totals.cover, 37.04, 0.01));
    // open spaces fill the plot around the house
    let strips: f64 = f.spaces.iter().map(|q| shapes::ring_area(q.strip.as_ref().unwrap())).sum();
    assert!(near(strips, 216.0 - 80.0, 0.05), "{strips}");
    // walls without openings: 4 rooms' worth of holes are gone
    let solid = shapes::area(&f.floors[0].covered) - f.floors[0].rooms.iter().map(|r| r.area).sum::<f64>();
    let cuts: f64 = f.floors[0].openings.iter().map(|o| o.width * o.thickness).sum();
    assert!(near(shapes::area(&f.floors[0].walls), solid - cuts, 0.02), "{} {}", shapes::area(&f.floors[0].walls), solid - cuts);
    // one tag for one size, over all floors
    let w = f.joinery.iter().find(|j| j.kind == OpeningKind::Window && j.width == 2.4).unwrap();
    assert_eq!(w.count, 4);
    assert_eq!(f.floors[1].storeys[0].z, 0.45 + intake("KA", "x").building.ground_floor_height);
    assert_eq!(f.floors[0].stairs.len(), 1);
    assert!(f.floors[0].stairs[0].up && f.floors[0].stairs[0].from_low && f.floors[1].stairs[0].down);
    assert!(f.mumty.is_some());
    assert_eq!(f.floors[0].roof.len(), 0);
    assert!(near(shapes::area(&f.floors[1].roof), 80.0, 0.05));
}

#[test]
fn turning_the_house_keeps_every_measure() {
    let mut p = plan("a");
    p.north = Some(30.0);
    let base = facts(&intake("KL", "Kochi"), &[p.clone()], &Setup { plot: plot(20.0, 20.0), at: Some((4.0, 5.0)), ..Default::default() }).unwrap();
    for t in 1..4u8 {
        let s = Setup { plot: plot(20.0, 20.0), at: Some((4.0, 5.0)), turn: Some(t), ..Default::default() };
        let f = facts(&intake("KL", "Kochi"), &[p.clone()], &s).unwrap();
        assert_eq!(f.size, if t % 2 == 1 { [10.0, 8.0] } else { [8.0, 10.0] });
        assert_eq!(f.north, Some((30.0 - 90.0 * f64::from(t)).rem_euclid(360.0)));
        assert_eq!((f.spaces[0].have, f.spaces[3].have), (Some(5.0), Some(4.0)));
        for (a, b) in base.floors[0].rooms.iter().zip(&f.floors[0].rooms) {
            assert!(near(a.area, b.area, 1e-3) && near(a.light, b.light, 1e-9) && near(a.clear[2] * a.clear[3], b.clear[2] * b.clear[3], 0.01));
        }
        assert_eq!(base.totals.covered, f.totals.covered);
        assert_eq!(base.checks.iter().filter(|c| c.group == "rooms" || c.group == "light").map(|c| (c.key.clone(), c.status)).collect::<Vec<_>>(), f.checks.iter().filter(|c| c.group == "rooms" || c.group == "light").map(|c| (c.key.clone(), c.status)).collect::<Vec<_>>());
    }
}

#[test]
fn a_house_over_the_line_fails_there_and_only_there() {
    let i = intake("KA", "Bengaluru");
    let own = Own { setbacks: [Some(3.0), Some(1.5), Some(2.0), Some(1.5)], source: "Layout sanction".into(), ..Default::default() };
    let run = |x, y| facts(&i, &[plan("a")], &Setup { plot: plot(12.0, 18.0), at: Some((x, y)), own: own.clone(), ..Default::default() }).unwrap();
    let f = run(2.0, 3.0);
    assert!((0..4).all(|k| find(&f, &format!("setback:{k}")).status == Status::Ok));
    let f = run(3.0, 2.9);
    assert_eq!([0, 1, 2, 3].map(|k| find(&f, &format!("setback:{k}")).status), [Status::Fail, Status::Fail, Status::Ok, Status::Ok]);
    let f = run(-0.2, 3.0);
    assert_eq!(f.spaces[3].have, None);
    assert_eq!(find(&f, "setback:3").have, "outside the plot");
    assert_eq!(find(&f, "setback:1").status, Status::Ok);
}

#[test]
fn a_skew_plot_is_measured_square_to_its_sides() {
    let c = four(12.0, 18.0, 13.0, 18.5, 21.9).unwrap();
    let a = geometry::primitives::area(&c);
    let s = Setup { plot: Some(Plot { shape: "four".into(), sizes: vec![], corners: c.clone(), sides: vec![0, 1, 2, 3] }), at: Some((2.0, 3.0)), ..Default::default() };
    let f = facts(&intake("KL", "Kochi"), &[plan("a")], &s).unwrap();
    for q in &f.spaces {
        let e = &f.plot.edges[usize::from(q.side)];
        let (p, n) = (Point::new(e.a[0], e.a[1]), Point::new(e.b[0], e.b[1]));
        let want = [(2.0, 3.0), (10.0, 3.0), (10.0, 13.0), (2.0, 13.0)].iter().map(|v| geometry::primitives::dist_to_segment(Point::new(v.0, v.1), p, n)).fold(f64::MAX, f64::min);
        assert!(near(q.have.unwrap(), want, 0.002), "side {}: {:?} {want}", q.side, q.have);
    }
    let strips: f64 = f.spaces.iter().map(|q| shapes::ring_area(q.strip.as_ref().unwrap())).sum();
    assert!(near(strips, a - 80.0, 0.1), "{strips} {}", a - 80.0);
}

#[test]
fn rooms_light_and_stairs_are_checked() {
    let i = intake("KA", "Bengaluru");
    let f = facts(&i, &[plan("a"), plan("b")], &Setup { plot: plot(12.0, 18.0), ..Default::default() }).unwrap();
    // living 7.6 × 4.7 m = 35.72 m² needs 3.57 m²; windows 2 × 2.4 × 1.2 = 5.76
    let c = find(&f, "light:GF:r1");
    assert_eq!((c.status, c.need.as_str(), c.have.as_str()), (Status::Ok, "at least 3.57 m²", "5.76 m²"));
    // bedroom 4.7 × 4.7 m needs 2.21 m² and has one window of 1.5 × 1.2 m
    let c = find(&f, "light:GF:r2");
    assert_eq!((c.status, c.need.as_str(), c.have.as_str()), (Status::Fail, "at least 2.21 m²", "1.80 m²"));
    assert_eq!(find(&f, "size:GF:r2").status, Status::Ok);
    assert_eq!(find(&f, "road").status, Status::Ask);
    assert!(f.checks.iter().filter(|c| c.status != Status::Ok).all(|c| !c.fix.is_empty()), "every problem has a way out");
    assert!(f.checks.iter().all(|c| c.status == Status::Ask || !c.need.is_empty() && !c.have.is_empty()));
}

#[test]
fn a_garage_counts_as_a_car_space() {
    let room = |w: f64, d: f64| Floor { rooms: vec![measure::RoomOut { id: "r".into(), name: String::new(), kind: geometry::RoomKind::Parking, polygon: vec![], area: w * d, clear: [1.0, 2.0, w, d], light: 0.0, joined: vec![], wet: None }], ..Default::default() };
    let one = garage(Some(&room(4.92, 2.92)));
    assert_eq!((one.len(), one[0].turn, one[0].width, one[0].depth, one[0].x), (1, 1, Some(2.5), Some(4.92), 3.46));
    assert_eq!(garage(Some(&room(7.6, 5.4))).len(), 2);
    assert!(garage(Some(&room(2.0, 5.0))).is_empty() && garage(None).is_empty());
}

#[test]
fn says_what_stands_in_a_wrong_place() {
    let b = Brief { plot_width: 12.0, plot_depth: 15.0, state_code: "KA".into(), city: "Bengaluru".into(), floors: 1, facing: Dir::ALL[0], road_width: Some(9.0), ..Brief::default() };
    let plans = suggest_with(&b, 7, None, 12).unwrap().choices[0].plans.clone();
    let mark = |id: &str, kind: &str, x: f64, y: f64| setup::Mark { id: id.into(), kind: kind.into(), x, y, ..Default::default() };
    let corners = [(0.0, 0.0), (12.0, 0.0), (12.0, 15.0), (0.0, 15.0)].map(|p| Point::new(p.0, p.1)).to_vec();
    let s = Setup { plot: Some(setup::Plot { shape: "rect".into(), sizes: vec![12.0, 15.0], corners, sides: vec![0, 1, 2, 3] }), marks: vec![mark("a", "sump", -3.0, 5.0), mark("b", "rwh", 6.0, 7.5), mark("c", "gate", 6.0, 0.0), mark("d", "rwh", 0.3, 0.3)], ..Default::default() };
    let f = facts(&intake("KA", "Bengaluru"), &plans, &s).unwrap();
    let of = |k: &str| f.checks.iter().find(|c| c.key == format!("place:{k}")).map(|c| c.status);
    assert_eq!((of("a"), of("b"), of("c"), of("d")), (Some(Status::Fail), Some(Status::Look), None, None));
}

#[test]
fn nothing_drawn_is_no_crash() {
    assert!(facts(&intake("KA", "Bengaluru"), &[], &Setup::default()).is_err());
    assert!(facts(&intake("KA", "Bengaluru"), &[FloorPlan::default()], &Setup::default()).is_err());
}

/// Houses of the plan maker, which keeps the open spaces on its own: what is
/// measured here must agree with what it was told.
#[test]
fn agrees_with_the_plan_maker() {
    let places = [("KA", "Bengaluru", 9.144, 12.192, 2), ("TN", "Chennai", 12.0, 18.0, 2), ("DL", "New Delhi", 10.0, 20.0, 3), ("TG", "Hyderabad", 12.0, 15.0, 2), ("MH", "Pune", 15.0, 20.0, 1), ("KL", "Kochi", 14.0, 18.0, 2)];
    let one = |(k, (state, city, w, d, floors)): (usize, (&str, &str, f64, f64, u32))| {
        let mut n = 0;
        let b = Brief { plot_width: w, plot_depth: d, state_code: state.into(), city: city.into(), floors, facing: Dir::ALL[k % 4], road_width: Some(9.0), ..Brief::default() };
        let Ok(sug) = suggest_with(&b, 7, None, 12) else { return 0 };
        let mut i = intake(state, city);
        i.building.floors_above_ground = floors;
        for c in sug.choices.iter().take(3) {
            let f = facts(&i, &c.plans, &Setup::default()).unwrap();
            assert!(!f.plot.given);
            if f.plot.drawn {
                assert!(near(f.plot.width, w, 0.011) && near(f.plot.depth, d, 0.011), "{city}: {} × {}", f.plot.width, f.plot.depth);
                for q in &f.spaces {
                    let want = sug.setbacks.sides()[usize::from(q.side)];
                    assert!(q.have.is_some_and(|h| h >= want - 0.011), "{city} side {}: {:?} below {want}", q.side, q.have);
                }
            }
            for (p, fl) in c.plans.iter().zip(&f.floors) {
                // the same floor area as in the estimate, but for open terraces and their parapets
                let m = geometry::analyze(p);
                let open: f64 = p.rooms.iter().filter(|r| matches!(r.kind, RoomKind::Terrace | RoomKind::Duct)).map(|r| r.area()).sum();
                let rail: f64 = p.walls.iter().filter(|w| w.height.is_some()).map(|w| w.length() * w.thickness).sum();
                let want = m.built_up_area - open;
                assert!(fl.areas.covered <= want * 1.003 + 0.1 && fl.areas.covered >= want * 0.997 - rail - 0.1, "{city} {}: {} against {want} (rail {rail})", fl.name, fl.areas.covered);
                assert_eq!(fl.covered.len(), 1, "one outline: the scrutiny file needs it");
            }
            let strips: f64 = f.spaces.iter().filter_map(|q| q.strip.as_ref()).map(shapes::ring_area).sum();
            assert!(near(strips, f.plot.measured - shapes::area(&f.outline), 0.6), "{city}: {strips}");
            n += 1;
        }
        n
    };
    let n: usize = std::thread::scope(|t| places.into_iter().enumerate().map(|p| { let one = &one; t.spawn(move || one(p)) }).collect::<Vec<_>>().into_iter().map(|h| h.join().expect("no panic")).sum());
    assert!(n >= 10, "only {n} houses");
}
