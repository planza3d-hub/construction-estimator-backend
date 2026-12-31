//! Designs a saved project: `cargo run --example try -- file.json [settings.json]`
fn main() {
    let read = |i: usize| std::env::args().nth(i).map(|f| serde_json::from_slice::<serde_json::Value>(&std::fs::read(f).unwrap()).unwrap());
    let v = read(1).unwrap();
    let plans: Vec<geometry::FloorPlan> = serde_json::from_value(v["plans"].clone()).unwrap();
    let intake = serde_json::from_value(v["intake"].clone()).unwrap();
    let settings = read(2).map(|s| serde_json::from_value(s).unwrap()).unwrap_or_default();
    let t = std::time::Instant::now();
    let d = structural::run(&intake, &plans, &settings, &norms::NormsBook::default());
    eprintln!("{:?}", t.elapsed());
    match d {
        Ok(d) => println!("{}", serde_json::to_string(&d).unwrap()),
        Err(e) => eprintln!("cannot: {e}"),
    }
}
