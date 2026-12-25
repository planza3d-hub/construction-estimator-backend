//! Pricing service – material catalogue (HSN / GST), the rate master and
//! rate lookup (city → state → national, latest effective date), plus unit
//! conversion from measured quantities to purchase units.

pub mod repo;

use std::str::FromStr;
use std::sync::OnceLock;

use chrono::NaiveDate;
use intake::RateSource;
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use serde::{Deserialize, Serialize};
use shared::{Unit, round_money};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub code: String,
    pub name: String,
    pub category: String,
    /// Default purchase / rate unit.
    pub unit: Unit,
    pub hsn: String,
    /// GST % – indicative, to be confirmed by the client's tax team.
    pub gst_pct: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    #[serde(default)]
    pub id: Option<uuid::Uuid>,
    pub code: String,
    pub state_code: Option<String>,
    pub city: Option<String>,
    pub unit: Unit,
    pub rate: Decimal,
    pub effective_from: NaiveDate,
    pub source: RateSource,
    /// Seed placeholder – must be replaced with real rates.
    pub sample: bool,
}

pub fn parse_unit(s: &str) -> Option<Unit> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "nos" | "no" | "each" => Unit::Nos,
        "m" | "rm" | "rmt" => Unit::M,
        "m2" | "sqm" => Unit::M2,
        "m3" | "cum" => Unit::M3,
        "kg" => Unit::Kg,
        "tonne" | "mt" | "t" => Unit::Tonne,
        "bag" | "bags" => Unit::Bag,
        "l" | "litre" | "ltr" => Unit::Litre,
        "brass" => Unit::Brass,
        "cft" => Unit::Cft,
        "sqft" => Unit::Sqft,
        "thousand" | "1000" => Unit::Thousand,
        "set" => Unit::Set,
        "point" | "pt" => Unit::Point,
        "ls" => Unit::Ls,
        "day" | "days" | "manday" | "man-day" => Unit::Day,
        _ => return None,
    })
}

fn rows(csv: &str) -> impl Iterator<Item = Vec<&str>> {
    csv.lines().skip(1).filter(|l| !l.trim().is_empty()).map(|l| l.split(',').map(str::trim).collect())
}

static CATALOG: OnceLock<Vec<CatalogItem>> = OnceLock::new();

pub fn catalog() -> &'static [CatalogItem] {
    CATALOG.get_or_init(|| {
        rows(include_str!("../data/catalog.csv"))
            .map(|c| CatalogItem {
                code: c[0].into(),
                name: c[1].into(),
                category: c[2].into(),
                unit: parse_unit(c[3]).unwrap_or_else(|| panic!("bad unit in catalog: {}", c[3])),
                hsn: c[4].into(),
                gst_pct: Decimal::from_str(c[5]).unwrap(),
            })
            .collect()
    })
}

pub fn catalog_item(code: &str) -> Option<&'static CatalogItem> {
    catalog().iter().find(|c| c.code == code)
}

/// Sample rates shipped with the product (flagged `sample`).
///
/// CSV columns: `code,unit,rate[,state_code[,city]]` – rows without a state
/// are national defaults. Labour trades (category `labour`, per man-day) carry
/// national, Karnataka and Bengaluru rows; the Bengaluru day rates are set at
/// or above the Karnataka statutory minimum wage for Greater Bengaluru
/// (≈ ₹1,128 skilled / ₹939 unskilled per day, 2026). Check the KA state rows
/// against the minimum-wage notification for the project's zone.
pub fn sample_rates() -> Vec<Rate> {
    let from = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let opt = |c: &Vec<&str>, i: usize| c.get(i).filter(|s| !s.is_empty()).map(|s| s.to_string());
    rows(include_str!("../data/sample_rates.csv"))
        .map(|c| Rate {
            id: None,
            code: c[0].into(),
            state_code: opt(&c, 3).map(|s| s.to_uppercase()),
            city: opt(&c, 4),
            unit: parse_unit(c[1]).unwrap(),
            rate: Decimal::from_str(c[2]).unwrap(),
            effective_from: from,
            source: RateSource::CompanyRates,
            sample: true,
        })
        .collect()
}

/// How a rate was matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchLevel {
    City,
    State,
    National,
}

/// An in-memory set of rates for one estimate.
#[derive(Debug, Clone, Default)]
pub struct RateBook {
    pub rates: Vec<Rate>,
}

impl RateBook {
    pub fn new(rates: Vec<Rate>) -> Self {
        Self { rates }
    }

    /// Best rate for `code` at a location and date. Preference order:
    /// requested source before others; city before state before national;
    /// latest effective date not after `on`.
    pub fn lookup(&self, code: &str, state: &str, city: &str, on: NaiveDate, source: RateSource) -> Option<(&Rate, MatchLevel)> {
        let level = |r: &Rate| -> Option<MatchLevel> {
            match (&r.state_code, &r.city) {
                (Some(s), Some(c)) if s.eq_ignore_ascii_case(state) && c.eq_ignore_ascii_case(city) => Some(MatchLevel::City),
                (Some(s), None) if s.eq_ignore_ascii_case(state) => Some(MatchLevel::State),
                (None, None) => Some(MatchLevel::National),
                _ => None,
            }
        };
        self.rates
            .iter()
            .filter(|r| r.code == code && r.effective_from <= on)
            .filter_map(|r| level(r).map(|l| (r, l)))
            .max_by_key(|(r, l)| {
                let lvl = match l {
                    MatchLevel::City => 2,
                    MatchLevel::State => 1,
                    MatchLevel::National => 0,
                };
                (r.source == source, !r.sample, lvl, r.effective_from)
            })
    }
}

/// Quantity converted to the rate's unit, and the amount.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Priced {
    pub purchase_quantity: f64,
    pub purchase_unit: Unit,
    pub amount: Decimal,
}

/// Price `qty` (in `unit`) at `rate`, escalated by `escalation` (fraction).
pub fn price(qty: f64, unit: Unit, rate: &Rate, escalation: f64) -> Option<Priced> {
    let pq = shared::units::convert(qty, unit, rate.unit)?;
    let q = Decimal::from_f64(pq)?;
    let esc = Decimal::from_f64(1.0 + escalation)?;
    Some(Priced { purchase_quantity: pq, purchase_unit: rate.unit, amount: round_money(q * rate.rate * esc) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sample_rate_has_catalog_entry() {
        for r in sample_rates() {
            let c = catalog_item(&r.code).unwrap_or_else(|| panic!("{} missing from catalog", r.code));
            assert_eq!(c.unit, r.unit, "{}", r.code);
        }
    }

    #[test]
    fn labour_trades_have_national_and_bengaluru_rates() {
        let rates = sample_rates();
        let labour: Vec<_> = catalog().iter().filter(|c| c.category == "labour").collect();
        assert!(labour.len() >= 10);
        let book = RateBook::new(rates);
        let on = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        for c in labour {
            assert_eq!(c.unit, Unit::Day, "{}", c.code);
            assert_eq!(c.gst_pct, Decimal::ZERO, "{}", c.code);
            let (_, l) = book.lookup(&c.code, "MH", "Pune", on, RateSource::CompanyRates).unwrap();
            assert_eq!(l, MatchLevel::National);
            let (r, l) = book.lookup(&c.code, "KA", "Bengaluru", on, RateSource::CompanyRates).unwrap();
            assert_eq!(l, MatchLevel::City);
            // At or above the Greater Bengaluru statutory minimum (unskilled ₹939).
            assert!(r.rate >= Decimal::from(939), "{} {}", c.code, r.rate);
        }
    }

    #[test]
    fn city_beats_state_beats_national() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let mk = |s: Option<&str>, c: Option<&str>, rate: i64, sample| Rate {
            id: None,
            code: "cement_opc53".into(),
            state_code: s.map(Into::into),
            city: c.map(Into::into),
            unit: Unit::Bag,
            rate: Decimal::from(rate),
            effective_from: d,
            source: RateSource::CompanyRates,
            sample,
        };
        let book = RateBook::new(vec![mk(None, None, 400, true), mk(Some("MH"), None, 410, false), mk(Some("MH"), Some("Pune"), 395, false)]);
        let on = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let (r, l) = book.lookup("cement_opc53", "MH", "pune", on, RateSource::CompanyRates).unwrap();
        assert_eq!((r.rate, l), (Decimal::from(395), MatchLevel::City));
        let (r, l) = book.lookup("cement_opc53", "MH", "Nagpur", on, RateSource::CompanyRates).unwrap();
        assert_eq!((r.rate, l), (Decimal::from(410), MatchLevel::State));
        let (_, l) = book.lookup("cement_opc53", "KA", "Mysuru", on, RateSource::CompanyRates).unwrap();
        assert_eq!(l, MatchLevel::National);
    }

    #[test]
    fn unit_conversion_in_pricing() {
        let r = sample_rates().into_iter().find(|r| r.code == "tile_vitrified_600").unwrap();
        // 10 m² at ₹55/sqft = 107.639 sqft × 55
        let p = price(10.0, Unit::M2, &r, 0.0).unwrap();
        assert_eq!(p.purchase_unit, Unit::Sqft);
        assert_eq!(p.amount, Decimal::from_str("5920.15").unwrap());
        let r = sample_rates().into_iter().find(|r| r.code == "brick_red_clay").unwrap();
        let p = price(5000.0, Unit::Nos, &r, 0.0).unwrap();
        assert_eq!(p.amount, Decimal::from(45000));
    }
}
