# 🦓 OpenZebra（开源斑马级工程进度计划引擎）

**English** | [简体中文](./README_ZH.md)

**No commercial Zebra Progress (¥3,000/yr + cloud login) or MS Project needed.** Drop in an Excel schedule—or ask any AI Agent in one sentence—to deterministically compute Critical Path Method (CPM) schedules and export **WBS Gantt Charts + Chinese National-Standard Dual-Code Time-Scaled Network Diagrams (双代号时标网络图, JGJ/T 121) + Co-axial Labor Dynamic Curves + Multi-Layer AutoCAD `.dxf` Drawings + MS Project `.xml`**.

**100% Local & Offline · Zero External Python/JS Dependencies · Ready for Claude Code / Cursor / Codex / Antigravity / QuickAgent**

![OpenZebra 3-Chart Co-axial Engineering Drawing](./docs/showcase_combo.png)

---

## ✨ Why OpenZebra?

1. **Synchronized "1-Table, 3-Charts" Engineering View**:
   - **WBS Hierarchical Gantt Chart** with summary rollups, milestones (`◆`), stop-work holiday shading, and progress frontline (`前锋线`);
   - **Dual-Code Time-Scaled Network Diagram (`双代号时标网络图`)** with strictly topological circle event nodes (`①→②`, `i < j`), double-red critical spine, **horizontal wavy free-float lines (`水平波形线 FF`)**, and dashed dummy/lag connectors (`虚工作`);
   - **Co-axial Daily Labor Dynamic Curve** directly underneath the shared time scale, tracking both single-shift concurrent peak crew and two-shift registered crew totals.
2. **Chief-Engineer UX (MS Project Speed + Zebra Convenience)**:
   - Drag & drop **native Microsoft Project binary `.mpp` / `.xml`, Excel (`.xlsx`/`.xls`/`.csv`), or exported schedule `.pdf`**: parses `.mpp` OLE2 binary streams and Excel cell formulas (`=F4+1`, `=E3+3`) directly into live `FS` / `SS+Lag` dependencies with zero Java/third-party packages;
   - Inline spreadsheet cells accept shorthand like `1`, `1SS+5`, `3FS-2`, `2FF+4` with instant downstream recalculation;
   - **Single-Path Spotlight (`单线聚光灯`)**: click any activity row or arrow to highlight its entire upstream + downstream dependency chain while dimming unrelated clutter.
3. **True Engineering Deliverables**:
   - **Native Multi-Layer AutoCAD `.dxf`** (`0_TITLE_BLOCK`, `1_TIME_AXIS`, `2_WBS_TABLE`, `3_CRITICAL_PATH`, `4_NORMAL_WORK`, `5_WAVE_FF`, `6_DUMMY_WORK`, `7_EVENT_NODES`, `8_LABOR_CURVE`, `9_TEXT_NOTES`);
   - **300-DPI Crisp PNG & Vector SVG / A3 PDF** ready to embed straight into Word `.docx` construction organization designs (`施工组织设计 / 危大工程专项施工方案`);
   - **Lossless MS Project (`.xml` MSPDI) & Multi-Sheet Excel (`.xlsx`)** bidirectional import/export;
   - **Construction Plan Chapter 3 Bridge**: auto-generates locked 7-column `表3.1-1 施工计划工期表` Markdown + `resource_bus.json`.
4. **Zero-Dependency & USB-Portable**:
   - Python core uses **only Python 3 standard library** (`dependencies = []`);
   - `web/open-zebra.html` runs **100% standalone offline** by double-clicking in any browser (even parses `.xlsx` and exports `.dxf` pure client-side!).

![OpenZebra Interactive Workbench](./docs/showcase_workbench.png)

---

## 🚀 One-Sentence Install for Any AI Agent

Paste this prompt into **Claude Code, Cursor, Codex, Antigravity, Windsurf, or Cline**:

```text
Clone https://github.com/yqy624/open-zebra , run ./install.sh, register `open-zebra mcp` as an MCP server (or CLI skill), generate a sample 600m tunnel construction schedule with Gantt + Dual-Code Time-Scaled Network + AutoCAD DXF to verify, and show me the outputs.
```

### Manual CLI & MCP Quickstart

```bash
git clone https://github.com/yqy624/open-zebra.git
cd open-zebra
./install.sh

# 1. Generate full deliverables from an engineering craft template (tunnel | pit | building | steel | road)
open-zebra template --type tunnel --name "交通洞施工总进度计划" --length 600 --start 2027-03-01 --out-dir ./out

# 2. Drop in any Excel (.xlsx/.xls/.csv), MS Project (.xml), or schedule PDF and auto-chain logic -> PNG + SVG + DXF + XML
open-zebra import ./schedule.xlsx --out-dir ./out

# 3. Export a zero-install single-file offline HTML workbench for USB / meeting room projection
open-zebra bundle-html -o ./OpenZebra-Workbench.html

# 4. Run as an MCP stdio server
open-zebra mcp
```

---

## 📄 License

Licensed under **`AGPL-3.0-only`** (see [LICENSE](./LICENSE)). Free for engineers, researchers, and open-source use. For closed-source commercial embedding or enterprise licensing, please open an issue on [GitHub Issues](https://github.com/yqy624/open-zebra/issues).
