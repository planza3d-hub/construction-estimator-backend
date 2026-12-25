//! Reporting service – Excel BOQ workbook for an estimate.
//!
//! Sheets: Summary · Material Summary · Labour · BOQ · Basis · Issues.
//! Money uses Indian digit grouping (12,34,56,789.00).

use estimation::EstimateResult;
use intake::ProjectIntake;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook, Worksheet, XlsxError};
use shared::{Confidence, Severity};

/// Excel number format with lakh / crore grouping.
const INR: &str = r##"[>=10000000]"₹"#\,##\,##\,##0.00;[>=100000]"₹"#\,##\,##0.00;"₹"#,##0.00"##;
const QTY: &str = "#,##0.000";
const BRAND: u32 = 0x1E3A8A;
const HEAD_BG: u32 = 0xE0E7FF;

pub struct ReportMeta<'a> {
    pub project_name: &'a str,
    pub client_name: Option<&'a str>,
    pub revision: i32,
    pub label: Option<&'a str>,
    pub generated_on: chrono::NaiveDate,
}

struct Fmts {
    title: Format,
    sub: Format,
    head: Format,
    text: Format,
    wrap: Format,
    qty: Format,
    money: Format,
    money_bold: Format,
    bold: Format,
    section: Format,
    pct: Format,
}

fn fmts() -> Fmts {
    let border = |f: Format| f.set_border(FormatBorder::Thin).set_border_color(Color::RGB(0xD4D4D8));
    Fmts {
        title: Format::new().set_bold().set_font_size(18).set_font_color(Color::RGB(BRAND)),
        sub: Format::new().set_font_color(Color::RGB(0x52525B)),
        head: border(Format::new().set_bold().set_background_color(Color::RGB(HEAD_BG)).set_font_color(Color::RGB(BRAND)).set_text_wrap().set_align(FormatAlign::VerticalCenter)),
        text: border(Format::new()),
        wrap: border(Format::new().set_text_wrap().set_align(FormatAlign::Top)),
        qty: border(Format::new().set_num_format(QTY)),
        money: border(Format::new().set_num_format(INR)),
        money_bold: border(Format::new().set_num_format(INR).set_bold()),
        bold: border(Format::new().set_bold()),
        section: Format::new().set_bold().set_font_size(12).set_background_color(Color::RGB(0xF4F4F5)),
        pct: border(Format::new().set_num_format("0.0\"%\"")),
    }
}

fn d(v: Decimal) -> f64 {
    v.to_f64().unwrap_or(0.0)
}

fn conf(c: Confidence) -> &'static str {
    match c {
        Confidence::Measured => "Measured",
        Confidence::Derived => "Derived",
        Confidence::Estimated => "Estimated",
        Confidence::Indicative => "Indicative",
    }
}

fn headers(ws: &mut Worksheet, row: u32, cols: &[(&str, f64)], f: &Format) -> Result<(), XlsxError> {
    for (i, (h, w)) in cols.iter().enumerate() {
        ws.write_string_with_format(row, i as u16, *h, f)?;
        ws.set_column_width(i as u16, *w)?;
    }
    ws.set_row_height(row, 30)?;
    Ok(())
}

/// Build the BOQ workbook and return the .xlsx bytes.
pub fn boq_workbook(meta: &ReportMeta, e: &EstimateResult, intake: &ProjectIntake) -> Result<Vec<u8>, XlsxError> {
    let f = fmts();
    let mut wb = Workbook::new();
    let s = &e.summary;

    // ── Summary ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("Summary")?.set_tab_color(Color::RGB(BRAND));
        ws.set_column_width(0, 34)?;
        ws.set_column_width(1, 26)?;
        ws.set_column_width(2, 14)?;
        ws.write_string_with_format(0, 0, "Construction Cost Estimate", &f.title)?;
        ws.write_string_with_format(
            1,
            0,
            format!(
                "{}{} · Revision {}{} · {}",
                meta.project_name,
                meta.client_name.map(|c| format!(" · {c}")).unwrap_or_default(),
                meta.revision,
                meta.label.map(|l| format!(" ({l})")).unwrap_or_default(),
                meta.generated_on.format("%d %b %Y")
            ),
            &f.sub,
        )?;
        ws.write_string_with_format(
            2,
            0,
            format!(
                "{}, {} · Seismic zone {} · {} exposure · {}",
                e.site.city,
                e.site.state_name,
                ["", "", "II", "III", "IV", "V"].get(e.site.seismic_zone as usize).unwrap_or(&"?"),
                intake.location.exposure.unwrap_or(e.basis.exposure).label().split(" –").next().unwrap_or(""),
                intake.property.subtype.label()
            ),
            &f.sub,
        )?;

        let mut r = 4;
        let rows: Vec<(&str, Option<f64>, Option<String>, bool)> = vec![
            ("Built-up area (all storeys)", None, Some(format!("{:.1} m²  ·  {:.0} sqft", s.built_up_area_m2, s.built_up_area_sqft)), false),
            ("Storeys", None, Some(s.storeys.to_string()), false),
            ("Material cost (excl. GST)", Some(d(s.material_cost)), None, false),
            ("Labour cost", Some(d(s.labour_cost)), None, false),
            ("Labour contractor overhead & profit", Some(d(s.labour_overhead)), None, false),
            ("GST (on materials)", Some(d(s.gst)), None, false),
            ("Transport & handling", Some(d(s.transport)), None, false),
            ("Contingency", Some(d(s.contingency)), None, false),
            ("GRAND TOTAL", Some(d(s.grand_total)), None, true),
            ("Cost per sqft (built-up)", Some(d(s.cost_per_sqft)), None, true),
            ("Cost per m² (built-up)", Some(d(s.cost_per_m2)), None, false),
        ];
        for (label, money, text, bold) in rows {
            if label.starts_with("Labour contractor") && s.labour_overhead.is_zero() {
                continue;
            }
            ws.write_string_with_format(r, 0, label, if bold { &f.bold } else { &f.text })?;
            match (money, text) {
                (Some(m), _) => ws.write_number_with_format(r, 1, m, if bold { &f.money_bold } else { &f.money })?,
                (_, Some(t)) => ws.write_string_with_format(r, 1, t, &f.text)?,
                _ => ws,
            };
            r += 1;
        }
        let scope = if s.include_labour {
            format!(
                "Scope: materials + labour ({:.0} man-days; man-day norms × trade day rates{}). Formwork, excavation, anti-termite, electrical points and installed services are works rates that include labour.",
                s.labour_man_days,
                if s.labour_overhead_pct > 0.0 { format!(", + {}% contractor overhead", s.labour_overhead_pct) } else { String::new() }
            )
        } else {
            "Scope: material cost only – labour excluded (except where a works rate includes it).".to_string()
        };
        ws.write_string_with_format(r, 0, scope, &f.sub)?;

        r += 2;
        ws.write_string_with_format(r, 0, "Cost by work head", &f.section)?;
        r += 1;
        headers(ws, r, &[("Work head", 34.0), ("Amount", 26.0), ("Share", 14.0), ("Material", 18.0), ("Labour", 18.0)], &f.head)?;
        for w in &e.by_work_head {
            r += 1;
            ws.write_string_with_format(r, 0, &w.title, &f.text)?;
            ws.write_number_with_format(r, 1, d(w.amount), &f.money)?;
            ws.write_number_with_format(r, 2, w.share_pct, &f.pct)?;
            ws.write_number_with_format(r, 3, d(w.amount - w.labour_cost), &f.money)?;
            ws.write_number_with_format(r, 4, d(w.labour_cost), &f.money)?;
        }
        r += 2;
        ws.write_string_with_format(r, 0, "Cost by floor", &f.section)?;
        r += 1;
        headers(ws, r, &[("Floor", 34.0), ("Amount", 26.0), ("BUA m²", 14.0), ("Material", 18.0), ("Labour", 18.0)], &f.head)?;
        for fl in &e.by_floor {
            r += 1;
            let name = if fl.levels > 1 { format!("{} ×{}", fl.name, fl.levels) } else { fl.name.clone() };
            ws.write_string_with_format(r, 0, name, &f.text)?;
            ws.write_number_with_format(r, 1, d(fl.amount), &f.money)?;
            ws.write_number_with_format(r, 2, fl.built_up_area_m2, &f.qty)?;
            ws.write_number_with_format(r, 3, d(fl.amount - fl.labour_cost), &f.money)?;
            ws.write_number_with_format(r, 4, d(fl.labour_cost), &f.money)?;
        }
    }

    // ── Material Summary ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("Material Summary")?.set_landscape();
        let cols = [
            ("#", 5.0),
            ("Material", 34.0),
            ("Category", 14.0),
            ("Quantity (incl. wastage)", 16.0),
            ("Unit", 8.0),
            ("Count", 12.0),
            ("Purchase qty", 14.0),
            ("Purchase unit", 10.0),
            ("Rate", 14.0),
            ("Amount", 18.0),
            ("GST %", 8.0),
            ("GST", 15.0),
            ("Total", 18.0),
            ("Confidence", 12.0),
            ("Rate source", 42.0),
        ];
        headers(ws, 0, &cols, &f.head)?;
        ws.set_freeze_panes(1, 2)?;
        for (i, m) in e.materials.iter().enumerate() {
            let r = i as u32 + 1;
            ws.write_number_with_format(r, 0, (i + 1) as f64, &f.text)?;
            ws.write_string_with_format(r, 1, &m.name, &f.text)?;
            ws.write_string_with_format(r, 2, m.category.replace('_', " "), &f.text)?;
            ws.write_number_with_format(r, 3, m.quantity, &f.qty)?;
            ws.write_string_with_format(r, 4, m.unit.label(), &f.text)?;
            match m.alt_quantity {
                Some(q) => ws.write_number_with_format(r, 5, q, &f.qty)?,
                None => ws.write_string_with_format(r, 5, m.local_quantity.map(|q| format!("{q:.2} {}", m.local_unit.map(|u| u.label()).unwrap_or(""))).unwrap_or_default(), &f.text)?,
            };
            ws.write_number_with_format(r, 6, m.purchase_quantity, &f.qty)?;
            ws.write_string_with_format(r, 7, m.purchase_unit.label(), &f.text)?;
            match m.rate {
                Some(rt) => ws.write_number_with_format(r, 8, d(rt), &f.money)?,
                None => ws.write_string_with_format(r, 8, "NO RATE", &f.bold)?,
            };
            ws.write_number_with_format(r, 9, d(m.amount), &f.money)?;
            ws.write_number_with_format(r, 10, d(m.gst_pct), &f.text)?;
            ws.write_number_with_format(r, 11, d(m.gst), &f.money)?;
            ws.write_number_with_format(r, 12, d(m.total), &f.money_bold)?;
            ws.write_string_with_format(r, 13, conf(m.confidence), &f.text)?;
            ws.write_string_with_format(r, 14, m.rate_source.clone().unwrap_or_default(), &f.text)?;
        }
        let r = e.materials.len() as u32 + 1;
        ws.write_string_with_format(r, 1, "TOTAL", &f.bold)?;
        ws.write_number_with_format(r, 9, d(s.material_cost), &f.money_bold)?;
        ws.write_number_with_format(r, 11, d(s.gst), &f.money_bold)?;
        ws.write_number_with_format(r, 12, d(s.material_cost + s.gst), &f.money_bold)?;
        ws.autofilter(0, 0, r - 1, 14)?;
    }

    // ── Labour ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("Labour")?;
        let cols = [("#", 5.0), ("Trade", 34.0), ("Man-days", 14.0), ("Rate / day", 14.0), ("Amount", 18.0), ("Man-days by work head", 60.0), ("Rate source", 42.0)];
        headers(ws, 0, &cols, &f.head)?;
        ws.set_freeze_panes(1, 2)?;
        let mut r = 1;
        if !s.include_labour {
            ws.write_string_with_format(r, 1, "Labour excluded from this estimate (cost settings).", &f.sub)?;
        }
        for (i, l) in e.labour.iter().enumerate() {
            ws.write_number_with_format(r, 0, (i + 1) as f64, &f.text)?;
            ws.write_string_with_format(r, 1, &l.name, &f.text)?;
            ws.write_number_with_format(r, 2, l.days, &f.qty)?;
            match l.rate {
                Some(rt) => ws.write_number_with_format(r, 3, d(rt), &f.money)?,
                None => ws.write_string_with_format(r, 3, "NO RATE", &f.bold)?,
            };
            ws.write_number_with_format(r, 4, d(l.amount), &f.money)?;
            let heads: Vec<String> = l
                .breakdown
                .iter()
                .map(|b| {
                    let title = e.boq.iter().find(|s| serde_json::to_value(s.work_head).ok().and_then(|v| v.as_str().map(|x| x == b.key)).unwrap_or(false)).map(|s| s.title.as_str()).unwrap_or(&b.key);
                    format!("{title}: {:.1}", b.quantity)
                })
                .collect();
            ws.write_string_with_format(r, 5, heads.join("; "), &f.wrap)?;
            ws.write_string_with_format(r, 6, l.rate_source.clone().unwrap_or_default(), &f.text)?;
            r += 1;
        }
        if !e.labour.is_empty() {
            ws.write_string_with_format(r, 1, "TOTAL", &f.bold)?;
            ws.write_number_with_format(r, 2, s.labour_man_days, &f.qty)?;
            ws.write_number_with_format(r, 4, d(s.labour_cost), &f.money_bold)?;
            if !s.labour_overhead.is_zero() {
                r += 1;
                ws.write_string_with_format(r, 1, format!("Contractor overhead & profit {}%", s.labour_overhead_pct), &f.text)?;
                ws.write_number_with_format(r, 4, d(s.labour_overhead), &f.money)?;
            }
            r += 2;
            ws.write_string_with_format(r, 1, "Man-days = labour norms (norms book › labour, CPWD Analysis of Rates style) × BOQ quantities. Escalation, if any, is applied to amounts.", &f.sub)?;
        }
    }

    // ── BOQ ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("BOQ")?.set_landscape();
        let cols = [
            ("Item", 8.0),
            ("Description", 60.0),
            ("Floor", 20.0),
            ("Qty", 12.0),
            ("Unit", 7.0),
            ("Rate (mat. + lab.)", 14.0),
            ("Material", 16.0),
            ("Labour", 16.0),
            ("Amount", 18.0),
            ("Confidence", 12.0),
            ("How it was calculated", 70.0),
        ];
        headers(ws, 0, &cols, &f.head)?;
        ws.set_freeze_panes(1, 2)?;
        let mut r = 1;
        for (si, sec) in e.boq.iter().enumerate() {
            ws.merge_range(r, 0, r, 5, &format!("{}. {}", si + 1, sec.title), &f.section)?;
            ws.write_number_with_format(r, 6, d(sec.amount - sec.labour_cost), &f.money_bold)?;
            ws.write_number_with_format(r, 7, d(sec.labour_cost), &f.money_bold)?;
            ws.write_number_with_format(r, 8, d(sec.amount), &f.money_bold)?;
            r += 1;
            for (ii, it) in sec.items.iter().enumerate() {
                ws.write_string_with_format(r, 0, format!("{}.{}", si + 1, ii + 1), &f.text)?;
                let mats: Vec<String> = it
                    .materials
                    .iter()
                    .map(|m| format!("{}{}: {:.2} {}", m.name, m.tag.as_ref().map(|t| format!(" {t}")).unwrap_or_default(), m.quantity, m.unit.label()))
                    .collect();
                let lab: Vec<String> = it.labour.iter().map(|l| format!("{}: {:.2} d", l.name, l.days)).collect();
                let lab = match (&it.labour_note, lab.is_empty()) {
                    (_, false) => format!("\nLabour – {}", lab.join("; ")),
                    (Some(n), true) => format!("\n{n}"),
                    (None, true) => String::new(),
                };
                ws.write_string_with_format(r, 1, format!("{}\n{}{}", it.description, mats.join("; "), lab), &f.wrap)?;
                ws.write_string_with_format(r, 2, &it.floor, &f.wrap)?;
                ws.write_number_with_format(r, 3, it.quantity, &f.qty)?;
                ws.write_string_with_format(r, 4, it.unit.label(), &f.text)?;
                ws.write_number_with_format(r, 5, d(it.unit_rate), &f.money)?;
                ws.write_number_with_format(r, 6, d(it.amount - it.labour_cost), &f.money)?;
                ws.write_number_with_format(r, 7, d(it.labour_cost), &f.money)?;
                ws.write_number_with_format(r, 8, d(it.amount), &f.money)?;
                ws.write_string_with_format(r, 9, conf(it.confidence), &f.text)?;
                let inputs: Vec<String> = it.derivation.inputs.iter().map(|i| format!("{} = {} {}", i.name, i.value, i.unit)).collect();
                let refs = if it.derivation.references.is_empty() { String::new() } else { format!(" [{}]", it.derivation.references.join(", ")) };
                ws.write_string_with_format(r, 10, format!("{}\n{}{}", it.derivation.formula, inputs.join("; "), refs), &f.wrap)?;
                r += 1;
            }
        }
        ws.write_string_with_format(r, 1, "TOTAL (excl. GST)", &f.bold)?;
        let boq_mat: Decimal = e.boq.iter().map(|x| x.amount - x.labour_cost).sum();
        let boq_lab: Decimal = e.boq.iter().map(|x| x.labour_cost).sum();
        ws.write_number_with_format(r, 6, d(boq_mat), &f.money_bold)?;
        ws.write_number_with_format(r, 7, d(boq_lab), &f.money_bold)?;
        ws.write_number_with_format(r, 8, d(boq_mat + boq_lab), &f.money_bold)?;
    }

    // ── Basis ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("Basis")?;
        headers(ws, 0, &[("Parameter", 46.0), ("Value", 60.0)], &f.head)?;
        let mut rows: Vec<(String, String)> = vec![
            ("State / city".into(), format!("{} / {}", e.site.state_name, e.site.city)),
            ("Seismic zone (IS 1893)".into(), e.site.seismic_zone.to_string()),
            ("Basic wind speed (IS 875-3)".into(), format!("{} m/s", e.site.wind_speed)),
            ("Exposure (IS 456)".into(), e.basis.exposure.label().into()),
            ("Nominal cover".into(), format!("{} mm", e.basis.nominal_cover_mm)),
            ("Structural system".into(), e.basis.system.label().into()),
            ("Safe bearing capacity used".into(), format!("{} kN/m²", e.basis.sbc_kn_m2)),
            ("Norms version".into(), e.norms_version.clone()),
            ("Rates".into(), e.rates_version.clone()),
        ];
        if let Ok(serde_json::Value::Object(map)) = serde_json::to_value(intake) {
            for (section, v) in map {
                flatten(&section, &v, &mut rows);
            }
        }
        for (i, (k, v)) in rows.iter().enumerate() {
            ws.write_string_with_format(i as u32 + 1, 0, k, &f.text)?;
            ws.write_string_with_format(i as u32 + 1, 1, v, &f.wrap)?;
        }
    }

    // ── Issues ──
    {
        let ws = wb.add_worksheet();
        ws.set_name("Issues")?;
        headers(ws, 0, &[("Severity", 10.0), ("Message", 110.0), ("Field", 30.0)], &f.head)?;
        for (i, is) in e.issues.iter().enumerate() {
            let sev = match is.severity {
                Severity::Error => "Error",
                Severity::Warning => "Warning",
                Severity::Info => "Info",
            };
            ws.write_string_with_format(i as u32 + 1, 0, sev, &f.text)?;
            ws.write_string_with_format(i as u32 + 1, 1, &is.message, &f.wrap)?;
            ws.write_string_with_format(i as u32 + 1, 2, is.field.clone().unwrap_or_default(), &f.text)?;
        }
    }

    wb.save_to_buffer()
}

fn flatten(prefix: &str, v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                flatten(&format!("{prefix}.{k}"), v, out);
            }
        }
        serde_json::Value::Null => {}
        serde_json::Value::String(s) => out.push((prefix.to_string(), s.clone())),
        other => out.push((prefix.to_string(), other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbook_is_generated() {
        use geometry::*;
        let w = |id: &str, a: (f64, f64), b: (f64, f64)| Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: 0.23, kind: WallKind::External, height: None };
        let mut p = FloorPlan {
            id: "p".into(),
            name: "Ground".into(),
            levels: 1,
            walls: vec![w("1", (0., 0.), (6., 0.)), w("2", (6., 0.), (6., 5.)), w("3", (6., 5.), (0., 5.)), w("4", (0., 5.), (0., 0.))],
            ..Default::default()
        };
        p.rooms = detect_rooms(&p, &[(Point::new(3., 2.), "LIVING".into())]);
        let mut i = ProjectIntake::default();
        i.location.state_code = "TN".into();
        i.location.city = "Chennai".into();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let e = estimation::estimate(&i, &[p], &norms::NormsBook::default(), &pricing::RateBook::new(pricing::sample_rates()), today).unwrap();
        let meta = ReportMeta { project_name: "Test", client_name: Some("Client"), revision: 1, label: None, generated_on: today };
        let bytes = boq_workbook(&meta, &e, &i).unwrap();
        assert!(bytes.len() > 5_000);
        assert_eq!(&bytes[..2], b"PK");
    }
}
