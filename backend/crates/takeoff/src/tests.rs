//! Worked examples – every expected value below is hand-calculated so a QS
//! can verify the engine against first principles.

use geometry::*;
use intake::*;
use norms::NormsBook;

use super::*;

fn wall(id: &str, a: (f64, f64), b: (f64, f64), t: f64, kind: WallKind) -> Wall {
    Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: t, kind, height: None }
}

/// 5 m × 4 m (centre-line) single room, 230 mm external walls, one door
/// 1.0 × 2.1 on w1 and one window 1.2 × 1.2 on w3.
fn box_plan() -> FloorPlan {
    let mut p = FloorPlan {
        id: "gf".into(),
        name: "Ground floor".into(),
        levels: 1,
        walls: vec![
            wall("w1", (0., 0.), (5., 0.), 0.23, WallKind::External),
            wall("w2", (5., 0.), (5., 4.), 0.23, WallKind::External),
            wall("w3", (5., 4.), (0., 4.), 0.23, WallKind::External),
            wall("w4", (0., 4.), (0., 0.), 0.23, WallKind::External),
        ],
        openings: vec![
            Opening { id: "d1".into(), wall_id: "w1".into(), kind: OpeningKind::Door, tag: Some("D".into()), position: 2.5, width: 1.0, height: None, sill: None },
            Opening { id: "n1".into(), wall_id: "w3".into(), kind: OpeningKind::Window, tag: Some("W".into()), position: 2.5, width: 1.2, height: None, sill: None },
        ],
        ..Default::default()
    };
    p.rooms = detect_rooms(&p, &[(Point::new(2.5, 2.0), "BED ROOM".into())]);
    p
}

fn intake() -> ProjectIntake {
    let mut i = ProjectIntake::default();
    i.location.state_code = "KA".into();
    i.location.city = "Bengaluru".into();
    i.building.floors_above_ground = 1;
    i.materials.concrete_supply = ConcreteSupply::SiteMix;
    i.materials.grades.slab = ConcreteGrade::M25;
    i
}

fn run(i: &ProjectIntake, plans: &[FloorPlan]) -> Takeoff {
    let n = NormsBook::default();
    let (r, issues) = rules::resolve(i, plans, &n);
    assert!(r.is_some(), "{issues:?}");
    compute(i, &n, &r.unwrap(), plans)
}

fn item<'a>(t: &'a Takeoff, prefix: &str) -> &'a BoqItem {
    t.items.iter().find(|x| x.id.starts_with(prefix)).unwrap_or_else(|| panic!("no item {prefix}: {:#?}", t.items.iter().map(|x| &x.id).collect::<Vec<_>>()))
}

fn mat(it: &BoqItem, code: &str) -> f64 {
    it.materials.iter().filter(|m| m.code == code).map(|m| m.quantity).sum()
}

#[test]
fn brick_masonry_worked_example() {
    let t = run(&intake(), &[box_plan()]);
    let m = item(&t, "mas-external-230");
    // automatic columns 230 × 450: 4 corners (0.225 + 0.115 each) and one in the
    // middle of each 5 m wall (0.45 each) take 2.26 m out of the 18 m of wall
    // gross (18 − 2.26) × (3.0 − 0.45) × 0.23 = 9.23151
    // openings: 2.1 × 0.23 + 1.44 × 0.23 = 0.8142
    // lintels: (1.3 + 1.5) × 0.15 × 0.23 = 0.0966
    let expected = 9.23151 - 0.8142 - 0.0966;
    assert!((m.quantity - expected).abs() < 1e-3, "{} vs {expected}", m.quantity);
    // modular brick 190×90×90 + 10 mm joint → 500 bricks / m³
    assert!((mat(m, "brick_red_clay") - 500.0 * expected).abs() < 1.0);
    // mortar: (1 − 500 × 0.19 × 0.09 × 0.09) × 1.10 × 1.33 dry, 1:6 → cement bags
    let dry = (1.0 - 500.0 * 0.19 * 0.09 * 0.09) * 1.10 * 1.33 * expected;
    let bags = dry / 7.0 / (50.0 / 1440.0);
    assert!((mat(m, "cement_opc53") - bags).abs() < 0.05, "{} vs {bags}", mat(m, "cement_opc53"));
}

#[test]
fn internal_plaster_follows_is1200_part12() {
    let t = run(&intake(), &[box_plan()]);
    let p = item(&t, "pl-int-");
    // room 4.77 × 3.77 → perimeter 17.08; clear height 3.0 − 0.125 = 2.875
    // door 2.1 m² and window 1.44 m² are between 0.5 and 3 m² → one face
    // deducted, i.e. half on the inside and half on the outside
    let expected = 17.08 * 2.875 - (2.1 + 1.44) / 2.0;
    assert!((p.quantity - expected).abs() < 1e-3, "{} vs {expected}", p.quantity);
    let c = item(&t, "pl-ceiling-");
    assert!((c.quantity - 4.77 * 3.77).abs() < 1e-3);
}

#[test]
fn window_is_deducted_once_over_both_faces() {
    let t = run(&intake(), &[box_plan()]);
    let gross_in = 17.08 * 2.875;
    let gross_out = 18.92 * (3.0 + 0.45);
    let net = item(&t, "pl-int-").quantity + item(&t, "pl-ext-").quantity;
    assert!((gross_in + gross_out - net - (2.1 + 1.44)).abs() < 1e-2, "{net}");
}

/// Ground floor 5 × 4 m, upper floor half of it, with a stair room.
#[test]
fn smaller_upper_floor_leaves_roof_to_waterproof_and_stairs_cut_the_slab() {
    let gf = box_plan();
    let mut ff = box_plan();
    ff.id = "ff".into();
    for w in &mut ff.walls {
        for p in [&mut w.start, &mut w.end] {
            p.x /= 2.0;
        }
    }
    ff.openings.clear();
    ff.rooms = detect_rooms(&FloorPlan { rooms: vec![], ..ff.clone() }, &[]);
    let mut i = intake();
    i.building.floors_above_ground = 2;
    let t = run(&i, &[gf.clone(), ff.clone()]);
    let open = 5.23 * 4.23 - 2.73 * 4.23;
    assert!((item(&t, "wp-setback-gf").quantity - open).abs() < 1e-2);
    // the slab over the ground floor is still the whole ground floor
    assert!((item(&t, "rcc-slab-gf").quantity - 5.23 * 4.23 * 0.125).abs() < 1e-2);

    // turned over: the slab over the small floor carries the big one
    let t = run(&i, &[FloorPlan { id: "a".into(), ..ff }, FloorPlan { id: "b".into(), ..gf.clone() }]);
    assert!((item(&t, "rcc-slab-a").quantity - 5.23 * 4.23 * 0.125).abs() < 1e-2);

    // a stair room is cut out of every slab but the roof
    let mut s = gf;
    s.levels = 2;
    s.staircases = 1;
    s.rooms[0].kind = RoomKind::Staircase;
    let t = run(&i, &[s]);
    let (full, hole) = (5.23 * 4.23 * 0.125, 4.77 * 3.77 * 0.125);
    assert!((item(&t, "rcc-slab-").quantity - (2.0 * full - hole)).abs() < 1e-2);
}

#[test]
fn balcony_parapet_is_measured_at_its_own_height() {
    let mut p = box_plan();
    for (id, a, b) in [("b1", (5.0, 1.0), (6.5, 1.0)), ("b2", (6.5, 1.0), (6.5, 3.0)), ("b3", (6.5, 3.0), (5.0, 3.0))] {
        let mut w = wall(id, a, b, 0.1, WallKind::External);
        w.height = Some(1.0);
        p.walls.push(w);
    }
    p.rooms.clear();
    p.rooms = detect_rooms(&p, &[(Point::new(2.5, 2.0), "BED ROOM".into()), (Point::new(5.8, 2.0), "BALCONY".into())]);
    assert_eq!(p.rooms.len(), 2);
    let t = run(&intake(), &[p]);
    // outside: house face 16.82 m at 3.0 m, parapet 4.97 m at 1.0 m, plinth all round,
    // less half the door and window
    let low = 2.0 * 1.435 + 2.1;
    let house = 2.0 * (5.23 + 4.23) + 2.0 * 1.435 - low;
    let expected = house * 3.0 + low + (house + low) * 0.45 - 1.77;
    let got = item(&t, "pl-ext-").quantity;
    assert!((got - expected).abs() < 1e-2, "{got} vs {expected}");
}

#[test]
fn slab_concrete_m25_design_mix() {
    let t = run(&intake(), &[box_plan()]);
    let s = item(&t, "rcc-slab-");
    // built-up = carpet 17.9829 + wall footprint 18 × 0.23 = 22.1229 m²
    let bua = 4.77 * 3.77 + 18.0 * 0.23;
    assert!((s.quantity - bua * 0.125).abs() < 1e-3);
    assert!((mat(s, "cement_opc53") - bua * 0.125 * 380.0 / 50.0).abs() < 0.01);
    // slab steel 90 kg/m³
    assert!((mat(s, "steel_fe500d") - bua * 0.125 * 90.0).abs() < 0.01);
}

#[test]
fn rmc_used_for_structural_grades() {
    let mut i = intake();
    i.materials.concrete_supply = ConcreteSupply::ReadyMix;
    let t = run(&i, &[box_plan()]);
    let s = item(&t, "rcc-slab-");
    assert!(mat(s, "rmc_m25") > 0.0);
    assert_eq!(mat(s, "cement_opc53"), 0.0);
}

#[test]
fn flooring_and_doors_counted() {
    let t = run(&intake(), &[box_plan()]);
    let f = item(&t, "floor-vitrified600");
    // floor 17.9829 + skirting (17.08 − 1.0) × 0.1
    let expected = 4.77 * 3.77 + (17.08 - 1.0) * 0.1;
    assert!((f.quantity - expected).abs() < 1e-3);
    let d = item(&t, "dw-0-D-1000x2100");
    assert_eq!(d.quantity, 1.0);
    assert!((mat(d, "door_frame_sal") - (2.0 * 2.1 + 1.0)).abs() < 1e-9);
}

#[test]
fn aluminium_formwork_has_no_bricks() {
    let mut i = intake();
    i.structure.system = StructuralSystem::AluminiumFormwork;
    let t = run(&i, &[box_plan()]);
    assert!(t.items.iter().all(|x| !x.id.starts_with("mas-external")));
    assert!(t.items.iter().any(|x| x.id.starts_with("rcc-walls-")));
    assert!(t.items.iter().all(|x| !x.id.starts_with("rcc-columns-")));
}

#[test]
fn every_system_and_foundation_runs() {
    use FoundationType::*;
    use StructuralSystem::*;
    for sys in [RccFrame, LoadBearing, AluminiumFormwork, Precast, SteelPeb] {
        for f in [Isolated, Combined, Strip, Raft, Pile] {
            for basements in [0, 1] {
                let mut i = intake();
                i.structure.system = sys;
                i.structure.foundation = f;
                i.building.basements = basements;
                i.services.fire_fighting = true;
                i.services.hvac = true;
                i.building.lifts = 1;
                let mut top = box_plan();
                top.id = "tf".into();
                top.levels = 2;
                top.staircases = 1;
                let mut plans = vec![box_plan(), top];
                if basements == 1 {
                    let mut b = box_plan();
                    b.id = "b1".into();
                    plans.insert(0, b);
                }
                let t = run(&i, &plans);
                if sys == RccFrame && f == Strip {
                    assert!(t.items.iter().any(|x| x.id == "fnd-plinth-beam") && t.items.iter().any(|x| x.id == "fnd-column-stubs"));
                }
                if basements == 1 && sys != SteelPeb {
                    assert!(!t.items.iter().any(|x| x.id == "mas-external-230-b1"), "basement outer walls are the retaining wall");
                }
                assert!(!t.items.is_empty(), "{sys:?} {f:?}");
                for it in &t.items {
                    assert!(it.quantity.is_finite() && it.quantity >= 0.0, "{sys:?} {f:?} {}", it.id);
                    for m in &it.materials {
                        assert!(m.quantity.is_finite() && m.quantity >= 0.0, "{sys:?} {f:?} {} {}", it.id, m.code);
                    }
                }
            }
        }
    }
}

#[test]
fn storeys_are_summed_into_one_line() {
    let mut p = box_plan();
    p.levels = 3;
    let mut i = intake();
    i.building.floors_above_ground = 3;
    let one = run(&intake(), &[box_plan()]);
    let three = run(&i, &[p]);
    let a = item(&one, "rcc-slab-").quantity;
    let b = item(&three, "rcc-slab-").quantity;
    assert!((b - 3.0 * a).abs() < 1e-3);
    assert!(item(&three, "rcc-slab-").derivation.formula.contains("summed over 3 storeys"));
}

fn placed(id: &str, item: &str, w: f64, d: f64, h: f64) -> PlacedObject {
    PlacedObject { id: id.into(), item: item.into(), x: 1.0, y: 1.0, rotation: 0.0, width: w, depth: d, height: Some(h), elevation: None, label: None, color: None, material: None, style: None, second: None, mirrored: false, parts: vec![] }
}

#[test]
fn library_items_are_measured_once() {
    let mut p = box_plan();
    p.levels = 3;
    p.objects = vec![
        placed("a", "wardrobe", 1.8, 0.6, 2.1),
        placed("b", "bed-king", 1.95, 2.1, 1.05),
        placed("c", "bed-king", 1.95, 2.1, 1.05),
        placed("d", "counter-l", 2.7, 2.4, 0.85),
        placed("e", "driveway", 3.5, 6.0, 0.03),
        placed("f", "wc", 0.4, 0.7, 0.8),
        placed("g", "car-sedan", 1.8, 4.5, 1.4),
        placed("h", "no-such-item", 1.0, 1.0, 1.0),
    ];
    let mut i = intake();
    i.building.floors_above_ground = 3;
    let t = run(&i, &[p.clone()]);
    let q = |code: &str| item(&t, &format!("lib-{code}-")).quantity;
    assert!((q("int_wardrobe") - 1.8 * 2.1 * 3.0).abs() < 1e-2); // front area, 3 storeys
    assert!((q("int_bed_king") - 6.0).abs() < 1e-9); // 2 per floor
    assert!((q("int_kitchen_base") - (2.7 + 2.4 - 0.6) * 3.0).abs() < 1e-2);
    assert!((q("site_paving") - 21.0).abs() < 1e-2); // on the ground once, not per storey
    assert_eq!(t.items.iter().filter(|x| x.id.starts_with("lib-")).count(), 4, "WC and car are not priced here");
    assert!(t.issues.iter().any(|x| x.code == "library.unknown_items" && x.message.contains("no-such-item")));

    i.services.interiors = false;
    let t = run(&i, &[p]);
    assert!(!t.items.iter().any(|x| x.id.starts_with("lib-")));
}

#[test]
fn a_room_design_is_measured() {
    let mut p = box_plan();
    let room = p.rooms[0].clone();
    let xs = room.polygon.iter().map(|q| q.x);
    let (x0, x1) = (xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max));
    let y1 = room.polygon.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    let mut i = intake();
    let plain = run(&i, &[p.clone()]);
    assert!(!plain.items.iter().any(|x| x.id.starts_with("design-")));

    let finish = |m: &str| DesignFinish { material: m.into(), color: "#808080".into() };
    // television in the middle of the top wall, facing down
    let mut tv = placed("tv", "tv-unit", 1.8, 0.4, 0.5);
    (tv.x, tv.y) = ((x0 + x1) / 2.0, y1 - 0.22);
    p.objects = vec![tv];
    p.designs = vec![RoomDesign {
        room_id: room.id.clone(),
        wall: finish("paint"),
        feature: FeatureWall { place: "tv".into(), style: "fluted".into(), material: "walnut".into(), color: "#808080".into(), centre: Some(finish("marble_white")), glow: true },
        floor: Some(finish("marble_beige")),
        ceiling: DesignCeiling { style: "cove".into(), color: "#ffffff".into(), glow: true, spots: true, finish: None },
        light: DesignLight { tone: "warm".into(), fixture: "chandelier".into(), level: String::new() },
        curtain: DesignCurtain { style: "layered".into(), color: "#ffffff".into() },
        ..Default::default()
    }];
    let t = run(&i, &[p.clone()]);
    let q = |code: &str| item(&t, &format!("design-{code}-")).quantity;
    let half = (1.8f64 / 2.0 + 0.22).max(1.0).min((x1 - x0) * 0.34);
    let top = i.building.typical_floor_height;
    let low = q("int_wall_marble") / (2.0 * half);
    assert!(low > 2.4 && low < top.max(i.building.ground_floor_height), "slab from floor to ceiling, got {low}");
    assert!(q("int_wall_veneer") + q("int_wall_marble") <= (x1 - x0) * low + 1e-6);
    assert!((q("int_chandelier") - 1.0).abs() < 1e-9);
    assert!(q("int_spot_light") >= 4.0);
    assert!(t.items.iter().any(|x| x.id.starts_with("floor-marble-")));
    assert!(t.items.iter().any(|x| x.id.starts_with("misc-false-ceiling-")));

    // a round-cornered niche: its back, the boxing around it, a cluster of globes
    p.designs[0].feature = FeatureWall { place: "tv".into(), style: "arch".into(), material: "stone_sheet".into(), color: "#808080".into(), centre: None, glow: false };
    p.designs[0].light.fixture = "globes".into();
    let t = run(&i, &[p.clone()]);
    let q = |code: &str| item(&t, &format!("design-{code}-")).quantity;
    let sheet = q("int_wall_sheet");
    assert!(sheet > 0.8 * 2.44 * (low - 0.26) && sheet < 2.44 * (low - 0.26), "niche {sheet}");
    assert!(sheet + q("int_wall_boxing") <= (x1 - x0) * low + 1e-6);
    assert!((q("int_globe_light") - 1.0).abs() < 1e-9);

    i.services.interiors = false;
    assert!(!run(&i, &[p]).items.iter().any(|x| x.id.starts_with("design-")));
}

#[test]
fn a_designed_kitchen_replaces_the_standard_platform() {
    let mut p = box_plan();
    p.rooms[0].kind = RoomKind::Kitchen;
    p.openings.clear();
    let room = p.rooms[0].clone();
    let i = intake();
    assert!(run(&i, &[p.clone()]).items.iter().any(|x| x.id.starts_with("misc-kitchen-platform")));

    let (cx, y1) = (room.polygon.iter().map(|q| q.x).sum::<f64>() / room.polygon.len() as f64, room.polygon.iter().map(|q| q.y).fold(f64::MIN, f64::max));
    let mut unit = |id: &str, item: &str, w: f64, d: f64, h: f64, z: f64| {
        let mut o = placed(id, item, w, d, h);
        (o.x, o.y, o.elevation) = (cx, y1 - d / 2.0 - 0.02, Some(z));
        p.objects.push(o);
    };
    unit("c", "counter", 2.4, 0.6, 0.86, 0.0);
    unit("w", "wall-cabinet", 2.0, 0.34, 0.72, 1.46);
    unit("f", "wall-cabinet", 0.7, 0.6, 0.4, 1.84);
    unit("h", "chimney", 0.9, 0.48, 1.0, 1.58);
    let finish = |m: &str| DesignFinish { material: m.into(), color: "#808080".into() };
    p.designs = vec![RoomDesign {
        room_id: room.id.clone(),
        wall: finish("paint"),
        kitchen: Some(KitchenDesign { lower_finish: finish("walnut"), upper_finish: finish("gloss"), loft_finish: Some(finish("walnut")), tall_finish: finish("matte"), counter: finish("quartz"), splash: finish("tile"), glow: true, hood: "chimney".into(), ..Default::default() }),
        ..Default::default()
    }];
    let t = run(&i, &[p.clone()]);
    let q = |id: &str| item(&t, id).quantity;
    assert!(!t.items.iter().any(|x| x.id.starts_with("misc-kitchen-platform") || x.id.starts_with("floor-dado-kitchen")), "counted once");
    assert!((q("lib-int_kitchen_base-") - 2.4).abs() < 1e-6);
    assert!((q("lib-int_kitchen_wall-") - (2.0 * 0.72 + 0.7 * 0.4)).abs() < 1e-2);
    assert!((q("lib-int_chimney-") - 1.0).abs() < 1e-9);
    assert!((q("design-int_top_quartz-") - 2.4 * 0.6).abs() < 1e-2);
    assert!((q("design-int_wall_tile-") - 2.4 * 0.6).abs() < 1e-2, "0.6 m from worktop to wall units");
    assert!((q("design-int_shutter_veneer-") - (2.4 * 0.76 + 0.7 * 0.4)).abs() < 1e-2, "base units and the loft row above the fridge");
    assert!((q("design-int_shutter_acrylic-") - 2.0 * 0.72).abs() < 1e-2, "wall cabinets below the loft");
    assert!((q("design-int_cove_light-") - 2.0).abs() < 1e-2);

    // another worktop is another line, the rest stays
    p.designs[0].kitchen.as_mut().unwrap().counter = finish("marble_black");
    let t = run(&i, &[p]);
    assert!((item(&t, "design-int_top_marble-").quantity - 1.44).abs() < 1e-2);
    assert!(!t.items.iter().any(|x| x.id.starts_with("design-int_top_quartz-")));
}

/// A front of 5.23 m × 3.45 m to the roof, with 4 m² of stone and 3 lamps.
fn front(plan: &FloorPlan) -> FrontDesign {
    let q = |code: &str, quantity: f64| FrontQuantity { code: code.into(), quantity };
    FrontDesign {
        made_for: FrontFrame { x: vec![0.0, front_width(std::slice::from_ref(plan), FrontSide::Bottom)], z: vec![0.0, 0.45, 3.45, 4.45] },
        railing: FrontRailing { style: "glass".into(), color: "#222222".into() },
        measured: vec![q("fe_stone", 4.0), q("fe_covered", 4.0), q("fe_lamp", 3.0), q("fe_unknown", 9.0)],
        ..Default::default()
    }
}

#[test]
fn a_designed_front_is_priced_and_needs_less_paint() {
    let plain = box_plan();
    let mut p = box_plan();
    p.front = Some(front(&p));
    let (before, t) = (run(&intake(), &[plain]), run(&intake(), &[p]));
    assert!((item(&t, "front-fe_stone").quantity - 4.0).abs() < 1e-9);
    assert!((item(&t, "front-fe_lamp").quantity - 3.0).abs() < 1e-9);
    assert!(t.items.iter().all(|i| i.id != "front-fe_unknown" && i.id != "front-fe_covered"));
    let saved = item(&before, "paint-ext-").quantity - item(&t, "paint-ext-").quantity;
    assert!((saved - 4.0).abs() < 1e-6, "{saved}");
}

#[test]
fn a_front_grows_with_the_house() {
    let mut p = box_plan();
    p.front = Some(front(&p));
    // 1.046 m wider: 20 % of 5.23 m
    for w in &mut p.walls {
        for e in [&mut w.start, &mut w.end] {
            if e.x > 1.0 {
                e.x += 1.046;
            }
        }
    }
    p.rooms = detect_rooms(&p, &[(Point::new(2.5, 2.0), "BED ROOM".into())]);
    let t = run(&intake(), &[p]);
    assert!((item(&t, "front-fe_stone").quantity - 4.8).abs() < 1e-6, "{}", item(&t, "front-fe_stone").quantity);
    assert!((item(&t, "front-fe_lamp").quantity - 3.0).abs() < 1e-9);
}

#[test]
fn a_railing_takes_the_place_of_the_balcony_wall() {
    let mut p = box_plan();
    for (id, a, b) in [("b1", (1.0, 0.0), (1.0, -1.5)), ("b2", (1.0, -1.5), (3.0, -1.5)), ("b3", (3.0, -1.5), (3.0, 0.0))] {
        let mut w = wall(id, a, b, 0.115, WallKind::External);
        w.height = Some(1.0);
        p.walls.push(w);
    }
    p.rooms = detect_rooms(&p, &[(Point::new(2.5, 2.0), "BED ROOM".into()), (Point::new(2.0, -0.8), "BALCONY".into())]);
    let wall_before = item(&run(&intake(), &[p.clone()]), "mas-external-115").quantity;
    p.front = Some(front(&p));
    let t = run(&intake(), &[p.clone()]);
    let wall_after = t.items.iter().filter(|x| x.id.starts_with("mas-external-115")).map(|x| x.quantity).sum::<f64>();
    assert!(wall_after < wall_before * 0.2, "{wall_after} of {wall_before}");
    // the solid one stays
    p.front.as_mut().unwrap().railing.style = "solid".into();
    assert!((item(&run(&intake(), &[p]), "mas-external-115").quantity - wall_before).abs() < 1e-9);
}
