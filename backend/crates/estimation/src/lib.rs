//! Estimation service – orchestrates rules → takeoff → pricing and assembles
//! the estimate: consolidated material summary ("count of each material"),
//! work-wise BOQ, floor-wise and work-head cost splits, totals and issues.
//!
//! Cost build-up: material (priced from the rate master) + labour (man-day
//! norms from the norms book × trade day rates from the rate master) + GST on
//! materials + transport (% of material) + labour contractor overhead (% of
//! labour) + contingency on all of the above.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use geometry::FloorPlan;
use intake::ProjectIntake;
use location::SandUnit;
use norms::NormsBook;
use pricing::{MatchLevel, RateBook};
use rules::Resolved;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use serde::{Deserialize, Serialize};
use shared::{Confidence, Derivation, Issue, Severity, Unit, round_money, round3};
use takeoff::WorkHead;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub built_up_area_m2: f64,
    pub built_up_area_sqft: f64,
    pub carpet_area_m2: f64,
    pub storeys: u32,
    pub material_cost: Decimal,
    /// Labour cost (man-days × day rates), excl. contractor overhead.
    #[serde(default)]
    pub labour_cost: Decimal,
    /// Labour contractor overhead & profit (`labour_overhead_pct` of labour).
    #[serde(default)]
    pub labour_overhead: Decimal,
    /// GST on materials. Labour is priced as contractor all-in day rates
    /// (GST 0 in the catalogue), so no GST is added on labour.
    pub gst: Decimal,
    pub transport: Decimal,
    /// Contingency on material + GST + transport + labour + labour overhead.
    pub contingency: Decimal,
    pub grand_total: Decimal,
    pub cost_per_sqft: Decimal,
    pub cost_per_m2: Decimal,
    pub currency: String,
    pub escalation_pct: f64,
    pub transport_pct: f64,
    pub contingency_pct: f64,
    /// Whether labour was priced (old estimates: false → material only).
    #[serde(default)]
    pub include_labour: bool,
    #[serde(default)]
    pub labour_overhead_pct: f64,
    /// Total man-days of all trades.
    #[serde(default)]
    pub labour_man_days: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Share {
    pub key: String,
    pub quantity: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialLine {
    pub code: String,
    pub name: String,
    pub category: String,
    /// Measured unit and quantity including wastage.
    pub unit: Unit,
    pub quantity: f64,
    pub net_quantity: f64,
    pub wastage_pct: f64,
    /// Secondary count (blocks, tiles) when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_quantity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_unit: Option<Unit>,
    /// Quantity in the rate's unit (bags, MT, sqft, per 1000 …).
    pub purchase_quantity: f64,
    pub purchase_unit: Unit,
    /// Local trading unit (e.g. brass for sand in Maharashtra).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_quantity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_unit: Option<Unit>,
    pub rate: Option<Decimal>,
    pub rate_unit: Option<Unit>,
    pub rate_source: Option<String>,
    pub rate_is_sample: bool,
    pub amount: Decimal,
    pub gst_pct: Decimal,
    pub gst: Decimal,
    pub total: Decimal,
    pub confidence: Confidence,
    /// Quantity by work head (measured unit, incl. wastage).
    pub breakdown: Vec<Share>,
    /// Quantity by sub-type, e.g. bar diameter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_tag: Vec<Share>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoqMaterial {
    pub code: String,
    pub name: String,
    pub quantity: f64,
    pub unit: Unit,
    pub wastage_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_quantity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_unit: Option<Unit>,
    pub amount: Decimal,
}

/// Labour of one trade on a BOQ line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoqLabour {
    pub code: String,
    pub name: String,
    pub days: f64,
    /// Day rate (escalation not applied).
    pub rate: Option<Decimal>,
    pub amount: Decimal,
}

/// A trade across the whole estimate (man-days for site planning + cost).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabourLine {
    pub code: String,
    pub name: String,
    pub days: f64,
    pub rate: Option<Decimal>,
    pub rate_unit: Option<Unit>,
    pub rate_source: Option<String>,
    pub rate_is_sample: bool,
    pub amount: Decimal,
    /// Man-days by work head.
    pub breakdown: Vec<Share>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoqLine {
    pub id: String,
    pub description: String,
    pub plan_id: Option<String>,
    pub floor: String,
    pub quantity: f64,
    pub unit: Unit,
    pub confidence: Confidence,
    pub derivation: Derivation,
    pub materials: Vec<BoqMaterial>,
    /// Labour by trade.
    #[serde(default)]
    pub labour: Vec<BoqLabour>,
    /// Material cost of this line (pre-GST).
    #[serde(default)]
    pub material_cost: Decimal,
    /// Labour cost of this line (excl. contractor overhead).
    #[serde(default)]
    pub labour_cost: Decimal,
    /// Material + labour (pre-GST). Material only in estimates made before labour was added.
    pub amount: Decimal,
    /// Amount ÷ quantity (material + labour).
    pub unit_rate: Decimal,
    /// Material cost ÷ quantity.
    #[serde(default)]
    pub material_unit_rate: Decimal,
    /// Set when the line's rate already includes labour (works rate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labour_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoqSection {
    pub work_head: WorkHead,
    pub title: String,
    #[serde(default)]
    pub material_cost: Decimal,
    #[serde(default)]
    pub labour_cost: Decimal,
    /// Material + labour.
    pub amount: Decimal,
    pub items: Vec<BoqLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorCost {
    pub plan_id: Option<String>,
    pub name: String,
    pub levels: u32,
    pub built_up_area_m2: f64,
    #[serde(default)]
    pub material_cost: Decimal,
    #[serde(default)]
    pub labour_cost: Decimal,
    /// Material + labour.
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkHeadCost {
    pub work_head: WorkHead,
    pub title: String,
    #[serde(default)]
    pub material_cost: Decimal,
    #[serde(default)]
    pub labour_cost: Decimal,
    /// Material + labour.
    pub amount: Decimal,
    pub share_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingRate {
    pub code: String,
    pub name: String,
}

/// The full estimate result (stored as JSON with each revision).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstimateResult {
    pub site: location::SiteContext,
    pub basis: Resolved,
    pub summary: Summary,
    pub materials: Vec<MaterialLine>,
    /// Labour by trade (empty when labour is excluded).
    #[serde(default)]
    pub labour: Vec<LabourLine>,
    pub boq: Vec<BoqSection>,
    pub by_floor: Vec<FloorCost>,
    pub by_work_head: Vec<WorkHeadCost>,
    pub issues: Vec<Issue>,
    pub missing_rates: Vec<MissingRate>,
    pub norms_version: String,
    pub rates_version: String,
    pub rate_date: NaiveDate,
}

fn dec(v: f64) -> Decimal {
    Decimal::from_f64(v).unwrap_or_default()
}

/// "Company rates · Bengaluru · 2026-12-01 · SAMPLE"
fn rate_label(rate: &pricing::Rate, lvl: MatchLevel) -> String {
    let where_ = match lvl {
        MatchLevel::City => rate.city.clone().unwrap_or_default(),
        MatchLevel::State => rate.state_code.clone().unwrap_or_default(),
        MatchLevel::National => "National".into(),
    };
    format!("{} · {} · {}{}", rate.source.label(), where_, rate.effective_from, if rate.sample { " · SAMPLE" } else { "" })
}

/// Validation errors that block estimation.
pub fn blocking(issues: &[Issue]) -> Vec<Issue> {
    issues.iter().filter(|i| i.severity == Severity::Error).cloned().collect()
}

/// Produce an estimate. Returns `Err(issues)` when there are blocking errors.
pub fn estimate(
    intake: &ProjectIntake,
    plans: &[FloorPlan],
    norms: &NormsBook,
    rates: &RateBook,
    today: NaiveDate,
) -> Result<EstimateResult, Vec<Issue>> {
    let mut plans = plans.to_vec();
    let found_rooms = geometry::complete_rooms(&mut plans);
    let plans = plans.as_slice();
    let mut issues = intake::validate(intake, plans);
    issues.extend(found_rooms);
    for p in plans {
        issues.extend(geometry::validate_plan(p));
    }
    if !blocking(&issues).is_empty() {
        return Err(issues);
    }
    let (resolved, rule_issues) = rules::resolve(intake, plans, norms);
    issues.extend(rule_issues);
    let Some(r) = resolved else { return Err(issues) };

    let t = takeoff::compute(intake, norms, &r, plans);
    issues.extend(t.issues.clone());

    let on = intake.cost.rate_date.unwrap_or(today);
    let escalation = intake.cost.escalation_pct_per_year / 100.0 * intake.cost.months_to_construction_midpoint as f64 / 12.0;

    // ── consolidate materials ──
    struct Agg {
        unit: Unit,
        net: f64,
        gross: f64,
        alt: Option<(f64, Unit)>,
        conf: Confidence,
        by_head: BTreeMap<WorkHead, f64>,
        by_tag: BTreeMap<String, f64>,
    }
    let mut agg: BTreeMap<String, Agg> = BTreeMap::new();
    for it in &t.items {
        for m in &it.materials {
            let a = agg.entry(m.code.clone()).or_insert(Agg {
                unit: m.unit,
                net: 0.0,
                gross: 0.0,
                alt: None,
                conf: Confidence::Measured,
                by_head: BTreeMap::new(),
                by_tag: BTreeMap::new(),
            });
            let g = m.gross();
            a.net += m.quantity;
            a.gross += g;
            if let (Some(q), Some(u)) = (m.alt_quantity, m.alt_unit) {
                let cur = a.alt.map(|x| x.0).unwrap_or(0.0);
                let factor = if m.code.starts_with("tile") || m.code == "granite" || m.code == "marble" { 1.0 } else { 1.0 + m.wastage_pct / 100.0 };
                a.alt = Some((cur + q * factor, u));
            }
            a.conf = a.conf.max(it.confidence);
            *a.by_head.entry(it.work_head).or_default() += g;
            if let Some(tag) = &m.tag {
                *a.by_tag.entry(tag.clone()).or_default() += g;
            }
        }
    }

    let include_gst = intake.cost.include_gst;
    let mut materials = Vec::new();
    let mut missing = Vec::new();
    let mut unit_cost: BTreeMap<String, Decimal> = BTreeMap::new(); // per measured unit, gross basis
    let mut sample_count = 0;
    for (code, a) in &agg {
        if a.gross <= 0.0 {
            continue;
        }
        let cat = pricing::catalog_item(code);
        let name = cat.map(|c| c.name.clone()).unwrap_or_else(|| code.clone());
        let category = cat.map(|c| c.category.clone()).unwrap_or_else(|| "other".into());
        let gst_pct = cat.map(|c| c.gst_pct).unwrap_or_default();
        let found = rates.lookup(code, &r.site.state_code, &r.site.city, on, intake.cost.rate_source);
        let (rate, rate_unit, src, sample, priced) = match found {
            Some((rate, lvl)) => {
                let priced = pricing::price(a.gross, a.unit, rate, escalation);
                if priced.is_none() {
                    issues.push(Issue::warn("pricing.unit_mismatch", format!("Rate for {name} is per {} but quantity is in {} – not priced.", rate.unit.label(), a.unit.label())));
                }
                let src = rate_label(rate, lvl);
                if rate.sample {
                    sample_count += 1;
                }
                (Some(rate.rate), Some(rate.unit), Some(src), rate.sample, priced)
            }
            None => {
                missing.push(MissingRate { code: code.clone(), name: name.clone() });
                (None, None, None, false, None)
            }
        };
        let (pq, pu, amount) = match &priced {
            Some(p) => (p.purchase_quantity, p.purchase_unit, p.amount),
            None => (a.gross, a.unit, Decimal::ZERO),
        };
        unit_cost.insert(code.clone(), if a.gross > 0.0 { amount / dec(a.gross) } else { Decimal::ZERO });
        let gst = if include_gst { round_money(amount * gst_pct / Decimal::from(100)) } else { Decimal::ZERO };
        let (local_quantity, local_unit) = if code.starts_with("sand_") || code.starts_with("agg_") {
            match r.sand_unit {
                SandUnit::Brass => (shared::units::convert(a.gross, a.unit, Unit::Brass).map(round3), Some(Unit::Brass)),
                SandUnit::Cft => (shared::units::convert(a.gross, a.unit, Unit::Cft).map(round3), Some(Unit::Cft)),
                _ => (None, None),
            }
        } else {
            (None, None)
        };
        materials.push(MaterialLine {
            code: code.clone(),
            name,
            category,
            unit: a.unit,
            quantity: round3(a.gross),
            net_quantity: round3(a.net),
            wastage_pct: if a.net > 0.0 { round3((a.gross / a.net - 1.0) * 100.0) } else { 0.0 },
            alt_quantity: a.alt.map(|x| shared::ceil_count(x.0)),
            alt_unit: a.alt.map(|x| x.1),
            purchase_quantity: if matches!(pu, Unit::Bag | Unit::Nos | Unit::Set | Unit::Point) { shared::ceil_count(pq) } else { round3(pq) },
            purchase_unit: pu,
            local_quantity,
            local_unit: local_quantity.and(local_unit),
            rate,
            rate_unit,
            rate_source: src,
            rate_is_sample: sample,
            amount,
            gst_pct,
            gst,
            total: amount + gst,
            confidence: a.conf,
            breakdown: a.by_head.iter().map(|(k, q)| Share { key: serde_json::to_value(k).unwrap().as_str().unwrap().into(), quantity: round3(*q) }).collect(),
            by_tag: a.by_tag.iter().map(|(k, q)| Share { key: k.clone(), quantity: round3(*q) }).collect(),
        });
    }
    // Order: category then amount desc.
    let cat_order = |c: &str| -> usize {
        ["cement", "sand_aggregate", "concrete", "steel", "masonry", "works", "flooring", "paint", "waterproofing", "doors_windows", "finishes", "roofing", "electrical", "plumbing", "services", "interiors", "external_works"]
            .iter()
            .position(|x| *x == c)
            .unwrap_or(99)
    };
    materials.sort_by(|a, b| cat_order(&a.category).cmp(&cat_order(&b.category)).then(b.amount.cmp(&a.amount)));

    if !missing.is_empty() {
        issues.push(Issue::warn(
            "pricing.missing_rates",
            format!("{} material(s) have no rate for {} – they are quantified but not priced.", missing.len(), r.site.city),
        ));
    }
    if sample_count > 0 {
        issues.push(Issue::warn(
            "pricing.sample_rates",
            format!("{sample_count} material(s) are priced with SAMPLE rates. Replace them with company rates for {} before issuing this estimate.", r.site.city),
        ));
    }

    // ── BOQ sections with allocated material amounts + labour ──
    // Labour: man-day norms (norms book) × trade day rates (rate master).
    // Items priced with works (supply-and-lay) rates carry no labour – see
    // `norms::labour` – so labour is never double counted.
    let include_labour = intake.cost.include_labour;
    let mut trade_rates: BTreeMap<String, Option<(pricing::Rate, String)>> = BTreeMap::new();
    struct TradeAgg {
        days: f64,
        amount: Decimal,
        by_head: BTreeMap<WorkHead, f64>,
    }
    let mut trades: BTreeMap<String, TradeAgg> = BTreeMap::new();
    let mut unmapped: Vec<String> = Vec::new();
    let mut sections: BTreeMap<WorkHead, BoqSection> = BTreeMap::new();
    // plan → (material, labour)
    let mut floor_amount: BTreeMap<Option<String>, (Decimal, Decimal)> = BTreeMap::new();
    for it in &t.items {
        let mut material_cost = Decimal::ZERO;
        let mats: Vec<BoqMaterial> = it
            .materials
            .iter()
            .map(|m| {
                let amt = round_money(dec(m.gross()) * unit_cost.get(&m.code).copied().unwrap_or_default());
                material_cost += amt;
                BoqMaterial {
                    code: m.code.clone(),
                    name: pricing::catalog_item(&m.code).map(|c| c.name.clone()).unwrap_or_else(|| m.code.clone()),
                    quantity: round3(m.gross()),
                    unit: m.unit,
                    wastage_pct: m.wastage_pct,
                    tag: m.tag.clone(),
                    alt_quantity: m.alt_quantity,
                    alt_unit: m.alt_unit,
                    amount: amt,
                }
            })
            .collect();

        let mut labour = Vec::new();
        let mut labour_cost = Decimal::ZERO;
        let mut labour_note = None;
        if include_labour {
            // Labour is driven by net (installed) quantities, not gross purchase quantities.
            let net: Vec<(&str, f64, Unit)> = it.materials.iter().map(|m| (m.code.as_str(), m.quantity, m.unit)).collect();
            let lm = norms.labour.evaluate(&it.id, it.quantity, it.unit, &net);
            if !lm.mapped {
                unmapped.push(it.description.clone());
            }
            labour_note = lm.included_in_rate.map(|l| format!("Labour included in the rate ({l})"));
            for (code, days) in lm.days {
                let found = trade_rates.entry(code.clone()).or_insert_with(|| {
                    rates.lookup(&code, &r.site.state_code, &r.site.city, on, intake.cost.rate_source).map(|(rt, lvl)| (rt.clone(), rate_label(rt, lvl)))
                });
                let (rate, amount) = match found {
                    Some((rt, _)) => match pricing::price(days, Unit::Day, rt, escalation) {
                        Some(p) => (Some(rt.rate), p.amount),
                        None => {
                            issues.push(Issue::warn(
                                "pricing.labour_unit_mismatch",
                                format!("Rate for {code} is per {} – labour trades must be rated per day; not priced.", rt.unit.label()),
                            ));
                            (Some(rt.rate), Decimal::ZERO)
                        }
                    },
                    None => (None, Decimal::ZERO),
                };
                labour_cost += amount;
                let ta = trades.entry(code.clone()).or_insert(TradeAgg { days: 0.0, amount: Decimal::ZERO, by_head: BTreeMap::new() });
                ta.days += days;
                ta.amount += amount;
                *ta.by_head.entry(it.work_head).or_default() += days;
                labour.push(BoqLabour {
                    name: pricing::catalog_item(&code).map(|c| c.name.clone()).unwrap_or_else(|| code.clone()),
                    code,
                    days: round3(days),
                    rate,
                    amount,
                });
            }
        }

        let amount = material_cost + labour_cost;
        let fa = floor_amount.entry(it.plan_id.clone()).or_default();
        fa.0 += material_cost;
        fa.1 += labour_cost;
        let sec = sections.entry(it.work_head).or_insert_with(|| BoqSection {
            work_head: it.work_head,
            title: it.work_head.title().into(),
            material_cost: Decimal::ZERO,
            labour_cost: Decimal::ZERO,
            amount: Decimal::ZERO,
            items: vec![],
        });
        sec.material_cost += material_cost;
        sec.labour_cost += labour_cost;
        sec.amount += amount;
        let per = |v: Decimal| if it.quantity > 0.0 { round_money(v / dec(it.quantity)) } else { Decimal::ZERO };
        sec.items.push(BoqLine {
            id: it.id.clone(),
            description: it.description.clone(),
            plan_id: it.plan_id.clone(),
            floor: it.floor.clone(),
            quantity: it.quantity,
            unit: it.unit,
            confidence: it.confidence,
            derivation: it.derivation.clone(),
            materials: mats,
            labour,
            material_cost,
            labour_cost,
            amount,
            unit_rate: per(amount),
            material_unit_rate: per(material_cost),
            labour_note,
        });
    }
    let boq: Vec<BoqSection> = sections.into_values().collect();

    // ── labour by trade ──
    let mut labour_sample = 0;
    let mut labour_missing = 0;
    let mut labour: Vec<LabourLine> = trades
        .into_iter()
        .map(|(code, ta)| {
            let found = trade_rates.get(&code).cloned().flatten();
            let name = pricing::catalog_item(&code).map(|c| c.name.clone()).unwrap_or_else(|| code.clone());
            match &found {
                Some((rt, _)) if rt.sample => labour_sample += 1,
                Some(_) => {}
                None => {
                    labour_missing += 1;
                    missing.push(MissingRate { code: code.clone(), name: name.clone() });
                }
            }
            LabourLine {
                rate: found.as_ref().map(|(rt, _)| rt.rate),
                rate_unit: found.as_ref().map(|(rt, _)| rt.unit),
                rate_source: found.as_ref().map(|(_, s)| s.clone()),
                rate_is_sample: found.as_ref().is_some_and(|(rt, _)| rt.sample),
                code,
                name,
                days: round3(ta.days),
                amount: ta.amount,
                breakdown: ta.by_head.iter().map(|(k, q)| Share { key: serde_json::to_value(k).unwrap().as_str().unwrap().into(), quantity: round3(*q) }).collect(),
            }
        })
        .collect();
    labour.sort_by(|a, b| b.amount.cmp(&a.amount).then(b.days.total_cmp(&a.days)));
    if include_labour {
        issues.push(Issue::info(
            "labour.basis",
            "Labour = man-day norms (CPWD Analysis of Rates style, norms book › labour) × trade day rates. Formwork, excavation, backfill, \
             anti-termite, pile boring, PEB steel, electrical points, false ceiling and installed services are works rates that already include labour.",
        ));
    }
    if labour_missing > 0 {
        issues.push(Issue::warn(
            "pricing.missing_labour_rates",
            format!("{labour_missing} labour trade(s) have no day rate for {} – their man-days are counted but not priced.", r.site.city),
        ));
    }
    if labour_sample > 0 {
        issues.push(Issue::warn(
            "pricing.sample_labour_rates",
            format!("{labour_sample} labour trade(s) are priced with SAMPLE day rates. Replace them with company / contractor rates for {}.", r.site.city),
        ));
    }
    if !unmapped.is_empty() {
        issues.push(Issue::info(
            "labour.no_norm",
            format!("No labour norm for {} BOQ item(s) – labour not included for: {}.", unmapped.len(), unmapped.join("; ")),
        ));
    }

    let material_cost: Decimal = materials.iter().map(|m| m.amount).sum();
    let labour_cost: Decimal = labour.iter().map(|l| l.amount).sum();
    let labour_overhead_pct = if include_labour { intake.cost.labour_overhead_pct.max(0.0) } else { 0.0 };
    let labour_overhead = round_money(labour_cost * dec(labour_overhead_pct / 100.0));
    let gst: Decimal = materials.iter().map(|m| m.gst).sum();
    let transport = round_money(material_cost * dec(r.transport_pct / 100.0));
    let contingency = round_money((material_cost + gst + transport + labour_cost + labour_overhead) * dec(intake.cost.contingency_pct / 100.0));
    let grand_total = material_cost + gst + transport + labour_cost + labour_overhead + contingency;
    let bua = t.total_built_up_area;
    let bua_sqft = bua / shared::units::M2_PER_SQFT;
    let carpet: f64 = r.storeys.iter().map(|s| t.floors[s.plan_index].carpet_area_per_level).sum();

    let direct: Decimal = boq.iter().map(|s| s.amount).sum();
    let by_work_head = boq
        .iter()
        .map(|s| WorkHeadCost {
            work_head: s.work_head,
            title: s.title.clone(),
            material_cost: s.material_cost,
            labour_cost: s.labour_cost,
            amount: s.amount,
            share_pct: if direct > Decimal::ZERO { round3((s.amount / direct).to_f64().unwrap_or(0.0) * 100.0) } else { 0.0 },
        })
        .collect();
    let floor_cost = |plan_id: Option<String>, name: String, levels: u32, bua: f64, (m, l): (Decimal, Decimal)| FloorCost {
        plan_id,
        name,
        levels,
        built_up_area_m2: bua,
        material_cost: m,
        labour_cost: l,
        amount: m + l,
    };
    let mut by_floor: Vec<FloorCost> = t
        .floors
        .iter()
        .map(|f| {
            floor_cost(
                Some(f.plan_id.clone()),
                f.name.clone(),
                f.levels,
                round3(f.built_up_area_per_level * f.levels as f64),
                floor_amount.get(&Some(f.plan_id.clone())).copied().unwrap_or_default(),
            )
        })
        .collect();
    if let Some(a) = floor_amount.get(&None) {
        by_floor.insert(0, floor_cost(None, "Foundation, terrace & building services".into(), 0, 0.0, *a));
    }

    let summary = Summary {
        built_up_area_m2: round3(bua),
        built_up_area_sqft: round3(bua_sqft),
        carpet_area_m2: round3(carpet),
        storeys: r.total_storeys,
        material_cost,
        labour_cost,
        labour_overhead,
        gst,
        transport,
        contingency,
        grand_total,
        cost_per_sqft: if bua_sqft > 0.0 { round_money(grand_total / dec(bua_sqft)) } else { Decimal::ZERO },
        cost_per_m2: if bua > 0.0 { round_money(grand_total / dec(bua)) } else { Decimal::ZERO },
        currency: "INR".into(),
        escalation_pct: round3(escalation * 100.0),
        transport_pct: r.transport_pct,
        contingency_pct: intake.cost.contingency_pct,
        include_labour,
        labour_overhead_pct,
        labour_man_days: round3(labour.iter().map(|l| l.days).sum()),
    };

    issues.sort_by_key(|i| match i.severity {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Info => 2,
    });
    issues.dedup_by(|a, b| a.code == b.code && a.message == b.message);

    Ok(EstimateResult {
        site: r.site.clone(),
        basis: r,
        summary,
        materials,
        labour,
        boq,
        by_floor,
        by_work_head,
        issues,
        missing_rates: missing,
        norms_version: norms.version.clone(),
        rates_version: format!("{} · effective {}", intake.cost.rate_source.label(), on),
        rate_date: on,
    })
}

/// Material- and labour-trade-level comparison of two estimates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialDelta {
    pub code: String,
    pub name: String,
    pub unit: Unit,
    pub qty_a: f64,
    pub qty_b: f64,
    pub amount_a: Decimal,
    pub amount_b: Decimal,
}

pub fn compare(a: &EstimateResult, b: &EstimateResult) -> Vec<MaterialDelta> {
    let mut map: BTreeMap<String, MaterialDelta> = BTreeMap::new();
    for m in &a.materials {
        map.insert(m.code.clone(), MaterialDelta { code: m.code.clone(), name: m.name.clone(), unit: m.unit, qty_a: m.quantity, qty_b: 0.0, amount_a: m.total, amount_b: Decimal::ZERO });
    }
    for m in &b.materials {
        let e = map.entry(m.code.clone()).or_insert(MaterialDelta { code: m.code.clone(), name: m.name.clone(), unit: m.unit, qty_a: 0.0, qty_b: 0.0, amount_a: Decimal::ZERO, amount_b: Decimal::ZERO });
        e.qty_b = m.quantity;
        e.amount_b = m.total;
    }
    // Labour trades compare as man-days (unit `day`).
    for l in &a.labour {
        map.insert(l.code.clone(), MaterialDelta { code: l.code.clone(), name: l.name.clone(), unit: Unit::Day, qty_a: l.days, qty_b: 0.0, amount_a: l.amount, amount_b: Decimal::ZERO });
    }
    for l in &b.labour {
        let e = map.entry(l.code.clone()).or_insert(MaterialDelta { code: l.code.clone(), name: l.name.clone(), unit: Unit::Day, qty_a: 0.0, qty_b: 0.0, amount_a: Decimal::ZERO, amount_b: Decimal::ZERO });
        e.qty_b = l.days;
        e.amount_b = l.amount;
    }
    let mut v: Vec<_> = map.into_values().collect();
    v.sort_by(|x, y| (y.amount_b - y.amount_a).abs().cmp(&(x.amount_b - x.amount_a).abs()));
    v
}

#[cfg(test)]
mod tests;
