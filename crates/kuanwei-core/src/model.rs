use crate::error::{KwError, KwResult};
use crate::fixed::Fixed;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BomEdge {
    pub parent: String,
    pub child: String,
    pub qty: Fixed,
    #[serde(default)]
    pub scrap_rate: Fixed,
    #[serde(default)]
    pub eff_from: Option<String>,
    #[serde(default)]
    pub eff_to: Option<String>,
    #[serde(default)]
    pub is_phantom: bool,
    #[serde(default)]
    pub uom: Option<String>,
    #[serde(default)]
    pub seq: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScrapMode {
    #[default]
    Additive,
    Yield,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplodeOpts {
    #[serde(default)]
    pub scrap_mode: ScrapMode,
    #[serde(default)]
    pub include_phantoms: bool,
    #[serde(default = "default_max_depth")]
    pub max_depth: usize,
}

fn default_max_depth() -> usize {
    64
}

impl Default for ExplodeOpts {
    fn default() -> Self {
        Self {
            scrap_mode: ScrapMode::Additive,
            include_phantoms: false,
            max_depth: default_max_depth(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemCost {
    pub item: String,
    #[serde(default)]
    pub material: Fixed,
    #[serde(default)]
    pub labor: Fixed,
    #[serde(default)]
    pub overhead: Fixed,
    #[serde(default)]
    pub subcontract: Fixed,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub commodity: Option<String>,
    #[serde(default)]
    pub list_price: Option<Fixed>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingOp {
    pub item: String,
    pub work_center: String,
    #[serde(default)]
    pub setup_hours: Fixed,
    #[serde(default)]
    pub run_hours_per_unit: Fixed,
    #[serde(default)]
    pub labor_rate: Fixed,
    #[serde(default)]
    pub overhead_rate: Fixed,
    #[serde(default)]
    pub subcontract_cost: Fixed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostShock {
    /// "item" | "commodity" | "currency"
    pub target_type: String,
    pub target: String,
    #[serde(default)]
    pub pct_change: Option<Fixed>,
    #[serde(default)]
    pub abs_change: Option<Fixed>,
    /// "material" | "labor" | "overhead" | "subcontract" | "all"
    #[serde(default = "default_bucket_material")]
    pub bucket: String,
}

fn default_bucket_material() -> String {
    "material".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MrpDemand {
    pub item: String,
    pub period: String,
    pub qty: Fixed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledReceipt {
    pub period: String,
    pub qty: Fixed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventoryItem {
    pub item: String,
    #[serde(default)]
    pub on_hand: Fixed,
    #[serde(default)]
    pub safety_stock: Fixed,
    #[serde(default)]
    pub scheduled_receipts: Vec<ScheduledReceipt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeadTimeItem {
    pub item: String,
    #[serde(default)]
    pub lead_time_periods: usize,
    #[serde(default = "default_order_type")]
    pub order_type: String,
}

fn default_order_type() -> String {
    "PO".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LotRule {
    pub item: String,
    /// "L4L" | "FOQ" | "MOQ"
    #[serde(default = "default_lot_policy")]
    pub policy: String,
    #[serde(default)]
    pub fixed_qty: Option<Fixed>,
    #[serde(default)]
    pub min_qty: Option<Fixed>,
    #[serde(default)]
    pub multiple: Option<Fixed>,
}

fn default_lot_policy() -> String {
    "L4L".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MrpOpts {
    pub periods: Vec<String>,
    #[serde(default)]
    pub as_of: Option<String>,
    #[serde(default)]
    pub scrap_mode: ScrapMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedOrder {
    pub item: String,
    pub order_type: String,
    pub release_period: String,
    pub due_period: String,
    pub qty: Fixed,
    pub past_due: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkCenterCalendar {
    pub work_center: String,
    pub period: String,
    pub available_hours: Fixed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActualConsumption {
    pub item: String,
    pub actual_qty: Fixed,
    pub actual_unit_cost: Fixed,
    #[serde(default)]
    pub actual_labor_hours: Option<Fixed>,
    #[serde(default)]
    pub actual_labor_rate: Option<Fixed>,
    #[serde(default)]
    pub actual_overhead_rate: Option<Fixed>,
    #[serde(default)]
    pub std_labor_hours_per_unit: Option<Fixed>,
    #[serde(default)]
    pub std_labor_rate: Option<Fixed>,
    #[serde(default)]
    pub std_overhead_rate: Option<Fixed>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActualOutput {
    pub root: String,
    pub good_qty: Fixed,
    #[serde(default)]
    pub scrap_qty: Fixed,
    #[serde(default)]
    pub as_of: Option<String>,
    #[serde(default)]
    pub scrap_mode: ScrapMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlternateItem {
    pub primary: String,
    pub substitute: String,
    pub priority: i32,
    #[serde(default = "default_one")]
    pub conversion_ratio: Fixed,
}

fn default_one() -> Fixed {
    Fixed::ONE
}

/// Validate ISO YYYY-MM-DD date string strictly.
pub fn validate_date_str(d: &str) -> KwResult<()> {
    let bytes = d.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(KwError::new(format!("invalid ISO date (expected YYYY-MM-DD): {}", d)));
    }
    let y: i32 = d[0..4]
        .parse()
        .map_err(|_| KwError::new(format!("invalid year in date: {}", d)))?;
    let m: u32 = d[5..7]
        .parse()
        .map_err(|_| KwError::new(format!("invalid month in date: {}", d)))?;
    let day: u32 = d[8..10]
        .parse()
        .map_err(|_| KwError::new(format!("invalid day in date: {}", d)))?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || !(1900..=9999).contains(&y) {
        return Err(KwError::new(format!("out-of-range ISO date: {}", d)));
    }
    Ok(())
}

/// Check if edge is effective on `as_of` (inclusive on both eff_from and eff_to).
pub fn is_effective(edge: &BomEdge, as_of: Option<&str>) -> KwResult<bool> {
    if let Some(ref f) = edge.eff_from {
        validate_date_str(f)?;
    }
    if let Some(ref t) = edge.eff_to {
        validate_date_str(t)?;
    }
    let Some(date) = as_of else {
        return Ok(true);
    };
    validate_date_str(date)?;
    if let Some(ref f) = edge.eff_from {
        if date < f.as_str() {
            return Ok(false);
        }
    }
    if let Some(ref t) = edge.eff_to {
        if date > t.as_str() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Apply scrap adjustment to a base quantity under either Additive or Yield mode.
pub fn apply_scrap(base_qty: Fixed, scrap_rate: Fixed, mode: ScrapMode) -> KwResult<Fixed> {
    if scrap_rate.is_negative() {
        return Err(KwError::new(format!(
            "scrap_rate cannot be negative: {}",
            scrap_rate
        )));
    }
    match mode {
        ScrapMode::Additive => {
            let factor = Fixed::ONE.checked_add(scrap_rate)?;
            base_qty.checked_mul(factor)
        }
        ScrapMode::Yield => {
            if scrap_rate >= Fixed::ONE {
                return Err(KwError::new(format!(
                    "scrap_rate must be < 1.0 in yield mode, got {}",
                    scrap_rate
                )));
            }
            let denom = Fixed::ONE.checked_sub(scrap_rate)?;
            base_qty.checked_div(denom)
        }
    }
}
