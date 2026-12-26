//! Furniture, kitchen units and site items placed from the design library.
//!
//! Which library item is priced, under which catalogue code and by which
//! measure is data, not code: `data/library_items.csv`. Adding an item to the
//! library means adding one line there (and its rate to the catalogue).
//!
//! Items already measured elsewhere (WC, basin, sink, stairs, lift) and things
//! the owner brings (cars, fridge, plants in pots) are marked `skip`, so
//! nothing is counted twice.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use geometry::PlacedObject;
use rules::Storey;
use shared::{Confidence, Derivation, Issue, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Basis {
    /// Counted.
    Nos,
    /// Front area: width × height.
    Front,
    /// Plan area: width × depth.
    Plan,
    /// The largest side.
    Face,
    /// Running length: the longer side.
    Run,
    /// Running length of an L: both legs less the shared corner.
    RunL,
    Skip,
}

#[derive(Debug, Clone)]
struct Entry {
    code: String,
    basis: Basis,
    head: WorkHead,
    description: String,
}

/// Depth of a kitchen counter, shared by the two legs of an L.
const COUNTER_DEPTH: f64 = 0.6;
/// Used when an item is drawn without a height.
const DEFAULT_HEIGHT: f64 = 2.1;

fn entries() -> &'static HashMap<String, Entry> {
    static MAP: OnceLock<HashMap<String, Entry>> = OnceLock::new();
    MAP.get_or_init(|| {
        include_str!("../data/library_items.csv")
            .lines()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let c: Vec<&str> = l.split(',').map(str::trim).collect();
                let basis = match c[2] {
                    "nos" => Basis::Nos,
                    "front" => Basis::Front,
                    "plan" => Basis::Plan,
                    "face" => Basis::Face,
                    "run" => Basis::Run,
                    "run_l" => Basis::RunL,
                    "skip" => Basis::Skip,
                    other => panic!("library_items.csv: unknown basis '{other}'"),
                };
                let head = if c[3] == "external_works" { WorkHead::ExternalWorks } else { WorkHead::Interiors };
                (c[0].to_string(), Entry { code: c[1].to_string(), basis, head, description: c[4].to_string() })
            })
            .collect()
    })
}

fn measure(o: &PlacedObject, basis: Basis) -> (f64, Unit, &'static str) {
    let (w, d) = (o.width.abs(), o.depth.abs());
    match basis {
        Basis::Nos => (1.0, Unit::Nos, "count of items placed on the plan"),
        Basis::Front => (w * o.height.unwrap_or(DEFAULT_HEIGHT), Unit::M2, "Σ width × height (front area)"),
        Basis::Plan => (w * d, Unit::M2, "Σ width × depth (plan area)"),
        // a cot is judged by its front, a canopy or a deck by its surface
        Basis::Face => {
            let h = o.height.unwrap_or(DEFAULT_HEIGHT);
            ((w * h).max(w * d).max(d * h), Unit::M2, "Σ largest of front, side and top area")
        }
        Basis::Run => (w.max(d), Unit::M, "Σ length"),
        Basis::RunL => ((w + d - COUNTER_DEPTH).max(w.max(d)), Unit::M, "Σ length of both legs less the shared corner"),
        Basis::Skip => (0.0, Unit::Nos, ""),
    }
}

pub(crate) fn per_storey(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    if !ctx.i.services.interiors {
        return;
    }
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    // Site items stand on the ground once, even when the plan repeats for many storeys.
    let first = ctx.r.storeys.iter().find(|s| s.plan_index == pi).is_some_and(|s| s.index == st.index);

    let mut sums: BTreeMap<&str, (f64, u32, &Entry, Unit, &'static str)> = BTreeMap::new();
    for o in &plan.objects {
        let Some(e) = entries().get(&o.item) else { continue };
        if e.basis == Basis::Skip || (e.head == WorkHead::ExternalWorks && !first) {
            continue;
        }
        let (q, unit, formula) = measure(o, e.basis);
        let s = sums.entry(e.code.as_str()).or_insert((0.0, 0, e, unit, formula));
        s.0 += q;
        s.1 += 1;
    }
    for (code, (q, n, e, unit, formula)) in sums {
        acc.push(
            BoqItem::new(
                format!("lib-{code}-{}", plan.id),
                e.head,
                e.description.clone(),
                ctx.floor_label(pi),
                q,
                unit,
                Confidence::Measured,
                Derivation::new(formula).input("items per floor", n as f64, "nos"),
            )
            .with(vec![ctx.mq(code, q, unit)])
            .plan(&plan.id),
        );
    }
}

/// Say so when something on the plan is not in the price list.
pub(crate) fn notes(ctx: &Ctx, issues: &mut Vec<Issue>) {
    let placed: BTreeSet<&str> = ctx.plans.iter().flat_map(|p| &p.objects).map(|o| o.item.as_str()).collect();
    let unknown: Vec<&str> = placed.iter().copied().filter(|i| !entries().contains_key(*i)).collect();
    if !unknown.is_empty() {
        issues.push(Issue::warn("library.unknown_items", format!("These items on the plan have no price entry and are not in the BOQ: {}.", unknown.join(", "))));
    }
    if !ctx.i.services.interiors && placed.iter().any(|i| entries().get(*i).is_some_and(|e| e.basis != Basis::Skip)) {
        issues.push(Issue::info("library.excluded", "Furniture and site items placed on the plan are excluded (Requirements › Services)."));
    }
}
