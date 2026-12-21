use clap::{Parser, Subcommand};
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
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::process;

#[derive(Parser)]
#[command(
    name = "kuanwei",
    version = VERSION,
    about = "Broad-tailed Swallowtail (kuanwei) — pure-Rust multi-level BOM, standard cost rollup, MRP netting & manufacturing variance CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Print kuanwei version
    Version,
    /// Validate BOM edges for cycles, duplicates, and invalid quantities/scrap
    Validate {
        #[arg(long)]
        bom: String,
    },
    /// Compute MRP Low-Level Codes via Kahn topological sort
    Llc {
        #[arg(long)]
        bom: String,
    },
    /// Indented multi-level BOM explosion
    Explode {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        root: String,
        #[arg(long, default_value = "1")]
        qty: String,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value = "{}")]
        opts: String,
    },
    /// Summarized flat BOM aggregation
    Summarize {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        root: String,
        #[arg(long, default_value = "1")]
        qty: String,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value = "{}")]
        opts: String,
    },
    /// Reverse bottom-up Where-Used tracking
    WhereUsed {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        component: String,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value = "{}")]
        opts: String,
    },
    /// ECN comparison between old and new BOM versions
    Diff {
        #[arg(long)]
        bom_old: String,
        #[arg(long)]
        bom_new: String,
        #[arg(long)]
        root: String,
        #[arg(long)]
        as_of: Option<String>,
    },
    /// Bottom-up 4-bucket standard cost rollup
    Rollup {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        costs: String,
        #[arg(long, default_value = "[]")]
        routing: String,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value = "{}")]
        opts: String,
    },
    /// What-If price/FX shock sensitivity analysis
    Shock {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        costs: String,
        #[arg(long, default_value = "[]")]
        routing: String,
        #[arg(long)]
        shocks: String,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long, default_value = "{}")]
        opts: String,
    },
    /// Time-phased MRP netting with L4L/FOQ/MOQ+multiple & lead-time offset
    Mrp {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        demand: String,
        #[arg(long, default_value = "[]")]
        inventory: String,
        #[arg(long, default_value = "[]")]
        lead_times: String,
        #[arg(long, default_value = "[]")]
        lot_rules: String,
        #[arg(long)]
        opts: String,
    },
    /// Rough-Cut Capacity Planning (RCCP)
    Capacity {
        #[arg(long)]
        planned_orders: String,
        #[arg(long)]
        routing: String,
        #[arg(long)]
        calendars: String,
    },
    /// Exact PPV / Usage / Yield / Routing manufacturing variance decomposition
    Variance {
        #[arg(long)]
        std_bom: String,
        #[arg(long)]
        std_costs: String,
        #[arg(long)]
        actual_consumption: String,
        #[arg(long)]
        actual_output: String,
    },
    /// Priority-ordered alternate/substitute component allocation
    Substitute {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        inventory: String,
        #[arg(long)]
        alternates: String,
        #[arg(long)]
        root: String,
        #[arg(long, default_value = "1")]
        qty: String,
        #[arg(long)]
        as_of: Option<String>,
    },
    /// Audit-ready cost & structure breakdown with top cost drivers
    Explain {
        #[arg(long)]
        bom: String,
        #[arg(long)]
        costs: String,
        #[arg(long, default_value = "[]")]
        routing: String,
        #[arg(long)]
        root: String,
        #[arg(long)]
        as_of: Option<String>,
    },
}

fn load_json<T: DeserializeOwned>(arg: &str) -> Result<T, String> {
    let raw = if let Some(path) = arg.strip_prefix('@') {
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {}", path, e))?
    } else {
        arg.to_string()
    };
    serde_json::from_str(&raw).map_err(|e| format!("invalid JSON: {}", e))
}

fn print_json<T: Serialize>(res: Result<T, String>) {
    match res {
        Ok(v) => match serde_json::to_string(&v) {
            Ok(s) => println!("{}", s),
            Err(e) => {
                eprintln!("serialization error: {}", e);
                process::exit(1);
            }
        },
        Err(e) => {
            eprintln!("error: {}", e);
            process::exit(1);
        }
    }
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::Version => println!("{}", VERSION),
        Commands::Validate { bom } => {
            let r = load_json::<Vec<BomEdge>>(&bom)
                .and_then(|e| validate_bom(&e).map_err(|x| x.to_string()));
            print_json(r);
        }
        Commands::Llc { bom } => {
            let r = load_json::<Vec<BomEdge>>(&bom)
                .and_then(|e| low_level_codes(&e).map_err(|x| x.to_string()));
            print_json(r);
        }
        Commands::Explode { bom, root, qty, as_of, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let q = Fixed::parse_str(&qty).map_err(|x| x.to_string())?;
                let o: ExplodeOpts = load_json(&opts)?;
                explode_bom(&e, &root, q, as_of.as_deref(), &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Summarize { bom, root, qty, as_of, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let q = Fixed::parse_str(&qty).map_err(|x| x.to_string())?;
                let o: ExplodeOpts = load_json(&opts)?;
                summarize_bom(&e, &root, q, as_of.as_deref(), &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::WhereUsed { bom, component, as_of, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let o: ExplodeOpts = load_json(&opts)?;
                where_used(&e, &component, as_of.as_deref(), &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Diff { bom_old, bom_new, root, as_of } => {
            let r = (|| -> Result<_, String> {
                let old_e: Vec<BomEdge> = load_json(&bom_old)?;
                let new_e: Vec<BomEdge> = load_json(&bom_new)?;
                bom_diff(&old_e, &new_e, &root, as_of.as_deref()).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Rollup { bom, costs, routing, as_of, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let c: Vec<ItemCost> = load_json(&costs)?;
                let rt: Vec<RoutingOp> = load_json(&routing)?;
                let o: ExplodeOpts = load_json(&opts)?;
                cost_rollup(&e, &c, &rt, as_of.as_deref(), &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Shock { bom, costs, routing, shocks, as_of, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let c: Vec<ItemCost> = load_json(&costs)?;
                let rt: Vec<RoutingOp> = load_json(&routing)?;
                let sh: Vec<CostShock> = load_json(&shocks)?;
                let o: ExplodeOpts = load_json(&opts)?;
                cost_shock(&e, &c, &rt, &sh, as_of.as_deref(), &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Mrp { bom, demand, inventory, lead_times, lot_rules, opts } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let dem: Vec<MrpDemand> = load_json(&demand)?;
                let inv: Vec<InventoryItem> = load_json(&inventory)?;
                let lts: Vec<LeadTimeItem> = load_json(&lead_times)?;
                let rules: Vec<LotRule> = load_json(&lot_rules)?;
                let o: MrpOpts = load_json(&opts)?;
                mrp_net(&e, &dem, &inv, &lts, &rules, &o).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Capacity { planned_orders, routing, calendars } => {
            let r = (|| -> Result<_, String> {
                let pos: Vec<PlannedOrder> = load_json(&planned_orders)?;
                let rt: Vec<RoutingOp> = load_json(&routing)?;
                let cals: Vec<WorkCenterCalendar> = load_json(&calendars)?;
                capacity_load(&pos, &rt, &cals).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Variance { std_bom, std_costs, actual_consumption, actual_output } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&std_bom)?;
                let c: Vec<ItemCost> = load_json(&std_costs)?;
                let ac: Vec<ActualConsumption> = load_json(&actual_consumption)?;
                let ao: ActualOutput = load_json(&actual_output)?;
                manufacturing_variance(&e, &c, &ac, &ao).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Substitute { bom, inventory, alternates, root, qty, as_of } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let inv: Vec<InventoryItem> = load_json(&inventory)?;
                let alts: Vec<AlternateItem> = load_json(&alternates)?;
                let q = Fixed::parse_str(&qty).map_err(|x| x.to_string())?;
                alternate_substitute(&e, &inv, &alts, &root, q, as_of.as_deref())
                    .map_err(|x| x.to_string())
            })();
            print_json(r);
        }
        Commands::Explain { bom, costs, routing, root, as_of } => {
            let r = (|| -> Result<_, String> {
                let e: Vec<BomEdge> = load_json(&bom)?;
                let c: Vec<ItemCost> = load_json(&costs)?;
                let rt: Vec<RoutingOp> = load_json(&routing)?;
                bom_explain(&e, &c, &rt, &root, as_of.as_deref()).map_err(|x| x.to_string())
            })();
            print_json(r);
        }
    }
}
