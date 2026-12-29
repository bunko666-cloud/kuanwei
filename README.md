<p align="center">
  <img src="docs/logo-kuanwei.png" alt="kuanwei Logo" width="180" />
</p>

<h1 align="center">寬尾鳳蝶（<code>kuanwei</code>）v0.2.0</h1>

<p align="center">
  <strong>台灣野生動物 PostgreSQL 19 擴充套件家族第 23 號成員</strong><br />
  純 Rust 三層架構：多階 BOM 展算 × 四桶標準成本滾算 × 分期 MRP 淨需求 × 製造差異拆解（零 OpenSSL、100% <code>i128</code> 定點運算）
</p>

![寬尾鳳蝶 kuanwei Hero](docs/kuanwei-hero.jpg)

## 核心特性

- **100% <code>i128</code> 定點精確運算（<code>SCALE = 1_000_000</code>）**：全程採用帶明確進位規則（Half-Up）的 6 位小數定點整數引擎，多階 BOM 展算、損耗良率（<code>additive</code> / <code>yield</code>）與標準成本滾算完全消除 IEEE-754 浮點誤差，製造差異恆等式 <code>total_variance = ppv + usage + yield + routing</code> 精確至微單位。
- **14 / 14 <code>IMMUTABLE + PARALLEL SAFE + STRICT</code> 純函式（前綴 <code>kw_</code>）**：直接貼近 PostgreSQL 19.0 記憶體裡的 <code>jsonb</code> 資料表執行，支援 4-Worker 原生 Parallel Query 平行掃描加速。
- **嚴格輸入驗證（SQLSTATE <code>22023</code>）**：循環 BOM（DFS 回傳完整環路如 <code>["A","B","C","A"]</code>）、負數用量、無效良率（<code>scrap_rate ≥ 1.0</code>）、非法日期或格式錯誤 JSON 皆回傳標準 <code>22023</code> 參數錯誤。
- **三層純 Rust × 零 OpenSSL**：<code>kuanwei-core</code>（核心演算法）+ <code>kuanwei-pg</code>（<code>pgrx 0.19.5</code>，<code>kuanwei.so</code> 4.1 MiB）+ <code>kuanwei-cli</code>（獨立單檔 CLI <code>kuanwei</code> 1.8 MiB），經 <code>ldd</code> 實測僅相依 <code>libc.so.6</code> 與 <code>libgcc_s.so.1</code>，且 PG 19 與 CLI 輸出 100% 位元一致。
- **原生 <code>jsonb</code> 跨擴充匯流排**：可在單一 SQL CTE 內無縫銜接 #18 黃喉貂（<code>hhd_variance_bridge</code>）做 PVM 瀑布差異橋接，並直連 #19 水獺（<code>sht_unrealized_profit</code>）計算集團未實現毛利沖銷與遞延所得稅。

![寬尾鳳蝶架構與跨擴充匯流排](docs/kuanwei-architecture-diagram.png)

## 14 支純函式一覽

| # | 函式簽章 | 核心用途 |
|---|---|---|
| 1 | <code>kw_version() → text</code> | 回傳擴充版本（<code>0.2.0</code>） |
| 2 | <code>kw_validate_bom(bom jsonb) → jsonb</code> | DFS 循環偵測（回傳完整環路）、重複邊、負數量與無效日期／損耗檢查 |
| 3 | <code>kw_low_level_codes(bom jsonb) → jsonb</code> | Kahn 拓撲排序計算 MRP 必備低階碼（<code>0</code> 為成品，<code>max(parent + 1)</code>） |
| 4 | <code>kw_explode(bom, root, qty, as_of, opts) → jsonb</code> | 縮排式多階 BOM 展算，支援生效／失效日、<code>additive</code> / <code>yield</code> 損耗與虛擬件穿透 |
| 5 | <code>kw_summarize_bom(bom, root, qty, as_of, opts) → jsonb</code> | 彙總跨所有路徑之料件與葉節點總需求量 |
| 6 | <code>kw_where_used(bom, component, as_of, opts) → jsonb</code> | 單階與多階反向母件追蹤，定位受影響半成品與終端機種 |
| 7 | <code>kw_bom_diff(bom_old, bom_new, root, as_of) → jsonb</code> | ECN 工程變更版本比對：料件增刪、用量／損耗異動與淨葉節點差額 |
| 8 | <code>kw_cost_rollup(bom, costs, routing, as_of, opts) → jsonb</code> | 自底向上四桶標準成本滾算（材料／人工／製費／委外），拆出本階附加與下階累計 |
| 9 | <code>kw_cost_shock(bom, costs, routing, shocks, as_of, opts) → jsonb</code> | What-If 漲價／匯率敏感度試算，計算單位成本增幅與毛利率侵蝕（bps） |
| 10 | <code>kw_mrp_net(bom, demand, inventory, lead_times, lot_rules, opts) → jsonb</code> | 依低階碼分期 MRP 淨需求計算，支援在途量、安全庫存、L4L / FOQ / MOQ+倍數與前置時間倒推 |
| 11 | <code>kw_capacity_load(planned_orders, routing, calendars) → jsonb</code> | 粗略產能規劃（RCCP），依工作中心與期別彙總工時並標記超載瓶頸（&gt;100%） |
| 12 | <code>kw_manufacturing_variance(std_bom, std_costs, actual_consumption, actual_output) → jsonb</code> | 精確拆解採購價差（PPV）、用料量差、良率差異與途程差異並驗證恆等式 |
| 13 | <code>kw_alternate_substitute(bom, inventory, alternates, root, qty, as_of) → jsonb</code> | 主料短缺時依優先序與換算比自動分配替代料並回報剩餘缺料 |
| 14 | <code>kw_bom_explain(bom, costs, routing, root, as_of) → jsonb</code> | 稽核級結構成本拆解樹與關鍵成本主因佔比排序 |

## PostgreSQL 19.0 實機效能基準

在 PostgreSQL 19.0（<code>UNLOGGED TABLE</code> 50,000 筆多階 SKU，<code>EXPLAIN ANALYZE</code>）實測單核與 4-Worker Parallel Query：

| 運算項目 | 資料規模 | 單核（0 Workers） | 4-Worker 平行查詢 | 加速倍率 | 4-Worker 吞吐量 |
|---|---:|---:|---:|---:|---:|
| <code>kw_cost_rollup</code> | 50,000 SKUs | 2,034.760 ms | 431.025 ms | **4.72×** | 116,002 筆/秒 |
| <code>kw_explode</code> | 50,000 SKUs | 1,054.013 ms | 230.219 ms | **4.58×** | 217,184 筆/秒 |
| <code>kw_mrp_net</code> | 10,000 SKUs × 4 期 | 892.018 ms | 195.708 ms | **4.56×** | 51,096 筆/秒 |

![寬尾鳳蝶 PostgreSQL 19.0 實機效能基準](docs/kuanwei-pg19-benchmark.png)

## 快速上手（PostgreSQL 19.0 SQL）

```sql
CREATE EXTENSION kuanwei;

-- 四桶標準成本滾算（材料 / 人工 / 製費 / 委外，拆出 this_level 與 lower_level）
SELECT kw_cost_rollup(
  '[
    {"parent":"EV-PACK","child":"MOD-CELL","qty":4,"scrap_rate":0},
    {"parent":"MOD-CELL","child":"CELL-LFP","qty":12,"scrap_rate":0.02},
    {"parent":"MOD-CELL","child":"WIRE-CU","qty":0.5,"scrap_rate":0.05}
  ]'::jsonb,
  '[
    {"item":"CELL-LFP","material":100,"currency":"USD","commodity":"LITHIUM"},
    {"item":"WIRE-CU","material":20,"currency":"TWD","commodity":"COPPER"},
    {"item":"EV-PACK","subcontract":150,"currency":"TWD","list_price":7500}
  ]'::jsonb,
  '[
    {"item":"MOD-CELL","work_center":"WC-WELD","run_hours_per_unit":0.5,"labor_rate":80,"overhead_rate":40},
    {"item":"EV-PACK","work_center":"WC-ASSY","run_hours_per_unit":1.0,"labor_rate":100,"overhead_rate":50}
  ]'::jsonb,
  DATE '2026-06-01',
  '{}'::jsonb
)->'items'->'EV-PACK';
```

## 0.2.0：JSON 的未知鍵會報錯

0.1.0 會默默忽略 JSON 裡不認得的鍵。例如前置期寫成 `lead_time`（正確是 `lead_time_periods`）時不會報錯，前置期變成 0，MRP 結果就算錯了。0.2.0 起，所有 JSON 參數（含 `opts`）裡的物件只要出現不認得的鍵，就以 SQLSTATE `22023` 報錯，訊息會指出鍵名和可用的鍵：

```text
ERROR:  kw_mrp_net: invalid lead_times JSON: unknown field `lead_time`, expected one of `item`, `lead_time_periods`, `order_type`
```

升級：`ALTER EXTENSION kuanwei UPDATE TO '0.2.0';`（沒有 SQL 物件變更，只換共用函式庫）。升級前請確認既有呼叫沒有多餘或拼錯的鍵；要把其他函式的輸出當輸入時，只保留輸入需要的鍵。CLI 讀取 JSON 時也採用相同規則。

## 獨立 CLI 使用範例

```bash
kuanwei version
kuanwei llc --bom '[{"parent":"EV-PACK","child":"MOD-CELL","qty":4},{"parent":"MOD-CELL","child":"CELL-LFP","qty":12}]'
kuanwei rollup --bom @bom.json --costs @costs.json --routing @routing.json --as-of 2026-06-01
```

## 授權條款

Apache License, Version 2.0
