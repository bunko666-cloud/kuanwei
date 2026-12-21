use crate::bom::{ensure_valid_bom, low_level_codes};
use crate::error::{KwError, KwResult};
use crate::fixed::Fixed;
use crate::model::{
    apply_scrap, is_effective, BomEdge, CostShock, ExplodeOpts, ItemCost, RoutingOp, ScrapMode,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct CostBuckets {
    pub material: Fixed,
    pub labor: Fixed,
    pub overhead: Fixed,
    pub subcontract: Fixed,
}

impl CostBuckets {
    pub fn total(&self) -> KwResult<Fixed> {
        self.material
            .checked_add(self.labor)?
            .checked_add(self.overhead)?
            .checked_add(self.subcontract)
    }

    pub fn add(&self, other: &Self) -> KwResult<Self> {
        Ok(Self {
            material: self.material.checked_add(other.material)?,
            labor: self.labor.checked_add(other.labor)?,
            overhead: self.overhead.checked_add(other.overhead)?,
            subcontract: self.subcontract.checked_add(other.subcontract)?,
        })
    }

    pub fn scale(&self, factor: Fixed) -> KwResult<Self> {
        Ok(Self {
            material: self.material.checked_mul(factor)?,
            labor: self.labor.checked_mul(factor)?,
            overhead: self.overhead.checked_mul(factor)?,
            subcontract: self.subcontract.checked_mul(factor)?,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RolledCostItem {
    pub item: String,
    pub llc: usize,
    pub this_level: CostBuckets,
    pub lower_level: CostBuckets,
    pub total_buckets: CostBuckets,
    pub total_unit_cost: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct CostRollupResult {
    pub as_of: Option<String>,
    pub scrap_mode: ScrapMode,
    pub item_count: usize,
    pub items: BTreeMap<String, RolledCostItem>,
}

/// Bottom-up multi-level standard cost rollup separating 4 buckets AND this_level vs lower_level.
pub fn cost_rollup(
    edges: &[BomEdge],
    costs: &[ItemCost],
    routing: &[RoutingOp],
    as_of: Option<&str>,
    opts: &ExplodeOpts,
) -> KwResult<CostRollupResult> {
    ensure_valid_bom(edges)?;

    // Filter effective edges
    let mut active_edges: Vec<BomEdge> = Vec::new();
    for e in edges {
        if is_effective(e, as_of)? {
            active_edges.push(e.clone());
        }
    }

    let llc_res = low_level_codes(&active_edges)?;

    let mut adj: BTreeMap<String, Vec<&BomEdge>> = BTreeMap::new();
    for e in &active_edges {
        adj.entry(e.parent.clone()).or_default().push(e);
    }

    let mut base_cost_map: BTreeMap<String, CostBuckets> = BTreeMap::new();
    for c in costs {
        if c.material.is_negative()
            || c.labor.is_negative()
            || c.overhead.is_negative()
            || c.subcontract.is_negative()
        {
            return Err(KwError::new(format!(
                "negative unit cost component for item {}",
                c.item
            )));
        }
        let entry = base_cost_map.entry(c.item.clone()).or_default();
        *entry = entry.add(&CostBuckets {
            material: c.material,
            labor: c.labor,
            overhead: c.overhead,
            subcontract: c.subcontract,
        })?;
    }

    // Add routing-derived labor, overhead, subcontract costs to this_level
    for r in routing {
        if r.run_hours_per_unit.is_negative()
            || r.labor_rate.is_negative()
            || r.overhead_rate.is_negative()
            || r.subcontract_cost.is_negative()
        {
            return Err(KwError::new(format!(
                "negative routing rate/hours for item {}",
                r.item
            )));
        }
        let labor_add = r.run_hours_per_unit.checked_mul(r.labor_rate)?;
        let oh_add = r.run_hours_per_unit.checked_mul(r.overhead_rate)?;
        let entry = base_cost_map.entry(r.item.clone()).or_default();
        *entry = entry.add(&CostBuckets {
            material: Fixed::ZERO,
            labor: labor_add,
            overhead: oh_add,
            subcontract: r.subcontract_cost,
        })?;
    }

    // Collect all items (both from BOM and standalone costs/routing)
    let mut all_items: Vec<(usize, String)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in &llc_res.order {
        let l = llc_res.codes.get(item).copied().unwrap_or(0);
        all_items.push((l, item.clone()));
        seen.insert(item.clone());
    }
    for item in base_cost_map.keys() {
        if seen.insert(item.clone()) {
            all_items.push((llc_res.max_llc + 1, item.clone()));
        }
    }

    // Bottom-up order: highest LLC first
    all_items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut rolled: BTreeMap<String, RolledCostItem> = BTreeMap::new();
    for (item_llc, item) in all_items {
        let this_level = base_cost_map.get(&item).copied().unwrap_or_default();
        let mut lower_level = CostBuckets::default();

        if let Some(children) = adj.get(&item) {
            for e in children {
                let eff_qty = apply_scrap(e.qty, e.scrap_rate, opts.scrap_mode)?;
                if let Some(child_rolled) = rolled.get(&e.child) {
                    let contrib = child_rolled.total_buckets.scale(eff_qty)?;
                    lower_level = lower_level.add(&contrib)?;
                }
            }
        }

        let total_buckets = this_level.add(&lower_level)?;
        let total_unit_cost = total_buckets.total()?;
        rolled.insert(
            item.clone(),
            RolledCostItem {
                item,
                llc: item_llc,
                this_level,
                lower_level,
                total_buckets,
                total_unit_cost,
            },
        );
    }

    Ok(CostRollupResult {
        as_of: as_of.map(|s| s.to_string()),
        scrap_mode: opts.scrap_mode,
        item_count: rolled.len(),
        items: rolled,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct ShockImpactItem {
    pub item: String,
    pub llc: usize,
    pub base_unit_cost: Fixed,
    pub shocked_unit_cost: Fixed,
    pub cost_delta: Fixed,
    pub cost_delta_pct: Fixed,
    pub list_price: Option<Fixed>,
    pub base_margin_pct: Option<Fixed>,
    pub shocked_margin_pct: Option<Fixed>,
    pub margin_erosion_bps: Option<Fixed>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CostShockResult {
    pub as_of: Option<String>,
    pub shock_count: usize,
    pub impacts: Vec<ShockImpactItem>,
}

/// What-If cost sensitivity: apply price/FX shocks by item, commodity, or currency and compute unit cost delta & margin erosion.
pub fn cost_shock(
    edges: &[BomEdge],
    costs: &[ItemCost],
    routing: &[RoutingOp],
    shocks: &[CostShock],
    as_of: Option<&str>,
    opts: &ExplodeOpts,
) -> KwResult<CostShockResult> {
    let base = cost_rollup(edges, costs, routing, as_of, opts)?;

    let mut shocked_costs = costs.to_vec();
    for s in shocks {
        let tt = s.target_type.as_str();
        if tt != "item" && tt != "commodity" && tt != "currency" {
            return Err(KwError::new(format!(
                "invalid shock target_type '{}' (expected item|commodity|currency)",
                tt
            )));
        }
        let b = s.bucket.as_str();
        if !matches!(b, "material" | "labor" | "overhead" | "subcontract" | "all") {
            return Err(KwError::new(format!(
                "invalid shock bucket '{}' (expected material|labor|overhead|subcontract|all)",
                b
            )));
        }
        for c in &mut shocked_costs {
            let matched = match tt {
                "item" => c.item == s.target,
                "commodity" => c.commodity.as_deref() == Some(s.target.as_str()),
                "currency" => c.currency.as_deref() == Some(s.target.as_str()),
                _ => false,
            };
            if !matched {
                continue;
            }
            let apply_to = |val: Fixed| -> KwResult<Fixed> {
                let mut v = val;
                if let Some(pct) = s.pct_change {
                    let factor = Fixed::ONE.checked_add(pct)?;
                    v = v.checked_mul(factor)?;
                }
                if let Some(abs) = s.abs_change {
                    v = v.checked_add(abs)?;
                }
                if v.is_negative() {
                    return Err(KwError::new(format!(
                        "shocked cost became negative for item {}",
                        c.item
                    )));
                }
                Ok(v)
            };
            match b {
                "material" => c.material = apply_to(c.material)?,
                "labor" => c.labor = apply_to(c.labor)?,
                "overhead" => c.overhead = apply_to(c.overhead)?,
                "subcontract" => c.subcontract = apply_to(c.subcontract)?,
                "all" => {
                    c.material = apply_to(c.material)?;
                    c.labor = apply_to(c.labor)?;
                    c.overhead = apply_to(c.overhead)?;
                    c.subcontract = apply_to(c.subcontract)?;
                }
                _ => {}
            }
        }
    }

    let shocked = cost_rollup(edges, &shocked_costs, routing, as_of, opts)?;

    let mut price_map: BTreeMap<String, Fixed> = BTreeMap::new();
    for c in costs {
        if let Some(lp) = c.list_price {
            price_map.insert(c.item.clone(), lp);
        }
    }

    let hundred = Fixed::from_int(100);
    let ten_k = Fixed::from_int(10_000);
    let mut impacts: Vec<ShockImpactItem> = Vec::new();

    for (item, b_row) in &base.items {
        let s_row = shocked.items.get(item).ok_or_else(|| {
            KwError::new(format!("missing item {} in shocked rollup", item))
        })?;
        let delta = s_row.total_unit_cost.checked_sub(b_row.total_unit_cost)?;
        let delta_pct = if b_row.total_unit_cost > Fixed::ZERO {
            delta
                .checked_div(b_row.total_unit_cost)?
                .checked_mul(hundred)?
                .round_dp(4)
        } else {
            Fixed::ZERO
        };

        let (list_price, base_margin_pct, shocked_margin_pct, margin_erosion_bps) =
            if let Some(&lp) = price_map.get(item) {
                if lp > Fixed::ZERO {
                    let bm = lp.checked_sub(b_row.total_unit_cost)?.checked_div(lp)?;
                    let sm = lp.checked_sub(s_row.total_unit_cost)?.checked_div(lp)?;
                    let erosion = bm.checked_sub(sm)?.checked_mul(ten_k)?.round_dp(2);
                    (
                        Some(lp),
                        Some(bm.checked_mul(hundred)?.round_dp(4)),
                        Some(sm.checked_mul(hundred)?.round_dp(4)),
                        Some(erosion),
                    )
                } else {
                    (Some(lp), None, None, None)
                }
            } else {
                (None, None, None, None)
            };

        impacts.push(ShockImpactItem {
            item: item.clone(),
            llc: b_row.llc,
            base_unit_cost: b_row.total_unit_cost,
            shocked_unit_cost: s_row.total_unit_cost,
            cost_delta: delta,
            cost_delta_pct: delta_pct,
            list_price,
            base_margin_pct,
            shocked_margin_pct,
            margin_erosion_bps,
        });
    }

    // Sort top-level SKUs (llc ASC) first, then highest delta DESC
    impacts.sort_by(|a, b| {
        a.llc
            .cmp(&b.llc)
            .then_with(|| b.cost_delta.cmp(&a.cost_delta))
            .then_with(|| a.item.cmp(&b.item))
    });

    Ok(CostShockResult {
        as_of: as_of.map(|s| s.to_string()),
        shock_count: shocks.len(),
        impacts,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct CostDriver {
    pub item: String,
    pub extended_qty: Fixed,
    pub unit_this_level_cost: Fixed,
    pub extended_cost_contribution: Fixed,
    pub share_pct: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainNode {
    pub level: usize,
    pub item: String,
    pub extended_qty: Fixed,
    pub this_level_unit_cost: Fixed,
    pub lower_level_unit_cost: Fixed,
    pub total_unit_cost: Fixed,
    pub extended_total_cost: Fixed,
    pub share_of_root_pct: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct BomExplainResult {
    pub root: String,
    pub as_of: Option<String>,
    pub root_unit_cost: Fixed,
    pub root_buckets: CostBuckets,
    pub top_cost_drivers: Vec<CostDriver>,
    pub tree: Vec<ExplainNode>,
}

/// Audit-ready cost & structure breakdown tree with top cost drivers (% of total unit cost).
pub fn bom_explain(
    edges: &[BomEdge],
    costs: &[ItemCost],
    routing: &[RoutingOp],
    root: &str,
    as_of: Option<&str>,
) -> KwResult<BomExplainResult> {
    if root.trim().is_empty() {
        return Err(KwError::new("root item cannot be empty"));
    }
    let opts = ExplodeOpts::default();
    let rollup = cost_rollup(edges, costs, routing, as_of, &opts)?;
    let root_row = rollup
        .items
        .get(root)
        .ok_or_else(|| KwError::new(format!("root item '{}' not found in BOM or costs", root)))?;
    let root_cost = root_row.total_unit_cost;
    let hundred = Fixed::from_int(100);

    let exploded = crate::bom::explode_bom(edges, root, Fixed::ONE, as_of, &opts)?;

    let mut tree: Vec<ExplainNode> = Vec::new();
    let root_this = root_row.this_level.total()?;
    let root_lower = root_row.lower_level.total()?;
    tree.push(ExplainNode {
        level: 0,
        item: root.to_string(),
        extended_qty: Fixed::ONE,
        this_level_unit_cost: root_this,
        lower_level_unit_cost: root_lower,
        total_unit_cost: root_cost,
        extended_total_cost: root_cost,
        share_of_root_pct: if root_cost > Fixed::ZERO { hundred } else { Fixed::ZERO },
    });

    let mut driver_contrib: BTreeMap<String, (Fixed, Fixed, Fixed)> = BTreeMap::new();
    if root_this > Fixed::ZERO {
        driver_contrib.insert(root.to_string(), (Fixed::ONE, root_this, root_this));
    }

    for line in &exploded.lines {
        let row = rollup.items.get(&line.item);
        let this_u = row.map(|r| r.this_level.total()).transpose()?.unwrap_or(Fixed::ZERO);
        let lower_u = row.map(|r| r.lower_level.total()).transpose()?.unwrap_or(Fixed::ZERO);
        let tot_u = row.map(|r| r.total_unit_cost).unwrap_or(Fixed::ZERO);
        let ext_tot = tot_u.checked_mul(line.extended_qty)?;
        let share = if root_cost > Fixed::ZERO {
            ext_tot.checked_div(root_cost)?.checked_mul(hundred)?.round_dp(4)
        } else {
            Fixed::ZERO
        };
        tree.push(ExplainNode {
            level: line.level,
            item: line.item.clone(),
            extended_qty: line.extended_qty,
            this_level_unit_cost: this_u,
            lower_level_unit_cost: lower_u,
            total_unit_cost: tot_u,
            extended_total_cost: ext_tot,
            share_of_root_pct: share,
        });

        let ext_this = this_u.checked_mul(line.extended_qty)?;
        if ext_this > Fixed::ZERO {
            let entry = driver_contrib
                .entry(line.item.clone())
                .or_insert((Fixed::ZERO, this_u, Fixed::ZERO));
            entry.0 = entry.0.checked_add(line.extended_qty)?;
            entry.2 = entry.2.checked_add(ext_this)?;
        }
    }

    let mut top_cost_drivers: Vec<CostDriver> = driver_contrib
        .into_iter()
        .map(|(item, (ext_qty, unit_this, ext_cost))| {
            let share = if root_cost > Fixed::ZERO {
                ext_cost.checked_div(root_cost).unwrap_or(Fixed::ZERO).checked_mul(hundred).unwrap_or(Fixed::ZERO).round_dp(4)
            } else {
                Fixed::ZERO
            };
            CostDriver {
                item,
                extended_qty: ext_qty,
                unit_this_level_cost: unit_this,
                extended_cost_contribution: ext_cost,
                share_pct: share,
            }
        })
        .collect();

    top_cost_drivers.sort_by(|a, b| {
        b.extended_cost_contribution
            .cmp(&a.extended_cost_contribution)
            .then_with(|| a.item.cmp(&b.item))
    });

    Ok(BomExplainResult {
        root: root.to_string(),
        as_of: as_of.map(|s| s.to_string()),
        root_unit_cost: root_cost,
        root_buckets: root_row.total_buckets,
        top_cost_drivers,
        tree,
    })
}
