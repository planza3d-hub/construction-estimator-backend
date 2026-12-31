//! Every rule against the design. A check says what is needed, what is there,
//! where the rule stands and how to put it right.

use geometry::{OpeningKind, RoomKind};
use serde::Serialize;

use crate::measure::{groups, label};
use crate::rules::{From, Limit};
use crate::setup::{MARKS, Mark, SIDES, Setup};
use crate::shapes::Ring;
use crate::{Facts, shapes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    /// Against the rule.
    Fail,
    /// The app has no way to know: a person has to confirm it.
    Look,
    /// Something was not entered yet.
    Ask,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// Stable name, to settle it.
    pub key: String,
    /// "plot", "size", "rooms", "light", "stairs", "site".
    pub group: String,
    pub title: String,
    pub place: String,
    pub need: String,
    pub have: String,
    pub status: Status,
    pub from: From,
    /// What to do about it.
    pub fix: String,
    /// Floor and room on the drawing.
    pub at: Option<(usize, String)>,
    /// What the architect wrote when settling it.
    pub settled: Option<String>,
    /// How far it is used up, 0 to 1 and above, where there is a limit.
    pub used: Option<f64>,
}

struct List {
    out: Vec<Check>,
}

impl List {
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, key: &str, group: &str, title: &str, place: &str, need: String, have: String, status: Status, from: From, fix: &str) -> &mut Check {
        self.out.push(Check {
            key: key.into(),
            group: group.into(),
            title: title.into(),
            place: place.into(),
            need,
            have,
            status,
            from,
            fix: if status == Status::Ok { String::new() } else { fix.into() },
            at: None,
            settled: None,
            used: None,
        });
        self.out.last_mut().expect("just added")
    }
    /// At most.
    fn most(&mut self, key: &str, title: &str, limit: &Limit, have: f64, unit: &str, fix: &str) {
        let show = |v: f64| format!("{v} {unit}").trim_end().to_string();
        match limit.value {
            Some(v) => {
                let s = if have <= v + 0.0051 { Status::Ok } else { Status::Fail };
                self.add(key, "size", title, "", format!("at most {}", show(v)), show(have), s, limit.from.clone(), fix).used = Some(have / v);
            }
            None if limit.unknown => {
                self.add(key, "size", title, "", "not known here".into(), show(have), Status::Ask, limit.from.clone(), "We hold no reliable figure for this place. Ask the office and enter it.");
            }
            None => {
                self.add(key, "size", title, "", "no limit here".into(), show(have), Status::Ok, limit.from.clone(), "");
            }
        }
    }
}

fn m(v: f64) -> String {
    format!("{v:.2} m")
}
fn m2(v: f64) -> String {
    format!("{v:.2} m²")
}

pub fn all(f: &Facts, s: &Setup, moved: &[String]) -> Vec<Check> {
    let mut l = List { out: Vec::new() };
    plot(&mut l, f, s);
    size(&mut l, f, s);
    rooms(&mut l, f);
    stairs(&mut l, f);
    site(&mut l, f, s);
    for name in moved {
        l.add(&format!("moved:{name}"), "size", "Floors over each other", name, "same place as the ground floor".into(), "drawn apart, moved by the app".into(), Status::Look, From::default(), "Check that this floor stands where it should over the ground floor.");
    }
    for c in &mut l.out {
        c.settled = s.settled.get(&c.key).cloned();
    }
    l.out
}

fn plot(l: &mut List, f: &Facts, s: &Setup) {
    let deed = From::local("Title deed and survey sketch", "", true);
    if !f.plot.given {
        l.add("plot", "plot", "Size of the plot", "", "as in the title deed".into(), format!("{} × {} proposed", m(f.plot.width), m(f.plot.depth)), Status::Ask, deed.clone(), if f.plot.drawn { "Taken from the compound wall in the plan. Check it against the deed and confirm." } else { "Enter the sides of the plot from the title deed." });
    }
    if let Some(d) = s.deed_area {
        let off = (f.plot.measured - d).abs() / d * 100.0;
        l.add("deed", "plot", "Area against the deed", "", m2(d), m2(f.plot.measured), if off <= 1.0 { Status::Ok } else { Status::Look }, deed, "The sides you entered give another area than the deed. The smaller one counts. Measure the plot again.");
    }
    if !s.roads.iter().any(|r| r.side == 0 && r.width > 0.0) {
        l.add("road", "plot", "Width of the road", "Front", "needed for height and floor area".into(), "not entered".into(), Status::Ask, From::local("Layout plan or road width certificate", "", true), "Enter the width of the road in front of the plot.");
    }
    if f.north.is_none() {
        l.add("north", "plot", "North", "", "on every plan".into(), "not entered".into(), Status::Ask, From::model("2.10.2 and 2.10.5"), "Set the direction of north on the site plan.");
    }
    let marks = s.landmarks.iter().filter(|l| !l.name.trim().is_empty()).count();
    l.add("key", "plot", "Landmarks on the key plan", "", "at least 2".into(), marks.to_string(), if marks >= 2 { Status::Ok } else { Status::Ask }, From::model("2.10.1"), "Name two known places near the plot with distance and direction.");
    for q in &f.spaces {
        let k = usize::from(q.side);
        let lim = &f.limits.setbacks[k];
        let need = lim.value.unwrap_or(0.0);
        // a plot without sides on this edge has no such space
        let have = q.have.map_or("outside the plot".into(), m);
        let ok = q.have.is_some_and(|h| h + 0.0051 >= need);
        let status = if !ok { Status::Fail } else if lim.from.sure { Status::Ok } else { Status::Look };
        let fix = if ok { "The figure comes from a general guide. Confirm it with the office." } else { "Move the house on the site plan, make it smaller on this side, or enter the setback of your office." };
        let c = l.add(&format!("setback:{k}"), "plot", &format!("{} setback", SIDES[k]), "", format!("at least {}", m(need)), have, status, lim.from.clone(), fix);
        c.used = (need > 0.0).then(|| q.have.map_or(2.0, |h| need / h.max(0.01)));
    }
    for q in &f.balconies {
        let k = usize::from(q.side);
        let Some(have) = q.have else {
            l.add(&format!("balcony:{k}"), "plot", "Balcony inside the plot", SIDES[k], "on your own land".into(), "beyond the plot".into(), Status::Fail, From::model("4.29.1"), "Make the balcony shorter or move the house.");
            continue;
        };
        let need = f.limits.setbacks[k].value.unwrap_or(0.0);
        let into = need - have;
        if into > 0.005 {
            let ok = into <= 1.205;
            l.add(&format!("balcony:{k}"), "plot", "Balcony over the setback", SIDES[k], "at most 1.20 m into the open space".into(), m(into), if ok { Status::Look } else { Status::Fail }, From::model("4.29.1"), if ok { "Many offices allow this only above 2.2 m height. Confirm it." } else { "Make the balcony shorter." });
        }
    }
}

fn size(l: &mut List, f: &Facts, s: &Setup) {
    let (t, lim, h) = (&f.totals, &f.limits, &f.heights);
    l.most("far", "Floor area ratio", &lim.far, t.far, "", "Build less floor area, or check which areas the office leaves out.");
    l.most("cover", "Ground coverage", &lim.cover, t.cover, "%", "Make the ground floor smaller.");
    let height = if lim.height_without_stilt { h.without_stilt.unwrap_or(h.roof) } else { h.roof };
    l.most("height", "Height to the roof slab", &lim.height, (height * 100.0).round() / 100.0, "m", "Lower the floors, take one floor away, or check the road width.");
    if lim.height.unknown && !s.roads.iter().any(|r| r.width > 0.0) && let Some(c) = l.out.last_mut() {
        c.fix = "Enter the road width: the height follows from it.".into();
    }
    let house = f.usage == "single";
    let two = f.floors.iter().flat_map(|q| &q.storeys).filter(|q| q.number >= 0).count();
    if h.roof > 15.0 || two > 4 {
        l.add("tall", "size", "Tall building", "", "fire approval and more drawings".into(), format!("{:.2} m, {two} floors", h.roof), Status::Look, From::model("2.10.6"), "Buildings above 15 m need approval from the fire service and drawings of escape routes and fire water. The app does not make these.");
    }
    l.add("plinth", "size", "Plinth above the ground", "", "at least 0.45 m".into(), m(h.plinth), if h.plinth >= 0.4499 { Status::Ok } else { Status::Fail }, From::model("4.2.1"), "Raise the plinth in the requirements.");
    let p = (0.9999..=1.2001).contains(&h.parapet);
    l.add("parapet", "size", "Parapet on the roof", "", "1.00 to 1.20 m".into(), m(h.parapet), if p { Status::Ok } else { Status::Fail }, From::model("4.12"), "Change the parapet height in the requirements.");
    if let Some(v) = h.mumty {
        l.add("mumty", "size", "Room over the stairs", "", "at most 3.00 m, else it counts as height".into(), m(v), if v <= 3.0 { Status::Ok } else { Status::Look }, From::model("4.29.3"), "Lower the stair room to 3 m.");
    }
    if house && t.units > 1 {
        l.add("units", "size", "Number of homes", "", "1 for a single house".into(), t.units.to_string(), Status::Look, From::default(), "Choose flats as the use, or set the number of homes to 1.");
    }
}

fn habitable(k: RoomKind) -> bool {
    matches!(k, RoomKind::Living | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Study | RoomKind::Hall)
}

fn rooms(l: &mut List, f: &Facts) {
    let h = &f.heights;
    for (fi, fl) in f.floors.iter().enumerate() {
        let clear = fl.storeys.iter().map(|t| t.height).fold(f64::MAX, f64::min) - h.slab;
        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let low = fl.storeys[0].number < 0;
        let need = if low { 2.4 } else { 2.75 };
        let stilt = fl.name == "Stilt floor";
        if stilt {
            // a floor for cars only
            l.add(&format!("clear:{}", fl.key), "rooms", "Clear height", &fl.name, "at least 2.40 m".into(), m(r2(clear)), if clear >= 2.3999 { Status::Ok } else { Status::Fail }, From::model("4.9.1"), "Raise the floor in the requirements.");
        } else {
            let from = From::model(if low { "4.10.4" } else { "4.3.1.1" });
            l.add(&format!("clear:{}", fl.key), "rooms", "Clear height", &fl.name, format!("at least {need:.2} m"), m(r2(clear)), if clear >= need - 1e-4 { Status::Ok } else { Status::Fail }, from, "Raise the floor-to-floor height in the requirements.");
        }
        if low {
            continue;
        }
        let mut large = fl.rooms.iter().any(|r| habitable(r.kind) && r.area >= 9.495 && r.clear[2].min(r.clear[3]) >= 2.395);
        for (k, r) in fl.rooms.iter().enumerate() {
            let place = format!("{} · {}", fl.name, label(fl, k));
            let (w, a) = (r.clear[2].min(r.clear[3]), r.area);
            let key = |t: &str| format!("{t}:{}:{}", fl.key, r.id);
            let have = format!("{}, {} wide", m2(a), m(w));
            let fits = |na: f64, nw: f64| if a + 0.005 >= na && w + 0.005 >= nw { Status::Ok } else { Status::Fail };
            let at = Some((fi, r.id.clone()));
            let bigger = "Move a wall in the plan until the room is large enough.";
            match r.kind {
                k if habitable(k) => {
                    // a dining place in the open plan is part of the living room
                    let part = r.kind == RoomKind::Dining && r.joined.iter().any(|j| habitable(fl.rooms[*j].kind));
                    if !part {
                        // one room of 9.5 m² is asked for; the others may be smaller
                        let (na, nw) = if large { (7.5, 2.1) } else { (9.5, 2.4) };
                        large = true;
                        l.add(&key("size"), "rooms", "Size of the room", &place, format!("{na} m², {nw} m wide"), have, fits(na, nw), From::model("4.3.2"), bigger).at = at;
                    }
                }
                RoomKind::Kitchen => {
                    let store = r.joined.iter().any(|j| fl.rooms[*j].kind == RoomKind::Store) || fl.rooms.iter().any(|q| matches!(q.kind, RoomKind::Store | RoomKind::Utility));
                    let na = if store { 4.5 } else { 5.0 };
                    l.add(&key("size"), "rooms", "Size of the kitchen", &place, format!("{na} m², 1.8 m wide"), have, fits(na, 1.8), From::model("4.4.2"), bigger).at = at;
                }
                RoomKind::Toilet | RoomKind::Bathroom => {
                    let (na, nw, what) = match r.wet.as_deref() {
                        Some("wc") => (1.1, 0.9, "Size of the toilet"),
                        Some("bath") => (1.8, 1.2, "Size of the bathroom"),
                        _ => (2.8, 1.2, "Size of bath and toilet"),
                    };
                    l.add(&key("size"), "rooms", what, &place, format!("{na} m², {nw} m wide"), have, fits(na, nw), From::model("4.5.2"), bigger).at = at.clone();
                    // air: a ventilator to the open air or to a shaft
                    l.add(&key("air"), "light", "Air for bath and toilet", &place, "opening of 0.30 m² to the open air or a shaft".into(), if r.light > 0.0 { m2(r.light) } else { "none".into() }, if r.light >= 0.295 { Status::Ok } else { Status::Fail }, From::model("4.5.3"), "Add a ventilator to an outside wall or a shaft, or make it larger.").at = at.clone();
                    let kitchen = fl.openings.iter().any(|o| o.kind == OpeningKind::Door && o.rooms.contains(&Some(k)) && o.rooms.iter().flatten().any(|j| fl.rooms[*j].kind == RoomKind::Kitchen));
                    if kitchen {
                        l.add(&key("door"), "rooms", "Door into the kitchen", &place, "no toilet door in a kitchen".into(), "opens into the kitchen".into(), Status::Fail, From::model("4.5.4"), "Give the toilet a door to another room.").at = at;
                    }
                }
                RoomKind::Store => {
                    l.add(&key("size"), "rooms", "Size of the store", &place, "3 m²".into(), m2(a), if a >= 2.995 { Status::Ok } else { Status::Look }, From::model("4.8.2"), "A smaller one may be shown as a cupboard.").at = at;
                }
                RoomKind::Parking if !stilt => {
                    let (x, y) = (r.clear[2].min(r.clear[3]), r.clear[2].max(r.clear[3]));
                    l.add(&key("size"), "rooms", "Size of the garage", &place, "3.00 × 6.00 m".into(), format!("{x:.2} × {y:.2} m"), if x >= 2.995 && y >= 5.995 { Status::Ok } else { Status::Look }, From::model("4.9.2"), "A small car stands in 2.3 × 4.5 m. Ask the office whether it counts as a parking space.").at = at;
                }
                _ => {}
            }
        }
        // light: rooms that are open to each other are measured together
        for g in groups(fl) {
            let live: Vec<usize> = g.iter().copied().filter(|k| habitable(fl.rooms[*k].kind) || fl.rooms[*k].kind == RoomKind::Kitchen).collect();
            let Some(&first) = live.first() else { continue };
            let floor: f64 = live.iter().map(|k| fl.rooms[*k].area).sum();
            let light: f64 = g.iter().map(|k| fl.rooms[*k].light).sum();
            let only_kitchen = live.iter().all(|k| fl.rooms[*k].kind == RoomKind::Kitchen);
            let need = floor / 10.0 * if only_kitchen { 1.25 } else { 1.0 };
            let place = format!("{} · {}", fl.name, live.iter().map(|k| label(fl, *k)).collect::<Vec<_>>().join(", "));
            let c = l.add(&format!("light:{}:{}", fl.key, fl.rooms[first].id), "light", "Windows", &place, format!("at least {}", m2(need)), if light > 0.0 { m2(light) } else { "none to the open air".into() }, if light + 0.005 >= need { Status::Ok } else { Status::Fail }, From::model("4.30.1.1: 1/10 of the floor, in a kitchen a quarter more; 1/6 in a hot and wet climate"), "Make a window larger or add one in an outside wall.");
            c.at = Some((fi, fl.rooms[first].id.clone()));
            c.used = Some(if light > 0.0 { need / light } else { 2.0 });
        }
    }
}

fn stairs(l: &mut List, f: &Facts) {
    let above = f.floors.iter().flat_map(|q| &q.storeys).filter(|t| t.number >= 0).count();
    let home = f.usage != "commercial";
    let mut any = false;
    for (fi, fl) in f.floors.iter().enumerate() {
        for st in fl.stairs.iter().filter(|s| s.up) {
            any = true;
            let from = From::model;
            let at = Some((fi, st.room.clone()));
            let key = |t: &str| format!("{t}:{}:{}", fl.key, st.room);
            let ok = |b: bool| if b { Status::Ok } else { Status::Fail };
            let wide = "Make the stair room wider in the plan.";
            let w = if home { 1.0 } else { 1.5 };
            // row houses with two storeys may have 0.75 m
            let small = home && above <= 2 && st.width >= 0.745;
            let state = if st.width + 0.005 >= w { Status::Ok } else if small { Status::Look } else { Status::Fail };
            l.add(&key("flight"), "stairs", "Width of the flight", &fl.name, format!("at least {w:.2} m"), m(st.width), state, from("4.17.2"), if small { "Less than 1 m is allowed only in row houses with two floors (0.75 m). Make the stair room wider." } else { wide }).at = at.clone();
            let t = if home { 250.0 } else { 300.0 };
            l.add(&key("tread"), "stairs", "Tread", &fl.name, format!("at least {t} mm"), format!("{} mm", st.tread), ok(st.tread + 0.5 >= t), from("4.17.3"), "Make the stair room longer in the plan.").at = at.clone();
            let r = if home { 190.0 } else { 150.0 };
            l.add(&key("riser"), "stairs", "Riser", &fl.name, format!("at most {r} mm"), format!("{:.0} mm", st.riser), ok(st.riser <= r + 0.5), from("4.17.4.1"), "Lower the floor height or make the stair room longer.").at = at.clone();
            let per = st.risers.div_ceil(st.flights.max(1));
            l.add(&key("steps"), "stairs", "Steps in one flight", &fl.name, "at most 12".into(), per.to_string(), ok(per <= 12), from("4.17.4.1"), "Add a landing: the floor is too high for two flights.").at = at;
        }
    }
    if above > 1 && !any {
        l.add("stairs", "stairs", "Stairs", "", "a stair to every floor".into(), "none found in the plans".into(), Status::Ask, From::model("4.17"), "Draw the stair room in the plan and name it Staircase, at the same place on every floor.");
    }
}

fn site(l: &mut List, f: &Facts, s: &Setup) {
    let has = |k: &str| f.marks.iter().any(|m| m.kind == k);
    let c = &f.limits.cars;
    let have = f.totals.cars;
    match c.value {
        Some(v) => {
            let ok = f64::from(have) >= v;
            l.add("cars", "site", "Car parking", "", if v == 0.0 { "none asked for".into() } else { format!("{v} car space{}", if v == 1.0 { "" } else { "s" }) }, have.to_string(), if ok { Status::Ok } else { Status::Fail }, c.from.clone(), "Put the missing car spaces on the site plan.");
        }
        None => {
            l.add("cars", "site", "Car parking", "", "not known here".into(), have.to_string(), Status::Ask, c.from.clone(), "Ask the office how many car spaces it wants and enter it.");
        }
    }
    let rain = has("rwh") || s.rwh_litres.is_some_and(|v| v > 0.0);
    let must = f.limits.rwh.value == Some(1.0);
    l.add("rwh", "site", "Rainwater harvesting", "", if must { "needed on this plot".into() } else { "not asked for on this plot".into() }, if rain { "planned".into() } else { "not planned".into() }, if rain || !must { Status::Ok } else { Status::Fail }, f.limits.rwh.from.clone(), "Put a rainwater pit on the site plan.");
    if f.limits.solar.value == Some(1.0) {
        l.add("solar", "site", "Solar water heater", "", "needed on this plot".into(), if s.solar == Some(true) { "planned".into() } else { "not planned".into() }, if s.solar == Some(true) { Status::Ok } else { Status::Fail }, f.limits.solar.from.clone(), "Say in the details that a solar water heater is planned.");
    }
    match s.drain.as_str() {
        "" => {
            l.add("drain", "site", "Waste water", "", "public sewer or septic tank".into(), "not entered".into(), Status::Ask, From::model("2.10.5"), "Say where the waste water goes.");
        }
        "septic" => {
            let ok = has("septic") && has("soak");
            l.add("drain", "site", "Septic tank and soak pit", "", "both on the site plan".into(), match (has("septic"), has("soak")) { (true, true) => "both".into(), (true, false) => "no soak pit".into(), (false, true) => "no septic tank".into(), _ => "none".into() }, if ok { Status::Ok } else { Status::Fail }, From::model("4.15"), "Put them on the site plan.");
        }
        _ => {}
    }
    // what cannot stand where it stands
    let plot = &f.plot.corners;
    let within = |m: &Mark, r: &Ring| geometry::primitives::point_in_polygon(geometry::Point::new(m.x, m.y), &shapes::points(r));
    for m in f.marks.iter().filter(|m| !matches!(m.kind.as_str(), "gate" | "wicket" | "pole" | "transformer" | "tree")) {
        let name = MARKS.iter().find(|k| k.0 == m.kind).map_or("", |k| k.1);
        if !within(m, plot) {
            l.add(&format!("place:{}", m.id), "site", name, "", "on your own plot".into(), "outside the plot".into(), Status::Fail, From::model("2.10.2"), "Drag it onto the plot.");
        } else if matches!(m.kind.as_str(), "septic" | "soak" | "rwh" | "borewell" | "chamber") && f.ground.iter().any(|q| within(m, &q[0]) && !q[1..].iter().any(|h| within(m, h))) {
            l.add(&format!("place:{}", m.id), "site", name, "", "in the open".into(), "under the house".into(), Status::Look, From::default(), "It could not be opened or cleaned there. Drag it into the open space.");
        }
    }
    // distances between things on the site
    let to = |kind: &str| f.marks.iter().filter(|m| m.kind == kind).collect::<Vec<_>>();
    let mut least: Option<f64> = None;
    for a in to("borewell") {
        for b in to("soak") {
            let d = (a.x - b.x).hypot(a.y - b.y);
            least = Some(least.map_or(d, |v: f64| v.min(d)));
        }
    }
    if let Some(d) = least {
        l.add("well", "site", "Soak pit to the borewell", "", "at least 18.00 m".into(), m(d), if d >= 17.995 { Status::Ok } else { Status::Fail }, From::model("4.15.1"), "Move one of them, or connect the house to the public sewer.");
    }
    let mut least: Option<f64> = None;
    for b in to("soak") {
        let p = geometry::Point::new(b.x, b.y);
        let half = b.width.unwrap_or(1.2) / 2.0;
        for r in f.outline.iter().map(|q| shapes::points(&q[0])) {
            let d = if geometry::primitives::point_in_polygon(p, &r) { 0.0 } else { (geometry::primitives::dist_to_polygon_boundary(p, &r) - half).max(0.0) };
            least = Some(least.map_or(d, |v: f64| v.min(d)));
        }
    }
    if let Some(d) = least {
        l.add("soak", "site", "Soak pit to the building", "", "at least 6.00 m".into(), m(d), if d >= 5.995 { Status::Ok } else { Status::Fail }, From::model("4.15.1"), "Move the pit, or connect the house to the public sewer. On small plots the office may accept less.");
    }
    if s.line.near {
        let (v, h) = match s.line.kv {
            k if k <= 0.65 => (2.5, 1.2),
            k if k <= 11.0 => (3.7, 1.2),
            k if k <= 33.0 => (3.7, 2.0),
            k => { let x = ((k - 33.0) / 33.0).ceil() * 0.3; (3.7 + x, 2.0 + x) }
        };
        // clear of it either beside or above
        let ok = s.line.across + 0.005 >= h && s.line.above + 0.005 >= v || s.line.across >= h + 3.0;
        l.add("line", "site", "Electric line", "", format!("{h:.2} m beside and {v:.2} m above"), format!("{:.2} m beside, {:.2} m above", s.line.across, s.line.above), if ok { Status::Ok } else { Status::Fail }, From::model("2.10.2, Table 2.3"), "Keep the building away from the line, or ask the electricity company to move it.");
    }
}
