//! Plots of every kind with a wanted built-up area: does the house follow it?
//! `cargo run --release -p planner --example size -- [facing]`
use planner::{Brief, Parking, suggest, vastu::Dir};

fn main() {
    let ft = 0.3048;
    let part = std::env::args().nth(1).unwrap_or_default();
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
    ] {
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
                s.left_out.clone().unwrap_or_default() + &s.advice.iter().map(|a| a.text.chars().take(90).collect::<String>()).collect::<Vec<_>>().join(" | ")
            );
        }
    }
}
