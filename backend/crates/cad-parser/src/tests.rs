use dxf::entities::{Arc, Entity, EntityType, Insert, Line, Text};
use dxf::enums::{AcadVersion, Units};
use dxf::{Block, Drawing, Point as DPoint};
use geometry::{OpeningKind, RoomKind, WallKind};

use super::*;

fn line(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let mut e = Entity::new(EntityType::Line(Line::new(DPoint::new(a.0, a.1, 0.0), DPoint::new(b.0, b.1, 0.0))));
    e.common.layer = layer.into();
    d.add_entity(e);
}

/// 5 m × 4 m (centre-line) room drawn as wall faces in millimetres, a 1000 mm
/// door gap in the bottom wall with a DOOR block, a window gap in the top wall
/// and a room label – the way an architect's DXF typically looks.
fn sample_dxf() -> Vec<u8> {
    let mut d = Drawing::new();
    d.header.version = AcadVersion::R2013;
    d.header.default_drawing_units = Units::Millimeters;
    let w = "A-WALL";
    // bottom wall with door gap 2000..3000
    line(&mut d, w, (-115., -115.), (2000., -115.));
    line(&mut d, w, (3000., -115.), (5115., -115.));
    line(&mut d, w, (115., 115.), (2000., 115.));
    line(&mut d, w, (3000., 115.), (4885., 115.));
    line(&mut d, w, (2000., -115.), (2000., 115.));
    line(&mut d, w, (3000., -115.), (3000., 115.));
    // right wall
    line(&mut d, w, (5115., -115.), (5115., 4115.));
    line(&mut d, w, (4885., 115.), (4885., 3885.));
    // top wall with window gap 1800..3000
    line(&mut d, w, (5115., 4115.), (3000., 4115.));
    line(&mut d, w, (1800., 4115.), (-115., 4115.));
    line(&mut d, w, (4885., 3885.), (3000., 3885.));
    line(&mut d, w, (1800., 3885.), (115., 3885.));
    // left wall
    line(&mut d, w, (-115., 4115.), (-115., -115.));
    line(&mut d, w, (115., 3885.), (115., 115.));

    let mut door = Block::default();
    door.name = "DOOR-1000".into();
    door.entities.push(Entity::new(EntityType::Line(Line::new(DPoint::new(0., 0., 0.), DPoint::new(0., 1000., 0.)))));
    door.entities.push(Entity::new(EntityType::Arc(Arc::new(DPoint::new(0., 0., 0.), 1000., 0., 90.))));
    d.add_block(door);
    let mut ins = Insert::default();
    ins.name = "DOOR-1000".into();
    ins.location = DPoint::new(2000., 115., 0.);
    let mut e = Entity::new(EntityType::Insert(ins));
    e.common.layer = "A-DOOR".into();
    d.add_entity(e);

    let mut win = Block::default();
    win.name = "WIN".into();
    win.entities.push(Entity::new(EntityType::Line(Line::new(DPoint::new(0., 0., 0.), DPoint::new(1200., 0., 0.)))));
    d.add_block(win);
    let mut ins = Insert::default();
    ins.name = "WIN".into();
    ins.location = DPoint::new(1800., 4000., 0.);
    let mut e = Entity::new(EntityType::Insert(ins));
    e.common.layer = "A-GLAZ".into();
    d.add_entity(e);

    for (txt, x, y) in [("BED ROOM", 2500., 2000.), ("D1", 2500., -500.), ("W1", 2400., 4500.)] {
        let mut t = Text::default();
        t.value = txt.into();
        t.location = DPoint::new(x, y, 0.);
        let mut e = Entity::new(EntityType::Text(t));
        e.common.layer = "A-ANNO-TEXT".into();
        d.add_entity(e);
    }
    let mut buf = Vec::new();
    d.save(&mut buf).unwrap();
    buf
}

fn opts() -> ImportOptions {
    ImportOptions {
        plan_id: "gf".into(),
        name: "Ground floor".into(),
        levels: 1,
        unit: None,
        mapping: LayerMapping::default(),
        file_id: None,
        file_name: Some("sample.dxf".into()),
        ..Default::default()
    }
}

#[test]
fn imports_walls_openings_and_room() {
    let (plan, report) = import_dxf(&sample_dxf(), &opts()).unwrap();
    assert_eq!(report.detected_unit, "mm");
    assert_eq!(plan.walls.len(), 4, "{:#?}\n{:#?}", plan.walls, report.issues);
    for w in &plan.walls {
        assert!((w.thickness - 0.23).abs() < 1e-9, "{w:?}");
        assert_eq!(w.kind, WallKind::External, "{w:?}");
    }
    // Centre-lines meet at the corners → closed 5 × 4 m loop.
    let m = geometry::analyze(&plan);
    assert!(m.envelope_closed, "{:#?}", plan.walls);
    assert!((m.external_centerline - 18.0).abs() < 1e-6, "{}", m.external_centerline);

    assert_eq!(plan.rooms.len(), 1);
    let r = &plan.rooms[0];
    assert_eq!(r.kind, RoomKind::Bedroom);
    assert!((r.area() - 4.77 * 3.77).abs() < 1e-6, "{}", r.area());

    let door = plan.openings.iter().find(|o| o.kind == OpeningKind::Door).expect("door");
    assert!((door.width - 1.0).abs() < 1e-9);
    assert_eq!(door.tag.as_deref(), Some("D1"));
    let win = plan.openings.iter().find(|o| o.kind == OpeningKind::Window).expect("window");
    assert!((win.width - 1.2).abs() < 1e-9);
    assert_eq!(win.tag.as_deref(), Some("W1"));
    assert!(report.layers.iter().any(|l| l.name == "A-WALL" && l.role == LayerRole::Wall));
}

#[test]
fn rejects_dwg_with_helpful_message() {
    let err = import_dxf(b"AC1032....", &opts()).unwrap_err();
    assert!(err.contains("DXF"));
}

#[test]
fn unit_override() {
    let mut o = opts();
    o.unit = Some("cm".into());
    let (_, report) = import_dxf(&sample_dxf(), &o).unwrap();
    assert_eq!(report.scale_to_m, 0.01);
}


/// DXF written by LibreDWG (dwg2dxf) ends with an empty THUMBNAILIMAGE
/// section, which the DXF reader cannot load; the importer must skip it.
#[test]
fn imports_dxf_with_empty_thumbnail_section() {
    let mut text = String::from_utf8(sample_dxf()).unwrap();
    let eof = text.rfind("EOF").unwrap();
    let eof_line = text[..eof].rfind("  0").unwrap();
    text.insert_str(eof_line, "  0\r\nSECTION\r\n  2\r\nTHUMBNAILIMAGE\r\n 90\r\n        5\r\n310\r\n\r\n  0\r\nENDSEC\r\n");
    let bytes = text.into_bytes();
    assert!(dxf::Drawing::load(&mut std::io::Cursor::new(&bytes)).is_err(), "reader should still reject the raw file");
    let (plan, report) = import_dxf(&bytes, &opts()).expect("import succeeds after stripping the thumbnail");
    assert_eq!(report.walls, plan.walls.len());
    assert!(plan.walls.len() >= 4);
}

#[test]
fn strip_thumbnail_keeps_text_mentioning_it() {
    let dxf = "  0\nSECTION\n  2\nENTITIES\n  0\nTEXT\n  1\nTHUMBNAILIMAGE\n  0\nENDSEC\n  0\nEOF\n";
    assert!(strip_thumbnail(dxf.as_bytes()).is_none());
}

/// Outer walls whose midpoint is exactly where an internal wall joins must
/// still be classified external (they were misread as internal before).
#[test]
fn two_room_plan_classifies_outer_walls_external() {
    let bytes = include_bytes!("../fixtures/two_rooms_mm.dxf");
    let (plan, report) = import_dxf(bytes, &opts()).expect("imports");
    assert_eq!(report.detected_unit, "mm");
    let ext = plan.walls.iter().filter(|w| w.kind == WallKind::External).count();
    let part = plan.walls.iter().filter(|w| w.kind == WallKind::Partition).count();
    assert_eq!((ext, part, plan.walls.len()), (4, 1, 5), "{:#?}", plan.walls);
    for w in plan.walls.iter().filter(|w| w.kind == WallKind::External) {
        assert!((w.thickness - 0.23).abs() < 0.005, "{w:?}");
    }
    let mut kinds: Vec<_> = plan.rooms.iter().map(|r| r.kind).collect();
    kinds.sort();
    assert_eq!(kinds, { let mut e = vec![RoomKind::Bedroom, RoomKind::Living]; e.sort(); e });
    let mut tags: Vec<_> = plan.openings.iter().map(|o| (o.kind, o.tag.clone().unwrap_or_default(), (o.width * 1000.0).round() as i64)).collect();
    tags.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(tags, vec![(OpeningKind::Door, "D1".into(), 1000), (OpeningKind::Door, "D2".into(), 900), (OpeningKind::Window, "W1".into(), 1500)]);
}

/// Checks a three-drawing file (see fixtures/make_floors.py): two floors in
/// building order, the furniture-layout copy skipped, hanger symbols on the
/// decoy layer "wall" ignored, corner doors found, exact room areas.
fn check_floors(floors: &[(geometry::FloorPlan, ImportReport)]) {
    assert_eq!(floors.len(), 2, "two floors imported");
    let (gf, gr) = &floors[0];
    let (ff, _) = &floors[1];
    assert_eq!(gf.name, "Ground Floor Plan");
    assert_eq!(ff.name, "First Floor Plan");
    let status: Vec<_> = gr.drawings.iter().map(|d| (d.status, d.duplicate_of)).collect();
    assert_eq!(status, vec![(DrawingStatus::Imported, None), (DrawingStatus::Imported, None), (DrawingStatus::Duplicate, Some(1))]);
    let rooms = |p: &geometry::FloorPlan| {
        let mut v: Vec<(String, i64)> = p.rooms.iter().map(|r| (r.name.clone(), (geometry::primitives::area(&r.polygon) * 100.0).round() as i64)).collect();
        v.sort();
        v
    };
    // interior 4.3275 x 6.77 m and half of it
    assert_eq!(rooms(gf), vec![("BED ROOM".into(), 2930), ("LIVING".into(), 2930)]);
    assert_eq!(rooms(ff), vec![("BED ROOM".into(), 1440), ("HALL".into(), 2930), ("TOILET".into(), 1440)]);
    for p in [gf, ff] {
        assert_eq!(p.walls.iter().filter(|w| w.kind == WallKind::External).count(), 4, "{}", p.name);
        assert!(p.walls.iter().all(|w| w.thickness == 0.23 || w.thickness == 0.115), "no hanger-symbol walls in {}", p.name);
        assert_eq!(p.openings.iter().filter(|o| o.kind == OpeningKind::Window).count(), 1, "{}", p.name);
    }
    assert_eq!(gf.openings.iter().filter(|o| o.kind == OpeningKind::Door).count(), 2);
    assert_eq!(ff.openings.iter().filter(|o| o.kind == OpeningKind::Door).count(), 2);
}

#[test]
fn multi_floor_dxf_reads_floors_skips_copies_and_decoys() {
    let floors = crate::import_dxf_all(include_bytes!("../fixtures/floors_mm.dxf"), &opts()).expect("imports");
    check_floors(&floors);
    assert!(floors[0].1.layers.iter().any(|l| l.name == "wall" && l.role == LayerRole::Ignored));
    assert!(floors[0].1.layers.iter().any(|l| l.name == "wl" && l.role == LayerRole::Wall));
    // choosing a drawing imports just that one
    let one = crate::import_dxf_all(include_bytes!("../fixtures/floors_mm.dxf"), &ImportOptions { part: Some(2), ..opts() }).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].0.rooms.len(), 3);
    assert!(crate::import_dxf_all(include_bytes!("../fixtures/floors_mm.dxf"), &ImportOptions { part: Some(9), ..opts() }).is_err());
}

#[test]
fn vector_pdf_reads_scale_and_floors() {
    let bytes = include_bytes!("../fixtures/floors_1to100.pdf");
    assert!(crate::is_pdf(bytes));
    let crate::PdfImport::Vector(floors) = crate::import_pdf(bytes, &opts()).expect("imports") else { panic!("vector PDF read as a scan") };
    assert!(floors[0].1.detected_unit.contains("1:100"), "{}", floors[0].1.detected_unit);
    check_floors(&floors);
}

/// Diagnostic: `IMPORT_FILE=<path.dxf|pdf> cargo test -p cad-parser inspect_file -- --ignored --nocapture`
#[test]
#[ignore]
fn inspect_file() {
    let path = std::env::var("IMPORT_FILE").expect("set IMPORT_FILE");
    let bytes = std::fs::read(&path).unwrap();
    let o = ImportOptions { name: "probe".into(), levels: 1, ..Default::default() };
    let floors = if crate::is_pdf(&bytes) {
        match crate::import_pdf(&bytes, &o).unwrap() {
            crate::PdfImport::Vector(f) => f,
            crate::PdfImport::Raster { ext, width_px, height_px, .. } => {
                println!("RASTER {ext} {width_px}x{height_px}");
                return;
            }
        }
    } else {
        crate::import_dxf_all(&bytes, &o).unwrap()
    };
    if let Ok(out) = std::env::var("IMPORT_JSON") {
        std::fs::write(out, serde_json::to_string(&floors.iter().map(|f| &f.0).collect::<Vec<_>>()).unwrap()).unwrap();
    }
    let r0 = &floors[0].1;
    println!("unit {} scale {}", r0.detected_unit, r0.scale_to_m);
    for d in &r0.drawings {
        println!("drawing {:?}", d);
    }
    for (plan, report) in &floors {
        println!("== {} levels {} : walls {} openings {} rooms {} columns {}", plan.name, plan.levels, report.walls, report.openings, report.rooms, report.columns);
        for r in &plan.rooms {
            let a = geometry::primitives::area(&r.polygon);
            println!("   room {:<16} {:?} {:.2} m2 ({:.0} sqft)", r.name, r.kind, a, a * 10.7639);
        }
        let mut t: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
        for w in &plan.walls {
            let e = t.entry(format!("{:?} {:.3}", w.kind, w.thickness)).or_default();
            e.0 += 1;
            e.1 += w.length();
        }
        for (k, (n, l)) in t {
            println!("   wall {k}: {n} = {l:.1} m");
        }
        for op in &plan.openings {
            println!("   opening {:?} {:?} {:.2}", op.kind, op.tag, op.width);
        }
        for i in &report.issues {
            println!("   issue {}: {}", i.code, i.message);
        }
    }
}

/// Scanned PDFs come back as a picture to trace over, as JPEG or PNG.
#[test]
fn scanned_pdf_becomes_underlay_image() {
    for (bytes, want) in [(&include_bytes!("../fixtures/scan_jpeg.pdf")[..], "jpg"), (&include_bytes!("../fixtures/scan_indexed.pdf")[..], "png")] {
        match crate::import_pdf(bytes, &opts()).expect("reads") {
            crate::PdfImport::Raster { image, ext, width_px, height_px, .. } => {
                assert_eq!(ext, want);
                assert_eq!((width_px, height_px), (1200, 900));
                assert!(image.starts_with(if want == "jpg" { &[0xFF, 0xD8][..] } else { &[0x89, b'P', b'N', b'G'][..] }));
            }
            _ => panic!("a scan was read as vector"),
        }
    }
}

/// A real drawing with walls only: no names, no door swings, windows as two
/// lines across the wall, balcony edges as single lines.
#[test]
fn unlabelled_plan_with_plain_gaps() {
    let (plan, report) = import_dxf(include_bytes!("../fixtures/plain_gaps_2bhk_m.dxf"), &opts()).unwrap();
    let rooms = |k: RoomKind| plan.rooms.iter().filter(|r| r.kind == k).count();
    assert_eq!(
        [RoomKind::Living, RoomKind::Bedroom, RoomKind::Toilet, RoomKind::Kitchen, RoomKind::Utility, RoomKind::Balcony, RoomKind::Passage].map(rooms),
        [1, 2, 2, 1, 1, 2, 1],
        "{:#?}",
        plan.rooms
    );
    let openings = |k: OpeningKind| plan.openings.iter().filter(|o| o.kind == k).count();
    // entrance, 2 bedrooms, 2 toilets; balcony doors; toilet ventilators
    assert_eq!([OpeningKind::Door, OpeningKind::SlidingDoor, OpeningKind::Ventilator, OpeningKind::Window].map(openings), [5, 2, 2, 4], "{:#?}", plan.openings);
    assert_eq!(plan.columns.len(), 6);
    assert!(report.issues.iter().any(|i| i.code == "import.rooms_guessed"));
}
