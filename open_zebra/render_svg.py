"""Field-Authentic Engineering Schedule Vector SVG Renderer.

1:1 visual fidelity with real Chinese construction industry deliverables:
  1. Gantt Chart (`横道图`): Matches Microsoft Project & Glodon Zebra construction plan attachments
     - Pure white paper, thin black/gray full-cell gridlines, centered black title banner;
     - Full 9-column left schedule table: 标识号 | 大纲数字 | 任务名称 | 单位 | 工程量 | 工期 | 开始时间 | 完成时间 | 前置任务;
     - Natural calendar 2-tier time ruler (年+月 / 年第X季度+月 / 年+Q1..Q4 / 年月+日 — zero synthetic 'D15' ticks);
     - Sharp zero-radius solid bars: Bright Red (#FF0000) critical bars, Royal Blue (#0000FF) non-critical bars,
       Black horizontal summary beams with downward bracket pendants (┏━━━━┓), solid diamonds (◆) for milestones;
     - Orthogonal right-angle dependency connector arrows (┐▼ / ┌►) between Gantt bars (zero wavy lines on Gantt!).
  2. Dual-Code Time-Scaled Network (`双代号时标网络图`): Matches JGJ/T 121 & EPC Bid Network Blueprints
     - Pure Red / Black / White monochrome-plus-red CAD blueprint palette (zero SaaS blue/teal clutter);
     - Top & bottom mirrored 年/月(或日/季) calendar rulers + red vertical start baseline;
     - Red solid critical arrows & red circle event nodes ①..Ⓝ, Black solid normal arrows & black circle nodes;
     - Fine black wavy lines (水平波形线) for Free Float with `(FF)` annotated in parentheses above the wave;
     - Fine black/red dashed orthogonal dummy arrows (虚工作);
     - Standard bottom-left `图例` (关键工作 / 一般工作 / 虚工作 / 时差) + `说明：(1)(2)(3)` engineering notes box.
"""

from __future__ import annotations

import datetime
import math
import pathlib
import re
import shutil
import subprocess
import tempfile
from typing import Any

from .adm import AdmNetwork, build_adm_network
from .cpm import ComputedSchedule, ComputedTask, EngineeringCalendar, parse_date


def _esc(s: Any) -> str:
    return (
        str(s if s is not None else "")
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
    )


def _fmt_slash_date(iso_s: str) -> str:
    """Format '2025-10-01' -> '2025/10/1' matching MS Project engineering printouts."""
    if not iso_s or len(iso_s) < 10:
        return iso_s or ""
    parts = iso_s[:10].split("-")
    if len(parts) == 3 and all(p.isdigit() for p in parts):
        return f"{int(parts[0])}/{int(parts[1])}/{int(parts[2])}"
    return iso_s


def _split_qty_unit(t: ComputedTask) -> tuple[str, str]:
    """Return (unit_str, qty_number_str) for separate 单位 and 工程量 columns."""
    u = (t.unit or "").strip()
    if u in ("无", "-", "/"):
        u = ""
    if t.numeric_qty > 0:
        return u, f"{t.numeric_qty:g}"
    raw_q = (t.quantity or "").strip()
    if not raw_q:
        return u, ""
    m = re.match(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²项座根束榀台套处个孔延米tkg]*)$", raw_q)
    if m:
        num_s = f"{float(m.group(1)):g}"
        u_out = u or m.group(2)
        return u_out, num_s
    return u, raw_q


def _fmt_pred_cell(t: ComputedTask) -> str:
    if not t.links:
        return ""
    tokens: list[str] = []
    for lk in t.links:
        if lk.rel == "FS" and lk.lag == 0:
            tokens.append(f"{lk.target_seq}")
        elif lk.lag > 0:
            tokens.append(f"{lk.target_seq}{lk.rel}+{lk.lag} d")
        elif lk.lag < 0:
            tokens.append(f"{lk.target_seq}{lk.rel}{lk.lag} d")
        else:
            tokens.append(f"{lk.target_seq}{lk.rel}")
    return ",".join(tokens)


def _wave_path(x1: float, x2: float, y: float, amp: float = 2.3, pitch: float = 6.0) -> str:
    """Fine engineering sine/saw wave for JGJ/T 121 Free Float (时差波形线)."""
    span = x2 - x1
    if span <= 3.0:
        return f"M {x1:.1f} {y:.1f} L {x2:.1f} {y:.1f}"
    cycles = max(1, int(round(span / pitch)))
    step = span / cycles
    cmds = [f"M {x1:.1f} {y:.1f}"]
    cur = x1
    for _ in range(cycles):
        cmds.append(f"Q {cur + step * 0.25:.1f} {y - amp:.1f} {cur + step * 0.5:.1f} {y:.1f}")
        cmds.append(f"Q {cur + step * 0.75:.1f} {y + amp:.1f} {cur + step:.1f} {y:.1f}")
        cur += step
    return " ".join(cmds)


def _build_calendar_tiers(
    cal: EngineeringCalendar,
    display_horizon: int,
) -> tuple[list[tuple[int, int, str]], list[tuple[int, int, str]], str, str]:
    """Build natural 2-tier calendar headers (top_spans, bottom_cells, top_unit_name, bot_unit_name)."""
    dates = [cal.work_offset_to_date(d) for d in range(display_horizon + 1)]
    if display_horizon <= 65:
        # Tier 1: YYYY年M月, Tier 2: Day of month (1..31)
        top_unit, bot_unit = "年月", "日"
        top_spans: list[tuple[int, int, str]] = []
        bot_cells: list[tuple[int, int, str]] = []
        cur_ym = (dates[0].year, dates[0].month)
        ym_start = 0
        for d in range(display_horizon):
            dt = dates[d]
            bot_cells.append((d, d + 1, str(dt.day)))
            ym = (dt.year, dt.month)
            if ym != cur_ym:
                top_spans.append((ym_start, d, f"{cur_ym[0]}年{cur_ym[1]}月"))
                cur_ym = ym
                ym_start = d
        top_spans.append((ym_start, display_horizon, f"{cur_ym[0]}年{cur_ym[1]}月"))
        return top_spans, bot_cells, top_unit, bot_unit

    if display_horizon <= 560:
        # Tier 1: YYYY年第X季度 (exact match to 02_msp_powerhouse), Tier 2: Month (1..12)
        top_unit, bot_unit = "年季", "月"
        top_spans = []
        bot_cells = []
        cur_yq = (dates[0].year, (dates[0].month - 1) // 3 + 1)
        yq_start = 0
        cur_ym = (dates[0].year, dates[0].month)
        ym_start = 0
        for d in range(1, display_horizon + 1):
            dt = dates[min(d, display_horizon - 1)]
            yq = (dt.year, (dt.month - 1) // 3 + 1)
            ym = (dt.year, dt.month)
            if d == display_horizon or ym != cur_ym:
                end_d = display_horizon if d == display_horizon else d
                bot_cells.append((ym_start, end_d, str(cur_ym[1])))
                cur_ym = ym
                ym_start = d
            if d == display_horizon or yq != cur_yq:
                end_d = display_horizon if d == display_horizon else d
                top_spans.append((yq_start, end_d, f"{cur_yq[0]}年第{cur_yq[1]}季度"))
                cur_yq = yq
                yq_start = d
        return top_spans, bot_cells, top_unit, bot_unit

    # Long multi-year project (>560d, e.g. 757d cavern or 2400d master plan):
    # Tier 1: YYYY年, Tier 2: Q1..Q4 (or Month 1..12 if <= 1000d and wide enough)
    top_unit, bot_unit = "年", "季"
    top_spans = []
    bot_cells = []
    cur_y = dates[0].year
    y_start = 0
    cur_yq = (dates[0].year, (dates[0].month - 1) // 3 + 1)
    yq_start = 0
    for d in range(1, display_horizon + 1):
        dt = dates[min(d, display_horizon - 1)]
        y = dt.year
        yq = (dt.year, (dt.month - 1) // 3 + 1)
        if d == display_horizon or yq != cur_yq:
            end_d = display_horizon if d == display_horizon else d
            bot_cells.append((yq_start, end_d, f"Q{cur_yq[1]}"))
            cur_yq = yq
            yq_start = d
        if d == display_horizon or y != cur_y:
            end_d = display_horizon if d == display_horizon else d
            top_spans.append((y_start, end_d, f"{cur_y}年"))
            cur_y = y
            y_start = d
    return top_spans, bot_cells, top_unit, bot_unit


def _draw_2tier_ruler(
    out: list[str],
    x_left_label: float,
    chart_x0: float,
    chart_w: float,
    y_top: float,
    h_row: float,
    px_per_day: float,
    top_spans: list[tuple[int, int, str]],
    bot_cells: list[tuple[int, int, str]],
    top_unit: str,
    bot_unit: str,
    mirrored: bool = False,
    show_left_unit_box: bool = False,
) -> None:
    """Draw crisp black-bordered 2-row calendar ruler (top or mirrored bottom)."""
    r1_y = y_top
    r2_y = y_top + h_row
    spans_a = bot_cells if mirrored else top_spans
    spans_b = top_spans if mirrored else bot_cells
    unit_a = bot_unit if mirrored else top_unit
    unit_b = top_unit if mirrored else bot_unit

    out.append(
        f'<rect x="{chart_x0:.1f}" y="{y_top:.1f}" width="{chart_w:.1f}" height="{h_row * 2:.1f}" '
        f'fill="#ffffff" stroke="#000000" stroke-width="0.9"/>'
    )
    out.append(
        f'<line x1="{chart_x0:.1f}" y1="{r2_y:.1f}" x2="{chart_x0 + chart_w:.1f}" y2="{r2_y:.1f}" '
        f'stroke="#000000" stroke-width="0.8"/>'
    )

    if show_left_unit_box and chart_x0 > x_left_label + 4:
        lw = chart_x0 - x_left_label
        out.append(
            f'<rect x="{x_left_label:.1f}" y="{y_top:.1f}" width="{lw:.1f}" height="{h_row * 2:.1f}" '
            f'fill="#ffffff" stroke="#000000" stroke-width="0.9"/>'
        )
        out.append(
            f'<line x1="{x_left_label:.1f}" y1="{r2_y:.1f}" x2="{chart_x0:.1f}" y2="{r2_y:.1f}" '
            f'stroke="#000000" stroke-width="0.8"/>'
        )
        out.append(
            f'<text x="{x_left_label + lw * 0.5:.1f}" y="{r1_y + h_row * 0.72:.1f}" text-anchor="middle" '
            f'font-size="10" fill="#000000">{_esc(unit_a)}</text>'
        )
        out.append(
            f'<text x="{x_left_label + lw * 0.5:.1f}" y="{r2_y + h_row * 0.72:.1f}" text-anchor="middle" '
            f'font-size="10" fill="#000000">{_esc(unit_b)}</text>'
        )

    for d1, d2, lbl in spans_a:
        sx1 = chart_x0 + d1 * px_per_day
        sx2 = chart_x0 + d2 * px_per_day
        out.append(f'<line x1="{sx1:.1f}" y1="{r1_y:.1f}" x2="{sx1:.1f}" y2="{r1_y + h_row:.1f}" stroke="#000000" stroke-width="0.7"/>')
        if sx2 - sx1 >= 14.0:
            out.append(
                f'<text x="{(sx1 + sx2) * 0.5:.1f}" y="{r1_y + h_row * 0.73:.1f}" text-anchor="middle" '
                f'font-size="10.5" fill="#000000">{_esc(lbl)}</text>'
            )

    for d1, d2, lbl in spans_b:
        sx1 = chart_x0 + d1 * px_per_day
        sx2 = chart_x0 + d2 * px_per_day
        out.append(f'<line x1="{sx1:.1f}" y1="{r2_y:.1f}" x2="{sx1:.1f}" y2="{r2_y + h_row:.1f}" stroke="#000000" stroke-width="0.7"/>')
        if sx2 - sx1 >= 10.0:
            out.append(
                f'<text x="{(sx1 + sx2) * 0.5:.1f}" y="{r2_y + h_row * 0.73:.1f}" text-anchor="middle" '
                f'font-size="10" fill="#000000">{_esc(lbl)}</text>'
            )


def render_schedule_svg(
    sched: ComputedSchedule,
    adm: AdmNetwork | None = None,
    view: str = "combo",
    spotlight_seq: int = 0,
) -> str:
    """Render 1:1 field-authentic Engineering Gantt and/or National-Standard Dual-Code Network SVG."""
    if adm is None:
        adm = build_adm_network(sched)

    base_dt = parse_date(sched.meta.start_date)
    cal = EngineeringCalendar(base_dt, sched.meta.workweek_days, sched.meta.holidays)
    horizon = max(1, sched.total_work_days)
    # Add trailing calendar breathing room (~10% of horizon, at least 3 days) so end bars/labels sit cleanly inside grid
    pad_days = max(3, int(math.ceil(horizon * 0.10)))
    disp_horizon = horizon + pad_days

    include_gantt = view in ("combo", "gantt")
    include_network = view in ("combo", "network")
    include_labor = (view == "labor") or (view == "combo" and sched.peak_single_shift_workers > 0)
    if view == "labor":
        include_gantt = False
        include_network = False
        include_labor = True

    # Spotlight highlight set
    spot_active = spotlight_seq > 0 and spotlight_seq in sched.spotlight_graph
    spot_keep: set[int] = set()
    if spot_active:
        info = sched.spotlight_graph[spotlight_seq]
        spot_keep = (
            {spotlight_seq}
            | set(info.get("upstream", []))
            | set(info.get("downstream", []))
            | set(info.get("descendants", []))
        )

    def _op(seq: int) -> float:
        return 1.0 if (not spot_active or seq in spot_keep) else 0.18

    # Adaptive pixel scale per working day
    if horizon <= 45:
        px_per_day = 22.0
    elif horizon <= 110:
        px_per_day = 12.5
    elif horizon <= 260:
        px_per_day = 7.2
    else:
        px_per_day = max(1.15, 980.0 / disp_horizon)

    top_spans, bot_cells, top_unit, bot_unit = _build_calendar_tiers(cal, disp_horizon)
    chart_w = max(560.0, disp_horizon * px_per_day)

    # Exact 9-column MS Project / Zebra engineering table layout (width = 656px)
    # [标识号, 大纲数字, 任务名称, 单位, 工程量, 工期, 开始时间, 完成时间, 前置任务]
    cols_def = [
        ("标识号", 38.0, "middle"),
        ("大纲数字", 52.0, "start"),
        ("任务名称", 214.0, "start"),
        ("单位", 36.0, "middle"),
        ("工程量", 54.0, "middle"),
        ("工期", 48.0, "end"),
        ("开始时间", 76.0, "middle"),
        ("完成时间", 76.0, "middle"),
        ("前置任务", 62.0, "middle"),
    ]
    gantt_table_w = sum(c[1] for c in cols_def)  # 656.0
    left_w = gantt_table_w if include_gantt else 32.0

    margin = 18.0
    frame_x = margin
    chart_x0 = frame_x + left_w
    frame_w = left_w + chart_w
    total_w = frame_w + 2 * margin

    title_banner_h = 34.0
    ruler_row_h = 17.0
    ruler_h = ruler_row_h * 2  # 34.0
    gantt_row_h = 24.0
    gantt_h = (len(sched.tasks) * gantt_row_h) if include_gantt else 0.0

    net_lane_h = 64.0
    net_top_ruler_h = ruler_h if (include_network and not include_gantt) else (24.0 if include_network else 0.0)
    net_body_h = (max(2, adm.lane_count) * net_lane_h + 36.0) if include_network else 0.0
    net_bot_ruler_h = ruler_h if include_network else 0.0
    net_h = net_top_ruler_h + net_body_h + net_bot_ruler_h

    labor_h = 132.0 if include_labor else 0.0
    footer_h = 28.0 if (include_gantt and not include_network and not include_labor) else 58.0

    frame_y = margin
    frame_h = title_banner_h + (ruler_h if include_gantt else 0.0) + gantt_h + net_h + labor_h + footer_h
    total_h = frame_h + 2 * margin

    def x_at(day_off: float) -> float:
        return chart_x0 + day_off * px_per_day

    font_stack = "'SimSun','Songti SC','Noto Serif CJK SC','Microsoft YaHei','Noto Sans CJK SC',sans-serif"
    out: list[str] = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{total_w:.0f}" height="{total_h:.0f}" '
        f'viewBox="0 0 {total_w:.0f} {total_h:.0f}" '
        f'style="background:#ffffff;font-family:{font_stack};">',
        "<defs>",
        '  <marker id="arrRed" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="6" markerHeight="6" orient="auto">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#ff0000"/>'
        "  </marker>",
        '  <marker id="arrBlk" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="5.8" markerHeight="5.8" orient="auto">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#000000"/>'
        "  </marker>",
        '  <marker id="arrBlu" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#0000ff"/>'
        "  </marker>",
        "</defs>",
        # Pure white sheet & crisp black outer engineering border
        f'<rect x="0" y="0" width="{total_w:.0f}" height="{total_h:.0f}" fill="#ffffff"/>',
        f'<rect x="{frame_x:.1f}" y="{frame_y:.1f}" width="{frame_w:.1f}" height="{frame_h:.1f}" '
        f'fill="#ffffff" stroke="#000000" stroke-width="1.2"/>',
        # Centered Engineering Title Row (exact MS Project / Bid Blueprint style)
        f'<line x1="{frame_x:.1f}" y1="{frame_y + title_banner_h:.1f}" x2="{frame_x + frame_w:.1f}" y2="{frame_y + title_banner_h:.1f}" '
        f'stroke="#000000" stroke-width="1.0"/>',
        f'<text x="{frame_x + frame_w * 0.5:.1f}" y="{frame_y + 23.0:.1f}" text-anchor="middle" '
        f'font-size="16" font-weight="700" fill="#000000">{_esc(sched.meta.project_name)}</text>',
    ]

    cur_y = frame_y + title_banner_h

    # =========================================================================
    # SECTION 1: 1:1 MS PROJECT / ZEBRA 9-COLUMN ENGINEERING GANTT CHART
    # =========================================================================
    if include_gantt:
        # 1A. Top Table Header + 2-Tier Calendar Ruler
        out.append(
            f'<rect x="{frame_x:.1f}" y="{cur_y:.1f}" width="{gantt_table_w:.1f}" height="{ruler_h:.1f}" '
            f'fill="#ffffff" stroke="#000000" stroke-width="0.9"/>'
        )
        cx_run = frame_x
        col_x_starts: list[float] = []
        for c_title, c_w, _ in cols_def:
            col_x_starts.append(cx_run)
            if cx_run > frame_x:
                out.append(
                    f'<line x1="{cx_run:.1f}" y1="{cur_y:.1f}" x2="{cx_run:.1f}" y2="{cur_y + ruler_h + gantt_h:.1f}" '
                    f'stroke="#808080" stroke-width="0.65"/>'
                )
            out.append(
                f'<text x="{cx_run + c_w * 0.5:.1f}" y="{cur_y + 21.0:.1f}" text-anchor="middle" '
                f'font-size="11" font-weight="600" fill="#000000">{_esc(c_title)}</text>'
            )
            cx_run += c_w

        # Vertical black divider between Left Table and Right Gantt Chart
        out.append(
            f'<line x1="{chart_x0:.1f}" y1="{cur_y:.1f}" x2="{chart_x0:.1f}" y2="{cur_y + ruler_h + gantt_h:.1f}" '
            f'stroke="#000000" stroke-width="1.0"/>'
        )
        _draw_2tier_ruler(
            out, frame_x, chart_x0, chart_w, cur_y, ruler_row_h, px_per_day,
            top_spans, bot_cells, top_unit, bot_unit, mirrored=False, show_left_unit_box=False,
        )

        y_rows_top = cur_y + ruler_h
        y_rows_bot = y_rows_top + gantt_h

        # 1B. Vertical Calendar Gridlines through Gantt Chart Area
        for d1, _d2, _lbl in bot_cells:
            gx = x_at(d1)
            out.append(
                f'<line x1="{gx:.1f}" y1="{y_rows_top:.1f}" x2="{gx:.1f}" y2="{y_rows_bot:.1f}" '
                f'stroke="#d4d4d4" stroke-width="0.6"/>'
            )
        for d1, _d2, _lbl in top_spans:
            gx = x_at(d1)
            out.append(
                f'<line x1="{gx:.1f}" y1="{y_rows_top:.1f}" x2="{gx:.1f}" y2="{y_rows_bot:.1f}" '
                f'stroke="#999999" stroke-width="0.75"/>'
            )

        # Optional holiday shading
        for d_idx in range(horizon):
            dt = cal.work_offset_to_date(d_idx)
            for hs, he, _hname in cal.season_ranges:
                if hs <= dt <= he:
                    out.append(
                        f'<rect x="{x_at(d_idx):.1f}" y="{y_rows_top:.1f}" width="{px_per_day:.1f}" height="{gantt_h:.1f}" '
                        f'fill="#fef9c3" opacity="0.35"/>'
                    )

        # 1C. Table Cells & Gantt Bars (pure white rows, full horizontal gridlines, sharp MS Project bars)
        bar_coords: dict[int, tuple[float, float, float, float, float]] = {}
        # stores seq -> (bx1, bx2, cy, bar_top, bar_bot)
        by_seq_map = {t.seq: t for t in sched.tasks}

        for r_idx, t in enumerate(sched.tasks):
            ry = y_rows_top + r_idx * gantt_row_h
            cy = ry + gantt_row_h * 0.5
            op = _op(t.seq)
            fw = "700" if t.is_summary else "400"

            # Full-width thin horizontal row border across table + chart
            out.append(
                f'<line x1="{frame_x:.1f}" y1="{ry + gantt_row_h:.1f}" x2="{frame_x + frame_w:.1f}" y2="{ry + gantt_row_h:.1f}" '
                f'stroke="#c0c0c0" stroke-width="0.6"/>'
            )

            out.append(f'<g opacity="{op:.2f}">')
            unit_s, qty_s = _split_qty_unit(t)
            pred_s = _fmt_pred_cell(t)
            indent_px = (t.level - 1) * 10.0
            max_name_chars = max(8, int((cols_def[2][1] - 10.0 - indent_px) / 11.0))
            disp_name = t.name if len(t.name) <= max_name_chars else (t.name[: max_name_chars - 1] + "…")

            cell_values = [
                str(t.seq),
                t.wbs,
                disp_name,
                unit_s if not t.is_summary else unit_s,
                qty_s,
                f"{t.duration} d",
                _fmt_slash_date(t.start_date),
                _fmt_slash_date(t.end_date),
                pred_s,
            ]

            ty = ry + 16.0
            for c_i, val in enumerate(cell_values):
                if not val:
                    continue
                cx0 = col_x_starts[c_i]
                cw = cols_def[c_i][1]
                align = cols_def[c_i][2]
                if c_i == 2:
                    tx = cx0 + 5.0 + indent_px
                    anc = "start"
                elif align == "start":
                    tx = cx0 + 5.0
                    anc = "start"
                elif align == "end":
                    tx = cx0 + cw - 5.0
                    anc = "end"
                else:
                    tx = cx0 + cw * 0.5
                    anc = "middle"
                fsize = "10.5" if c_i in (2, 5, 6, 7) else "10"
                out.append(
                    f'  <text x="{tx:.1f}" y="{ty:.1f}" text-anchor="{anc}" font-size="{fsize}" '
                    f'font-weight="{fw}" fill="#000000">{_esc(val)}</text>'
                )

            # Right Gantt Bar Geometry
            bx1 = x_at(t.es)
            bx2 = x_at(t.ef)
            if t.is_summary:
                bw = max(4.0, bx2 - bx1)
                sy = ry + 8.0
                # Classic MS Project / Zebra black summary bracket: solid horizontal bar + downward triangle pendants at ends
                out.append(f'  <rect x="{bx1:.1f}" y="{sy:.1f}" width="{bw:.1f}" height="3.2" fill="#000000"/>')
                out.append(
                    f'  <polygon points="{bx1:.1f},{sy:.1f} {bx1 + 5.0:.1f},{sy:.1f} {bx1:.1f},{sy + 7.2:.1f}" fill="#000000"/>'
                )
                out.append(
                    f'  <polygon points="{bx1 + bw:.1f},{sy:.1f} {bx1 + bw - 5.0:.1f},{sy:.1f} {bx1 + bw:.1f},{sy + 7.2:.1f}" fill="#000000"/>'
                )
                # Summary title annotation beside summary bracket (left if room or if right edge is tight, else right)
                est_lbl_w = len(t.name[:18]) * 11.0 + 10.0
                right_room = (chart_x0 + chart_w) - (bx1 + bw)
                if right_room >= est_lbl_w:
                    out.append(
                        f'  <text x="{bx1 + bw + 6.0:.1f}" y="{sy + 6.5:.1f}" font-size="10" fill="#000000">{_esc(t.name[:18])}</text>'
                    )
                elif bx1 - chart_x0 >= est_lbl_w:
                    out.append(
                        f'  <text x="{bx1 - 6.0:.1f}" y="{sy + 6.5:.1f}" text-anchor="end" font-size="10" fill="#000000">{_esc(t.name[:18])}</text>'
                    )
                bar_coords[t.seq] = (bx1, bx1 + bw, sy + 1.6, sy, sy + 7.0)
            elif t.milestone:
                d_r = 5.2
                m_col = "#ff0000" if t.is_critical else "#000000"
                out.append(
                    f'  <polygon points="{bx1:.1f},{cy - d_r:.1f} {bx1 + d_r:.1f},{cy:.1f} {bx1:.1f},{cy + d_r:.1f} {bx1 - d_r:.1f},{cy:.1f}" fill="{m_col}"/>'
                )
                out.append(
                    f'  <text x="{bx1 + 8.0:.1f}" y="{cy + 3.5:.1f}" font-size="9.5" fill="#000000">{_fmt_slash_date(t.start_date)}</text>'
                )
                bar_coords[t.seq] = (bx1, bx1, cy, cy - d_r, cy + d_r)
            else:
                bw = max(2.5, bx2 - bx1)
                bh = 10.5
                by = ry + (gantt_row_h - bh) * 0.5
                b_col = "#ff0000" if t.is_critical else "#0000ff"
                # Sharp zero-radius solid bar (rx=0!)
                out.append(
                    f'  <rect x="{bx1:.1f}" y="{by:.1f}" width="{bw:.1f}" height="{bh:.1f}" fill="{b_col}"/>'
                )
                if t.progress_pct > 0:
                    pw = bw * min(1.0, t.progress_pct / 100.0)
                    out.append(
                        f'  <rect x="{bx1:.1f}" y="{by + 3.2:.1f}" width="{pw:.1f}" height="4.0" fill="#000000"/>'
                    )
                bar_coords[t.seq] = (bx1, bx1 + bw, cy, by, by + bh)
            out.append("</g>")

        # 1D. Orthogonal Right-Angle Dependency Connector Arrows between Gantt Bars (exact MS Project style!)
        for t in sched.tasks:
            if t.is_summary or t.seq not in bar_coords:
                continue
            sx1, sx2, scy, s_top, s_bot = bar_coords[t.seq]
            for lk in t.links:
                p_seq = lk.target_seq
                pt = by_seq_map.get(p_seq)
                if not pt or p_seq not in bar_coords:
                    continue
                px1, px2, pcy, _p_top, _p_bot = bar_coords[p_seq]
                both_crit = pt.is_critical and t.is_critical and not pt.is_summary
                l_col = "#ff0000" if both_crit else "#0000ff"
                mk = "url(#arrRed)" if both_crit else "url(#arrBlu)"
                op_lk = min(_op(t.seq), _op(p_seq))
                going_down = scy >= pcy
                target_y_edge = (s_top - 0.8) if going_down else (s_bot + 0.8)

                if lk.rel == "SS":
                    turn_x = max(chart_x0 + 1.5, min(px1, sx1) - 4.5)
                    out.append(
                        f'<path d="M {px1:.1f} {pcy:.1f} L {turn_x:.1f} {pcy:.1f} L {turn_x:.1f} {scy:.1f} L {sx1 - 1.0:.1f} {scy:.1f}" '
                        f'fill="none" stroke="{l_col}" stroke-width="1.0" opacity="{op_lk:.2f}" marker-end="{mk}"/>'
                    )
                elif lk.rel == "FF":
                    turn_x = max(px2, sx2) + 5.0
                    out.append(
                        f'<path d="M {px2:.1f} {pcy:.1f} L {turn_x:.1f} {pcy:.1f} L {turn_x:.1f} {scy:.1f} L {sx2 + 1.0:.1f} {scy:.1f}" '
                        f'fill="none" stroke="{l_col}" stroke-width="1.0" opacity="{op_lk:.2f}" marker-end="{mk}"/>'
                    )
                else:
                    # Standard FS: horizontal step out from pred right end, then straight vertical drop onto succ top edge!
                    drop_x = sx1 + 3.0 if sx1 >= px2 - 0.5 else sx1 - 4.0
                    if sx1 >= px2 - 0.5:
                        turn_x = max(px2 + 3.5, drop_x)
                        out.append(
                            f'<path d="M {px2:.1f} {pcy:.1f} L {turn_x:.1f} {pcy:.1f} L {turn_x:.1f} {target_y_edge:.1f}" '
                            f'fill="none" stroke="{l_col}" stroke-width="1.0" opacity="{op_lk:.2f}" marker-end="{mk}"/>'
                        )
                    else:
                        # Negative lag (FS-lag overlap): step right 4px, go mid-row, step back left to sx1-5, enter left side of succ
                        mid_y = (pcy + scy) * 0.5
                        out.append(
                            f'<path d="M {px2:.1f} {pcy:.1f} L {px2 + 4.0:.1f} {pcy:.1f} L {px2 + 4.0:.1f} {mid_y:.1f} '
                            f'L {sx1 - 5.0:.1f} {mid_y:.1f} L {sx1 - 5.0:.1f} {scy:.1f} L {sx1 - 1.0:.1f} {scy:.1f}" '
                            f'fill="none" stroke="{l_col}" stroke-width="1.0" opacity="{op_lk:.2f}" marker-end="{mk}"/>'
                        )

        # Optional status frontline (前锋线)
        if sched.meta.status_date:
            st_dt = parse_date(sched.meta.status_date, base_dt)
            st_off = cal.date_to_work_offset(st_dt)
            if 0 < st_off <= horizon:
                sx = x_at(st_off)
                pts = [f"{sx:.1f},{y_rows_top:.1f}"]
                for t in sched.tasks:
                    if not t.is_summary and not t.milestone and t.seq in bar_coords:
                        if (t.es < st_off < t.ef) or t.progress_pct > 0:
                            prog_day = t.es + t.duration * (t.progress_pct / 100.0)
                            pts.append(f"{x_at(prog_day):.1f},{bar_coords[t.seq][2]:.1f}")
                pts.append(f"{sx:.1f},{y_rows_bot:.1f}")
                out.append(
                    f'<polyline points="{" ".join(pts)}" fill="none" stroke="#ff0000" stroke-width="1.6" stroke-dasharray="5,3"/>'
                )

        out.append(
            f'<line x1="{frame_x:.1f}" y1="{y_rows_bot:.1f}" x2="{frame_x + frame_w:.1f}" y2="{y_rows_bot:.1f}" '
            f'stroke="#000000" stroke-width="1.0"/>'
        )
        cur_y = y_rows_bot

    # =========================================================================
    # SECTION 2: 1:1 JGJ/T 121 NATIONAL-STANDARD DUAL-CODE TIME-SCALED NETWORK
    # (Matches 0713投标-...进度网络图.png: Red/Black monochrome blueprint + top/bottom rulers)
    # =========================================================================
    if include_network:
        if not include_gantt:
            _draw_2tier_ruler(
                out, frame_x, chart_x0, chart_w, cur_y, ruler_row_h, px_per_day,
                top_spans, bot_cells, top_unit, bot_unit, mirrored=False, show_left_unit_box=True,
            )
            y_net_body = cur_y + ruler_h
        else:
            # Section divider strip in combo view
            out.append(
                f'<rect x="{frame_x:.1f}" y="{cur_y:.1f}" width="{frame_w:.1f}" height="24.0" '
                f'fill="#ffffff" stroke="#000000" stroke-width="0.8"/>'
            )
            out.append(
                f'<text x="{frame_x + 10.0:.1f}" y="{cur_y + 16.5:.1f}" font-size="11.5" font-weight="700" '
                f'fill="#000000">双代号时标网络图（JGJ/T 121 国标规程 · 同轴时间标尺）</text>'
            )
            y_net_body = cur_y + 24.0

        y_net_body_bot = y_net_body + net_body_h

        # Vertical dotted calendar gridlines across network canvas (exact match to 0713投标 network!)
        for d1, _d2, _lbl in bot_cells:
            gx = x_at(d1)
            out.append(
                f'<line x1="{gx:.1f}" y1="{y_net_body:.1f}" x2="{gx:.1f}" y2="{y_net_body_bot:.1f}" '
                f'stroke="#d4d4d4" stroke-width="0.6" stroke-dasharray="2,3"/>'
            )
        for d1, _d2, _lbl in top_spans:
            gx = x_at(d1)
            out.append(
                f'<line x1="{gx:.1f}" y1="{y_net_body:.1f}" x2="{gx:.1f}" y2="{y_net_body_bot:.1f}" '
                f'stroke="#aaaaaa" stroke-width="0.8" stroke-dasharray="3,3"/>'
            )

        # In Combo mode, use the left 656px panel beside the network nicely for the standard JGJ/T 121 Legend & Notes!
        if include_gantt:
            out.append(
                f'<line x1="{chart_x0:.1f}" y1="{y_net_body:.1f}" x2="{chart_x0:.1f}" y2="{y_net_body_bot + net_bot_ruler_h:.1f}" '
                f'stroke="#000000" stroke-width="1.0"/>'
            )
            lx = frame_x + 16.0
            ly = y_net_body + 24.0
            out.append(f'<text x="{lx:.1f}" y="{ly:.1f}" font-size="11.5" font-weight="700" fill="#000000">图例与网络说明：</text>')
            # 4 standard JGJ/T 121 legend items
            leg_items = [
                ("关键工作", "#ff0000", "1.9", "", "url(#arrRed)", False),
                ("一般工作", "#000000", "1.2", "", "url(#arrBlk)", False),
                ("虚工作", "#000000", "1.1", "4,2.5", "url(#arrBlk)", False),
                ("自由时差", "#000000", "1.0", "", "", True),
            ]
            for idx_l, (l_txt, l_c, l_w, l_dash, l_mk, is_w) in enumerate(leg_items):
                iy = ly + 22.0 + idx_l * 20.0
                out.append(f'<text x="{lx:.1f}" y="{iy + 4.0:.1f}" font-size="10.5" fill="#000000">{l_txt}</text>')
                if is_w:
                    out.append(f'<path d="{_wave_path(lx + 58.0, lx + 112.0, iy, 2.2, 6.0)}" fill="none" stroke="#000000" stroke-width="1.0"/>')
                else:
                    dash_attr = f'stroke-dasharray="{l_dash}"' if l_dash else ""
                    mk_attr = f'marker-end="{l_mk}"' if l_mk else ""
                    out.append(
                        f'<line x1="{lx + 58.0:.1f}" y1="{iy:.1f}" x2="{lx + 110.0:.1f}" y2="{iy:.1f}" '
                        f'stroke="{l_c}" stroke-width="{l_w}" {dash_attr} {mk_attr}/>'
                    )
            ny_note = ly + 112.0
            if ny_note + 24.0 < y_net_body_bot:
                out.append(
                    f'<text x="{lx:.1f}" y="{ny_note:.1f}" font-size="10" fill="#000000">'
                    f'（1）计划工期：{sched.start_date} 至 {sched.end_date}（总工期 {sched.total_calendar_days} 日历天）。</text>'
                )
            if ny_note + 42.0 < y_net_body_bot:
                out.append(
                    f'<text x="{lx:.1f}" y="{ny_note + 18.0:.1f}" font-size="10" fill="#000000">'
                    f'（2）箭线上方为工序名称，下方为持续天数(d)，波形线括号内为自由时差。</text>'
                )

        # Red Vertical Project Start Baseline with top/bottom small red triangles (exact match to 0713投标 network!)
        out.append(
            f'<line x1="{chart_x0:.1f}" y1="{y_net_body:.1f}" x2="{chart_x0:.1f}" y2="{y_net_body_bot:.1f}" '
            f'stroke="#ff0000" stroke-width="1.2"/>'
        )
        out.append(
            f'<polygon points="{chart_x0:.1f},{y_net_body:.1f} {chart_x0 - 3.5:.1f},{y_net_body + 6.0:.1f} {chart_x0 + 3.5:.1f},{y_net_body + 6.0:.1f}" '
            f'fill="none" stroke="#ff0000" stroke-width="0.9"/>'
        )
        out.append(
            f'<polygon points="{chart_x0:.1f},{y_net_body_bot:.1f} {chart_x0 - 3.5:.1f},{y_net_body_bot - 6.0:.1f} {chart_x0 + 3.5:.1f},{y_net_body_bot - 6.0:.1f}" '
            f'fill="none" stroke="#ff0000" stroke-width="0.9"/>'
        )

        def lane_y(ln: int) -> float:
            return y_net_body + 34.0 + ln * net_lane_h

        node_r = 9.5
        node_pos: dict[int, tuple[float, float]] = {
            nd.num: (x_at(nd.time), lane_y(nd.lane)) for nd in adm.nodes
        }

        # Draw Dashed Dummy / Connector Arrows (虚工作: crisp #000000 or #ff0000)
        for dm in adm.dummies:
            x1, y1 = node_pos[dm.i]
            x2, y2 = node_pos[dm.j]
            col = "#ff0000" if dm.is_critical else "#000000"
            mk = "url(#arrRed)" if dm.is_critical else "url(#arrBlk)"
            if abs(x2 - x1) < 1.5:
                sy1 = y1 + (node_r if y2 > y1 else -node_r)
                sy2 = y2 + (-node_r - 1.5 if y2 > y1 else node_r + 1.5)
                out.append(
                    f'<line x1="{x1:.1f}" y1="{sy1:.1f}" x2="{x2:.1f}" y2="{sy2:.1f}" '
                    f'stroke="{col}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{mk}"/>'
                )
            elif abs(y2 - y1) <= 3.0:
                out.append(
                    f'<line x1="{x1 + node_r:.1f}" y1="{y1:.1f}" x2="{x2 - node_r - 1.5:.1f}" y2="{y2:.1f}" '
                    f'stroke="{col}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{mk}"/>'
                )
            else:
                ey = y2 + (-node_r - 1.5 if y2 > y1 else node_r + 1.5)
                out.append(
                    f'<path d="M {x1 + node_r:.1f} {y1:.1f} L {x2:.1f} {y1:.1f} L {x2:.1f} {ey:.1f}" '
                    f'fill="none" stroke="{col}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{mk}"/>'
                )

        # Neighbor spacing for collision-free arrow labels
        lane_acts: dict[int, list[Any]] = {}
        for a in adm.activities:
            lane_acts.setdefault(a.lane, []).append(a)
        for ln_list in lane_acts.values():
            ln_list.sort(key=lambda z: (z.es, z.ef))
        act_slot_idx: dict[int, int] = {}
        act_avail_px: dict[int, float] = {}
        for ln_list in lane_acts.values():
            for idx_in_ln, a in enumerate(ln_list):
                act_slot_idx[a.task_seq] = idx_in_ln
                next_es = ln_list[idx_in_ln + 1].es if idx_in_ln + 1 < len(ln_list) else (horizon + 20)
                span_days = max(a.duration, next_es - a.es)
                act_avail_px[a.task_seq] = max(34.0, span_days * px_per_day - 6.0)

        # Draw Real Activity Arrows + Black Free-Float Waves (`(FF)` above wave!)
        for act in adm.activities:
            op = _op(act.task_seq)
            y_ln = lane_y(act.lane)
            x_start = x_at(act.es)
            x_ef = x_at(act.ef)
            x_tgt, y_tgt = node_pos[act.j]
            x_s_node, y_s_node = node_pos[act.i]
            a_col = "#ff0000" if act.is_critical else "#000000"
            a_w = "1.9" if act.is_critical else "1.2"
            a_mk = "url(#arrRed)" if act.is_critical else "url(#arrBlk)"

            out.append(f'<g opacity="{op:.2f}">')
            if abs(y_s_node - y_ln) > 2.0 or abs(x_s_node - x_start) > 2.0:
                out.append(
                    f'  <path d="M {x_s_node:.1f} {y_s_node + (node_r if y_ln > y_s_node else -node_r):.1f} '
                    f'L {x_start:.1f} {y_s_node + (node_r if y_ln > y_s_node else -node_r):.1f} L {x_start:.1f} {y_ln:.1f}" '
                    f'fill="none" stroke="{a_col}" stroke-width="1.05"/>'
                )
                ax1 = x_start
            else:
                ax1 = x_start + node_r

            has_wave = act.wave_ff > 0 and (x_tgt - x_ef) > 3.0
            same_end_lane = abs(y_tgt - y_ln) <= 2.0

            if act.milestone:
                out.append(
                    f'  <polygon points="{x_start:.1f},{y_ln - 5.5:.1f} {x_start + 5.5:.1f},{y_ln:.1f} '
                    f'{x_start:.1f},{y_ln + 5.5:.1f} {x_start - 5.5:.1f},{y_ln:.1f}" fill="#ff0000"/>'
                )
            else:
                ax2 = (x_ef - (node_r + 1.5)) if (not has_wave and same_end_lane) else x_ef
                ax2 = max(ax1 + 3.0, ax2)
                out.append(
                    f'  <line x1="{ax1:.1f}" y1="{y_ln:.1f}" x2="{ax2:.1f}" y2="{y_ln:.1f}" '
                    f'stroke="{a_col}" stroke-width="{a_w}" '
                    f'{"" if (has_wave or not same_end_lane) else f"marker-end=\"{a_mk}\""}/>'
                )

                # Fine black wavy line for Free Float + `(FF)` above wave (exact match to 0713投标 network!)
                if has_wave:
                    wx2 = (x_tgt - node_r - 1.5) if same_end_lane else x_tgt
                    out.append(
                        f'  <path d="{_wave_path(x_ef, max(x_ef + 3.0, wx2), y_ln, 2.2, 6.0)}" '
                        f'fill="none" stroke="#000000" stroke-width="1.0" '
                        f'{"marker-end=\"url(#arrBlk)\"" if same_end_lane else ""}/>'
                    )
                    if wx2 - x_ef >= 26.0:
                        out.append(
                            f'  <text x="{(x_ef + wx2) * 0.5:.1f}" y="{y_ln - 5.0:.1f}" text-anchor="middle" '
                            f'font-size="9" fill="#000000">({act.wave_ff})</text>'
                        )

                if not same_end_lane:
                    end_y = y_tgt - (node_r + 1.5) if y_tgt > y_ln else y_tgt + (node_r + 1.5)
                    vx = x_tgt if has_wave else x_ef
                    v_col = "#000000" if has_wave else a_col
                    v_mk = "url(#arrBlk)" if has_wave else a_mk
                    out.append(
                        f'  <path d="M {vx:.1f} {y_ln:.1f} L {x_tgt:.1f} {y_ln:.1f} L {x_tgt:.1f} {end_y:.1f}" '
                        f'fill="none" stroke="{v_col}" stroke-width="1.05" marker-end="{v_mk}"/>'
                    )

                # Clean task name above arrow & integer duration below arrow (all crisp black #000000!)
                mid_x = max(chart_x0 + 20.0, (ax1 + max(ax1 + 10.0, x_ef)) * 0.5)
                avail_w = act_avail_px.get(act.task_seq, 120.0)
                max_chars = max(3, min(18, int(avail_w / 10.5)))
                short_n = act.name[:max_chars] + ("…" if len(act.name) > max_chars else "")
                is_narrow = (x_ef - ax1) < 76.0
                slot_idx = act_slot_idx.get(act.task_seq, 0)
                if is_narrow:
                    y_above = (y_ln - 23.0) if (slot_idx % 2 == 1) else (y_ln - 13.5)
                    y_below = (y_ln + 26.0) if (slot_idx % 2 == 1) else (y_ln + 18.0)
                else:
                    y_above = y_ln - 6.0
                    y_below = y_ln + 13.5
                out.append(
                    f'  <text x="{mid_x:.1f}" y="{y_above:.1f}" text-anchor="middle" font-size="10" fill="#000000">{_esc(short_n)}</text>'
                )
                out.append(
                    f'  <text x="{mid_x:.1f}" y="{y_below:.1f}" text-anchor="middle" font-size="9.5" fill="#000000">{act.duration}</text>'
                )
            out.append("</g>")

        # Draw White Circle Event Nodes ①..Ⓝ (#FF0000 on critical path, #000000 on normal branches)
        for nd in adm.nodes:
            nx, ny = node_pos[nd.num]
            nc = "#ff0000" if nd.is_critical else "#000000"
            nw = "1.5" if nd.is_critical else "1.1"
            out.append(
                f'<circle cx="{nx:.1f}" cy="{ny:.1f}" r="{node_r:.1f}" fill="#ffffff" stroke="{nc}" stroke-width="{nw}"/>'
            )
            out.append(
                f'<text x="{nx:.1f}" y="{ny + 3.5:.1f}" text-anchor="middle" font-size="9.5" fill="{nc}">{nd.num}</text>'
            )

        # Bottom Mirrored 2-Tier Calendar Ruler (月 / 年)
        _draw_2tier_ruler(
            out, frame_x, chart_x0, chart_w, y_net_body_bot, ruler_row_h, px_per_day,
            top_spans, bot_cells, top_unit, bot_unit, mirrored=True, show_left_unit_box=not include_gantt,
        )
        cur_y = y_net_body_bot + net_bot_ruler_h
        out.append(
            f'<line x1="{frame_x:.1f}" y1="{cur_y:.1f}" x2="{frame_x + frame_w:.1f}" y2="{cur_y:.1f}" '
            f'stroke="#000000" stroke-width="1.0"/>'
        )

    # =========================================================================
    # SECTION 3: CO-AXIAL ENGINEERING LABOR HISTOGRAM (Only when workers > 0)
    # =========================================================================
    if include_labor:
        out.append(
            f'<rect x="{frame_x:.1f}" y="{cur_y:.1f}" width="{frame_w:.1f}" height="24.0" '
            f'fill="#ffffff" stroke="#000000" stroke-width="0.8"/>'
        )
        out.append(
            f'<text x="{frame_x + 10.0:.1f}" y="{cur_y + 16.5:.1f}" font-size="11" font-weight="700" fill="#000000">'
            f'劳动力动态分布图（单班高峰：{sched.peak_single_shift_workers}人 / 两班在册峰值：{sched.peak_registered_workers}人 / 日均：{sched.avg_single_shift_workers:.1f}人）</text>'
        )
        plot_top = cur_y + 34.0
        plot_bot = cur_y + labor_h - 10.0
        plot_h = plot_bot - plot_top
        max_y_val = max(10, int(math.ceil(max(sched.peak_registered_workers, sched.peak_single_shift_workers, 10) / 10.0) * 10))

        for frac in (0.0, 0.5, 1.0):
            gy = plot_bot - frac * plot_h
            gv = int(round(frac * max_y_val))
            out.append(
                f'<line x1="{chart_x0:.1f}" y1="{gy:.1f}" x2="{chart_x0 + chart_w:.1f}" y2="{gy:.1f}" '
                f'stroke="#d4d4d4" stroke-width="0.7" stroke-dasharray="3,3"/>'
            )
            out.append(
                f'<text x="{chart_x0 - 6.0:.1f}" y="{gy + 3.5:.1f}" text-anchor="end" font-size="9.5" fill="#000000">{gv}人</text>'
            )

        if sched.daily_single_shift_workers and sched.peak_single_shift_workers > 0:
            poly_pts = [f"{chart_x0:.1f},{plot_bot:.1f}"]
            line_pts: list[str] = []
            for d_i, w_val in enumerate(sched.daily_single_shift_workers):
                px1 = x_at(d_i)
                px2 = x_at(d_i + 1)
                py = plot_bot - (w_val / max_y_val) * plot_h
                line_pts.extend([f"{px1:.1f},{py:.1f}", f"{px2:.1f},{py:.1f}"])
            poly_pts.extend(line_pts)
            poly_pts.append(f"{x_at(len(sched.daily_single_shift_workers)):.1f},{plot_bot:.1f}")
            out.append(f'<polygon points="{" ".join(poly_pts)}" fill="#e5e7eb" opacity="0.65"/>')
            out.append(f'<polyline points="{" ".join(line_pts)}" fill="none" stroke="#000000" stroke-width="1.4"/>')

            pk_x = x_at(sched.peak_worker_day_offset + 0.5)
            pk_y = plot_bot - (sched.peak_single_shift_workers / max_y_val) * plot_h
            out.append(f'<circle cx="{pk_x:.1f}" cy="{pk_y:.1f}" r="3.0" fill="#ff0000"/>')
            out.append(
                f'<text x="{min(chart_x0 + chart_w - 70.0, max(chart_x0 + 50.0, pk_x)):.1f}" y="{max(plot_top + 9.0, pk_y - 5.0):.1f}" '
                f'text-anchor="middle" font-size="9.5" font-weight="700" fill="#ff0000">高峰 {sched.peak_single_shift_workers}人 ({sched.peak_worker_date[5:]})</text>'
            )

        cur_y += labor_h
        out.append(
            f'<line x1="{frame_x:.1f}" y1="{cur_y:.1f}" x2="{frame_x + frame_w:.1f}" y2="{cur_y:.1f}" '
            f'stroke="#000000" stroke-width="1.0"/>'
        )

    # =========================================================================
    # SECTION 4: AUTHENTIC ENGINEERING FOOTER (Project Page Bar OR Bid Legend+Notes)
    # =========================================================================
    if footer_h <= 30.0:
        # Pure MS Project Gantt bottom legend + "第 1 页" (matches 01_msp_cavern / 05_msp_slab!)
        cy_f = cur_y + 18.0
        lx0 = frame_x + 24.0
        out.append(f'<rect x="{lx0:.1f}" y="{cy_f - 8.5:.1f}" width="26" height="8" fill="#ff0000"/>')
        out.append(f'<text x="{lx0 + 32:.1f}" y="{cy_f - 1.0:.1f}" font-size="10.5" fill="#000000">关键线路</text>')
        out.append(f'<rect x="{lx0 + 96:.1f}" y="{cy_f - 8.5:.1f}" width="26" height="8" fill="#0000ff"/>')
        out.append(f'<text x="{lx0 + 128:.1f}" y="{cy_f - 1.0:.1f}" font-size="10.5" fill="#000000">非关键线路</text>')
        out.append(f'<rect x="{lx0 + 202:.1f}" y="{cy_f - 6.5:.1f}" width="26" height="3" fill="#000000"/>')
        out.append(f'<polygon points="{lx0 + 202:.1f},{cy_f - 6.5:.1f} {lx0 + 206:.1f},{cy_f - 6.5:.1f} {lx0 + 202:.1f},{cy_f - 1.0:.1f}" fill="#000000"/>')
        out.append(f'<polygon points="{lx0 + 228:.1f},{cy_f - 6.5:.1f} {lx0 + 224:.1f},{cy_f - 6.5:.1f} {lx0 + 228:.1f},{cy_f - 1.0:.1f}" fill="#000000"/>')
        out.append(f'<text x="{lx0 + 235:.1f}" y="{cy_f - 1.0:.1f}" font-size="10.5" fill="#000000">分部汇总</text>')
        out.append(
            f'<text x="{frame_x + frame_w * 0.5:.1f}" y="{cy_f - 1.0:.1f}" text-anchor="middle" font-size="10.5" fill="#000000">第 1 页</text>'
        )
    else:
        # Bid Network / Combo Standard Legend + `说明：(1)(2)(3)` Box (1:1 match to 0713投标 network bottom!)
        leg_box_w = 138.0
        out.append(
            f'<line x1="{frame_x + leg_box_w:.1f}" y1="{cur_y:.1f}" x2="{frame_x + leg_box_w:.1f}" y2="{cur_y + footer_h:.1f}" '
            f'stroke="#000000" stroke-width="0.9"/>'
        )
        # Left Legend Box
        lx = frame_x + 10.0
        out.append(f'<text x="{lx:.1f}" y="{cur_y + 15.0:.1f}" font-size="10" fill="#000000">关键工作</text>')
        out.append(f'<line x1="{lx + 48.0:.1f}" y1="{cur_y + 11.5:.1f}" x2="{lx + 112.0:.1f}" y2="{cur_y + 11.5:.1f}" stroke="#ff0000" stroke-width="1.8" marker-end="url(#arrRed)"/>')
        out.append(f'<text x="{lx:.1f}" y="{cur_y + 29.0:.1f}" font-size="10" fill="#000000">一般工作</text>')
        out.append(f'<line x1="{lx + 48.0:.1f}" y1="{cur_y + 25.5:.1f}" x2="{lx + 112.0:.1f}" y2="{cur_y + 25.5:.1f}" stroke="#000000" stroke-width="1.2" marker-end="url(#arrBlk)"/>')
        out.append(f'<text x="{lx:.1f}" y="{cur_y + 43.0:.1f}" font-size="10" fill="#000000">虚工作</text>')
        out.append(f'<line x1="{lx + 48.0:.1f}" y1="{cur_y + 39.5:.1f}" x2="{lx + 112.0:.1f}" y2="{cur_y + 39.5:.1f}" stroke="#000000" stroke-width="1.0" stroke-dasharray="4,2.5" marker-end="url(#arrBlk)"/>')
        out.append(f'<text x="{lx:.1f}" y="{cur_y + 54.5:.1f}" font-size="10" fill="#000000">时差</text>')
        out.append(f'<path d="{_wave_path(lx + 48.0, lx + 114.0, cur_y + 51.5, 2.0, 5.5)}" fill="none" stroke="#000000" stroke-width="1.0"/>')

        # Right `说明：` Engineering Notes Box + Title Stamp
        nx = frame_x + leg_box_w + 12.0
        stamp_w = 290.0
        sx0 = frame_x + frame_w - stamp_w
        has_stamp = sx0 > nx + 620.0
        avail_notes_px = (sx0 if has_stamp else (frame_x + frame_w)) - (nx + 42.0)
        max_crit_chars = max(24, int(avail_notes_px / 10.6) - 6)
        raw_crit = "→".join(sched.critical_path_names)
        crit_chain = raw_crit if len(raw_crit) <= max_crit_chars else (raw_crit[: max_crit_chars - 1] + "…")
        out.append(f'<text x="{nx:.1f}" y="{cur_y + 15.0:.1f}" font-size="10.5" font-weight="700" fill="#000000">说明：</text>')
        out.append(
            f'<text x="{nx + 36.0:.1f}" y="{cur_y + 15.0:.1f}" font-size="10" fill="#000000">'
            f'（1）本工程计划开工日期为 {sched.start_date}，计划完工日期为 {sched.end_date}，计划总工期 {sched.total_calendar_days} 日历天。</text>'
        )
        out.append(
            f'<text x="{nx + 36.0:.1f}" y="{cur_y + 32.5:.1f}" font-size="10" fill="#000000">'
            f'（2）关键线路：{_esc(crit_chain or "详见图中红线所示")}。</text>'
        )
        out.append(
            f'<text x="{nx + 36.0:.1f}" y="{cur_y + 49.5:.1f}" font-size="10" fill="#000000">'
            f'（3）本图依据 JGJ/T 121《工程网络计划技术规程》编制；箭线上方为工序名称，下方为工期(d)，波形线括号内为自由时差(d)。</text>'
        )

        # Compact right-corner title block stamp
        if has_stamp:
            out.append(f'<line x1="{sx0:.1f}" y1="{cur_y:.1f}" x2="{sx0:.1f}" y2="{cur_y + footer_h:.1f}" stroke="#000000" stroke-width="0.9"/>')
            out.append(f'<line x1="{sx0:.1f}" y1="{cur_y + footer_h * 0.5:.1f}" x2="{frame_x + frame_w:.1f}" y2="{cur_y + footer_h * 0.5:.1f}" stroke="#000000" stroke-width="0.8"/>')
            out.append(
                f'<text x="{sx0 + 10.0:.1f}" y="{cur_y + 19.0:.1f}" font-size="10" fill="#000000">'
                f'编制：{_esc(sched.meta.author)}    审核：{_esc(sched.meta.reviewer)}    批准：{_esc(sched.meta.approver)}</text>'
            )
            out.append(
                f'<text x="{sx0 + 10.0:.1f}" y="{cur_y + 47.0:.1f}" font-size="10" fill="#000000">'
                f'图号：{_esc(sched.meta.drawing_no)}    日期：{datetime.date.today().isoformat()}</text>'
            )

    out.append("</svg>")
    return "\n".join(out)


def _find_headless_browser() -> str | None:
    for name in ("chromium", "google-chrome", "google-chrome-stable", "microsoft-edge", "chromium-browser"):
        found = shutil.which(name)
        if found:
            return found
    return None


def export_svg_to_png(svg_content: str, out_png: pathlib.Path | str, scale: float = 2.0) -> pathlib.Path:
    """Rasterize SVG to crisp 300-DPI-class PNG for Word construction plans using local headless browser."""
    out = pathlib.Path(out_png)
    out.parent.mkdir(parents=True, exist_ok=True)

    m_w = re.search(r'width="(\d+(?:\.\d+)?)"', svg_content)
    m_h = re.search(r'height="(\d+(?:\.\d+)?)"', svg_content)
    w = int(float(m_w.group(1))) if m_w else 1600
    h = int(float(m_h.group(1))) if m_h else 1000

    browser = _find_headless_browser()
    if not browser:
        raise RuntimeError("未检测到本地 Chromium / Chrome / Edge，请直接导出矢量 SVG 或 PDF")

    html_doc = (
        "<!doctype html><html><head><meta charset='utf-8'>"
        "<style>*{margin:0;padding:0;box-sizing:border-box}html,body{background:#fff;overflow:hidden}</style>"
        f"</head><body>{svg_content}</body></html>"
    )
    with tempfile.NamedTemporaryFile("w", suffix=".html", delete=False, encoding="utf-8") as tf:
        tf.write(html_doc)
        tmp_html = pathlib.Path(tf.name)
    try:
        subprocess.run(
            [
                browser,
                "--headless",
                "--disable-gpu",
                "--no-sandbox",
                "--hide-scrollbars",
                f"--force-device-scale-factor={scale}",
                f"--window-size={w},{h + 80}",
                f"--screenshot={out}",
                tmp_html.as_uri(),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=45,
        )
    finally:
        tmp_html.unlink(missing_ok=True)
    return out
