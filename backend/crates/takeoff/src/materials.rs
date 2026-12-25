//! Material conversion helpers: concrete, mortar, steel.

use intake::{ConcreteGrade, ConcreteSupply, SandType};
use shared::Unit;
use shared::units::CEMENT_BAG_M3;

use crate::{Ctx, MaterialQty};

/// serde spelling of a grade, e.g. `m25`, `m7_5`.
pub fn grade_code(g: ConcreteGrade) -> String {
    serde_json::to_value(g).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

impl Ctx<'_> {
    pub fn mq(&self, code: &str, qty: f64, unit: Unit) -> MaterialQty {
        MaterialQty {
            code: code.to_string(),
            quantity: qty,
            unit,
            wastage_pct: self.wastage(code),
            tag: None,
            alt_quantity: None,
            alt_unit: None,
        }
    }

    pub fn cement_code(&self) -> String {
        let v = serde_json::to_value(self.i.materials.cement_type).unwrap();
        format!("cement_{}", v.as_str().unwrap_or("opc53"))
    }

    pub fn sand_code(&self) -> &'static str {
        match self.i.materials.sand_type {
            SandType::MSand => "sand_msand",
            SandType::RiverSand => "sand_river",
        }
    }

    fn steel_code(&self) -> String {
        let v = serde_json::to_value(self.i.materials.steel_grade).unwrap();
        format!("steel_{}", v.as_str().unwrap_or("fe500").replace('_', ""))
    }

    /// Materials for `vol` m³ of concrete of `grade`.
    /// RMC is used for structural grades (≥ M20) when the project chose RMC.
    pub fn concrete(&self, grade: ConcreteGrade, vol: f64) -> Vec<MaterialQty> {
        if vol <= 0.0 {
            return vec![];
        }
        if self.i.materials.concrete_supply == ConcreteSupply::ReadyMix && grade >= ConcreteGrade::M20 {
            return vec![self.mq(&format!("rmc_{}", grade_code(grade)), vol, Unit::M3)];
        }
        let Some(mix) = self.n.concrete.mixes.get(&grade) else { return vec![] };
        let mut out = vec![
            self.mq(&self.cement_code(), vol * mix.cement_kg / 50.0, Unit::Bag),
            self.mq(self.sand_code(), vol * mix.sand_m3, Unit::M3),
            self.mq("agg_20mm", vol * mix.agg20_m3, Unit::M3),
            self.mq("agg_10mm", vol * mix.agg10_m3, Unit::M3),
        ];
        if mix.admixture_kg > 0.0 {
            out.push(self.mq("admixture", vol * mix.admixture_kg, Unit::Kg));
        }
        out
    }

    /// Cement + sand for `wet` m³ of cement mortar 1:`ratio`.
    pub fn mortar(&self, wet: f64, ratio: f64, dry_factor: f64) -> Vec<MaterialQty> {
        if wet <= 0.0 {
            return vec![];
        }
        let dry = wet * dry_factor;
        let cement_m3 = dry / (1.0 + ratio);
        vec![
            self.mq(&self.cement_code(), cement_m3 / CEMENT_BAG_M3, Unit::Bag),
            self.mq(self.sand_code(), dry * ratio / (1.0 + ratio), Unit::M3),
        ]
    }

    /// Reinforcement for `vol` m³ of concrete of `element`, split by diameter,
    /// plus binding wire. Returns (materials, total kg).
    pub fn steel(&self, element: &str, vol: f64, factor: f64) -> (Vec<MaterialQty>, f64) {
        let ratio = self.n.steel.kg_per_m3.get(element).copied().unwrap_or(0.0);
        let kg = vol * ratio * factor;
        if kg <= 0.0 {
            return (vec![], 0.0);
        }
        let code = self.steel_code();
        let mut out: Vec<MaterialQty> = match self.n.steel.diameter_split.get(element) {
            Some(split) => split
                .iter()
                .map(|(dia, f)| {
                    let mut m = self.mq(&code, kg * f, Unit::Kg);
                    m.tag = Some(format!("Ø{dia}"));
                    m
                })
                .collect(),
            None => vec![self.mq(&code, kg, Unit::Kg)],
        };
        out.push(self.mq("binding_wire", kg / 1000.0 * self.n.steel.binding_wire_kg_per_tonne, Unit::Kg));
        (out, kg)
    }
}
