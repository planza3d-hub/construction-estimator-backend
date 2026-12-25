use rust_decimal::{Decimal, RoundingStrategy};

/// Round money to paise (2 dp) using banker-safe half-up rounding.
pub fn round_money(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Format an amount in Indian digit grouping: ₹12,34,56,789.50
pub fn format_inr(v: Decimal) -> String {
    let v = round_money(v);
    let negative = v.is_sign_negative();
    let s = v.abs().to_string();
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), format!("{:0<2}", f)),
        None => (s.clone(), "00".to_string()),
    };
    let grouped = group_indian(&int_part);
    format!("{}₹{}.{}", if negative { "-" } else { "" }, grouped, &frac_part[..2])
}

fn group_indian(digits: &str) -> String {
    if digits.len() <= 3 {
        return digits.to_string();
    }
    let (head, last3) = digits.split_at(digits.len() - 3);
    let mut parts: Vec<String> = Vec::new();
    let mut h = head.to_string();
    while h.len() > 2 {
        let split = h.len() - 2;
        parts.push(h[split..].to_string());
        h.truncate(split);
    }
    if !h.is_empty() {
        parts.push(h);
    }
    parts.reverse();
    format!("{},{}", parts.join(","), last3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn indian_grouping() {
        assert_eq!(format_inr(Decimal::from_str("123456789.5").unwrap()), "₹12,34,56,789.50");
        assert_eq!(format_inr(Decimal::from_str("999").unwrap()), "₹999.00");
        assert_eq!(format_inr(Decimal::from_str("1000").unwrap()), "₹1,000.00");
        assert_eq!(format_inr(Decimal::from_str("-100000").unwrap()), "-₹1,00,000.00");
    }
}
