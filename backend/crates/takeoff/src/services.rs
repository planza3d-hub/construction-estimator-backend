//! Indicative services: electrical, plumbing, fire fighting, HVAC, lifts.

use geometry::RoomKind;
use intake::PropertyCategory;
use rules::Storey;
use shared::{Confidence, Derivation, Issue, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

pub(crate) fn per_storey(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let m = &ctx.metrics[pi];
    let sv = &ctx.i.services;
    let sn = &ctx.n.services;
    let fl = ctx.floor_label(pi);
    let pid = plan.id.as_str();

    if sv.electrical && !m.rooms.is_empty() {
        let (mut light, mut socket, mut power, mut ac) = (0.0, 0.0, 0.0, 0.0);
        for r in &m.rooms {
            let Some(p) = sn.electrical_points.get(&r.kind) else { continue };
            light += p.light as f64;
            socket += p.socket as f64;
            power += p.power as f64;
            ac += p.ac as f64;
            if matches!(r.kind, RoomKind::Office | RoomKind::Hall | RoomKind::Shop | RoomKind::Conference | RoomKind::Lobby | RoomKind::Parking) {
                light += (r.area * sn.open_area_light_per_m2).floor();
            }
        }
        let kitchens = m.rooms.iter().filter(|r| r.kind == RoomKind::Kitchen).count() as f64;
        let dbs = if ctx.r.category == PropertyCategory::Residential { kitchens.max(1.0) } else { 1.0 };
        let total = light + socket + power + ac;
        acc.push(
            BoqItem::new(format!("elec-points-{pid}"), WorkHead::Electrical, "Point wiring in concealed conduit (light, 6A socket, 16A power, AC) + distribution boards", fl.clone(), total, Unit::Point, Confidence::Indicative,
                Derivation::new("Σ points per room type from the norms book").input("light/fan", light, "pts").input("6A socket", socket, "pts").input("16A power", power, "pts").input("AC", ac, "pts").input("DBs", dbs, "nos"))
                .with(vec![
                    ctx.mq("elec_light_point", light, Unit::Point),
                    ctx.mq("elec_socket_point", socket, Unit::Point),
                    ctx.mq("elec_power_point", power, Unit::Point),
                    ctx.mq("elec_ac_point", ac, Unit::Point),
                    ctx.mq("elec_db", dbs, Unit::Nos),
                ])
                .plan(pid),
        );
    }

    if sv.plumbing && !m.rooms.is_empty() {
        let wet = m.rooms.iter().filter(|r| matches!(r.kind, RoomKind::Toilet | RoomKind::Bathroom)).count() as f64;
        let kitchens = m.rooms.iter().filter(|r| r.kind == RoomKind::Kitchen).count() as f64;
        let utility = m.rooms.iter().filter(|r| r.kind == RoomKind::Utility).count() as f64;
        let sets = wet + kitchens + utility;
        if sets > 0.0 {
            acc.push(
                BoqItem::new(format!("plumb-{pid}"), WorkHead::Plumbing, "Sanitary fixtures, CPVC water supply & SWR drainage (internal)", fl, sets, Unit::Set, Confidence::Indicative,
                    Derivation::new("toilets/baths: WC + basin + shower + floor trap; kitchens: sink; utility: tap + trap; pipes per fixture set")
                        .input("toilets/baths", wet, "nos").input("kitchens", kitchens, "nos").input("utility", utility, "nos"))
                    .with(vec![
                        ctx.mq("sanitary_wc_set", wet, Unit::Set),
                        ctx.mq("sanitary_basin_set", wet, Unit::Set),
                        ctx.mq("sanitary_shower_set", wet, Unit::Set),
                        ctx.mq("kitchen_sink_set", kitchens, Unit::Set),
                        ctx.mq("utility_tap_set", utility, Unit::Set),
                        ctx.mq("floor_trap", wet + utility, Unit::Nos),
                        ctx.mq("plumbing_cpvc", sets * sn.cpvc_m_per_fixture_set, Unit::M),
                        ctx.mq("plumbing_swr", sets * sn.swr_m_per_fixture_set, Unit::M),
                    ])
                    .plan(pid),
            );
        }
    }
}

pub(crate) fn building_level(ctx: &Ctx, acc: &mut Acc, issues: &mut Vec<Issue>) {
    let sv = &ctx.i.services;
    let total_area: f64 = ctx.r.storeys.iter().map(|s| ctx.metrics[s.plan_index].built_up_area).sum();
    let fl = "Whole building";
    if sv.fire_fighting {
        acc.push(
            BoqItem::new("misc-fire", WorkHead::Miscellaneous, "Fire-fighting system (wet riser, sprinklers, hydrants) – indicative", fl, total_area, Unit::M2, Confidence::Indicative,
                Derivation::new("total built-up area × rate per m²").input("area", total_area, "m²").reference("NBC 2016 Part 4"))
                .with(vec![ctx.mq(&ctx.n.services.fire_fighting_code, total_area, Unit::M2)]),
        );
    }
    if sv.hvac {
        let tr = (total_area / ctx.n.services.hvac_m2_per_tr).ceil();
        acc.push(
            BoqItem::new("misc-hvac", WorkHead::Miscellaneous, "HVAC – air-conditioning capacity (indicative)", fl, tr, Unit::Nos, Confidence::Indicative,
                Derivation::new("total built-up area ÷ m² per TR").input("area", total_area, "m²").input("m² per TR", ctx.n.services.hvac_m2_per_tr, "m²"))
                .with(vec![ctx.mq("hvac_tr", tr, Unit::Nos)]),
        );
    }
    let lifts = ctx.i.building.lifts;
    if lifts > 0 {
        let stops = ctx.r.total_storeys as f64;
        let q = lifts as f64 * stops;
        acc.push(
            BoqItem::new("misc-lifts", WorkHead::Miscellaneous, format!("Passenger lifts – {lifts} nos × {stops} stops"), fl, q, Unit::Nos, Confidence::Indicative,
                Derivation::new("lifts × stops (priced per stop)").input("lifts", lifts as f64, "nos").input("stops", stops, "nos"))
                .with(vec![ctx.mq("lift_per_stop", q, Unit::Nos)]),
        );
    }
    if sv.external_development {
        issues.push(Issue::info(
            "services.external_development",
            "External development (compound wall, paving, sump, STP) is priced only for the site items placed on the plan from the design library.",
        ));
    }
}
