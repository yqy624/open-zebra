//! Zero-Dependency Native AutoCAD DXF Vector Drawing Exporter (1:1 Field Blueprint Style).

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Local;

use crate::adm::build_adm_network;
use crate::cpm::{ComputedSchedule, ComputedTask, EngineeringCalendar};
use crate::render_svg::{build_calendar_tiers, fmt_pred_cell, fmt_slash_date, split_qty_unit};
use crate::util::{fmt_g, parse_date, py_round, slice_chars};

pub struct DxfBuilder {
    layers: Vec<(&'static str, i32, &'static str)>,
    entities: Vec<String>,
}

impl Default for DxfBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DxfBuilder {
    pub fn new() -> Self {
        Self {
            layers: vec![
                ("0", 7, "CONTINUOUS"),
                ("0_TITLE_BLOCK", 7, "CONTINUOUS"),
                ("1_TIME_AXIS", 8, "CONTINUOUS"),
                ("2_WBS_TABLE", 7, "CONTINUOUS"),
                ("3_CRITICAL_PATH", 1, "CONTINUOUS"), // ACI 1 = Red
                ("4_GANTT_BLUE", 5, "CONTINUOUS"),    // ACI 5 = Royal Blue
                ("5_ADM_NORMAL_WORK", 7, "CONTINUOUS"), // ACI 7 = Black/White
                ("6_DUMMY_WORK", 7, "DASHED"),        // ACI 7 = Black Dashed
                ("7_EVENT_NODES", 7, "CONTINUOUS"),
                ("8_LABOR_CURVE", 7, "CONTINUOUS"),
                ("9_TEXT_NOTES", 7, "CONTINUOUS"),
                ("10_FRONTLINE", 1, "DASHED"), // ACI 1 = Red Frontline
                ("11_INTENSITY_CHART", 3, "CONTINUOUS"), // ACI 3 = Monthly Intensity Histogram
                ("12_SCURVE_BANANA", 2, "CONTINUOUS"), // ACI 2 = Banana S-Curve Envelope
                ("13_SPACETIME_SLOPE", 6, "CONTINUOUS"), // ACI 6 = Linear Time-Location Slope
            ],
            entities: Vec::new(),
        }
    }

    fn clean(text: &str) -> String {
        text.replace(['\r', '\n'], " ")
    }

    pub fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, layer: &str, ltype: &str) {
        let mut parts = vec![
            "0".to_string(),
            "LINE".to_string(),
            "8".to_string(),
            layer.to_string(),
        ];
        if !ltype.is_empty() {
            parts.push("6".to_string());
            parts.push(ltype.to_string());
        }
        parts.extend([
            "10".to_string(),
            format!("{:.3}", x1),
            "20".to_string(),
            format!("{:.3}", y1),
            "30".to_string(),
            "0.0".to_string(),
            "11".to_string(),
            format!("{:.3}", x2),
            "21".to_string(),
            format!("{:.3}", y2),
            "31".to_string(),
            "0.0".to_string(),
        ]);
        self.entities.push(parts.join("\n"));
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, layer: &str) {
        self.polyline(
            &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
            layer,
            true,
            "",
        );
    }

    pub fn solid_box(&mut self, x: f64, y: f64, w: f64, h: f64, layer: &str) {
        self.entities.push(
            [
                "0".to_string(),
                "SOLID".to_string(),
                "8".to_string(),
                layer.to_string(),
                "10".to_string(),
                format!("{:.3}", x),
                "20".to_string(),
                format!("{:.3}", y),
                "30".to_string(),
                "0.0".to_string(),
                "11".to_string(),
                format!("{:.3}", x + w),
                "21".to_string(),
                format!("{:.3}", y),
                "31".to_string(),
                "0.0".to_string(),
                "12".to_string(),
                format!("{:.3}", x),
                "22".to_string(),
                format!("{:.3}", y + h),
                "32".to_string(),
                "0.0".to_string(),
                "13".to_string(),
                format!("{:.3}", x + w),
                "23".to_string(),
                format!("{:.3}", y + h),
                "33".to_string(),
                "0.0".to_string(),
            ]
            .join("\n"),
        );
    }

    pub fn polyline(&mut self, pts: &[(f64, f64)], layer: &str, closed: bool, ltype: &str) {
        if pts.len() < 2 {
            return;
        }
        let mut head = vec![
            "0".to_string(),
            "POLYLINE".to_string(),
            "8".to_string(),
            layer.to_string(),
        ];
        if !ltype.is_empty() {
            head.push("6".to_string());
            head.push(ltype.to_string());
        }
        head.extend([
            "66".to_string(),
            "1".to_string(),
            "10".to_string(),
            "0.0".to_string(),
            "20".to_string(),
            "0.0".to_string(),
            "30".to_string(),
            "0.0".to_string(),
            "70".to_string(),
            if closed {
                "1".to_string()
            } else {
                "0".to_string()
            },
        ]);
        let mut chunks = Vec::with_capacity(pts.len() + 2);
        chunks.push(head.join("\n"));
        for &(px, py) in pts {
            chunks.push(format!(
                "0\nVERTEX\n8\n{}\n10\n{:.3}\n20\n{:.3}\n30\n0.0",
                layer, px, py
            ));
        }
        chunks.push(format!("0\nSEQEND\n8\n{}", layer));
        self.entities.push(chunks.join("\n"));
    }

    pub fn circle(&mut self, cx: f64, cy: f64, r: f64, layer: &str) {
        self.entities.push(format!(
            "0\nCIRCLE\n8\n{}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n40\n{:.3}",
            layer, cx, cy, r
        ));
    }

    pub fn arrow_head(&mut self, tip_x: f64, tip_y: f64, angle_rad: f64, size: f64, layer: &str) {
        let a1 = angle_rad + PI - 0.36;
        let a2 = angle_rad + PI + 0.36;
        let p1 = (tip_x + size * a1.cos(), tip_y + size * a1.sin());
        let p2 = (tip_x + size * a2.cos(), tip_y + size * a2.sin());
        self.entities.push(format!(
            "0\nSOLID\n8\n{}\n10\n{:.3}\n20\n{:.3}\n30\n0.0\n11\n{:.3}\n21\n{:.3}\n31\n0.0\n12\n{:.3}\n22\n{:.3}\n32\n0.0\n13\n{:.3}\n23\n{:.3}\n33\n0.0",
            layer, tip_x, tip_y, p1.0, p1.1, p2.0, p2.1, p2.0, p2.1
        ));
    }

    pub fn text(
        &mut self,
        x: f64,
        y: f64,
        content: &str,
        height: f64,
        layer: &str,
        align_center: bool,
    ) {
        let s = Self::clean(content);
        if s.is_empty() {
            return;
        }
        let mut parts = vec![
            "0".to_string(),
            "TEXT".to_string(),
            "8".to_string(),
            layer.to_string(),
            "7".to_string(),
            "STANDARD".to_string(),
            "10".to_string(),
            format!("{:.3}", x),
            "20".to_string(),
            format!("{:.3}", y),
            "30".to_string(),
            "0.0".to_string(),
            "40".to_string(),
            format!("{:.3}", height),
            "1".to_string(),
            s,
        ];
        if align_center {
            parts.extend([
                "72".to_string(),
                "1".to_string(),
                "11".to_string(),
                format!("{:.3}", x),
                "21".to_string(),
                format!("{:.3}", y),
                "31".to_string(),
                "0.0".to_string(),
            ]);
        }
        self.entities.push(parts.join("\n"));
    }

    pub fn wave_line(&mut self, x1: f64, x2: f64, y: f64, amp: f64, pitch: f64, layer: &str) {
        let span = x2 - x1;
        if span <= 1.0 {
            self.line(x1, y, x2, y, layer, "");
            return;
        }
        let steps = (py_round(span / (pitch * 0.25)) as usize).max(4);
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = (i as f64) / (steps as f64);
            let px = x1 + span * t;
            let py = y + amp * (2.0 * PI * (span * t) / pitch).sin();
            pts.push((px, py));
        }
        self.polyline(&pts, layer, false, "");
    }

    pub fn dumps(&self) -> String {
        let mut out = vec![
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$DWGCODEPAGE\n3\nUTF-8\n0\nENDSEC"
                .to_string(),
            "0\nSECTION\n2\nTABLES".to_string(),
            "0\nTABLE\n2\nLTYPE\n70\n2".to_string(),
            "0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0".to_string(),
            "0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed __ __ __\n72\n65\n73\n2\n40\n5.0\n49\n3.2\n49\n-1.8"
                .to_string(),
            "0\nENDTAB".to_string(),
            format!("0\nTABLE\n2\nLAYER\n70\n{}", self.layers.len()),
        ];
        for &(lname, color, lt) in &self.layers {
            out.push(format!(
                "0\nLAYER\n2\n{}\n70\n0\n62\n{}\n6\n{}",
                lname, color, lt
            ));
        }
        out.extend([
            "0\nENDTAB".to_string(),
            "0\nTABLE\n2\nSTYLE\n70\n1".to_string(),
            "0\nSTYLE\n2\nSTANDARD\n70\n0\n40\n0.0\n41\n0.85\n50\n0.0\n71\n0\n42\n3.0\n3\ntxt\n4\n"
                .to_string(),
            "0\nENDTAB".to_string(),
            "0\nENDSEC".to_string(),
            "0\nSECTION\n2\nENTITIES".to_string(),
        ]);
        out.extend(self.entities.iter().cloned());
        out.push("0\nENDSEC\n0\nEOF\n".to_string());
        out.join("\n")
    }
}

pub fn export_schedule_dxf(
    sched: &ComputedSchedule,
    out_path: &Path,
    view: &str,
) -> Result<PathBuf> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let adm = build_adm_network(sched);
    let horizon = sched.total_work_days.max(1);
    let pad_days = ((horizon as f64 * 0.10).ceil() as i32).max(3);
    let disp_horizon = horizon + pad_days;
    let base_dt = parse_date(&sched.meta.start_date, None);
    let mut cal = EngineeringCalendar::new(base_dt, sched.meta.workweek_days, &sched.meta.holidays);

    let (base_view, intensity_filter) = view.split_once(':').unwrap_or((view, "all"));
    let include_gantt = matches!(base_view, "combo" | "combo_intensity" | "gantt");
    let include_network = matches!(base_view, "combo" | "combo_intensity" | "network");
    let include_labor = base_view == "labor"
        || (matches!(base_view, "combo" | "combo_intensity")
            && sched.peak_single_shift_workers > 0);
    let primary_intensity = sched.intensity_series.iter().find(|s| {
        intensity_filter.is_empty() || intensity_filter == "all" || s.category == intensity_filter
    });
    let include_intensity = (matches!(base_view, "intensity" | "combo_intensity" | "combo"))
        && primary_intensity.is_some()
        && !sched.intensity_months.is_empty();
    let include_banana = matches!(base_view, "banana" | "combo_intensity");
    let include_spacetime = base_view == "spacetime";

    let day_u = if horizon <= 45 {
        11.0
    } else if horizon <= 150 {
        6.5
    } else {
        (520.0 / (disp_horizon as f64)).max(0.85)
    };
    let is_const =
        crate::domain_profiles::normalize_domain(&sched.meta.domain) == "construction";
    let (top_spans, bot_cells, _, _) = build_calendar_tiers(&mut cal, disp_horizon);

    let qty_hdr = if is_const { "工程量" } else { "规模/指标" };
    let cols_mm: &[(&str, f64)] = &[
        ("标识号", 18.0),
        ("大纲数字", 26.0),
        ("任务名称", 104.0),
        ("单位", 18.0),
        (qty_hdr, 26.0),
        ("工期", 24.0),
        ("开始时间", 38.0),
        ("完成时间", 38.0),
        ("前置任务", 28.0),
    ];
    let table_w: f64 = if include_gantt {
        cols_mm.iter().map(|c| c.1).sum()
    } else if include_spacetime {
        32.0
    } else {
        16.0
    };
    let chart_w = ((disp_horizon as f64) * day_u).max(280.0);
    let margin = 12.0;
    let inner_w = table_w + chart_w;

    let header_h = 18.0;
    let axis_h = if include_gantt { 16.0 } else { 0.0 };
    let gantt_row_h = 11.5;
    let gantt_h = if include_gantt {
        (sched.tasks.len() as f64) * gantt_row_h
    } else {
        0.0
    };
    let net_lane_h = 26.0;
    let net_h = if include_network {
        12.0 + (adm.lane_count.max(2) as f64) * net_lane_h + 16.0 + 16.0
    } else {
        0.0
    };
    let labor_h = if include_labor { 56.0 } else { 0.0 };
    let intensity_h = if include_intensity { 58.0 } else { 0.0 };
    let banana_h = if include_banana { 62.0 } else { 0.0 };
    let spacetime_h = if include_spacetime { 150.0 } else { 0.0 };
    let footer_h = 28.0;

    let inner_h = header_h
        + axis_h
        + gantt_h
        + net_h
        + labor_h
        + intensity_h
        + banana_h
        + spacetime_h
        + footer_h;
    let mut dxf = DxfBuilder::new();
    dxf.rect(margin, margin, inner_w, inner_h, "0_TITLE_BLOCK");

    let x0 = margin;
    let chart_x0 = x0 + table_w;
    let top_y = margin + inner_h;
    let x_at = |d: f64| -> f64 { chart_x0 + d * day_u };

    let y_hdr_bot = top_y - header_h;
    dxf.line(x0, y_hdr_bot, x0 + inner_w, y_hdr_bot, "0_TITLE_BLOCK", "");
    dxf.text(
        x0 + inner_w * 0.5,
        top_y - 11.8,
        &sched.meta.project_name,
        6.2,
        "0_TITLE_BLOCK",
        true,
    );

    let mut cur_top = y_hdr_bot;

    if include_gantt {
        let y_axis_mid = cur_top - axis_h * 0.5;
        let y_axis_bot = cur_top - axis_h;
        let y_gantt_bot = y_axis_bot - gantt_h;
        dxf.line(
            x0,
            y_axis_bot,
            x0 + inner_w,
            y_axis_bot,
            "0_TITLE_BLOCK",
            "",
        );
        dxf.line(
            chart_x0,
            cur_top,
            chart_x0,
            y_gantt_bot,
            "0_TITLE_BLOCK",
            "",
        );
        dxf.line(
            chart_x0,
            y_axis_mid,
            x0 + inner_w,
            y_axis_mid,
            "0_TITLE_BLOCK",
            "",
        );

        let mut cx_cur = x0;
        let mut col_xs = Vec::with_capacity(cols_mm.len());
        for &(c_name, c_w) in cols_mm {
            col_xs.push(cx_cur);
            if cx_cur > x0 {
                dxf.line(cx_cur, cur_top, cx_cur, y_gantt_bot, "1_TIME_AXIS", "");
            }
            dxf.text(
                cx_cur + c_w * 0.5,
                y_axis_bot + 6.2,
                c_name,
                3.0,
                "2_WBS_TABLE",
                true,
            );
            cx_cur += c_w;
        }

        for (d1, d2, lbl) in &top_spans {
            let sx1 = x_at(*d1 as f64);
            let sx2 = x_at(*d2 as f64);
            dxf.line(sx1, cur_top, sx1, y_gantt_bot, "1_TIME_AXIS", "");
            if sx2 - sx1 >= 8.0 {
                dxf.text(
                    (sx1 + sx2) * 0.5,
                    y_axis_mid + 2.5,
                    lbl,
                    2.7,
                    "2_WBS_TABLE",
                    true,
                );
            }
        }

        for (d1, d2, lbl) in &bot_cells {
            let sx1 = x_at(*d1 as f64);
            let sx2 = x_at(*d2 as f64);
            dxf.line(sx1, y_axis_mid, sx1, y_gantt_bot, "1_TIME_AXIS", "");
            if sx2 - sx1 >= 5.0 {
                dxf.text(
                    (sx1 + sx2) * 0.5,
                    y_axis_bot + 2.5,
                    lbl,
                    2.5,
                    "2_WBS_TABLE",
                    true,
                );
            }
        }

        let mut bar_xy: HashMap<usize, (f64, f64, f64)> = HashMap::new();
        let by_seq_map: HashMap<usize, &ComputedTask> =
            sched.tasks.iter().map(|t| (t.seq, t)).collect();

        for (idx, t) in sched.tasks.iter().enumerate() {
            let ry_top = y_axis_bot - (idx as f64) * gantt_row_h;
            let ry_bot = ry_top - gantt_row_h;
            let cy = (ry_top + ry_bot) * 0.5;
            dxf.line(x0, ry_bot, x0 + inner_w, ry_bot, "1_TIME_AXIS", "");

            let (unit_s, qty_s) = split_qty_unit(t);
            let pred_s = fmt_pred_cell(t);
            let indent = (t.level.saturating_sub(1) as f64) * 3.0;
            dxf.text(
                col_xs[0] + cols_mm[0].1 * 0.5,
                cy - 1.3,
                &t.seq.to_string(),
                2.6,
                "2_WBS_TABLE",
                true,
            );
            dxf.text(col_xs[1] + 2.0, cy - 1.3, &t.wbs, 2.6, "2_WBS_TABLE", false);
            dxf.text(
                col_xs[2] + 2.0 + indent,
                cy - 1.3,
                &slice_chars(&t.name, 20),
                2.7,
                "2_WBS_TABLE",
                false,
            );
            if !unit_s.is_empty() {
                dxf.text(
                    col_xs[3] + cols_mm[3].1 * 0.5,
                    cy - 1.3,
                    &unit_s,
                    2.5,
                    "2_WBS_TABLE",
                    true,
                );
            }
            if !qty_s.is_empty() {
                dxf.text(
                    col_xs[4] + cols_mm[4].1 * 0.5,
                    cy - 1.3,
                    &qty_s,
                    2.5,
                    "2_WBS_TABLE",
                    true,
                );
            }
            dxf.text(
                col_xs[5] + cols_mm[5].1 * 0.5,
                cy - 1.3,
                &format!("{} d", t.duration),
                2.6,
                "2_WBS_TABLE",
                true,
            );
            dxf.text(
                col_xs[6] + cols_mm[6].1 * 0.5,
                cy - 1.3,
                &fmt_slash_date(&t.start_date),
                2.5,
                "2_WBS_TABLE",
                true,
            );
            dxf.text(
                col_xs[7] + cols_mm[7].1 * 0.5,
                cy - 1.3,
                &fmt_slash_date(&t.end_date),
                2.5,
                "2_WBS_TABLE",
                true,
            );
            if !pred_s.is_empty() {
                dxf.text(
                    col_xs[8] + cols_mm[8].1 * 0.5,
                    cy - 1.3,
                    &slice_chars(&pred_s, 10),
                    2.4,
                    "2_WBS_TABLE",
                    true,
                );
            }

            let bx1 = x_at(t.es as f64);
            let bx2 = x_at(t.ef as f64);
            if t.is_summary {
                let bw = (bx2 - bx1).max(2.0);
                dxf.solid_box(bx1, cy + 1.0, bw, 1.4, "2_WBS_TABLE");
                dxf.arrow_head(bx1, cy - 1.6, -PI / 2.0, 2.2, "2_WBS_TABLE");
                dxf.arrow_head(bx1 + bw, cy - 1.6, -PI / 2.0, 2.2, "2_WBS_TABLE");
                bar_xy.insert(t.seq, (bx1, bx1 + bw, cy + 1.5));
            } else if t.milestone {
                let r = 2.6;
                let r_in = 1.4;
                dxf.polyline(
                    &[(bx1, cy + r), (bx1 + r, cy), (bx1, cy - r), (bx1 - r, cy)],
                    "3_CRITICAL_PATH",
                    true,
                    "",
                );
                dxf.polyline(
                    &[
                        (bx1, cy + r_in),
                        (bx1 + r_in, cy),
                        (bx1, cy - r_in),
                        (bx1 - r_in, cy),
                    ],
                    "3_CRITICAL_PATH",
                    true,
                    "",
                );
                dxf.text(
                    bx1 + 3.4,
                    cy - 1.1,
                    &fmt_slash_date(&t.start_date),
                    2.3,
                    "3_CRITICAL_PATH",
                    false,
                );
                bar_xy.insert(t.seq, (bx1, bx1, cy));
            } else {
                let bw = (bx2 - bx1).max(1.5);
                let lay = if t.is_critical {
                    "3_CRITICAL_PATH"
                } else {
                    "4_GANTT_BLUE"
                };
                dxf.solid_box(bx1, cy - 2.2, bw, 4.4, lay);
                bar_xy.insert(t.seq, (bx1, bx1 + bw, cy));
            }
        }

        for t in &sched.tasks {
            if t.is_summary {
                continue;
            }
            let Some(&(sx1, _, scy)) = bar_xy.get(&t.seq) else {
                continue;
            };
            for lk in &t.links {
                let (Some(&pt), Some(&(px1, px2, pcy))) =
                    (by_seq_map.get(&lk.target_seq), bar_xy.get(&lk.target_seq))
                else {
                    continue;
                };
                let lay = if pt.is_critical && t.is_critical && !pt.is_summary {
                    "3_CRITICAL_PATH"
                } else {
                    "4_GANTT_BLUE"
                };
                if lk.rel == "SS" {
                    let tx = (px1.min(sx1) - 2.5).max(chart_x0 + 0.5);
                    dxf.polyline(
                        &[(px1, pcy), (tx, pcy), (tx, scy), (sx1, scy)],
                        lay,
                        false,
                        "",
                    );
                    dxf.arrow_head(sx1, scy, 0.0, 1.8, lay);
                } else {
                    let tx = (px2 + 1.8).max(sx1 + 1.5);
                    let ey = if scy < pcy { scy + 2.3 } else { scy - 2.3 };
                    dxf.polyline(&[(px2, pcy), (tx, pcy), (tx, ey)], lay, false, "");
                    dxf.arrow_head(
                        tx,
                        ey,
                        if scy < pcy { -PI / 2.0 } else { PI / 2.0 },
                        1.8,
                        lay,
                    );
                }
            }
        }

        if !sched.meta.status_date.is_empty() {
            let st_dt = parse_date(&sched.meta.status_date, Some(base_dt));
            let st_off = cal.date_to_work_offset(st_dt);
            if st_off > 0 && st_off <= horizon {
                let sx = x_at(st_off as f64);
                let mut pts = vec![(sx, y_axis_bot)];
                for t in &sched.tasks {
                    if !t.is_summary && !t.milestone {
                        if let Some(&(_, _, t_cy)) = bar_xy.get(&t.seq) {
                            let pct = t.progress_pct.clamp(0.0, 100.0);
                            if (pct < 100.0 && t.es < st_off) || (pct > 0.0 && t.ef > st_off) {
                                let prog_day = (t.es as f64) + (t.duration as f64) * (pct / 100.0);
                                pts.push((x_at(prog_day), t_cy));
                            }
                        }
                    }
                }
                pts.push((sx, y_gantt_bot));
                dxf.polyline(&pts, "10_FRONTLINE", false, "DASHED");
            }
        }

        dxf.line(
            x0,
            y_gantt_bot,
            x0 + inner_w,
            y_gantt_bot,
            "0_TITLE_BLOCK",
            "",
        );
        cur_top = y_gantt_bot;
    }

    if include_network {
        dxf.line(
            x0,
            cur_top - 12.0,
            x0 + inner_w,
            cur_top - 12.0,
            "0_TITLE_BLOCK",
            "",
        );
        dxf.text(
            x0 + 5.0,
            cur_top - 8.2,
            "双代号时标网络图（JGJ/T 121 国标规程）",
            3.4,
            "0_TITLE_BLOCK",
            false,
        );
        let y_net_top = cur_top - 12.0;
        let y_net_bot = cur_top - net_h + 16.0;
        let y_bot_ruler = cur_top - net_h;

        dxf.line(
            chart_x0,
            y_net_top,
            chart_x0,
            y_net_bot,
            "3_CRITICAL_PATH",
            "",
        );
        for (d1, _, _) in &bot_cells {
            let gx = x_at(*d1 as f64);
            dxf.line(gx, y_net_top, gx, y_net_bot, "1_TIME_AXIS", "DASHED");
        }

        let net_lane_y = |ln: usize| -> f64 { y_net_top - 14.0 - (ln as f64) * net_lane_h };

        if adm.partitions.len() >= 2 {
            for (p_idx, part) in adm.partitions.iter().enumerate() {
                let band_top = if p_idx == 0 {
                    y_net_top
                } else {
                    net_lane_y(part.start_lane) + net_lane_h * 0.5
                };
                if p_idx > 0 {
                    dxf.line(
                        chart_x0,
                        band_top,
                        x0 + inner_w,
                        band_top,
                        "1_TIME_AXIS",
                        "DASHED",
                    );
                }
                dxf.text(
                    chart_x0 + 3.0,
                    band_top - 4.2,
                    &format!("[{}] {}", part.wbs, slice_chars(&part.name, 14)),
                    2.3,
                    "9_TEXT_NOTES",
                    false,
                );
            }
        }

        let node_r = 4.0;
        let npos: HashMap<usize, (f64, f64)> = adm
            .nodes
            .iter()
            .map(|nd| (nd.num, (x_at(nd.time as f64), net_lane_y(nd.lane))))
            .collect();

        for dm in &adm.dummies {
            let (x1, y1) = npos[&dm.i];
            let (x2, y2) = npos[&dm.j];
            let lay = if dm.is_critical {
                "3_CRITICAL_PATH"
            } else {
                "6_DUMMY_WORK"
            };
            if (x2 - x1).abs() < 0.8 {
                let sy1 = if y2 < y1 { y1 - node_r } else { y1 + node_r };
                let sy2 = if y2 < y1 { y2 + node_r } else { y2 - node_r };
                dxf.line(x1, sy1, x2, sy2, lay, "DASHED");
                dxf.arrow_head(
                    x2,
                    sy2,
                    if y2 < y1 { -PI / 2.0 } else { PI / 2.0 },
                    2.2,
                    lay,
                );
            } else if (y2 - y1).abs() < 0.8 {
                dxf.line(x1 + node_r, y1, x2 - node_r, y2, lay, "DASHED");
                dxf.arrow_head(x2 - node_r, y2, 0.0, 2.2, lay);
            } else {
                let sy2 = if y2 < y1 { y2 + node_r } else { y2 - node_r };
                dxf.polyline(
                    &[(x1 + node_r, y1), (x2, y1), (x2, sy2)],
                    lay,
                    false,
                    "DASHED",
                );
                dxf.arrow_head(
                    x2,
                    sy2,
                    if y2 < y1 { -PI / 2.0 } else { PI / 2.0 },
                    2.2,
                    lay,
                );
            }
        }

        for act in &adm.activities {
            let y_ln = net_lane_y(act.lane);
            let xs = x_at(act.es as f64);
            let xef = x_at(act.ef as f64);
            let (xt, yt) = npos[&act.j];
            let (xsn, ysn) = npos[&act.i];
            let lay = if act.is_critical {
                "3_CRITICAL_PATH"
            } else {
                "5_ADM_NORMAL_WORK"
            };

            let ax1 = if (ysn - y_ln).abs() > 1.0 {
                dxf.line(
                    xsn,
                    if y_ln < ysn {
                        ysn - node_r
                    } else {
                        ysn + node_r
                    },
                    xs,
                    y_ln,
                    lay,
                    "",
                );
                xs
            } else {
                xs + node_r
            };

            let has_wave = act.wave_ff > 0 && (xt - xef) > 1.5;
            let same_lane = (yt - y_ln).abs() <= 1.0;
            let ax2 = (ax1 + 1.5).max(if !has_wave && same_lane {
                xef - node_r
            } else {
                xef
            });
            dxf.line(ax1, y_ln, ax2, y_ln, lay, "");
            if !has_wave && same_lane {
                dxf.arrow_head(ax2, y_ln, 0.0, 2.5, lay);
            }

            if has_wave {
                let wx2 = if same_lane { xt - node_r } else { xt };
                dxf.wave_line(
                    xef,
                    (xef + 1.2).max(wx2),
                    y_ln,
                    1.1,
                    3.6,
                    "5_ADM_NORMAL_WORK",
                );
                if same_lane {
                    dxf.arrow_head(wx2, y_ln, 0.0, 2.3, "5_ADM_NORMAL_WORK");
                }
                if wx2 - xef >= 12.0 {
                    dxf.text(
                        (xef + wx2) * 0.5,
                        y_ln + 2.0,
                        &format!("({})", act.wave_ff),
                        2.2,
                        "9_TEXT_NOTES",
                        true,
                    );
                }
            }

            if !same_lane {
                let vx = if has_wave { xt } else { xef };
                let v_lay = if has_wave { "5_ADM_NORMAL_WORK" } else { lay };
                let ey = if yt < y_ln { yt + node_r } else { yt - node_r };
                dxf.polyline(&[(vx, y_ln), (xt, y_ln), (xt, ey)], v_lay, false, "");
                dxf.arrow_head(
                    xt,
                    ey,
                    if yt < y_ln { -PI / 2.0 } else { PI / 2.0 },
                    2.3,
                    v_lay,
                );
            }

            let mid_x = (ax1 + (ax1 + 4.0).max(xef)) * 0.5;
            dxf.text(
                mid_x,
                y_ln + 2.2,
                &slice_chars(&act.name, 16),
                2.5,
                "9_TEXT_NOTES",
                true,
            );
            dxf.text(
                mid_x,
                y_ln - 4.4,
                &act.duration.to_string(),
                2.3,
                "9_TEXT_NOTES",
                true,
            );
        }

        for nd in &adm.nodes {
            let (nx, ny) = npos[&nd.num];
            let n_lay = if nd.is_critical {
                "3_CRITICAL_PATH"
            } else {
                "7_EVENT_NODES"
            };
            dxf.circle(nx, ny, node_r, n_lay);
            dxf.text(nx, ny - 1.2, &nd.num.to_string(), 2.6, n_lay, true);
        }

        if !sched.meta.status_date.is_empty() {
            let st_dt = parse_date(&sched.meta.status_date, Some(base_dt));
            let st_off = cal.date_to_work_offset(st_dt);
            if st_off > 0 && st_off <= horizon {
                let sx = x_at(st_off as f64);
                let task_pct: HashMap<usize, f64> = sched
                    .tasks
                    .iter()
                    .map(|t| (t.seq, t.progress_pct.clamp(0.0, 100.0)))
                    .collect();
                let mut fl_hits: Vec<(f64, f64)> = Vec::new();
                for act in &adm.activities {
                    if act.milestone {
                        continue;
                    }
                    let pct = *task_pct.get(&act.task_seq).unwrap_or(&0.0);
                    if (pct < 100.0 && act.es < st_off) || (pct > 0.0 && act.ef > st_off) {
                        let prog_day = (act.es as f64) + (act.duration as f64) * (pct / 100.0);
                        fl_hits.push((net_lane_y(act.lane), x_at(prog_day)));
                    }
                }
                // DXF Y decreases downward, so sort descending by Y from y_net_top to y_net_bot
                fl_hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut pts = vec![(sx, y_net_top)];
                for &(py, px) in &fl_hits {
                    pts.push((px, py));
                    dxf.circle(px, py, 1.3, "10_FRONTLINE");
                }
                pts.push((sx, y_net_bot));
                dxf.polyline(&pts, "10_FRONTLINE", false, "DASHED");
            }
        }

        dxf.line(x0, y_net_bot, x0 + inner_w, y_net_bot, "0_TITLE_BLOCK", "");
        dxf.line(
            chart_x0,
            y_net_bot - 8.0,
            x0 + inner_w,
            y_net_bot - 8.0,
            "0_TITLE_BLOCK",
            "",
        );
        dxf.line(
            x0,
            y_bot_ruler,
            x0 + inner_w,
            y_bot_ruler,
            "0_TITLE_BLOCK",
            "",
        );
        for (d1, d2, lbl) in &bot_cells {
            let sx1 = x_at(*d1 as f64);
            let sx2 = x_at(*d2 as f64);
            dxf.line(sx1, y_net_bot, sx1, y_net_bot - 8.0, "0_TITLE_BLOCK", "");
            if sx2 - sx1 >= 5.0 {
                dxf.text(
                    (sx1 + sx2) * 0.5,
                    y_net_bot - 5.6,
                    lbl,
                    2.4,
                    "2_WBS_TABLE",
                    true,
                );
            }
        }
        for (d1, d2, lbl) in &top_spans {
            let sx1 = x_at(*d1 as f64);
            let sx2 = x_at(*d2 as f64);
            dxf.line(sx1, y_net_bot - 8.0, sx1, y_bot_ruler, "0_TITLE_BLOCK", "");
            if sx2 - sx1 >= 8.0 {
                dxf.text(
                    (sx1 + sx2) * 0.5,
                    y_bot_ruler + 2.4,
                    lbl,
                    2.6,
                    "2_WBS_TABLE",
                    true,
                );
            }
        }
        cur_top = y_bot_ruler;
    }

    if include_labor {
        let y_lab_bot = cur_top - labor_h;
        dxf.text(
            x0 + 5.0,
            cur_top - 7.5,
            &format!(
                "劳动力动态分布图 (高峰:{}人)",
                sched.peak_single_shift_workers
            ),
            3.0,
            "8_LABOR_CURVE",
            false,
        );
        let p_bot = y_lab_bot + 6.0;
        let p_h = (cur_top - 10.0 - p_bot).max(18.0);
        let max_w = sched.peak_single_shift_workers.max(10) as f64;
        dxf.line(
            chart_x0,
            p_bot,
            x_at(horizon as f64),
            p_bot,
            "1_TIME_AXIS",
            "",
        );
        if !sched.daily_single_shift_workers.is_empty() && sched.peak_single_shift_workers > 0 {
            let mut pts = Vec::with_capacity(sched.daily_single_shift_workers.len() * 2 + 2);
            pts.push((chart_x0, p_bot));
            for (d_i, &w_cnt) in sched.daily_single_shift_workers.iter().enumerate() {
                let yy = p_bot + ((w_cnt as f64) / max_w) * p_h;
                pts.push((x_at(d_i as f64), yy));
                pts.push((x_at((d_i + 1) as f64), yy));
            }
            pts.push((x_at(sched.daily_single_shift_workers.len() as f64), p_bot));
            dxf.polyline(&pts, "8_LABOR_CURVE", false, "");
        }
        dxf.line(x0, y_lab_bot, x0 + inner_w, y_lab_bot, "0_TITLE_BLOCK", "");
        cur_top = y_lab_bot;
    }

    if include_intensity {
        if let Some(s) = primary_intensity {
            let y_int_bot = cur_top - intensity_h;
            dxf.text(
                x0 + 5.0,
                cur_top - 7.5,
                &format!(
                    "月度施工强度图 · {} (总量:{}{} 高峰:{} {}{})",
                    s.label,
                    fmt_g(s.total_qty),
                    s.unit,
                    s.peak_month,
                    fmt_g(s.peak_value),
                    s.unit
                ),
                2.9,
                "11_INTENSITY_CHART",
                false,
            );
            let p_bot = y_int_bot + 7.5;
            let p_h = (cur_top - 13.0 - p_bot).max(18.0);
            let max_v = (s.peak_value.max(s.redline_cap) * 1.15).max(1.0);
            dxf.line(
                chart_x0,
                p_bot,
                x_at(horizon as f64),
                p_bot,
                "1_TIME_AXIS",
                "",
            );
            if s.redline_cap > 0.0 {
                let ry = p_bot + (s.redline_cap / max_v).min(1.0) * p_h;
                dxf.line(
                    chart_x0,
                    ry,
                    x_at(horizon as f64),
                    ry,
                    "3_CRITICAL_PATH",
                    "DASHED",
                );
                dxf.text(
                    x_at(horizon as f64) - 18.0,
                    ry + 1.2,
                    &format!("红线 {}{}", fmt_g(s.redline_cap), s.unit),
                    2.2,
                    "3_CRITICAL_PATH",
                    true,
                );
            }
            for (m_i, mb) in sched.intensity_months.iter().enumerate() {
                let mv = s.monthly_values.get(m_i).copied().unwrap_or(0.0);
                let mx1 = x_at(mb.start_offset as f64);
                let mx2 = x_at(mb.end_offset as f64);
                let mw = (mx2 - mx1).max(2.0);
                if mw >= 12.0 {
                    dxf.text(
                        mx1 + mw * 0.5,
                        y_int_bot + 2.2,
                        &mb.month,
                        2.1,
                        "2_WBS_TABLE",
                        true,
                    );
                }
                if mv <= 0.0 {
                    continue;
                }
                let pad_x = (mw * 0.12).clamp(0.8, 3.5);
                let bw = (mw - 2.0 * pad_x).max(1.5);
                let bx = mx1 + (mw - bw) * 0.5;
                let bh = ((mv / max_v).min(1.0) * p_h).max(1.2);
                let bar_lay = if (s.redline_cap > 0.0 && mv > s.redline_cap + 0.05)
                    || mb.month == s.peak_month
                {
                    "3_CRITICAL_PATH"
                } else {
                    "11_INTENSITY_CHART"
                };
                dxf.rect(bx, p_bot, bw, bh, bar_lay);
                dxf.text(
                    bx + bw * 0.5,
                    p_bot + bh + 1.4,
                    &format!("{}{}", fmt_g(mv), s.unit),
                    2.2,
                    bar_lay,
                    true,
                );
            }
            dxf.line(x0, y_int_bot, x0 + inner_w, y_int_bot, "0_TITLE_BLOCK", "");
            cur_top = y_int_bot;
        }
    }

    if include_banana {
        let y_ban_bot = cur_top - banana_h;
        dxf.text(
            x0 + 5.0,
            cur_top - 7.5,
            "累计完成率 S 曲线及最早(ES)/最晚(LS)香蕉包络图",
            2.9,
            "12_SCURVE_BANANA",
            false,
        );
        let p_bot = y_ban_bot + 7.5;
        let p_h = (cur_top - 13.0 - p_bot).max(20.0);
        dxf.line(chart_x0, p_bot, x_at(horizon as f64), p_bot, "1_TIME_AXIS", "");
        if sched.banana_curve.daily_es_pct.len() >= 2 {
            let es_pts: Vec<(f64, f64)> = sched
                .banana_curve
                .daily_es_pct
                .iter()
                .enumerate()
                .map(|(d, &pct)| (x_at(d as f64), p_bot + (pct / 100.0) * p_h))
                .collect();
            let ls_pts: Vec<(f64, f64)> = sched
                .banana_curve
                .daily_ls_pct
                .iter()
                .enumerate()
                .map(|(d, &pct)| (x_at(d as f64), p_bot + (pct / 100.0) * p_h))
                .collect();
            dxf.polyline(&es_pts, "3_CRITICAL_PATH", false, "");
            dxf.polyline(&ls_pts, "12_SCURVE_BANANA", false, "DASHED");
        }
        dxf.line(x0, y_ban_bot, x0 + inner_w, y_ban_bot, "0_TITLE_BLOCK", "");
        cur_top = y_ban_bot;
    }

    if include_spacetime {
        let y_st_bot = cur_top - spacetime_h;
        let st = &sched.spacetime;
        let max_m = st.total_length_m.max(100.0);
        dxf.text(
            x0 + 5.0,
            cur_top - 7.5,
            &format!(
                "线性工程施工形象进度时空斜率图 ({}0+000 ~全长{}m)",
                st.station_prefix,
                fmt_g(max_m)
            ),
            3.0,
            "13_SPACETIME_SLOPE",
            false,
        );
        let p_top = cur_top - 16.0;
        let p_bot = y_st_bot + 10.0;
        let p_h = (p_top - p_bot).max(60.0);
        let plot_w = (chart_w - 20.0).max(160.0);
        let x_st = |m_v: f64| -> f64 { chart_x0 + 8.0 + (m_v.clamp(0.0, max_m) / max_m) * plot_w };
        let y_tm = |d_v: f64| -> f64 {
            p_top - (d_v.clamp(0.0, horizon as f64) / (horizon as f64)) * p_h
        };
        dxf.rect(chart_x0 + 8.0, p_bot, plot_w, p_h, "1_TIME_AXIS");
        for act in &st.activities {
            let p1 = (x_st(act.station_start_m), y_tm(act.es as f64));
            let p2 = (x_st(act.station_end_m), y_tm(act.ef as f64));
            let lay = if act.is_critical {
                "3_CRITICAL_PATH"
            } else {
                "13_SPACETIME_SLOPE"
            };
            dxf.line(p1.0, p1.1, p2.0, p2.1, lay, "");
            dxf.text(
                (p1.0 + p2.0) * 0.5,
                (p1.1 + p2.1) * 0.5 + 1.6,
                &format!(
                    "[{}]{}({}m/d)",
                    act.seq,
                    slice_chars(&act.name, 10),
                    fmt_g(act.daily_advance_m)
                ),
                2.2,
                lay,
                true,
            );
        }
        dxf.line(x0, y_st_bot, x0 + inner_w, y_st_bot, "0_TITLE_BLOCK", "");
    }

    let leg_w = 72.0;
    dxf.line(
        x0 + leg_w,
        margin,
        x0 + leg_w,
        margin + footer_h,
        "0_TITLE_BLOCK",
        "",
    );
    dxf.text(
        x0 + 4.0,
        margin + 21.0,
        "关键工作",
        2.6,
        "9_TEXT_NOTES",
        false,
    );
    dxf.line(
        x0 + 26.0,
        margin + 22.0,
        x0 + 64.0,
        margin + 22.0,
        "3_CRITICAL_PATH",
        "",
    );
    dxf.arrow_head(x0 + 64.0, margin + 22.0, 0.0, 2.2, "3_CRITICAL_PATH");
    dxf.text(
        x0 + 4.0,
        margin + 13.0,
        "一般工作",
        2.6,
        "9_TEXT_NOTES",
        false,
    );
    dxf.line(
        x0 + 26.0,
        margin + 14.0,
        x0 + 64.0,
        margin + 14.0,
        "5_ADM_NORMAL_WORK",
        "",
    );
    dxf.arrow_head(x0 + 64.0, margin + 14.0, 0.0, 2.2, "5_ADM_NORMAL_WORK");
    dxf.text(x0 + 4.0, margin + 5.0, "时差", 2.6, "9_TEXT_NOTES", false);
    dxf.wave_line(
        x0 + 26.0,
        x0 + 64.0,
        margin + 6.0,
        0.9,
        3.5,
        "5_ADM_NORMAL_WORK",
    );

    let nx = x0 + leg_w + 6.0;
    dxf.text(
        nx,
        margin + 20.0,
        &format!(
            "说明: (1) 计划开工: {}, 计划完工: {}, 总工期 {} 日历天。",
            sched.start_date, sched.end_date, sched.total_calendar_days
        ),
        2.8,
        "9_TEXT_NOTES",
        false,
    );
    let crit_top8 = sched
        .critical_path_names
        .iter()
        .take(8)
        .cloned()
        .collect::<Vec<_>>()
        .join(" -> ");
    dxf.text(
        nx,
        margin + 11.5,
        &format!("      (2) 关键线路: {}", crit_top8),
        2.8,
        "3_CRITICAL_PATH",
        false,
    );
    let today_iso = Local::now().format("%Y-%m-%d").to_string();
    let std_line = if is_const {
        format!(
            "      (3) 依据 JGJ/T 121 规程编制   图号: {}   日期: {}",
            sched.meta.drawing_no, today_iso
        )
    } else {
        format!(
            "      (3) CPM 关键路径进度排期   编号: {}   日期: {}",
            sched.meta.drawing_no, today_iso
        )
    };
    dxf.text(nx, margin + 3.5, &std_line, 2.7, "9_TEXT_NOTES", false);

    fs::write(out_path, dxf.dumps())?;
    Ok(out_path.to_path_buf())
}
