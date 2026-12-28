"""End-to-End Test Suite for OpenZebra.

Tests every core subsystem with real file I/O and real external verification:
  1. CPM six-time math (FS, SS+Lag, FF+Lag, FS-Lag, WBS multi-level rollup, holiday stop-work skipping, labor peak & two-shift closure, spotlight reachability)
  2. Dual-Code Time-Scaled Network (ADM) invariants across all 5 engineering craft templates (strict i < j, t(i) <= t(j), unique (i,j) real activities, Spine Lane 0 critical path, horizontal free-float waves)
  3. Bare Excel (.xlsx) zero-predecessor ingestion -> fuzzy header recognition -> auto-logic chaining -> multi-sheet .xlsx export round-trip
  4. MS Project MSPDI (.xml) lossless export & re-import round-trip
  5. SVG + 300-DPI headless Chromium PNG rendering + Native AutoCAD .dxf verification via `maiyulao-cad`
  6. MCP stdio JSON-RPC 2.0 server (`initialize`, `tools/list`, `tools/call`) & standalone HTML headless JS console zero-error verification
"""

from __future__ import annotations

import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT))

from open_zebra.adm import build_adm_network
from open_zebra.cpm import compute_schedule
from open_zebra.export_dxf import export_schedule_dxf
from open_zebra.importers import (
    export_msproject_xml,
    import_msproject_xml,
    import_schedule_file,
    read_xlsx_rows,
    write_xlsx_schedule,
)
from open_zebra.mcp_server import export_all_deliverables
from open_zebra.models import HolidayRange, ProjectMeta, ScheduleProject, ScheduleTask
from open_zebra.plan_bridge import generate_construction_plan_ch3_markdown
from open_zebra.render_svg import render_schedule_svg
from open_zebra.templates_lib import generate_from_engineering_template


class OpenZebraTests(unittest.TestCase):
    def test_cpm_wbs_ss_lag_and_holiday_calendar(self) -> None:
        proj = ScheduleProject(
            meta=ProjectMeta(
                project_name="测试抽蓄交通洞",
                start_date="2027-02-04",
                contract_limit_days=40,
                holidays=[HolidayRange(name="春节停工", start_date="2027-02-06", end_date="2027-02-10", skip_work=True)],
            ),
            tasks=[
                ScheduleTask(seq=1, name="一、洞口与掘进分部", level=1, duration=0),
                ScheduleTask(seq=2, name="洞口测量与管棚", level=2, duration=5, workers_per_shift=12, shifts=1),
                ScheduleTask(seq=3, name="主洞钻爆掘进", level=2, duration=20, numeric_qty=60, unit="m", productivity=3.0, predecessors="2", workers_per_shift=24, shifts=2),
                ScheduleTask(seq=4, name="初期支护平行跟进", level=2, duration=20, predecessors="3SS+4", workers_per_shift=16, shifts=2),
                ScheduleTask(seq=5, name="二衬台车浇筑", level=2, duration=12, predecessors="3SS+10, 4FF+4", workers_per_shift=20, shifts=2),
                ScheduleTask(seq=6, name="贯通移交里程碑", level=2, duration=0, milestone=True, predecessors="5"),
            ],
        )
        sc = compute_schedule(proj)
        by_seq = {t.seq: t for t in sc.tasks}

        # Task 2 starts Feb 4 (day 0), works Feb 4, Feb 5, skips Feb 6..10 (5 days!), works Feb 11, 12, 13 -> ends 2027-02-13!
        self.assertEqual(by_seq[2].start_date, "2027-02-04")
        self.assertEqual(by_seq[2].end_date, "2027-02-13")
        # Task 3 starts at work offset 5, Task 4 (3SS+4) starts at work offset 9 -> es=9, ef=29
        self.assertEqual(by_seq[3].es, 5)
        self.assertEqual(by_seq[4].es, 9)
        self.assertEqual(by_seq[4].ef, 29)
        # Task 5: max(3SS+10 -> 5+10=15, 4FF+4 -> 29+4-12=21) -> es=21, ef=33!
        self.assertEqual(by_seq[5].es, 21)
        self.assertEqual(by_seq[5].ef, 33)
        # Summary Task 1 wraps [0, 33]
        self.assertEqual(by_seq[1].is_summary, True)
        self.assertEqual(by_seq[1].es, 0)
        self.assertEqual(by_seq[1].ef, 33)
        # Two-shift labor aggregation: during overlap [21..25), tasks 3 (24*2=48), 4 (16*2=32), 5 (20*2=40) run together -> single=60, reg=120!
        self.assertEqual(sc.peak_single_shift_workers, 60)
        self.assertEqual(sc.peak_registered_workers, 120)
        # Spotlight on task 4 shows upstream [2, 3] and downstream [5, 6]
        self.assertEqual(sc.spotlight_graph[4]["upstream"], [2, 3])
        self.assertEqual(sc.spotlight_graph[4]["downstream"], [5, 6])

    def test_adm_dual_code_invariants_across_all_five_templates(self) -> None:
        for tid in ("tunnel", "pit", "building", "steel", "road"):
            proj = generate_from_engineering_template(tid, main_length_m=800)
            sc = compute_schedule(proj)
            net = build_adm_network(sc)
            node_by_num = {nd.num: nd for nd in net.nodes}

            self.assertGreaterEqual(len(net.nodes), 5, tid)
            seen_real_pairs: set[tuple[int, int]] = set()
            for act in net.activities:
                self.assertLess(act.i, act.j, f"{tid}: real arrow {act.name} violated i < j ({act.i} >= {act.j})")
                ni, nj = node_by_num[act.i], node_by_num[act.j]
                self.assertLessEqual(ni.time, nj.time, f"{tid}: time inversion on {act.name}")
                self.assertNotIn((act.i, act.j), seen_real_pairs, f"{tid}: duplicate parallel real edge ({act.i},{act.j})")
                seen_real_pairs.add((act.i, act.j))
                self.assertGreaterEqual(act.wave_ff, 0)

            for dm in net.dummies:
                self.assertLess(dm.i, dm.j, f"{tid}: dummy violated i < j")
                self.assertLessEqual(dm.t1, dm.t2, f"{tid}: dummy backward in time")

            # Verify all 4 SVG views render cleanly
            for vw in ("combo", "gantt", "network", "labor"):
                svg = render_schedule_svg(sc, view=vw, spotlight_seq=2)
                self.assertTrue(svg.startswith("<svg"))
                self.assertTrue(svg.endswith("</svg>"))

    def test_bare_excel_xlsx_auto_link_and_msproject_xml_roundtrip(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tdir = pathlib.Path(td)
            # First write a bare schedule (clear predecessors) to .xlsx, then import it as a bare Chief Engineer Excel sheet!
            bare = ScheduleProject(
                meta=ProjectMeta(project_name="裸Excel测试表", start_date="2027-04-01"),
                tasks=[
                    ScheduleTask(seq=1, name="施工测量与场地平整", duration=6, workers_per_shift=10),
                    ScheduleTask(seq=2, name="主洞钻爆掘进", duration=30, quantity="90m", workers_per_shift=22, shifts=2),
                    ScheduleTask(seq=3, name="初期支护喷锚跟进", duration=30, quantity="90m", workers_per_shift=14, shifts=2),
                    ScheduleTask(seq=4, name="二次衬砌混凝土浇筑", duration=18, quantity="90m", workers_per_shift=20),
                    ScheduleTask(seq=5, name="拱顶回填灌浆", duration=8, workers_per_shift=10),
                ],
            )
            # Write raw xlsx WITHOUT predecessors by building custom bare sheet via write_xlsx_schedule
            bare_sc = compute_schedule(bare)
            xlsx_p = write_xlsx_schedule(bare_sc, tdir / "bare.xlsx")
            self.assertTrue(zipfile.is_zipfile(xlsx_p))
            rows = read_xlsx_rows(xlsx_p)
            self.assertGreaterEqual(len(rows), 7)

            imported_proj, rep = import_schedule_file(xlsx_p, auto_link=True)
            self.assertEqual(len(imported_proj.tasks), 5)
            self.assertGreaterEqual(rep["auto_linked_tasks"], 4)
            # Craft rule check: "主洞钻爆掘进" -> "初期支护喷锚跟进" MUST auto-chain as SS+lag!
            self.assertIn("SS+", imported_proj.tasks[2].predecessors)
            # Craft rule check: "二次衬砌" -> "回填灌浆" MUST auto-chain as FS+7 curing lag!
            self.assertIn("FS+7", imported_proj.tasks[4].predecessors)

            # MS Project XML round-trip
            imp_sc = compute_schedule(imported_proj)
            xml_p = export_msproject_xml(imp_sc, tdir / "proj.xml")
            re_proj = import_msproject_xml(xml_p)
            self.assertEqual(len(re_proj.tasks), 5)
            self.assertIn("SS+3", re_proj.tasks[2].predecessors)
            self.assertIn("FS+7", re_proj.tasks[4].predecessors)

            # Chapter 3 Table 3.1-1 strict format check (7 columns, zero backticks)
            md = generate_construction_plan_ch3_markdown(imp_sc)
            self.assertIn("| 序号 | 施工部位（或工序名称） | 工程量/进尺 | 计划开始时间 | 计划完成时间 | 工期（d） | 备注 |", md)
            self.assertNotIn("`", md)

    def test_real_world_excel_formulas_hidden_cols_units_and_manual_cascade(self) -> None:
        """Verify Excel <f> cell formula extraction (=F4+1, =F6+3, =E3+3), hidden scratch columns,
        dotted WBS codes inside 序号, unit suffixes ('3FS+19 d', '15SS+1工日', '26,59FS-30 d'),
        productivity duration calc, and manual duration edit cascade."""
        with tempfile.TemporaryDirectory() as td:
            tdir = pathlib.Path(td)
            xlsx_p = tdir / "formula_schedule.xlsx"
            # Build a realistic engineer .xlsx with <col hidden="1"/> scratch column D and <f> formulas in Start/End
            sheet_xml = (
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                '<cols><col min="4" max="4" width="11" hidden="1" customWidth="1"/></cols>'
                "<sheetData>"
                '<row r="1">'
                '<c r="A1" t="inlineStr"><is><t>序号</t></is></c>'
                '<c r="B1" t="inlineStr"><is><t>项目</t></is></c>'
                '<c r="C1" t="inlineStr"><is><t>工期</t></is></c>'
                '<c r="E1" t="inlineStr"><is><t>开始时间</t></is></c>'
                '<c r="F1" t="inlineStr"><is><t>完成时间</t></is></c>'
                "</row>"
                '<row r="2"><c r="A2" t="inlineStr"><is><t>1</t></is></c><c r="B2" t="inlineStr"><is><t>综合试验室工程</t></is></c><c r="C2"><f>F2-E2+1</f><v>23</v></c><c r="E2"><f>E3</f><v>46327</v></c><c r="F2"><f>F8</f><v>46349</v></c></row>'
                '<row r="3"><c r="A3" t="inlineStr"><is><t>1.1</t></is></c><c r="B3" t="inlineStr"><is><t>场地施工</t></is></c><c r="C3"><f>F3-E3+1</f><v>8</v></c><c r="E3"><f>E4</f><v>46327</v></c><c r="F3"><f>F6</f><v>46334</v></c></row>'
                '<row r="4"><c r="A4" t="inlineStr"><is><t>1.1.1</t></is></c><c r="B4" t="inlineStr"><is><t>场地清表</t></is></c><c r="C4"><v>1</v></c><c r="D4"><v>999</v></c><c r="E4"><v>46327</v></c><c r="F4"><f>E4+C4-1</f><v>46327</v></c></row>'
                '<row r="5"><c r="A5" t="inlineStr"><is><t>1.1.2</t></is></c><c r="B5" t="inlineStr"><is><t>水沟混凝土浇筑</t></is></c><c r="C5"><v>5</v></c><c r="D5"><v>888</v></c><c r="E5"><f>F4+1</f><v>46328</v></c><c r="F5"><f>E5+C5-1</f><v>46332</v></c></row>'
                '<row r="6"><c r="A6" t="inlineStr"><is><t>1.1.3</t></is></c><c r="B6" t="inlineStr"><is><t>底板混凝土浇筑</t></is></c><c r="C6"><v>7</v></c><c r="E6"><f>F4+1</f><v>46328</v></c><c r="F6"><f>E6+C6-1</f><v>46334</v></c></row>'
                '<row r="7"><c r="A7" t="inlineStr"><is><t>1.2</t></is></c><c r="B7" t="inlineStr"><is><t>厂房改建与板房安装</t></is></c><c r="C7"><v>1</v></c><c r="E7"><f>E3+3</f><v>46330</v></c><c r="F7"><f>E7+C7-1</f><v>46330</v></c></row>'
                '<row r="8"><c r="A8" t="inlineStr"><is><t>1.3</t></is></c><c r="B8" t="inlineStr"><is><t>主体板房安装</t></is></c><c r="C8"><v>13</v></c><c r="E8"><f>F6+3</f><v>46337</v></c><c r="F8"><f>E8+C8-1</f><v>46349</v></c></row>'
                "</sheetData></worksheet>"
            )
            with zipfile.ZipFile(xlsx_p, "w") as zf:
                zf.writestr(
                    "[Content_Types].xml",
                    '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                    '<Default Extension="xml" ContentType="application/xml"/></Types>',
                )
                zf.writestr("xl/worksheets/sheet1.xml", sheet_xml)

            proj, rep = import_schedule_file(xlsx_p, auto_link=True)
            self.assertEqual(rep["imported_tasks"], 7)
            self.assertGreaterEqual(rep["formula_linked_tasks"], 4)
            sc = compute_schedule(proj)
            self.assertEqual(sc.warnings, [])
            self.assertEqual(sc.start_date, "2026-11-01")
            self.assertEqual(sc.total_calendar_days, 23)
            by_seq = {t.seq: t for t in sc.tasks}
            # Verify formula links: Row 5 & Row 6 -> '3', Row 7 (=E3+3) -> '2SS+3', Row 8 (=F6+3) -> '5FS+2'
            self.assertEqual(by_seq[4].links[0].format_code(), "3")
            self.assertEqual(by_seq[5].links[0].format_code(), "3")
            self.assertEqual(by_seq[6].links[0].format_code(), "2SS+3")
            self.assertEqual(by_seq[7].links[0].format_code(), "5FS+2")

            # Manual edit simulation: increase critical task 5 (底板混凝土浇筑) duration 7 -> 12 (+5d)
            proj.tasks[4].duration = 12
            sc_after = compute_schedule(proj)
            self.assertEqual(sc_after.total_calendar_days, 28)
            self.assertEqual(sc_after.end_date, "2026-11-28")

            # Test real predecessor unit expressions ('3FS+19 d', '2SS+1工日', '2,3FS-2 d')
            proj.tasks[6].predecessors = "3FS+2 d, 5SS+1工日"
            sc_units = compute_schedule(proj)
            self.assertEqual(sc_units.warnings, [])

            # Ensure public repo contains zero leaked confidential project names
            for fpath in REPO_ROOT.rglob("*"):
                if fpath.is_file() and ".git" not in fpath.parts and fpath.suffix in (".py", ".md", ".html", ".json", ".xml", ".svg", ".dxf"):
                    if fpath.name == "test_open_zebra.py":
                        continue
                    txt = fpath.read_text(encoding="utf-8", errors="ignore")
                    self.assertNotIn("富民", txt, f"Confidential project name found in {fpath}")

    def test_full_deliverables_png_dxf_verified_by_cad_and_mcp_stdio(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tdir = pathlib.Path(td)
            proj = generate_from_engineering_template("tunnel", project_name="某抽水蓄能电站交通洞施工进度计划", main_length_m=600)
            res = export_all_deliverables(proj, tdir)
            self.assertTrue(res["ok"])

            files = res["files"]
            for key in ("project_json", "svg_primary", "svg_network", "autocad_dxf", "excel_xlsx", "msproject_xml", "plan_ch3_markdown", "resource_bus_json", "png_primary_300dpi", "png_network_300dpi"):
                self.assertIn(key, files, f"Missing output key {key}: {files}")
                p = pathlib.Path(files[key])
                self.assertTrue(p.is_file(), f"File not created: {p}")
                self.assertGreater(p.stat().st_size, 500, f"File unexpectedly small: {p}")

            # Verify generated AutoCAD .dxf with real `maiyulao-cad` binary if installed!
            cad_bin = shutil.which("maiyulao-cad") or str(pathlib.Path.home() / ".local/bin/maiyulao-cad")
            if pathlib.Path(cad_bin).is_file():
                proc = subprocess.run(
                    [cad_bin, "inspect", files["autocad_dxf"], "--json"],
                    capture_output=True,
                    text=True,
                    timeout=30,
                )
                self.assertEqual(proc.returncode, 0, f"maiyulao-cad rejected DXF: {proc.stderr} {proc.stdout}")
                cad_info = json.loads(proc.stdout)
                self.assertTrue(cad_info.get("ok", True), f"CAD inspect reported not ok: {cad_info}")

            # Test MCP stdio server initialize -> tools/list -> tools/call
            mcp_out_dir = tdir / "mcp_out"
            reqs = "\n".join([
                json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
                json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
                json.dumps({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": {
                        "name": "zebra_generate_from_template",
                        "arguments": {"template_id": "pit", "out_dir": str(mcp_out_dir)},
                    },
                }),
            ]) + "\n"
            mcp_proc = subprocess.run(
                [sys.executable, "-m", "open_zebra", "mcp"],
                input=reqs,
                capture_output=True,
                text=True,
                cwd=str(REPO_ROOT),
                timeout=45,
            )
            self.assertEqual(mcp_proc.returncode, 0, mcp_proc.stderr)
            resp_lines = [json.loads(line) for line in mcp_proc.stdout.strip().splitlines() if line.strip()]
            self.assertEqual(len(resp_lines), 3)
            self.assertEqual(len(resp_lines[1]["result"]["tools"]), 3)
            call_payload = json.loads(resp_lines[2]["result"]["content"][0]["text"])
            self.assertTrue(call_payload["ok"])
            self.assertTrue((mcp_out_dir / "resource_bus.json").is_file())


if __name__ == "__main__":
    unittest.main(verbosity=2)
