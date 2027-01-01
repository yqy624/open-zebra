//! Field-Authentic 1:1 Engineering Schedule Vector SVG & Native In-Memory 300-DPI PNG Renderer.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, Result};
use chrono::{Datelike, Local};
use regex::Regex;
use resvg::{tiny_skia, usvg};

use crate::adm::{build_adm_network, AdmActivityArrow, AdmNetwork};
use crate::cpm::{ComputedSchedule, ComputedTask, EngineeringCalendar, IntensityDimensionSeries};
use crate::util::{
    char_count, fmt_g, parse_date, py_round, slice_chars, truncate_ellipsis_minus1, xml_escape,
};

pub fn fmt_slash_date(iso_s: &str) -> String {
    if iso_s.len() < 10 {
        return iso_s.to_string();
    }
    let head = &iso_s[..10];
    let parts: Vec<&str> = head.split('-').collect();
    if parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        if let (Ok(y), Ok(m), Ok(d)) = (
            parts[0].parse::<i32>(),
            parts[1].parse::<u32>(),
            parts[2].parse::<u32>(),
        ) {
            return format!("{}/{}/{}", y, m, d);
        }
    }
    iso_s.to_string()
}

pub fn split_qty_unit(t: &ComputedTask) -> (String, String) {
    let mut u = t.unit.trim().to_string();
    if matches!(u.as_str(), "无" | "-" | "/") {
        u.clear();
    }
    if t.numeric_qty > 0.0 {
        return (u, fmt_g(t.numeric_qty));
    }
    let raw_q = t.quantity.trim();
    if raw_q.is_empty() {
        return (u, String::new());
    }
    static RE_QU: OnceLock<Regex> = OnceLock::new();
    let re = RE_QU.get_or_init(|| {
        Regex::new(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²项座根束榀台套处个孔延米tkg]*)$").unwrap()
    });
    if let Some(caps) = re.captures(raw_q) {
        if let Ok(num) = caps[1].parse::<f64>() {
            let num_s = fmt_g(num);
            let u_out = if !u.is_empty() {
                u
            } else {
                caps[2].to_string()
            };
            return (u_out, num_s);
        }
    }
    (u, raw_q.to_string())
}

pub fn fmt_pred_cell(t: &ComputedTask) -> String {
    if t.links.is_empty() {
        return String::new();
    }
    t.links
        .iter()
        .map(|lk| {
            if lk.rel == "FS" && lk.lag == 0 {
                format!("{}", lk.target_seq)
            } else if lk.lag > 0 {
                format!("{}{}+{} d", lk.target_seq, lk.rel, lk.lag)
            } else if lk.lag < 0 {
                format!("{}{}{} d", lk.target_seq, lk.rel, lk.lag)
            } else {
                format!("{}{}", lk.target_seq, lk.rel)
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn wave_path(x1: f64, x2: f64, y: f64, amp: f64, pitch: f64) -> String {
    let span = x2 - x1;
    if span <= 3.0 {
        return format!("M {:.1} {:.1} L {:.1} {:.1}", x1, y, x2, y);
    }
    let cycles = (py_round(span / pitch) as usize).max(1);
    let step = span / (cycles as f64);
    let mut cmds = Vec::with_capacity(cycles * 2 + 1);
    cmds.push(format!("M {:.1} {:.1}", x1, y));
    let mut cur = x1;
    for _ in 0..cycles {
        cmds.push(format!(
            "Q {:.1} {:.1} {:.1} {:.1}",
            cur + step * 0.25,
            y - amp,
            cur + step * 0.5,
            y
        ));
        cmds.push(format!(
            "Q {:.1} {:.1} {:.1} {:.1}",
            cur + step * 0.75,
            y + amp,
            cur + step,
            y
        ));
        cur += step;
    }
    cmds.join(" ")
}

pub type CalendarTiers = (
    Vec<(i32, i32, String)>,
    Vec<(i32, i32, String)>,
    String,
    String,
);

pub fn build_calendar_tiers(cal: &mut EngineeringCalendar, display_horizon: i32) -> CalendarTiers {
    let dates: Vec<_> = (0..=display_horizon)
        .map(|d| cal.work_offset_to_date(d))
        .collect();

    if display_horizon <= 65 {
        let mut top_spans = Vec::new();
        let mut bot_cells = Vec::new();
        let mut cur_ym = (dates[0].year(), dates[0].month());
        let mut ym_start = 0i32;
        for d in 0..display_horizon {
            let dt = dates[d as usize];
            bot_cells.push((d, d + 1, dt.day().to_string()));
            let ym = (dt.year(), dt.month());
            if ym != cur_ym {
                top_spans.push((ym_start, d, format!("{}年{}月", cur_ym.0, cur_ym.1)));
                cur_ym = ym;
                ym_start = d;
            }
        }
        top_spans.push((
            ym_start,
            display_horizon,
            format!("{}年{}月", cur_ym.0, cur_ym.1),
        ));
        return (top_spans, bot_cells, "年月".to_string(), "日".to_string());
    }

    if display_horizon <= 560 {
        let mut top_spans = Vec::new();
        let mut bot_cells = Vec::new();
        let mut cur_yq = (dates[0].year(), (dates[0].month() - 1) / 3 + 1);
        let mut yq_start = 0i32;
        let mut cur_ym = (dates[0].year(), dates[0].month());
        let mut ym_start = 0i32;

        for d in 1..=display_horizon {
            let dt = dates[d.min(display_horizon - 1) as usize];
            let yq = (dt.year(), (dt.month() - 1) / 3 + 1);
            let ym = (dt.year(), dt.month());
            if d == display_horizon || ym != cur_ym {
                let end_d = if d == display_horizon {
                    display_horizon
                } else {
                    d
                };
                bot_cells.push((ym_start, end_d, cur_ym.1.to_string()));
                cur_ym = ym;
                ym_start = d;
            }
            if d == display_horizon || yq != cur_yq {
                let end_d = if d == display_horizon {
                    display_horizon
                } else {
                    d
                };
                top_spans.push((yq_start, end_d, format!("{}年第{}季度", cur_yq.0, cur_yq.1)));
                cur_yq = yq;
                yq_start = d;
            }
        }
        return (top_spans, bot_cells, "年季".to_string(), "月".to_string());
    }

    let mut top_spans = Vec::new();
    let mut bot_cells = Vec::new();
    let mut cur_y = dates[0].year();
    let mut y_start = 0i32;
    let mut cur_yq = (dates[0].year(), (dates[0].month() - 1) / 3 + 1);
    let mut yq_start = 0i32;

    for d in 1..=display_horizon {
        let dt = dates[d.min(display_horizon - 1) as usize];
        let y = dt.year();
        let yq = (dt.year(), (dt.month() - 1) / 3 + 1);
        if d == display_horizon || yq != cur_yq {
            let end_d = if d == display_horizon {
                display_horizon
            } else {
                d
            };
            bot_cells.push((yq_start, end_d, format!("Q{}", cur_yq.1)));
            cur_yq = yq;
            yq_start = d;
        }
        if d == display_horizon || y != cur_y {
            let end_d = if d == display_horizon {
                display_horizon
            } else {
                d
            };
            top_spans.push((y_start, end_d, format!("{}年", cur_y)));
            cur_y = y;
            y_start = d;
        }
    }
    (top_spans, bot_cells, "年".to_string(), "季".to_string())
}

#[allow(clippy::too_many_arguments)]
fn draw_2tier_ruler(
    out: &mut Vec<String>,
    x_left_label: f64,
    chart_x0: f64,
    chart_w: f64,
    y_top: f64,
    h_row: f64,
    px_per_day: f64,
    top_spans: &[(i32, i32, String)],
    bot_cells: &[(i32, i32, String)],
    top_unit: &str,
    bot_unit: &str,
    mirrored: bool,
    show_left_unit_box: bool,
) {
    let r1_y = y_top;
    let r2_y = y_top + h_row;
    let (spans_a, spans_b, unit_a, unit_b) = if mirrored {
        (bot_cells, top_spans, bot_unit, top_unit)
    } else {
        (top_spans, bot_cells, top_unit, bot_unit)
    };

    out.push(format!(
        r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#ffffff" stroke="#000000" stroke-width="0.9"/>"##,
        chart_x0,
        y_top,
        chart_w,
        h_row * 2.0
    ));
    out.push(format!(
        r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.8"/>"##,
        chart_x0,
        r2_y,
        chart_x0 + chart_w,
        r2_y
    ));

    if show_left_unit_box && chart_x0 > x_left_label + 4.0 {
        let lw = chart_x0 - x_left_label;
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#ffffff" stroke="#000000" stroke-width="0.9"/>"##,
            x_left_label,
            y_top,
            lw,
            h_row * 2.0
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.8"/>"##,
            x_left_label, r2_y, chart_x0, r2_y
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10" fill="#000000">{}</text>"##,
            x_left_label + lw * 0.5,
            r1_y + h_row * 0.72,
            xml_escape(unit_a)
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10" fill="#000000">{}</text>"##,
            x_left_label + lw * 0.5,
            r2_y + h_row * 0.72,
            xml_escape(unit_b)
        ));
    }

    for (d1, d2, lbl) in spans_a {
        let sx1 = chart_x0 + (*d1 as f64) * px_per_day;
        let sx2 = chart_x0 + (*d2 as f64) * px_per_day;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.7"/>"##,
            sx1,
            r1_y,
            sx1,
            r1_y + h_row
        ));
        if sx2 - sx1 >= 14.0 {
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10.5" fill="#000000">{}</text>"##,
                (sx1 + sx2) * 0.5,
                r1_y + h_row * 0.73,
                xml_escape(lbl)
            ));
        }
    }

    for (d1, d2, lbl) in spans_b {
        let sx1 = chart_x0 + (*d1 as f64) * px_per_day;
        let sx2 = chart_x0 + (*d2 as f64) * px_per_day;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.7"/>"##,
            sx1,
            r2_y,
            sx1,
            r2_y + h_row
        ));
        if sx2 - sx1 >= 10.0 {
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10" fill="#000000">{}</text>"##,
                (sx1 + sx2) * 0.5,
                r2_y + h_row * 0.73,
                xml_escape(lbl)
            ));
        }
    }
}

pub fn render_schedule_svg(
    sched: &ComputedSchedule,
    adm_opt: Option<&AdmNetwork>,
    view: &str,
    spotlight_seq: usize,
) -> String {
    let owned_adm;
    let adm = match adm_opt {
        Some(a) => a,
        None => {
            owned_adm = build_adm_network(sched);
            &owned_adm
        }
    };

    let base_dt = parse_date(&sched.meta.start_date, None);
    let mut cal = EngineeringCalendar::new(base_dt, sched.meta.workweek_days, &sched.meta.holidays);
    let horizon = sched.total_work_days.max(1);
    let pad_days = ((horizon as f64 * 0.10).ceil() as i32).max(3);
    let disp_horizon = horizon + pad_days;

    let (base_view, intensity_filter) = view.split_once(':').unwrap_or((view, "all"));

    let mut include_gantt = matches!(base_view, "combo" | "combo_intensity" | "gantt");
    let mut include_network = matches!(base_view, "combo" | "combo_intensity" | "network");
    let mut include_labor = base_view == "labor"
        || (matches!(base_view, "combo" | "combo_intensity")
            && sched.peak_single_shift_workers > 0);
    let mut include_intensity = matches!(base_view, "intensity" | "combo_intensity");
    let include_banana = base_view == "banana";
    let include_spacetime = base_view == "spacetime";
    let include_roadmap = base_view == "roadmap";
    if base_view == "labor" {
        include_gantt = false;
        include_network = false;
        include_labor = true;
        include_intensity = false;
    } else if base_view == "intensity" {
        include_gantt = false;
        include_network = false;
        include_labor = false;
        include_intensity = true;
    } else if include_banana || include_spacetime || include_roadmap {
        include_gantt = false;
        include_network = false;
        include_labor = false;
        include_intensity = false;
    }

    let selected_intensity_series: Vec<&IntensityDimensionSeries> = if include_intensity {
        let filtered: Vec<&IntensityDimensionSeries> = sched
            .intensity_series
            .iter()
            .filter(|s| {
                intensity_filter.is_empty()
                    || intensity_filter == "all"
                    || s.category == intensity_filter
            })
            .collect();
        if base_view == "combo_intensity" {
            filtered.into_iter().take(1).collect()
        } else {
            filtered.into_iter().take(4).collect()
        }
    } else {
        Vec::new()
    };

    let spot_active = spotlight_seq > 0 && sched.spotlight_graph.contains_key(&spotlight_seq);
    let mut spot_keep: HashSet<usize> = HashSet::new();
    if spot_active {
        spot_keep.insert(spotlight_seq);
        if let Some(info) = sched.spotlight_graph.get(&spotlight_seq) {
            spot_keep.extend(info.upstream.iter().copied());
            spot_keep.extend(info.downstream.iter().copied());
            if let Some(ref desc) = info.descendants {
                spot_keep.extend(desc.iter().copied());
            }
        }
    }
    let op_of = |seq: usize| -> f64 {
        if !spot_active || spot_keep.contains(&seq) {
            1.0
        } else {
            0.18
        }
    };

    let px_per_day = if horizon <= 45 {
        22.0
    } else if horizon <= 110 {
        12.5
    } else if horizon <= 260 {
        7.2
    } else {
        (980.0 / (disp_horizon as f64)).max(1.15)
    };

    let (top_spans, bot_cells, top_unit, bot_unit) = build_calendar_tiers(&mut cal, disp_horizon);
    let chart_w = ((disp_horizon as f64) * px_per_day).max(560.0);

    let cols_def: &[(&str, f64, &str)] = &[
        ("标识号", 38.0, "middle"),
        ("大纲数字", 52.0, "start"),
        ("任务名称", 214.0, "start"),
        ("单位", 36.0, "middle"),
        ("工程量", 54.0, "middle"),
        ("工期", 48.0, "end"),
        ("开始时间", 76.0, "middle"),
        ("完成时间", 76.0, "middle"),
        ("前置任务", 62.0, "middle"),
    ];
    let gantt_table_w: f64 = cols_def.iter().map(|c| c.1).sum();
    let left_w = if include_gantt {
        gantt_table_w
    } else if include_roadmap {
        156.0
    } else if include_spacetime {
        98.0
    } else if include_banana {
        54.0
    } else {
        32.0
    };

    let margin = 18.0;
    let frame_x = margin;
    let chart_x0 = frame_x + left_w;
    let frame_w = left_w + chart_w;
    let total_w = frame_w + 2.0 * margin;

    let title_banner_h = 34.0;
    let ruler_row_h = 17.0;
    let ruler_h = ruler_row_h * 2.0;
    let gantt_row_h = 24.0;
    let gantt_h = if include_gantt {
        (sched.tasks.len() as f64) * gantt_row_h
    } else {
        0.0
    };

    let net_lane_h = 64.0;
    let net_top_ruler_h = if include_network && !include_gantt {
        ruler_h
    } else if include_network {
        24.0
    } else {
        0.0
    };
    let net_body_h = if include_network {
        (adm.lane_count.max(2) as f64) * net_lane_h + 36.0
    } else {
        0.0
    };
    let net_bot_ruler_h = if include_network { ruler_h } else { 0.0 };
    let net_h = net_top_ruler_h + net_body_h + net_bot_ruler_h;

    let labor_h = if include_labor { 132.0 } else { 0.0 };
    let intensity_top_ruler_h = if include_intensity && !include_gantt && !include_network {
        ruler_h
    } else {
        0.0
    };
    let intensity_track_h = 128.0;
    let intensity_tracks_count = if include_intensity {
        selected_intensity_series.len().max(1)
    } else {
        0
    };
    let intensity_h = if include_intensity {
        intensity_top_ruler_h + (intensity_tracks_count as f64) * intensity_track_h
    } else {
        0.0
    };
    type RoadmapLaneEntry = (String, i32, f64, i32, usize, Vec<(usize, usize)>);
    // Pre-pack role swimlane sub-rows when `roadmap` view is active
    let mut roadmap_lanes: Vec<RoadmapLaneEntry> = Vec::new();
    if include_roadmap {
        let mut role_order: Vec<String> = sched
            .role_workloads
            .roles
            .iter()
            .map(|r| r.role.clone())
            .collect();
        for t in &sched.tasks {
            if !t.is_summary && !t.milestone && !t.role.is_empty() && !role_order.contains(&t.role) {
                role_order.push(t.role.clone());
            }
        }
        if role_order.is_empty() {
            role_order.push("项目执行团队".to_string());
        }
        for r_name in role_order {
            let mut r_tasks: Vec<&crate::cpm::ComputedTask> = sched
                .tasks
                .iter()
                .filter(|t| {
                    !t.is_summary
                        && !t.milestone
                        && (t.role == r_name || (t.role.is_empty() && r_name == "项目执行团队"))
                })
                .collect();
            if r_tasks.is_empty() {
                continue;
            }
            r_tasks.sort_by_key(|t| (t.es, t.ef, t.seq));
            let mut track_ends: Vec<i32> = Vec::new();
            let mut placed: Vec<(usize, usize)> = Vec::with_capacity(r_tasks.len());
            for t in r_tasks {
                let mut chosen = None;
                for (ti, end_v) in track_ends.iter_mut().enumerate() {
                    if t.es > *end_v {
                        *end_v = t.ef;
                        chosen = Some(ti);
                        break;
                    }
                }
                let trk = match chosen {
                    Some(ti) => ti,
                    None => {
                        track_ends.push(t.ef);
                        track_ends.len() - 1
                    }
                };
                placed.push((t.seq, trk));
            }
            let rw_opt = sched.role_workloads.roles.iter().find(|x| x.role == r_name);
            let pd = rw_opt.map(|x| x.person_days).unwrap_or(0);
            let pm = rw_opt.map(|x| x.person_months).unwrap_or(0.0);
            let pk = rw_opt.map(|x| x.peak_concurrent).unwrap_or(0);
            roadmap_lanes.push((r_name, pd, pm, pk, track_ends.len().max(1), placed));
        }
    }

    let banana_h = if include_banana {
        ruler_h + 286.0
    } else {
        0.0
    };
    let spacetime_h = if include_spacetime {
        48.0 + 420.0 + 36.0
    } else {
        0.0
    };
    let roadmap_sub_h = 34.0_f64;
    let roadmap_ms_h = 44.0_f64;
    let roadmap_sum_h = 34.0_f64;
    let roadmap_lanes_h: f64 = roadmap_lanes
        .iter()
        .map(|(_, _, _, _, trks, _)| (*trks as f64) * roadmap_sub_h + 14.0)
        .sum();
    let roadmap_h = if include_roadmap {
        ruler_h + roadmap_ms_h + roadmap_lanes_h.max(96.0) + roadmap_sum_h
    } else {
        0.0
    };
    let footer_h = if (include_gantt || include_roadmap) && !include_network && !include_labor && !include_intensity {
        28.0
    } else {
        58.0
    };

    let frame_y = margin;
    let frame_h = title_banner_h
        + (if include_gantt { ruler_h } else { 0.0 })
        + gantt_h
        + net_h
        + labor_h
        + intensity_h
        + banana_h
        + spacetime_h
        + roadmap_h
        + footer_h;
    let total_h = frame_h + 2.0 * margin;

    let x_at = |day_off: f64| -> f64 { chart_x0 + day_off * px_per_day };

    let font_attr = "SimSun, Songti SC, Noto Serif CJK SC, Source Han Serif SC, Microsoft YaHei, Noto Sans CJK SC, sans-serif";
    let font_css =
        "'SimSun','Songti SC','Noto Serif CJK SC','Microsoft YaHei','Noto Sans CJK SC',sans-serif";
    let mut out: Vec<String> = vec![
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{:.0}" height="{:.0}" viewBox="0 0 {:.0} {:.0}" font-family="{}" style="background:#ffffff;font-family:{};">"##,
            total_w, total_h, total_w, total_h, font_attr, font_css
        ),
        "<defs>".to_string(),
        r##"  <marker id="arrRed" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="6" markerHeight="6" orient="auto"><path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#ff0000"/></marker>"##.to_string(),
        r##"  <marker id="arrBlk" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="5.8" markerHeight="5.8" orient="auto"><path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#000000"/></marker>"##.to_string(),
        r##"  <marker id="arrBlu" viewBox="0 0 10 10" refX="9.2" refY="5" markerWidth="5.5" markerHeight="5.5" orient="auto"><path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#0000ff"/></marker>"##.to_string(),
        "</defs>".to_string(),
        format!(r##"<rect x="0" y="0" width="{:.0}" height="{:.0}" fill="#ffffff"/>"##, total_w, total_h),
        format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#ffffff" stroke="#000000" stroke-width="1.2"/>"##,
            frame_x, frame_y, frame_w, frame_h
        ),
        format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x,
            frame_y + title_banner_h,
            frame_x + frame_w,
            frame_y + title_banner_h
        ),
        format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="16" font-weight="700" fill="#000000">{}</text>"##,
            frame_x + frame_w * 0.5,
            frame_y + 23.0,
            xml_escape(&sched.meta.project_name)
        ),
    ];

    let mut cur_y = frame_y + title_banner_h;

    // SECTION 1: 9-COLUMN ENGINEERING GANTT CHART
    if include_gantt {
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#ffffff" stroke="#000000" stroke-width="0.9"/>"##,
            frame_x, cur_y, gantt_table_w, ruler_h
        ));
        let mut cx_run = frame_x;
        let mut col_x_starts = Vec::with_capacity(cols_def.len());
        for &(c_title, c_w, _) in cols_def {
            col_x_starts.push(cx_run);
            if cx_run > frame_x {
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#808080" stroke-width="0.65"/>"##,
                    cx_run,
                    cur_y,
                    cx_run,
                    cur_y + ruler_h + gantt_h
                ));
            }
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="11" font-weight="600" fill="#000000">{}</text>"##,
                cx_run + c_w * 0.5,
                cur_y + 21.0,
                xml_escape(c_title)
            ));
            cx_run += c_w;
        }

        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            chart_x0,
            cur_y,
            chart_x0,
            cur_y + ruler_h + gantt_h
        ));
        draw_2tier_ruler(
            &mut out,
            frame_x,
            chart_x0,
            chart_w,
            cur_y,
            ruler_row_h,
            px_per_day,
            &top_spans,
            &bot_cells,
            &top_unit,
            &bot_unit,
            false,
            false,
        );

        let y_rows_top = cur_y + ruler_h;
        let y_rows_bot = y_rows_top + gantt_h;

        for (d1, _, _) in &bot_cells {
            let gx = x_at(*d1 as f64);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#d4d4d4" stroke-width="0.6"/>"##,
                gx, y_rows_top, gx, y_rows_bot
            ));
        }
        for (d1, _, _) in &top_spans {
            let gx = x_at(*d1 as f64);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#999999" stroke-width="0.75"/>"##,
                gx, y_rows_top, gx, y_rows_bot
            ));
        }

        let season_ranges = cal.season_ranges.clone();
        for d_idx in 0..horizon {
            let dt = cal.work_offset_to_date(d_idx);
            for (hs, he, _) in &season_ranges {
                if *hs <= dt && dt <= *he {
                    out.push(format!(
                        r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#fef9c3" opacity="0.35"/>"##,
                        x_at(d_idx as f64),
                        y_rows_top,
                        px_per_day,
                        gantt_h
                    ));
                }
            }
        }

        let mut bar_coords: HashMap<usize, (f64, f64, f64, f64, f64)> = HashMap::new();
        let by_seq_map: HashMap<usize, &ComputedTask> =
            sched.tasks.iter().map(|t| (t.seq, t)).collect();

        for (r_idx, t) in sched.tasks.iter().enumerate() {
            let ry = y_rows_top + (r_idx as f64) * gantt_row_h;
            let cy = ry + gantt_row_h * 0.5;
            let op = op_of(t.seq);
            let fw = if t.is_summary { "700" } else { "400" };

            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#c0c0c0" stroke-width="0.6"/>"##,
                frame_x,
                ry + gantt_row_h,
                frame_x + frame_w,
                ry + gantt_row_h
            ));
            out.push(format!(r##"<g opacity="{:.2}">"##, op));

            let (unit_s, qty_s) = split_qty_unit(t);
            let pred_s = fmt_pred_cell(t);
            let indent_px = ((t.level.saturating_sub(1)) as f64) * 10.0;
            let max_name_chars =
                (((cols_def[2].1 - 10.0 - indent_px) / 11.0).floor() as usize).max(8);
            let disp_name = truncate_ellipsis_minus1(&t.name, max_name_chars);

            let cell_values = [
                t.seq.to_string(),
                t.wbs.clone(),
                disp_name,
                unit_s,
                qty_s,
                format!("{} d", t.duration),
                fmt_slash_date(&t.start_date),
                fmt_slash_date(&t.end_date),
                pred_s,
            ];

            let ty = ry + 16.0;
            for (c_i, val) in cell_values.iter().enumerate() {
                if val.is_empty() {
                    continue;
                }
                let cx0 = col_x_starts[c_i];
                let cw = cols_def[c_i].1;
                let align = cols_def[c_i].2;
                let (tx, anc) = if c_i == 2 {
                    (cx0 + 5.0 + indent_px, "start")
                } else if align == "start" {
                    (cx0 + 5.0, "start")
                } else if align == "end" {
                    (cx0 + cw - 5.0, "end")
                } else {
                    (cx0 + cw * 0.5, "middle")
                };
                let fsize = if matches!(c_i, 2 | 5 | 6 | 7) {
                    "10.5"
                } else {
                    "10"
                };
                out.push(format!(
                    r##"  <text x="{:.1}" y="{:.1}" text-anchor="{}" font-size="{}" font-weight="{}" fill="#000000">{}</text>"##,
                    tx,
                    ty,
                    anc,
                    fsize,
                    fw,
                    xml_escape(val)
                ));
            }

            let bx1 = x_at(t.es as f64);
            let bx2 = x_at(t.ef as f64);
            if t.is_summary {
                let bw = (bx2 - bx1).max(4.0);
                let sy = ry + 7.6;
                out.push(format!(
                    r##"  <rect x="{:.1}" y="{:.1}" width="{:.1}" height="3.8" fill="#0f172a"/>"##,
                    bx1, sy, bw
                ));
                out.push(format!(
                    r##"  <polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#0f172a"/>"##,
                    bx1,
                    sy,
                    bx1 + 5.6,
                    sy,
                    bx1,
                    sy + 8.0
                ));
                out.push(format!(
                    r##"  <polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#0f172a"/>"##,
                    bx1 + bw,
                    sy,
                    bx1 + bw - 5.6,
                    sy,
                    bx1 + bw,
                    sy + 8.0
                ));
                let short_sum = format!("{} ({}d)", slice_chars(&t.name, 16), t.calendar_days);
                let est_lbl_w = (char_count(&short_sum) as f64) * 10.5 + 12.0;
                let right_room = (chart_x0 + chart_w) - (bx1 + bw);
                if right_room >= est_lbl_w {
                    out.push(format!(
                        r##"  <text x="{:.1}" y="{:.1}" font-size="10" font-weight="600" fill="#0f172a">{}</text>"##,
                        bx1 + bw + 6.0,
                        sy + 7.0,
                        xml_escape(&short_sum)
                    ));
                } else if bx1 - chart_x0 >= est_lbl_w {
                    out.push(format!(
                        r##"  <text x="{:.1}" y="{:.1}" text-anchor="end" font-size="10" font-weight="600" fill="#0f172a">{}</text>"##,
                        bx1 - 6.0,
                        sy + 7.0,
                        xml_escape(&short_sum)
                    ));
                }
                bar_coords.insert(t.seq, (bx1, bx1 + bw, sy + 1.9, sy, sy + 7.5));
            } else if t.milestone {
                let r_out = 6.6;
                let r_in = 3.8;
                let m_col = if t.is_critical { "#dc2626" } else { "#0f172a" };
                out.push(format!(
                    r##"  <polygon class="gantt-milestone" points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#ffffff" stroke="{}" stroke-width="1.4"/>"##,
                    bx1,
                    cy - r_out,
                    bx1 + r_out,
                    cy,
                    bx1,
                    cy + r_out,
                    bx1 - r_out,
                    cy,
                    m_col
                ));
                out.push(format!(
                    r##"  <polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="{}"/>"##,
                    bx1,
                    cy - r_in,
                    bx1 + r_in,
                    cy,
                    bx1,
                    cy + r_in,
                    bx1 - r_in,
                    cy,
                    m_col
                ));
                let clean_ms_name = t
                    .name
                    .replace("（里程碑）", "")
                    .replace("(里程碑)", "");
                let ms_tag = format!(
                    "◆ {} {}",
                    fmt_slash_date(&t.start_date),
                    truncate_ellipsis_minus1(&clean_ms_name, 12)
                );
                let est_ms_w = (char_count(&ms_tag) as f64) * 9.2 + 12.0;
                if (chart_x0 + chart_w) - bx1 >= est_ms_w {
                    out.push(format!(
                        r##"  <text x="{:.1}" y="{:.1}" font-size="9.5" font-weight="700" fill="{}">{}</text>"##,
                        bx1 + 9.5,
                        cy + 3.5,
                        m_col,
                        xml_escape(&ms_tag)
                    ));
                } else {
                    out.push(format!(
                        r##"  <text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.5" font-weight="700" fill="{}">{}</text>"##,
                        bx1 - 9.5,
                        cy + 3.5,
                        m_col,
                        xml_escape(&ms_tag)
                    ));
                }
                bar_coords.insert(t.seq, (bx1, bx1, cy, cy - r_out, cy + r_out));
            } else {
                let bw = (bx2 - bx1).max(2.5);
                let bh = 10.5;
                let by = ry + (gantt_row_h - bh) * 0.5;
                let b_col = if t.is_critical { "#ff0000" } else { "#0000ff" };
                out.push(format!(
                    r##"  <rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}"/>"##,
                    bx1, by, bw, bh, b_col
                ));
                if t.progress_pct > 0.0 {
                    let pw = bw * (t.progress_pct / 100.0).min(1.0);
                    out.push(format!(
                        r##"  <rect x="{:.1}" y="{:.1}" width="{:.1}" height="4.0" fill="#000000"/>"##,
                        bx1,
                        by + 3.2,
                        pw
                    ));
                }
                bar_coords.insert(t.seq, (bx1, bx1 + bw, cy, by, by + bh));
            }
            out.push("</g>".to_string());
        }

        // Orthogonal dependency connector arrows between Gantt bars
        for t in &sched.tasks {
            if t.is_summary {
                continue;
            }
            let Some(&(sx1, sx2, scy, s_top, s_bot)) = bar_coords.get(&t.seq) else {
                continue;
            };
            for lk in &t.links {
                let p_seq = lk.target_seq;
                let (Some(&pt), Some(&(px1, px2, pcy, _, _))) =
                    (by_seq_map.get(&p_seq), bar_coords.get(&p_seq))
                else {
                    continue;
                };
                let both_crit = pt.is_critical && t.is_critical && !pt.is_summary;
                let l_col = if both_crit { "#ff0000" } else { "#0000ff" };
                let mk = if both_crit {
                    "url(#arrRed)"
                } else {
                    "url(#arrBlu)"
                };
                let op_lk = op_of(t.seq).min(op_of(p_seq));
                let going_down = scy >= pcy;
                let target_y_edge = if going_down { s_top - 0.8 } else { s_bot + 0.8 };

                if lk.rel == "SS" {
                    let turn_x = (px1.min(sx1) - 4.5).max(chart_x0 + 1.5);
                    out.push(format!(
                        r##"<path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.0" opacity="{:.2}" marker-end="{}"/>"##,
                        px1,
                        pcy,
                        turn_x,
                        pcy,
                        turn_x,
                        scy,
                        sx1 - 1.0,
                        scy,
                        l_col,
                        op_lk,
                        mk
                    ));
                } else if lk.rel == "FF" {
                    let turn_x = px2.max(sx2) + 5.0;
                    out.push(format!(
                        r##"<path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.0" opacity="{:.2}" marker-end="{}"/>"##,
                        px2,
                        pcy,
                        turn_x,
                        pcy,
                        turn_x,
                        scy,
                        sx2 + 1.0,
                        scy,
                        l_col,
                        op_lk,
                        mk
                    ));
                } else if sx1 >= px2 - 0.5 {
                    let drop_x = sx1 + 3.0;
                    let turn_x = (px2 + 3.5).max(drop_x);
                    out.push(format!(
                        r##"<path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.0" opacity="{:.2}" marker-end="{}"/>"##,
                        px2, pcy, turn_x, pcy, turn_x, target_y_edge, l_col, op_lk, mk
                    ));
                } else {
                    let mid_y = (pcy + scy) * 0.5;
                    out.push(format!(
                        r##"<path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.0" opacity="{:.2}" marker-end="{}"/>"##,
                        px2,
                        pcy,
                        px2 + 4.0,
                        pcy,
                        px2 + 4.0,
                        mid_y,
                        sx1 - 5.0,
                        mid_y,
                        sx1 - 5.0,
                        scy,
                        sx1 - 1.0,
                        scy,
                        l_col,
                        op_lk,
                        mk
                    ));
                }
            }
        }

        if !sched.meta.status_date.is_empty() {
            let st_dt = parse_date(&sched.meta.status_date, Some(base_dt));
            let st_off = cal.date_to_work_offset(st_dt);
            if st_off > 0 && st_off <= horizon {
                let sx = x_at(st_off as f64);
                let mut pts = vec![format!("{:.1},{:.1}", sx, y_rows_top)];
                for t in &sched.tasks {
                    if !t.is_summary && !t.milestone {
                        if let Some(&(_, _, t_cy, _, _)) = bar_coords.get(&t.seq) {
                            if (t.es < st_off && st_off < t.ef) || t.progress_pct > 0.0 {
                                let prog_day =
                                    (t.es as f64) + (t.duration as f64) * (t.progress_pct / 100.0);
                                pts.push(format!("{:.1},{:.1}", x_at(prog_day), t_cy));
                            }
                        }
                    }
                }
                pts.push(format!("{:.1},{:.1}", sx, y_rows_bot));
                out.push(format!(
                    r##"<polyline points="{}" fill="none" stroke="#ff0000" stroke-width="1.6" stroke-dasharray="5,3"/>"##,
                    pts.join(" ")
                ));
            }
        }

        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x,
            y_rows_bot,
            frame_x + frame_w,
            y_rows_bot
        ));
        cur_y = y_rows_bot;
    }

    // SECTION 2: JGJ/T 121 NATIONAL-STANDARD DUAL-CODE TIME-SCALED NETWORK
    if include_network {
        let y_net_body = if !include_gantt {
            draw_2tier_ruler(
                &mut out,
                frame_x,
                chart_x0,
                chart_w,
                cur_y,
                ruler_row_h,
                px_per_day,
                &top_spans,
                &bot_cells,
                &top_unit,
                &bot_unit,
                false,
                true,
            );
            cur_y + ruler_h
        } else {
            out.push(format!(
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="24.0" fill="#ffffff" stroke="#000000" stroke-width="0.8"/>"##,
                frame_x, cur_y, frame_w
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" font-size="11.5" font-weight="700" fill="#000000">双代号时标网络图（JGJ/T 121 国标规程 · 同轴时间标尺）</text>"##,
                frame_x + 10.0,
                cur_y + 16.5
            ));
            cur_y + 24.0
        };

        let y_net_body_bot = y_net_body + net_body_h;

        for (d1, _, _) in &bot_cells {
            let gx = x_at(*d1 as f64);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#d4d4d4" stroke-width="0.6" stroke-dasharray="2,3"/>"##,
                gx, y_net_body, gx, y_net_body_bot
            ));
        }
        for (d1, _, _) in &top_spans {
            let gx = x_at(*d1 as f64);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#aaaaaa" stroke-width="0.8" stroke-dasharray="3,3"/>"##,
                gx, y_net_body, gx, y_net_body_bot
            ));
        }

        if include_gantt {
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
                chart_x0,
                y_net_body,
                chart_x0,
                y_net_body_bot + net_bot_ruler_h
            ));
            let lx = frame_x + 16.0;
            let ly = y_net_body + 24.0;
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" font-size="11.5" font-weight="700" fill="#000000">图例与网络说明：</text>"##,
                lx, ly
            ));
            let leg_items: &[(&str, &str, &str, &str, &str, bool)] = &[
                ("关键工作", "#ff0000", "1.9", "", "url(#arrRed)", false),
                ("一般工作", "#000000", "1.2", "", "url(#arrBlk)", false),
                ("虚工作", "#000000", "1.1", "4,2.5", "url(#arrBlk)", false),
                ("自由时差", "#000000", "1.0", "", "", true),
            ];
            for (idx_l, &(l_txt, l_c, l_w, l_dash, l_mk, is_w)) in leg_items.iter().enumerate() {
                let iy = ly + 22.0 + (idx_l as f64) * 20.0;
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="10.5" fill="#000000">{}</text>"##,
                    lx,
                    iy + 4.0,
                    l_txt
                ));
                if is_w {
                    out.push(format!(
                        r##"<path d="{}" fill="none" stroke="#000000" stroke-width="1.0"/>"##,
                        wave_path(lx + 58.0, lx + 112.0, iy, 2.2, 6.0)
                    ));
                } else {
                    let dash_attr = if !l_dash.is_empty() {
                        format!(r##"stroke-dasharray="{}""##, l_dash)
                    } else {
                        String::new()
                    };
                    let mk_attr = if !l_mk.is_empty() {
                        format!(r##"marker-end="{}""##, l_mk)
                    } else {
                        String::new()
                    };
                    out.push(format!(
                        r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="{}" {} {}/>"##,
                        lx + 58.0,
                        iy,
                        lx + 110.0,
                        iy,
                        l_c,
                        l_w,
                        dash_attr,
                        mk_attr
                    ));
                }
            }
            let ny_note = ly + 112.0;
            if ny_note + 24.0 < y_net_body_bot {
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">（1）计划工期：{} 至 {}（总工期 {} 日历天）。</text>"##,
                    lx, ny_note, sched.start_date, sched.end_date, sched.total_calendar_days
                ));
            }
            if ny_note + 42.0 < y_net_body_bot {
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">（2）箭线上方为工序名称，下方为持续天数(d)，波形线括号内为自由时差。</text>"##,
                    lx,
                    ny_note + 18.0
                ));
            }
        }

        // Red vertical project start baseline
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#ff0000" stroke-width="1.2"/>"##,
            chart_x0, y_net_body, chart_x0, y_net_body_bot
        ));
        out.push(format!(
            r##"<polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="none" stroke="#ff0000" stroke-width="0.9"/>"##,
            chart_x0,
            y_net_body,
            chart_x0 - 3.5,
            y_net_body + 6.0,
            chart_x0 + 3.5,
            y_net_body + 6.0
        ));
        out.push(format!(
            r##"<polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="none" stroke="#ff0000" stroke-width="0.9"/>"##,
            chart_x0,
            y_net_body_bot,
            chart_x0 - 3.5,
            y_net_body_bot - 6.0,
            chart_x0 + 3.5,
            y_net_body_bot - 6.0
        ));

        let lane_y = |ln: usize| -> f64 { y_net_body + 34.0 + (ln as f64) * net_lane_h };

        // Feature B: Render WBS Partition Swimlane horizontal bands & zone badges
        if adm.partitions.len() >= 2 {
            for (p_idx, part) in adm.partitions.iter().enumerate() {
                let band_top = if p_idx == 0 {
                    y_net_body
                } else {
                    lane_y(part.start_lane) - net_lane_h * 0.5
                };
                let band_bot = if p_idx + 1 == adm.partitions.len() {
                    y_net_body_bot
                } else {
                    lane_y(part.start_lane + part.lane_count) - net_lane_h * 0.5
                };
                if p_idx % 2 == 1 {
                    out.push(format!(
                        r##"<rect class="net-zone-band" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f8fafc" opacity="0.72"/>"##,
                        chart_x0 + 1.0,
                        band_top,
                        chart_w - 2.0,
                        (band_bot - band_top).max(12.0)
                    ));
                }
                if p_idx > 0 {
                    out.push(format!(
                        r##"<line class="net-zone-div" x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#94a3b8" stroke-width="0.9" stroke-dasharray="6,4"/>"##,
                        chart_x0,
                        band_top,
                        chart_x0 + chart_w,
                        band_top
                    ));
                }
                let badge_lbl = format!("[{}] {}", part.wbs, slice_chars(&part.name, 16));
                let badge_w = ((char_count(&badge_lbl) as f64) * 9.5 + 14.0).clamp(76.0, 230.0);
                let bx = chart_x0 + chart_w - badge_w - 8.0;
                let by = band_top + 5.0;
                out.push(format!(
                    r##"<rect class="net-zone-tag" x="{:.1}" y="{:.1}" width="{:.1}" height="17.0" rx="3.0" fill="#ffffff" fill-opacity="0.9" stroke="#cbd5e1" stroke-width="0.8"/>"##,
                    bx, by, badge_w
                ));
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="9.5" font-weight="600" fill="#334155">{}</text>"##,
                    bx + 6.0,
                    by + 12.0,
                    xml_escape(&badge_lbl)
                ));
            }
        }

        let node_r = 9.5;
        let node_pos: HashMap<usize, (f64, f64)> = adm
            .nodes
            .iter()
            .map(|nd| (nd.num, (x_at(nd.time as f64), lane_y(nd.lane))))
            .collect();

        for dm in &adm.dummies {
            let (x1, y1) = node_pos[&dm.i];
            let (x2, y2) = node_pos[&dm.j];
            let col = if dm.is_critical { "#ff0000" } else { "#000000" };
            let mk = if dm.is_critical {
                "url(#arrRed)"
            } else {
                "url(#arrBlk)"
            };
            if (x2 - x1).abs() < 1.5 {
                let sy1 = y1 + if y2 > y1 { node_r } else { -node_r };
                let sy2 = y2 + if y2 > y1 { -node_r - 1.5 } else { node_r + 1.5 };
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{}"/>"##,
                    x1, sy1, x2, sy2, col, mk
                ));
            } else if (y2 - y1).abs() <= 3.0 {
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{}"/>"##,
                    x1 + node_r,
                    y1,
                    x2 - node_r - 1.5,
                    y2,
                    col,
                    mk
                ));
            } else {
                let ey = y2 + if y2 > y1 { -node_r - 1.5 } else { node_r + 1.5 };
                out.push(format!(
                    r##"<path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.05" stroke-dasharray="4,2.5" marker-end="{}"/>"##,
                    x1 + node_r,
                    y1,
                    x2,
                    y1,
                    x2,
                    ey,
                    col,
                    mk
                ));
            }
        }

        let mut lane_acts: HashMap<usize, Vec<&AdmActivityArrow>> = HashMap::new();
        for a in &adm.activities {
            lane_acts.entry(a.lane).or_default().push(a);
        }
        let mut act_slot_idx: HashMap<usize, usize> = HashMap::new();
        let mut act_avail_px: HashMap<usize, f64> = HashMap::new();
        for ln_list in lane_acts.values_mut() {
            ln_list.sort_by_key(|z| (z.es, z.ef));
            for (idx_in_ln, a) in ln_list.iter().enumerate() {
                act_slot_idx.insert(a.task_seq, idx_in_ln);
                let next_es = if idx_in_ln + 1 < ln_list.len() {
                    ln_list[idx_in_ln + 1].es
                } else {
                    horizon + 20
                };
                let span_days = a.duration.max(next_es - a.es);
                act_avail_px.insert(
                    a.task_seq,
                    ((span_days as f64) * px_per_day - 6.0).max(34.0),
                );
            }
        }

        for act in &adm.activities {
            let op = op_of(act.task_seq);
            let y_ln = lane_y(act.lane);
            let x_start = x_at(act.es as f64);
            let x_ef = x_at(act.ef as f64);
            let (x_tgt, y_tgt) = node_pos[&act.j];
            let (x_s_node, y_s_node) = node_pos[&act.i];
            let a_col = if act.is_critical {
                "#ff0000"
            } else {
                "#000000"
            };
            let a_w = if act.is_critical { "1.9" } else { "1.2" };
            let a_mk = if act.is_critical {
                "url(#arrRed)"
            } else {
                "url(#arrBlk)"
            };

            out.push(format!(r##"<g opacity="{:.2}">"##, op));
            let ax1 = if (y_s_node - y_ln).abs() > 2.0 || (x_s_node - x_start).abs() > 2.0 {
                let sy_off = if y_ln > y_s_node { node_r } else { -node_r };
                out.push(format!(
                    r##"  <path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.05"/>"##,
                    x_s_node,
                    y_s_node + sy_off,
                    x_start,
                    y_s_node + sy_off,
                    x_start,
                    y_ln,
                    a_col
                ));
                x_start
            } else {
                x_start + node_r
            };

            let has_wave = act.wave_ff > 0 && (x_tgt - x_ef) > 3.0;
            let same_end_lane = (y_tgt - y_ln).abs() <= 2.0;

            if act.milestone {
                out.push(format!(
                    r##"  <polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#ff0000"/>"##,
                    x_start,
                    y_ln - 5.5,
                    x_start + 5.5,
                    y_ln,
                    x_start,
                    y_ln + 5.5,
                    x_start - 5.5,
                    y_ln
                ));
            } else {
                let raw_ax2 = if !has_wave && same_end_lane {
                    x_ef - (node_r + 1.5)
                } else {
                    x_ef
                };
                let ax2 = (ax1 + 3.0).max(raw_ax2);
                let mk_part = if has_wave || !same_end_lane {
                    String::new()
                } else {
                    format!(r##"marker-end="{}""##, a_mk)
                };
                out.push(format!(
                    r##"  <line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="{}" {}/>"##,
                    ax1, y_ln, ax2, y_ln, a_col, a_w, mk_part
                ));

                if has_wave {
                    let wx2 = if same_end_lane {
                        x_tgt - node_r - 1.5
                    } else {
                        x_tgt
                    };
                    let w_mk = if same_end_lane {
                        r##"marker-end="url(#arrBlk)""##
                    } else {
                        ""
                    };
                    out.push(format!(
                        r##"  <path d="{}" fill="none" stroke="#000000" stroke-width="1.0" {}/>"##,
                        wave_path(x_ef, (x_ef + 3.0).max(wx2), y_ln, 2.2, 6.0),
                        w_mk
                    ));
                    if wx2 - x_ef >= 26.0 {
                        out.push(format!(
                            r##"  <text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9" fill="#000000">({})</text>"##,
                            (x_ef + wx2) * 0.5,
                            y_ln - 5.0,
                            act.wave_ff
                        ));
                    }
                }

                if !same_end_lane {
                    let end_y = if y_tgt > y_ln {
                        y_tgt - (node_r + 1.5)
                    } else {
                        y_tgt + (node_r + 1.5)
                    };
                    let vx = if has_wave { x_tgt } else { x_ef };
                    let v_col = if has_wave { "#000000" } else { a_col };
                    let v_mk = if has_wave { "url(#arrBlk)" } else { a_mk };
                    out.push(format!(
                        r##"  <path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}" fill="none" stroke="{}" stroke-width="1.05" marker-end="{}"/>"##,
                        vx, y_ln, x_tgt, y_ln, x_tgt, end_y, v_col, v_mk
                    ));
                }

                let mid_x = (chart_x0 + 20.0).max((ax1 + (ax1 + 10.0).max(x_ef)) * 0.5);
                let avail_w = *act_avail_px.get(&act.task_seq).unwrap_or(&120.0);
                let max_chars = ((avail_w / 10.5).floor() as usize).clamp(3, 18);
                let short_n = if char_count(&act.name) > max_chars {
                    format!("{}…", slice_chars(&act.name, max_chars))
                } else {
                    act.name.clone()
                };
                let is_narrow = (x_ef - ax1) < 76.0;
                let slot_idx = *act_slot_idx.get(&act.task_seq).unwrap_or(&0);
                let (y_above, y_below) = if is_narrow {
                    if slot_idx % 2 == 1 {
                        (y_ln - 23.0, y_ln + 26.0)
                    } else {
                        (y_ln - 13.5, y_ln + 18.0)
                    }
                } else {
                    (y_ln - 6.0, y_ln + 13.5)
                };
                out.push(format!(
                    r##"  <text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10" fill="#000000">{}</text>"##,
                    mid_x,
                    y_above,
                    xml_escape(&short_n)
                ));
                out.push(format!(
                    r##"  <text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.5" fill="#000000">{}</text>"##,
                    mid_x, y_below, act.duration
                ));
            }
            out.push("</g>".to_string());
        }

        for nd in &adm.nodes {
            let (nx, ny) = node_pos[&nd.num];
            let nc = if nd.is_critical { "#ff0000" } else { "#000000" };
            let nw = if nd.is_critical { "1.5" } else { "1.1" };
            out.push(format!(
                r##"<circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="#ffffff" stroke="{}" stroke-width="{}"/>"##,
                nx, ny, node_r, nc, nw
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.5" fill="{}">{}</text>"##,
                nx,
                ny + 3.5,
                nc,
                nd.num
            ));
        }

        // Feature A: Render National-Standard JGJ/T 121 Frontline (`双代号时标网络图前锋线`)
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
                let mut fl_hits: Vec<(f64, f64, i32)> = Vec::new();
                for act in &adm.activities {
                    if act.milestone {
                        continue;
                    }
                    let pct = *task_pct.get(&act.task_seq).unwrap_or(&0.0);
                    let active_at_st =
                        (pct < 100.0 && act.es < st_off) || (pct > 0.0 && act.ef > st_off);
                    if active_at_st {
                        let prog_day = (act.es as f64) + (act.duration as f64) * (pct / 100.0);
                        let diff = (prog_day - (st_off as f64)).round() as i32;
                        fl_hits.push((lane_y(act.lane), x_at(prog_day), diff));
                    }
                }
                fl_hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut pts = vec![format!("{:.1},{:.1}", sx, y_net_body)];
                for &(py, px, _) in &fl_hits {
                    pts.push(format!("{:.1},{:.1}", px, py));
                }
                pts.push(format!("{:.1},{:.1}", sx, y_net_body_bot));
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#ff0000" stroke-width="0.8" stroke-dasharray="2,4" opacity="0.45"/>"##,
                    sx, y_net_body, sx, y_net_body_bot
                ));
                out.push(format!(
                    r##"<polyline class="net-frontline" points="{}" fill="none" stroke="#ff0000" stroke-width="1.8" stroke-dasharray="6,3"/>"##,
                    pts.join(" ")
                ));
                for (py, px, diff) in fl_hits {
                    out.push(format!(
                        r##"<circle class="frontline-dot" cx="{:.1}" cy="{:.1}" r="3.5" fill="#ff0000" stroke="#ffffff" stroke-width="1.0"/>"##,
                        px, py
                    ));
                    if diff != 0 {
                        let dlbl = if diff > 0 {
                            format!("+{}d", diff)
                        } else {
                            format!("{}d", diff)
                        };
                        out.push(format!(
                            r##"<text x="{:.1}" y="{:.1}" font-size="9" font-weight="700" fill="#dc2626">{}</text>"##,
                            px + 5.0,
                            py - 4.0,
                            dlbl
                        ));
                    }
                }
            }
        }

        draw_2tier_ruler(
            &mut out,
            frame_x,
            chart_x0,
            chart_w,
            y_net_body_bot,
            ruler_row_h,
            px_per_day,
            &top_spans,
            &bot_cells,
            &top_unit,
            &bot_unit,
            true,
            !include_gantt,
        );
        cur_y = y_net_body_bot + net_bot_ruler_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x,
            cur_y,
            frame_x + frame_w,
            cur_y
        ));
    }

    // SECTION 3: CO-AXIAL ENGINEERING LABOR HISTOGRAM
    if include_labor {
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="24.0" fill="#ffffff" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="11" font-weight="700" fill="#000000">劳动力动态分布图（单班高峰：{}人 / 两班在册峰值：{}人 / 日均：{:.1}人）</text>"##,
            frame_x + 10.0,
            cur_y + 16.5,
            sched.peak_single_shift_workers,
            sched.peak_registered_workers,
            sched.avg_single_shift_workers
        ));
        let plot_top = cur_y + 34.0;
        let plot_bot = cur_y + labor_h - 10.0;
        let plot_h = plot_bot - plot_top;
        let peak_max = sched
            .peak_registered_workers
            .max(sched.peak_single_shift_workers)
            .max(10);
        let max_y_val = (((peak_max as f64) / 10.0).ceil() as i32 * 10).max(10);

        for frac in [0.0f64, 0.5, 1.0] {
            let gy = plot_bot - frac * plot_h;
            let gv = py_round(frac * (max_y_val as f64));
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#d4d4d4" stroke-width="0.7" stroke-dasharray="3,3"/>"##,
                chart_x0,
                gy,
                chart_x0 + chart_w,
                gy
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.5" fill="#000000">{}人</text>"##,
                chart_x0 - 6.0,
                gy + 3.5,
                gv
            ));
        }

        if !sched.daily_single_shift_workers.is_empty() && sched.peak_single_shift_workers > 0 {
            let mut poly_pts = vec![format!("{:.1},{:.1}", chart_x0, plot_bot)];
            let mut line_pts = Vec::with_capacity(sched.daily_single_shift_workers.len() * 2);
            for (d_i, &w_val) in sched.daily_single_shift_workers.iter().enumerate() {
                let px1 = x_at(d_i as f64);
                let px2 = x_at((d_i + 1) as f64);
                let py = plot_bot - ((w_val as f64) / (max_y_val as f64)) * plot_h;
                line_pts.push(format!("{:.1},{:.1}", px1, py));
                line_pts.push(format!("{:.1},{:.1}", px2, py));
            }
            poly_pts.extend(line_pts.iter().cloned());
            poly_pts.push(format!(
                "{:.1},{:.1}",
                x_at(sched.daily_single_shift_workers.len() as f64),
                plot_bot
            ));
            out.push(format!(
                r##"<polygon points="{}" fill="#e5e7eb" opacity="0.65"/>"##,
                poly_pts.join(" ")
            ));
            out.push(format!(
                r##"<polyline points="{}" fill="none" stroke="#000000" stroke-width="1.4"/>"##,
                line_pts.join(" ")
            ));

            let pk_x = x_at((sched.peak_worker_day_offset as f64) + 0.5);
            let pk_y =
                plot_bot - ((sched.peak_single_shift_workers as f64) / (max_y_val as f64)) * plot_h;
            out.push(format!(
                r##"<circle cx="{:.1}" cy="{:.1}" r="3.0" fill="#ff0000"/>"##,
                pk_x, pk_y
            ));
            let pk_date_short = if sched.peak_worker_date.len() >= 10 {
                &sched.peak_worker_date[5..]
            } else {
                sched.peak_worker_date.as_str()
            };
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.5" font-weight="700" fill="#ff0000">高峰 {}人 ({})</text>"##,
                pk_x.max(chart_x0 + 50.0).min(chart_x0 + chart_w - 70.0),
                (pk_y - 5.0).max(plot_top + 9.0),
                sched.peak_single_shift_workers,
                pk_date_short
            ));
        }

        cur_y += labor_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x,
            cur_y,
            frame_x + frame_w,
            cur_y
        ));
    }

    // SECTION 3B: CO-AXIAL MONTHLY CONSTRUCTION INTENSITY HISTOGRAMS
    if include_intensity {
        if intensity_top_ruler_h > 0.0 {
            draw_2tier_ruler(
                &mut out,
                frame_x,
                chart_x0,
                chart_w,
                cur_y,
                ruler_row_h,
                px_per_day,
                &top_spans,
                &bot_cells,
                &top_unit,
                &bot_unit,
                false,
                true,
            );
            cur_y += intensity_top_ruler_h;
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.9"/>"##,
                frame_x,
                cur_y,
                frame_x + frame_w,
                cur_y
            ));
        }

        if selected_intensity_series.is_empty() || sched.intensity_months.is_empty() {
            out.push(format!(
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f8fafc" stroke="#000000" stroke-width="0.8"/>"##,
                frame_x, cur_y, frame_w, intensity_track_h
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="12" fill="#334155">当前进度表尚未配置可量化工程量（m³ / t / m²），可在「挂量/强度」中为工序挂载混凝土、土石方或钢筋定额</text>"##,
                frame_x + frame_w * 0.5,
                cur_y + intensity_track_h * 0.52
            ));
            cur_y += intensity_track_h;
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
                frame_x, cur_y, frame_x + frame_w, cur_y
            ));
        } else {
            for s in &selected_intensity_series {
                out.push(format!(
                    r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="24.0" fill="#f8fafc" stroke="#000000" stroke-width="0.8"/>"##,
                    frame_x, cur_y, frame_w
                ));
                let hdr_txt = format!(
                    "主要工程量月度施工强度图 · {}（总量：{}{} / 高峰月：{} 达 {}{} / {}）",
                    s.label,
                    fmt_g(s.total_qty),
                    s.unit,
                    s.peak_month,
                    fmt_g(s.peak_value),
                    s.unit,
                    s.equipment_sizing_hint
                );
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="10.5" font-weight="700" fill="#000000">{}</text>"##,
                    frame_x + 10.0,
                    cur_y + 16.2,
                    xml_escape(&hdr_txt)
                ));

                let p_top = cur_y + 38.0;
                let p_bot = cur_y + intensity_track_h - 14.0;
                let p_h = (p_bot - p_top).max(40.0);
                let max_v = (s.peak_value.max(s.redline_cap) * 1.16).max(1.0);

                for frac in [0.0f64, 0.5, 1.0] {
                    let gy = p_bot - frac * p_h;
                    let gv = (frac * max_v).round();
                    out.push(format!(
                        r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#e2e8f0" stroke-width="0.7" stroke-dasharray="3,3"/>"##,
                        chart_x0,
                        gy,
                        chart_x0 + chart_w,
                        gy
                    ));
                    if chart_x0 - frame_x >= 44.0 {
                        out.push(format!(
                            r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9" fill="#334155">{}{}</text>"##,
                            chart_x0 - 6.0,
                            gy + 3.2,
                            fmt_g(gv),
                            xml_escape(&s.unit)
                        ));
                    }
                }

                // Dashed monthly average line
                if s.avg_monthly > 0.0 {
                    let ay = p_bot - (s.avg_monthly / max_v).min(1.0) * p_h;
                    out.push(format!(
                        r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#0284c7" stroke-width="1.0" stroke-dasharray="5,3"/>"##,
                        chart_x0,
                        ay,
                        chart_x0 + chart_w,
                        ay
                    ));
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9" font-weight="600" fill="#0369a1">月均 {}{}</text>"##,
                        chart_x0 + chart_w - 6.0,
                        (ay - 3.5).max(p_top + 6.0),
                        fmt_g(s.avg_monthly),
                        xml_escape(&s.unit)
                    ));
                }

                // Capacity Redline warning threshold
                if s.redline_cap > 0.0 {
                    let ry = p_bot - (s.redline_cap / max_v).min(1.0) * p_h;
                    out.push(format!(
                        r##"<line class="intensity-redline" x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#dc2626" stroke-width="1.5" stroke-dasharray="7,3"/>"##,
                        chart_x0,
                        ry,
                        chart_x0 + chart_w,
                        ry
                    ));
                    let rl_status = if s.over_redline_months.is_empty() {
                        "产能受控".to_string()
                    } else {
                        format!("超红线{}个月!", s.over_redline_months.len())
                    };
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.2" font-weight="700" fill="#dc2626">产能红线 {}{}/月 ({})</text>"##,
                        chart_x0 + chart_w - 6.0,
                        (ry - 4.0).max(p_top + 6.0),
                        fmt_g(s.redline_cap),
                        xml_escape(&s.unit),
                        xml_escape(&rl_status)
                    ));
                }

                // Co-axial monthly histogram bars aligned to [mb.start_offset, mb.end_offset]
                for (m_i, mb) in sched.intensity_months.iter().enumerate() {
                    let mv = s.monthly_values.get(m_i).copied().unwrap_or(0.0);
                    let mx1 = x_at(mb.start_offset as f64);
                    let mx2 = x_at(mb.end_offset as f64);
                    let mw = (mx2 - mx1).max(4.0);
                    out.push(format!(
                        r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#cbd5e1" stroke-width="0.6" stroke-dasharray="2,3"/>"##,
                        mx1, p_top - 8.0, mx1, p_bot + 10.0
                    ));
                    if mw >= 28.0 {
                        out.push(format!(
                            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="8.8" fill="#475569">{}</text>"##,
                            mx1 + mw * 0.5,
                            p_bot + 10.5,
                            xml_escape(&mb.month)
                        ));
                    }
                    if mv <= 0.0 {
                        continue;
                    }
                    let pad_x = (mw * 0.12).clamp(1.5, 8.0);
                    let bw = (mw - 2.0 * pad_x).max(3.0);
                    let bx = mx1 + (mw - bw) * 0.5;
                    let bh = ((mv / max_v).min(1.0) * p_h).max(2.5);
                    let by = p_bot - bh;
                    let is_over_rl = s.redline_cap > 0.0 && mv > s.redline_cap + 0.05;
                    let is_peak = mb.month == s.peak_month && (mv - s.peak_value).abs() <= 0.2;
                    let (fill_c, stroke_c, txt_c) = if is_over_rl {
                        ("#fee2e2", "#dc2626", "#991b1b")
                    } else if is_peak {
                        ("#fecaca", "#dc2626", "#b91c1c")
                    } else {
                        ("#dbeafe", "#1d4ed8", "#1e3a8a")
                    };
                    out.push(format!(
                        r##"<rect class="intensity-bar" data-month="{}" data-category="{}" data-over-redline="{}" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}" stroke="{}" stroke-width="{}"/>"##,
                        xml_escape(&mb.month),
                        xml_escape(&s.category),
                        if is_over_rl { "1" } else { "0" },
                        bx,
                        by,
                        bw,
                        bh,
                        fill_c,
                        stroke_c,
                        if is_over_rl { "1.6" } else { "1.1" }
                    ));
                    let val_txt = if is_over_rl && mw >= 54.0 {
                        format!("超限 {}{}", fmt_g(mv), s.unit)
                    } else if is_peak && mw >= 54.0 {
                        format!("高峰 {}{}", fmt_g(mv), s.unit)
                    } else if mw >= 38.0 {
                        format!("{}{}", fmt_g(mv), s.unit)
                    } else {
                        fmt_g(mv)
                    };
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.2" font-weight="700" fill="{}">{}</text>"##,
                        bx + bw * 0.5,
                        (by - 3.5).max(cur_y + 34.0),
                        txt_c,
                        xml_escape(&val_txt)
                    ));
                }

                cur_y += intensity_track_h;
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
                    frame_x, cur_y, frame_x + frame_w, cur_y
                ));
            }
        }
    }

    // SECTION 3C: CUMULATIVE S-CURVE & EARLIEST/LATEST BANANA ENVELOPE CHART (`banana`)
    if include_banana {
        draw_2tier_ruler(
            &mut out,
            frame_x,
            chart_x0,
            chart_w,
            cur_y,
            ruler_row_h,
            px_per_day,
            &top_spans,
            &bot_cells,
            &top_unit,
            &bot_unit,
            false,
            true,
        );
        cur_y += ruler_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.9"/>"##,
            frame_x, cur_y, frame_x + frame_w, cur_y
        ));

        let b_track_h = 286.0;
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="26.0" fill="#f8fafc" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w
        ));
        let status_note = if !sched.banana_curve.envelope_status.is_empty() {
            format!(
                " ｜ 当前前锋实际完成 {:.1}%（{}）",
                sched.banana_curve.actual_pct.unwrap_or(0.0),
                sched.banana_curve.envelope_status
            )
        } else {
            " ｜ 红实线 ES 最早曲线与橙虚线 LS 最晚曲线围成进度受控香蕉安全区".to_string()
        };
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="11" font-weight="700" fill="#000000">工程累计完成百分比 S 曲线与最早/最晚香蕉包络图（Banana Curve）{}</text>"##,
            frame_x + 12.0,
            cur_y + 17.2,
            xml_escape(&status_note)
        ));

        let p_top = cur_y + 42.0;
        let p_bot = cur_y + b_track_h - 22.0;
        let p_h = (p_bot - p_top).max(120.0);

        for pct in [0, 20, 40, 60, 80, 100] {
            let gy = p_bot - (pct as f64 / 100.0) * p_h;
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#e2e8f0" stroke-width="0.8" stroke-dasharray="3,3"/>"##,
                chart_x0, gy, chart_x0 + chart_w, gy
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.5" fill="#334155">{}%</text>"##,
                chart_x0 - 8.0,
                gy + 3.2,
                pct
            ));
        }

        let es_pts = &sched.banana_curve.daily_es_pct;
        let ls_pts = &sched.banana_curve.daily_ls_pct;
        if es_pts.len() >= 2 && es_pts.len() == ls_pts.len() {
            let mut poly = Vec::with_capacity(es_pts.len() * 2);
            let mut es_path = Vec::with_capacity(es_pts.len());
            let mut ls_path = Vec::with_capacity(ls_pts.len());
            for (d_i, &p_es) in es_pts.iter().enumerate() {
                let px = x_at(d_i as f64);
                let py = p_bot - (p_es / 100.0) * p_h;
                poly.push(format!("{:.1},{:.1}", px, py));
                es_path.push(format!(
                    "{} {:.1} {:.1}",
                    if d_i == 0 { "M" } else { "L" },
                    px,
                    py
                ));
            }
            for (d_i, &p_ls) in ls_pts.iter().enumerate() {
                let px = x_at(d_i as f64);
                let py = p_bot - (p_ls / 100.0) * p_h;
                ls_path.push(format!(
                    "{} {:.1} {:.1}",
                    if d_i == 0 { "M" } else { "L" },
                    px,
                    py
                ));
            }
            for (d_i, &p_ls) in ls_pts.iter().enumerate().rev() {
                let px = x_at(d_i as f64);
                let py = p_bot - (p_ls / 100.0) * p_h;
                poly.push(format!("{:.1},{:.1}", px, py));
            }

            out.push(format!(
                r##"<polygon class="banana-envelope" points="{}" fill="#fef3c7" fill-opacity="0.62" stroke="none"/>"##,
                poly.join(" ")
            ));
            out.push(format!(
                r##"<path class="banana-es" d="{}" fill="none" stroke="#dc2626" stroke-width="2.2"/>"##,
                es_path.join(" ")
            ));
            out.push(format!(
                r##"<path class="banana-ls" d="{}" fill="none" stroke="#d97706" stroke-width="2.0" stroke-dasharray="6,3.5"/>"##,
                ls_path.join(" ")
            ));

            for mp in &sched.banana_curve.monthly_points {
                let mx = x_at(mp.end_offset as f64);
                let ey = p_bot - (mp.es_pct / 100.0) * p_h;
                let ly = p_bot - (mp.ls_pct / 100.0) * p_h;
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#cbd5e1" stroke-width="0.6" stroke-dasharray="2,3"/>"##,
                    mx, p_top - 6.0, mx, p_bot + 12.0
                ));
                out.push(format!(
                    r##"<circle cx="{:.1}" cy="{:.1}" r="2.6" fill="#dc2626"/>"##,
                    mx, ey
                ));
                out.push(format!(
                    r##"<circle cx="{:.1}" cy="{:.1}" r="2.4" fill="#d97706"/>"##,
                    mx, ly
                ));
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="8.6" font-weight="700" fill="#b91c1c">{:.0}%</text>"##,
                    mx,
                    (ey - 5.0).max(p_top + 6.0),
                    mp.es_pct
                ));
                if (ey - ly).abs() >= 11.0 {
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="8.4" fill="#b45309">{:.0}%</text>"##,
                        mx,
                        (ly + 11.0).min(p_bot - 2.0),
                        mp.ls_pct
                    ));
                }
            }

            if let (Some(act_d), Some(act_p)) = (
                sched.banana_curve.actual_day_offset,
                sched.banana_curve.actual_pct,
            ) {
                let ax = x_at(act_d as f64);
                let ay = p_bot - (act_p / 100.0) * p_h;
                out.push(format!(
                    r##"<circle class="banana-actual" cx="{:.1}" cy="{:.1}" r="4.5" fill="#16a34a" stroke="#ffffff" stroke-width="1.4"/>"##,
                    ax, ay
                ));
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="9.5" font-weight="700" fill="#15803d">实际 {:.1}% ({})</text>"##,
                    ax + 7.0,
                    (ay + 3.5).clamp(p_top + 10.0, p_bot - 4.0),
                    act_p,
                    xml_escape(&sched.banana_curve.envelope_status)
                ));
            }
        }

        cur_y += b_track_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x, cur_y, frame_x + frame_w, cur_y
        ));
    }

    // SECTION 3D: LINEAR ENGINEERING TIME-LOCATION SLOPE CHART (`spacetime` · 铁路/隧洞/道路形象进度时空斜率图)
    if include_spacetime {
        let st = &sched.spacetime;
        let max_m = st.total_length_m.max(100.0);
        let station_hdr_h = 48.0;
        let body_h = 420.0;
        let step_bar_h = 36.0;

        let fmt_station = |m_val: f64| -> String {
            let total_i = m_val.round() as i64;
            let km = total_i / 1000;
            let rem = (total_i % 1000).abs();
            format!("{}{}+{:03}", st.station_prefix, km, rem)
        };

        let x_pad_l = 24.0;
        let x_pad_r = 34.0;
        let plot_w = (chart_w - x_pad_l - x_pad_r).max(400.0);
        let x_st = |m_val: f64| -> f64 {
            chart_x0 + x_pad_l + (m_val.clamp(0.0, max_m) / max_m) * plot_w
        };
        let y_top_plot = cur_y + station_hdr_h + 16.0;
        let y_bot_plot = cur_y + station_hdr_h + body_h - 16.0;
        let plot_h = (y_bot_plot - y_top_plot).max(260.0);
        let y_tm = |day_off: f64| -> f64 {
            y_top_plot + (day_off.clamp(0.0, horizon as f64) / (horizon as f64)) * plot_h
        };

        // Top station ruler header
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f8fafc" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w, station_hdr_h
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.9"/>"##,
            chart_x0,
            cur_y,
            chart_x0,
            cur_y + station_hdr_h + body_h
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10.5" font-weight="700" fill="#0f172a">时间 \ 桩号</text>"##,
            frame_x + left_w * 0.5,
            cur_y + 29.0
        ));

        // Schematic longitudinal profile bar inside header
        let prof_y = cur_y + 8.0;
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="14.0" rx="3" fill="#e2e8f0" stroke="#475569" stroke-width="0.9"/>"##,
            x_st(0.0),
            prof_y,
            plot_w
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.5" font-weight="700" fill="#1e293b">线性工程纵断面里程标尺（{} ～ {} · 全长 {}m · 推进方向 ➔）</text>"##,
            x_st(max_m * 0.5),
            prof_y + 10.5,
            xml_escape(&fmt_station(0.0)),
            xml_escape(&fmt_station(max_m)),
            fmt_g(max_m)
        ));

        // Station ticks every ~100m (5..10 ticks)
        let raw_step = max_m / 6.0;
        let tick_step = if raw_step <= 50.0 {
            50.0
        } else if raw_step <= 100.0 {
            100.0
        } else if raw_step <= 200.0 {
            200.0
        } else if raw_step <= 500.0 {
            500.0
        } else {
            1000.0
        };
        let mut m_cur = 0.0_f64;
        while m_cur <= max_m + 0.1 {
            let sx = x_st(m_cur);
            let lbl = fmt_station(m_cur);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#cbd5e1" stroke-width="0.8" stroke-dasharray="3,3"/>"##,
                sx,
                cur_y + station_hdr_h,
                sx,
                cur_y + station_hdr_h + body_h
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.6" font-weight="700" fill="#0f172a">{}</text>"##,
                sx,
                cur_y + 41.0,
                xml_escape(&lbl)
            ));
            if (m_cur - max_m).abs() < 0.5 {
                break;
            }
            m_cur = (m_cur + tick_step).min(max_m);
        }

        // Horizontal calendar month gridlines along Y-axis (top = start, bottom = end)
        for mb in &sched.intensity_months {
            let ym_y = y_tm(mb.start_offset as f64);
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#e2e8f0" stroke-width="0.8"/>"##,
                frame_x,
                ym_y,
                frame_x + frame_w,
                ym_y
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.5" font-weight="600" fill="#334155">{}</text>"##,
                frame_x + left_w * 0.5,
                ym_y + 13.0,
                xml_escape(&mb.month)
            ));
        }
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.0" fill="#64748b">完工 {}</text>"##,
            frame_x + left_w * 0.5,
            y_bot_plot + 4.0,
            xml_escape(&sched.end_date)
        ));

        // Plot each advancing工序 slope line
        for (idx, act) in st.activities.iter().enumerate() {
            let x1 = x_st(act.station_start_m);
            let y1 = y_tm(act.es as f64);
            let x2 = x_st(act.station_end_m);
            let y2 = y_tm(act.ef as f64);
            let sw = if act.is_critical { "2.5" } else { "1.9" };
            let op = op_of(act.seq);
            out.push(format!(
                r##"<g class="spacetime-line svg-task-hit" data-task-seq="{}" opacity="{:.2}">"##,
                act.seq, op
            ));
            out.push(format!(
                "<title>[{}] {}｜里程 {}~{}｜{}~{}｜日进尺 {}m/d</title>",
                act.seq,
                xml_escape(&act.name),
                xml_escape(&fmt_station(act.station_start_m)),
                xml_escape(&fmt_station(act.station_end_m)),
                act.start_date,
                act.end_date,
                fmt_g(act.daily_advance_m)
            ));
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="{}"/>"##,
                x1, y1, x2, y2, act.color_hex, sw
            ));
            out.push(format!(
                r##"<circle cx="{:.1}" cy="{:.1}" r="2.8" fill="{}"/>"##,
                x1, y1, act.color_hex
            ));
            out.push(format!(
                r##"<circle cx="{:.1}" cy="{:.1}" r="2.8" fill="{}"/>"##,
                x2, y2, act.color_hex
            ));

            // Stagger label along t in 0.30..0.72 so parallel slopes never overlap text
            let t_pos = 0.28 + ((idx % 5) as f64) * 0.11;
            let lx = x1 + (x2 - x1) * t_pos;
            let ly = y1 + (y2 - y1) * t_pos;
            let short_n = slice_chars(&act.name, 12);
            let tag_lbl = format!("[{}] {} ({}m/d)", act.seq, short_n, fmt_g(act.daily_advance_m));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="9.2" font-weight="700" fill="{}" stroke="#ffffff" stroke-width="2.6" paint-order="stroke">{}</text>"##,
                lx.clamp(chart_x0 + 70.0, frame_x + frame_w - 75.0),
                (ly - 5.0).clamp(y_top_plot + 10.0, y_bot_plot - 4.0),
                act.color_hex,
                xml_escape(&tag_lbl)
            ));
            out.push("</g>".to_string());
        }

        // Draw safety step-distance callouts
        let act_map: HashMap<usize, _> = st.activities.iter().map(|a| (a.seq, a)).collect();
        for chk in &st.step_checks {
            if let (Some(fa), Some(ba)) = (act_map.get(&chk.front_seq), act_map.get(&chk.back_seq)) {
                let pos_at = |a: &crate::cpm::SpacetimeActivityLine, d: i32| -> f64 {
                    let r = ((d - a.es) as f64 / ((a.ef - a.es).max(1) as f64)).clamp(0.0, 1.0);
                    a.station_start_m + (a.station_end_m - a.station_start_m) * r
                };
                let fx = x_st(pos_at(fa, chk.min_gap_day));
                let bx = x_st(pos_at(ba, chk.min_gap_day));
                let cy_step = y_tm(chk.min_gap_day as f64);
                let c_hex = if chk.is_collision {
                    "#dc2626"
                } else if chk.is_tight_warning {
                    "#d97706"
                } else {
                    "#0f766e"
                };
                out.push(format!(
                    r##"<line class="spacetime-step" x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="1.3" stroke-dasharray="3,2"/>"##,
                    bx, cy_step, fx, cy_step, c_hex
                ));
                let badge = if chk.is_collision {
                    format!("追尾越界 {}m!", fmt_g(chk.min_gap_m.abs()))
                } else {
                    format!("↔步距 {}m", fmt_g(chk.min_gap_m))
                };
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="8.6" font-weight="700" fill="{}" stroke="#ffffff" stroke-width="2.2" paint-order="stroke">{}</text>"##,
                    (fx + bx) * 0.5,
                    cy_step - 3.5,
                    c_hex,
                    xml_escape(&badge)
                ));
            }
        }

        cur_y += station_hdr_h + body_h;
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f8fafc" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w, step_bar_h
        ));
        let step_txt = if st.step_checks.is_empty() {
            "时空步距校核：各工序分段顺序推进，无同区间交叉追尾冲突。".to_string()
        } else {
            let summary_parts: Vec<String> = st
                .step_checks
                .iter()
                .take(3)
                .map(|c| c.note.clone())
                .collect();
            format!("时空步距安全校核：{}", summary_parts.join(" ｜ "))
        };
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.0" font-weight="600" fill="#0f172a">{}</text>"##,
            frame_x + 12.0,
            cur_y + 22.0,
            xml_escape(&step_txt)
        ));
        cur_y += step_bar_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x, cur_y, frame_x + frame_w, cur_y
        ));
    }

    // SECTION 3E: CROSS-DOMAIN STAGE ROADMAP & ROLE SWIMLANE VIEW (`角色泳道路线图`)
    if include_roadmap {
        let prof = crate::domain_profiles::get_domain_profile(&sched.meta.domain);
        draw_2tier_ruler(
            &mut out,
            frame_x,
            chart_x0,
            chart_w,
            cur_y,
            ruler_row_h,
            px_per_day,
            &top_spans,
            &bot_cells,
            &top_unit,
            &bot_unit,
            false,
            false,
        );
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f8fafc" stroke="#000000" stroke-width="0.9"/>"##,
            frame_x, cur_y, left_w, ruler_h
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="11" font-weight="700" fill="#0f172a">{}</text>"##,
            frame_x + left_w * 0.5,
            cur_y + 21.5,
            xml_escape(prof.role_label)
        ));
        cur_y += ruler_h;

        // Milestone ribbon row
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#fffbeb" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w, roadmap_ms_h
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.8"/>"##,
            chart_x0,
            cur_y,
            chart_x0,
            cur_y + roadmap_ms_h
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10.5" font-weight="700" fill="#92400e">◆ 核心里程碑节点</text>"##,
            frame_x + left_w * 0.5,
            cur_y + 26.0
        ));
        let ms_tasks: Vec<&crate::cpm::ComputedTask> =
            sched.tasks.iter().filter(|t| t.milestone).collect();
        for (mi, mt) in ms_tasks.iter().enumerate() {
            let mx = x_at(mt.es as f64);
            let my = cur_y + if mi % 2 == 0 { 16.0 } else { 29.0 };
            let mc = if mt.is_critical { "#dc2626" } else { "#b45309" };
            out.push(format!(
                r##"<polygon class="roadmap-milestone" points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="{}"/>"##,
                mx,
                my - 5.5,
                mx + 5.5,
                my,
                mx,
                my + 5.5,
                mx - 5.5,
                my,
                mc
            ));
            let clean_mn = mt
                .name
                .replace("（里程碑）", "")
                .replace("(里程碑)", "");
            let lbl = format!("{} ({})", slice_chars(&clean_mn, 11), &mt.start_date[5..]);
            let right_space = (frame_x + frame_w) - mx;
            if right_space < 135.0 {
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.2" font-weight="700" fill="{}">{}</text>"##,
                    mx - 8.0,
                    my + 3.4,
                    mc,
                    xml_escape(&lbl)
                ));
            } else {
                out.push(format!(
                    r##"<text x="{:.1}" y="{:.1}" font-size="9.2" font-weight="700" fill="{}">{}</text>"##,
                    mx + 8.0,
                    my + 3.4,
                    mc,
                    xml_escape(&lbl)
                ));
            }
        }
        cur_y += roadmap_ms_h;

        let palette = [
            ("#eff6ff", "#1d4ed8"),
            ("#ecfdf5", "#047857"),
            ("#f5f3ff", "#6d28d9"),
            ("#fff7ed", "#c2410c"),
            ("#ecfeff", "#0e7490"),
            ("#fdf2f8", "#be185d"),
            ("#f8fafc", "#334155"),
        ];
        for (li, (r_name, pd, pm, pk, trks, placed)) in roadmap_lanes.iter().enumerate() {
            let lh = (*trks as f64) * roadmap_sub_h + 14.0;
            let (bg_tint, accent) = palette[li % palette.len()];
            let lane_fill = if li % 2 == 0 { "#ffffff" } else { "#f8fafc" };
            out.push(format!(
                r##"<rect class="roadmap-swimlane" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}" stroke="#cbd5e1" stroke-width="0.7"/>"##,
                frame_x, cur_y, frame_w, lh, lane_fill
            ));
            out.push(format!(
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{}" stroke="#94a3b8" stroke-width="0.8"/>"##,
                frame_x, cur_y, left_w, lh, bg_tint
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10.8" font-weight="700" fill="{}">{}</text>"##,
                frame_x + left_w * 0.5,
                cur_y + lh * 0.5 - 3.0,
                accent,
                xml_escape(&slice_chars(r_name, 12))
            ));
            let sub_meta = format!("峰值{}人 · {}人天({}人月)", pk, pd, fmt_g(*pm));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="8.8" fill="#475569">{}</text>"##,
                frame_x + left_w * 0.5,
                cur_y + lh * 0.5 + 11.5,
                xml_escape(&sub_meta)
            ));

            // Monthly vertical grid lines inside lane
            for mb in &sched.intensity_months {
                let gx = x_at(mb.start_offset as f64);
                out.push(format!(
                    r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#e2e8f0" stroke-width="0.7" stroke-dasharray="3,3"/>"##,
                    gx,
                    cur_y,
                    gx,
                    cur_y + lh
                ));
            }

            for &(t_seq, trk) in placed {
                let ct = &sched.tasks[t_seq - 1];
                let bx = x_at(ct.es as f64);
                let bw = ((ct.ef - ct.es).max(1) as f64 * px_per_day).max(18.0);
                let by = cur_y + 7.0 + (trk as f64) * roadmap_sub_h;
                let bh = 24.0;
                let border_c = if ct.is_critical { "#dc2626" } else { accent };
                let card_fill = if ct.is_critical { "#fef2f2" } else { bg_tint };
                let op = op_of(ct.seq);
                out.push(format!(
                    r##"<g class="roadmap-card svg-task-hit" data-task-seq="{}" opacity="{:.2}">"##,
                    ct.seq, op
                ));
                let fte_val = ct.effective_registered_fte();
                out.push(format!(
                    "<title>[{}] {}｜{}｜{}~{} ({}d)｜投入{}人</title>",
                    ct.seq,
                    xml_escape(&ct.name),
                    xml_escape(r_name),
                    ct.start_date,
                    ct.end_date,
                    ct.duration,
                    fmt_g(fte_val)
                ));
                out.push(format!(
                    r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="5" fill="{}" stroke="{}" stroke-width="{}"/>"##,
                    bx,
                    by,
                    bw,
                    bh,
                    card_fill,
                    border_c,
                    if ct.is_critical { "1.8" } else { "1.2" }
                ));
                let badge = if fte_val > 0.0 {
                    format!(" ({}d·{}人)", ct.duration, fmt_g(fte_val))
                } else {
                    format!(" ({}d)", ct.duration)
                };
                let px_of = |s: &str| -> f64 {
                    s.chars().map(|c| if c.is_ascii() { 5.7 } else { 9.8 }).sum()
                };
                let trim_clean = |s: &str, budget_px: f64| -> String {
                    if px_of(s) <= budget_px {
                        return s.to_string();
                    }
                    let mut acc = String::new();
                    let mut w = 0.0;
                    for ch in s.chars() {
                        let cw = if ch.is_ascii() { 5.7 } else { 9.8 };
                        if w + cw + 9.8 > budget_px {
                            break;
                        }
                        acc.push(ch);
                        w += cw;
                    }
                    // Strip trailing unmatched opening parenthesis/bracket or punctuation so half-brackets like `(RA` never appear
                    if let Some(open_idx) = acc.rfind(['(', '（', '[', '【']) {
                        let tail = &acc[open_idx..];
                        if !tail.contains([')', '）', ']', '】']) {
                            acc.truncate(open_idx);
                        }
                    }
                    let cleaned = acc.trim_end_matches(['、', '，', ',', '·', '-', ' ']);
                    if cleaned.is_empty() {
                        format!("{}…", slice_chars(s, 2))
                    } else {
                        format!("{}…", cleaned)
                    }
                };
                let avail_px = bw - 12.0;
                let badge_px = px_of(&badge);
                if avail_px >= badge_px + 34.0 {
                    let head = trim_clean(&ct.name, avail_px - badge_px);
                    let card_txt = format!("{}{}", head, badge);
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" font-size="9.4" font-weight="700" fill="#0f172a">{}</text>"##,
                        bx + 6.0,
                        by + 15.5,
                        xml_escape(&card_txt)
                    ));
                } else if bw >= 62.0 {
                    let head = trim_clean(&ct.name, avail_px);
                    out.push(format!(
                        r##"<text x="{:.1}" y="{:.1}" font-size="9.2" font-weight="700" fill="#0f172a">{}</text>"##,
                        bx + 6.0,
                        by + 15.5,
                        xml_escape(&head)
                    ));
                } else {
                    let right_room = (frame_x + frame_w) - (bx + bw);
                    let short_t = trim_clean(&ct.name, 96.0);
                    if right_room >= 98.0 {
                        out.push(format!(
                            r##"<text x="{:.1}" y="{:.1}" font-size="9.0" font-weight="600" fill="#0f172a">{}</text>"##,
                            bx + bw + 5.0,
                            by + 15.5,
                            xml_escape(&short_t)
                        ));
                    } else {
                        out.push(format!(
                            r##"<text x="{:.1}" y="{:.1}" text-anchor="end" font-size="9.0" font-weight="600" fill="#0f172a">{}</text>"##,
                            bx - 5.0,
                            by + 15.5,
                            xml_escape(&short_t)
                        ));
                    }
                }
                out.push("</g>".to_string());
            }
            cur_y += lh;
        }

        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#f1f5f9" stroke="#000000" stroke-width="0.8"/>"##,
            frame_x, cur_y, frame_w, roadmap_sum_h
        ));
        let sum_line = format!(
            "人力与工时总览：共 {} 个{}协同推进 ｜ 累计投入 {} 人天（折合 {} 人月）｜ 全周期最高并发 {} 人（峰值日 {}）",
            roadmap_lanes.len(),
            prof.role_label,
            sched.role_workloads.total_person_days,
            fmt_g(sched.role_workloads.total_person_months),
            sched.peak_registered_workers,
            sched.peak_worker_date
        );
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.0" font-weight="700" fill="#0f172a">{}</text>"##,
            frame_x + 12.0,
            cur_y + 21.0,
            xml_escape(&sum_line)
        ));
        cur_y += roadmap_sum_h;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0"/>"##,
            frame_x, cur_y, frame_x + frame_w, cur_y
        ));
    }

    // SECTION 4: AUTHENTIC ENGINEERING FOOTER
    if footer_h <= 30.0 {
        let cy_f = cur_y + 18.0;
        let lx0 = frame_x + 24.0;
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="26" height="8" fill="#ff0000"/>"##,
            lx0,
            cy_f - 8.5
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.5" fill="#000000">关键线路</text>"##,
            lx0 + 32.0,
            cy_f - 1.0
        ));
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="26" height="8" fill="#0000ff"/>"##,
            lx0 + 96.0,
            cy_f - 8.5
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.5" fill="#000000">非关键线路</text>"##,
            lx0 + 128.0,
            cy_f - 1.0
        ));
        out.push(format!(
            r##"<rect x="{:.1}" y="{:.1}" width="26" height="3" fill="#000000"/>"##,
            lx0 + 202.0,
            cy_f - 6.5
        ));
        out.push(format!(
            r##"<polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#000000"/>"##,
            lx0 + 202.0,
            cy_f - 6.5,
            lx0 + 206.0,
            cy_f - 6.5,
            lx0 + 202.0,
            cy_f - 1.0
        ));
        out.push(format!(
            r##"<polygon points="{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}" fill="#000000"/>"##,
            lx0 + 228.0,
            cy_f - 6.5,
            lx0 + 224.0,
            cy_f - 6.5,
            lx0 + 228.0,
            cy_f - 1.0
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.5" fill="#000000">{}</text>"##,
            lx0 + 235.0,
            cy_f - 1.0,
            if sched.meta.domain == "construction" { "分部汇总" } else { "阶段汇总" }
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="10.5" fill="#000000">第 1 页</text>"##,
            frame_x + frame_w * 0.5,
            cy_f - 1.0
        ));
    } else {
        let leg_box_w = 138.0;
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.9"/>"##,
            frame_x + leg_box_w,
            cur_y,
            frame_x + leg_box_w,
            cur_y + footer_h
        ));
        let lx = frame_x + 10.0;
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">关键工作</text>"##,
            lx,
            cur_y + 15.0
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#ff0000" stroke-width="1.8" marker-end="url(#arrRed)"/>"##,
            lx + 48.0,
            cur_y + 11.5,
            lx + 112.0,
            cur_y + 11.5
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">一般工作</text>"##,
            lx,
            cur_y + 29.0
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.2" marker-end="url(#arrBlk)"/>"##,
            lx + 48.0,
            cur_y + 25.5,
            lx + 112.0,
            cur_y + 25.5
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">虚工作</text>"##,
            lx,
            cur_y + 43.0
        ));
        out.push(format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="1.0" stroke-dasharray="4,2.5" marker-end="url(#arrBlk)"/>"##,
            lx + 48.0,
            cur_y + 39.5,
            lx + 112.0,
            cur_y + 39.5
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">时差</text>"##,
            lx,
            cur_y + 54.5
        ));
        out.push(format!(
            r##"<path d="{}" fill="none" stroke="#000000" stroke-width="1.0"/>"##,
            wave_path(lx + 48.0, lx + 114.0, cur_y + 51.5, 2.0, 5.5)
        ));

        let nx = frame_x + leg_box_w + 12.0;
        let stamp_w = 290.0;
        let sx0 = frame_x + frame_w - stamp_w;
        let has_stamp = sx0 > nx + 620.0;
        let avail_notes_px = (if has_stamp { sx0 } else { frame_x + frame_w }) - (nx + 42.0);
        let max_crit_chars = (((avail_notes_px / 10.6).floor() as isize) - 6).max(24) as usize;
        let raw_crit = sched.critical_path_names.join("→");
        let crit_chain = if raw_crit.is_empty() {
            "详见图中红线所示".to_string()
        } else {
            truncate_ellipsis_minus1(&raw_crit, max_crit_chars)
        };

        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10.5" font-weight="700" fill="#000000">说明：</text>"##,
            nx,
            cur_y + 15.0
        ));
        let is_const_dom = sched.meta.domain == "construction";
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">（1）{}计划开始日期为 {}，计划完成日期为 {}，总周期 {} 日历天（净 {} 工作日）。</text>"##,
            nx + 36.0,
            cur_y + 15.0,
            if is_const_dom { "本工程" } else { "本项目" },
            sched.start_date,
            sched.end_date,
            sched.total_calendar_days,
            sched.total_work_days
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">（2）关键线路：{}。</text>"##,
            nx + 36.0,
            cur_y + 32.5,
            xml_escape(&crit_chain)
        ));
        out.push(format!(
            r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">{}</text>"##,
            nx + 36.0,
            cur_y + 49.5,
            if is_const_dom {
                "（3）本图依据 JGJ/T 121《工程网络计划技术规程》编制；箭线上方为工序名称，下方为工期(d)，波形线括号内为自由时差(d)。"
            } else {
                "（3）本图由 OpenZebra 确定性关键路径(CPM)与角色人力负荷引擎自动排算；红线表示零时差关键路径，波形线表示自由浮动时差(d)。"
            }
        ));

        if has_stamp {
            let today_iso = Local::now().format("%Y-%m-%d").to_string();
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.9"/>"##,
                sx0,
                cur_y,
                sx0,
                cur_y + footer_h
            ));
            out.push(format!(
                r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#000000" stroke-width="0.8"/>"##,
                sx0,
                cur_y + footer_h * 0.5,
                frame_x + frame_w,
                cur_y + footer_h * 0.5
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">编制：{}    审核：{}    批准：{}</text>"##,
                sx0 + 10.0,
                cur_y + 19.0,
                xml_escape(&sched.meta.author),
                xml_escape(&sched.meta.reviewer),
                xml_escape(&sched.meta.approver)
            ));
            out.push(format!(
                r##"<text x="{:.1}" y="{:.1}" font-size="10" fill="#000000">{}：{}    日期：{}</text>"##,
                sx0 + 10.0,
                cur_y + 47.0,
                if is_const_dom { "图号" } else { "编号" },
                xml_escape(&sched.meta.drawing_no),
                today_iso
            ));
        }
    }

    out.push("</svg>".to_string());
    out.join("\n")
}

fn shared_fontdb() -> &'static (Arc<usvg::fontdb::Database>, String) {
    static FONT_STATE: OnceLock<(Arc<usvg::fontdb::Database>, String)> = OnceLock::new();
    FONT_STATE.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();

        let candidates = [
            "SimSun",
            "NSimSun",
            "Songti SC",
            "STSong",
            "Noto Serif CJK SC",
            "Source Han Serif SC",
            "Source Han Serif CN",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "Source Han Sans CN",
            "Microsoft YaHei",
            "PingFang SC",
            "WenQuanYi Micro Hei",
            "Droid Sans Fallback",
            "Arial Unicode MS",
        ];

        let mut available: HashSet<String> = HashSet::new();
        for face in db.faces() {
            for (fam, _) in &face.families {
                available.insert(fam.clone());
            }
        }

        let best = candidates
            .iter()
            .find(|&&c| available.contains(c))
            .copied()
            .unwrap_or("sans-serif")
            .to_string();

        db.set_serif_family(&best);
        db.set_sans_serif_family(&best);
        db.set_monospace_family(&best);
        (Arc::new(db), best)
    })
}

/// Pure-Rust in-memory SVG -> 300-DPI PNG rasterizer via `resvg` + `tiny-skia` (ZERO headless Chrome needed!).
pub fn export_svg_to_png(svg_content: &str, out_png: &Path, scale: f32) -> Result<PathBuf> {
    if let Some(parent) = out_png.parent() {
        fs::create_dir_all(parent)?;
    }

    let tree = parse_drawing(svg_content)?;

    let base_size = tree.size();
    let bw = base_size.width().max(1.0);
    let bh = base_size.height().max(1.0);
    let max_dim_scale = 8192.0_f32 / bw.max(bh);
    let max_area_scale = (48_000_000.0_f64 / ((bw as f64) * (bh as f64))).sqrt() as f32;
    let eff_scale = scale
        .clamp(0.5, 4.0)
        .min(max_dim_scale)
        .min(max_area_scale)
        .max(0.35);
    let target_w = ((bw * eff_scale).ceil() as u32).max(1);
    let target_h = ((bh * eff_scale).ceil() as u32).max(1);

    let mut pixmap = tiny_skia::Pixmap::new(target_w, target_h)
        .ok_or_else(|| anyhow!("创建 {}x{} PNG 画布失败", target_w, target_h))?;
    pixmap.fill(tiny_skia::Color::WHITE);

    let ts = tiny_skia::Transform::from_scale(eff_scale, eff_scale);
    resvg::render(&tree, ts, &mut pixmap.as_mut());

    pixmap
        .save_png(out_png)
        .map_err(|e| anyhow!("写入 PNG 文件失败 ({}): {}", out_png.display(), e))?;
    Ok(out_png.to_path_buf())
}

fn parse_drawing(svg: &str) -> Result<usvg::Tree> {
    let (fontdb, family) = shared_fontdb();
    Ok(usvg::Tree::from_str(
        svg,
        &usvg::Options {
            font_family: family.clone(),
            fontdb: Arc::clone(fontdb),
            ..Default::default()
        },
    )?)
}

/// Fit an OpenZebra drawing within an 8 mm border, in PDF points.
pub fn export_pdf(svg: &str, output: &Path, paper: &str) -> Result<()> {
    let (w, h) = match paper {
        "A0" => (1189., 841.),
        "A1" => (841., 594.),
        "A2" => (594., 420.),
        "A3" => (420., 297.),
        "A4" => (297., 210.),
        _ => return Err(anyhow!("未知图幅 {paper}")),
    };
    let size = parse_drawing(svg)?.size();
    let (sw, sh) = (size.width(), size.height());
    let k = ((w - 16.) / sw).min((h - 16.) / sh);
    let x = (w - sw * k) / 2.;
    let y = (h - sh * k) / 2.;
    let start = svg.find("<svg").ok_or_else(|| anyhow!("缺少 SVG 图纸"))?;
    let sheet = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}"><g transform="translate({x} {y}) scale({k})">{}</g></svg>"#,
        &svg[start..]
    );
    let bytes = svg2pdf::to_pdf(
        &parse_drawing(&sheet)?,
        Default::default(),
        svg2pdf::PageOptions { dpi: 96. },
    )
    .map_err(|e| anyhow!("PDF 转换失败 {e:?}"))?;
    if let Some(dir) = output.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(output, bytes)?;
    Ok(())
}
