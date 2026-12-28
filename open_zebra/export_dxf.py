"""Zero-Dependency Native AutoCAD DXF Vector Drawing Exporter (1:1 Field Blueprint Style).

Matches real Chinese construction Gantt (MS Project / Zebra 9-column + orthogonal arrows)
and JGJ/T 121 National-Standard Dual-Code Time-Scaled Network blueprints:
  - ACI 1 (Red): Critical Gantt bars, critical single-solid ADM arrows, critical event nodes & start baseline;
  - ACI 5 (Blue): Non-critical Gantt bars & Gantt dependency step-arrows;
  - ACI 7 (Black/White): Outer frame, 9-column grid table, summary brackets, normal ADM arrows,
    free-float wavy lines (`(FF)`), event nodes, and bottom Legend + `说明：(1)(2)(3)` box;
  - ACI 8 (Light Gray): Calendar gridlines & dashed dummy arrows.
"""

from __future__ import annotations

import datetime
import math
import pathlib

from .adm import build_adm_network
from .cpm import ComputedSchedule, EngineeringCalendar, parse_date
from .render_svg import _build_calendar_tiers, _fmt_pred_cell, _fmt_slash_date, _split_qty_unit


class DxfBuilder:
    """Standards-compliant AutoCAD ASCII DXF writer (AC1009 universal profile, UTF-8)."""

    def __init__(self) -> None:
        self.layers: list[tuple[str, int, str]] = [
            ("0", 7, "CONTINUOUS"),
            ("0_TITLE_BLOCK", 7, "CONTINUOUS"),
            ("1_TIME_AXIS", 8, "CONTINUOUS"),
            ("2_WBS_TABLE", 7, "CONTINUOUS"),
            ("3_CRITICAL_PATH", 1, "CONTINUOUS"),    # ACI 1 = Red
            ("4_GANTT_BLUE", 5, "CONTINUOUS"),       # ACI 5 = Royal Blue (Gantt non-critical)
            ("5_ADM_NORMAL_WORK", 7, "CONTINUOUS"),  # ACI 7 = Black/White (JGJ/T 121 normal work & FF wave)
            ("6_DUMMY_WORK", 7, "DASHED"),           # ACI 7 = Black Dashed dummy work
            ("7_EVENT_NODES", 7, "CONTINUOUS"),
            ("8_LABOR_CURVE", 7, "CONTINUOUS"),
            ("9_TEXT_NOTES", 7, "CONTINUOUS"),
        ]
        self.entities: list[str] = []

    @staticmethod
    def _clean(text: str) -> str:
        return str(text or "").replace("\r", " ").replace("\n", " ")

    def line(self, x1: float, y1: float, x2: float, y2: float, layer: str = "0", ltype: str = "") -> None:
        parts = ["0", "LINE", "8", layer]
        if ltype:
            parts.extend(["6", ltype])
        parts.extend([
            "10", f"{x1:.3f}", "20", f"{y1:.3f}", "30", "0.0",
            "11", f"{x2:.3f}", "21", f"{y2:.3f}", "31", "0.0",
        ])
        self.entities.append("\n".join(parts))

    def rect(self, x: float, y: float, w: float, h: float, layer: str = "0") -> None:
        self.polyline([(x, y), (x + w, y), (x + w, y + h), (x, y + h)], layer=layer, closed=True)

    def solid_box(self, x: float, y: float, w: float, h: float, layer: str = "0") -> None:
        """Filled 4-corner CAD SOLID entity (renders as solid red/blue/black bar in AutoCAD!)."""
        self.entities.append("\n".join([
            "0", "SOLID", "8", layer,
            "10", f"{x:.3f}", "20", f"{y:.3f}", "30", "0.0",
            "11", f"{x + w:.3f}", "21", f"{y:.3f}", "31", "0.0",
            "12", f"{x:.3f}", "22", f"{y + h:.3f}", "32", "0.0",
            "13", f"{x + w:.3f}", "23", f"{y + h:.3f}", "33", "0.0",
        ]))

    def polyline(self, pts: list[tuple[float, float]], layer: str = "0", closed: bool = False, ltype: str = "") -> None:
        if len(pts) < 2:
            return
        head = ["0", "POLYLINE", "8", layer]
        if ltype:
            head.extend(["6", ltype])
        head.extend(["66", "1", "10", "0.0", "20", "0.0", "30", "0.0", "70", "1" if closed else "0"])
        chunks = ["\n".join(head)]
        for px, py in pts:
            chunks.append("\n".join([
                "0", "VERTEX", "8", layer,
                "10", f"{px:.3f}", "20", f"{py:.3f}", "30", "0.0",
            ]))
        chunks.append("\n".join(["0", "SEQEND", "8", layer]))
        self.entities.append("\n".join(chunks))

    def circle(self, cx: float, cy: float, r: float, layer: str = "7_EVENT_NODES") -> None:
        self.entities.append("\n".join([
            "0", "CIRCLE", "8", layer,
            "10", f"{cx:.3f}", "20", f"{cy:.3f}", "30", "0.0",
            "40", f"{r:.3f}",
        ]))

    def arrow_head(self, tip_x: float, tip_y: float, angle_rad: float, size: float = 2.6, layer: str = "3_CRITICAL_PATH") -> None:
        a1 = angle_rad + math.pi - 0.36
        a2 = angle_rad + math.pi + 0.36
        p1 = (tip_x + size * math.cos(a1), tip_y + size * math.sin(a1))
        p2 = (tip_x + size * math.cos(a2), tip_y + size * math.sin(a2))
        self.entities.append("\n".join([
            "0", "SOLID", "8", layer,
            "10", f"{tip_x:.3f}", "20", f"{tip_y:.3f}", "30", "0.0",
            "11", f"{p1[0]:.3f}", "21", f"{p1[1]:.3f}", "31", "0.0",
            "12", f"{p2[0]:.3f}", "22", f"{p2[1]:.3f}", "32", "0.0",
            "13", f"{p2[0]:.3f}", "23", f"{p2[1]:.3f}", "33", "0.0",
        ]))

    def text(self, x: float, y: float, content: str, height: float = 2.8, layer: str = "9_TEXT_NOTES", align_center: bool = False) -> None:
        s = self._clean(content)
        if not s:
            return
        parts = [
            "0", "TEXT", "8", layer, "7", "STANDARD",
            "10", f"{x:.3f}", "20", f"{y:.3f}", "30", "0.0",
            "40", f"{height:.3f}",
            "1", s,
        ]
        if align_center:
            parts.extend(["72", "1", "11", f"{x:.3f}", "21", f"{y:.3f}", "31", "0.0"])
        self.entities.append("\n".join(parts))

    def wave_line(self, x1: float, x2: float, y: float, amp: float = 1.1, pitch: float = 3.8, layer: str = "5_ADM_NORMAL_WORK") -> None:
        span = x2 - x1
        if span <= 1.0:
            self.line(x1, y, x2, y, layer=layer)
            return
        steps = max(4, int(round(span / (pitch * 0.25))))
        pts: list[tuple[float, float]] = []
        for i in range(steps + 1):
            t = i / steps
            px = x1 + span * t
            py = y + amp * math.sin(2.0 * math.pi * (span * t) / pitch)
            pts.append((px, py))
        self.polyline(pts, layer=layer)

    def dumps(self) -> str:
        out = [
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$DWGCODEPAGE\n3\nUTF-8\n0\nENDSEC",
            "0\nSECTION\n2\nTABLES",
            "0\nTABLE\n2\nLTYPE\n70\n2",
            "0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0",
            "0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed __ __ __\n72\n65\n73\n2\n40\n5.0\n49\n3.2\n49\n-1.8",
            "0\nENDTAB",
            f"0\nTABLE\n2\nLAYER\n70\n{len(self.layers)}",
        ]
        for lname, color, lt in self.layers:
            out.append(f"0\nLAYER\n2\n{lname}\n70\n0\n62\n{color}\n6\n{lt}")
        out.extend([
            "0\nENDTAB",
            "0\nTABLE\n2\nSTYLE\n70\n1",
            "0\nSTYLE\n2\nSTANDARD\n70\n0\n40\n0.0\n41\n0.85\n50\n0.0\n71\n0\n42\n3.0\n3\ntxt\n4\n",
            "0\nENDTAB",
            "0\nENDSEC",
            "0\nSECTION\n2\nENTITIES",
        ])
        out.extend(self.entities)
        out.append("0\nENDSEC\n0\nEOF\n")
        return "\n".join(out)


def export_schedule_dxf(
    sched: ComputedSchedule,
    out_path: pathlib.Path | str,
    view: str = "combo",
) -> pathlib.Path:
    """Export 1:1 field-authentic AutoCAD .dxf drawing (Y-axis upwards in mm CAD coordinates)."""
    out = pathlib.Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    adm = build_adm_network(sched)
    horizon = max(1, sched.total_work_days)
    pad_days = max(3, int(math.ceil(horizon * 0.10)))
    disp_horizon = horizon + pad_days
    base_dt = parse_date(sched.meta.start_date)
    cal = EngineeringCalendar(base_dt, sched.meta.workweek_days, sched.meta.holidays)

    include_gantt = view in ("combo", "gantt")
    include_network = view in ("combo", "network")
    include_labor = (view == "labor") or (view == "combo" and sched.peak_single_shift_workers > 0)

    day_u = 11.0 if horizon <= 45 else (6.5 if horizon <= 150 else max(0.85, 520.0 / disp_horizon))
    top_spans, bot_cells, _, _ = _build_calendar_tiers(cal, disp_horizon)

    # 9-column CAD table widths (total = 320mm)
    cols_mm = [
        ("标识号", 18.0),
        ("大纲数字", 26.0),
        ("任务名称", 104.0),
        ("单位", 18.0),
        ("工程量", 26.0),
        ("工期", 24.0),
        ("开始时间", 38.0),
        ("完成时间", 38.0),
        ("前置任务", 28.0),
    ]
    table_w = sum(c[1] for c in cols_mm) if include_gantt else 16.0
    chart_w = max(280.0, disp_horizon * day_u)
    margin = 12.0
    inner_w = table_w + chart_w

    header_h = 18.0
    axis_h = 16.0 if include_gantt else 0.0
    gantt_row_h = 11.5
    gantt_h = (len(sched.tasks) * gantt_row_h) if include_gantt else 0.0
    net_lane_h = 26.0
    net_h = (12.0 + max(2, adm.lane_count) * net_lane_h + 16.0 + 16.0) if include_network else 0.0
    labor_h = 56.0 if include_labor else 0.0
    footer_h = 28.0

    inner_h = header_h + axis_h + gantt_h + net_h + labor_h + footer_h
    dxf = DxfBuilder()
    dxf.rect(margin, margin, inner_w, inner_h, layer="0_TITLE_BLOCK")

    x0 = margin
    chart_x0 = x0 + table_w
    top_y = margin + inner_h

    def x_at(d: float) -> float:
        return chart_x0 + d * day_u

    # Centered Top Engineering Title Row
    y_hdr_bot = top_y - header_h
    dxf.line(x0, y_hdr_bot, x0 + inner_w, y_hdr_bot, layer="0_TITLE_BLOCK")
    dxf.text(x0 + inner_w * 0.5, top_y - 11.8, sched.meta.project_name, height=6.2, layer="0_TITLE_BLOCK", align_center=True)

    cur_top = y_hdr_bot

    # 1. 9-Column MS Project / Zebra Gantt Section
    if include_gantt:
        y_axis_mid = cur_top - axis_h * 0.5
        y_axis_bot = cur_top - axis_h
        y_gantt_bot = y_axis_bot - gantt_h
        dxf.line(x0, y_axis_bot, x0 + inner_w, y_axis_bot, layer="0_TITLE_BLOCK")
        dxf.line(chart_x0, cur_top, chart_x0, y_gantt_bot, layer="0_TITLE_BLOCK")
        dxf.line(chart_x0, y_axis_mid, x0 + inner_w, y_axis_mid, layer="0_TITLE_BLOCK")

        cx_cur = x0
        col_xs: list[float] = []
        for c_name, c_w in cols_mm:
            col_xs.append(cx_cur)
            if cx_cur > x0:
                dxf.line(cx_cur, cur_top, cx_cur, y_gantt_bot, layer="1_TIME_AXIS")
            dxf.text(cx_cur + c_w * 0.5, y_axis_bot + 6.2, c_name, height=3.0, layer="2_WBS_TABLE", align_center=True)
            cx_cur += c_w

        for d1, d2, lbl in top_spans:
            sx1, sx2 = x_at(d1), x_at(d2)
            dxf.line(sx1, cur_top, sx1, y_gantt_bot, layer="1_TIME_AXIS")
            if sx2 - sx1 >= 8.0:
                dxf.text((sx1 + sx2) * 0.5, y_axis_mid + 2.5, lbl, height=2.7, layer="2_WBS_TABLE", align_center=True)

        for d1, d2, lbl in bot_cells:
            sx1, sx2 = x_at(d1), x_at(d2)
            dxf.line(sx1, y_axis_mid, sx1, y_gantt_bot, layer="1_TIME_AXIS")
            if sx2 - sx1 >= 5.0:
                dxf.text((sx1 + sx2) * 0.5, y_axis_bot + 2.5, lbl, height=2.5, layer="2_WBS_TABLE", align_center=True)

        bar_xy: dict[int, tuple[float, float, float]] = {}
        by_seq_map = {t.seq: t for t in sched.tasks}

        for idx, t in enumerate(sched.tasks):
            ry_top = y_axis_bot - idx * gantt_row_h
            ry_bot = ry_top - gantt_row_h
            cy = (ry_top + ry_bot) * 0.5
            dxf.line(x0, ry_bot, x0 + inner_w, ry_bot, layer="1_TIME_AXIS")

            unit_s, qty_s = _split_qty_unit(t)
            pred_s = _fmt_pred_cell(t)
            indent = (t.level - 1) * 3.0
            dxf.text(col_xs[0] + cols_mm[0][1] * 0.5, cy - 1.3, str(t.seq), height=2.6, layer="2_WBS_TABLE", align_center=True)
            dxf.text(col_xs[1] + 2.0, cy - 1.3, t.wbs, height=2.6, layer="2_WBS_TABLE")
            dxf.text(col_xs[2] + 2.0 + indent, cy - 1.3, t.name[:20], height=2.7, layer="2_WBS_TABLE")
            if unit_s:
                dxf.text(col_xs[3] + cols_mm[3][1] * 0.5, cy - 1.3, unit_s, height=2.5, layer="2_WBS_TABLE", align_center=True)
            if qty_s:
                dxf.text(col_xs[4] + cols_mm[4][1] * 0.5, cy - 1.3, qty_s, height=2.5, layer="2_WBS_TABLE", align_center=True)
            dxf.text(col_xs[5] + cols_mm[5][1] * 0.5, cy - 1.3, f"{t.duration} d", height=2.6, layer="2_WBS_TABLE", align_center=True)
            dxf.text(col_xs[6] + cols_mm[6][1] * 0.5, cy - 1.3, _fmt_slash_date(t.start_date), height=2.5, layer="2_WBS_TABLE", align_center=True)
            dxf.text(col_xs[7] + cols_mm[7][1] * 0.5, cy - 1.3, _fmt_slash_date(t.end_date), height=2.5, layer="2_WBS_TABLE", align_center=True)
            if pred_s:
                dxf.text(col_xs[8] + cols_mm[8][1] * 0.5, cy - 1.3, pred_s[:10], height=2.4, layer="2_WBS_TABLE", align_center=True)

            bx1, bx2 = x_at(t.es), x_at(t.ef)
            if t.is_summary:
                bw = max(2.0, bx2 - bx1)
                dxf.solid_box(bx1, cy + 1.0, bw, 1.4, layer="2_WBS_TABLE")
                dxf.arrow_head(bx1, cy - 1.6, -math.pi / 2, size=2.2, layer="2_WBS_TABLE")
                dxf.arrow_head(bx1 + bw, cy - 1.6, -math.pi / 2, size=2.2, layer="2_WBS_TABLE")
                bar_xy[t.seq] = (bx1, bx1 + bw, cy + 1.5)
            elif t.milestone:
                r = 2.2
                dxf.polyline([(bx1, cy + r), (bx1 + r, cy), (bx1, cy - r), (bx1 - r, cy)], layer="3_CRITICAL_PATH", closed=True)
                bar_xy[t.seq] = (bx1, bx1, cy)
            else:
                bw = max(1.5, bx2 - bx1)
                lay = "3_CRITICAL_PATH" if t.is_critical else "4_GANTT_BLUE"
                dxf.solid_box(bx1, cy - 2.2, bw, 4.4, layer=lay)
                bar_xy[t.seq] = (bx1, bx1 + bw, cy)

        # Orthogonal dependency connector lines between Gantt bars
        for t in sched.tasks:
            if t.is_summary or t.seq not in bar_xy:
                continue
            sx1, sx2, scy = bar_xy[t.seq]
            for lk in t.links:
                pt = by_seq_map.get(lk.target_seq)
                if not pt or lk.target_seq not in bar_xy:
                    continue
                px1, px2, pcy = bar_xy[lk.target_seq]
                lay = "3_CRITICAL_PATH" if (pt.is_critical and t.is_critical and not pt.is_summary) else "4_GANTT_BLUE"
                if lk.rel == "SS":
                    tx = min(px1, sx1) - 2.5
                    dxf.polyline([(px1, pcy), (tx, pcy), (tx, scy), (sx1, scy)], layer=lay)
                    dxf.arrow_head(sx1, scy, 0.0, size=1.8, layer=lay)
                else:
                    tx = max(px2 + 1.8, sx1 + 1.5)
                    ey = scy + 2.3 if scy < pcy else scy - 2.3
                    dxf.polyline([(px2, pcy), (tx, pcy), (tx, ey)], layer=lay)
                    dxf.arrow_head(tx, ey, -math.pi / 2 if scy < pcy else math.pi / 2, size=1.8, layer=lay)

        dxf.line(x0, y_gantt_bot, x0 + inner_w, y_gantt_bot, layer="0_TITLE_BLOCK")
        cur_top = y_gantt_bot

    # 2. National-Standard Red/Black Dual-Code Time-Scaled Network Section
    if include_network:
        dxf.line(x0, cur_top - 12.0, x0 + inner_w, cur_top - 12.0, layer="0_TITLE_BLOCK")
        dxf.text(x0 + 5.0, cur_top - 8.2, "双代号时标网络图（JGJ/T 121 国标规程）", height=3.4, layer="0_TITLE_BLOCK")
        y_net_top = cur_top - 12.0
        y_net_bot = cur_top - net_h + 16.0
        y_bot_ruler = cur_top - net_h

        # Red project start baseline
        dxf.line(chart_x0, y_net_top, chart_x0, y_net_bot, layer="3_CRITICAL_PATH")
        for d1, _d2, _lbl in bot_cells:
            dxf.line(x_at(d1), y_net_top, x_at(d1), y_net_bot, layer="1_TIME_AXIS", ltype="DASHED")

        def net_lane_y(ln: int) -> float:
            return y_net_top - 14.0 - ln * net_lane_h

        node_r = 4.0
        npos: dict[int, tuple[float, float]] = {
            nd.num: (x_at(nd.time), net_lane_y(nd.lane)) for nd in adm.nodes
        }

        for dm in adm.dummies:
            x1, y1 = npos[dm.i]
            x2, y2 = npos[dm.j]
            lay = "3_CRITICAL_PATH" if dm.is_critical else "6_DUMMY_WORK"
            if abs(x2 - x1) < 0.8:
                sy1 = y1 - node_r if y2 < y1 else y1 + node_r
                sy2 = y2 + node_r if y2 < y1 else y2 - node_r
                dxf.line(x1, sy1, x2, sy2, layer=lay, ltype="DASHED")
                dxf.arrow_head(x2, sy2, -math.pi / 2 if y2 < y1 else math.pi / 2, size=2.2, layer=lay)
            elif abs(y2 - y1) < 0.8:
                dxf.line(x1 + node_r, y1, x2 - node_r, y2, layer=lay, ltype="DASHED")
                dxf.arrow_head(x2 - node_r, y2, 0.0, size=2.2, layer=lay)
            else:
                sy2 = y2 + node_r if y2 < y1 else y2 - node_r
                dxf.polyline([(x1 + node_r, y1), (x2, y1), (x2, sy2)], layer=lay, ltype="DASHED")
                dxf.arrow_head(x2, sy2, -math.pi / 2 if y2 < y1 else math.pi / 2, size=2.2, layer=lay)

        for act in adm.activities:
            y_ln = net_lane_y(act.lane)
            xs, xef = x_at(act.es), x_at(act.ef)
            xt, yt = npos[act.j]
            xsn, ysn = npos[act.i]
            lay = "3_CRITICAL_PATH" if act.is_critical else "5_ADM_NORMAL_WORK"

            if abs(ysn - y_ln) > 1.0:
                dxf.line(xsn, ysn - node_r if y_ln < ysn else ysn + node_r, xs, y_ln, layer=lay)
                ax1 = xs
            else:
                ax1 = xs + node_r

            has_wave = act.wave_ff > 0 and (xt - xef) > 1.5
            same_lane = abs(yt - y_ln) <= 1.0
            ax2 = max(ax1 + 1.5, (xef - node_r) if (not has_wave and same_lane) else xef)
            dxf.line(ax1, y_ln, ax2, y_ln, layer=lay)
            if not has_wave and same_lane:
                dxf.arrow_head(ax2, y_ln, 0.0, size=2.5, layer=lay)

            if has_wave:
                wx2 = (xt - node_r) if same_lane else xt
                dxf.wave_line(xef, max(xef + 1.2, wx2), y_ln, amp=1.1, pitch=3.6, layer="5_ADM_NORMAL_WORK")
                if same_lane:
                    dxf.arrow_head(wx2, y_ln, 0.0, size=2.3, layer="5_ADM_NORMAL_WORK")
                if wx2 - xef >= 12.0:
                    dxf.text((xef + wx2) * 0.5, y_ln + 2.0, f"({act.wave_ff})", height=2.2, layer="9_TEXT_NOTES", align_center=True)

            if not same_lane:
                vx = xt if has_wave else xef
                v_lay = "5_ADM_NORMAL_WORK" if has_wave else lay
                ey = yt + node_r if yt < y_ln else yt - node_r
                dxf.polyline([(vx, y_ln), (xt, y_ln), (xt, ey)], layer=v_lay)
                dxf.arrow_head(xt, ey, -math.pi / 2 if yt < y_ln else math.pi / 2, size=2.3, layer=v_lay)

            mid_x = (ax1 + max(ax1 + 4.0, xef)) * 0.5
            dxf.text(mid_x, y_ln + 2.2, act.name[:16], height=2.5, layer="9_TEXT_NOTES", align_center=True)
            dxf.text(mid_x, y_ln - 4.4, str(act.duration), height=2.3, layer="9_TEXT_NOTES", align_center=True)

        for nd in adm.nodes:
            nx, ny = npos[nd.num]
            n_lay = "3_CRITICAL_PATH" if nd.is_critical else "7_EVENT_NODES"
            dxf.circle(nx, ny, node_r, layer=n_lay)
            dxf.text(nx, ny - 1.2, str(nd.num), height=2.6, layer=n_lay, align_center=True)

        # Bottom Mirrored Calendar Ruler
        dxf.line(x0, y_net_bot, x0 + inner_w, y_net_bot, layer="0_TITLE_BLOCK")
        dxf.line(chart_x0, y_net_bot - 8.0, x0 + inner_w, y_net_bot - 8.0, layer="0_TITLE_BLOCK")
        dxf.line(x0, y_bot_ruler, x0 + inner_w, y_bot_ruler, layer="0_TITLE_BLOCK")
        for d1, d2, lbl in bot_cells:
            sx1, sx2 = x_at(d1), x_at(d2)
            dxf.line(sx1, y_net_bot, sx1, y_net_bot - 8.0, layer="0_TITLE_BLOCK")
            if sx2 - sx1 >= 5.0:
                dxf.text((sx1 + sx2) * 0.5, y_net_bot - 5.6, lbl, height=2.4, layer="2_WBS_TABLE", align_center=True)
        for d1, d2, lbl in top_spans:
            sx1, sx2 = x_at(d1), x_at(d2)
            dxf.line(sx1, y_net_bot - 8.0, sx1, y_bot_ruler, layer="0_TITLE_BLOCK")
            if sx2 - sx1 >= 8.0:
                dxf.text((sx1 + sx2) * 0.5, y_bot_ruler + 2.4, lbl, height=2.6, layer="2_WBS_TABLE", align_center=True)

        cur_top = y_bot_ruler

    # 3. Co-axial Labor Histogram (when workers > 0)
    if include_labor:
        y_lab_bot = margin + footer_h
        dxf.text(x0 + 5.0, cur_top - 7.5, f"劳动力动态分布图 (高峰:{sched.peak_single_shift_workers}人)", height=3.0, layer="8_LABOR_CURVE")
        p_bot = y_lab_bot + 6.0
        p_h = max(18.0, cur_top - 10.0 - p_bot)
        max_w = max(10, sched.peak_single_shift_workers)
        dxf.line(chart_x0, p_bot, x_at(horizon), p_bot, layer="1_TIME_AXIS")
        if sched.daily_single_shift_workers and sched.peak_single_shift_workers > 0:
            pts: list[tuple[float, float]] = [(chart_x0, p_bot)]
            for d_i, w_cnt in enumerate(sched.daily_single_shift_workers):
                yy = p_bot + (w_cnt / max_w) * p_h
                pts.append((x_at(d_i), yy))
                pts.append((x_at(d_i + 1), yy))
            pts.append((x_at(len(sched.daily_single_shift_workers)), p_bot))
            dxf.polyline(pts, layer="8_LABOR_CURVE")
        dxf.line(x0, y_lab_bot, x0 + inner_w, y_lab_bot, layer="0_TITLE_BLOCK")

    # 4. Standard Bottom Legend + `说明：(1)(2)(3)` Box
    leg_w = 72.0
    dxf.line(x0 + leg_w, margin, x0 + leg_w, margin + footer_h, layer="0_TITLE_BLOCK")
    dxf.text(x0 + 4.0, margin + 21.0, "关键工作", height=2.6, layer="9_TEXT_NOTES")
    dxf.line(x0 + 26.0, margin + 22.0, x0 + 64.0, margin + 22.0, layer="3_CRITICAL_PATH")
    dxf.arrow_head(x0 + 64.0, margin + 22.0, 0.0, size=2.2, layer="3_CRITICAL_PATH")
    dxf.text(x0 + 4.0, margin + 13.0, "一般工作", height=2.6, layer="9_TEXT_NOTES")
    dxf.line(x0 + 26.0, margin + 14.0, x0 + 64.0, margin + 14.0, layer="5_ADM_NORMAL_WORK")
    dxf.arrow_head(x0 + 64.0, margin + 14.0, 0.0, size=2.2, layer="5_ADM_NORMAL_WORK")
    dxf.text(x0 + 4.0, margin + 5.0, "时差", height=2.6, layer="9_TEXT_NOTES")
    dxf.wave_line(x0 + 26.0, x0 + 64.0, margin + 6.0, amp=0.9, pitch=3.5, layer="5_ADM_NORMAL_WORK")

    nx = x0 + leg_w + 6.0
    dxf.text(nx, margin + 20.0, f"说明: (1) 计划开工: {sched.start_date}, 计划完工: {sched.end_date}, 总工期 {sched.total_calendar_days} 日历天。", height=2.8, layer="9_TEXT_NOTES")
    dxf.text(nx, margin + 11.5, f"      (2) 关键线路: {' -> '.join(sched.critical_path_names[:8])}", height=2.8, layer="3_CRITICAL_PATH")
    dxf.text(nx, margin + 3.5, f"      (3) 依据 JGJ/T 121 规程编制   图号: {sched.meta.drawing_no}   日期: {datetime.date.today().isoformat()}", height=2.7, layer="9_TEXT_NOTES")

    out.write_text(dxf.dumps(), encoding="utf-8")
    return out
