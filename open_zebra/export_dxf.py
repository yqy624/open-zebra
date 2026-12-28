"""Zero-Dependency Native AutoCAD DXF Vector Drawing Exporter.

Generates standards-compliant ASCII DXF (AutoCAD R12/R2000 universal profile) with clean
engineering layers so Chief Engineers can open the Gantt + Dual-Code Time-Scaled Network +
Labor Curve directly in AutoCAD, ZWCAD (中望), GstarCAD (浩辰), LibreCAD, or Maiyulao CAD!
"""

from __future__ import annotations

import datetime
import math
import pathlib

from .adm import build_adm_network
from .cpm import ComputedSchedule, EngineeringCalendar, parse_date


class DxfBuilder:
    """Minimal, 100% standards-compliant AutoCAD ASCII DXF writer (AC1009 universal entity set, UTF-8)."""

    def __init__(self) -> None:
        self.layers: list[tuple[str, int, str]] = [
            ("0", 7, "CONTINUOUS"),
            ("0_TITLE_BLOCK", 7, "CONTINUOUS"),
            ("1_TIME_AXIS", 8, "CONTINUOUS"),
            ("2_WBS_TABLE", 7, "CONTINUOUS"),
            ("3_CRITICAL_PATH", 1, "CONTINUOUS"),   # ACI 1 = Red
            ("4_NORMAL_WORK", 5, "CONTINUOUS"),     # ACI 5 = Blue
            ("5_WAVE_FF", 4, "CONTINUOUS"),         # ACI 4 = Cyan
            ("6_DUMMY_WORK", 8, "DASHED"),          # ACI 8 = Gray Dashed
            ("7_EVENT_NODES", 1, "CONTINUOUS"),
            ("8_LABOR_CURVE", 3, "CONTINUOUS"),     # ACI 3 = Green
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
        # (x, y) is bottom-left in CAD coordinates (Y points UP!)
        self.polyline([(x, y), (x + w, y), (x + w, y + h), (x, y + h)], layer=layer, closed=True)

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

    def arrow_head(self, tip_x: float, tip_y: float, angle_rad: float, size: float = 3.0, layer: str = "3_CRITICAL_PATH") -> None:
        a1 = angle_rad + math.pi - 0.38
        a2 = angle_rad + math.pi + 0.38
        p1 = (tip_x + size * math.cos(a1), tip_y + size * math.sin(a1))
        p2 = (tip_x + size * math.cos(a2), tip_y + size * math.sin(a2))
        self.entities.append("\n".join([
            "0", "SOLID", "8", layer,
            "10", f"{tip_x:.3f}", "20", f"{tip_y:.3f}", "30", "0.0",
            "11", f"{p1[0]:.3f}", "21", f"{p1[1]:.3f}", "31", "0.0",
            "12", f"{p2[0]:.3f}", "22", f"{p2[1]:.3f}", "32", "0.0",
            "13", f"{p2[0]:.3f}", "23", f"{p2[1]:.3f}", "33", "0.0",
        ]))

    def text(self, x: float, y: float, content: str, height: float = 3.0, layer: str = "9_TEXT_NOTES", align_center: bool = False) -> None:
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
            parts.extend([
                "72", "1",
                "11", f"{x:.3f}", "21", f"{y:.3f}", "31", "0.0",
            ])
        self.entities.append("\n".join(parts))

    def wave_line(self, x1: float, x2: float, y: float, amp: float = 1.6, pitch: float = 5.0, layer: str = "5_WAVE_FF") -> None:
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
            # LTYPE table
            "0\nTABLE\n2\nLTYPE\n70\n2",
            "0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0",
            "0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed __ __ __\n72\n65\n73\n2\n40\n6.0\n49\n3.8\n49\n-2.2",
            "0\nENDTAB",
            # LAYER table
            f"0\nTABLE\n2\nLAYER\n70\n{len(self.layers)}",
        ]
        for lname, color, lt in self.layers:
            out.append(f"0\nLAYER\n2\n{lname}\n70\n0\n62\n{color}\n6\n{lt}")
        out.extend([
            "0\nENDTAB",
            # STYLE table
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
    """Export multi-layer AutoCAD .dxf drawing (Y-axis upwards in standard mm CAD coordinates)."""
    out = pathlib.Path(out_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    adm = build_adm_network(sched)
    horizon = max(1, sched.total_work_days)
    base_dt = parse_date(sched.meta.start_date)
    cal = EngineeringCalendar(base_dt, sched.meta.workweek_days, sched.meta.holidays)

    include_gantt = view in ("combo", "gantt")
    include_network = view in ("combo", "network")
    include_labor = True

    day_u = 12.0 if horizon <= 60 else (7.5 if horizon <= 150 else max(3.5, 900.0 / horizon))
    tick_step = 1 if horizon <= 45 else (5 if horizon <= 120 else 10)

    table_w = 220.0 if include_gantt else 70.0
    chart_w = max(320.0, horizon * day_u + 20.0)
    margin = 15.0
    inner_w = table_w + chart_w + 15.0

    header_h = 28.0
    axis_h = 20.0
    gantt_row_h = 13.0
    gantt_h = (len(sched.tasks) * gantt_row_h + 6.0) if include_gantt else 0.0
    net_lane_h = 26.0
    net_h = (max(2, adm.lane_count) * net_lane_h + 24.0) if include_network else 0.0
    labor_h = 65.0 if include_labor else 0.0
    footer_h = 34.0

    inner_h = header_h + axis_h + gantt_h + net_h + labor_h + footer_h
    total_w = inner_w + 2 * margin
    total_h = inner_h + 2 * margin

    dxf = DxfBuilder()
    # Outer & inner GB frame
    dxf.rect(5.0, 5.0, total_w - 10.0, total_h - 10.0, layer="0_TITLE_BLOCK")
    dxf.rect(margin, margin, inner_w, inner_h, layer="0_TITLE_BLOCK")

    x0 = margin
    chart_x0 = x0 + table_w
    top_y = margin + inner_h

    def x_at(d: float) -> float:
        return chart_x0 + d * day_u

    # Top Title Banner
    y_hdr_bot = top_y - header_h
    dxf.line(x0, y_hdr_bot, x0 + inner_w, y_hdr_bot, layer="0_TITLE_BLOCK")
    dxf.text(x0 + 8.0, top_y - 12.0, sched.meta.project_name, height=7.5, layer="0_TITLE_BLOCK")
    dxf.text(
        x0 + 8.0,
        top_y - 22.5,
        f"计划开工: {sched.start_date}  计划竣工: {sched.end_date}  总工期: {sched.total_calendar_days}日历天({sched.total_work_days}作业天)  高峰劳动力: {sched.peak_single_shift_workers}人",
        height=3.6,
        layer="9_TEXT_NOTES",
    )

    # Time Axis Band
    y_axis_bot = y_hdr_bot - axis_h
    y_footer_top = margin + footer_h
    dxf.line(x0, y_axis_bot, x0 + inner_w, y_axis_bot, layer="1_TIME_AXIS")
    dxf.line(chart_x0, y_hdr_bot, chart_x0, y_footer_top, layer="0_TITLE_BLOCK")

    for d_idx in range(0, horizon + 1, tick_step):
        tx = x_at(d_idx)
        dt = cal.work_offset_to_date(d_idx)
        dxf.line(tx, y_hdr_bot - 9.0, tx, y_footer_top, layer="1_TIME_AXIS")
        dxf.text(tx + 0.8, y_axis_bot + 3.0, f"{dt.month}/{dt.day}", height=2.6, layer="1_TIME_AXIS")

    cur_top = y_axis_bot

    # 1. WBS Gantt Section
    if include_gantt:
        dxf.text(x0 + 6.0, y_axis_bot + 6.0, "序号 / WBS 分部分项工序名称", height=3.4, layer="2_WBS_TABLE")
        dxf.text(x0 + 160.0, y_axis_bot + 6.0, "工期 / 前置", height=3.4, layer="2_WBS_TABLE")
        for idx, t in enumerate(sched.tasks):
            ry_top = cur_top - idx * gantt_row_h
            ry_bot = ry_top - gantt_row_h
            cy = (ry_top + ry_bot) * 0.5
            dxf.line(x0, ry_bot, x0 + inner_w, ry_bot, layer="1_TIME_AXIS")
            indent = (t.level - 1) * 4.0
            dxf.text(x0 + 4.0 + indent, cy - 1.5, f"{t.seq}. {t.name[:22]}", height=3.0, layer="2_WBS_TABLE")
            pred_s = ",".join(l.format_code() for l in t.links)[:10]
            dxf.text(x0 + 160.0, cy - 1.5, f"{t.duration}d {pred_s}", height=2.7, layer="2_WBS_TABLE")

            bx1, bx2 = x_at(t.es), x_at(t.ef)
            lay = "3_CRITICAL_PATH" if t.is_critical else "4_NORMAL_WORK"
            if t.milestone:
                r = 2.6
                dxf.polyline([(bx1, cy + r), (bx1 + r, cy), (bx1, cy - r), (bx1 - r, cy)], layer="3_CRITICAL_PATH", closed=True)
            else:
                bw = max(2.0, bx2 - bx1)
                bh = 3.2 if t.is_summary else 5.0
                dxf.rect(bx1, cy - bh * 0.5, bw, bh, layer="2_WBS_TABLE" if t.is_summary else lay)
                if not t.is_summary and t.ff > 0:
                    dxf.wave_line(bx2, x_at(t.ef + t.ff), cy, amp=1.3, pitch=4.5, layer="5_WAVE_FF")

        cur_top -= gantt_h
        dxf.line(x0, cur_top, x0 + inner_w, cur_top, layer="0_TITLE_BLOCK")

    # 2. Dual-Code Time-Scaled Network Section (双代号时标网络图)
    if include_network:
        dxf.text(x0 + 5.0, cur_top - 8.0, "双代号时标网络图", height=3.6, layer="0_TITLE_BLOCK")

        def net_lane_y(ln: int) -> float:
            return cur_top - 16.0 - ln * net_lane_h

        node_r = 4.2
        npos: dict[int, tuple[float, float]] = {
            nd.num: (x_at(nd.time), net_lane_y(nd.lane)) for nd in adm.nodes
        }

        for ln in range(adm.lane_count):
            ly = net_lane_y(ln)
            dxf.text(x0 + 5.0, ly - 1.5, "关键主线" if ln == 0 else f"流水线 {ln}", height=2.8, layer="9_TEXT_NOTES")

        # Dummy arrows (dashed)
        for dm in adm.dummies:
            x1, y1 = npos[dm.i]
            x2, y2 = npos[dm.j]
            lay = "3_CRITICAL_PATH" if dm.is_critical else "6_DUMMY_WORK"
            lt = "DASHED"
            if abs(x2 - x1) < 0.8:
                sy1 = y1 - node_r if y2 < y1 else y1 + node_r
                sy2 = y2 + node_r if y2 < y1 else y2 - node_r
                dxf.line(x1, sy1, x2, sy2, layer=lay, ltype=lt)
                dxf.arrow_head(x2, sy2, -math.pi / 2 if y2 < y1 else math.pi / 2, size=2.4, layer=lay)
            else:
                sy2 = y2 + node_r if y2 < y1 else (y2 - node_r if y2 > y1 else y2)
                if abs(y2 - y1) < 0.8:
                    dxf.line(x1 + node_r, y1, x2 - node_r, y2, layer=lay, ltype=lt)
                    dxf.arrow_head(x2 - node_r, y2, 0.0, size=2.4, layer=lay)
                else:
                    dxf.polyline([(x1 + node_r, y1), (x2, y1), (x2, sy2)], layer=lay, ltype=lt)
                    dxf.arrow_head(x2, sy2, -math.pi / 2 if y2 < y1 else math.pi / 2, size=2.4, layer=lay)

        # Real activity arrows + wave free float
        for act in adm.activities:
            y_ln = net_lane_y(act.lane)
            xs = x_at(act.es)
            xef = x_at(act.ef)
            xt, yt = npos[act.j]
            xsn, ysn = npos[act.i]
            lay = "3_CRITICAL_PATH" if act.is_critical else "4_NORMAL_WORK"

            if abs(ysn - y_ln) > 1.0:
                dxf.line(xsn, ysn - node_r if y_ln < ysn else ysn + node_r, xs, y_ln, layer="6_DUMMY_WORK", ltype="DASHED")
                ax1 = xs
            else:
                ax1 = xs + node_r

            has_wave = act.wave_ff > 0 and (xt - xef) > 1.5
            same_lane = abs(yt - y_ln) <= 1.0
            ax2 = (xef - node_r) if (not has_wave and same_lane) else xef
            ax2 = max(ax1 + 1.5, ax2)

            if act.is_critical:
                # Double-red parallel lines in CAD!
                dxf.line(ax1, y_ln + 0.65, ax2, y_ln + 0.65, layer="3_CRITICAL_PATH")
                dxf.line(ax1, y_ln - 0.65, ax2, y_ln - 0.65, layer="3_CRITICAL_PATH")
            else:
                dxf.line(ax1, y_ln, ax2, y_ln, layer="4_NORMAL_WORK")

            if not has_wave and same_lane:
                dxf.arrow_head(ax2, y_ln, 0.0, size=2.8, layer=lay)

            if has_wave:
                wx2 = (xt - node_r) if same_lane else xt
                dxf.wave_line(xef, max(xef + 1.2, wx2), y_ln, amp=1.4, pitch=4.2, layer="5_WAVE_FF")
                if same_lane:
                    dxf.arrow_head(wx2, y_ln, 0.0, size=2.6, layer="5_WAVE_FF")

            if not same_lane:
                vx = xt if has_wave else xef
                ey = yt + node_r if yt < y_ln else yt - node_r
                dxf.polyline([(vx, y_ln), (xt, y_ln), (xt, ey)], layer=lay)
                dxf.arrow_head(xt, ey, -math.pi / 2 if yt < y_ln else math.pi / 2, size=2.6, layer=lay)

            mid_x = (ax1 + max(ax1 + 4.0, xef)) * 0.5
            dxf.text(mid_x, y_ln + 2.4, f"{act.name[:14]}({act.duration}d)", height=2.6, layer=lay, align_center=True)

        # Dual-code circle nodes ①..Ⓝ
        for nd in adm.nodes:
            nx, ny = npos[nd.num]
            n_lay = "3_CRITICAL_PATH" if nd.is_critical else "7_EVENT_NODES"
            dxf.circle(nx, ny, node_r, layer=n_lay)
            dxf.text(nx, ny - 1.3, str(nd.num), height=2.8, layer=n_lay, align_center=True)

        cur_top -= net_h
        dxf.line(x0, cur_top, x0 + inner_w, cur_top, layer="0_TITLE_BLOCK")

    # 3. Co-axial Labor Dynamic Curve Section
    if include_labor:
        dxf.text(
            x0 + 5.0,
            cur_top - 8.0,
            f"劳动力曲线 (高峰:{sched.peak_single_shift_workers}人)",
            height=3.2,
            layer="8_LABOR_CURVE",
        )
        p_bot = y_footer_top + 8.0
        p_top = cur_top - 10.0
        p_h = max(20.0, p_top - p_bot)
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

    # 4. GB Engineering Title Block Stamp
    dxf.text(
        x0 + 8.0,
        margin + 21.0,
        f"关键线路: {' -> '.join(sched.critical_path_names[:7])}",
        height=3.3,
        layer="3_CRITICAL_PATH",
    )
    dxf.text(
        x0 + 8.0,
        margin + 9.0,
        f"建设单位: {sched.meta.owner_unit or '-'}   监理单位: {sched.meta.supervision_unit or '-'}   施工单位: {sched.meta.builder_unit or '-'}",
        height=3.0,
        layer="0_TITLE_BLOCK",
    )
    stamp_w = 150.0
    sx0 = x0 + inner_w - stamp_w
    dxf.rect(sx0, margin, stamp_w, footer_h, layer="0_TITLE_BLOCK")
    dxf.line(sx0, margin + footer_h * 0.5, sx0 + stamp_w, margin + footer_h * 0.5, layer="0_TITLE_BLOCK")
    dxf.text(sx0 + 4.0, margin + 22.0, f"编制: {sched.meta.author}   审核: {sched.meta.reviewer}   批准: {sched.meta.approver}", height=2.9, layer="0_TITLE_BLOCK")
    dxf.text(sx0 + 4.0, margin + 6.0, f"图号: {sched.meta.drawing_no}   日期: {datetime.date.today().isoformat()}   OpenZebra CAD", height=2.9, layer="0_TITLE_BLOCK")

    out.write_text(dxf.dumps(), encoding="utf-8")
    return out
