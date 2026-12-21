use crate::bom::summarize_bom;
use crate::error::{KwError, KwResult};
use crate::fixed::Fixed;
use crate::model::{ActualConsumption, ActualOutput, BomEdge, ExplodeOpts, ItemCost};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct ComponentVarianceLine {
    pub item: String,
    pub std_qty_good: Fixed,
    pub std_qty_total_output: Fixed,
    pub actual_qty: Fixed,
    pub std_unit_cost: Fixed,
    pub actual_unit_cost: Fixed,
    pub ppv: Fixed,
    pub usage_variance: Fixed,
    pub yield_variance: Fixed,
    pub routing_variance: Fixed,
    pub total_variance: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManufacturingVarianceResult {
    pub root: String,
    pub good_qty: Fixed,
    pub scrap_qty: Fixed,
    pub total_output_qty: Fixed,
    pub total_ppv: Fixed,
    pub total_usage_variance: Fixed,
    pub total_yield_variance: Fixed,
    pub total_routing_variance: Fixed,
    pub total_variance: Fixed,
    pub reconciled: bool,
    pub components: Vec<ComponentVarianceLine>,
}

/// Exact decomposition into Purchase Price Variance (PPV), Material Usage Variance,
/// Yield/Scrap Variance, and Labor/Overhead Routing Variance.
/// Identity guaranteed to exact micro-unit:
///   total_variance = ppv + usage_variance + yield_variance + routing_variance
/// Sign convention: positive = unfavorable (cost overrun), negative = favorable (savings).
pub fn manufacturing_variance(
    std_bom: &[BomEdge],
    std_costs: &[ItemCost],
    actual_consumption: &[ActualConsumption],
    actual_output: &ActualOutput,
) -> KwResult<ManufacturingVarianceResult> {
    if actual_output.good_qty <= Fixed::ZERO {
        return Err(KwError::new(format!(
            "actual_output.good_qty must be > 0, got {}",
            actual_output.good_qty
        )));
    }
    if actual_output.scrap_qty.is_negative() {
        return Err(KwError::new(format!(
            "actual_output.scrap_qty cannot be negative, got {}",
            actual_output.scrap_qty
        )));
    }

    let total_output_qty = actual_output.good_qty.checked_add(actual_output.scrap_qty)?;
    let opts = ExplodeOpts {
        scrap_mode: actual_output.scrap_mode,
        include_phantoms: false,
        max_depth: 64,
    };

    let sum_good = summarize_bom(
        std_bom,
        &actual_output.root,
        actual_output.good_qty,
        actual_output.as_of.as_deref(),
        &opts,
    )?;
    let sum_total = summarize_bom(
        std_bom,
        &actual_output.root,
        total_output_qty,
        actual_output.as_of.as_deref(),
        &opts,
    )?;

    let mut std_qty_good_map: BTreeMap<String, Fixed> = BTreeMap::new();
    for i in sum_good.items.into_iter().filter(|x| x.is_leaf) {
        std_qty_good_map.insert(i.item, i.total_qty);
    }
    let mut std_qty_tot_map: BTreeMap<String, Fixed> = BTreeMap::new();
    for i in sum_total.items.into_iter().filter(|x| x.is_leaf) {
        std_qty_tot_map.insert(i.item, i.total_qty);
    }

    let mut std_cost_map: BTreeMap<String, Fixed> = BTreeMap::new();
    for c in std_costs {
        let tot = c
            .material
            .checked_add(c.labor)?
            .checked_add(c.overhead)?
            .checked_add(c.subcontract)?;
        std_cost_map.insert(c.item.clone(), tot);
    }

    let mut actual_map: BTreeMap<String, &ActualConsumption> = BTreeMap::new();
    for a in actual_consumption {
        if a.actual_qty.is_negative() || a.actual_unit_cost.is_negative() {
            return Err(KwError::new(format!(
                "negative actual_qty or actual_unit_cost for {}",
                a.item
            )));
        }
        actual_map.insert(a.item.clone(), a);
    }

    let mut all_items = std::collections::BTreeSet::new();
    all_items.extend(std_qty_good_map.keys().cloned());
    all_items.extend(actual_map.keys().cloned());

    let mut total_ppv = Fixed::ZERO;
    let mut total_usage = Fixed::ZERO;
    let mut total_yield = Fixed::ZERO;
    let mut total_routing = Fixed::ZERO;
    let mut components: Vec<ComponentVarianceLine> = Vec::new();

    for item in all_items {
        let sq_good = std_qty_good_map.get(&item).copied().unwrap_or(Fixed::ZERO);
        let sq_tot = std_qty_tot_map.get(&item).copied().unwrap_or(Fixed::ZERO);
        let sc = std_cost_map.get(&item).copied().unwrap_or(Fixed::ZERO);

        let (aq, ac, routing_var) = if let Some(act) = actual_map.get(&item) {
            let rv = if let Some(act_hrs) = act.actual_labor_hours {
                let std_hrs_per_u = act.std_labor_hours_per_unit.unwrap_or(Fixed::ZERO);
                let std_hrs = std_hrs_per_u.checked_mul(actual_output.good_qty)?;
                let std_rate = act
                    .std_labor_rate
                    .unwrap_or(Fixed::ZERO)
                    .checked_add(act.std_overhead_rate.unwrap_or(Fixed::ZERO))?;
                let act_rate = act
                    .actual_labor_rate
                    .unwrap_or(act.std_labor_rate.unwrap_or(Fixed::ZERO))
                    .checked_add(
                        act.actual_overhead_rate
                            .unwrap_or(act.std_overhead_rate.unwrap_or(Fixed::ZERO)),
                    )?;
                let act_r_cost = act_hrs.checked_mul(act_rate)?;
                let std_r_cost = std_hrs.checked_mul(std_rate)?;
                act_r_cost.checked_sub(std_r_cost)?
            } else {
                Fixed::ZERO
            };
            (act.actual_qty, act.actual_unit_cost, rv)
        } else {
            (Fixed::ZERO, sc, Fixed::ZERO)
        };

        // Exact algebraic decomposition:
        // Actual Material Cost - Standard Material Cost (for good output)
        // = AQ*AC - SQ_good*SC
        // = AQ*(AC - SC)                   [PPV]
        // + (AQ - SQ_tot)*SC               [Material Usage Variance]
        // + (SQ_tot - SQ_good)*SC          [Yield / Scrap Variance]
        let ppv = aq.checked_mul(ac.checked_sub(sc)?)?;
        let usage = aq.checked_sub(sq_tot)?.checked_mul(sc)?;
        let yld = sq_tot.checked_sub(sq_good)?.checked_mul(sc)?;
        let line_total = ppv
            .checked_add(usage)?
            .checked_add(yld)?
            .checked_add(routing_var)?;

        total_ppv = total_ppv.checked_add(ppv)?;
        total_usage = total_usage.checked_add(usage)?;
        total_yield = total_yield.checked_add(yld)?;
        total_routing = total_routing.checked_add(routing_var)?;

        components.push(ComponentVarianceLine {
            item,
            std_qty_good: sq_good,
            std_qty_total_output: sq_tot,
            actual_qty: aq,
            std_unit_cost: sc,
            actual_unit_cost: ac,
            ppv,
            usage_variance: usage,
            yield_variance: yld,
            routing_variance: routing_var,
            total_variance: line_total,
        });
    }

    let total_variance = total_ppv
        .checked_add(total_usage)?
        .checked_add(total_yield)?
        .checked_add(total_routing)?;

    let sum_check = components
        .iter()
        .try_fold(Fixed::ZERO, |acc, c| acc.checked_add(c.total_variance))?;

    Ok(ManufacturingVarianceResult {
        root: actual_output.root.clone(),
        good_qty: actual_output.good_qty,
        scrap_qty: actual_output.scrap_qty,
        total_output_qty,
        total_ppv,
        total_usage_variance: total_usage,
        total_yield_variance: total_yield,
        total_routing_variance: total_routing,
        total_variance,
        reconciled: total_variance == sum_check,
        components,
    })
}
