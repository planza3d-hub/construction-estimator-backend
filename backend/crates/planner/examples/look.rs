//! Draws the suggestions for one plot, to look at them while tuning:
//! `cargo run -p planner --example look -- '{"plot_width":9.1}' out.html`
use planner::{Brief, suggest};
use std::fmt::Write;

fn main() {
    let mut a = std::env::args().skip(1);
    let b: Brief = serde_json::from_str(&a.next().unwrap_or("{}".into())).expect("brief");
    let t = std::time::Instant::now();
    let s = suggest(&b, 1, None).expect("suggestions");
    println!("{} choices, {} tried, {:?}, advice {:?}", s.choices.len(), s.tried, t.elapsed(), s.advice.iter().map(|a| &a.text).collect::<Vec<_>>());
    let mut h = String::from("<body style='font:12px sans-serif;background:#fff;margin:8px'>");
    for c in &s.choices {
        println!("{} {:?} vastu {} built {} cover {} notes {:?}", c.id, c.labels, c.vastu_score, c.built_up, c.cover, c.notes);
        let _ = write!(h, "<div style='margin-bottom:10px'><b>{} {:?} vastu {} built {}</b><br>", c.id, c.labels, c.vastu_score, c.built_up);
        for p in &c.plans {
            let k = 26.0;
            let (w, d) = (b.plot_width, b.plot_depth);
            let y = |v: f64| (d - v) * k + 5.0;
            let x = |v: f64| v * k + 5.0;
            let _ = write!(h, "<svg width='{}' height='{}' style='margin-right:14px'><rect x='5' y='5' width='{}' height='{}' fill='#f3f6ee' stroke='#999'/>", w * k + 10.0, d * k + 10.0, w * k, d * k);
            for r in &p.rooms {
                let pts: String = r.polygon.iter().map(|q| format!("{},{} ", x(q.x), y(q.y))).collect();
                let n = r.polygon.len() as f64;
                let (cx, cy) = (r.polygon.iter().map(|q| q.x).sum::<f64>() / n, r.polygon.iter().map(|q| q.y).sum::<f64>() / n);
                let q = (r.polygon.iter().map(|q| q.x).fold(f64::MIN, f64::max) - r.polygon.iter().map(|q| q.x).fold(f64::MAX, f64::min), r.polygon.iter().map(|q| q.y).fold(f64::MIN, f64::max) - r.polygon.iter().map(|q| q.y).fold(f64::MAX, f64::min));
                let _ = write!(h, "<polygon points='{pts}' fill='#fff'/><text x='{}' y='{}' font-size='8' text-anchor='middle'>{}</text><text x='{}' y='{}' font-size='7' text-anchor='middle' fill='#777'>{:.1}x{:.1}</text>", x(cx), y(cy), r.name, x(cx), y(cy) + 9.0, q.0, q.1);
            }
            for l in &p.walls {
                let _ = write!(h, "<line x1='{}' y1='{}' x2='{}' y2='{}' stroke='{}' stroke-width='{}' stroke-linecap='square'/>", x(l.start.x), y(l.start.y), x(l.end.x), y(l.end.y), if l.height.is_some() { "#9ab" } else { "#333" }, l.thickness * k);
            }
            for o in &p.openings {
                let l = p.wall(&o.wall_id).unwrap();
                let (a, z) = (l.at(o.position - o.width / 2.0), l.at(o.position + o.width / 2.0));
                let c = match o.kind { geometry::OpeningKind::Window => "#39f", geometry::OpeningKind::Ventilator => "#0cc", geometry::OpeningKind::Door => "#e80", geometry::OpeningKind::SlidingDoor => "#e0e", _ => "#fff" };
                let _ = write!(h, "<line x1='{}' y1='{}' x2='{}' y2='{}' stroke='{c}' stroke-width='{}'/>", x(a.x), y(a.y), x(z.x), y(z.y), l.thickness * k + 1.0);
            }
            for o in &p.objects {
                let _ = write!(h, "<g transform='translate({},{}) rotate({})'><rect x='{}' y='{}' width='{}' height='{}' fill='none' stroke='#b55'/><line x1='0' y1='0' x2='0' y2='{}' stroke='#b55'/></g>", x(o.x), y(o.y), -o.rotation, -o.width * k / 2.0, -o.depth * k / 2.0, o.width * k, o.depth * k, o.depth * k / 2.0);
            }
            let _ = write!(h, "</svg>");
        }
        h.push_str("</div>");
    }
    if let Some(f) = a.next() {
        std::fs::write(f, h).unwrap();
    }
}
