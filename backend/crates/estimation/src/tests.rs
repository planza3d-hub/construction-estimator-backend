use geometry::*;
use intake::*;
use norms::NormsBook;
use pricing::RateBook;
use rust_decimal::Decimal;

use super::*;

fn wall(id: &str, a: (f64, f64), b: (f64, f64), t: f64, kind: WallKind) -> Wall {
    Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: t, kind, height: None }
}

/// A 2BHK-style 10 × 8 m flat: living, 2 bedrooms, kitchen, toilet.
pub(crate) fn sample_plan() -> FloorPlan {
    use WallKind::*;
    let mut p = FloorPlan {
        id: "typ".into(),
        name: "Typical floor".into(),
        levels: 1,
        staircases: 1,
        walls: vec![
            wall("e1", (0., 0.), (10., 0.), 0.23, External),
            wall("e2", (10., 0.), (10., 8.), 0.23, External),
            wall("e3", (10., 8.), (0., 8.), 0.23, External),
            wall("e4", (0., 8.), (0., 0.), 0.23, External),
            wall("i1", (6., 0.), (6., 8.), 0.23, Internal),
            wall("i2", (6., 4.), (10., 4.), 0.115, Partition),
            wall("i3", (0., 5.), (6., 5.), 0.115, Partition),
            wall("i4", (3.5, 5.), (3.5, 8.), 0.115, Partition),
        ],
        openings: vec![
            Opening { id: "d-main".into(), wall_id: "e1".into(), kind: OpeningKind::Door, tag: Some("D".into()), position: 3.0, width: 1.0, height: None, sill: None },
            Opening { id: "d-b1".into(), wall_id: "i1".into(), kind: OpeningKind::Door, tag: Some("D1".into()), position: 2.0, width: 0.9, height: None, sill: None },
            Opening { id: "d-b2".into(), wall_id: "i1".into(), kind: OpeningKind::Door, tag: Some("D1".into()), position: 6.0, width: 0.9, height: None, sill: None },
            Opening { id: "d-k".into(), wall_id: "i3".into(), kind: OpeningKind::Opening, tag: None, position: 1.5, width: 0.9, height: None, sill: None },
            Opening { id: "d-t".into(), wall_id: "i4".into(), kind: OpeningKind::Door, tag: Some("D2".into()), position: 1.5, width: 0.75, height: None, sill: None },
            Opening { id: "w1".into(), wall_id: "e2".into(), kind: OpeningKind::Window, tag: Some("W".into()), position: 2.0, width: 1.5, height: None, sill: None },
            Opening { id: "w2".into(), wall_id: "e2".into(), kind: OpeningKind::Window, tag: Some("W".into()), position: 6.0, width: 1.5, height: None, sill: None },
            Opening { id: "w3".into(), wall_id: "e4".into(), kind: OpeningKind::Window, tag: Some("W1".into()), position: 5.0, width: 1.8, height: None, sill: None },
            Opening { id: "v1".into(), wall_id: "e3".into(), kind: OpeningKind::Ventilator, tag: Some("V".into()), position: 8.2, width: 0.6, height: None, sill: None },
        ],
        ..Default::default()
    };
    let labels = vec![
        (Point::new(3.0, 2.5), "LIVING".to_string()),
        (Point::new(8.0, 2.0), "BEDROOM 1".to_string()),
        (Point::new(8.0, 6.0), "BEDROOM 2".to_string()),
        (Point::new(1.5, 6.5), "KITCHEN".to_string()),
        (Point::new(4.7, 6.5), "TOILET".to_string()),
    ];
    p.rooms = detect_rooms(&p, &labels);
    p
}

fn sample_intake() -> ProjectIntake {
    let mut i = ProjectIntake::defaults_for(PropertySubtype::ApartmentLowRise);
    i.location.state_code = "MH".into();
    i.location.city = "Pune".into();
    i.building.floors_above_ground = 4;
    i.building.lifts = 1;
    i
}

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap()
}

#[test]
fn sample_plan_detects_five_rooms() {
    let p = sample_plan();
    assert_eq!(p.rooms.len(), 5, "{:#?}", p.rooms);
    let kinds: Vec<_> = p.rooms.iter().map(|r| r.kind).collect();
    for k in [RoomKind::Living, RoomKind::Bedroom, RoomKind::Kitchen, RoomKind::Toilet] {
        assert!(kinds.contains(&k), "{kinds:?}");
    }
}

#[test]
fn end_to_end_estimate() {
    let mut typ = sample_plan();
    typ.levels = 4;
    let rates = RateBook::new(pricing::sample_rates());
    let e = estimate(&sample_intake(), &[typ], &NormsBook::default(), &rates, today()).expect("estimate");

    assert_eq!(e.summary.storeys, 4);
    assert!(e.summary.grand_total > Decimal::ZERO);
    assert!(e.missing_rates.is_empty(), "{:?}", e.missing_rates);
    // Every material priced; totals reconcile.
    let mat_sum: Decimal = e.materials.iter().map(|m| m.amount).sum();
    assert_eq!(mat_sum, e.summary.material_cost);
    let boq_mat: Decimal = e.boq.iter().map(|s| s.material_cost).sum();
    assert!((boq_mat - mat_sum).abs() < Decimal::from(50), "BOQ {boq_mat} vs materials {mat_sum}");
    // BOQ labour reconciles exactly with the trade table and the summary.
    let boq_lab: Decimal = e.boq.iter().map(|s| s.labour_cost).sum();
    assert_eq!(boq_lab, e.summary.labour_cost);
    // Cost per sqft is in a believable band for sample rates (material + labour).
    let cps = e.summary.cost_per_sqft;
    assert!(cps > Decimal::from(800) && cps < Decimal::from(4500), "cost/sqft {cps}");
    // Sand shown in brass for Maharashtra.
    let sand = e.materials.iter().find(|m| m.code == "sand_msand").unwrap();
    assert_eq!(sand.local_unit, Some(Unit::Brass));
    // Bricks are counted.
    let bricks = e.materials.iter().find(|m| m.code == "brick_red_clay").unwrap();
    assert!(bricks.quantity > 10_000.0);
    assert!(e.issues.iter().any(|i| i.code == "pricing.sample_rates"));

    // Thumb-rule sanity check (RCC frame, material per sqft of built-up area).
    let sqft = e.summary.built_up_area_sqft;
    let per = |code: &str| e.materials.iter().filter(|m| m.code.starts_with(code)).map(|m| m.quantity).sum::<f64>() / sqft;
    let rmc_cement = per("rmc_") * 7.6; // ~380 kg/m³ ÷ 50
    println!("BUA {:.0} sqft | cost/sqft ₹{} | total ₹{}", sqft, e.summary.cost_per_sqft, e.summary.grand_total);
    println!("cement bags/sqft (site + RMC equiv.) {:.3}", per("cement_") + rmc_cement);
    println!("steel kg/sqft {:.2}", per("steel_"));
    println!("bricks/sqft {:.2}", per("brick_"));
    println!("sand cft/sqft {:.2}", per("sand_") / shared::units::M3_PER_CFT);
    println!("paint+primer L/sqft {:.3}", per("paint_") + per("primer_"));
    let steel = per("steel_");
    assert!((2.5..=6.0).contains(&steel), "steel kg/sqft {steel}");
    let bricks = per("brick_");
    // A standalone 80 m² box with 230 mm walls all round has a high wall-to-area
    // ratio (≈ 27 m³ masonry × 500 ÷ 906 sqft ≈ 15/sqft); apartments sharing
    // walls land nearer the 8–10/sqft thumb rule.
    assert!((5.0..=20.0).contains(&bricks), "bricks/sqft {bricks}");
    // JSON round-trip for storage.
    let json = serde_json::to_string(&e).unwrap();
    let _: EstimateResult = serde_json::from_str(&json).unwrap();
}

#[test]
fn blocking_errors_stop_estimate() {
    let mut i = sample_intake();
    i.location.state_code = String::new();
    let rates = RateBook::new(pricing::sample_rates());
    let err = estimate(&i, &[sample_plan()], &NormsBook::default(), &rates, today()).unwrap_err();
    assert!(err.iter().any(|x| x.code == "location.state_required"));
}

fn labour_estimate(edit: impl FnOnce(&mut ProjectIntake)) -> EstimateResult {
    let mut typ = sample_plan();
    typ.levels = 4;
    let mut i = sample_intake();
    edit(&mut i);
    estimate(&i, &[typ], &NormsBook::default(), &RateBook::new(pricing::sample_rates()), today()).expect("estimate")
}

#[test]
fn labour_is_priced_for_a_typical_plan() {
    let e = labour_estimate(|_| {});
    let s = &e.summary;
    assert!(s.include_labour);
    assert!(s.labour_cost > Decimal::ZERO);
    let lab: Decimal = e.labour.iter().map(|l| l.amount).sum();
    assert_eq!(lab, s.labour_cost);
    for code in ["labour_mason", "labour_mazdoor", "labour_bar_bender", "labour_painter", "labour_tiler", "labour_plumber", "labour_carpenter"] {
        let l = e.labour.iter().find(|l| l.code == code).unwrap_or_else(|| panic!("{code} missing"));
        assert!(l.days > 0.0 && l.amount > Decimal::ZERO, "{code}");
        assert!(l.rate_is_sample);
    }
    // Every line: amount = material + labour; labour lines sum to the line labour.
    for sec in &e.boq {
        assert_eq!(sec.amount, sec.material_cost + sec.labour_cost);
        for it in &sec.items {
            assert_eq!(it.amount, it.material_cost + it.labour_cost, "{}", it.id);
            assert_eq!(it.labour.iter().map(|l| l.amount).sum::<Decimal>(), it.labour_cost, "{}", it.id);
        }
    }
    // Labour per sqft of built-up area lands in a believable band
    // (formwork & excavation labour sit inside their works rates).
    let per_sqft = s.labour_cost / Decimal::from_f64_retain(s.built_up_area_sqft).unwrap();
    println!("labour ₹{} ({:.0} man-days) = ₹{per_sqft:.0}/sqft", s.labour_cost, s.labour_man_days);
    for l in &e.labour {
        println!("  {:<34} {:>8.1} d × ₹{} = ₹{}", l.name, l.days, l.rate.unwrap_or_default(), l.amount);
    }
    assert!(per_sqft > Decimal::from(120) && per_sqft < Decimal::from(600), "labour/sqft {per_sqft}");
    // Every BOQ item has a labour norm (or is a works rate).
    assert!(!e.issues.iter().any(|i| i.code == "labour.no_norm"), "{:?}", e.issues.iter().find(|i| i.code == "labour.no_norm"));
    assert!(!e.issues.iter().any(|i| i.code == "pricing.missing_labour_rates"));
}

#[test]
fn grand_total_arithmetic_includes_labour() {
    let e = labour_estimate(|i| {
        i.cost.labour_overhead_pct = 10.0;
        i.cost.contingency_pct = 5.0;
    });
    let s = &e.summary;
    assert_eq!(s.labour_overhead, shared::round_money(s.labour_cost / Decimal::from(10)));
    let base = s.material_cost + s.gst + s.transport + s.labour_cost + s.labour_overhead;
    assert_eq!(s.contingency, shared::round_money(base * Decimal::from(5) / Decimal::from(100)));
    assert_eq!(s.grand_total, base + s.contingency);
    let floors: Decimal = e.by_floor.iter().map(|f| f.amount).sum();
    let heads: Decimal = e.by_work_head.iter().map(|w| w.amount).sum();
    assert_eq!(floors, heads);
}

#[test]
fn labour_excluded_when_switched_off() {
    let on = labour_estimate(|_| {});
    let off = labour_estimate(|i| i.cost.include_labour = false);
    let s = &off.summary;
    assert!(!s.include_labour);
    assert_eq!(s.labour_cost, Decimal::ZERO);
    assert_eq!(s.labour_overhead, Decimal::ZERO);
    assert!(off.labour.is_empty());
    assert!(off.boq.iter().flat_map(|x| &x.items).all(|it| it.labour.is_empty() && it.amount == it.material_cost));
    assert_eq!(s.material_cost, on.summary.material_cost);
    assert!(on.summary.grand_total > s.grand_total);
}

#[test]
fn works_rate_items_carry_no_labour() {
    let e = labour_estimate(|_| {});
    let items: Vec<_> = e.boq.iter().flat_map(|s| &s.items).collect();
    let works = ["earth-", "misc-anti-termite", "elec-points-"];
    let mut seen = 0;
    for it in items.iter().filter(|it| works.iter().any(|p| it.id.starts_with(p))) {
        seen += 1;
        // Electrical points: only the DB fixing (electrician) is added.
        assert!(it.labour.iter().all(|l| l.code == "labour_electrician"), "{} {:?}", it.id, it.labour);
        if !it.id.starts_with("elec-") {
            assert_eq!(it.labour_cost, Decimal::ZERO, "{}", it.id);
            assert!(it.labour_note.is_some(), "{}", it.id);
        }
    }
    assert!(seen >= 3, "expected excavation / backfill / anti-termite items");
    // Formwork labour is in the formwork works rate: RCC items get no carpenter.
    for it in items.iter().filter(|it| it.id.starts_with("rcc-") || it.id.starts_with("fnd-")) {
        assert!(!it.labour.iter().any(|l| l.code == "labour_carpenter"), "{}", it.id);
    }
    // ...but they do get bar benders for their reinforcement.
    let slab = items.iter().find(|it| it.id.starts_with("rcc-slab-")).unwrap();
    assert!(slab.labour.iter().any(|l| l.code == "labour_bar_bender"));
    assert!(slab.unit_rate > slab.material_unit_rate);
}

#[test]
fn bengaluru_uses_city_day_rates() {
    let e = labour_estimate(|i| {
        i.location.state_code = "KA".into();
        i.location.city = "Bengaluru".into();
    });
    let mason = e.labour.iter().find(|l| l.code == "labour_mason").unwrap();
    assert_eq!(mason.rate, Some(Decimal::from(1150)));
    assert!(mason.rate_source.as_deref().unwrap_or("").contains("Bengaluru"));
}

#[test]
fn old_estimates_without_labour_still_deserialize() {
    let e = labour_estimate(|_| {});
    let mut v = serde_json::to_value(&e).unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("labour");
    for k in ["labour_cost", "labour_overhead", "include_labour", "labour_overhead_pct", "labour_man_days"] {
        o["summary"].as_object_mut().unwrap().remove(k);
    }
    for sec in o["boq"].as_array_mut().unwrap() {
        for it in sec["items"].as_array_mut().unwrap() {
            let it = it.as_object_mut().unwrap();
            for k in ["labour", "material_cost", "labour_cost", "material_unit_rate"] {
                it.remove(k);
            }
        }
    }
    let old: EstimateResult = serde_json::from_value(v).unwrap();
    assert!(!old.summary.include_labour);
}

#[test]
fn every_library_item_is_priced_without_extra_labour() {
    let book = RateBook::new(pricing::sample_rates());
    let on = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
    let mut p = sample_plan();
    for (n, line) in include_str!("../../takeoff/data/library_items.csv").lines().skip(1).enumerate() {
        let c: Vec<&str> = line.split(',').collect();
        if c[2] != "skip" {
            p.objects.push(PlacedObject { id: n.to_string(), item: c[0].into(), x: 0.0, y: 0.0, rotation: 0.0, width: 2.0, depth: 1.0, height: Some(1.0), elevation: None, label: None, color: None, material: None, style: None, second: None, mirrored: false, parts: vec![] });
        }
    }
    let mut i = sample_intake();
    i.building.floors_above_ground = 1;
    let e = estimate(&i, &[p], &NormsBook::default(), &book, on).unwrap();
    assert!(e.missing_rates.is_empty(), "{:?}", e.missing_rates);
    let lines: Vec<_> = e.boq.iter().flat_map(|s| &s.items).filter(|l| l.id.starts_with("lib-")).collect();
    assert!(lines.len() > 50);
    for l in lines {
        assert!(l.material_cost > Decimal::ZERO, "{} is not priced", l.id);
        assert!(l.labour.is_empty() && l.labour_note.is_some(), "{} must not get extra labour", l.id);
    }
}
