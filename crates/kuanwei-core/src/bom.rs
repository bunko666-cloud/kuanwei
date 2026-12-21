use crate::error::{KwError, KwResult};
use crate::fixed::Fixed;
use crate::model::{
    apply_scrap, is_effective, AlternateItem, BomEdge, ExplodeOpts, InventoryItem, ScrapMode,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Serialize)]
pub struct ValidationReport {
    pub valid: bool,
    pub edge_count: usize,
    pub node_count: usize,
    pub root_items: Vec<String>,
    pub leaf_items: Vec<String>,
    pub cycles: Vec<Vec<String>>,
    pub duplicate_edges: Vec<(String, String)>,
    pub invalid_edges: Vec<String>,
}

/// Validate BOM edges for negative/zero qty, invalid scrap, duplicate parent->child edges, and cycles (DFS exact cycle path).
pub fn validate_bom(edges: &[BomEdge]) -> KwResult<ValidationReport> {
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut parents: BTreeSet<String> = BTreeSet::new();
    let mut children: BTreeSet<String> = BTreeSet::new();
    let mut nodes: BTreeSet<String> = BTreeSet::new();
    let mut seen_pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut invalid_edges: Vec<String> = Vec::new();

    for (idx, e) in edges.iter().enumerate() {
        if e.parent.trim().is_empty() || e.child.trim().is_empty() {
            invalid_edges.push(format!("edge[{}]: empty parent or child", idx));
            continue;
        }
        if e.qty <= Fixed::ZERO {
            invalid_edges.push(format!(
                "edge[{}] {}->{}: qty must be > 0, got {}",
                idx, e.parent, e.child, e.qty
            ));
        }
        if e.scrap_rate.is_negative() || e.scrap_rate >= Fixed::ONE {
            invalid_edges.push(format!(
                "edge[{}] {}->{}: scrap_rate must be in [0, 1), got {}",
                idx, e.parent, e.child, e.scrap_rate
            ));
        }
        if let Some(ref f) = e.eff_from {
            if let Err(err) = crate::model::validate_date_str(f) {
                invalid_edges.push(format!("edge[{}] {}->{}: {}", idx, e.parent, e.child, err));
            }
        }
        if let Some(ref t) = e.eff_to {
            if let Err(err) = crate::model::validate_date_str(t) {
                invalid_edges.push(format!("edge[{}] {}->{}: {}", idx, e.parent, e.child, err));
            }
        }
        if let (Some(f), Some(t)) = (&e.eff_from, &e.eff_to) {
            if f > t {
                invalid_edges.push(format!(
                    "edge[{}] {}->{}: eff_from ({}) > eff_to ({})",
                    idx, e.parent, e.child, f, t
                ));
            }
        }
        *seen_pairs
            .entry((e.parent.clone(), e.child.clone()))
            .or_insert(0) += 1;
        adj.entry(e.parent.clone()).or_default().push(e.child.clone());
        parents.insert(e.parent.clone());
        children.insert(e.child.clone());
        nodes.insert(e.parent.clone());
        nodes.insert(e.child.clone());
    }

    let duplicate_edges: Vec<(String, String)> = seen_pairs
        .into_iter()
        .filter(|(_, cnt)| *cnt > 1)
        .map(|(k, _)| k)
        .collect();

    // DFS cycle detection returning deterministic exact cycle paths.
    let mut color: BTreeMap<String, u8> = BTreeMap::new(); // 0=unvisited, 1=visiting, 2=done
    let mut stack: Vec<String> = Vec::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();
    let mut cycle_keys: BTreeSet<String> = BTreeSet::new();

    fn dfs(
        u: &str,
        adj: &BTreeMap<String, Vec<String>>,
        color: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
        cycles: &mut Vec<Vec<String>>,
        cycle_keys: &mut BTreeSet<String>,
    ) {
        color.insert(u.to_string(), 1);
        stack.push(u.to_string());
        if let Some(neighbors) = adj.get(u) {
            for v in neighbors {
                let c = *color.get(v).unwrap_or(&0);
                if c == 1 {
                    if let Some(pos) = stack.iter().position(|x| x == v) {
                        let mut cyc = stack[pos..].to_vec();
                        cyc.push(v.clone());
                        let key = cyc.join("->");
                        if cycle_keys.insert(key) {
                            cycles.push(cyc);
                        }
                    }
                } else if c == 0 {
                    dfs(v, adj, color, stack, cycles, cycle_keys);
                }
            }
        }
        stack.pop();
        color.insert(u.to_string(), 2);
    }

    for n in &nodes {
        if *color.get(n).unwrap_or(&0) == 0 {
            dfs(n, &adj, &mut color, &mut stack, &mut cycles, &mut cycle_keys);
        }
    }

    let root_items: Vec<String> = nodes.difference(&children).cloned().collect();
    let leaf_items: Vec<String> = nodes.difference(&parents).cloned().collect();
    let valid = cycles.is_empty() && duplicate_edges.is_empty() && invalid_edges.is_empty();

    Ok(ValidationReport {
        valid,
        edge_count: edges.len(),
        node_count: nodes.len(),
        root_items,
        leaf_items,
        cycles,
        duplicate_edges,
        invalid_edges,
    })
}

/// Ensure BOM edges are strictly valid & acyclic; return SQLSTATE 22023-ready error otherwise.
pub fn ensure_valid_bom(edges: &[BomEdge]) -> KwResult<()> {
    let report = validate_bom(edges)?;
    if !report.invalid_edges.is_empty() {
        return Err(KwError::new(format!(
            "invalid BOM edge(s): {}",
            report.invalid_edges.join("; ")
        )));
    }
    if !report.cycles.is_empty() {
        let cyc_str = report
            .cycles
            .iter()
            .map(|c| c.join(" -> "))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(KwError::new(format!("BOM cycle detected: {}", cyc_str)));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct LowLevelCodeResult {
    pub max_llc: usize,
    pub codes: BTreeMap<String, usize>,
    pub order: Vec<String>,
}

/// Kahn topological sort computing MRP Low-Level Code: LLC(root) = 0, LLC(child) = max(LLC(parent) + 1).
pub fn low_level_codes(edges: &[BomEdge]) -> KwResult<LowLevelCodeResult> {
    ensure_valid_bom(edges)?;

    let mut nodes: BTreeSet<String> = BTreeSet::new();
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut indeg: BTreeMap<String, usize> = BTreeMap::new();

    for e in edges {
        nodes.insert(e.parent.clone());
        nodes.insert(e.child.clone());
        adj.entry(e.parent.clone()).or_default().push(e.child.clone());
        *indeg.entry(e.child.clone()).or_insert(0) += 1;
        indeg.entry(e.parent.clone()).or_insert(0);
    }

    let mut queue: VecDeque<String> = VecDeque::new();
    let mut llc: BTreeMap<String, usize> = BTreeMap::new();

    for n in &nodes {
        if *indeg.get(n).unwrap_or(&0) == 0 {
            queue.push_back(n.clone());
            llc.insert(n.clone(), 0);
        }
    }

    let mut topo: Vec<String> = Vec::new();
    while let Some(u) = queue.pop_front() {
        topo.push(u.clone());
        let u_llc = *llc.get(&u).unwrap_or(&0);
        if let Some(neighbors) = adj.get(&u) {
            for v in neighbors {
                let next_llc = u_llc + 1;
                let entry = llc.entry(v.clone()).or_insert(0);
                if next_llc > *entry {
                    *entry = next_llc;
                }
                if let Some(d) = indeg.get_mut(v) {
                    *d -= 1;
                    if *d == 0 {
                        queue.push_back(v.clone());
                    }
                }
            }
        }
    }

    if topo.len() != nodes.len() {
        return Err(KwError::new("BOM cycle detected during low-level code computation"));
    }

    // Sort order deterministically by (llc ASC, item ASC)
    let mut order: Vec<String> = nodes.into_iter().collect();
    order.sort_by(|a, b| {
        let la = llc.get(a).copied().unwrap_or(0);
        let lb = llc.get(b).copied().unwrap_or(0);
        la.cmp(&lb).then_with(|| a.cmp(b))
    });
    let max_llc = llc.values().copied().max().unwrap_or(0);

    Ok(LowLevelCodeResult {
        max_llc,
        codes: llc,
        order,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplosionLine {
    pub level: usize,
    pub parent: String,
    pub item: String,
    pub qty_per_parent: Fixed,
    pub scrap_rate: Fixed,
    pub extended_qty: Fixed,
    pub is_phantom: bool,
    pub is_leaf: bool,
    pub path: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplosionResult {
    pub root: String,
    pub root_qty: Fixed,
    pub as_of: Option<String>,
    pub scrap_mode: ScrapMode,
    pub line_count: usize,
    pub lines: Vec<ExplosionLine>,
}

/// Indented multi-level BOM explosion with effectivity dates, scrap modes, and phantom assembly pass-through.
pub fn explode_bom(
    edges: &[BomEdge],
    root: &str,
    qty: Fixed,
    as_of: Option<&str>,
    opts: &ExplodeOpts,
) -> KwResult<ExplosionResult> {
    if root.trim().is_empty() {
        return Err(KwError::new("root item cannot be empty"));
    }
    if qty <= Fixed::ZERO {
        return Err(KwError::new(format!("root qty must be > 0, got {}", qty)));
    }
    ensure_valid_bom(edges)?;

    let mut adj: BTreeMap<String, Vec<&BomEdge>> = BTreeMap::new();
    for e in edges {
        if is_effective(e, as_of)? {
            adj.entry(e.parent.clone()).or_default().push(e);
        }
    }
    for list in adj.values_mut() {
        list.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.child.cmp(&b.child)));
    }

    let mut lines: Vec<ExplosionLine> = Vec::new();
    let mut path: Vec<String> = vec![root.to_string()];

    #[allow(clippy::too_many_arguments)]
    fn walk(
        parent: &str,
        effective_parent: &str,
        parent_qty: Fixed,
        level: usize,
        adj: &BTreeMap<String, Vec<&BomEdge>>,
        opts: &ExplodeOpts,
        path: &mut Vec<String>,
        lines: &mut Vec<ExplosionLine>,
    ) -> KwResult<()> {
        if level > opts.max_depth {
            return Err(KwError::new(format!(
                "BOM explosion exceeded max_depth ({})",
                opts.max_depth
            )));
        }
        let Some(children) = adj.get(parent) else {
            return Ok(());
        };
        for e in children {
            let base_ext = parent_qty.checked_mul(e.qty)?;
            let ext_qty = apply_scrap(base_ext, e.scrap_rate, opts.scrap_mode)?;
            let is_leaf = !adj.contains_key(&e.child);
            path.push(e.child.clone());

            if e.is_phantom && !opts.include_phantoms {
                // Pass-through phantom: do not emit phantom line; expand its children at same effective level & parent
                walk(
                    &e.child,
                    effective_parent,
                    ext_qty,
                    level,
                    adj,
                    opts,
                    path,
                    lines,
                )?;
            } else {
                lines.push(ExplosionLine {
                    level,
                    parent: effective_parent.to_string(),
                    item: e.child.clone(),
                    qty_per_parent: e.qty,
                    scrap_rate: e.scrap_rate,
                    extended_qty: ext_qty,
                    is_phantom: e.is_phantom,
                    is_leaf,
                    path: path.clone(),
                });
                walk(&e.child, &e.child, ext_qty, level + 1, adj, opts, path, lines)?;
            }
            path.pop();
        }
        Ok(())
    }

    walk(root, root, qty, 1, &adj, opts, &mut path, &mut lines)?;

    Ok(ExplosionResult {
        root: root.to_string(),
        root_qty: qty,
        as_of: as_of.map(|s| s.to_string()),
        scrap_mode: opts.scrap_mode,
        line_count: lines.len(),
        lines,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SummarizedItem {
    pub item: String,
    pub total_qty: Fixed,
    pub is_leaf: bool,
    pub occurrence_count: usize,
    pub min_level: usize,
    pub max_level: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SummarizedBomResult {
    pub root: String,
    pub root_qty: Fixed,
    pub as_of: Option<String>,
    pub scrap_mode: ScrapMode,
    pub leaf_count: usize,
    pub total_item_count: usize,
    pub items: Vec<SummarizedItem>,
}

/// Summarized flat BOM aggregating total required quantities across all paths.
pub fn summarize_bom(
    edges: &[BomEdge],
    root: &str,
    qty: Fixed,
    as_of: Option<&str>,
    opts: &ExplodeOpts,
) -> KwResult<SummarizedBomResult> {
    let exploded = explode_bom(edges, root, qty, as_of, opts)?;
    let mut agg: BTreeMap<String, SummarizedItem> = BTreeMap::new();

    for line in &exploded.lines {
        let entry = agg.entry(line.item.clone()).or_insert(SummarizedItem {
            item: line.item.clone(),
            total_qty: Fixed::ZERO,
            is_leaf: line.is_leaf,
            occurrence_count: 0,
            min_level: line.level,
            max_level: line.level,
        });
        entry.total_qty = entry.total_qty.checked_add(line.extended_qty)?;
        entry.occurrence_count += 1;
        entry.min_level = entry.min_level.min(line.level);
        entry.max_level = entry.max_level.max(line.level);
    }

    let items: Vec<SummarizedItem> = agg.into_values().collect();
    let leaf_count = items.iter().filter(|i| i.is_leaf).count();
    let total_item_count = items.len();

    Ok(SummarizedBomResult {
        root: root.to_string(),
        root_qty: qty,
        as_of: as_of.map(|s| s.to_string()),
        scrap_mode: opts.scrap_mode,
        leaf_count,
        total_item_count,
        items,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct WhereUsedEntry {
    pub item: String,
    pub level: usize,
    pub is_top_sku: bool,
    pub cumulative_qty_per_unit: Fixed,
    pub path: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhereUsedResult {
    pub component: String,
    pub as_of: Option<String>,
    pub direct_parents: Vec<String>,
    pub affected_top_skus: Vec<String>,
    pub usages: Vec<WhereUsedEntry>,
}

/// Bottom-up single-level & multi-level reverse explosion (Where-Used).
pub fn where_used(
    edges: &[BomEdge],
    component: &str,
    as_of: Option<&str>,
    opts: &ExplodeOpts,
) -> KwResult<WhereUsedResult> {
    if component.trim().is_empty() {
        return Err(KwError::new("component cannot be empty"));
    }
    ensure_valid_bom(edges)?;

    let mut rev: BTreeMap<String, Vec<&BomEdge>> = BTreeMap::new();
    let mut children_set: BTreeSet<String> = BTreeSet::new();
    for e in edges {
        if is_effective(e, as_of)? {
            rev.entry(e.child.clone()).or_default().push(e);
            children_set.insert(e.child.clone());
        }
    }
    for list in rev.values_mut() {
        list.sort_by(|a, b| a.parent.cmp(&b.parent));
    }

    let direct_parents: Vec<String> = rev
        .get(component)
        .map(|v| v.iter().map(|e| e.parent.clone()).collect())
        .unwrap_or_default();

    let mut usages: Vec<WhereUsedEntry> = Vec::new();
    let mut top_skus: BTreeSet<String> = BTreeSet::new();
    let mut path: Vec<String> = vec![component.to_string()];

    #[allow(clippy::too_many_arguments)]
    fn walk_up(
        cur: &str,
        cum_qty: Fixed,
        level: usize,
        rev: &BTreeMap<String, Vec<&BomEdge>>,
        children_set: &BTreeSet<String>,
        opts: &ExplodeOpts,
        path: &mut Vec<String>,
        usages: &mut Vec<WhereUsedEntry>,
        top_skus: &mut BTreeSet<String>,
    ) -> KwResult<()> {
        if level > opts.max_depth {
            return Err(KwError::new("where_used exceeded max_depth"));
        }
        let Some(parents) = rev.get(cur) else {
            return Ok(());
        };
        for e in parents {
            let step = apply_scrap(e.qty, e.scrap_rate, opts.scrap_mode)?;
            let next_qty = cum_qty.checked_mul(step)?;
            let is_top = !children_set.contains(&e.parent);
            path.push(e.parent.clone());
            if is_top {
                top_skus.insert(e.parent.clone());
            }
            usages.push(WhereUsedEntry {
                item: e.parent.clone(),
                level,
                is_top_sku: is_top,
                cumulative_qty_per_unit: next_qty,
                path: path.clone(),
            });
            walk_up(
                &e.parent,
                next_qty,
                level + 1,
                rev,
                children_set,
                opts,
                path,
                usages,
                top_skus,
            )?;
            path.pop();
        }
        Ok(())
    }

    walk_up(
        component,
        Fixed::ONE,
        1,
        &rev,
        &children_set,
        opts,
        &mut path,
        &mut usages,
        &mut top_skus,
    )?;

    Ok(WhereUsedResult {
        component: component.to_string(),
        as_of: as_of.map(|s| s.to_string()),
        direct_parents,
        affected_top_skus: top_skus.into_iter().collect(),
        usages,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct EdgeChange {
    pub parent: String,
    pub child: String,
    pub change_type: String,
    pub old_qty: Option<Fixed>,
    pub new_qty: Option<Fixed>,
    pub old_scrap_rate: Option<Fixed>,
    pub new_scrap_rate: Option<Fixed>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LeafDelta {
    pub item: String,
    pub old_qty: Fixed,
    pub new_qty: Fixed,
    pub delta_qty: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct BomDiffResult {
    pub root: String,
    pub as_of: Option<String>,
    pub has_changes: bool,
    pub added_count: usize,
    pub removed_count: usize,
    pub modified_count: usize,
    pub edge_changes: Vec<EdgeChange>,
    pub leaf_deltas: Vec<LeafDelta>,
}

/// ECN engineering change comparison between old and new BOM versions for a root SKU.
pub fn bom_diff(
    old_edges: &[BomEdge],
    new_edges: &[BomEdge],
    root: &str,
    as_of: Option<&str>,
) -> KwResult<BomDiffResult> {
    ensure_valid_bom(old_edges)?;
    ensure_valid_bom(new_edges)?;

    let opts = ExplodeOpts {
        scrap_mode: ScrapMode::Additive,
        include_phantoms: true,
        max_depth: 64,
    };

    // Collect reachable edges under root for both versions
    let old_exp = explode_bom(old_edges, root, Fixed::ONE, as_of, &opts)?;
    let new_exp = explode_bom(new_edges, root, Fixed::ONE, as_of, &opts)?;

    let mut old_map: BTreeMap<(String, String), (Fixed, Fixed)> = BTreeMap::new();
    for l in &old_exp.lines {
        old_map.insert((l.parent.clone(), l.item.clone()), (l.qty_per_parent, l.scrap_rate));
    }
    let mut new_map: BTreeMap<(String, String), (Fixed, Fixed)> = BTreeMap::new();
    for l in &new_exp.lines {
        new_map.insert((l.parent.clone(), l.item.clone()), (l.qty_per_parent, l.scrap_rate));
    }

    let mut keys: BTreeSet<(String, String)> = BTreeSet::new();
    keys.extend(old_map.keys().cloned());
    keys.extend(new_map.keys().cloned());

    let mut edge_changes: Vec<EdgeChange> = Vec::new();
    let mut added_count = 0usize;
    let mut removed_count = 0usize;
    let mut modified_count = 0usize;

    for (p, c) in keys {
        match (old_map.get(&(p.clone(), c.clone())), new_map.get(&(p.clone(), c.clone()))) {
            (None, Some(&(nq, ns))) => {
                added_count += 1;
                edge_changes.push(EdgeChange {
                    parent: p,
                    child: c,
                    change_type: "added".to_string(),
                    old_qty: None,
                    new_qty: Some(nq),
                    old_scrap_rate: None,
                    new_scrap_rate: Some(ns),
                });
            }
            (Some(&(oq, os)), None) => {
                removed_count += 1;
                edge_changes.push(EdgeChange {
                    parent: p,
                    child: c,
                    change_type: "removed".to_string(),
                    old_qty: Some(oq),
                    new_qty: None,
                    old_scrap_rate: Some(os),
                    new_scrap_rate: None,
                });
            }
            (Some(&(oq, os)), Some(&(nq, ns))) if oq != nq || os != ns => {
                modified_count += 1;
                let change_type = if oq != nq && os != ns {
                    "qty_and_scrap_changed"
                } else if oq != nq {
                    "qty_changed"
                } else {
                    "scrap_changed"
                };
                edge_changes.push(EdgeChange {
                    parent: p,
                    child: c,
                    change_type: change_type.to_string(),
                    old_qty: Some(oq),
                    new_qty: Some(nq),
                    old_scrap_rate: Some(os),
                    new_scrap_rate: Some(ns),
                });
            }
            _ => {}
        }
    }

    // Net leaf deltas (with phantom pass-through)
    let sum_opts = ExplodeOpts::default();
    let old_sum = summarize_bom(old_edges, root, Fixed::ONE, as_of, &sum_opts)?;
    let new_sum = summarize_bom(new_edges, root, Fixed::ONE, as_of, &sum_opts)?;

    let mut old_leaves: BTreeMap<String, Fixed> = BTreeMap::new();
    for i in old_sum.items.into_iter().filter(|x| x.is_leaf) {
        old_leaves.insert(i.item, i.total_qty);
    }
    let mut new_leaves: BTreeMap<String, Fixed> = BTreeMap::new();
    for i in new_sum.items.into_iter().filter(|x| x.is_leaf) {
        new_leaves.insert(i.item, i.total_qty);
    }

    let mut leaf_keys: BTreeSet<String> = BTreeSet::new();
    leaf_keys.extend(old_leaves.keys().cloned());
    leaf_keys.extend(new_leaves.keys().cloned());

    let mut leaf_deltas: Vec<LeafDelta> = Vec::new();
    for item in leaf_keys {
        let oq = old_leaves.get(&item).copied().unwrap_or(Fixed::ZERO);
        let nq = new_leaves.get(&item).copied().unwrap_or(Fixed::ZERO);
        let delta = nq.checked_sub(oq)?;
        if !delta.is_zero() {
            leaf_deltas.push(LeafDelta {
                item,
                old_qty: oq,
                new_qty: nq,
                delta_qty: delta,
            });
        }
    }

    let has_changes = !edge_changes.is_empty() || !leaf_deltas.is_empty();

    Ok(BomDiffResult {
        root: root.to_string(),
        as_of: as_of.map(|s| s.to_string()),
        has_changes,
        added_count,
        removed_count,
        modified_count,
        edge_changes,
        leaf_deltas,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SubstituteAllocation {
    pub substitute: String,
    pub priority: i32,
    pub conversion_ratio: Fixed,
    pub substitute_qty_consumed: Fixed,
    pub primary_equivalent_covered: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComponentAllocation {
    pub primary: String,
    pub required_qty: Fixed,
    pub primary_consumed: Fixed,
    pub substitutes_used: Vec<SubstituteAllocation>,
    pub remaining_shortage: Fixed,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlternateSubstituteResult {
    pub root: String,
    pub root_qty: Fixed,
    pub as_of: Option<String>,
    pub fully_covered: bool,
    pub allocations: Vec<ComponentAllocation>,
}

/// Priority-ordered alternate/substitute component allocation when primary component is short.
pub fn alternate_substitute(
    edges: &[BomEdge],
    inventory: &[InventoryItem],
    alternates: &[AlternateItem],
    root: &str,
    qty: Fixed,
    as_of: Option<&str>,
) -> KwResult<AlternateSubstituteResult> {
    let sum = summarize_bom(edges, root, qty, as_of, &ExplodeOpts::default())?;

    let mut avail: BTreeMap<String, Fixed> = BTreeMap::new();
    for inv in inventory {
        if inv.on_hand.is_negative() {
            return Err(KwError::new(format!(
                "inventory on_hand cannot be negative for {}",
                inv.item
            )));
        }
        *avail.entry(inv.item.clone()).or_insert(Fixed::ZERO) =
            avail.get(&inv.item).copied().unwrap_or(Fixed::ZERO).checked_add(inv.on_hand)?;
    }

    let mut alt_map: BTreeMap<String, Vec<&AlternateItem>> = BTreeMap::new();
    for a in alternates {
        if a.conversion_ratio <= Fixed::ZERO {
            return Err(KwError::new(format!(
                "alternate conversion_ratio must be > 0 for {} -> {}",
                a.primary, a.substitute
            )));
        }
        alt_map.entry(a.primary.clone()).or_default().push(a);
    }
    for v in alt_map.values_mut() {
        v.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.substitute.cmp(&b.substitute)));
    }

    let mut allocations: Vec<ComponentAllocation> = Vec::new();
    let mut fully_covered = true;

    for item in sum.items.into_iter().filter(|x| x.is_leaf) {
        let req = item.total_qty;
        let prim_avail = avail.get(&item.item).copied().unwrap_or(Fixed::ZERO);
        let prim_used = req.min(prim_avail);
        avail.insert(item.item.clone(), prim_avail.checked_sub(prim_used)?);

        let mut remaining = req.checked_sub(prim_used)?;
        let mut subs_used: Vec<SubstituteAllocation> = Vec::new();

        if remaining > Fixed::ZERO {
            if let Some(subs) = alt_map.get(&item.item) {
                for sub in subs {
                    if remaining <= Fixed::ZERO {
                        break;
                    }
                    let sub_avail = avail.get(&sub.substitute).copied().unwrap_or(Fixed::ZERO);
                    if sub_avail <= Fixed::ZERO {
                        continue;
                    }
                    // conversion_ratio = units of substitute needed per 1 unit of primary
                    let sub_needed = remaining.checked_mul(sub.conversion_ratio)?;
                    let sub_consumed = sub_needed.min(sub_avail);
                    let prim_covered = sub_consumed.checked_div(sub.conversion_ratio)?.min(remaining);
                    avail.insert(sub.substitute.clone(), sub_avail.checked_sub(sub_consumed)?);
                    remaining = remaining.checked_sub(prim_covered)?;

                    subs_used.push(SubstituteAllocation {
                        substitute: sub.substitute.clone(),
                        priority: sub.priority,
                        conversion_ratio: sub.conversion_ratio,
                        substitute_qty_consumed: sub_consumed,
                        primary_equivalent_covered: prim_covered,
                    });
                }
            }
        }

        if remaining > Fixed::ZERO {
            fully_covered = false;
        }

        allocations.push(ComponentAllocation {
            primary: item.item,
            required_qty: req,
            primary_consumed: prim_used,
            substitutes_used: subs_used,
            remaining_shortage: remaining,
        });
    }

    Ok(AlternateSubstituteResult {
        root: root.to_string(),
        root_qty: qty,
        as_of: as_of.map(|s| s.to_string()),
        fully_covered,
        allocations,
    })
}
