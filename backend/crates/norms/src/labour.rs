//! Labour output constants: man-days of each trade per unit of BOQ work.
//!
//! Values follow the CPWD *Analysis of Rates* (DAR) / IS 7272 convention of
//! "labour per unit of finished work", adjusted for current site practice
//! (concrete mixer + needle vibrator, powered bar cutter/bender). They are
//! engineering defaults, marked `reviewed: false` until the client's QS team
//! approves them; the whole table is served by `GET /norms` for audit.
//!
//! How a BOQ line gets its labour:
//! 1. **Item rules** (`items`) are tried in order; the **first** rule whose
//!    `item_prefixes` matches the BOQ item id (and whose `requires_material`
//!    is present on the item, if set) supplies man-days per unit of the item
//!    quantity.
//! 2. **Material rules** (`materials`) are all applied: man-days per unit of
//!    the item's net quantity of the matching materials (e.g. bar bending per
//!    tonne of reinforcement, plumbing per fixture / per metre of pipe).
//!
//! Works rates: some catalogue codes are supply-and-lay rates that already
//! include labour (formwork, excavation, backfill, murrum filling,
//! anti-termite, pile boring, PEB steel supply & erection, electrical points,
//! fire-fighting, HVAC, lifts, gypsum false ceiling). Their BOQ items match a
//! rule with `included_in_rate: true` and an empty crew, so labour is never
//! double counted. Where a works-rate material sits inside an RCC item
//! (formwork in columns/slabs), the concrete/steel rules exclude shuttering
//! labour for the same reason – no carpenter days are added for formwork.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use shared::Unit;

pub const MASON: &str = "labour_mason";
pub const MAZDOOR: &str = "labour_mazdoor";
pub const CARPENTER: &str = "labour_carpenter";
pub const BAR_BENDER: &str = "labour_bar_bender";
pub const PAINTER: &str = "labour_painter";
pub const TILER: &str = "labour_tiler";
pub const PLUMBER: &str = "labour_plumber";
pub const ELECTRICIAN: &str = "labour_electrician";
pub const WELDER: &str = "labour_welder";
pub const WATERPROOFING: &str = "labour_waterproofing";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabourNorms {
    pub reviewed: bool,
    pub notes: String,
    /// Trade rate codes (catalogue category `labour`, rated per man-day).
    pub trades: Vec<String>,
    /// First matching rule wins (most specific first).
    pub items: Vec<ItemLabourRule>,
    /// Every matching rule adds.
    pub materials: Vec<MaterialLabourRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemLabourRule {
    pub key: String,
    pub label: String,
    /// BOQ item id prefixes this rule applies to.
    pub item_prefixes: Vec<String>,
    /// Apply only when the item consumes a material whose code starts with this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_material: Option<String>,
    /// Unit of the item quantity the crew is expressed per.
    pub unit: Unit,
    /// Trade code → man-days per `unit`.
    pub crew: BTreeMap<String, f64>,
    /// The item is priced with a works (supply-and-lay) rate that already
    /// includes labour: no labour is added.
    #[serde(default)]
    pub included_in_rate: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialLabourRule {
    pub key: String,
    pub label: String,
    /// Material code prefixes; the item's net quantity of these is the basis.
    pub material_prefixes: Vec<String>,
    pub unit: Unit,
    pub crew: BTreeMap<String, f64>,
    pub source: String,
}

/// Labour for one BOQ item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LabourMatch {
    /// Trade code → man-days.
    pub days: BTreeMap<String, f64>,
    /// Keys of the rules that applied.
    pub rules: Vec<String>,
    /// Set when the item's rate already includes labour.
    pub included_in_rate: Option<String>,
    /// False when no rule covers the item (labour unknown, not zero by design).
    pub mapped: bool,
}

fn crew(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn item(key: &str, label: &str, prefixes: &[&str], requires: Option<&str>, unit: Unit, c: &[(&str, f64)], source: &str) -> ItemLabourRule {
    ItemLabourRule {
        key: key.into(),
        label: label.into(),
        item_prefixes: strs(prefixes),
        requires_material: requires.map(Into::into),
        unit,
        crew: crew(c),
        included_in_rate: false,
        source: source.into(),
    }
}

fn works(key: &str, label: &str, prefixes: &[&str], unit: Unit, source: &str) -> ItemLabourRule {
    ItemLabourRule {
        key: key.into(),
        label: label.into(),
        item_prefixes: strs(prefixes),
        requires_material: None,
        unit,
        crew: BTreeMap::new(),
        included_in_rate: true,
        source: source.into(),
    }
}

fn mat(key: &str, label: &str, prefixes: &[&str], unit: Unit, c: &[(&str, f64)], source: &str) -> MaterialLabourRule {
    MaterialLabourRule { key: key.into(), label: label.into(), material_prefixes: strs(prefixes), unit, crew: crew(c), source: source.into() }
}

/// Every concrete BOQ item (foundation + superstructure).
const CONCRETE: &[&str] = &[
    "fnd-retaining-wall",
    "fnd-footings",
    "fnd-raft",
    "fnd-piles",
    "fnd-pile-caps",
    "fnd-plinth-beam",
    "fnd-column-stubs",
    "fnd-strip-rcc",
    "fnd-plinth-band",
    "fnd-pcc",
    "fnd-floor-bed",
    "rcc-walls-",
    "rcc-columns-",
    "rcc-beams-",
    "rcc-lintel-band-",
    "rcc-slab-",
    "rcc-stairs-",
    "rcc-lintels-",
    "rcc-sunshades-",
    "rcc-coping",
];

impl Default for LabourNorms {
    fn default() -> Self {
        use Unit::*;
        const DAR_CONC: &str = "CPWD DAR 2021 ch. 4–5 (concrete excl. formwork & reinforcement), mixer + vibrator; IS 7272";
        const DAR_MAS: &str = "CPWD DAR 2021 ch. 6 (brick / block masonry); IS 7272 (Part 1)";
        const DAR_PL: &str = "CPWD DAR 2021 ch. 13 (12 mm CM plaster: 0.65 mason + 0.8 beldar + 0.3 coolie per 10 m²)";
        const DAR_PAINT: &str = "CPWD DAR 2021 ch. 13 (putty, primer, finishing coats) – indicative";
        const DAR_FLOOR: &str = "CPWD DAR 2021 ch. 11 (tile / stone flooring & dado) – indicative";
        const WORKS: &str = "priced with a works (supply-and-lay) rate that already includes labour";
        let items = vec![
            // ── works rates: labour already in the rate ──
            works("earthwork", "Excavation, backfill, plinth filling", &["earth-"], M3, WORKS),
            works("anti_termite", "Anti-termite treatment", &["misc-anti-termite"], M2, WORKS),
            works("peb_steel", "PEB structural steel (supply & erection)", &["rcc-peb-steel"], Kg, WORKS),
            works("electrical_points", "Electrical point wiring (point rates include wiring labour; DB fixing is added per DB)", &["elec-points-"], Point, WORKS),
            works("false_ceiling", "Gypsum false ceiling (vendor supply & install)", &["misc-false-ceiling-"], M2, WORKS),
            works("fire_fighting", "Fire-fighting system (indicative, installed)", &["misc-fire"], M2, WORKS),
            works("hvac", "HVAC (installed, per TR)", &["misc-hvac"], Nos, WORKS),
            works("library_items", "Furniture, interiors and site items (supplied and installed)", &["lib-", "design-"], Nos, WORKS),
            works("lifts", "Lifts (supplier installs)", &["misc-lifts"], Nos, WORKS),
            // ── concrete (formwork labour is inside the formwork works rate) ──
            ItemLabourRule {
                requires_material: Some("rmc_".into()),
                ..item("concrete_rmc", "Concrete with RMC – receive, place, vibrate, finish, cure", CONCRETE, None, M3, &[(MASON, 0.10), (MAZDOOR, 1.2)], "CPWD DAR 2021 5.x (placing only; batching by RMC plant)")
            },
            item("concrete_pcc", "PCC, site-mixed (mixer)", &["fnd-pcc", "fnd-floor-bed"], None, M3, &[(MASON, 0.17), (MAZDOOR, 2.0)], DAR_CONC),
            item(
                "concrete_rcc_small",
                "RCC small sections (lintels, bands, chajjas, coping, stairs), site-mixed",
                &["rcc-lintel-band-", "rcc-lintels-", "rcc-sunshades-", "rcc-coping", "rcc-stairs-", "fnd-plinth-band"],
                None,
                M3,
                &[(MASON, 0.35), (MAZDOOR, 3.2)],
                DAR_CONC,
            ),
            item("concrete_rcc", "RCC (footings, columns, beams, slabs, walls), site-mixed", CONCRETE, None, M3, &[(MASON, 0.25), (MAZDOOR, 2.8)], DAR_CONC),
            // ── masonry ──
            item("masonry_foundation", "Foundation & plinth masonry", &["fnd-masonry"], None, M3, &[(MASON, 0.8), (MAZDOOR, 1.4)], DAR_MAS),
            item("masonry_aac", "AAC block masonry, thin-bed adhesive", &["mas-"], Some("aac_block"), M3, &[(MASON, 0.5), (MAZDOOR, 0.8)], "IS 2185 (Part 3) practice; ~2 m³ per mason-day"),
            item("masonry_block", "Concrete block masonry", &["mas-"], Some("concrete_block"), M3, &[(MASON, 0.7), (MAZDOOR, 1.1)], DAR_MAS),
            item("masonry_brick", "Brick / stone masonry in superstructure (incl. scaffolding)", &["mas-"], None, M3, &[(MASON, 0.9), (MAZDOOR, 1.5)], DAR_MAS),
            // ── plaster ──
            item("plaster_gypsum", "Gypsum plaster on walls", &["pl-int-"], Some("gypsum_plaster"), M2, &[(MASON, 0.05), (MAZDOOR, 0.05)], "manufacturer productivity (~20 m² per applicator-day)"),
            item("plaster_skim", "Skim coat / punning on RCC", &["pl-skim-"], None, M2, &[(MASON, 0.03), (MAZDOOR, 0.03)], DAR_PL),
            item("plaster_internal", "Internal cement plaster 12–15 mm", &["pl-int-"], None, M2, &[(MASON, 0.065), (MAZDOOR, 0.11)], DAR_PL),
            item("plaster_ceiling", "Ceiling plaster (overhead work)", &["pl-ceiling-"], None, M2, &[(MASON, 0.08), (MAZDOOR, 0.12)], DAR_PL),
            item("plaster_external", "External plaster, two coats incl. scaffolding", &["pl-ext-", "pl-parapet"], None, M2, &[(MASON, 0.10), (MAZDOOR, 0.15)], DAR_PL),
            // ── painting ──
            item("paint_interior", "Interior: putty, primer, two finishing coats", &["paint-int-"], None, M2, &[(PAINTER, 0.09), (MAZDOOR, 0.02)], DAR_PAINT),
            item("paint_exterior", "Exterior: primer + two coats incl. scaffolding", &["paint-ext-", "paint-parapet"], None, M2, &[(PAINTER, 0.06), (MAZDOOR, 0.03)], DAR_PAINT),
            // ── flooring ──
            item("floor_dado", "Wall tile dado (toilets, kitchen)", &["floor-dado-"], None, M2, &[(TILER, 0.22), (MAZDOOR, 0.18)], DAR_FLOOR),
            item("floor_stone", "Granite / marble / Kota stone incl. polishing", &["floor-granite-", "floor-marble-", "floor-kota_stone-"], None, M2, &[(TILER, 0.30), (MAZDOOR, 0.35)], DAR_FLOOR),
            item("floor_large_slab", "Large-format slab tiles (handling + levelling)", &["floor-large_slab_tile-"], None, M2, &[(TILER, 0.25), (MAZDOOR, 0.25)], DAR_FLOOR),
            item("floor_wood", "Engineered wood flooring", &["floor-wooden-"], None, M2, &[(CARPENTER, 0.12), (MAZDOOR, 0.05)], "installer productivity (~8 m² per carpenter-day)"),
            item("floor_ips", "IPS / cement concrete flooring 50 mm", &["floor-cement_concrete-"], None, M2, &[(MASON, 0.10), (MAZDOOR, 0.20)], DAR_FLOOR),
            item("floor_paver", "Paver blocks / cobble stones on a levelled bed", &["floor-paver_block-", "floor-cobble_stone-"], None, M2, &[(MASON, 0.10), (MAZDOOR, 0.20)], DAR_FLOOR),
            item("floor_tile", "Ceramic / vitrified tile flooring incl. skirting", &["floor-"], None, M2, &[(TILER, 0.20), (MAZDOOR, 0.20)], DAR_FLOOR),
            // ── waterproofing (catalogue rates are treated as material / system supply) ──
            item("waterproofing", "Waterproofing – surface prep + application", &["wp-"], None, M2, &[(WATERPROOFING, 0.05), (MAZDOOR, 0.05)], "applicator productivity (~20 m² per applicator-day)"),
            // ── doors & windows ──
            item("doors", "Hinged door: fix frame, hang shutter, hardware, grout", &["dw-0-"], None, Nos, &[(CARPENTER, 0.8), (MASON, 0.1), (MAZDOOR, 0.4)], "CPWD DAR 2021 ch. 9 – indicative"),
            item(
                "windows",
                "Windows / sliding doors / ventilators (vendor fixes the unit; making good only)",
                &["dw-1-", "dw-2-", "dw-3-"],
                None,
                Nos,
                &[(MASON, 0.1), (MAZDOOR, 0.1)],
                "uPVC / aluminium rates are supply & fix; masonry making-good only",
            ),
            // ── misc ──
            item("kitchen_platform", "Kitchen platform: support, granite fixing, edge polish", &["misc-kitchen-platform-"], None, M, &[(MASON, 0.25), (MAZDOOR, 0.25)], "indicative"),
            item("roof_sheeting", "Metal roof sheeting fixing", &["rcc-roof-sheeting"], None, M2, &[(WELDER, 0.04), (MAZDOOR, 0.06)], "indicative"),
        ];
        let materials = vec![
            mat(
                "reinforcement",
                "Reinforcement: cut, bend, place & bind",
                &["steel_"],
                Tonne,
                &[(BAR_BENDER, 7.0), (MAZDOOR, 6.0)],
                "CPWD DAR 2021 5.22 (≈10 + 10 per t manual); reduced for powered cutter/bender – ≈ ₹12–14/kg at Bengaluru rates",
            ),
            mat("ms_grill", "MS grill fixing", &["ms_grill"], Kg, &[(WELDER, 0.005), (MAZDOOR, 0.005)], "indicative (rate is for fabricated grills)"),
            mat("elec_db", "Distribution board fixing & termination", &["elec_db"], Nos, &[(ELECTRICIAN, 0.5)], "indicative"),
            mat("plumb_wc", "WC set fixing", &["sanitary_wc_set"], Set, &[(PLUMBER, 0.5), (MAZDOOR, 0.25)], "CPWD DAR 2021 ch. 17 – indicative"),
            mat(
                "plumb_fixture",
                "Basin / shower / sink fixing",
                &["sanitary_basin_set", "sanitary_shower_set", "kitchen_sink_set"],
                Set,
                &[(PLUMBER, 0.35), (MAZDOOR, 0.2)],
                "CPWD DAR 2021 ch. 17 – indicative",
            ),
            mat("plumb_tap", "Utility tap set", &["utility_tap_set"], Set, &[(PLUMBER, 0.2), (MAZDOOR, 0.1)], "indicative"),
            mat("plumb_trap", "Floor trap", &["floor_trap"], Nos, &[(PLUMBER, 0.15), (MAZDOOR, 0.1)], "indicative"),
            mat("plumb_cpvc", "CPVC supply piping, concealed (incl. chasing)", &["plumbing_cpvc"], M, &[(PLUMBER, 0.06), (MAZDOOR, 0.06)], "CPWD DAR 2021 ch. 18 – indicative"),
            mat("plumb_swr", "SWR drainage piping", &["plumbing_swr"], M, &[(PLUMBER, 0.08), (MAZDOOR, 0.08)], "CPWD DAR 2021 ch. 18 – indicative"),
        ];
        LabourNorms {
            reviewed: false,
            notes: "Man-days per unit of finished work (CPWD Analysis of Rates / IS 7272 style), adjusted for mixer, vibrator and powered bar bending. \
                    Unskilled beldar / coolie / bhisti are pooled as 'mazdoor'. Formwork, excavation, backfill, anti-termite, pile boring, PEB steel, \
                    electrical points, false ceiling and installed services are works rates that already include labour and get none here. \
                    Day rates come from the rate master (labour_* codes). To be approved by the client's QS team."
                .into(),
            trades: strs(&[MASON, MAZDOOR, CARPENTER, BAR_BENDER, PAINTER, TILER, PLUMBER, ELECTRICIAN, WELDER, WATERPROOFING]),
            items,
            materials,
        }
    }
}

impl LabourNorms {
    /// Man-days for one BOQ item: `qty` in `unit`, consuming `materials`
    /// as (code, net quantity, unit).
    pub fn evaluate(&self, item_id: &str, qty: f64, unit: Unit, materials: &[(&str, f64, Unit)]) -> LabourMatch {
        let mut out = LabourMatch::default();
        let has = |prefix: &str| materials.iter().any(|(c, q, _)| c.starts_with(prefix) && *q > 0.0);
        let rule = self.items.iter().find(|r| {
            r.item_prefixes.iter().any(|p| item_id.starts_with(p.as_str())) && r.requires_material.as_deref().is_none_or(has)
        });
        if let Some(r) = rule {
            out.mapped = true;
            out.rules.push(r.key.clone());
            if r.included_in_rate {
                out.included_in_rate = Some(r.label.clone());
            } else if let Some(q) = shared::units::convert(qty, unit, r.unit) {
                for (t, d) in &r.crew {
                    *out.days.entry(t.clone()).or_default() += d * q;
                }
            }
        }
        for r in &self.materials {
            let q: f64 = materials
                .iter()
                .filter(|(c, _, _)| r.material_prefixes.iter().any(|p| c.starts_with(p.as_str())))
                .filter_map(|(_, q, u)| shared::units::convert(*q, *u, r.unit))
                .sum();
            if q > 0.0 {
                out.mapped = true;
                out.rules.push(r.key.clone());
                for (t, d) in &r.crew {
                    *out.days.entry(t.clone()).or_default() += d * q;
                }
            }
        }
        out.days.retain(|_, d| *d > 0.0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brickwork_and_rcc_crews() {
        let n = LabourNorms::default();
        let m = n.evaluate("mas-external-230-typ", 10.0, Unit::M3, &[("brick_red_clay", 5000.0, Unit::Nos)]);
        assert!((m.days[MASON] - 9.0).abs() < 1e-9);
        assert!((m.days[MAZDOOR] - 15.0).abs() < 1e-9);

        // Site-mixed RCC slab with 1 t of steel: concrete crew + bar benders.
        let m = n.evaluate("rcc-slab-typ", 10.0, Unit::M3, &[("cement_opc53", 80.0, Unit::Bag), ("steel_fe500", 1000.0, Unit::Kg), ("formwork_conventional", 60.0, Unit::M2)]);
        assert_eq!(m.rules, vec!["concrete_rcc", "reinforcement"]);
        assert!((m.days[BAR_BENDER] - 7.0).abs() < 1e-9);
        assert!((m.days[MASON] - 2.5).abs() < 1e-9);
        assert!(!m.days.contains_key(CARPENTER), "formwork labour is inside the works rate");

        // RMC switches to the placing-only crew.
        let m = n.evaluate("rcc-slab-typ", 10.0, Unit::M3, &[("rmc_m25", 10.0, Unit::M3)]);
        assert_eq!(m.rules, vec!["concrete_rmc"]);
        assert!((m.days[MAZDOOR] - 12.0).abs() < 1e-9);
    }

    #[test]
    fn works_rate_items_get_no_labour() {
        let n = LabourNorms::default();
        for id in ["earth-footing-excavation", "earth-backfill", "misc-anti-termite", "rcc-peb-steel", "misc-lifts"] {
            let m = n.evaluate(id, 100.0, Unit::M3, &[]);
            assert!(m.mapped && m.days.is_empty() && m.included_in_rate.is_some(), "{id}");
        }
    }

    #[test]
    fn unknown_item_is_unmapped() {
        let m = LabourNorms::default().evaluate("something-new", 1.0, Unit::Nos, &[]);
        assert!(!m.mapped);
    }

    #[test]
    fn every_crew_uses_a_known_trade() {
        let n = LabourNorms::default();
        for c in n.items.iter().map(|r| &r.crew).chain(n.materials.iter().map(|r| &r.crew)) {
            for t in c.keys() {
                assert!(n.trades.contains(t), "{t}");
            }
        }
    }
}
