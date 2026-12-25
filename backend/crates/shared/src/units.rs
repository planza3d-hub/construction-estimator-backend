use serde::{Deserialize, Serialize};

/// Units of measure used in quantities and rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Numbers / pieces
    Nos,
    /// Running metre
    M,
    /// Square metre
    M2,
    /// Cubic metre
    M3,
    Kg,
    Tonne,
    /// 50 kg cement bag
    Bag,
    Litre,
    /// 100 cubic feet (common for sand / aggregate in Maharashtra & neighbours)
    Brass,
    Cft,
    Sqft,
    /// Per 1000 numbers (bricks are often priced per thousand)
    Thousand,
    /// Set (e.g. door hardware set, sanitary fixture set)
    Set,
    /// Electrical / plumbing point
    Point,
    /// Lump sum
    Ls,
    /// Man-day (labour trades are rated per day)
    Day,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::Nos => "Nos",
            Unit::M => "m",
            Unit::M2 => "m²",
            Unit::M3 => "m³",
            Unit::Kg => "kg",
            Unit::Tonne => "MT",
            Unit::Bag => "Bags",
            Unit::Litre => "L",
            Unit::Brass => "Brass",
            Unit::Cft => "cft",
            Unit::Sqft => "sqft",
            Unit::Thousand => "per 1000",
            Unit::Set => "Set",
            Unit::Point => "Point",
            Unit::Ls => "LS",
            Unit::Day => "day",
        }
    }
}

pub const M3_PER_CFT: f64 = 0.028_316_846_592;
pub const M3_PER_BRASS: f64 = 100.0 * M3_PER_CFT; // ≈ 2.8317 m³
pub const M2_PER_SQFT: f64 = 0.092_903_04;
pub const CEMENT_BAG_KG: f64 = 50.0;
/// Loose bulk density of cement used in volumetric mix calculations (kg/m³).
pub const CEMENT_DENSITY: f64 = 1440.0;
/// Volume of one 50 kg cement bag ≈ 0.0347 m³.
pub const CEMENT_BAG_M3: f64 = CEMENT_BAG_KG / CEMENT_DENSITY;

/// Convert `qty` from one unit to another. Returns `None` when the units are
/// not convertible (e.g. m² → kg).
pub fn convert(qty: f64, from: Unit, to: Unit) -> Option<f64> {
    use Unit::*;
    if from == to {
        return Some(qty);
    }
    let v = match (from, to) {
        (M3, Brass) => qty / M3_PER_BRASS,
        (Brass, M3) => qty * M3_PER_BRASS,
        (M3, Cft) => qty / M3_PER_CFT,
        (Cft, M3) => qty * M3_PER_CFT,
        (Brass, Cft) => qty * 100.0,
        (Cft, Brass) => qty / 100.0,
        (M2, Sqft) => qty / M2_PER_SQFT,
        (Sqft, M2) => qty * M2_PER_SQFT,
        (Kg, Tonne) => qty / 1000.0,
        (Tonne, Kg) => qty * 1000.0,
        (Bag, Kg) => qty * CEMENT_BAG_KG,
        (Kg, Bag) => qty / CEMENT_BAG_KG,
        (Bag, Tonne) => qty * CEMENT_BAG_KG / 1000.0,
        (Tonne, Bag) => qty * 1000.0 / CEMENT_BAG_KG,
        (Nos, Thousand) => qty / 1000.0,
        (Thousand, Nos) => qty * 1000.0,
        _ => return None,
    };
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brass_is_100_cft() {
        let m3 = convert(1.0, Unit::Brass, Unit::M3).unwrap();
        assert!((m3 - 2.8317).abs() < 1e-3);
    }

    #[test]
    fn bag_volume() {
        assert!((CEMENT_BAG_M3 - 0.0347).abs() < 1e-4);
    }

    #[test]
    fn incompatible_units() {
        assert!(convert(1.0, Unit::M2, Unit::Kg).is_none());
    }
}
