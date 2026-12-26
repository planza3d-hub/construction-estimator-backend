//! Many briefs in a row: how often there are plans, how many, how good.
//! `cargo run -p planner --example many -- 300`
use planner::{Brief, Parking, suggest_with, vastu::Dir};

fn main() {
    let effort: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(300);
    let ft = 0.3048;
    println!("{:<44} opts vastu time tried", "brief");
    let part = std::env::args().nth(2).unwrap_or_default();
    for (w, d, floors, beds, baths, parking) in [
        (20., 30., 2, 2, 2, Parking::Bikes),
        (20., 30., 3, 3, 3, Parking::Car),
        (20., 40., 2, 3, 3, Parking::Car),
        (25., 40., 2, 3, 3, Parking::Car),
        (30., 40., 1, 2, 2, Parking::Car),
        (30., 40., 1, 2, 1, Parking::Bikes),
        (30., 40., 2, 4, 4, Parking::Car),
        (30., 40., 3, 5, 5, Parking::Car),
        (30., 50., 1, 3, 2, Parking::Car),
        (30., 50., 2, 4, 4, Parking::TwoCars),
        (40., 60., 1, 3, 3, Parking::Car),
        (40., 60., 2, 5, 5, Parking::TwoCars),
        (50., 80., 1, 4, 4, Parking::TwoCars),
        (50., 80., 2, 6, 6, Parking::TwoCars),
        (15., 45., 2, 2, 2, Parking::Bikes),
        (60., 40., 2, 4, 4, Parking::Car),
    ] {
        for facing in Dir::ALL {
            if !part.is_empty() && !part.contains(&format!("{facing:?}")) {
                continue;
            }
            for vastu in [true, false] {
                if vastu != (w as u32 % 4 != facing as u32 % 2) && effort < 500 && !vastu {
                    continue;
                }
                let b = Brief { plot_width: w * ft, plot_depth: d * ft, floors, bedrooms: beds, bathrooms: baths, parking, facing, vastu, state_code: "KA".into(), city: "Bengaluru".into(), ..Brief::default() };
                let t = std::time::Instant::now();
                let s = suggest_with(&b, 1, None, effort).unwrap();
                println!(
                    "{:<44} {:>3} {:>5} {:>5}ms {:>5} {}",
                    format!("{w}x{d} {facing:?} {floors}fl {beds}bed {baths}bath {parking:?}{}", if vastu { " vastu" } else { "" }),
                    s.choices.len(),
                    s.choices.first().map_or(0, |c| c.vastu_score),
                    t.elapsed().as_millis(),
                    s.tried,
                    if let Some(l) = &s.left_out { l.clone() } else if s.choices.is_empty() { s.advice.iter().map(|a| a.text.clone()).collect::<Vec<_>>().join(" | ") } else { String::new() }
                );
            }
        }
    }
}
