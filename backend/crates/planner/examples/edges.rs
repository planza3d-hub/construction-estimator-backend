//! The hard ends: very narrow plots and very large homes. How many plans, how
//! close to the wanted size: `cargo run --release -p planner --example edges -- narrow|large`
use planner::{Brief, Parking, suggest, vastu::Dir};

fn main() {
    let part = std::env::args().nth(1).unwrap_or_default();
    let ft = 0.3048;
    let narrow = [
        (12., 40., 2, 2), (12., 50., 3, 3), (13., 45., 2, 2), (14., 40., 2, 2), (15., 30., 2, 2), (15., 40., 2, 3), (15., 50., 1, 1), (15., 60., 2, 3),
        (16., 40., 2, 2), (17., 45., 2, 3), (18., 45., 2, 3), (18., 60., 1, 2), (20., 60., 1, 2), (20., 80., 2, 4),
    ];
    let large = [
        (60., 90., 2, 5, 6000.), (80., 100., 2, 6, 8000.), (100., 100., 2, 6, 10000.), (100., 120., 3, 7, 14000.), (100., 150., 2, 8, 12000.), (75., 100., 1, 4, 5000.), (100., 100., 1, 5, 7000.),
    ];
    // `large 80` runs only plots that wide
    let only: Option<f64> = if part == "plots" { None } else { std::env::args().nth(2).and_then(|a| a.parse().ok()) };
    let run = |w: f64, d: f64, floors: u32, beds: u32, sqft: Option<f64>, facing: Dir| {
        if only.is_some_and(|o| o != w) { return }
        let b = Brief {
            plot_width: w * ft, plot_depth: d * ft, floors, bedrooms: beds, bathrooms: beds, built_up: sqft.map(|a| a * ft * ft), facing,
            parking: if w < 18. { Parking::Bikes } else if w > 50. { Parking::TwoCars } else { Parking::Car },
            state_code: "KA".into(), city: "Bengaluru".into(), ..Brief::default()
        };
        let t = std::time::Instant::now();
        let s = match suggest(&b, 1, None) { Ok(s) => s, Err(e) => return println!("{w}x{d}: {e}") };
        let sizes: Vec<i64> = s.choices.iter().map(|c| (c.built_up / ft / ft).round() as i64).collect();
        println!("{w}x{d} {facing:?} {floors}fl {beds}bed want {:?} setb {:?}: {} plans {sizes:?} {:.1?} left out {:?} | {}", sqft, s.setbacks.sides(), s.choices.len(), t.elapsed(), s.left_out,
            s.advice.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" / "));
    };
    // `plots 14x50:2:2 12x60:2:2` (width x depth : floors : bedrooms) runs only these
    if part == "plots" {
        for a in std::env::args().skip(2) {
            let n: Vec<f64> = a.split(['x', ':']).filter_map(|v| v.parse().ok()).collect();
            let [w, d, f, beds] = n[..] else { panic!("write a plot as 14x50:2:2") };
            for facing in [Dir::E, Dir::S] { run(w, d, f as u32, beds as u32, None, facing); }
        }
        return;
    }
    if part != "large" {
        for (w, d, f, b) in narrow { run(w, d, f, b, None, if (w as u32) % 2 == 0 { Dir::E } else { Dir::S }); }
    }
    if part != "narrow" {
        for (w, d, f, b, a) in large { run(w, d, f, b, Some(a), Dir::N); }
    }
}
