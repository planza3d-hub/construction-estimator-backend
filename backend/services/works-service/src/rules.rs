//! The sums and checks of this service, without database or network.

use chrono::{Duration, NaiveDate, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use service_kit::{ApiError, ApiResult};

/// Indian date: a photo taken at 11 pm belongs to that day.
pub fn today() -> NaiveDate {
    (Utc::now() + Duration::minutes(330)).date_naive()
}

/// To the paisa, half up.
pub fn paise(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

pub fn part(of: Decimal, percent: Decimal) -> Decimal {
    paise(of * percent / Decimal::ONE_HUNDRED)
}

pub fn text(v: &str, what: &str, max: usize) -> ApiResult<String> {
    let t = v.trim();
    if t.chars().count() > max { Err(ApiError::validation(format!("{what} is too long (at most {max} letters)."))) } else { Ok(t.to_string()) }
}

pub fn needed(v: &str, what: &str, max: usize) -> ApiResult<String> {
    let t = text(v, what, max)?;
    if t.is_empty() { Err(ApiError::validation(format!("Fill in: {what}."))) } else { Ok(t) }
}

pub fn percent(v: Decimal, what: &str) -> ApiResult<Decimal> {
    if v >= Decimal::ZERO && v <= Decimal::ONE_HUNDRED { Ok(v.round_dp(2)) } else { Err(ApiError::validation(format!("{what} must be from 0 to 100 percent."))) }
}

/// Large enough for any building, small enough for the database.
fn sane(v: Decimal) -> bool {
    v.abs() < Decimal::from(1_000_000_000_000i64)
}

pub fn money(v: Decimal, what: &str) -> ApiResult<Decimal> {
    if sane(v) { Ok(paise(v)) } else { Err(ApiError::validation(format!("{what} is too large."))) }
}

/// One line of extra work. A quantity below zero is work left out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub what: String,
    pub unit: String,
    pub qty: Decimal,
    pub rate: Decimal,
    #[serde(default)]
    pub amount: Decimal,
}

pub struct Priced {
    pub lines: Vec<Line>,
    pub amount: Decimal,
    pub total: Decimal,
}

/// Amount of every line and the total with GST, always worked out here and
/// never taken from the browser.
pub fn price(lines: Vec<Line>, gst_pct: Decimal) -> ApiResult<Priced> {
    if lines.len() > 200 {
        return Err(ApiError::validation("At most 200 lines."));
    }
    let gst_pct = percent(gst_pct, "GST")?;
    let mut amount = Decimal::ZERO;
    let mut out = Vec::with_capacity(lines.len());
    for l in lines {
        let what = needed(&l.what, "what is done", 300)?;
        let unit = needed(&l.unit, "the unit", 20)?;
        if l.qty.is_zero() || !sane(l.qty) || l.rate < Decimal::ZERO || !sane(l.rate) || !sane(l.qty * l.rate) {
            return Err(ApiError::validation(format!("Check the quantity and rate of “{what}”.")));
        }
        let (qty, rate) = (l.qty.round_dp(3), paise(l.rate));
        let sum = paise(qty * rate);
        amount += sum;
        out.push(Line { what, unit, qty, rate, amount: sum });
    }
    Ok(Priced { lines: out, amount, total: amount + part(amount, gst_pct) })
}

#[derive(Debug, PartialEq)]
pub struct Bill {
    pub gross: Decimal,
    pub retention: Decimal,
    pub tds: Decimal,
    pub gst: Decimal,
    pub net: Decimal,
}

/// What a contractor gets: work + GST, less retention, TDS (on the work
/// without GST) and other deductions.
pub fn bill(gross: Decimal, retention_pct: Decimal, tds_pct: Decimal, gst_pct: Decimal, other: Decimal) -> ApiResult<Bill> {
    let gross = paise(gross);
    let (retention, tds, gst) = (part(gross, retention_pct), part(gross, tds_pct), part(gross, gst_pct));
    let net = gross + gst - retention - tds - paise(other);
    if gross <= Decimal::ZERO {
        return Err(ApiError::validation("There is no new measured work to bill."));
    }
    if other < Decimal::ZERO || net < Decimal::ZERO {
        return Err(ApiError::validation("The deduction is larger than the bill."));
    }
    Ok(Bill { gross, retention, tds, gst, net })
}

/// Number × length × breadth × height, leaving out what was not filled in.
pub fn measured(qty: Option<Decimal>, sizes: [Option<Decimal>; 4]) -> ApiResult<Decimal> {
    let q = if sizes.iter().any(Option::is_some) {
        if sizes.iter().flatten().any(|v| *v <= Decimal::ZERO || *v > Decimal::from(100_000)) {
            return Err(ApiError::validation("Sizes must be more than zero."));
        }
        sizes.iter().flatten().try_fold(Decimal::ONE, |a, b| a.checked_mul(*b)).ok_or_else(|| ApiError::validation("The sizes are too large."))?
    } else {
        qty.ok_or_else(|| ApiError::validation("Enter a quantity or the sizes."))?
    };
    let q = q.round_dp_with_strategy(3, RoundingStrategy::MidpointAwayFromZero);
    if q.is_zero() || !sane(q) { Err(ApiError::validation("The quantity cannot be zero.")) } else { Ok(q) }
}

/// Share money among open payments, the oldest first.
pub fn share(mut amount: Decimal, open: &[Decimal]) -> Option<Vec<Decimal>> {
    let parts = open
        .iter()
        .map(|o| {
            let p = amount.min(*o).max(Decimal::ZERO);
            amount -= p;
            p
        })
        .collect();
    amount.is_zero().then_some(parts)
}

/// Split a price by percentages; the last part takes the rounding.
pub fn split(total: Decimal, percents: &[Decimal]) -> ApiResult<Vec<Decimal>> {
    if percents.is_empty() || percents.iter().any(|p| *p <= Decimal::ZERO) || percents.iter().sum::<Decimal>() != Decimal::ONE_HUNDRED {
        return Err(ApiError::validation("The parts must add up to 100 percent."));
    }
    let mut out: Vec<Decimal> = percents.iter().map(|p| part(total, *p)).collect();
    let rest = total - out.iter().sum::<Decimal>();
    if let Some(last) = out.last_mut() {
        *last += rest;
    }
    Ok(out)
}

/// The last four digits of a phone number, if it has at least that many.
pub fn code(phone: &str) -> Option<String> {
    let d: Vec<char> = phone.chars().filter(char::is_ascii_digit).collect();
    (d.len() >= 10).then(|| d[d.len() - 4..].iter().collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub text: String,
    /// ok, fix or na; nothing while it has not been looked at.
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub note: String,
}

pub fn points(list: Vec<Point>) -> ApiResult<Vec<Point>> {
    if list.is_empty() || list.len() > 100 {
        return Err(ApiError::validation("A checklist needs 1 to 100 points."));
    }
    list.into_iter()
        .map(|p| {
            if p.result.as_deref().is_some_and(|r| !["ok", "fix", "na"].contains(&r)) {
                return Err(ApiError::validation("Unknown result."));
            }
            Ok(Point { text: needed(&p.text, "the point to check", 300)?, result: p.result, note: text(&p.note, "The note", 500)? })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }
    fn line(qty: &str, rate: &str) -> Line {
        Line { what: "Wall".into(), unit: "m2".into(), qty: d(qty), rate: d(rate), amount: d("999999") }
    }

    #[test]
    fn extra_work_is_priced_here() {
        let p = price(vec![line("12.5", "840"), line("-3", "100.55")], d("18")).unwrap();
        assert_eq!((p.lines[0].amount, p.lines[1].amount), (d("10500"), d("-301.65")));
        assert_eq!((p.amount, p.total), (d("10198.35"), d("12034.05")));
        assert!(price(vec![line("0", "5")], d("0")).is_err());
        assert!(price(vec![line("1", "-5")], d("0")).is_err());
        assert!(price(vec![line("99999999999", "99999999999")], d("0")).is_err());
        assert!(price(vec![line("1", "5")], d("101")).is_err());
    }

    #[test]
    fn a_contractors_bill() {
        let b = bill(d("100000"), d("5"), d("1"), d("18"), d("2000")).unwrap();
        assert_eq!(b, Bill { gross: d("100000"), retention: d("5000"), tds: d("1000"), gst: d("18000"), net: d("110000") });
        assert!(bill(d("0"), d("5"), d("1"), d("0"), d("0")).is_err());
        assert!(bill(d("100"), d("5"), d("1"), d("0"), d("200")).is_err());
        assert!(bill(d("100"), d("5"), d("1"), d("0"), d("-1")).is_err());
    }

    #[test]
    fn measuring() {
        assert_eq!(measured(None, [Some(d("2")), Some(d("3.5")), None, Some(d("3"))]).unwrap(), d("21"));
        assert_eq!(measured(Some(d("-4.25")), [None; 4]).unwrap(), d("-4.25"));
        assert!(measured(None, [None; 4]).is_err());
        assert!(measured(Some(d("1")), [Some(d("0")), None, None, None]).is_err());
    }

    #[test]
    fn money_is_shared_and_split_to_the_paisa() {
        assert_eq!(share(d("150"), &[d("100"), d("80")]), Some(vec![d("100"), d("50")]));
        assert_eq!(share(d("181"), &[d("100"), d("80")]), None);
        let s = split(d("100"), &[d("33.33"), d("33.33"), d("33.34")]).unwrap();
        assert_eq!(s.iter().sum::<Decimal>(), d("100"));
        assert!(split(d("100"), &[d("50"), d("49")]).is_err());
    }

    #[test]
    fn the_code_is_the_end_of_the_phone_number() {
        assert_eq!(code("+91 98450 12345").as_deref(), Some("2345"));
        assert_eq!(code("12345"), None);
    }
}
