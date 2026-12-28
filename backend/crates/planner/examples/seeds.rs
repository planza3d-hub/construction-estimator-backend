//! How reliably one brief gives plans: `cargo run --release -p planner --example seeds -- '{…}' [effort] [tries]`
use planner::{Brief, suggest_with};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let b: Brief = serde_json::from_str(&a[0]).expect("brief");
    let n = |i: usize, d: usize| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(d);
    for seed in 1..=n(2, 5) as u64 {
        let t = std::time::Instant::now();
        let s = suggest_with(&b, seed, None, n(1, 600)).unwrap();
        println!("seed {seed}: {} plans, left out {:?}, {:.1?}", s.choices.len(), s.left_out, t.elapsed());
    }
}
