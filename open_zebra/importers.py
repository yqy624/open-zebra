"""Zero-dependency Excel (.xlsx/.csv/TSV), MS Project (.xml MSPDI), and .gzp interoperability.

Uses only Python 3 standard library (`zipfile`, `xml.etree.ElementTree`, `csv`, `sqlite3`)
so OpenZebra runs everywhere with zero `pip` C-extension or third-party dependencies.
"""

from __future__ import annotations

import csv
import datetime
import io
import json
import math
import pathlib
import re
import shutil
import sqlite3
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from typing import Any

from .cpm import ComputedSchedule, compute_schedule, normalize_predecessor_expr, parse_date
from .models import ProjectMeta, ScheduleProject, ScheduleTask
from .mpp_reader import import_msproject_mpp
from .templates_lib import auto_link_bare_tasks

_XLSX_NS = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
_MSP_NS = "http://schemas.microsoft.com/project"


def _col_letters_to_idx(letters: str) -> int:
    idx = 0
    for ch in letters.upper():
        if "A" <= ch <= "Z":
            idx = idx * 26 + (ord(ch) - ord("A") + 1)
    return max(0, idx - 1)


def _idx_to_col_letters(idx0: int) -> str:
    n = idx0 + 1
    out = []
    while n > 0:
        n, rem = divmod(n - 1, 26)
        out.append(chr(ord("A") + rem))
    return "".join(reversed(out))


def _excel_serial_to_iso(val_str: str) -> str:
    """Convert Excel 1900 date serial (e.g. 46447) to YYYY-MM-DD if plausible."""
    try:
        num = float(val_str)
    except (TypeError, ValueError):
        return ""
    if 35000 <= num <= 65000:
        dt = datetime.date(1899, 12, 30) + datetime.timedelta(days=int(round(num)))
        return dt.isoformat()
    return ""


def _clean_float_str(val_str: str) -> str:
    """Clean IEEE-754 Excel float artifacts like '1297.4000000000001' -> '1297.4'."""
    s = val_str.strip()
    if not s:
        return ""
    if re.match(r"^[+-]?\d+\.\d+$", s):
        try:
            f = float(s)
            rounded = round(f, 4)
            if abs(f - rounded) < 1e-7:
                return f"{rounded:g}"
        except ValueError:
            pass
    return s


def read_xlsx_sheet_rich(
    path: pathlib.Path | str,
) -> tuple[list[list[str]], list[list[str]], list[int], set[int]]:
    """Read the first non-empty worksheet of an .xlsx file, preserving visible values, cell formulas,
    1-based Excel row numbers, and skipping `<col hidden="1"/>` scratch columns."""
    p = pathlib.Path(path)
    with zipfile.ZipFile(p, "r") as zf:
        names = set(zf.namelist())
        shared_strings: list[str] = []
        if "xl/sharedStrings.xml" in names:
            ss_root = ET.fromstring(zf.read("xl/sharedStrings.xml"))
            for si in ss_root.findall(f".//{{{_XLSX_NS}}}si"):
                texts = [t.text or "" for t in si.findall(f".//{{{_XLSX_NS}}}t")]
                shared_strings.append("".join(texts))

        sheet_candidates = sorted(
            n for n in names if n.startswith("xl/worksheets/sheet") and n.endswith(".xml")
        )
        if not sheet_candidates:
            raise ValueError("Excel 文件中未找到工作表 (xl/worksheets/sheet*.xml)")

        for sheet_name in sheet_candidates:
            s_root = ET.fromstring(zf.read(sheet_name))
            hidden_cols: set[int] = set()
            for col_el in s_root.findall(f".//{{{_XLSX_NS}}}cols/{{{_XLSX_NS}}}col"):
                if col_el.attrib.get("hidden") in ("1", "true", "True"):
                    c_min = int(col_el.attrib.get("min", "0") or "0")
                    c_max = int(col_el.attrib.get("max", str(c_min)) or str(c_min))
                    for c1 in range(max(1, c_min), max(c_min, c_max) + 1):
                        hidden_cols.add(c1 - 1)

            rows_out: list[list[str]] = []
            formulas_out: list[list[str]] = []
            excel_rows_out: list[int] = []

            for row_idx_fallback, row_el in enumerate(
                s_root.findall(f".//{{{_XLSX_NS}}}sheetData/{{{_XLSX_NS}}}row"), 1
            ):
                r_num = int(row_el.attrib.get("r", str(row_idx_fallback)) or row_idx_fallback)
                cells_map: dict[int, str] = {}
                forms_map: dict[int, str] = {}
                max_col = -1
                for c_el in row_el.findall(f"{{{_XLSX_NS}}}c"):
                    ref = c_el.attrib.get("r", "")
                    m = re.match(r"^([A-Za-z]+)", ref)
                    col_idx = _col_letters_to_idx(m.group(1)) if m else (max_col + 1)
                    max_col = max(max_col, col_idx)
                    if col_idx in hidden_cols:
                        continue
                    c_type = c_el.attrib.get("t", "")
                    f_el = c_el.find(f"{{{_XLSX_NS}}}f")
                    v_el = c_el.find(f"{{{_XLSX_NS}}}v")
                    is_el = c_el.find(f"{{{_XLSX_NS}}}is")
                    val = ""
                    if c_type == "s" and v_el is not None and v_el.text is not None:
                        s_idx = int(v_el.text)
                        if 0 <= s_idx < len(shared_strings):
                            val = shared_strings[s_idx]
                    elif c_type == "inlineStr" and is_el is not None:
                        val = "".join(t.text or "" for t in is_el.findall(f".//{{{_XLSX_NS}}}t"))
                    elif v_el is not None and v_el.text is not None:
                        val = _clean_float_str(v_el.text.strip())
                    cells_map[col_idx] = val.strip()
                    if f_el is not None and f_el.text:
                        forms_map[col_idx] = f_el.text.strip()
                if max_col >= 0:
                    row_vals = [cells_map.get(i, "") for i in range(max_col + 1)]
                    row_forms = [forms_map.get(i, "") for i in range(max_col + 1)]
                    if any(x for x in row_vals) or any(x for x in row_forms):
                        rows_out.append(row_vals)
                        formulas_out.append(row_forms)
                        excel_rows_out.append(r_num)
            if rows_out:
                return rows_out, formulas_out, excel_rows_out, hidden_cols
    return [], [], [], set()


def read_xlsx_rows(path: pathlib.Path | str) -> list[list[str]]:
    """Read the first non-empty worksheet of an .xlsx file into a 2D list of strings."""
    rows, _, _, _ = read_xlsx_sheet_rich(path)
    return rows


def write_xlsx_schedule(sched: ComputedSchedule, out_path: pathlib.Path | str) -> pathlib.Path:
    """Write a genuine multi-sheet .xlsx workbook (Sheet 1: 施工计划工期表, Sheet 2: 每日劳动力曲线数据) using pure stdlib."""
    out = pathlib.Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    sheet1_rows: list[list[Any]] = [
        [sched.meta.project_name],
        [
            f"计划开工：{sched.start_date}",
            f"计划竣工：{sched.end_date}",
            f"总工期：{sched.total_calendar_days}日历天（{sched.total_work_days}作业天）",
            f"单班高峰人数：{sched.peak_single_shift_workers}人",
            f"在册总人数峰值：{sched.peak_registered_workers}人",
        ],
        [
            "序号",
            "WBS编码",
            "大纲层级",
            "施工部位（或工序名称）",
            "工程量/进尺",
            "工期(d)",
            "前置逻辑关系",
            "计划开始时间",
            "计划完成时间",
            "总时差TF(d)",
            "自由时差FF(d)",
            "是否关键工序",
            "单班人数",
            "班制",
            "主控机械/备注",
        ],
    ]
    for t in sched.tasks:
        note_combo = " · ".join(x for x in (t.equipment, t.note) if x)
        sheet1_rows.append([
            t.seq,
            t.wbs,
            t.level,
            ("  " * (t.level - 1)) + t.name,
            t.quantity,
            t.duration,
            ", ".join(l.format_code() for l in t.links) if t.links else t.predecessors_raw,
            t.start_date,
            t.end_date,
            t.tf,
            t.ff,
            "关键" if (t.is_critical and not t.is_summary) else ("分部汇总" if t.is_summary else "非关键"),
            t.workers_per_shift if not t.is_summary else "",
            f"{t.shifts}班制" if not t.is_summary else "",
            note_combo,
        ])

    sheet2_rows: list[list[Any]] = [
        ["作业日序号", "单班同时作业人数(人)", "白夜两班在册总人数(人)"],
    ]
    for idx, (w_single, w_reg) in enumerate(zip(sched.daily_single_shift_workers, sched.daily_registered_workers), 1):
        sheet2_rows.append([idx, w_single, w_reg])

    def _xml_escape(s: str) -> str:
        return (
            s.replace("&", "&amp;")
            .replace("<", "&lt;")
            .replace(">", "&gt;")
            .replace('"', "&quot;")
        )

    def _build_sheet_xml(rows: list[list[Any]]) -> bytes:
        lines = [
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
            f'<worksheet xmlns="{_XLSX_NS}"><sheetData>',
        ]
        for r_idx, row in enumerate(rows, 1):
            lines.append(f'<row r="{r_idx}">')
            for c_idx, val in enumerate(row):
                ref = f"{_idx_to_col_letters(c_idx)}{r_idx}"
                if isinstance(val, (int, float)) and not isinstance(val, bool):
                    lines.append(f'<c r="{ref}"><v>{val}</v></c>')
                else:
                    s = _xml_escape(str(val if val is not None else ""))
                    lines.append(f'<c r="{ref}" t="inlineStr"><is><t xml:space="preserve">{s}</t></is></c>')
            lines.append("</row>")
        lines.append("</sheetData></worksheet>")
        return "".join(lines).encode("utf-8")

    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        '<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        "</Types>"
    )
    root_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
        "</Relationships>"
    )
    workbook_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<workbook xmlns="{_XLSX_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        "<sheets>"
        '<sheet name="施工计划工期表" sheetId="1" r:id="rId1"/>'
        '<sheet name="劳动力动态曲线数据" sheetId="2" r:id="rId2"/>'
        "</sheets></workbook>"
    )
    wb_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>'
        "</Relationships>"
    )

    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("[Content_Types].xml", content_types)
        zf.writestr("_rels/.rels", root_rels)
        zf.writestr("xl/workbook.xml", workbook_xml)
        zf.writestr("xl/_rels/workbook.xml.rels", wb_rels)
        zf.writestr("xl/worksheets/sheet1.xml", _build_sheet_xml(sheet1_rows))
        zf.writestr("xl/worksheets/sheet2.xml", _build_sheet_xml(sheet2_rows))

    return out


def _infer_level_from_text(wbs_str: str, name_str: str, explicit_lvl: str = "") -> int:
    if explicit_lvl.strip().isdigit():
        return max(1, min(6, int(explicit_lvl.strip())))
    w = wbs_str.strip()
    if re.match(r"^\d+(\.\d+)+$", w):
        return min(6, w.count(".") + 1)
    raw_name = name_str
    stripped = raw_name.lstrip(" \t　")
    indent_spaces = len(raw_name) - len(stripped)
    if re.match(r"^[一二三四五六七八九十]+[、.．]", stripped):
        return 1
    if re.match(r"^（[一二三四五六七八九十]+）", stripped) or re.match(r"^\d+\.\d+\b", stripped):
        return 2
    if indent_spaces >= 4:
        return 3
    if indent_spaces >= 2:
        return 2
    return 1


def parse_tabular_rows_to_project(
    rows: list[list[str]],
    project_name_hint: str = "Excel导入施工进度计划",
    auto_link: bool = True,
    formulas: list[list[str]] | None = None,
    excel_row_nums: list[int] | None = None,
    hidden_cols: set[int] | None = None,
) -> tuple[ScheduleProject, dict[str, Any]]:
    """Smart zero-template Excel/CSV/Clipboard table parser with Excel cell-formula dependency extraction,
    fuzzy header recognition, WBS outline parsing, productivity duration calc, and date reverse-linking."""
    if not rows:
        raise ValueError("导入表格为空，未检测到任何工序数据行")

    header_row_idx = -1
    col_map: dict[str, int] = {}
    hidden_set = hidden_cols or set()

    header_patterns = {
        "wbs": r"^(wbs|大纲编码|大纲数字|大纲号|分级编码|项目编码)$",
        "level": r"^(层级|大纲级别|大纲层级|level|outline)$",
        "seq": r"^(序号|标识号|编号|id|no\.?|任务号)$",
        "name": r"(工序|任务名|工作名|施工部位|分部分项|名称|项目|task|activity)",
        "unit": r"^(单位|计量单位|unit)$",
        "quantity": r"(工程量|进尺|数量|方量|工作量|长度|面积|体积|重量|qty)",
        "productivity": r"(施工强度|日进尺|日工效|工效|速率|指标|productivity)",
        "duration": r"(工期|天数|历时|持续时间|作业天|日历天|duration|days)",
        "pred": r"(前置|紧前|逻辑关系|依赖|predecessor)",
        "start": r"(开始|开工|start)",
        "end": r"(完成|结束|竣工|完工|finish|end)",
        "workers": r"(人数|劳动力|作业人员|班组人数|工人数|workers|labor)",
        "shifts": r"(班制|班次|shifts)",
        "note": r"(备注|机械|主控设备|说明|note|remark|equipment)",
    }

    title_from_banner = ""
    header_unit_hint = ""
    for r_i, row in enumerate(rows[:10]):
        non_empty = [c.strip() for idx_c, c in enumerate(row) if idx_c not in hidden_set and c.strip()]
        if len(non_empty) == 1 and len(non_empty[0]) >= 6 and ("计划" in non_empty[0] or "工程" in non_empty[0] or "横道图" in non_empty[0]):
            title_from_banner = non_empty[0]
        candidate_map: dict[str, int] = {}
        for c_i, cell in enumerate(row):
            if c_i in hidden_set:
                continue
            clean = re.sub(r"\s+", "", cell.lower())
            if not clean:
                continue
            for field_key, pat in header_patterns.items():
                if field_key not in candidate_map and re.search(pat, clean, re.I):
                    candidate_map[field_key] = c_i
                    if field_key == "quantity":
                        m_u = re.search(r"[（(]([A-Za-z㎡³²]+)[)）]", cell)
                        if m_u:
                            header_unit_hint = m_u.group(1)
                    break
        if "name" in candidate_map and (len(candidate_map) >= 2):
            header_row_idx = r_i
            col_map = candidate_map
            break

    # Fallback if table has no header row at all: assume visible columns [序号?, 工序名, 工期, 前置?]
    if header_row_idx < 0:
        vis_cols = [c_i for c_i in range(len(rows[0])) if c_i not in hidden_set]
        first = [rows[0][c_i] for c_i in vis_cols]
        if len(first) >= 2 and re.match(r"^\d+(?:\.\d+)*$", first[0].strip()):
            col_map = {"seq": vis_cols[0], "name": vis_cols[1]}
            if len(vis_cols) >= 3:
                col_map["duration"] = vis_cols[2]
            if len(vis_cols) >= 4:
                col_map["pred"] = vis_cols[3]
        elif vis_cols:
            col_map = {"name": vis_cols[0]}
            if len(vis_cols) >= 2:
                col_map["duration"] = vis_cols[1]
            if len(vis_cols) >= 3:
                col_map["pred"] = vis_cols[2]
        data_start_idx = 0
    else:
        data_start_idx = header_row_idx + 1

    data_rows = rows[data_start_idx:]
    data_formulas = formulas[data_start_idx:] if (formulas and len(formulas) == len(rows)) else None
    data_excel_rows = excel_row_nums[data_start_idx:] if (excel_row_nums and len(excel_row_nums) == len(rows)) else None

    def _get(r: list[str], key: str) -> str:
        idx = col_map.get(key, -1)
        return r[idx] if (0 <= idx < len(r)) else ""

    def _get_f(f_row: list[str] | None, key: str) -> str:
        if not f_row:
            return ""
        idx = col_map.get(key, -1)
        return f_row[idx] if (0 <= idx < len(f_row)) else ""

    def _norm_date(raw_d: str) -> str:
        s = raw_d.strip()
        if not s:
            return ""
        serial_iso = _excel_serial_to_iso(s)
        if serial_iso:
            return serial_iso
        s2 = s[:10].replace("/", "-").replace(".", "-").replace("年", "-").replace("月", "-").replace("日", "")
        m = re.match(r"^(\d{4})-(\d{1,2})-(\d{1,2})", s2)
        if m:
            try:
                return datetime.date(int(m.group(1)), int(m.group(2)), int(m.group(3))).isoformat()
            except ValueError:
                return ""
        return ""

    raw_id_to_seq: dict[str, int] = {}
    excel_row_to_idx: dict[int, int] = {}
    tasks: list[ScheduleTask] = []
    parsed_dates: list[tuple[str, str]] = []
    explicit_durations: list[bool] = []
    raw_preds: list[str] = []
    task_start_formulas: list[str] = []
    task_end_formulas: list[str] = []
    has_any_outline_wbs = False

    for row_offset, r in enumerate(data_rows):
        name_val = _get(r, "name")
        if not name_val or not name_val.strip():
            continue
        if name_val.strip() in ("合计", "总计", "编制说明"):
            continue
        task_idx = len(tasks)
        seq_num = task_idx + 1
        orig_seq = _clean_float_str(_get(r, "seq").strip())
        wbs_val = _clean_float_str(_get(r, "wbs").strip())

        # Support WBS outline numbers stored directly inside the '序号' column (e.g. '1', '1.1', '1.1.1')
        if not wbs_val and orig_seq and re.match(r"^\d+\.\d+(?:\.\d+)*$", orig_seq):
            wbs_val = orig_seq
            has_any_outline_wbs = True
        elif wbs_val and "." in wbs_val:
            has_any_outline_wbs = True

        if orig_seq:
            raw_id_to_seq[orig_seq] = seq_num
        if wbs_val and ("." in wbs_val or wbs_val not in raw_id_to_seq):
            raw_id_to_seq[wbs_val] = seq_num
        if data_excel_rows and row_offset < len(data_excel_rows):
            ex_r = data_excel_rows[row_offset]
            excel_row_to_idx[ex_r] = task_idx
            raw_id_to_seq.setdefault(str(ex_r), seq_num)

        lvl = _infer_level_from_text(wbs_val, name_val, _get(r, "level"))
        if len(tasks) >= 1 and lvl == 1 and not wbs_val and not re.match(r"^[一二三四五六七八九十]+[、.．]", name_val.strip()):
            if any(re.match(r"^[一二三四五六七八九十]+[、.．]", prev.name) for prev in tasks):
                lvl = 2

        # Parse quantity + unit + productivity
        raw_qty = _clean_float_str(_get(r, "quantity"))
        raw_unit = _get(r, "unit").strip()
        if raw_unit in ("无", "-", "/"):
            raw_unit = ""
        eff_unit = raw_unit or header_unit_hint
        numeric_qty = 0.0
        m_q = re.match(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²]*)$", raw_qty)
        if m_q:
            numeric_qty = float(m_q.group(1))
            if m_q.group(2):
                eff_unit = m_q.group(2)
            qty_display = f"{_clean_float_str(m_q.group(1))}{eff_unit}" if raw_qty else ""
        else:
            qty_display = f"{raw_qty}{raw_unit}" if (raw_qty and raw_unit and not raw_qty.endswith(raw_unit)) else raw_qty

        prod_txt = _clean_float_str(_get(r, "productivity"))
        m_prod = re.search(r"(\d+(?:\.\d+)?)", prod_txt)
        prod_val = float(m_prod.group(1)) if m_prod else 0.0

        dur_txt = _clean_float_str(_get(r, "duration"))
        m_dur = re.search(r"(\d+(?:\.\d+)?)", dur_txt)
        has_exp_dur = bool(m_dur)
        dur_int = int(round(float(m_dur.group(1)))) if m_dur else -1

        s_iso = _norm_date(_get(r, "start"))
        e_iso = _norm_date(_get(r, "end"))
        if dur_int < 0:
            if s_iso and e_iso:
                d1, d2 = parse_date(s_iso), parse_date(e_iso)
                dur_int = max(0, (d2 - d1).days + 1)
            elif numeric_qty > 0 and prod_val > 0:
                dur_int = max(1, int(round(numeric_qty / prod_val)))
                has_exp_dur = True
            else:
                dur_int = 0 if ("里程碑" in name_val or "节点" in name_val) else -1

        is_ms = (
            dur_int == 0
            and (
                "里程碑" in name_val
                or "验收" in name_val
                or "节点" in name_val
                or "贯通" in name_val
                or "封顶" in name_val
                or "移交" in name_val
                or "拆迁" in name_val
                or has_exp_dur
            )
        )

        w_txt = _get(r, "workers").strip()
        m_w = re.search(r"(\d+)", w_txt)
        workers_int = int(m_w.group(1)) if m_w else 0

        sh_txt = _get(r, "shifts").strip()
        shifts_int = 2 if ("2" in sh_txt or "两" in sh_txt or "双" in sh_txt or "夜" in sh_txt) else 1

        f_row = data_formulas[row_offset] if (data_formulas and row_offset < len(data_formulas)) else None
        task_start_formulas.append(_get_f(f_row, "start"))
        task_end_formulas.append(_get_f(f_row, "end"))

        tasks.append(
            ScheduleTask(
                seq=seq_num,
                name=name_val.strip(),
                wbs=wbs_val,
                level=lvl,
                duration=0 if is_ms else max(1, dur_int if dur_int > 0 else 5),
                quantity=qty_display,
                numeric_qty=numeric_qty,
                unit=eff_unit,
                productivity=prod_val,
                predecessors="",
                workers_per_shift=workers_int,
                shifts=shifts_int,
                milestone=is_ms,
                note=_get(r, "note").strip(),
            )
        )
        parsed_dates.append((s_iso, e_iso))
        explicit_durations.append(has_exp_dur)
        raw_preds.append(_get(r, "pred").strip())

    if not tasks:
        raise ValueError("未能从表格中提取到有效的施工工序行")

    # If a flat sheet has an undated top banner/group task (e.g. '进厂交通洞' 1297.4m with no start/end/duration
    # while subsequent tasks carry real dates/durations and reference or subdivide it), promote children to level 2!
    if not has_any_outline_wbs and all(t.level == 1 for t in tasks):
        dated_count = sum(1 for s, _ in parsed_dates if s)
        if dated_count >= 2:
            for idx, t in enumerate(tasks):
                no_own_schedule = (not parsed_dates[idx][0]) and (not parsed_dates[idx][1]) and (not raw_preds[idx])
                # Check if at least 2 subsequent tasks contain this row's short name prefix (e.g. '进厂交通洞')
                prefix = t.name[:4] if len(t.name) >= 3 else ""
                if idx == 0 and no_own_schedule and prefix:
                    matching_after = [j for j in range(idx + 1, len(tasks)) if prefix in tasks[j].name]
                    if len(matching_after) >= 2:
                        last_child = max(matching_after)
                        for j in range(idx + 1, min(len(tasks), last_child + 2)):
                            if prefix in tasks[j].name or not parsed_dates[j][0]:
                                tasks[j].level = 2

    # Re- fill wbs on level 1 items if orig_seq was '1', '2' alongside '1.1'
    if has_any_outline_wbs:
        for t in tasks:
            if not t.wbs and t.level == 1:
                # Find matching raw_id
                for k, v in raw_id_to_seq.items():
                    if v == t.seq and k.isdigit():
                        t.wbs = k
                        break

    # Determine which tasks are WBS summary parents
    is_summary = [
        (i + 1 < len(tasks) and tasks[i + 1].level > tasks[i].level)
        for i in range(len(tasks))
    ]

    # Remap original Excel IDs in explicit predecessor column to new 1..N seq numbers
    for i, rp in enumerate(raw_preds):
        if not rp:
            continue
        norm_rp = normalize_predecessor_expr(rp)

        def _remap_match(m: re.Match[str]) -> str:
            ref_id = m.group(1)
            rel_part = (m.group(2) or "").upper()
            lag_part = m.group(3) or ""
            mapped = raw_id_to_seq.get(ref_id, int(ref_id) if ref_id.isdigit() else 0)
            return f"{mapped}{rel_part}{lag_part}" if mapped > 0 else m.group(0)

        remapped = re.sub(
            r"(?<![A-Za-z0-9.])(\d+(?:\.\d+)*)(FS|SS|FF|SF)?([+-]\d+)?",
            _remap_match,
            norm_rp,
            flags=re.I,
        )
        tasks[i].predecessors = remapped

    # Extract exact dependencies directly from Excel Start/End cell formulas (<f>F4+1</f>, <f>E3+3</f>, <f>E4</f>)!
    formula_linked_count = 0
    if "start" in col_map and excel_row_to_idx:
        start_col_let = _idx_to_col_letters(col_map["start"]).upper()
        end_col_let = _idx_to_col_letters(col_map["end"]).upper() if "end" in col_map else ""
        # Also track tasks whose end formula equates directly to another task's end cell (e.g. E6 = E4 intersection!)
        end_equated_to: dict[int, list[int]] = {}
        for i in range(len(tasks)):
            if is_summary[i]:
                continue
            fe = task_end_formulas[i].upper().replace("$", "")
            if end_col_let and fe:
                for m_ref in re.finditer(rf"\b({end_col_let})(\d+)\b", fe):
                    tgt_idx = excel_row_to_idx.get(int(m_ref.group(2)), -1)
                    if 0 <= tgt_idx < len(tasks) and tgt_idx != i and not is_summary[tgt_idx]:
                        end_equated_to.setdefault(i, []).append(tgt_idx)

        for i in range(len(tasks)):
            if is_summary[i] or tasks[i].predecessors.strip():
                continue
            fs_raw = task_start_formulas[i].upper().replace("$", "")
            if not fs_raw:
                continue
            extracted_tokens: list[str] = []
            s_cur_iso = parsed_dates[i][0]
            for m_ref in re.finditer(r"\b([A-Z]+)(\d+)\b", fs_raw):
                c_let, r_str = m_ref.group(1), m_ref.group(2)
                if c_let not in (start_col_let, end_col_let):
                    continue
                tgt_idx = excel_row_to_idx.get(int(r_str), -1)
                if tgt_idx < 0 or tgt_idx == i:
                    continue
                tgt_seq = tasks[tgt_idx].seq
                s_tgt_iso, e_tgt_iso = parsed_dates[tgt_idx]

                # Fallback arithmetic offset in formula like '+3' or '-2'
                tail = fs_raw[m_ref.end() :]
                m_off = re.match(r"^\s*([+-]\s*\d+)", tail)
                k_off = int(m_off.group(1).replace(" ", "")) if m_off else 0

                if c_let == end_col_let:
                    if s_cur_iso and s_tgt_iso:
                        if is_summary[tgt_idx] and e_tgt_iso:
                            exp_fs0 = parse_date(e_tgt_iso) + datetime.timedelta(days=1)
                        else:
                            exp_fs0 = parse_date(s_tgt_iso) + datetime.timedelta(days=tasks[tgt_idx].duration)
                        lag = (parse_date(s_cur_iso) - exp_fs0).days
                    else:
                        lag = max(0, k_off - 1) if k_off > 0 else k_off
                    tok = f"{tgt_seq}" if lag == 0 else f"{tgt_seq}FS{'+' if lag > 0 else ''}{lag}"
                    extracted_tokens.append(tok)
                    # If tgt_idx's end was explicitly equated to another branch's end (e.g. E6=E4 tunnel junction), include both converging branches!
                    for co_idx in end_equated_to.get(tgt_idx, []):
                        if co_idx != i:
                            co_seq = tasks[co_idx].seq
                            co_tok = f"{co_seq}" if lag == 0 else f"{co_seq}FS{'+' if lag > 0 else ''}{lag}"
                            if co_tok not in extracted_tokens:
                                extracted_tokens.append(co_tok)
                elif c_let == start_col_let:
                    if s_cur_iso and s_tgt_iso:
                        lag = (parse_date(s_cur_iso) - parse_date(s_tgt_iso)).days
                    else:
                        lag = k_off
                    tok = f"{tgt_seq}SS{'+' if lag > 0 else ''}{lag}" if lag != 0 else f"{tgt_seq}SS"
                    extracted_tokens.append(tok)

            if extracted_tokens:
                tasks[i].predecessors = ", ".join(dict.fromkeys(extracted_tokens))
                formula_linked_count += 1

    # Determine project start date from earliest valid leaf start date (or any valid start date)
    leaf_valid_starts = sorted(parsed_dates[i][0] for i in range(len(tasks)) if not is_summary[i] and parsed_dates[i][0])
    all_valid_starts = sorted(s for s, _ in parsed_dates if s)
    proj_start = leaf_valid_starts[0] if leaf_valid_starts else (all_valid_starts[0] if all_valid_starts else "2027-03-01")

    any_explicit_col_preds = any(bool(rp.strip()) for rp in raw_preds)
    auto_linked_count = 0
    if auto_link and not any_explicit_col_preds:
        auto_linked_count = auto_link_bare_tasks(tasks, parsed_dates, explicit_durations=explicit_durations)

    # For schedules with explicit predecessor columns (e.g. MS Project / Zebra exports), preserve start-date constraints
    # on root leaf workfaces that have no predecessors and start later than project start!
    if any_explicit_col_preds:
        for i, t in enumerate(tasks):
            if not is_summary[i] and not t.predecessors.strip():
                s_iso = parsed_dates[i][0]
                if s_iso and s_iso > proj_start:
                    t.fixed_start = s_iso

    proj = ScheduleProject(
        meta=ProjectMeta(
            project_name=title_from_banner or project_name_hint,
            start_date=proj_start,
        ),
        tasks=tasks,
    )
    report = {
        "imported_tasks": len(tasks),
        "formula_linked_tasks": formula_linked_count,
        "auto_linked_tasks": auto_linked_count,
        "detected_columns": col_map,
        "project_start": proj_start,
    }
    return proj, report


def import_pdf_schedule_table(path: pathlib.Path | str, auto_link: bool = True) -> tuple[ScheduleProject, dict[str, Any]]:
    """Import MS Project or Glodon Zebra schedule tables exported as PDF (`.pdf`) via `pdftotext -layout`."""
    p = pathlib.Path(path)
    pdftotext_bin = shutil.which("pdftotext")
    if not pdftotext_bin:
        raise RuntimeError("系统未安装 pdftotext，无法直接解析 PDF 进度表；请先导出为 .xlsx 或 .xml")
    proc = subprocess.run(
        [pdftotext_bin, "-layout", str(p), "-"],
        capture_output=True,
        text=True,
        timeout=25,
        check=False,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        raise ValueError(f"无法从 PDF 提取进度计划文本表格：{proc.stderr.strip()}")

    lines = proc.stdout.splitlines()
    title_hint = p.stem
    for ln in lines[:12]:
        s = ln.strip()
        if s and len(s) >= 6 and ("进度计划" in s or "横道图" in s) and "标识号" not in s and "大纲" not in s:
            title_hint = re.sub(r"\s+", " ", s)
            break

    row_re = re.compile(
        r"^\s*(\d+)\s+(\d+(?:\.\d+)*)\s+(.+?)\s+(\d+)\s*(?:d|天|工日|工作日|日)?\s+"
        r"(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s+(\d{4}[/-]\d{1,2}[/-]\d{1,2})(.*)$",
        re.IGNORECASE,
    )
    pred_prefix_re = re.compile(
        r"^\s{0,14}((?:\d+(?:\.\d+)*(?:\s*(?:FS|SS|FF|SF)\s*(?:[+-]\s*\d+)?\s*(?:工作日|日历天|工日|天|日|d)?)?)(?:\s*[,，;；]\s*\d+(?:\.\d+)*(?:\s*(?:FS|SS|FF|SF)\s*(?:[+-]\s*\d+)?\s*(?:工作日|日历天|工日|天|日|d)?)?)*)(?=\s{2,}|$)",
        re.IGNORECASE,
    )
    qty_tail_re = re.compile(
        r"^(.*?)(?:\s*(m³|m²|㎡|m3|m2|km|m|项|座|根|榀|台|套|t|无)\s*(\d+(?:\.\d+)?)?|\s+(\d+(?:\.\d+)?))$",
        re.IGNORECASE,
    )

    matrix: list[list[str]] = [["标识号", "大纲数字", "任务名称", "单位", "工程量", "工期", "开始时间", "完成时间", "前置任务"]]
    for ln in lines:
        m = row_re.match(ln)
        if not m:
            continue
        seq_s, wbs_s, mid_txt, dur_s, start_s, end_s, tail = m.groups()
        mid_clean = mid_txt.strip()
        unit_s, qty_s, name_s = "", "", mid_clean
        mq = qty_tail_re.match(mid_clean)
        if mq and mq.group(1).strip():
            if mq.group(2):
                name_s = mq.group(1).strip()
                unit_s = "" if mq.group(2) == "无" else mq.group(2)
                qty_s = mq.group(3) or ""
            elif mq.group(4) and mid_clean.endswith(" " + mq.group(4)):
                name_s = mq.group(1).strip()
                qty_s = mq.group(4)

        pred_s = ""
        mp = pred_prefix_re.match(tail)
        if mp:
            cand = mp.group(1).strip()
            # Guard against matching calendar year/month headers like '2026'
            if not re.match(r"^20\d{2}$", cand):
                pred_s = cand

        matrix.append([seq_s, wbs_s, name_s, unit_s, qty_s, dur_s, start_s, end_s, pred_s])

    if len(matrix) <= 1:
        raise ValueError("该 PDF 为纯图形或扫描件，未检测到结构化进度计划表列（标识号/大纲/工期/开始/完成）")

    proj, rep = parse_tabular_rows_to_project(matrix, project_name_hint=title_hint, auto_link=auto_link)
    rep["format"] = "pdf-schedule-table"
    return proj, rep


def import_schedule_file(path: pathlib.Path | str, auto_link: bool = True) -> tuple[ScheduleProject, dict[str, Any]]:
    """Unified file importer supporting .xlsx, .xls, .csv, .tsv, .xml (MS Project MSPDI), .pdf, .json, and .gzp."""
    p = pathlib.Path(path)
    if not p.is_file():
        raise FileNotFoundError(f"文件不存在：{p}")
    ext = p.suffix.lower()

    if ext == ".json":
        data = json.loads(p.read_text(encoding="utf-8"))
        proj = ScheduleProject.from_dict(data)
        return proj, {"format": "json", "imported_tasks": len(proj.tasks), "auto_linked_tasks": 0}

    if ext == ".xlsx":
        rows, forms, ex_rows, hid = read_xlsx_sheet_rich(p)
        proj, rep = parse_tabular_rows_to_project(
            rows,
            project_name_hint=p.stem,
            auto_link=auto_link,
            formulas=forms,
            excel_row_nums=ex_rows,
            hidden_cols=hid,
        )
        rep["format"] = "xlsx"
        return proj, rep

    if ext == ".xls":
        soffice = shutil.which("libreoffice") or shutil.which("soffice")
        if not soffice:
            raise ValueError("解析老版二进制 .xls 需要系统安装 LibreOffice，或请先另存为 .xlsx")
        with tempfile.TemporaryDirectory(prefix="openzebra_xls_") as tmpdir:
            subprocess.run(
                [soffice, "--headless", "--convert-to", "xlsx", "--outdir", tmpdir, str(p)],
                capture_output=True,
                timeout=30,
                check=True,
            )
            converted = list(pathlib.Path(tmpdir).glob("*.xlsx"))
            if not converted:
                raise ValueError("未能将 .xls 转换为 .xlsx")
            proj, rep = import_schedule_file(converted[0], auto_link=auto_link)
            proj.meta.project_name = proj.meta.project_name or p.stem
            rep["format"] = "xls"
            return proj, rep

    if ext == ".pdf":
        return import_pdf_schedule_table(p, auto_link=auto_link)

    if ext in (".csv", ".tsv", ".txt"):
        raw_bytes = p.read_bytes()
        try:
            text = raw_bytes.decode("utf-8-sig")
        except UnicodeDecodeError:
            text = raw_bytes.decode("gb18030", errors="replace")
        delim = "\t" if (ext == ".tsv" or text.splitlines()[0].count("\t") >= 2) else ","
        rows = list(csv.reader(io.StringIO(text), delimiter=delim))
        proj, rep = parse_tabular_rows_to_project(rows, project_name_hint=p.stem, auto_link=auto_link)
        rep["format"] = ext.lstrip(".")
        return proj, rep

    if ext == ".mpp":
        return import_msproject_mpp(p)

    if ext == ".xml":
        proj = import_msproject_xml(p)
        return proj, {"format": "msproject-xml", "imported_tasks": len(proj.tasks), "auto_linked_tasks": 0}

    if ext in (".gzp", ".zpet"):
        return _probe_import_zebra_gzp(p, auto_link=auto_link)

    raise ValueError(f"暂不支持的文件后缀 {ext}（支持 .mpp [MS Project] / .xlsx / .xls / .csv / .xml / .pdf / .json）")


def import_msproject_xml(path: pathlib.Path | str) -> ScheduleProject:
    """Import Microsoft Project MSPDI (.xml) preserving WBS hierarchy, durations, milestones, and FS/SS/FF/SF+Lag."""
    p = pathlib.Path(path)
    root = ET.fromstring(p.read_bytes())

    def _find_text(el: ET.Element, tag: str, default: str = "") -> str:
        c = el.find(f"{{{_MSP_NS}}}{tag}")
        if c is None:
            c = el.find(tag)
        return (c.text or "").strip() if c is not None else default

    def _findall(el: ET.Element, tag: str) -> list[ET.Element]:
        res = el.findall(f"{{{_MSP_NS}}}{tag}")
        return res if res else el.findall(tag)

    title = _find_text(root, "Title") or _find_text(root, "Name") or p.stem
    start_raw = _find_text(root, "StartDate")[:10] or "2027-03-01"

    tasks_parent = root.find(f"{{{_MSP_NS}}}Tasks")
    if tasks_parent is None:
        tasks_parent = root.find("Tasks")
    if tasks_parent is None:
        raise ValueError("MS Project XML 中未找到 <Tasks> 节点")

    # Map MS Project Type code: 0=FF, 1=FS, 2=SF, 3=SS
    msp_type_map = {"0": "FF", "1": "FS", "2": "SF", "3": "SS"}
    raw_items: list[dict[str, Any]] = []
    uid_to_seq: dict[str, int] = {}

    for t_el in _findall(tasks_parent, "Task"):
        uid = _find_text(t_el, "UID")
        t_id = _find_text(t_el, "ID")
        name = _find_text(t_el, "Name")
        outline_lvl = int(_find_text(t_el, "OutlineLevel", "1") or "1")
        # Skip Project root summary UID=0 / OutlineLevel=0
        if uid == "0" or t_id == "0" or outline_lvl == 0 or not name:
            continue
        seq = len(raw_items) + 1
        uid_to_seq[uid] = seq

        dur_iso = _find_text(t_el, "Duration", "PT40H0M0S")
        m_h = re.search(r"PT(\d+)H", dur_iso)
        m_d = re.search(r"P(\d+)D", dur_iso)
        if m_d:
            days = int(m_d.group(1))
        elif m_h:
            days = max(0, int(round(int(m_h.group(1)) / 8.0)))
        else:
            days = 1

        ms = _find_text(t_el, "Milestone", "0") == "1" or days == 0
        wbs = _find_text(t_el, "OutlineNumber") or _find_text(t_el, "WBS")
        note = _find_text(t_el, "Notes")

        pred_els = _findall(t_el, "PredecessorLink")
        raw_preds: list[tuple[str, str, int]] = []
        for pl in pred_els:
            p_uid = _find_text(pl, "PredecessorUID")
            p_type = msp_type_map.get(_find_text(pl, "Type", "1"), "FS")
            # MS Project LinkLag is in tenths of minutes (4800 = 8h = 1 working day)
            lag_tenths = int(_find_text(pl, "LinkLag", "0") or "0")
            lag_days = int(round(lag_tenths / 4800.0))
            if p_uid:
                raw_preds.append((p_uid, p_type, lag_days))

        raw_items.append({
            "seq": seq,
            "name": name,
            "wbs": wbs,
            "level": max(1, outline_lvl),
            "duration": 0 if ms else max(1, days),
            "milestone": ms,
            "note": note,
            "raw_preds": raw_preds,
        })

    tasks: list[ScheduleTask] = []
    for item in raw_items:
        pred_tokens: list[str] = []
        for p_uid, rel, lag in item["raw_preds"]:
            tgt = uid_to_seq.get(p_uid, 0)
            if tgt > 0:
                if rel == "FS" and lag == 0:
                    pred_tokens.append(f"{tgt}")
                elif lag > 0:
                    pred_tokens.append(f"{tgt}{rel}+{lag}")
                elif lag < 0:
                    pred_tokens.append(f"{tgt}{rel}{lag}")
                else:
                    pred_tokens.append(f"{tgt}{rel}")
        tasks.append(
            ScheduleTask(
                seq=item["seq"],
                name=item["name"],
                wbs=item["wbs"],
                level=item["level"],
                duration=item["duration"],
                predecessors=", ".join(pred_tokens),
                milestone=item["milestone"],
                note=item["note"],
            )
        )

    return ScheduleProject(
        meta=ProjectMeta(project_name=title, start_date=start_raw),
        tasks=tasks,
    )


def export_msproject_xml(sched: ComputedSchedule, out_path: pathlib.Path | str) -> pathlib.Path:
    """Export MS Project MSPDI (.xml) so Microsoft Project & Zebra Progress can open it losslessly."""
    out = pathlib.Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    rel_to_msp = {"FF": 0, "FS": 1, "SF": 2, "SS": 3}

    def _esc(s: str) -> str:
        return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")

    lines = [
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
        f'<Project xmlns="{_MSP_NS}">',
        f"  <Name>{_esc(sched.meta.project_name)}</Name>",
        f"  <Title>{_esc(sched.meta.project_name)}</Title>",
        f"  <StartDate>{sched.start_date}T08:00:00</StartDate>",
        f"  <FinishDate>{sched.end_date}T17:00:00</FinishDate>",
        "  <CalendarUID>1</CalendarUID>",
        "  <MinutesPerDay>480</MinutesPerDay>",
        "  <MinutesPerWeek>3360</MinutesPerWeek>",
        "  <DaysPerMonth>30</DaysPerMonth>",
        "  <Tasks>",
        "    <Task>",
        "      <UID>0</UID><ID>0</ID>",
        f"      <Name>{_esc(sched.meta.project_name)}</Name>",
        "      <OutlineLevel>0</OutlineLevel><Summary>1</Summary>",
        "    </Task>",
    ]

    for t in sched.tasks:
        hours = t.duration * 8
        lines.extend([
            "    <Task>",
            f"      <UID>{t.seq}</UID>",
            f"      <ID>{t.seq}</ID>",
            f"      <Name>{_esc(t.name)}</Name>",
            "      <Active>1</Active>",
            "      <Manual>0</Manual>",
            f"      <WBS>{_esc(t.wbs)}</WBS>",
            f"      <OutlineNumber>{_esc(t.wbs)}</OutlineNumber>",
            f"      <OutlineLevel>{t.level}</OutlineLevel>",
            f"      <Start>{t.start_date}T08:00:00</Start>",
            f"      <Finish>{t.end_date}T17:00:00</Finish>",
            f"      <Duration>PT{hours}H0M0S</Duration>",
            "      <DurationFormat>7</DurationFormat>",
            f"      <Milestone>{1 if t.milestone else 0}</Milestone>",
            f"      <Summary>{1 if t.is_summary else 0}</Summary>",
            f"      <Critical>{1 if t.is_critical else 0}</Critical>",
        ])
        if t.note or t.quantity:
            note_txt = " | ".join(x for x in (f"工程量:{t.quantity}" if t.quantity else "", t.equipment, t.note) if x)
            lines.append(f"      <Notes>{_esc(note_txt)}</Notes>")
        for lk in t.links:
            m_type = rel_to_msp.get(lk.rel, 1)
            lag_tenths = lk.lag * 4800
            lines.extend([
                "      <PredecessorLink>",
                f"        <PredecessorUID>{lk.target_seq}</PredecessorUID>",
                f"        <Type>{m_type}</Type>",
                "        <CrossProject>0</CrossProject>",
                f"        <LinkLag>{lag_tenths}</LinkLag>",
                "        <LagFormat>7</LagFormat>",
                "      </PredecessorLink>",
            ])
        lines.append("    </Task>")

    lines.extend(["  </Tasks>", "</Project>"])
    out.write_text("\n".join(lines), encoding="utf-8")
    return out


def _probe_import_zebra_gzp(path: pathlib.Path, auto_link: bool = True) -> tuple[ScheduleProject, dict[str, Any]]:
    """Inspect .gzp / .zpet container (ZIP / XML / JSON / SQLite) without proprietary SDK."""
    raw = path.read_bytes()
    # Case 1: ZIP container
    if raw[:4] == b"PK\x03\x04":
        with zipfile.ZipFile(io.BytesIO(raw), "r") as zf:
            for member in zf.namelist():
                low = member.lower()
                if low.endswith(".xml"):
                    with tempfile.NamedTemporaryFile(suffix=".xml", delete=False) as tf:
                        tf.write(zf.read(member))
                        tmp_p = pathlib.Path(tf.name)
                    try:
                        proj = import_msproject_xml(tmp_p)
                        return proj, {"format": "gzp-zip-xml", "imported_tasks": len(proj.tasks)}
                    except Exception:
                        pass
                    finally:
                        tmp_p.unlink(missing_ok=True)
                elif low.endswith(".json"):
                    try:
                        d = json.loads(zf.read(member).decode("utf-8"))
                        proj = ScheduleProject.from_dict(d)
                        return proj, {"format": "gzp-zip-json", "imported_tasks": len(proj.tasks)}
                    except Exception:
                        pass
    # Case 2: Plain XML / JSON
    stripped = raw.lstrip()
    if stripped.startswith(b"<"):
        proj = import_msproject_xml(path)
        return proj, {"format": "gzp-xml", "imported_tasks": len(proj.tasks)}
    if stripped.startswith(b"{"):
        proj = ScheduleProject.from_dict(json.loads(raw.decode("utf-8")))
        return proj, {"format": "gzp-json", "imported_tasks": len(proj.tasks)}
    # Case 3: SQLite database container
    if raw[:16].startswith(b"SQLite format 3"):
        conn = sqlite3.connect(str(path))
        try:
            cur = conn.cursor()
            tables = [r[0] for r in cur.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall()]
            for tb in tables:
                cols = [r[1] for r in cur.execute(f"PRAGMA table_info('{tb}')").fetchall()]
                if any("name" in c.lower() for c in cols) and len(cols) >= 3:
                    data_rows = [[str(x or "") for x in row] for row in cur.execute(f"SELECT * FROM '{tb}'").fetchall()]
                    if data_rows:
                        proj, rep = parse_tabular_rows_to_project([cols] + data_rows, project_name_hint=path.stem, auto_link=auto_link)
                        rep["format"] = "gzp-sqlite"
                        return proj, rep
        finally:
            conn.close()

    raise ValueError(
        "该 .gzp 文件采用了广联达斑马私有二进制加密封装；请在斑马或 Project 中将其导出为 Excel (.xlsx) 或 Project (.xml)，直接拖入即可 1 秒无损转换。"
    )
