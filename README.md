# 🦓 OpenZebra v3.0

<p align="center">
  <b>Universal Pure-Rust Project Timeline, Team Manpower & Resource Scheduling Engine Across 5 Domains + JGJ/T 121 Dual-Code Network & AutoCAD DXF</b><br>
  <b>English</b> · <a href="./README_ZH.md">简体中文</a> · <a href="https://yqy666.online/zebra/"><b>🚀 CN Cloud .mpp/Excel → CAD/PDF Converter</b></a> · <a href="https://yqy624.github.io/open-zebra/"><b>🌐 Live Interactive Workbench</b></a> · <a href="https://github.com/yqy624/open-zebra/releases"><b>📦 Prebuilt Binaries</b></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Version-v3.0.0-ea580c?style=flat-square" alt="v3.0.0">
  <img src="https://img.shields.io/badge/Core-100%25%20Rust-b7410e?style=flat-square&logo=rust" alt="100% Rust">
  <img src="https://img.shields.io/badge/Runtime%20Deps-Zero%20(No%20Python%20%2F%20No%20Java%20%2F%20No%20Chrome)-0f766e?style=flat-square" alt="Zero Runtime Deps">
  <img src="https://img.shields.io/badge/Formats-.mpp%20%7C%20.xer%20%7C%20.gzp%20%7C%20.xlsx%20%7C%20.mmd%20%7C%20.ics%20%7C%20.dxf%20%7C%20.svg-1d4ed8?style=flat-square" alt="Formats">
  <img src="https://img.shields.io/badge/MCP-Stdio%20%26%20Skill%20Ready-7c3aed?style=flat-square" alt="MCP Ready">
  <img src="https://img.shields.io/badge/License-AGPL--3.0--only-111827?style=flat-square" alt="AGPL-3.0">
  <a href="https://glama.ai/mcp/servers/yqy624/open-zebra"><img src="https://glama.ai/mcp/servers/yqy624/open-zebra/badges/score.svg" alt="OpenZebra MCP server"></a>
</p>

**One pure-Rust, zero-dependency single-file offline dual-core engine (`open-zebra` + `web/open-zebra.html`) uniting project timeline & team manpower scheduling across five domains: Software & AI R&D (`software`), Gov/Enterprise Bidding & Integration (`integration`), Scientific Research Grants (`research`), Manufacturing & Event Ops (`general`), and Civil/Construction Engineering (`construction`).** No commercial Zebra Progress (¥3,000/yr + cloud login), no MS Project / Primavera P6, and no Python/Java/Chrome runtime required—drop in `.mpp`, P6 `.xer` (`GB18030` / `UTF-8`), `.xlsx`, CSV, or `Mermaid gantt` `.mmd` to compute CPM + resource-constrained team manpower schedules in milliseconds and export domain-clean Roadmaps, 300-DPI PNGs, Multi-Layer AutoCAD `.dxf` Drawings, and `JGJ/T 121` Dual-Code Time-Scaled Networks.

![OpenZebra 1:1 Field-Authentic Engineering Schedule Output](./docs/showcase_combo.png)

---

## ✨ Key Capabilities

1. **Single-Binary Pure-Rust Core (`open-zebra`)**:
   - Compiles into one self-contained native binary (~8.6 MB) embedding the full CPM/ADM solver, `.mpp`/`.xlsx` parsers, `resvg` + `tiny-skia` in-memory 300-DPI PNG rasterizer, AutoCAD `.dxf` writer, MCP JSON-RPC server, and the standalone offline HTML5 workbench (`open-zebra bundle-html`).
   - Replays 28 real-world multi-hundred-task engineering `.mpp`/`.xlsx` schedules in **~45 ms per project** (excluding rasterization) with zero external runtime dependencies.
2. **Direct Binary `.mpp` & Excel Formula (`.xlsx`) Ingestion**:
   - Native OLE2 Compound File Binary (`.mpp`, Project 2003–2024) stream parser supporting WBS outline hierarchy, deleted-slot filtering, custom `Text1..Text5` engineering quantities/units, and `FS` / `SS` / `FF` / `SF` + positive/negative `Lag` links;
   - Smart Excel `.xlsx` reader that skips `<col hidden="1"/>` scratch columns and extracts live `FS` / `SS+Lag` dependencies directly from cell formulas (`=F4+1`, `=E3+3`, `=F6+3`).
3. **1:1 Field-Authentic Engineering Blueprints**:
   - **9-Column MS Project / Zebra Gantt Chart**: `标识号 | 大纲数字 | 任务名称 | 单位 | 工程量 | 工期 | 开始时间 | 完成时间 | 前置任务`, natural 2-tier `年/季/月/日` rulers, sharp `#FF0000` critical & `#0000FF` normal bars, `#000000` downward-hooked summary beams (`┏━━━━┓`), and orthogonal right-angle dependency step-arrows (`┐▼` / `┌►`);
   - **National-Standard `JGJ/T 121` Red/Black Dual-Code Time-Scaled Network (`双代号时标网络图`)**: strictly topological circle event nodes (`①→②`, `i < j`), red critical spine, horizontal black wavy free-float lines (`(FF)` annotated above wave), dashed dummy arrows (`虚工作`), mirrored top/bottom calendar rulers, and standard `图例 + 说明` block;
   - **Native Layered AutoCAD `.dxf`** (`SOLID`-filled red/blue bars, layered `3_CRITICAL_PATH`, `4_GANTT_BLUE`, `5_ADM_NORMAL_WORK`, `6_DUMMY_WORK`, `7_EVENT_NODES`, `8_LABOR_CURVE`) ready for AutoCAD / ZWCAD / GstarCAD;
   - **Construction Plan Chapter 3 Bridge**: locked 7-column `表3.1-1 施工计划工期表` Markdown + `resource_bus.json` distinguishing single-shift concurrent peak crew from two-shift registered crew totals.
4. **Zero-Install Offline HTML5 Workbench (`web/open-zebra.html`)**:
   - Double-click in any browser on an offline meeting-room PC (even parses `.mpp` & `.xlsx` and exports `.dxf` pure client-side!), featuring inline `1SS+5` spreadsheet editing and **Single-Path Spotlight (`单线聚光灯`)**.

| JGJ/T 121 Red/Black Dual-Code Time-Scaled Network | Native AutoCAD `.dxf` Verified in CAD Engine |
| --- | --- |
| ![Dual-Code Network](./docs/showcase_network.png) | ![AutoCAD DXF](./docs/showcase_cad_dxf.png) |

![OpenZebra Interactive Workbench](./docs/showcase_workbench.png)

![OpenZebra Multi-Domain Role Swimlane Roadmap](./docs/showcase_multi_domain_roadmap.png)

---

## 🚀 One-Sentence Install for Any AI Agent

Paste into **Claude Code, Cursor, Codex, Antigravity, QuickAgent, Windsurf, or Cline**:

```text
Clone https://github.com/yqy624/open-zebra , run ./install.sh to build and install the native Rust `open-zebra` binary, register `open-zebra mcp` as an MCP server, generate a sample 600m tunnel construction schedule with Gantt + JGJ/T 121 Dual-Code Time-Scaled Network + AutoCAD DXF to verify, and show me the outputs.
```

### CLI & MCP Quickstart

```bash
git clone https://github.com/yqy624/open-zebra.git
cd open-zebra
./install.sh

# 1. Generate full 12-file deliverable suite from an engineering craft template (tunnel | pit | building | steel | road)
open-zebra template --type tunnel --name "交通洞施工总进度计划" --length 600 --start 2027-03-01 --out-dir ./out

# 2. Convert any MS Project (.mpp/.xml), Excel (.xlsx/.xls/.csv), or schedule PDF -> 300-DPI PNG + SVG + AutoCAD .dxf + Table 3.1-1
open-zebra import ./schedule.mpp --out-dir ./out

# 3. Extract the embedded zero-install single-file offline HTML workbench for USB / meeting room projection
open-zebra bundle-html -o ./OpenZebra-Workbench.html

# 4. Export any schedule SVG into a single-page landscape vector PDF (A0-A4, default A3)
open-zebra pdf ./out/交通洞施工总进度计划_施工进度横道图.svg --paper A3 -o ./out/schedule_A3.pdf

# 5. Run as an MCP stdio server or local Studio HTTP service
open-zebra mcp
open-zebra serve --port 18945

# 6. Run full Rust integration test suite, Clippy, and Playwright workbench E2E suite
cargo test
cargo clippy --all-targets -- -D warnings
node tests/workbench.cjs
```

### Interactive Workbench Editing & Print / PDF Layout

Open [web/open-zebra.html](./web/open-zebra.html) (or try the [Live GitHub Pages Workbench](https://yqy624.github.io/open-zebra/)) directly in any browser:
- **Auto-Draft & 100-Step Undo/Redo**: Drafts persist automatically in `localStorage`; press `Ctrl+Z` / `Ctrl+Y` to undo/redo up to 100 edits, and paste multi-row ranges directly from Excel into the grid.
- **Direct Canvas Bar & Dependency Dragging**: Drag any Gantt bar horizontally to adjust earliest start dates, drag left/right handles to resize duration, or toggle **Connect Tasks (`连接工序`)** to visually drag `FS / SS / FF / SF` links between bars.
- **Project Calendars, Productivity Sizing & Baseline Tracking**: Configure custom non-working intervals (`2027-03-03~2027-03-04`) and makeup workdays (`+2027-03-06`), compute durations from equipment productivity, and snapshot **Baselines** (gray baseline bars vs. green actual bars with status-date variance and per-shift labor ceiling checks).
- **Real-World Team Manpower Scheduling & Domain-Pure Deliverables (v3.0)**:
  - **Dual Manpower Leveling Modes (`保死线 · 零延误错峰 + 缺口清单` vs. `锁人数 · 硬上限自动排队顺延`)**: Mode ① locks total duration and prints an exact `《人力缺口协调清单》` when parallel `TF = 0` critical tasks exceed team headcount; Mode ② strictly enforces per-role/person headcount ceilings (e.g., only 2 backend devs), automatically queueing colliding tasks to compute the **true earliest deliverable finish date** without hiring (`Ctrl+Z` reversible);
  - **Inline Assignee + Fractional FTE (`0.5`) in Default Gantt View & Anti-Collision**: Edit `角色/负责人` (role or named individual like `张三`) and decimal `投入人数` (`0.5` part-time FTE) right beside Gantt bars, auto-flag `分身撞车（负荷 >100%）`, link `工作量(人天) ÷ 人数 = 工期`, display dual `日历天 + 净工作日` KPIs, and merge **2027 China Statutory Holidays & Makeup Workdays** in 1 click;
  - **Domain-Pure Deliverable Bundles & Lossless Role/FTE Import Round-Trip**: Non-construction domains (`--domain software|integration|research|general`) output 100% domain-native filenames and title blocks (`PMO-PLAN-01` / `BID-PLAN-01` / `RES-PLAN-01` / `OPS-PLAN-01`) with zero construction concrete/tunnel leaks, while preserving `role` and fractional FTE across CSV, Excel `.xlsx`, and `Mermaid gantt` `.mmd`.
- **Practitioner Pain-Point Solvers Across All 5 Domains + Open-Source Interoperability (v2.9)**:
  - **Bidirectional `Mermaid gantt` + `Jira/Feishu/Zentao` Agile CSV + `.ics` iCalendar + White-Box Leveling Log**: Paste any GitHub/Notion/Feishu/Obsidian `Mermaid gantt` block straight into OpenZebra (or export ready-to-paste `.mmd` code), export Agile tracker CSVs with Sprint buckets & Story Points, export RFC 5545 `.ics` milestone feeds, and inspect a **White-Box Explainable Leveling Log** explaining every task shift (`TF` consumed & zero-delay proof);
  - **5 Domain-Specific Practitioner Toolkits (`zebra_domain_toolkit`)**:
    1. **Construction (`冬雨季工效折减 & TIA 工期索赔推演`)**: Outdoor winter/rainy efficiency derating + Time Impact Analysis (TIA) extension-of-time claim calculator (`TF` absorption, critical-path migration & formal EoT claim report);
    2. **Software / AI (`PERT 三点估时 · P85高置信上线日 & 双周 Sprint 容量`)**: Defeats developer pure-coding-time optimism via PERT `(O+4M+P)/6` + Focus Factor + `P50 / P85 (+1.04σ)` ship-date confidence + bi-weekly Sprint Story Points & role capacity matrix;
    3. **Gov/Enterprise Bidding (`技术标★防废标体检 · 一键暗标无痕脱敏 & 资质社保联动总表`)**: Checks RFP `★` duration redlines & trial-run minimums, strips corporate-name leaks in 1 click for Blind-Bid (`暗标`) compliance, and generates a 100%-synced Staffing + Qualification Certificates (`高项/PMP/CISP/HCIE`) + 6-Month Social-Security Proof table;
    4. **Scientific Research (`国自然“年均12人月形审红线”校验 & 目标相关性预算说明书`)**: Flags `>12 person-months/yr` formal-review disqualification risks & PI under-commitment (`<3m/yr`), audits Equipment Ratio caps, and writes task-anchored direct-cost budget justification narratives;
    5. **General / Manufacturing / Events (`BOM齐套门禁死线 · 紧急插单冲击沙盘 & T-N 倒计时作战表`)**: Computes latest material/approval Kitting Lock-Dates (`开工日 - 提前期`), simulates What-If Rush Orders (`紧急插单`) non-destructively before committing, and outputs a wall-ready `T-N` (`T-45d .. T-0 D-Day`) Countdown Run-of-Show.
- **Five Parallel Project Scheduling Domains, Role Manpower Matrix & Role Swimlane Roadmap (v2.8)**:
  - **5 Top-Level Parallel Scheduling Modes (`工程施工横道图 | 软件/AI研发排期 | 政企招投标与集成 | 科研课题与立项 | 通用项目/制造运营`)**: One deterministic CPM/leveling core driving 5 isolated domain workspaces with 17 industry templates, domain-native terminology, workweek calendars (`5d / 6d / 7d`), `@数字员工` quick commands, and URL deep-linking (`?domain=software|integration|research|general`);
  - **Role Manpower Workload Matrix & Zero-Delay Role Peak-Shaving (`排人力/工时 & 岗位一键错峰`)**: Computes per-role Man-Days (`人天`), standardized FTE Person-Months (`折合人月`), and monthly concurrency peaks; supports per-role headcount redline caps and 1-click zero-delay role concurrency smoothing across non-critical slack (`TF > 0`);
  - **Cross-Domain Role Swimlane Roadmap (`角色泳道图`) & Multi-Table Project Deliverables**: Renders milestone ribbons + non-overlapping role swimlane cards (`svg_role_roadmap`) and exports domain-authentic 3-chapter Schedule + Manpower Matrix + Resource/Compute/Grant Budget Markdown reports alongside Construction Chapters 3 & 4.
- **Chief-Engineer Flagship Suite (v2.7 — Six New Engineering Subsystems)**:
  - **`.gzp` / `.zpet` Open Container Round-Trip & Bill of Quantities (BoQ) Smart Matcher (`导入/导出 .gzp` & `清单智能挂量`)**: Native open `.gzp`/`.zpet` package import/export (ZIP/GZIP/ZLIB/SQLite + Glodon DRM v2 envelope header diagnostics) plus 16-domain semantic matching that automatically maps Excel/CSV Bill of Quantities items (`项目编码/项目名称/计量单位/工程量`) onto schedule tasks;
  - **1-Click Peak-Shaving Resource Leveling & Concrete/Aggregate Supply Balance (`一键削峰填谷 & 骨料平衡核算`)**: Zero-delay coordinate-descent resource leveling shifting non-critical tasks within Total Float (`TF > 0`), monthly batching-plant capacity redline alerts, and derived concrete cementitious/manufactured-sand/crushed-stone/raw-quarry tonnage balance;
  - **Master Schedule ⇄ Special Construction Plan Sub-Network Slicer & Task Refiner (`抽专项子网 & 工序拆细`)**: Extracts any WBS branch from a multi-hundred-task P6 `.xer` or Project `.mpp` master schedule into a standalone special-plan sub-schedule with locked master milestone redlines, and splits coarse tasks into 3 closed-sum craft sub-steps;
  - **Linear Time-Location Spacetime Slope Chart & Cumulative S-Curve / Banana Envelope (`时空斜率图 & S曲线/香蕉图`)**: Native `K0+000~...` station-vs-time progress slope chart with spatial step-distance collision warnings plus Earliest/Latest `ES/LS` cumulative Banana Envelope curves in both SVG/PNG/PDF and layered AutoCAD `.dxf` (`12_SCURVE_BANANA`, `13_SPACETIME_SLOPE`);
  - **`@数字员工` Natural-Language Schedule Mutator (`@数字员工 自然语言改图栏` & `zebra_mutate_schedule`)**: Multi-clause Chinese engineering commands (e.g. `国庆停工7天；把二衬工期压缩一半；混凝土月红线设为2200并一键削峰填谷`) with instant Before/After duration & peak-intensity diff and `Ctrl+Z` undo;
  - **Chapter 3 + Chapter 4 Linked Resource Configuration Tables (`第3+4章方案合册表`)**: Auto-generates Construction Plan Chapter 4 Tables `表4.1-1` (Monthly Labor by Trade), `表4.2-1` (Primary Machinery Mobilization), `表4.3-1` (Monthly Main Materials & Sand/Gravel Supply), and `表4.4-1` (Survey & Testing Instruments) alongside Excel Sheet 4.
- **Zebra-Grade Field Control & Monthly Construction Intensity Suite (v2.6)**:
  - **Multi-Resource Task Quantities, Co-Axial Monthly Construction Intensity Histograms & Batching Plant Sizing (`挂量/强度 & 施工强度图`)**: Automatically classifies or attaches multi-material quantities per activity (Concrete `m³`, Earthwork `m³`, Rebar/Steel `t`, Cement/Grout `t`, Waterproof/Surface `m²`), prorates strictly across active working days into calendar months (100% sum closure), renders co-axial monthly intensity histograms in SVG/PNG/PDF and AutoCAD `.dxf` (`11_INTENSITY_CHART`), exports Excel Sheet 3 + Plan Table `3.2-1`, and sizes peak-month batching plants & primary machinery (`K = 1.15`);
  - **Upper Split-Timeline Dependency Arrows & Parallel Critical Paths (`逻辑连线`)**: Live red/blue dependency connector arrows directly overlaid on the upper spreadsheet timeline plus automatic parallel critical path detection;
  - **Dual-Code Network Frontline & 1-Click Straighten (`前锋线纠偏`)**: Renders jagged progress frontlines across Gantt, `JGJ/T 121` Dual-Code Time-Scaled Network, and AutoCAD `.dxf` (`10_FRONTLINE`), plus 1-click frontline straightening to forecast downstream finish shifts;
  - **WBS Partition Swimlanes & Parent-Child Folded Network (`分区泳道 & 父子折叠`)**: Isolates top-level WBS sections into clean horizontal network swimlanes and syncs table section folding to collapse sub-networks into executive parent arrows;
  - **Weekly / Monthly Period Slicer (`周/月计划截取`)**: Slices any date window into a zoomed-in Period Gantt SVG and structured crew/quantity dispatch Markdown sheet;
  - **`JGJ/T 121` Network Logic Doctor (`逻辑体检医生`)**: Detects dangling open-end sinks, unanchored open starts, excessive negative lags, and redundant transitive links with 1-click auto-closing;
  - **Deadline Back-Scheduling (`按完工日倒排开工`)**: Computes the exact latest must-start date backward from any target completion deadline respecting project workweeks and holiday breaks.
- **A0–A4 Engineering Sheet & Multi-Page PDF Printing**: Configure `A0`–`A4` landscape/portrait sheets with engineering title blocks and automatic multi-page Gantt row pagination with repeated table headers.

---

## 🔍 Glama MCP Directory & Online Inspector

You can inspect OpenZebra's 7 MCP tool schemas (`zebra_generate_from_template`, `zebra_import_and_convert`, `zebra_build_custom_schedule`, `zebra_mutate_schedule`, `zebra_extract_subschedule`, `zebra_attach_boq`, `zebra_domain_toolkit`) on the [Glama MCP Server Directory](https://glama.ai/mcp/servers/yqy624/open-zebra):
- Browse the server's tools, input schemas, and check its quality score at [glama.ai/mcp/servers/yqy624/open-zebra](https://glama.ai/mcp/servers/yqy624/open-zebra);
- Test MCP JSON-RPC calls interactively using [Glama MCP Inspector](https://glama.ai/mcp/inspector).

---

## 📄 License & Commercial / Custom Engineering Support

Licensed under **`AGPL-3.0-only`** (see [LICENSE](./LICENSE)). Free for engineers, construction teams, researchers, and open-source use.

For **closed-source commercial embedding (dual-licensing)**, **private enterprise deployment**, or **custom construction schedule / CAD drawing / AI Agent workflow customization**, feel free to open an issue on [GitHub Issues](https://github.com/yqy624/open-zebra/issues) or contact **`861909924@qq.com`**.
