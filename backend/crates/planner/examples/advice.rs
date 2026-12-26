//! What is offered when a small plot cannot hold the wishes, and whether it
//! really works: `cargo run -p planner --example advice`
use planner::{Brief, suggest};
fn main() {
    for (w, d, floors, beds) in [(20.0, 30.0, 1, 3), (20.0, 30.0, 2, 4), (15.0, 40.0, 2, 3), (20.0, 40.0, 1, 3)] {
        let b = Brief { plot_width: w * 0.3048, plot_depth: d * 0.3048, floors, bedrooms: beds, bathrooms: beds, ..Brief::default() };
        let t = std::time::Instant::now();
        let s = suggest(&b, 5, None).unwrap();
        println!("{w}x{d} {floors} floors {beds} BHK: {} plans {:.1?}", s.choices.len(), t.elapsed());
        for a in &s.advice {
            let works = a.change.as_ref().map(|c| {
                let mut v = serde_json::to_value(&b).unwrap();
                v.as_object_mut().unwrap().extend(c.as_object().unwrap().clone());
                suggest(&serde_json::from_value(v).unwrap(), 5, None).unwrap().choices.len()
            });
            println!("   {} {}", a.text, works.map_or(String::new(), |n| format!("-> {n} plans")));
        }
    }
}
