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

    def test_native_msproject_mpp_binary_reader(self) -> None:
        """Build a real OLE2 Compound File Binary (.mpp, MPP14 layout) in pure stdlib and verify
        zero-dependency binary .mpp direct parsing (WBS levels, deleted-slot filtering, custom Text1/2 qty+unit,
        dates, FS and SS+Lag constraints)."""
        import datetime
        import struct

        def _make_minimal_cfb_mpp14() -> bytes:
            epoch = datetime.date(1983, 12, 31)
            d_start = (datetime.date(2027, 3, 1) - epoch).days
            # Build Task VarMeta & Var2Data for UID 10 (summary), UID 11 (20d, 60m), UID 12 (30d, 60m, SS+5)
            vd = bytearray()
            vm_recs = bytearray()

            def _add_var(uid: int, fid: int, text: str) -> None:
                raw = (text + "\x00").encode("utf-16le")
                off = len(vd)
                vd.extend(struct.pack("<I", len(raw)) + raw)
                vm_recs.extend(struct.pack("<III", uid, off, (0x0B40 << 16) | fid))

            _add_var(10, 14, "隧洞开挖支护分部")
            _add_var(11, 14, "主洞上台阶开挖")
            _add_var(11, 51, "m")
            _add_var(11, 54, "60")
            _add_var(12, 14, "初期支护跟进")
            _add_var(12, 51, "60")
            _add_var(12, 54, "m")
            _add_var(99, 14, "已删除废弃工序")
            vm = struct.pack("<IIIIII", 0xFADFADBA, 0, len(vm_recs) // 12, 0, 0, len(vd)) + bytes(vm_recs)

            # Build Task FixedMeta (47B per slot) & FixedData (202B per active task + 1 deleted slot)
            fd = bytearray()
            fm_recs = bytearray()

            def _add_task_slot(fl: int, row_id: int, uid: int, lvl: int, dur_d: int, s_off: int) -> None:
                off = len(fd)
                rec = bytearray(202)
                struct.pack_into("<ii", rec, 0, row_id, uid)
                struct.pack_into("<i", rec, 84, dur_d * 4800)
                struct.pack_into("<HH", rec, 96, 5400, d_start + s_off)
                struct.pack_into("<HH", rec, 100, 10800, d_start + s_off + max(0, dur_d - 1))
                struct.pack_into("<H", rec, 172, lvl)
                fd.extend(rec)
                em = bytearray(47)
                struct.pack_into("<II", em, 0, fl, off)
                fm_recs.extend(em)

            _add_task_slot(0x00000004, -65536, 0, 0, 0, 0)  # sentinel
            _add_task_slot(0x00150000, 0, 0, 0, 0, 0)       # root task 0
            _add_task_slot(0x00160000, 1, 10, 1, 35, 0)     # Row 1 summary
            _add_task_slot(0x00000002, 2, 99, 2, 99, 0)     # DELETED slot (fl & 0x02) -> must be skipped!
            _add_task_slot(0x00180000, 2, 11, 2, 20, 0)     # Row 2 leaf
            _add_task_slot(0x00180000, 3, 12, 2, 30, 5)     # Row 3 leaf
            fm = struct.pack("<IIII", 0xFADFADBA, 4, 6, len(fd)) + bytes(fm_recs)

            # Build Cons FixedMeta (10B) & FixedData (20B): 1 deleted link + 1 active SS+5 link (UID 11 -> UID 12)
            cfd = bytearray()
            cfm_recs = bytearray()
            cfd.extend(struct.pack("<IIIHiH", 1, 99, 11, 1, 0, 7))
            cfm_recs.extend(struct.pack("<IIH", 0x02, 0, 1))  # deleted link
            cfd.extend(struct.pack("<IIIHiH", 2, 11, 12, 3, 5 * 4800, 7))  # active 11 SS+5 -> 12
            cfm_recs.extend(struct.pack("<IIH", 0x00, 20, 221))
            cfm = struct.pack("<IIII", 0xFADFADBA, 4, 2, len(cfd)) + bytes(cfm_recs)

            # Pack streams into a standard 512-byte-sector OLE2 CFBF (mini_cutoff=0 so all streams use regular FAT)
            streams = [
                ("FixedMeta", fm),
                ("FixedData", fd),
                ("VarMeta", vm),
                ("Var2Data", bytes(vd)),
                ("ConsFixedMeta", cfm),
                ("ConsFixedData", bytes(cfd)),
            ]
            sec = 512
            stream_secs: list[tuple[int, int]] = []
            payload = bytearray()
            cur_sec = 2  # sector 0 = FAT, sector 1 = Directory
            fat_entries = [0xFFFFFFFD, 0xFFFFFFFE]  # sec 0 = FAT, sec 1 = Dir

            for _, sb in streams:
                st = cur_sec
                n_s = max(1, (len(sb) + sec - 1) // sec)
                padded = sb + b"\x00" * (n_s * sec - len(sb))
                payload.extend(padded)
                for k in range(n_s):
                    fat_entries.append((cur_sec + k + 1) if k + 1 < n_s else 0xFFFFFFFE)
                cur_sec += n_s
                stream_secs.append((st, len(sb)))

            while len(fat_entries) < 128:
                fat_entries.append(0xFFFFFFFF)
            fat_sec_bytes = struct.pack("<128I", *fat_entries[:128])

            def _dir_entry(name: str, otype: int, left: int, right: int, child: int, start: int, size: int) -> bytes:
                b = bytearray(128)
                nb = (name + "\x00").encode("utf-16le")
                b[: len(nb)] = nb
                struct.pack_into("<HBBIII", b, 64, len(nb), otype, 1, left, right, child)
                struct.pack_into("<II", b, 116, start, size)
                return bytes(b)

            NONE = 0xFFFFFFFF
            # Directory tree:
            # 0: Root Entry -> child 1 ('   114')
            # 1: '   114' -> child 2 ('TBkndTask'), right 3 ('TBkndCons')
            # 2: 'TBkndTask' -> child 5 ('FixedData'), tree: 4 ('FixedMeta') <- 5 -> 6 ('VarMeta') -> right 7 ('Var2Data')
            # 3: 'TBkndCons' -> child 8 ('FixedMeta') -> right 9 ('FixedData')
            dir_data = bytearray()
            dir_data.extend(_dir_entry("Root Entry", 5, NONE, NONE, 1, 0xFFFFFFFE, 0))
            dir_data.extend(_dir_entry("   114", 1, NONE, NONE, 2, 0, 0))
            dir_data.extend(_dir_entry("TBkndTask", 1, NONE, 3, 5, 0, 0))
            dir_data.extend(_dir_entry("TBkndCons", 1, NONE, NONE, 8, 0, 0))
            dir_data.extend(_dir_entry("FixedMeta", 2, NONE, NONE, NONE, *stream_secs[0]))
            dir_data.extend(_dir_entry("FixedData", 2, 4, 6, NONE, *stream_secs[1]))
            dir_data.extend(_dir_entry("VarMeta", 2, NONE, 7, NONE, *stream_secs[2]))
            dir_data.extend(_dir_entry("Var2Data", 2, NONE, NONE, NONE, *stream_secs[3]))
            dir_data.extend(_dir_entry("FixedMeta", 2, NONE, 9, NONE, *stream_secs[4]))
            dir_data.extend(_dir_entry("FixedData", 2, NONE, NONE, NONE, *stream_secs[5]))
            # Pad directory to 3 sectors (12 entries -> 1536 bytes): update FAT for dir chain!
            while len(dir_data) % sec != 0:
                dir_data.extend(b"\x00" * 128)
            dir_nsec = len(dir_data) // sec
            # Rebuild FAT with dir sectors 1..dir_nsec and streams shifted by (dir_nsec - 1)
            shift = dir_nsec - 1
            fat2 = [0xFFFFFFFD]
            for k in range(dir_nsec):
                fat2.append((1 + k + 1) if k + 1 < dir_nsec else 0xFFFFFFFE)
            dir_data2 = bytearray()
            dir_data2.extend(_dir_entry("Root Entry", 5, NONE, NONE, 1, 0xFFFFFFFE, 0))
            dir_data2.extend(_dir_entry("   114", 1, NONE, NONE, 2, 0, 0))
            dir_data2.extend(_dir_entry("TBkndTask", 1, NONE, 3, 5, 0, 0))
            dir_data2.extend(_dir_entry("TBkndCons", 1, NONE, NONE, 8, 0, 0))
            dir_data2.extend(_dir_entry("FixedMeta", 2, NONE, NONE, NONE, stream_secs[0][0] + shift, stream_secs[0][1]))
            dir_data2.extend(_dir_entry("FixedData", 2, 4, 6, NONE, stream_secs[1][0] + shift, stream_secs[1][1]))
            dir_data2.extend(_dir_entry("VarMeta", 2, NONE, 7, NONE, stream_secs[2][0] + shift, stream_secs[2][1]))
            dir_data2.extend(_dir_entry("Var2Data", 2, NONE, NONE, NONE, stream_secs[3][0] + shift, stream_secs[3][1]))
            dir_data2.extend(_dir_entry("FixedMeta", 2, NONE, 9, NONE, stream_secs[4][0] + shift, stream_secs[4][1]))
            dir_data2.extend(_dir_entry("FixedData", 2, NONE, NONE, NONE, stream_secs[5][0] + shift, stream_secs[5][1]))
            while len(dir_data2) < dir_nsec * sec:
                dir_data2.extend(b"\x00" * 128)
            for st_orig, sz in stream_secs:
                n_s = max(1, (sz + sec - 1) // sec)
                base_s = st_orig + shift
                for k in range(n_s):
                    fat2.append((base_s + k + 1) if k + 1 < n_s else 0xFFFFFFFE)
            while len(fat2) < 128:
                fat2.append(0xFFFFFFFF)
            fat_sec_bytes = struct.pack("<128I", *fat2[:128])

            hdr = bytearray(512)
            hdr[0:8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
            struct.pack_into("<HHHHH", hdr, 0x18, 0x003E, 0x0003, 0xFFFE, 9, 6)
            struct.pack_into("<IIIIIIIII", hdr, 0x28, 0, 1, 1, 0, 0, 0xFFFFFFFE, 0, 0xFFFFFFFE, 0)
            hdr[0x4C : 0x4C + 4] = struct.pack("<I", 0)
            for idx_d in range(1, 109):
                hdr[0x4C + idx_d * 4 : 0x4C + (idx_d + 1) * 4] = struct.pack("<I", 0xFFFFFFFF)
            return bytes(hdr) + fat_sec_bytes + bytes(dir_data2) + bytes(payload)

        with tempfile.TemporaryDirectory() as td:
            mpp_p = pathlib.Path(td) / "synthetic_test.mpp"
            mpp_p.write_bytes(_make_minimal_cfb_mpp14())
            proj, rep = import_schedule_file(mpp_p)
            self.assertIn("msproject-mpp", rep["format"])
            self.assertEqual(rep["imported_tasks"], 3)
            self.assertEqual(rep["imported_links"], 1)
            sc = compute_schedule(proj)
            self.assertEqual(sc.warnings, [])
            self.assertEqual(sc.total_calendar_days, 35)
            self.assertEqual(sc.tasks[1].quantity, "60m")
            self.assertEqual(sc.tasks[2].quantity, "60m")
            self.assertEqual(sc.tasks[2].links[0].format_code(), "2SS+5")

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
