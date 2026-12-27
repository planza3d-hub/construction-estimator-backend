//! Plots of every kind with a wanted built-up area: does the house follow it?
//! And does the extra area go to the right rooms: any far too large is named.
//! `cargo run --release -p planner --example size -- [facing] [smallest plot, sq ft]`
use geometry::RoomKind;
use planner::{Brief, Choice, Parking, suggest, vastu::Dir};

/// Rooms larger than anyone would build them, with their sq ft.
fn halls(c: &Choice, ft: f64) -> String {
    let mut out = Vec::new();
    for r in c.plans.iter().flat_map(|p| &p.rooms) {
        let most = match r.kind {
            RoomKind::Staircase => 14.0,
            RoomKind::Living => 90.0,
            RoomKind::Dining => 40.0,
            RoomKind::Kitchen => 32.0,
            RoomKind::Bedroom => 48.0,
            RoomKind::Passage => 26.0,
            RoomKind::Parking => 42.0,
            RoomKind::Terrace => continue,
            _ if r.name.contains("toilet") => 14.0,
            _ => 60.0,
        };
        if r.area() > most {
            out.push(format!("{} {:.0}", r.name, r.area() / ft / ft));
        }
    }
    out.join(", ")
}

fn main() {
    let ft = 0.3048;
    let part = std::env::args().nth(1).unwrap_or_default();
    let from: f64 = std::env::args().nth(2).and_then(|a| a.parse().ok()).unwrap_or(0.0);
    println!("{:<46} opts   asked     got  off%  cover vastu(all)            ms", "plot (ft), sq ft of all floors");
    for (w, d, floors, beds, sqft) in [
        (95., 70., 2, 3, 3500.),
        (95., 70., 2, 5, 5300.),
        (95., 70., 2, 6, 7500.),
        (95., 70., 1, 4, 3000.),
        (30., 40., 2, 3, 1700.),
        (37., 53., 2, 4, 2400.),
        (60., 40., 2, 4, 2800.),
        (50., 80., 2, 5, 4200.),
        (42., 90., 3, 6, 5000.),
        (120., 100., 2, 7, 8000.),
        (22., 65., 2, 3, 1800.),
        (75., 33., 2, 4, 2600.),
        (100., 100., 2, 6, 5950.),
        (87., 115., 2, 6, 6800.),
        (100., 100., 1, 4, 3500.),
        (100., 100., 3, 6, 7800.),
    ] {
        if w * d < from {
            continue;
        }
        for facing in Dir::ALL {
            if !part.is_empty() && !part.contains(&format!("{facing:?}")) {
                continue;
            }
            let big = sqft > 2400.;
            let b = Brief {
                plot_width: w * ft, plot_depth: d * ft, floors, bedrooms: beds, bathrooms: beds, facing, built_up: Some(sqft * ft * ft),
                study: big, family: big && floors > 1, sitout: big, store: sqft > 3000., balconies: if big { 2 } else { 1 }, parking: Parking::Car,
                state_code: "KA".into(), city: "Mysuru".into(), ..Brief::default()
            };
            let t = std::time::Instant::now();
            let s = suggest(&b, 7, None).unwrap();
            let got = s.choices.first().map_or(0.0, |c| c.built_up / ft / ft);
            println!(
                "{:<46} {:>4} {:>7} {:>7.0} {:>5.1} {:>5}% {:<22} {:>5} {}",
                format!("{w}x{d} {facing:?} {floors}fl {beds}bed"), s.choices.len(), sqft, got, (got - sqft) / sqft * 100.0,
                s.choices.first().map_or(0, |c| c.cover), format!("{:?}", s.choices.iter().map(|c| c.vastu_score).collect::<Vec<_>>()), t.elapsed().as_millis(),
                s.choices.iter().map(|c| halls(c, ft)).filter(|t| !t.is_empty()).map(|t| format!("TOO BIG [{t}] ")).collect::<String>() + &s.left_out.clone().unwrap_or_default() + &s.advice.iter().map(|a| a.text.chars().take(90).collect::<String>()).collect::<Vec<_>>().join(" | ")
            );
        }
    }
}
