pub mod bom;
pub mod cost;
pub mod error;
pub mod fixed;
pub mod model;
pub mod mrp;
pub mod variance;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use crate::bom::*;
    use crate::cost::*;
    use crate::fixed::Fixed;
    use crate::model::*;
    use crate::mrp::*;
    use crate::variance::*;

    fn sample_bom() -> Vec<BomEdge> {
        vec![
            BomEdge {
                parent: "EV-PACK".into(),
                child: "PHANTOM-HARNESS".into(),
                qty: Fixed::from_int(1),
                scrap_rate: Fixed::ZERO,
                eff_from: Some("2026-01-01".into()),
                eff_to: None,
                is_phantom: true,
                uom: Some("EA".into()),
                seq: Some(10),
            },
            BomEdge {
                parent: "PHANTOM-HARNESS".into(),
                child: "WIRE-CU".into(),
                qty: Fixed::from_int(3),
                scrap_rate: Fixed::parse_str("0.05").unwrap(),
                eff_from: Some("2026-01-01".into()),
                eff_to: None,
                is_phantom: false,
                uom: Some("M".into()),
                seq: Some(10),
            },
            BomEdge {
                parent: "EV-PACK".into(),
                child: "MOD-CELL".into(),
                qty: Fixed::from_int(4),
                scrap_rate: Fixed::ZERO,
                eff_from: Some("2026-01-01".into()),
                eff_to: None,
                is_phantom: false,
                uom: Some("EA".into()),
                seq: Some(20),
            },
            BomEdge {
                parent: "MOD-CELL".into(),
                child: "CELL-LFP".into(),
                qty: Fixed::from_int(12),
                scrap_rate: Fixed::parse_str("0.02").unwrap(),
                eff_from: Some("2026-01-01".into()),
                eff_to: None,
                is_phantom: false,
                uom: Some("EA".into()),
                seq: Some(10),
            },
            BomEdge {
                parent: "MOD-CELL".into(),
                child: "WIRE-CU".into(),
                qty: Fixed::parse_str("0.5").unwrap(),
                scrap_rate: Fixed::ZERO,
                eff_from: Some("2026-01-01".into()),
                eff_to: None,
                is_phantom: false,
                uom: Some("M".into()),
                seq: Some(20),
            },
        ]
    }

    #[test]
    fn test_validate_and_cycle_detection() {
        let valid = validate_bom(&sample_bom()).unwrap();
        assert!(valid.valid);
        assert_eq!(valid.root_items, vec!["EV-PACK"]);

        let cyc = vec![
            BomEdge {
                parent: "A".into(),
                child: "B".into(),
                qty: Fixed::ONE,
                scrap_rate: Fixed::ZERO,
                eff_from: None,
                eff_to: None,
                is_phantom: false,
                uom: None,
                seq: None,
            },
            BomEdge {
                parent: "B".into(),
                child: "C".into(),
                qty: Fixed::ONE,
                scrap_rate: Fixed::ZERO,
                eff_from: None,
                eff_to: None,
                is_phantom: false,
                uom: None,
                seq: None,
            },
            BomEdge {
                parent: "C".into(),
                child: "A".into(),
                qty: Fixed::ONE,
                scrap_rate: Fixed::ZERO,
                eff_from: None,
                eff_to: None,
                is_phantom: false,
                uom: None,
                seq: None,
            },
        ];
        let rep = validate_bom(&cyc).unwrap();
        assert!(!rep.valid);
        assert_eq!(rep.cycles.len(), 1);
        assert_eq!(rep.cycles[0], vec!["A", "B", "C", "A"]);
        assert!(low_level_codes(&cyc).is_err());
    }

    #[test]
    fn test_llc_explode_summarize_where_used() {
        let bom = sample_bom();
        let llc = low_level_codes(&bom).unwrap();
        assert_eq!(llc.codes["EV-PACK"], 0);
        assert_eq!(llc.codes["MOD-CELL"], 1);
        assert_eq!(llc.codes["WIRE-CU"], 2);

        let exp = explode_bom(&bom, "EV-PACK", Fixed::from_int(10), Some("2026-06-01"), &ExplodeOpts::default()).unwrap();
        // Phantom skipped: WIRE-CU directly under EV-PACK at level 1, plus MOD-CELL -> CELL-LFP, WIRE-CU
        assert_eq!(exp.lines.len(), 4);

        let sum = summarize_bom(&bom, "EV-PACK", Fixed::from_int(10), Some("2026-06-01"), &ExplodeOpts::default()).unwrap();
        let wire = sum.items.iter().find(|i| i.item == "WIRE-CU").unwrap();
        // 10*3*1.05 + 10*4*0.5 = 31.5 + 20 = 51.5
        assert_eq!(wire.total_qty.to_decimal_string(), "51.5");

        let wu = where_used(&bom, "WIRE-CU", Some("2026-06-01"), &ExplodeOpts::default()).unwrap();
        assert_eq!(wu.affected_top_skus, vec!["EV-PACK"]);
    }

    #[test]
    fn test_cost_rollup_shock_and_explain() {
        let bom = sample_bom();
        let costs = vec![
            ItemCost {
                item: "CELL-LFP".into(),
                material: Fixed::from_int(100),
                labor: Fixed::ZERO,
                overhead: Fixed::ZERO,
                subcontract: Fixed::ZERO,
                currency: Some("USD".into()),
                commodity: Some("LITHIUM".into()),
                list_price: None,
            },
            ItemCost {
                item: "WIRE-CU".into(),
                material: Fixed::from_int(20),
                labor: Fixed::ZERO,
                overhead: Fixed::ZERO,
                subcontract: Fixed::ZERO,
                currency: Some("TWD".into()),
                commodity: Some("COPPER".into()),
                list_price: None,
            },
            ItemCost {
                item: "EV-PACK".into(),
                material: Fixed::ZERO,
                labor: Fixed::ZERO,
                overhead: Fixed::ZERO,
                subcontract: Fixed::from_int(150),
                currency: Some("TWD".into()),
                commodity: None,
                list_price: Some(Fixed::from_int(7500)),
            },
        ];
        let routing = vec![
            RoutingOp {
                item: "MOD-CELL".into(),
                work_center: "WC-WELD".into(),
                setup_hours: Fixed::from_int(2),
                run_hours_per_unit: Fixed::parse_str("0.5").unwrap(),
                labor_rate: Fixed::from_int(80),
                overhead_rate: Fixed::from_int(40),
                subcontract_cost: Fixed::ZERO,
            },
            RoutingOp {
                item: "EV-PACK".into(),
                work_center: "WC-ASSY".into(),
                setup_hours: Fixed::from_int(1),
                run_hours_per_unit: Fixed::ONE,
                labor_rate: Fixed::from_int(100),
                overhead_rate: Fixed::from_int(50),
                subcontract_cost: Fixed::ZERO,
            },
        ];

        let r = cost_rollup(&bom, &costs, &routing, Some("2026-06-01"), &ExplodeOpts::default()).unwrap();
        let ev = &r.items["EV-PACK"];
        // CELL-LFP: 4 * 12 * 1.02 * 100 = 4896
        // WIRE-CU: (3*1.05 + 4*0.5) * 20 = 5.15 * 20 = 103
        // MOD-CELL routing: 4 * (0.5*80 + 0.5*40) = 4 * 60 = 240
        // EV-PACK this_level: 100 labor + 50 oh + 150 sub = 300
        // Total = 4896 + 103 + 240 + 300 = 5539
        assert_eq!(ev.total_unit_cost.to_decimal_string(), "5539");
        assert_eq!(ev.this_level.total().unwrap().to_decimal_string(), "300");
        assert_eq!(ev.lower_level.total().unwrap().to_decimal_string(), "5239");

        let shocks = vec![CostShock {
            target_type: "commodity".into(),
            target: "LITHIUM".into(),
            pct_change: Some(Fixed::parse_str("0.10").unwrap()),
            abs_change: None,
            bucket: "material".into(),
        }];
        let sh = cost_shock(&bom, &costs, &routing, &shocks, Some("2026-06-01"), &ExplodeOpts::default()).unwrap();
        let ev_imp = sh.impacts.iter().find(|i| i.item == "EV-PACK").unwrap();
        assert_eq!(ev_imp.cost_delta.to_decimal_string(), "489.6");

        let ex = bom_explain(&bom, &costs, &routing, "EV-PACK", Some("2026-06-01")).unwrap();
        assert_eq!(ex.top_cost_drivers[0].item, "CELL-LFP");
    }

    #[test]
    fn test_mrp_rccp_variance_substitute() {
        let bom = sample_bom();
        let demand = vec![
            MrpDemand { item: "EV-PACK".into(), period: "W3".into(), qty: Fixed::from_int(20) },
            MrpDemand { item: "EV-PACK".into(), period: "W4".into(), qty: Fixed::from_int(30) },
        ];
        let inv = vec![
            InventoryItem {
                item: "EV-PACK".into(),
                on_hand: Fixed::from_int(5),
                safety_stock: Fixed::from_int(2),
                scheduled_receipts: vec![],
            },
            InventoryItem {
                item: "CELL-LFP".into(),
                on_hand: Fixed::from_int(200),
                safety_stock: Fixed::from_int(50),
                scheduled_receipts: vec![ScheduledReceipt { period: "W2".into(), qty: Fixed::from_int(300) }],
            },
        ];
        let lts = vec![
            LeadTimeItem { item: "EV-PACK".into(), lead_time_periods: 1, order_type: "WO".into() },
            LeadTimeItem { item: "MOD-CELL".into(), lead_time_periods: 1, order_type: "WO".into() },
            LeadTimeItem { item: "CELL-LFP".into(), lead_time_periods: 1, order_type: "PO".into() },
        ];
        let rules = vec![
            LotRule { item: "CELL-LFP".into(), policy: "MOQ".into(), fixed_qty: None, min_qty: Some(Fixed::from_int(500)), multiple: Some(Fixed::from_int(100)) },
        ];
        let mrp = mrp_net(
            &bom,
            &demand,
            &inv,
            &lts,
            &rules,
            &MrpOpts {
                periods: vec!["W1".into(), "W2".into(), "W3".into(), "W4".into()],
                as_of: Some("2026-06-01".into()),
                scrap_mode: ScrapMode::Additive,
            },
        ).unwrap();
        assert!(mrp.planned_order_count > 0);

        let routing = vec![RoutingOp {
            item: "MOD-CELL".into(),
            work_center: "WC-WELD".into(),
            setup_hours: Fixed::from_int(2),
            run_hours_per_unit: Fixed::from_int(1),
            labor_rate: Fixed::from_int(80),
            overhead_rate: Fixed::from_int(40),
            subcontract_cost: Fixed::ZERO,
        }];
        let cals = vec![WorkCenterCalendar {
            work_center: "WC-WELD".into(),
            period: "W1".into(),
            available_hours: Fixed::from_int(40),
        }];
        let cap = capacity_load(&mrp.planned_orders, &routing, &cals).unwrap();
        assert!(cap.bottleneck_count >= 1);

        let std_costs = vec![
            ItemCost { item: "CELL-LFP".into(), material: Fixed::from_int(100), labor: Fixed::ZERO, overhead: Fixed::ZERO, subcontract: Fixed::ZERO, currency: None, commodity: None, list_price: None },
            ItemCost { item: "WIRE-CU".into(), material: Fixed::from_int(20), labor: Fixed::ZERO, overhead: Fixed::ZERO, subcontract: Fixed::ZERO, currency: None, commodity: None, list_price: None },
        ];
        let actuals = vec![
            ActualConsumption {
                item: "CELL-LFP".into(),
                actual_qty: Fixed::from_int(520),
                actual_unit_cost: Fixed::from_int(105),
                actual_labor_hours: None,
                actual_labor_rate: None,
                actual_overhead_rate: None,
                std_labor_hours_per_unit: None,
                std_labor_rate: None,
                std_overhead_rate: None,
            },
            ActualConsumption {
                item: "WIRE-CU".into(),
                actual_qty: Fixed::from_int(55),
                actual_unit_cost: Fixed::from_int(19),
                actual_labor_hours: None,
                actual_labor_rate: None,
                actual_overhead_rate: None,
                std_labor_hours_per_unit: None,
                std_labor_rate: None,
                std_overhead_rate: None,
            },
        ];
        let var = manufacturing_variance(
            &bom,
            &std_costs,
            &actuals,
            &ActualOutput {
                root: "EV-PACK".into(),
                good_qty: Fixed::from_int(10),
                scrap_qty: Fixed::from_int(1),
                as_of: Some("2026-06-01".into()),
                scrap_mode: ScrapMode::Additive,
            },
        ).unwrap();
        assert!(var.reconciled);

        let alts = vec![AlternateItem {
            primary: "CELL-LFP".into(),
            substitute: "CELL-LFP-B".into(),
            priority: 1,
            conversion_ratio: Fixed::ONE,
        }];
        let inv2 = vec![
            InventoryItem { item: "CELL-LFP".into(), on_hand: Fixed::from_int(300), safety_stock: Fixed::ZERO, scheduled_receipts: vec![] },
            InventoryItem { item: "CELL-LFP-B".into(), on_hand: Fixed::from_int(300), safety_stock: Fixed::ZERO, scheduled_receipts: vec![] },
            InventoryItem { item: "WIRE-CU".into(), on_hand: Fixed::from_int(100), safety_stock: Fixed::ZERO, scheduled_receipts: vec![] },
        ];
        let sub = alternate_substitute(&bom, &inv2, &alts, "EV-PACK", Fixed::from_int(10), Some("2026-06-01")).unwrap();
        assert!(sub.fully_covered);
    }
}
