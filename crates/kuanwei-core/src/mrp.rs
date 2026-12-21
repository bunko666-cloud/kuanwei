use crate::bom::{ensure_valid_bom, low_level_codes};
use crate::error::{KwError, KwResult};
use crate::fixed::Fixed;
use crate::model::{
    apply_scrap, is_effective, BomEdge, InventoryItem, LeadTimeItem, LotRule, MrpDemand, MrpOpts,
    PlannedOrder, RoutingOp, WorkCenterCalendar,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct MrpPeriodRow {
    pub period: String,
    pub gross_req: Fixed,
    pub scheduled_receipts: Fixed,
    pub projected_on_hand: Fixed,
    pub net_req: Fixed,
    pub planned_order_receipt: Fixed,
    pub planned_order_release: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct MrpItemPlan {
    pub item: String,
    pub llc: usize,
    pub order_type: String,
    pub lead_time_periods: usize,
    pub lot_policy: String,
    pub safety_stock: Fixed,
    pub initial_on_hand: Fixed,
    pub periods: Vec<MrpPeriodRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MrpNetResult {
    pub periods: Vec<String>,
    pub item_count: usize,
    pub planned_order_count: usize,
    pub item_plans: Vec<MrpItemPlan>,
    pub planned_orders: Vec<PlannedOrder>,
}

fn apply_lot_sizing(net_req: Fixed, rule: Option<&LotRule>) -> KwResult<Fixed> {
    if net_req <= Fixed::ZERO {
        return Ok(Fixed::ZERO);
    }
    let Some(r) = rule else {
        return Ok(net_req);
    };
    let policy = r.policy.to_ascii_uppercase();
    let mut qty = match policy.as_str() {
        "L4L" => net_req,
        "FOQ" => {
            let fq = r.fixed_qty.ok_or_else(|| {
                KwError::new(format!("FOQ rule for {} requires fixed_qty", r.item))
            })?;
            if fq <= Fixed::ZERO {
                return Err(KwError::new(format!(
                    "FOQ fixed_qty for {} must be > 0",
                    r.item
                )));
            }
            // If net_req > fq, order enough fixed batches to cover net_req
            net_req.ceil_to_multiple(fq)?
        }
        "MOQ" => {
            let mq = r.min_qty.unwrap_or(Fixed::ZERO);
            if mq.is_negative() {
                return Err(KwError::new(format!(
                    "MOQ min_qty for {} cannot be negative",
                    r.item
                )));
            }
            net_req.max(mq)
        }
        other => {
            return Err(KwError::new(format!(
                "invalid lot sizing policy '{}' for {} (expected L4L|FOQ|MOQ)",
                other, r.item
            )));
        }
    };

    if let Some(mult) = r.multiple {
        if mult <= Fixed::ZERO {
            return Err(KwError::new(format!(
                "lot multiple for {} must be > 0",
                r.item
            )));
        }
        qty = qty.ceil_to_multiple(mult)?;
    }
    Ok(qty)
}

/// Low-Level-Code ordered time-phased MRP netting across periods with L4L/FOQ/MOQ+multiple & lead-time offset.
pub fn mrp_net(
    edges: &[BomEdge],
    demand: &[MrpDemand],
    inventory: &[InventoryItem],
    lead_times: &[LeadTimeItem],
    lot_rules: &[LotRule],
    opts: &MrpOpts,
) -> KwResult<MrpNetResult> {
    if opts.periods.is_empty() {
        return Err(KwError::new("mrp opts.periods cannot be empty"));
    }
    ensure_valid_bom(edges)?;

    let mut period_index: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, p) in opts.periods.iter().enumerate() {
        if period_index.insert(p.clone(), idx).is_some() {
            return Err(KwError::new(format!("duplicate period in opts.periods: {}", p)));
        }
    }
    let n_periods = opts.periods.len();

    // Effective BOM edges
    let mut active_edges: Vec<BomEdge> = Vec::new();
    for e in edges {
        if is_effective(e, opts.as_of.as_deref())? {
            active_edges.push(e.clone());
        }
    }
    let llc_res = low_level_codes(&active_edges)?;

    let mut adj: BTreeMap<String, Vec<&BomEdge>> = BTreeMap::new();
    for e in &active_edges {
        adj.entry(e.parent.clone()).or_default().push(e);
    }

    // Collect all items across BOM, demand, inventory
    let mut item_set: BTreeSet<String> = BTreeSet::new();
    for item in &llc_res.order {
        item_set.insert(item.clone());
    }
    for d in demand {
        if d.qty.is_negative() {
            return Err(KwError::new(format!("negative demand for {}", d.item)));
        }
        item_set.insert(d.item.clone());
    }
    for inv in inventory {
        if inv.on_hand.is_negative() || inv.safety_stock.is_negative() {
            return Err(KwError::new(format!(
                "negative on_hand or safety_stock for {}",
                inv.item
            )));
        }
        item_set.insert(inv.item.clone());
    }

    // Sort items by LLC ASC (top-down for MRP netting!)
    let mut ordered_items: Vec<String> = item_set.into_iter().collect();
    ordered_items.sort_by(|a, b| {
        let la = llc_res.codes.get(a).copied().unwrap_or(0);
        let lb = llc_res.codes.get(b).copied().unwrap_or(0);
        la.cmp(&lb).then_with(|| a.cmp(b))
    });

    // Gross requirements per item per period
    let mut gross: BTreeMap<String, Vec<Fixed>> = BTreeMap::new();
    for item in &ordered_items {
        gross.insert(item.clone(), vec![Fixed::ZERO; n_periods]);
    }
    for d in demand {
        if let Some(&p_idx) = period_index.get(&d.period) {
            let v = gross.get_mut(&d.item).unwrap();
            v[p_idx] = v[p_idx].checked_add(d.qty)?;
        }
    }

    let inv_map: BTreeMap<&str, &InventoryItem> =
        inventory.iter().map(|i| (i.item.as_str(), i)).collect();
    let lt_map: BTreeMap<&str, &LeadTimeItem> =
        lead_times.iter().map(|l| (l.item.as_str(), l)).collect();
    let lot_map: BTreeMap<&str, &LotRule> =
        lot_rules.iter().map(|r| (r.item.as_str(), r)).collect();

    let mut item_plans: Vec<MrpItemPlan> = Vec::new();
    let mut planned_orders: Vec<PlannedOrder> = Vec::new();

    for item in &ordered_items {
        let item_llc = llc_res.codes.get(item).copied().unwrap_or(0);
        let has_children = adj.contains_key(item);
        let lt_item = lt_map.get(item.as_str()).copied();
        let lead_time = lt_item.map(|x| x.lead_time_periods).unwrap_or(0);
        let order_type = lt_item
            .map(|x| x.order_type.clone())
            .unwrap_or_else(|| if has_children { "WO".to_string() } else { "PO".to_string() });
        let lot_rule = lot_map.get(item.as_str()).copied();
        let lot_policy = lot_rule
            .map(|r| r.policy.to_ascii_uppercase())
            .unwrap_or_else(|| "L4L".to_string());

        let inv = inv_map.get(item.as_str()).copied();
        let init_oh = inv.map(|i| i.on_hand).unwrap_or(Fixed::ZERO);
        let safety_stock = inv.map(|i| i.safety_stock).unwrap_or(Fixed::ZERO);

        let mut sched = vec![Fixed::ZERO; n_periods];
        if let Some(i) = inv {
            for sr in &i.scheduled_receipts {
                if sr.qty.is_negative() {
                    return Err(KwError::new(format!(
                        "negative scheduled receipt for {}",
                        item
                    )));
                }
                if let Some(&p_idx) = period_index.get(&sr.period) {
                    sched[p_idx] = sched[p_idx].checked_add(sr.qty)?;
                }
            }
        }

        let item_gross = gross.get(item).cloned().unwrap_or_else(|| vec![Fixed::ZERO; n_periods]);
        let mut poh = init_oh;
        let mut por_receipts = vec![Fixed::ZERO; n_periods];
        let mut por_releases = vec![Fixed::ZERO; n_periods];
        let mut net_reqs = vec![Fixed::ZERO; n_periods];
        let mut poh_end = vec![Fixed::ZERO; n_periods];

        for t in 0..n_periods {
            let avail_before_net = poh.checked_add(sched[t])?.checked_sub(item_gross[t])?;
            let net = if avail_before_net < safety_stock {
                safety_stock.checked_sub(avail_before_net)?
            } else {
                Fixed::ZERO
            };
            let receipt = apply_lot_sizing(net, lot_rule)?;
            poh = avail_before_net.checked_add(receipt)?;

            net_reqs[t] = net;
            por_receipts[t] = receipt;
            poh_end[t] = poh;

            if receipt > Fixed::ZERO {
                let (rel_idx, past_due) = if t >= lead_time {
                    (t - lead_time, false)
                } else {
                    (0, true)
                };
                por_releases[rel_idx] = por_releases[rel_idx].checked_add(receipt)?;
                planned_orders.push(PlannedOrder {
                    item: item.clone(),
                    order_type: order_type.clone(),
                    release_period: opts.periods[rel_idx].clone(),
                    due_period: opts.periods[t].clone(),
                    qty: receipt,
                    past_due,
                });
            }
        }

        // Propagate planned order releases down to direct children's gross requirements
        if let Some(children) = adj.get(item) {
            for t in 0..n_periods {
                let rel_qty = por_releases[t];
                if rel_qty > Fixed::ZERO {
                    for e in children {
                        let base_dep = rel_qty.checked_mul(e.qty)?;
                        let dep_qty = apply_scrap(base_dep, e.scrap_rate, opts.scrap_mode)?;
                        if let Some(child_g) = gross.get_mut(&e.child) {
                            child_g[t] = child_g[t].checked_add(dep_qty)?;
                        }
                    }
                }
            }
        }

        let mut rows = Vec::with_capacity(n_periods);
        for t in 0..n_periods {
            rows.push(MrpPeriodRow {
                period: opts.periods[t].clone(),
                gross_req: item_gross[t],
                scheduled_receipts: sched[t],
                projected_on_hand: poh_end[t],
                net_req: net_reqs[t],
                planned_order_receipt: por_receipts[t],
                planned_order_release: por_releases[t],
            });
        }

        item_plans.push(MrpItemPlan {
            item: item.clone(),
            llc: item_llc,
            order_type,
            lead_time_periods: lead_time,
            lot_policy,
            safety_stock,
            initial_on_hand: init_oh,
            periods: rows,
        });
    }

    Ok(MrpNetResult {
        periods: opts.periods.clone(),
        item_count: item_plans.len(),
        planned_order_count: planned_orders.len(),
        item_plans,
        planned_orders,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkCenterLoadRow {
    pub work_center: String,
    pub period: String,
    pub required_hours: Fixed,
    pub available_hours: Fixed,
    pub utilization_pct: Fixed,
    pub overload_hours: Fixed,
    pub is_bottleneck: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CapacityLoadResult {
    pub bottleneck_count: usize,
    pub loads: Vec<WorkCenterLoadRow>,
}

/// Rough-Cut Capacity Planning (RCCP): aggregate planned work-order hours by work center & period, flagging >100% bottlenecks.
pub fn capacity_load(
    planned_orders: &[PlannedOrder],
    routing: &[RoutingOp],
    calendars: &[WorkCenterCalendar],
) -> KwResult<CapacityLoadResult> {
    let mut routing_by_item: BTreeMap<&str, Vec<&RoutingOp>> = BTreeMap::new();
    for r in routing {
        if r.setup_hours.is_negative() || r.run_hours_per_unit.is_negative() {
            return Err(KwError::new(format!(
                "negative routing hours for item {} / work_center {}",
                r.item, r.work_center
            )));
        }
        routing_by_item.entry(r.item.as_str()).or_default().push(r);
    }

    let mut req_hours: BTreeMap<(String, String), Fixed> = BTreeMap::new();
    for po in planned_orders {
        if po.qty <= Fixed::ZERO {
            continue;
        }
        if let Some(ops) = routing_by_item.get(po.item.as_str()) {
            for op in ops {
                let run = po.qty.checked_mul(op.run_hours_per_unit)?;
                let tot = op.setup_hours.checked_add(run)?;
                let key = (op.work_center.clone(), po.release_period.clone());
                let cur = req_hours.get(&key).copied().unwrap_or(Fixed::ZERO);
                req_hours.insert(key, cur.checked_add(tot)?);
            }
        }
    }

    let mut avail_map: BTreeMap<(String, String), Fixed> = BTreeMap::new();
    for cal in calendars {
        if cal.available_hours.is_negative() {
            return Err(KwError::new(format!(
                "negative available_hours for {} / {}",
                cal.work_center, cal.period
            )));
        }
        avail_map.insert((cal.work_center.clone(), cal.period.clone()), cal.available_hours);
    }

    let mut keys: BTreeSet<(String, String)> = BTreeSet::new();
    keys.extend(req_hours.keys().cloned());
    keys.extend(avail_map.keys().cloned());

    let hundred = Fixed::from_int(100);
    let mut loads: Vec<WorkCenterLoadRow> = Vec::new();
    let mut bottleneck_count = 0usize;

    for (wc, period) in keys {
        let req = req_hours.get(&(wc.clone(), period.clone())).copied().unwrap_or(Fixed::ZERO);
        let avail = avail_map.get(&(wc.clone(), period.clone())).copied().unwrap_or(Fixed::ZERO);
        let (util, overload, is_bn) = if avail > Fixed::ZERO {
            let u = req.checked_div(avail)?.checked_mul(hundred)?.round_dp(2);
            let ov = if req > avail { req.checked_sub(avail)? } else { Fixed::ZERO };
            (u, ov, req > avail)
        } else if req > Fixed::ZERO {
            (Fixed::from_int(9999), req, true)
        } else {
            (Fixed::ZERO, Fixed::ZERO, false)
        };
        if is_bn {
            bottleneck_count += 1;
        }
        loads.push(WorkCenterLoadRow {
            work_center: wc,
            period,
            required_hours: req,
            available_hours: avail,
            utilization_pct: util,
            overload_hours: overload,
            is_bottleneck: is_bn,
        });
    }

    Ok(CapacityLoadResult {
        bottleneck_count,
        loads,
    })
}
