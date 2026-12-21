use kuanwei_core::{
    bom::{
        alternate_substitute, bom_diff, explode_bom, low_level_codes, summarize_bom, validate_bom,
        where_used,
    },
    cost::{bom_explain, cost_rollup, cost_shock},
    fixed::Fixed,
    model::{
        ActualConsumption, ActualOutput, AlternateItem, BomEdge, CostShock, ExplodeOpts,
        InventoryItem, ItemCost, LeadTimeItem, LotRule, MrpDemand, MrpOpts, PlannedOrder,
        RoutingOp, WorkCenterCalendar,
    },
    mrp::{capacity_load, mrp_net},
    variance::manufacturing_variance,
    VERSION,
};
use pgrx::datum::Date;
use pgrx::prelude::*;
use pgrx::{AnyNumeric, JsonB};
use serde::de::DeserializeOwned;
use serde::Serialize;

::pgrx::pg_module_magic!();

#[inline]
fn invalid_param(fn_name: &str, msg: impl std::fmt::Display) -> ! {
    ereport!(
        PgLogLevel::ERROR,
        PgSqlErrorCode::ERRCODE_INVALID_PARAMETER_VALUE,
        format!("{}: {}", fn_name, msg)
    );
    unreachable!()
}

fn parse_json<T: DeserializeOwned>(fn_name: &str, label: &str, val: JsonB) -> T {
    serde_json::from_value(val.0)
        .unwrap_or_else(|e| invalid_param(fn_name, format!("invalid {} JSON: {}", label, e)))
}

fn to_jsonb<T: Serialize>(fn_name: &str, res: Result<T, kuanwei_core::error::KwError>) -> JsonB {
    let ok = res.unwrap_or_else(|e| invalid_param(fn_name, e));
    JsonB(
        serde_json::to_value(ok)
            .unwrap_or_else(|e| invalid_param(fn_name, format!("serialization error: {}", e))),
    )
}

fn date_to_iso(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

fn numeric_to_fixed(fn_name: &str, label: &str, n: AnyNumeric) -> Fixed {
    let s = n.to_string();
    Fixed::parse_str(&s)
        .unwrap_or_else(|e| invalid_param(fn_name, format!("invalid {} numeric '{}': {}", label, s, e)))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_version() -> &'static str {
    VERSION
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_validate_bom(bom: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_validate_bom", "bom", bom);
    to_jsonb("kw_validate_bom", validate_bom(&edges))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_low_level_codes(bom: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_low_level_codes", "bom", bom);
    to_jsonb("kw_low_level_codes", low_level_codes(&edges))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_explode(bom: JsonB, root: &str, qty: AnyNumeric, as_of: Date, opts: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_explode", "bom", bom);
    let q = numeric_to_fixed("kw_explode", "qty", qty);
    let d = date_to_iso(as_of);
    let o: ExplodeOpts = parse_json("kw_explode", "opts", opts);
    to_jsonb("kw_explode", explode_bom(&edges, root, q, Some(&d), &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_summarize_bom(bom: JsonB, root: &str, qty: AnyNumeric, as_of: Date, opts: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_summarize_bom", "bom", bom);
    let q = numeric_to_fixed("kw_summarize_bom", "qty", qty);
    let d = date_to_iso(as_of);
    let o: ExplodeOpts = parse_json("kw_summarize_bom", "opts", opts);
    to_jsonb("kw_summarize_bom", summarize_bom(&edges, root, q, Some(&d), &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_where_used(bom: JsonB, component: &str, as_of: Date, opts: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_where_used", "bom", bom);
    let d = date_to_iso(as_of);
    let o: ExplodeOpts = parse_json("kw_where_used", "opts", opts);
    to_jsonb("kw_where_used", where_used(&edges, component, Some(&d), &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_bom_diff(bom_old: JsonB, bom_new: JsonB, root: &str, as_of: Date) -> JsonB {
    let old_edges: Vec<BomEdge> = parse_json("kw_bom_diff", "bom_old", bom_old);
    let new_edges: Vec<BomEdge> = parse_json("kw_bom_diff", "bom_new", bom_new);
    let d = date_to_iso(as_of);
    to_jsonb("kw_bom_diff", bom_diff(&old_edges, &new_edges, root, Some(&d)))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_cost_rollup(bom: JsonB, costs: JsonB, routing: JsonB, as_of: Date, opts: JsonB) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_cost_rollup", "bom", bom);
    let c: Vec<ItemCost> = parse_json("kw_cost_rollup", "costs", costs);
    let r: Vec<RoutingOp> = parse_json("kw_cost_rollup", "routing", routing);
    let d = date_to_iso(as_of);
    let o: ExplodeOpts = parse_json("kw_cost_rollup", "opts", opts);
    to_jsonb("kw_cost_rollup", cost_rollup(&edges, &c, &r, Some(&d), &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_cost_shock(
    bom: JsonB,
    costs: JsonB,
    routing: JsonB,
    shocks: JsonB,
    as_of: Date,
    opts: JsonB,
) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_cost_shock", "bom", bom);
    let c: Vec<ItemCost> = parse_json("kw_cost_shock", "costs", costs);
    let r: Vec<RoutingOp> = parse_json("kw_cost_shock", "routing", routing);
    let s: Vec<CostShock> = parse_json("kw_cost_shock", "shocks", shocks);
    let d = date_to_iso(as_of);
    let o: ExplodeOpts = parse_json("kw_cost_shock", "opts", opts);
    to_jsonb("kw_cost_shock", cost_shock(&edges, &c, &r, &s, Some(&d), &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_mrp_net(
    bom: JsonB,
    demand: JsonB,
    inventory: JsonB,
    lead_times: JsonB,
    lot_rules: JsonB,
    opts: JsonB,
) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_mrp_net", "bom", bom);
    let dem: Vec<MrpDemand> = parse_json("kw_mrp_net", "demand", demand);
    let inv: Vec<InventoryItem> = parse_json("kw_mrp_net", "inventory", inventory);
    let lts: Vec<LeadTimeItem> = parse_json("kw_mrp_net", "lead_times", lead_times);
    let rules: Vec<LotRule> = parse_json("kw_mrp_net", "lot_rules", lot_rules);
    let o: MrpOpts = parse_json("kw_mrp_net", "opts", opts);
    to_jsonb("kw_mrp_net", mrp_net(&edges, &dem, &inv, &lts, &rules, &o))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_capacity_load(planned_orders: JsonB, routing: JsonB, calendars: JsonB) -> JsonB {
    let pos: Vec<PlannedOrder> = parse_json("kw_capacity_load", "planned_orders", planned_orders);
    let r: Vec<RoutingOp> = parse_json("kw_capacity_load", "routing", routing);
    let cals: Vec<WorkCenterCalendar> = parse_json("kw_capacity_load", "calendars", calendars);
    to_jsonb("kw_capacity_load", capacity_load(&pos, &r, &cals))
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_manufacturing_variance(
    std_bom: JsonB,
    std_costs: JsonB,
    actual_consumption: JsonB,
    actual_output: JsonB,
) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_manufacturing_variance", "std_bom", std_bom);
    let c: Vec<ItemCost> = parse_json("kw_manufacturing_variance", "std_costs", std_costs);
    let act_c: Vec<ActualConsumption> =
        parse_json("kw_manufacturing_variance", "actual_consumption", actual_consumption);
    let act_o: ActualOutput =
        parse_json("kw_manufacturing_variance", "actual_output", actual_output);
    to_jsonb(
        "kw_manufacturing_variance",
        manufacturing_variance(&edges, &c, &act_c, &act_o),
    )
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_alternate_substitute(
    bom: JsonB,
    inventory: JsonB,
    alternates: JsonB,
    root: &str,
    qty: AnyNumeric,
    as_of: Date,
) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_alternate_substitute", "bom", bom);
    let inv: Vec<InventoryItem> = parse_json("kw_alternate_substitute", "inventory", inventory);
    let alts: Vec<AlternateItem> = parse_json("kw_alternate_substitute", "alternates", alternates);
    let q = numeric_to_fixed("kw_alternate_substitute", "qty", qty);
    let d = date_to_iso(as_of);
    to_jsonb(
        "kw_alternate_substitute",
        alternate_substitute(&edges, &inv, &alts, root, q, Some(&d)),
    )
}

#[pg_extern(immutable, parallel_safe, strict)]
fn kw_bom_explain(bom: JsonB, costs: JsonB, routing: JsonB, root: &str, as_of: Date) -> JsonB {
    let edges: Vec<BomEdge> = parse_json("kw_bom_explain", "bom", bom);
    let c: Vec<ItemCost> = parse_json("kw_bom_explain", "costs", costs);
    let r: Vec<RoutingOp> = parse_json("kw_bom_explain", "routing", routing);
    let d = date_to_iso(as_of);
    to_jsonb("kw_bom_explain", bom_explain(&edges, &c, &r, root, Some(&d)))
}
