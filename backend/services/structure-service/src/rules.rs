//! What the engineer may set, and when a design can be approved.

use service_kit::{ApiError, ApiResult};
use structural::{Design, Settings};

/// Values outside these limits are typing mistakes or outside the codes.
pub fn check(s: &Settings) -> ApiResult<()> {
    let limits: [(&str, Option<f64>, f64, f64, &str); 19] = [
        ("Safe bearing capacity", s.sbc, 40.0, 3000.0, "kN/m²"),
        ("Soil type", s.soil.map(f64::from), 1.0, 3.0, ""),
        ("Depth of foundation", s.foundation_depth, 0.5, 6.0, "m"),
        ("Earthquake zone", s.zone.map(f64::from), 2.0, 5.0, ""),
        ("Importance factor", s.importance, 1.0, 1.5, ""),
        ("Wind speed", s.wind_speed, 33.0, 60.0, "m/s"),
        ("Terrain category", s.terrain.map(f64::from), 1.0, 4.0, ""),
        ("Concrete of footings", s.fck_footing, 20.0, 60.0, "MPa"),
        ("Concrete of columns", s.fck_column, 20.0, 60.0, "MPa"),
        ("Concrete of beams and slabs", s.fck_beam, 20.0, 60.0, "MPa"),
        ("Reinforcing steel", s.fy, 415.0, 550.0, "MPa"),
        ("Cover", s.cover, 20.0, 75.0, "mm"),
        ("Live load on the roof", s.roof_live, 0.75, 10.0, "kN/m²"),
        ("Floor finish", s.floor_finish, 0.0, 6.0, "kN/m²"),
        ("Roof finish", s.roof_finish, 0.0, 10.0, "kN/m²"),
        ("Sunken slab", s.sunken, 0.0, 600.0, "mm"),
        ("Water tank", s.tank_litres, 0.0, 100_000.0, "litres"),
        ("Longest beam", s.max_span, 3.0, 7.5, "m"),
        ("Slab thickness", s.slab, 100.0, 300.0, "mm"),
    ];
    for (name, v, lo, hi, unit) in limits {
        if v.is_some_and(|v| !(lo..=hi).contains(&v)) {
            return Err(ApiError::validation(format!("{name} must be between {lo} and {hi} {unit}").trim_end().to_string()));
        }
    }
    for (name, v) in [("Beam width", s.beam_width), ("Column width", s.column_width)] {
        if v.is_some_and(|v| !(200.0..=900.0).contains(&v)) {
            return Err(ApiError::validation(format!("{name} must be between 200 and 900 mm")));
        }
    }
    if s.live.values().any(|v| !(0.0..=50.0).contains(v)) {
        return Err(ApiError::validation("Live loads must be between 0 and 50 kN/m²"));
    }
    if s.columns.len() > 200 {
        return Err(ApiError::validation("At most 200 columns"));
    }
    for (i, c) in s.columns.iter().enumerate() {
        let size = |v: Option<f64>| v.is_none_or(|v| (0.2..=1.5).contains(&v));
        if !(c.x.abs() < 1000.0 && c.y.abs() < 1000.0) || !size(c.bx) || !size(c.by) {
            return Err(ApiError::validation(format!("Column {} needs a place on the plan and sides between 200 and 1500 mm", i + 1)));
        }
        if s.columns[..i].iter().any(|o| (o.x - c.x).hypot(o.y - c.y) < 0.4) {
            return Err(ApiError::validation(format!("Column {} stands on another one", i + 1)));
        }
    }
    if s.sizes.len() > 400 {
        return Err(ApiError::validation("At most 400 fixed sizes"));
    }
    for g in &s.sizes {
        let (lo, hi) = if g.along_x.is_some() { (200.0, 1200.0) } else { (100.0, 300.0) };
        if !(lo..=hi).contains(&g.depth) {
            return Err(ApiError::validation(if g.along_x.is_some() { "The depth of a beam must be between 200 and 1200 mm" } else { "The thickness of a slab must be between 100 and 300 mm" }));
        }
        if g.width.is_some_and(|w| !(200.0..=900.0).contains(&w)) {
            return Err(ApiError::validation("The width of a beam must be between 200 and 900 mm"));
        }
        if !(g.x.abs() < 1000.0 && g.y.abs() < 1000.0) {
            return Err(ApiError::validation("A fixed size needs a place on the plan"));
        }
    }
    if s.confirmed.len() > 40 || s.confirmed.iter().any(|k| k.len() > 40) {
        return Err(ApiError::validation("Too many confirmed values"));
    }
    Ok(())
}

/// Values that somebody still has to confirm for this site.
pub fn open_items(d: &Design, confirmed: &[String]) -> Vec<String> {
    d.basis.items.iter().filter(|i| i.confirm.is_some() && !confirmed.contains(&i.key)).map(|i| i.label.clone()).collect()
}

/// Why a design cannot be approved now.
pub fn hindrance(d: &Design, stale: &[String], confirmed: &[String]) -> Option<String> {
    if !d.ok {
        return Some("Some members do not pass. Solve that first.".into());
    }
    if let Some(s) = stale.first() {
        return Some(format!("{s}. Design it again before you approve it."));
    }
    let open = open_items(d, confirmed);
    if !open.is_empty() {
        return Some(format!("Confirm these for the site first: {}.", open.join(", ").to_lowercase()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use structural::layout::GivenColumn;

    #[test]
    fn refuses_typing_mistakes() {
        assert!(check(&Settings::default()).is_ok());
        assert!(check(&Settings { sbc: Some(15.0), ..Default::default() }).is_err());
        assert!(check(&Settings { zone: Some(7), ..Default::default() }).is_err());
        assert!(check(&Settings { sbc: Some(f64::NAN), ..Default::default() }).is_err());
        let c = |x: f64| GivenColumn { x, y: 0.0, bx: Some(0.3), by: None };
        assert!(check(&Settings { columns: vec![c(0.0), c(4.0)], ..Default::default() }).is_ok());
        assert!(check(&Settings { columns: vec![c(0.0), c(0.2)], ..Default::default() }).is_err());
    }
}
