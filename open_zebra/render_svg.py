"""Zebra-Grade Synchronized 3-Chart Vector SVG + 300DPI PNG/PDF Renderer.

Renders on a unified horizontal Engineering Time Scale:
  1. WBS Hierarchical Gantt Chart (国标分部分项横道图，带自由时差虚线拖尾、里程碑菱形、停工期灰影、前锋线)
  2. Dual-Code Time-Scaled Network Diagram (国标双代号时标网络图：①→②圆圈节点、双红线关键线路、水平波形线自由时差 FF、虚箭线虚工作)
  3. Co-axial Daily Labor Dynamic Curve (下部同轴《劳动力动态分布曲线图》：阶梯折线 + 平均线 + 高峰人数标注)
  4. National-Standard Construction Title Block (国标工程会签图签栏)
"""

from __future__ import annotations

import datetime
import html
import math
import pathlib
import shutil
import subprocess
import tempfile
from typing import Any

from .adm import AdmNetwork, build_adm_network
from .cpm import ComputedSchedule, EngineeringCalendar, parse_date


def _esc(s: str) -> str:
    return html.escape(str(s or ""), quote=True)


def _wave_path(x1: float, x2: float, y: float, amp: float = 3.2, pitch: float = 8.0) -> str:
    """Generate crisp horizontal sine-wave SVG path (水平波形线自由时差 FF)."""
    span = x2 - x1
    if span <= 2.0:
        return f"M {x1:.1f} {y:.1f} L {x2:.1f} {y:.1f}"
    waves = max(1, int(round(span / pitch)))
    step = span / waves
    cmds = [f"M {x1:.1f} {y:.1f}"]
    cur = x1
    for _ in range(waves):
        mid = cur + step * 0.5
        nxt = cur + step
        c1 = cur + step * 0.25
        c2 = cur + step * 0.75
        cmds.append(f"Q {c1:.1f} {y - amp:.1f} {mid:.1f} {y:.1f}")
        cmds.append(f"Q {c2:.1f} {y + amp:.1f} {nxt:.1f} {y:.1f}")
        cur = nxt
    return " ".join(cmds)


def render_schedule_svg(
    sched: ComputedSchedule,
    view: str = "combo",          # combo | gantt | network | labor
    spotlight_seq: int = 0,       # >0 dims unrelated tasks and highlights upstream+downstream chain
    show_labor: bool = True,
    show_frontline: bool = True,
) -> str:
    """Render publication-grade SVG with synchronized time axis and GB construction title block."""
    adm: AdmNetwork = build_adm_network(sched)
    horizon = max(1, sched.total_work_days)
    base_dt = parse_date(sched.meta.start_date)
    cal = EngineeringCalendar(base_dt, sched.meta.workweek_days, sched.meta.holidays)

    include_gantt = view in ("combo", "gantt")
    include_network = view in ("combo", "network")
    include_labor = show_labor or (view == "labor")
    if view == "labor":
        include_gantt = False
        include_network = False
        include_labor = True
    elif view == "combo" and sched.peak_single_shift_workers <= 0:
        include_labor = False

    # Spotlight highlight set
    spot_active = spotlight_seq > 0 and spotlight_seq in sched.spotlight_graph
    spot_up: set[int] = set()
    spot_down: set[int] = set()
    spot_focus: set[int] = set()
    if spot_active:
        info = sched.spotlight_graph[spotlight_seq]
        spot_up = set(info.get("upstream", []))
        spot_down = set(info.get("downstream", []))
        spot_focus = {spotlight_seq} | set(info.get("descendants", []))

    def _task_opacity(seq: int) -> float:
        if not spot_active:
            return 1.0
        if seq in spot_focus or seq in spot_up or seq in spot_down:
            return 1.0
        return 0.18

    # Adaptive horizontal day width so both 20-day and 500-day projects render cleanly
    if horizon <= 45:
        px_per_day = 24.0
        tick_step = 1
    elif horizon <= 110:
        px_per_day = 14.0
        tick_step = 5
    elif horizon <= 240:
        px_per_day = 8.5
        tick_step = 10
    else:
        px_per_day = max(4.2, 1300.0 / horizon)
        tick_step = 15

    left_table_w = 520.0 if include_gantt else 150.0
    pad_outer = 24.0
    right_margin = 36.0
    chart_x0 = pad_outer + left_table_w
    chart_w = max(620.0, horizon * px_per_day + 185.0)
    total_w = chart_x0 + chart_w + right_margin

    header_h = 66.0
    axis_h = 50.0
    gantt_row_h = 30.0
    gantt_h = (len(sched.tasks) * gantt_row_h + 12.0) if include_gantt else 0.0

    net_lane_h = 68.0
    net_header_h = 28.0 if include_network else 0.0
    net_body_h = (max(2, adm.lane_count) * net_lane_h + 44.0) if include_network else 0.0
    net_h = net_header_h + net_body_h

    labor_header_h = 28.0 if include_labor else 0.0
    labor_body_h = 128.0 if include_labor else 0.0
    labor_h = labor_header_h + labor_body_h

    title_block_h = 74.0
    y_axis = pad_outer + header_h
    y_gantt = y_axis + axis_h
    y_net = y_gantt + gantt_h
    y_labor = y_net + net_h
    y_footer = y_labor + labor_h
    total_h = y_footer + title_block_h + pad_outer

    def x_at(day_offset: float) -> float:
        return chart_x0 + day_offset * px_per_day

    out: list[str] = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{total_w:.0f}" height="{total_h:.0f}" '
        f'viewBox="0 0 {total_w:.0f} {total_h:.0f}" style="background:#ffffff;font-family:\'Noto Sans CJK SC\',\'Microsoft YaHei\',\'PingFang SC\',sans-serif;">',
        "<defs>",
        '  <marker id="arrCrit" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#d92d20"/></marker>',
        '  <marker id="arrNorm" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#155eef"/></marker>',
        '  <marker id="arrDummy" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto-start-reverse">'
        '    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#475467"/></marker>',
        '  <pattern id="stopHatch" width="8" height="8" patternTransform="rotate(45 0 0)" patternUnits="userSpaceOnUse">'
        '    <line x1="0" y1="0" x2="0" y2="8" stroke="#cbd5e1" stroke-width="2.5"/></pattern>',
        "</defs>",
        # GB Outer Double Engineering Frame
        f'<rect x="8" y="8" width="{total_w - 16:.0f}" height="{total_h - 16:.0f}" fill="#ffffff" stroke="#0f172a" stroke-width="2.2"/>',
        f'<rect x="{pad_outer:.0f}" y="{pad_outer:.0f}" width="{total_w - 2 * pad_outer:.0f}" height="{total_h - 2 * pad_outer:.0f}" fill="none" stroke="#1e293b" stroke-width="1.1"/>',
    ]

    inner_w = total_w - 2 * pad_outer
    # Top Banner Header + Legend
    view_subtitle = {
        "combo": "施工进度分部分项横道图 · 双代号时标网络图 · 劳动力动态曲线图（三图同轴联动）",
        "gantt": "施工进度计划分部分项横道图及劳动力动态曲线图",
        "network": "施工进度计划双代号时标网络图及劳动力动态曲线图",
        "labor": "施工期间每日劳动力动态分布曲线图",
    }.get(view, "施工总进度计划图")

    out.extend([
        f'<rect x="{pad_outer:.0f}" y="{pad_outer:.0f}" width="{inner_w:.0f}" height="{header_h:.0f}" fill="#f8fafc" stroke="#334155" stroke-width="1"/>',
        f'<text x="{pad_outer + 18:.0f}" y="{pad_outer + 29:.0f}" font-size="20" font-weight="800" fill="#0f172a">{_esc(sched.meta.project_name)}</text>',
        f'<text x="{pad_outer + 18:.0f}" y="{pad_outer + 51:.0f}" font-size="12.5" font-weight="600" fill="#475467">'
        f'{_esc(view_subtitle)}  ｜  计划工期：{sched.start_date} 至 {sched.end_date}（共 {sched.total_calendar_days} 日历天 / {sched.total_work_days} 作业天）</text>',
    ])

    # Top-Right Legend
    lx = total_w - pad_outer - 520
    ly = pad_outer + 22
    out.extend([
        f'<line x1="{lx}" y1="{ly}" x2="{lx + 34}" y2="{ly}" stroke="#d92d20" stroke-width="4" marker-end="url(#arrCrit)"/>',
        f'<text x="{lx + 40}" y="{ly + 4}" font-size="11.5" font-weight="700" fill="#b42318">关键线路/关键工序</text>',
        f'<line x1="{lx + 152}" y1="{ly}" x2="{lx + 186}" y2="{ly}" stroke="#155eef" stroke-width="2.6" marker-end="url(#arrNorm)"/>',
        f'<text x="{lx + 192}" y="{ly + 4}" font-size="11.5" fill="#1e293b">非关键工作</text>',
        f'<path d="{_wave_path(lx + 265, lx + 303, ly, 3.0, 7.5)}" fill="none" stroke="#0d9488" stroke-width="1.8"/>',
        f'<text x="{lx + 308}" y="{ly + 4}" font-size="11.5" fill="#0f766e">自由时差波形线(FF)</text>',
        f'<line x1="{lx + 422}" y1="{ly}" x2="{lx + 454}" y2="{ly}" stroke="#475467" stroke-width="1.6" stroke-dasharray="5,3" marker-end="url(#arrDummy)"/>',
        f'<text x="{lx + 460}" y="{ly + 4}" font-size="11.5" fill="#334155">虚工作</text>',
    ])

    # Time Scale Header (Month Band + Day/Offset Tick Band) & Vertical Grid Lines
    grid_bottom = y_footer
    out.append(
        f'<rect x="{pad_outer:.0f}" y="{y_axis:.0f}" width="{inner_w:.0f}" height="{axis_h:.0f}" fill="#f1f5f9" stroke="#334155" stroke-width="1"/>'
    )
    out.append(
        f'<line x1="{chart_x0:.1f}" y1="{y_axis:.1f}" x2="{chart_x0:.1f}" y2="{grid_bottom:.1f}" stroke="#1e293b" stroke-width="1.2"/>'
    )
    out.append(
        f'<line x1="{chart_x0:.1f}" y1="{y_axis + 25:.1f}" x2="{total_w - pad_outer:.1f}" y2="{y_axis + 25:.1f}" stroke="#94a3b8" stroke-width="0.9"/>'
    )

    # Month groupings across horizon
    month_spans: list[tuple[str, int, int]] = []
    for d_idx in range(horizon + 1):
        dt = cal.work_offset_to_date(d_idx)
        m_lbl = f"{dt.year}年{dt.month:02d}月"
        if not month_spans or month_spans[-1][0] != m_lbl:
            if month_spans:
                prev_lbl, prev_s, _ = month_spans[-1]
                month_spans[-1] = (prev_lbl, prev_s, d_idx)
            month_spans.append((m_lbl, d_idx, d_idx + 1))
        else:
            prev_lbl, prev_s, _ = month_spans[-1]
            month_spans[-1] = (prev_lbl, prev_s, d_idx + 1)

    for m_lbl, ds, de in month_spans:
        mx1 = x_at(ds)
        mx2 = x_at(min(horizon, de))
        out.append(f'<line x1="{mx1:.1f}" y1="{y_axis:.1f}" x2="{mx1:.1f}" y2="{grid_bottom:.1f}" stroke="#cbd5e1" stroke-width="0.9"/>')
        if mx2 - mx1 >= 48:
            out.append(
                f'<text x="{(mx1 + mx2) / 2:.1f}" y="{y_axis + 17:.1f}" text-anchor="middle" font-size="11.5" font-weight="700" fill="#1e293b">{m_lbl}</text>'
            )

    for d_idx in range(0, horizon + 1, tick_step):
        tx = x_at(d_idx)
        dt = cal.work_offset_to_date(d_idx)
        out.append(f'<line x1="{tx:.1f}" y1="{y_axis + 25:.1f}" x2="{tx:.1f}" y2="{grid_bottom:.1f}" stroke="#e2e8f0" stroke-width="0.75"/>')
        lbl = f"{dt.day:02d}" if tick_step == 1 else f"D{d_idx}({dt.month}/{dt.day})"
        out.append(
            f'<text x="{tx + 2:.1f}" y="{y_axis + 42:.1f}" font-size="10" fill="#475467">{lbl}</text>'
        )

    # =========================================================================
    # SECTION 1: WBS HIERARCHICAL GANTT CHART
    # =========================================================================
    if include_gantt:
        # Left Table Column Headers
        cols = [
            (0, 42, "序号"),
            (42, 232, "WBS 分部分项 / 工序名称"),
            (274, 72, "工程量"),
            (346, 48, "工期"),
            (394, 72, "前置关系"),
            (466, 54, "总时差"),
        ]
        for cx, cw, ctitle in cols:
            gx = pad_outer + cx
            if cx > 0:
                out.append(f'<line x1="{gx:.1f}" y1="{y_axis:.1f}" x2="{gx:.1f}" y2="{y_gantt + gantt_h:.1f}" stroke="#cbd5e1" stroke-width="0.8"/>')
            out.append(
                f'<text x="{gx + cw / 2:.1f}" y="{y_axis + 31:.1f}" text-anchor="middle" font-size="11.5" font-weight="800" fill="#0f172a">{ctitle}</text>'
            )

        bar_cy_of: dict[int, float] = {}
        for r_i, t in enumerate(sched.tasks):
            ry = y_gantt + r_i * gantt_row_h
            cy = ry + gantt_row_h * 0.5
            bar_cy_of[t.seq] = cy
            op = _task_opacity(t.seq)
            row_bg = "#f8fafc" if t.is_summary else ("#fff5f5" if (t.is_critical and op == 1.0) else ("#ffffff" if r_i % 2 == 0 else "#fcfcfd"))
            out.append(
                f'<rect x="{pad_outer:.1f}" y="{ry:.1f}" width="{inner_w:.1f}" height="{gantt_row_h:.1f}" fill="{row_bg}" fill-opacity="{0.75 * op:.2f}"/>'
            )
            out.append(
                f'<line x1="{pad_outer:.1f}" y1="{ry + gantt_row_h:.1f}" x2="{total_w - pad_outer:.1f}" y2="{ry + gantt_row_h:.1f}" stroke="#e2e8f0" stroke-width="0.8"/>'
            )

            # Table cells
            fw = "800" if t.is_summary else ("700" if t.is_critical else "500")
            txt_col = "#b42318" if (t.is_critical and not t.is_summary) else "#0f172a"
            indent = (t.level - 1) * 12
            prefix = "▼ " if t.is_summary else ("◆ " if t.milestone else "")
            disp_name = (prefix + t.name)[:20]
            pred_str = (", ".join(l.format_code() for l in t.links))[:10]

            out.extend([
                f'<g opacity="{op:.2f}">',
                f'  <text x="{pad_outer + 21:.1f}" y="{cy + 4:.1f}" text-anchor="middle" font-size="11" font-weight="{fw}" fill="{txt_col}">{t.seq}</text>',
                f'  <text x="{pad_outer + 48 + indent:.1f}" y="{cy + 4:.1f}" font-size="11.5" font-weight="{fw}" fill="{txt_col}">{_esc(disp_name)}</text>',
                f'  <text x="{pad_outer + 310:.1f}" y="{cy + 4:.1f}" text-anchor="middle" font-size="10.5" fill="#475467">{_esc(t.quantity[:9])}</text>',
                f'  <text x="{pad_outer + 370:.1f}" y="{cy + 4:.1f}" text-anchor="middle" font-size="11" font-weight="{fw}" fill="{txt_col}">{"里程碑" if t.milestone else f"{t.duration}d"}</text>',
                f'  <text x="{pad_outer + 430:.1f}" y="{cy + 4:.1f}" text-anchor="middle" font-size="10.5" fill="#334155">{_esc(pred_str)}</text>',
                f'  <text x="{pad_outer + 493:.1f}" y="{cy + 4:.1f}" text-anchor="middle" font-size="10.5" fill="#64748b">{"-" if t.is_summary else f"{t.tf}d"}</text>',
            ])

            # Right Gantt Bar / Summary Bracket / Milestone Diamond
            bx1 = x_at(t.es)
            bx2 = x_at(t.ef)
            if t.is_summary:
                bw = max(6.0, bx2 - bx1)
                out.append(f'  <rect x="{bx1:.1f}" y="{cy - 5:.1f}" width="{bw:.1f}" height="6" rx="2" fill="#1e293b"/>')
                out.append(f'  <polygon points="{bx1:.1f},{cy - 5:.1f} {bx1 + 6:.1f},{cy + 1:.1f} {bx1:.1f},{cy + 6:.1f}" fill="#1e293b"/>')
                out.append(f'  <polygon points="{bx1 + bw:.1f},{cy - 5:.1f} {bx1 + bw - 6:.1f},{cy + 1:.1f} {bx1 + bw:.1f},{cy + 6:.1f}" fill="#1e293b"/>')
            elif t.milestone:
                out.append(
                    f'  <polygon points="{bx1:.1f},{cy - 7:.1f} {bx1 + 7:.1f},{cy:.1f} {bx1:.1f},{cy + 7:.1f} {bx1 - 7:.1f},{cy:.1f}" '
                    f'fill="#d92d20" stroke="#7f1d1d" stroke-width="1.2"/>'
                )
                out.append(f'  <text x="{bx1 + 11:.1f}" y="{cy + 4:.1f}" font-size="10.5" font-weight="700" fill="#b42318">{_esc(t.name)} ({t.start_date[5:]})</text>')
            else:
                bw = max(4.0, bx2 - bx1)
                b_fill = "#d92d20" if t.is_critical else "#2563eb"
                out.append(f'  <rect x="{bx1:.1f}" y="{cy - 7:.1f}" width="{bw:.1f}" height="14" rx="3" fill="{b_fill}"/>')
                if t.progress_pct > 0:
                    pw = bw * (t.progress_pct / 100.0)
                    out.append(f'  <rect x="{bx1:.1f}" y="{cy + 3:.1f}" width="{pw:.1f}" height="4" rx="1.5" fill="#16a34a"/>')
                if t.ff > 0:
                    fx2 = x_at(t.ef + t.ff)
                    out.append(f'  <path d="{_wave_path(bx2, fx2, cy, 2.5, 7.0)}" fill="none" stroke="#0d9488" stroke-width="1.5"/>')
                out.append(
                    f'  <text x="{bx2 + (t.ff * px_per_day if t.ff > 0 else 0) + 6:.1f}" y="{cy + 4:.1f}" font-size="10" fill="#334155">'
                    f'{_esc(t.name[:14])} ({t.duration}d)</text>'
                )
            out.append("</g>")

        # Optional Frontline (前锋线) on Gantt when status_date is set
        if show_frontline and sched.meta.status_date:
            st_off = cal.date_to_work_offset(parse_date(sched.meta.status_date, base_dt))
            if 0 < st_off <= horizon:
                sx = x_at(st_off)
                pts = [f"{sx:.1f},{y_gantt:.1f}"]
                for t in sched.tasks:
                    if t.is_summary or t.milestone:
                        continue
                    if t.es < st_off < t.ef or (t.progress_pct > 0 and t.es <= st_off):
                        actual_off = t.es + t.duration * (t.progress_pct / 100.0)
                        pts.append(f"{x_at(actual_off):.1f},{bar_cy_of[t.seq]:.1f}")
                pts.append(f"{sx:.1f},{y_gantt + gantt_h:.1f}")
                out.append(f'<polyline points="{" ".join(pts)}" fill="none" stroke="#e11d48" stroke-width="2.2" stroke-dasharray="6,3"/>')

        out.append(f'<line x1="{pad_outer:.1f}" y1="{y_gantt + gantt_h:.1f}" x2="{total_w - pad_outer:.1f}" y2="{y_gantt + gantt_h:.1f}" stroke="#1e293b" stroke-width="1.4"/>')

    # =========================================================================
    # SECTION 2: DUAL-CODE TIME-SCALED NETWORK DIAGRAM (国标双代号时标网络图)
    # =========================================================================
    if include_network:
        out.append(
            f'<rect x="{pad_outer:.1f}" y="{y_net:.1f}" width="{inner_w:.1f}" height="{net_header_h:.1f}" fill="#eff6ff" stroke="#334155" stroke-width="0.9"/>'
        )
        out.append(
            f'<text x="{pad_outer + 14:.1f}" y="{y_net + 19:.1f}" font-size="12.5" font-weight="800" fill="#1e3a8a">'
            f'双代号时标网络图（节点编号 ①→{len(adm.nodes)} 严格拓扑递增 · 主关键线路置顶双红线 · 水平波形线表征自由时差 FF）</text>'
        )

        net_lane_h = 62.0
        def lane_y(ln: int) -> float:
            return y_net + net_header_h + 32.0 + ln * net_lane_h

        # Left Swimlane Labels
        for ln in range(max(1, adm.lane_count)):
            ly_val = lane_y(ln)
            lbl = "关键主线脊" if ln == 0 else f"平行流水线 {ln}"
            out.append(f'<line x1="{chart_x0:.1f}" y1="{ly_val:.1f}" x2="{total_w - pad_outer:.1f}" y2="{ly_val:.1f}" stroke="#f1f5f9" stroke-width="1"/>')
            out.append(
                f'<text x="{chart_x0 - 12:.1f}" y="{ly_val + 4:.1f}" text-anchor="end" font-size="11" font-weight="{"800" if ln == 0 else "600"}" '
                f'fill="{"#b42318" if ln == 0 else "#475467"}">{lbl}</text>'
            )

        node_pos: dict[int, tuple[float, float]] = {
            nd.num: (x_at(nd.time), lane_y(nd.lane)) for nd in adm.nodes
        }
        node_r = 10.5

        # Draw Dashed Dummy / Lag Connector Arrows first
        for dm in adm.dummies:
            x1, y1 = node_pos[dm.i]
            x2, y2 = node_pos[dm.j]
            dx, dy = x2 - x1, y2 - y1
            dist = math.hypot(dx, dy)
            if dist < 1.0:
                continue
            sx1 = x1 + (dx / dist) * node_r
            sy1 = y1 + (dy / dist) * node_r
            sx2 = x2 - (dx / dist) * (node_r + 2)
            sy2 = y2 - (dy / dist) * (node_r + 2)
            col = "#d92d20" if dm.is_critical else "#475467"
            mk = "url(#arrCrit)" if dm.is_critical else "url(#arrDummy)"
            if abs(x2 - x1) < 1.5:
                out.append(
                    f'<line x1="{sx1:.1f}" y1="{sy1:.1f}" x2="{sx2:.1f}" y2="{sy2:.1f}" '
                    f'stroke="{col}" stroke-width="1.6" stroke-dasharray="5,3" marker-end="{mk}"/>'
                )
            else:
                # Orthogonal time-scaled connector: horizontal dashed lag then vertical drop
                mid_y = y2 + (-node_r - 2 if y2 > y1 else node_r + 2) if abs(y2 - y1) > 4 else y2
                if abs(y2 - y1) <= 4:
                    out.append(
                        f'<line x1="{sx1:.1f}" y1="{y1:.1f}" x2="{x2 - node_r - 2:.1f}" y2="{y2:.1f}" '
                        f'stroke="{col}" stroke-width="1.6" stroke-dasharray="5,3" marker-end="{mk}"/>'
                    )
                else:
                    out.append(
                        f'<path d="M {x1 + node_r:.1f} {y1:.1f} L {x2:.1f} {y1:.1f} L {x2:.1f} {mid_y:.1f}" '
                        f'fill="none" stroke="{col}" stroke-width="1.5" stroke-dasharray="5,3" marker-end="{mk}"/>'
                    )
            if dm.label:
                out.append(
                    f'<text x="{(x1 + x2) / 2:.1f}" y="{(y1 + y2) / 2 - 4:.1f}" text-anchor="middle" font-size="9.5" fill="{col}">{_esc(dm.label)}</text>'
                )

        # Pre-compute lane neighbors to prevent horizontal text collisions on short consecutive arrows
        lane_acts: dict[int, list[ Any ]] = {}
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
                act_avail_px[a.task_seq] = max(36.0, span_days * px_per_day - 8.0)

        # Draw Real Activity Arrows + Free-Float Waves
        for act in adm.activities:
            op = _task_opacity(act.task_seq)
            y_ln = lane_y(act.lane)
            x_start = x_at(act.es)
            x_ef = x_at(act.ef)
            x_tgt, y_tgt = node_pos[act.j]
            x_s_node, y_s_node = node_pos[act.i]

            out.append(f'<g opacity="{op:.2f}">')
            # If start node sits on another lane at same timestamp, drop vertical starter
            if abs(y_s_node - y_ln) > 2.0 or abs(x_s_node - x_start) > 2.0:
                out.append(
                    f'  <path d="M {x_s_node:.1f} {y_s_node + (node_r if y_ln > y_s_node else -node_r):.1f} L {x_start:.1f} {y_ln:.1f}" '
                    f'fill="none" stroke="{"#d92d20" if act.is_critical else "#475467"}" stroke-width="1.4" stroke-dasharray="4,3"/>'
                )
                ax1 = x_start
            else:
                ax1 = x_start + node_r

            has_wave = act.wave_ff > 0 and (x_tgt - x_ef) > 3.0
            same_end_lane = abs(y_tgt - y_ln) <= 2.0

            if act.milestone:
                out.append(
                    f'  <polygon points="{x_start:.1f},{y_ln - 7:.1f} {x_start + 7:.1f},{y_ln:.1f} {x_start:.1f},{y_ln + 7:.1f} {x_start - 7:.1f},{y_ln:.1f}" fill="#d92d20"/>'
                )
            else:
                ax2 = (x_ef - (node_r + 2)) if (not has_wave and same_end_lane) else x_ef
                ax2 = max(ax1 + 4.0, ax2)
                if act.is_critical:
                    # Double-red line style for Critical Path (斑马经典双红线/粗红线)
                    out.append(
                        f'  <line x1="{ax1:.1f}" y1="{y_ln - 1.6:.1f}" x2="{ax2:.1f}" y2="{y_ln - 1.6:.1f}" stroke="#d92d20" stroke-width="1.8"/>'
                    )
                    out.append(
                        f'  <line x1="{ax1:.1f}" y1="{y_ln + 1.6:.1f}" x2="{ax2:.1f}" y2="{y_ln + 1.6:.1f}" stroke="#d92d20" stroke-width="1.8" '
                        f'{"" if (has_wave or not same_end_lane) else "marker-end=\"url(#arrCrit)\""}/>'
                    )
                    if not has_wave and same_end_lane:
                        out.append(
                            f'  <line x1="{ax2 - 6:.1f}" y1="{y_ln:.1f}" x2="{ax2:.1f}" y2="{y_ln:.1f}" stroke="#d92d20" stroke-width="2.6" marker-end="url(#arrCrit)"/>'
                        )
                else:
                    out.append(
                        f'  <line x1="{ax1:.1f}" y1="{y_ln:.1f}" x2="{ax2:.1f}" y2="{y_ln:.1f}" stroke="#155eef" stroke-width="2.4" '
                        f'{"" if (has_wave or not same_end_lane) else "marker-end=\"url(#arrNorm)\""}/>'
                    )

                # Horizontal wavy line for Free Float (水平波形线)
                if has_wave:
                    wx2 = (x_tgt - node_r - 2) if same_end_lane else x_tgt
                    out.append(
                        f'  <path d="{_wave_path(x_ef, max(x_ef + 3, wx2), y_ln, 3.2, 8.0)}" fill="none" stroke="#0d9488" stroke-width="1.8" '
                        f'{"marker-end=\"url(#arrNorm)\"" if same_end_lane else ""}/>'
                    )

                # Vertical drop into target node if target node is on a different swimlane
                if not same_end_lane:
                    end_y = y_tgt - (node_r + 2) if y_tgt > y_ln else y_tgt + (node_r + 2)
                    vx = x_tgt if has_wave else x_ef
                    out.append(
                        f'  <path d="M {vx:.1f} {y_ln:.1f} L {x_tgt:.1f} {y_ln:.1f} L {x_tgt:.1f} {end_y:.1f}" fill="none" '
                        f'stroke="{"#d92d20" if act.is_critical else "#155eef"}" stroke-width="1.8" '
                        f'marker-end="{"url(#arrCrit)" if act.is_critical else "url(#arrNorm)"}"/>'
                    )

                # Label above arrow (Task Name) & below arrow (Duration + FF) with collision-free width & stagger
                mid_x = max(chart_x0 + 28.0, (ax1 + max(ax1 + 12.0, x_ef)) * 0.5)
                lbl_col = "#b42318" if act.is_critical else "#0f172a"
                avail_w = act_avail_px.get(act.task_seq, 120.0)
                max_chars = max(3, min(16, int(avail_w / 11.2) - 2))
                short_n = act.name[:max_chars] + ("…" if len(act.name) > max_chars else "")
                is_narrow = (x_ef - ax1) < 84.0
                slot_idx = act_slot_idx.get(act.task_seq, 0)
                if is_narrow:
                    y_above = (y_ln - 25.0) if (slot_idx % 2 == 1) else (y_ln - 14.5)
                    y_below = (y_ln + 29.0) if (slot_idx % 2 == 1) else (y_ln + 20.0)
                else:
                    y_above = y_ln - 7.5
                    y_below = y_ln + 15.0
                sub_lbl = f"{act.duration}d" + (f" FF={act.wave_ff}d" if (act.wave_ff > 0 and avail_w >= 68.0) else "")
                out.append(
                    f'  <text x="{mid_x:.1f}" y="{y_above:.1f}" text-anchor="middle" font-size="10" font-weight="700" fill="{lbl_col}">[{act.task_seq}]{_esc(short_n)}</text>'
                )
                out.append(
                    f'  <text x="{mid_x:.1f}" y="{y_below:.1f}" text-anchor="middle" font-size="9.5" fill="#475467">{sub_lbl}</text>'
                )
            out.append("</g>")

        # Draw Dual-Code Event Circle Nodes ①..Ⓝ on top
        for nd in adm.nodes:
            nx, ny = node_pos[nd.num]
            stroke_c = "#d92d20" if nd.is_critical else "#1e3a8a"
            fill_c = "#fff1f2" if nd.is_critical else "#ffffff"
            out.append(
                f'<circle cx="{nx:.1f}" cy="{ny:.1f}" r="{node_r:.1f}" fill="{fill_c}" stroke="{stroke_c}" stroke-width="{"2.2" if nd.is_critical else "1.6"}"/>'
            )
            out.append(
                f'<text x="{nx:.1f}" y="{ny + 3.8:.1f}" text-anchor="middle" font-size="10.5" font-weight="800" fill="{stroke_c}">{nd.num}</text>'
            )

        out.append(f'<line x1="{pad_outer:.1f}" y1="{y_net + net_h:.1f}" x2="{total_w - pad_outer:.1f}" y2="{y_net + net_h:.1f}" stroke="#1e293b" stroke-width="1.4"/>')

    # =========================================================================
    # SECTION 3: CO-AXIAL DAILY LABOR DYNAMIC CURVE (同轴劳动力动态分布曲线)
    # =========================================================================
    if include_labor:
        out.append(
            f'<rect x="{pad_outer:.1f}" y="{y_labor:.1f}" width="{inner_w:.1f}" height="{labor_header_h:.1f}" fill="#f0fdf4" stroke="#334155" stroke-width="0.9"/>'
        )
        out.append(
            f'<text x="{pad_outer + 14:.1f}" y="{y_labor + 19:.1f}" font-size="12.5" font-weight="800" fill="#166534">'
            f'同轴劳动力动态分布曲线图（单班同时作业高峰：{sched.peak_single_shift_workers} 人 / 两班在册峰值：{sched.peak_registered_workers} 人 / 日均：{sched.avg_single_shift_workers:.1f} 人）</text>'
        )

        plot_top = y_labor + labor_header_h + 16.0
        plot_bot = y_labor + labor_h - 14.0
        plot_h = max(40.0, plot_bot - plot_top)
        max_w_val = max(10, sched.peak_single_shift_workers)

        # Y-axis ticks on left
        for frac in (0.0, 0.5, 1.0):
            val = int(round(max_w_val * frac))
            yy = plot_bot - frac * plot_h
            out.append(f'<line x1="{chart_x0:.1f}" y1="{yy:.1f}" x2="{total_w - pad_outer:.1f}" y2="{yy:.1f}" stroke="#e2e8f0" stroke-width="0.8" stroke-dasharray="3,3"/>')
            out.append(f'<text x="{chart_x0 - 10:.1f}" y="{yy + 4:.1f}" text-anchor="end" font-size="10.5" fill="#475467">{val}人</text>')

        if sched.daily_single_shift_workers and sched.peak_single_shift_workers > 0:
            poly_pts = [f"{chart_x0:.1f},{plot_bot:.1f}"]
            line_pts: list[str] = []
            for d_i, w_cnt in enumerate(sched.daily_single_shift_workers):
                xx1 = x_at(d_i)
                xx2 = x_at(d_i + 1)
                yy = plot_bot - (w_cnt / max_w_val) * plot_h
                line_pts.append(f"{xx1:.1f},{yy:.1f}")
                line_pts.append(f"{xx2:.1f},{yy:.1f}")
            poly_pts.extend(line_pts)
            poly_pts.append(f"{x_at(len(sched.daily_single_shift_workers)):.1f},{plot_bot:.1f}")

            out.append(f'<polygon points="{" ".join(poly_pts)}" fill="#bbf7d0" fill-opacity="0.55"/>')
            out.append(f'<polyline points="{" ".join(line_pts)}" fill="none" stroke="#15803d" stroke-width="2.2"/>')

            # Average dashed line
            avg_y = plot_bot - (sched.avg_single_shift_workers / max_w_val) * plot_h
            out.append(f'<line x1="{chart_x0:.1f}" y1="{avg_y:.1f}" x2="{x_at(horizon):.1f}" y2="{avg_y:.1f}" stroke="#0284c7" stroke-width="1.4" stroke-dasharray="6,4"/>')
            out.append(f'<text x="{x_at(horizon) + 6:.1f}" y="{avg_y + 4:.1f}" font-size="10" font-weight="700" fill="#0369a1">均值 {sched.avg_single_shift_workers:.1f}人</text>')

            # Peak callout dot
            pk_x = x_at(sched.peak_worker_day_offset + 0.5)
            pk_y = plot_bot - (sched.peak_single_shift_workers / max_w_val) * plot_h
            out.append(f'<circle cx="{pk_x:.1f}" cy="{pk_y:.1f}" r="4.5" fill="#dc2626"/>')
            out.append(
                f'<text x="{pk_x:.1f}" y="{max(y_labor + labor_header_h + 13, pk_y - 6):.1f}" text-anchor="middle" font-size="10.5" font-weight="800" fill="#b91c1c">'
                f'高峰 {sched.peak_single_shift_workers}人 ({sched.peak_worker_date[5:]})</text>'
            )

        out.append(f'<line x1="{pad_outer:.1f}" y1="{y_footer:.1f}" x2="{total_w - pad_outer:.1f}" y2="{y_footer:.1f}" stroke="#1e293b" stroke-width="1.4"/>')

    # =========================================================================
    # SECTION 4: NATIONAL-STANDARD CONSTRUCTION TITLE BLOCK (国标工程会签图签栏)
    # =========================================================================
    crit_chain_str = " → ".join(sched.critical_path_names[:8]) + (" …" if len(sched.critical_path_names) > 8 else "")
    out.extend([
        f'<rect x="{pad_outer:.1f}" y="{y_footer:.1f}" width="{inner_w:.1f}" height="{title_block_h:.1f}" fill="#f8fafc" stroke="#1e293b" stroke-width="1.1"/>',
        f'<text x="{pad_outer + 16:.1f}" y="{y_footer + 24:.1f}" font-size="11.5" font-weight="700" fill="#b42318">关键线路：{_esc(crit_chain_str)}</text>',
        f'<text x="{pad_outer + 16:.1f}" y="{y_footer + 46:.1f}" font-size="11" fill="#334155">'
        f'建设单位：{_esc(sched.meta.owner_unit or "—")}  ｜  监理单位：{_esc(sched.meta.supervision_unit or "—")}  ｜  施工单位：{_esc(sched.meta.builder_unit or "—")}</text>',
        f'<text x="{pad_outer + 16:.1f}" y="{y_footer + 64:.1f}" font-size="10.5" fill="#64748b">'
        f'编制说明：本进度计划采用确定性关键路径法（CPM）与 JGJ/T 121 网络计划规程自动核算闭合，工序工期与现场机械/劳动力资源严格匹配。</text>',
    ])

    # Right Stamp Grid Box
    stamp_w = 420.0
    sx0 = total_w - pad_outer - stamp_w
    out.extend([
        f'<rect x="{sx0:.1f}" y="{y_footer:.1f}" width="{stamp_w:.1f}" height="{title_block_h:.1f}" fill="#ffffff" stroke="#1e293b" stroke-width="1.1"/>',
        f'<line x1="{sx0:.1f}" y1="{y_footer + 37:.1f}" x2="{sx0 + stamp_w:.1f}" y2="{y_footer + 37:.1f}" stroke="#334155" stroke-width="0.9"/>',
        f'<line x1="{sx0 + 140:.1f}" y1="{y_footer:.1f}" x2="{sx0 + 140:.1f}" y2="{y_footer + title_block_h:.1f}" stroke="#334155" stroke-width="0.9"/>',
        f'<line x1="{sx0 + 280:.1f}" y1="{y_footer:.1f}" x2="{sx0 + 280:.1f}" y2="{y_footer + title_block_h:.1f}" stroke="#334155" stroke-width="0.9"/>',
        f'<text x="{sx0 + 10:.1f}" y="{y_footer + 23:.1f}" font-size="11" fill="#0f172a">编制：{_esc(sched.meta.author)}</text>',
        f'<text x="{sx0 + 150:.1f}" y="{y_footer + 23:.1f}" font-size="11" fill="#0f172a">审核：{_esc(sched.meta.reviewer)}</text>',
        f'<text x="{sx0 + 290:.1f}" y="{y_footer + 23:.1f}" font-size="11" fill="#0f172a">批准：{_esc(sched.meta.approver)}</text>',
        f'<text x="{sx0 + 10:.1f}" y="{y_footer + 59:.1f}" font-size="11" font-weight="700" fill="#0f172a">图号：{_esc(sched.meta.drawing_no)}</text>',
        f'<text x="{sx0 + 150:.1f}" y="{y_footer + 59:.1f}" font-size="11" fill="#0f172a">日期：{datetime.date.today().isoformat()}</text>',
        f'<text x="{sx0 + 290:.1f}" y="{y_footer + 59:.1f}" font-size="11" fill="#475467">OpenZebra 制图</text>',
    ])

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

    import re as _re
    m_w = _re.search(r'width="(\d+(?:\.\d+)?)"', svg_content)
    m_h = _re.search(r'height="(\d+(?:\.\d+)?)"', svg_content)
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
