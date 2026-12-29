-- kuanwei v0.2.0 comprehensive PostgreSQL 19.0 live verification suite
\set ON_ERROR_STOP on

SELECT kw_version() AS version;

-- 1. pg_proc audit: 14/14 IMMUTABLE + PARALLEL SAFE + STRICT
DO $$
DECLARE
  tot int; imm int; par int; str int;
BEGIN
  SELECT
    count(*),
    count(*) FILTER (WHERE provolatile = 'i'),
    count(*) FILTER (WHERE proparallel = 's'),
    count(*) FILTER (WHERE proisstrict)
  INTO tot, imm, par, str
  FROM pg_proc WHERE proname LIKE 'kw_%';
  IF tot <> 14 OR imm <> 14 OR par <> 14 OR str <> 14 THEN
    RAISE EXCEPTION 'pg_proc audit failed: tot=%, imm=%, par=%, str=%', tot, imm, par, str;
  END IF;
  RAISE NOTICE 'PASS [1] pg_proc audit: 14/14 IMMUTABLE + PARALLEL SAFE + STRICT';
END $$;

-- 2. SQLSTATE 22023 negative/cycle/invalid-yield error path verification
DO $$
DECLARE
  err_code text;
BEGIN
  -- Cycle error in kw_low_level_codes
  BEGIN
    PERFORM kw_low_level_codes('[{"parent":"A","child":"B","qty":1},{"parent":"B","child":"C","qty":1},{"parent":"C","child":"A","qty":1}]'::jsonb);
    RAISE EXCEPTION 'expected cycle error';
  EXCEPTION WHEN OTHERS THEN
    GET STACKED DIAGNOSTICS err_code = RETURNED_SQLSTATE;
    IF err_code <> '22023' THEN
      RAISE EXCEPTION 'expected SQLSTATE 22023 on cycle, got %', err_code;
    END IF;
  END;

  -- Negative qty error in kw_explode
  BEGIN
    PERFORM kw_explode('[{"parent":"A","child":"B","qty":1}]'::jsonb, 'A', -5, DATE '2026-06-01', '{}'::jsonb);
    RAISE EXCEPTION 'expected negative qty error';
  EXCEPTION WHEN OTHERS THEN
    GET STACKED DIAGNOSTICS err_code = RETURNED_SQLSTATE;
    IF err_code <> '22023' THEN
      RAISE EXCEPTION 'expected SQLSTATE 22023 on negative qty, got %', err_code;
    END IF;
  END;

  -- Invalid scrap_rate = 1.0 in yield mode
  BEGIN
    PERFORM kw_explode('[{"parent":"A","child":"B","qty":1,"scrap_rate":1.0}]'::jsonb, 'A', 10, DATE '2026-06-01', '{"scrap_mode":"yield"}'::jsonb);
    RAISE EXCEPTION 'expected invalid yield error';
  EXCEPTION WHEN OTHERS THEN
    GET STACKED DIAGNOSTICS err_code = RETURNED_SQLSTATE;
    IF err_code <> '22023' THEN
      RAISE EXCEPTION 'expected SQLSTATE 22023 on invalid yield, got %', err_code;
    END IF;
  END;

  RAISE NOTICE 'PASS [2] SQLSTATE 22023 verified on cycle, negative qty, and invalid yield';
END $$;

-- 3. End-to-end functional regression across all 14 kw_* functions
DO $$
DECLARE
  v_bom jsonb := '[
    {"parent":"EV-PACK","child":"PHANTOM-HARNESS","qty":1,"scrap_rate":0,"eff_from":"2026-01-01","is_phantom":true,"seq":10},
    {"parent":"PHANTOM-HARNESS","child":"WIRE-CU","qty":3,"scrap_rate":0.05,"eff_from":"2026-01-01","seq":10},
    {"parent":"EV-PACK","child":"MOD-CELL","qty":4,"scrap_rate":0,"eff_from":"2026-01-01","seq":20},
    {"parent":"MOD-CELL","child":"CELL-LFP","qty":12,"scrap_rate":0.02,"eff_from":"2026-01-01","seq":10},
    {"parent":"MOD-CELL","child":"WIRE-CU","qty":0.5,"scrap_rate":0,"eff_from":"2026-01-01","seq":20},
    {"parent":"EV-PACK","child":"OLD-BMS","qty":1,"scrap_rate":0,"eff_from":"2025-01-01","eff_to":"2025-12-31","seq":30}
  ]'::jsonb;
  v_bom_new jsonb := '[
    {"parent":"EV-PACK","child":"PHANTOM-HARNESS","qty":1,"scrap_rate":0,"eff_from":"2026-01-01","is_phantom":true,"seq":10},
    {"parent":"PHANTOM-HARNESS","child":"WIRE-CU","qty":2.5,"scrap_rate":0.05,"eff_from":"2026-01-01","seq":10},
    {"parent":"EV-PACK","child":"MOD-CELL","qty":4,"scrap_rate":0,"eff_from":"2026-01-01","seq":20},
    {"parent":"MOD-CELL","child":"CELL-LFP","qty":12,"scrap_rate":0.01,"eff_from":"2026-01-01","seq":10},
    {"parent":"MOD-CELL","child":"WIRE-CU","qty":0.5,"scrap_rate":0,"eff_from":"2026-01-01","seq":20},
    {"parent":"EV-PACK","child":"SMART-BMS","qty":1,"scrap_rate":0,"eff_from":"2026-01-01","seq":30}
  ]'::jsonb;
  v_costs jsonb := '[
    {"item":"CELL-LFP","material":100,"currency":"USD","commodity":"LITHIUM"},
    {"item":"WIRE-CU","material":20,"currency":"TWD","commodity":"COPPER"},
    {"item":"EV-PACK","subcontract":150,"currency":"TWD","list_price":7500}
  ]'::jsonb;
  v_routing jsonb := '[
    {"item":"MOD-CELL","work_center":"WC-WELD","setup_hours":2,"run_hours_per_unit":0.5,"labor_rate":80,"overhead_rate":40},
    {"item":"EV-PACK","work_center":"WC-ASSY","setup_hours":1,"run_hours_per_unit":1.0,"labor_rate":100,"overhead_rate":50}
  ]'::jsonb;
  v_res jsonb;
  v_mrp jsonb;
  v_cap jsonb;
  v_var jsonb;
  v_sub jsonb;
BEGIN
  -- kw_validate_bom (valid + cycle report)
  v_res := kw_validate_bom(v_bom);
  IF NOT (v_res->>'valid')::boolean THEN RAISE EXCEPTION 'validate_bom failed'; END IF;
  v_res := kw_validate_bom('[{"parent":"A","child":"B","qty":1},{"parent":"B","child":"A","qty":1}]'::jsonb);
  IF (v_res->>'valid')::boolean OR jsonb_array_length(v_res->'cycles') <> 1 THEN
    RAISE EXCEPTION 'validate_bom cycle report failed';
  END IF;

  -- kw_low_level_codes
  v_res := kw_low_level_codes(v_bom);
  IF (v_res->'codes'->>'EV-PACK')::int <> 0 OR (v_res->'codes'->>'WIRE-CU')::int <> 2 THEN
    RAISE EXCEPTION 'llc mismatch: %', v_res;
  END IF;

  -- kw_explode (additive vs yield + effectivity excludes OLD-BMS on 2026-06-01)
  v_res := kw_explode(v_bom, 'EV-PACK', 10, DATE '2026-06-01', '{"scrap_mode":"additive"}'::jsonb);
  IF (v_res->>'line_count')::int <> 4 THEN RAISE EXCEPTION 'explode additive line_count mismatch: %', v_res; END IF;
  v_res := kw_explode(v_bom, 'EV-PACK', 10, DATE '2026-06-01', '{"scrap_mode":"yield"}'::jsonb);
  IF (v_res->>'line_count')::int <> 4 THEN RAISE EXCEPTION 'explode yield line_count mismatch'; END IF;

  -- kw_summarize_bom
  v_res := kw_summarize_bom(v_bom, 'EV-PACK', 10, DATE '2026-06-01', '{}'::jsonb);
  IF (v_res->>'leaf_count')::int <> 2 THEN RAISE EXCEPTION 'summarize_bom leaf_count mismatch'; END IF;

  -- kw_where_used
  v_res := kw_where_used(v_bom, 'WIRE-CU', DATE '2026-06-01', '{}'::jsonb);
  IF v_res->'affected_top_skus'->>0 <> 'EV-PACK' THEN RAISE EXCEPTION 'where_used mismatch'; END IF;

  -- kw_bom_diff
  v_res := kw_bom_diff(v_bom, v_bom_new, 'EV-PACK', DATE '2026-06-01');
  IF NOT (v_res->>'has_changes')::boolean OR (v_res->>'added_count')::int <> 1 THEN
    RAISE EXCEPTION 'bom_diff mismatch: %', v_res;
  END IF;

  -- kw_cost_rollup
  v_res := kw_cost_rollup(v_bom, v_costs, v_routing, DATE '2026-06-01', '{}'::jsonb);
  IF (v_res->'items'->'EV-PACK'->>'total_unit_cost')::numeric <> 5539 THEN
    RAISE EXCEPTION 'cost_rollup mismatch: %', v_res->'items'->'EV-PACK';
  END IF;

  -- kw_cost_shock (+10% LITHIUM)
  v_res := kw_cost_shock(v_bom, v_costs, v_routing,
    '[{"target_type":"commodity","target":"LITHIUM","pct_change":0.10,"bucket":"material"}]'::jsonb,
    DATE '2026-06-01', '{}'::jsonb);
  IF (v_res->'impacts'->0->>'cost_delta')::numeric <> 489.6 THEN
    RAISE EXCEPTION 'cost_shock mismatch: %', v_res->'impacts'->0;
  END IF;

  -- kw_mrp_net + kw_capacity_load
  v_mrp := kw_mrp_net(
    v_bom,
    '[{"item":"EV-PACK","period":"W3","qty":20},{"item":"EV-PACK","period":"W4","qty":30}]'::jsonb,
    '[{"item":"EV-PACK","on_hand":5,"safety_stock":2},{"item":"CELL-LFP","on_hand":200,"safety_stock":50,"scheduled_receipts":[{"period":"W2","qty":300}]}]'::jsonb,
    '[{"item":"EV-PACK","lead_time_periods":1,"order_type":"WO"},{"item":"MOD-CELL","lead_time_periods":1,"order_type":"WO"},{"item":"CELL-LFP","lead_time_periods":1,"order_type":"PO"}]'::jsonb,
    '[{"item":"MOD-CELL","policy":"FOQ","fixed_qty":50},{"item":"CELL-LFP","policy":"MOQ","min_qty":500,"multiple":100}]'::jsonb,
    '{"periods":["W1","W2","W3","W4"],"as_of":"2026-06-01","scrap_mode":"additive"}'::jsonb
  );
  IF (v_mrp->>'planned_order_count')::int < 4 THEN RAISE EXCEPTION 'mrp_net planned_order_count too low'; END IF;

  v_cap := kw_capacity_load(
    v_mrp->'planned_orders',
    v_routing,
    '[{"work_center":"WC-WELD","period":"W1","available_hours":40},{"work_center":"WC-ASSY","period":"W2","available_hours":40}]'::jsonb
  );
  IF (v_cap->>'bottleneck_count')::int < 1 THEN RAISE EXCEPTION 'capacity_load expected bottleneck'; END IF;

  -- kw_manufacturing_variance
  v_var := kw_manufacturing_variance(
    v_bom,
    v_costs,
    '[{"item":"CELL-LFP","actual_qty":520,"actual_unit_cost":105},{"item":"WIRE-CU","actual_qty":55,"actual_unit_cost":19}]'::jsonb,
    '{"root":"EV-PACK","good_qty":10,"scrap_qty":1,"as_of":"2026-06-01"}'::jsonb
  );
  IF NOT (v_var->>'reconciled')::boolean THEN RAISE EXCEPTION 'manufacturing_variance not reconciled'; END IF;

  -- kw_alternate_substitute
  v_sub := kw_alternate_substitute(
    v_bom,
    '[{"item":"CELL-LFP","on_hand":300},{"item":"CELL-LFP-B","on_hand":300},{"item":"WIRE-CU","on_hand":100}]'::jsonb,
    '[{"primary":"CELL-LFP","substitute":"CELL-LFP-B","priority":1,"conversion_ratio":1}]'::jsonb,
    'EV-PACK', 10, DATE '2026-06-01'
  );
  IF NOT (v_sub->>'fully_covered')::boolean THEN RAISE EXCEPTION 'alternate_substitute should be fully covered'; END IF;

  -- kw_bom_explain
  v_res := kw_bom_explain(v_bom, v_costs, v_routing, 'EV-PACK', DATE '2026-06-01');
  IF v_res->'top_cost_drivers'->0->>'item' <> 'CELL-LFP' THEN RAISE EXCEPTION 'bom_explain top driver mismatch'; END IF;

  RAISE NOTICE 'PASS [3] All 14 kw_* functions passed end-to-end live PG 19.0 regression';
END $$;

-- 0.2.0: JSON 輸入的未知鍵要報錯（SQLSTATE 22023），訊息指出鍵名
DO $$
DECLARE msg text;
BEGIN
  BEGIN
    PERFORM kw_mrp_net(
      '[{"parent":"EV-PACK","child":"MOD-CELL","qty":4}]'::jsonb,
      '[{"item":"EV-PACK","period":"2026-W52","qty":200}]'::jsonb,
      '[{"item":"EV-PACK","on_hand":40}]'::jsonb,
      '[{"item":"EV-PACK","lead_time":1}]'::jsonb,
      '[{"item":"EV-PACK","policy":"L4L"}]'::jsonb,
      '{"periods":["2026-W51","2026-W52"]}'::jsonb);
    RAISE EXCEPTION 'unknown key lead_time was accepted';
  EXCEPTION WHEN SQLSTATE '22023' THEN
    GET STACKED DIAGNOSTICS msg = MESSAGE_TEXT;
    IF position('lead_time' IN msg) = 0 THEN RAISE EXCEPTION 'message does not name the key: %', msg; END IF;
  END;
  BEGIN
    PERFORM kw_explode('[{"parent":"A","child":"B","qty":1}]'::jsonb, 'A', 1, DATE '2026-12-01', '{"max_depht":3}'::jsonb);
    RAISE EXCEPTION 'unknown opts key max_depht was accepted';
  EXCEPTION WHEN SQLSTATE '22023' THEN NULL;
  END;
  RAISE NOTICE 'PASS [4] unknown JSON keys are rejected with SQLSTATE 22023';
END $$;
