//! Bridge to Formal Construction Organization Design / Special Construction Plan (专项施工方案第3章).

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::cpm::ComputedSchedule;
use crate::util::fmt_g;

pub fn generate_construction_plan_ch3_markdown(sched: &ComputedSchedule) -> String {
    let crit_str = if sched.critical_path_names.is_empty() {
        "主体控制线路".to_string()
    } else {
        sched.critical_path_names.join(" → ")
    };
    let parallel_crit_clause = if sched.critical_path_count > 1 {
        format!("（存在并列关键控制线路共{}条）", sched.critical_path_count)
    } else {
        String::new()
    };
    let has_two_shift = sched.tasks.iter().any(|t| !t.is_summary && t.shifts >= 2);
    let shift_clause = if sched.peak_single_shift_workers > 0 {
        if has_two_shift {
            format!(
                "现场关键控制性工序实行白夜两班制作业，全周期单班作业面最高同时作业人数为{}人（出现在{}），白夜两班制施工作业班组在册配置总人数峰值为{}人，日均单班作业人数为{:.1}人。",
                sched.peak_single_shift_workers,
                sched.peak_worker_date,
                sched.peak_registered_workers,
                sched.avg_single_shift_workers
            )
        } else {
            format!(
                "现场施工作业全周期高峰同时作业人数为{}人（出现在{}），日均作业人数为{:.1}人。",
                sched.peak_single_shift_workers,
                sched.peak_worker_date,
                sched.avg_single_shift_workers
            )
        }
    } else {
        String::new()
    };

    let mut lines = vec![
        "## 3.1 施工进度计划".to_string(),
        String::new(),
        format!(
            "本工程《{}》计划开工日期为{}，计划完工日期为{}，计划总日历工期为{}d（有效施工作业天数为{}d）。经关键路径法（CPM）与双代号时标网络图拓扑核算，本工程关键控制线路{}为：{}。{}各分部分项工序排期与逻辑搭接详见表3.1-1及附图《施工进度计划横道图及双代号时标网络图》。",
            sched.meta.project_name,
            sched.start_date,
            sched.end_date,
            sched.total_calendar_days,
            sched.total_work_days,
            parallel_crit_clause,
            crit_str,
            shift_clause
        ),
        String::new(),
        "**表3.1-1 施工计划工期表**".to_string(),
        String::new(),
        "| 序号 | 施工部位（或工序名称） | 工程量/进尺 | 计划开始时间 | 计划完成时间 | 工期（d） | 备注 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];

    for t in &sched.tasks {
        let qty_cell = if t.quantity.is_empty() {
            "/"
        } else {
            t.quantity.as_str()
        };
        let pred_desc = if !t.links.is_empty() {
            format!(
                "紧前：{}",
                t.links
                    .iter()
                    .map(|l| l.format_code())
                    .collect::<Vec<_>>()
                    .join("、")
            )
        } else if !t.is_summary {
            "起始工序".to_string()
        } else {
            "分部汇总".to_string()
        };
        let crit_tag = if t.is_critical && !t.is_summary {
            "关键工序"
        } else if t.milestone {
            "里程碑节点"
        } else {
            ""
        };
        let mut note_parts = Vec::new();
        if !crit_tag.is_empty() {
            note_parts.push(crit_tag.to_string());
        }
        if !pred_desc.is_empty() {
            note_parts.push(pred_desc);
        }
        if !t.equipment.is_empty() {
            note_parts.push(t.equipment.clone());
        }
        if !t.note.is_empty() {
            note_parts.push(t.note.clone());
        }
        let note_cell = if note_parts.is_empty() {
            "/".to_string()
        } else {
            note_parts.join("；")
        };
        let dur_cell = if t.milestone {
            "0（节点）".to_string()
        } else {
            t.calendar_days.to_string()
        };
        let name_cell = t.name.replace('|', "｜").replace('`', "");
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            t.seq, name_cell, qty_cell, t.start_date, t.end_date, dur_cell, note_cell
        ));
    }

    lines.push(String::new());
    lines.push("注：表中各工序持续时间已按现场投入并联机械台班真实循环工效核算闭合，关键线路工序实行日巡查与前锋线周纠偏动态管控。".to_string());
    lines.push(String::new());

    if !sched.intensity_series.is_empty() && !sched.intensity_months.is_empty() {
        lines.push("## 3.2 主要工程量月度施工强度与高峰机械产能校核".to_string());
        lines.push(String::new());
        let peak_summaries: Vec<String> = sched
            .intensity_series
            .iter()
            .take(4)
            .map(|s| {
                format!(
                    "{}总量为{}{}，高峰月出现在{}（月高峰强度{}{}，{}）",
                    s.label,
                    fmt_g(s.total_qty),
                    s.unit,
                    s.peak_month,
                    fmt_g(s.peak_value),
                    s.unit,
                    s.equipment_sizing_hint
                )
            })
            .collect();
        lines.push(format!(
            "依据各分项工序有效作业日历按月精准分摊叠加，本工程{}。各维度月度施工强度分解与拌合站/主力机械配置校核详见表3.2-1及附图《主要工程量月度施工强度分布图》。",
            peak_summaries.join("；")
        ));
        lines.push(String::new());
        lines.push("**表3.2-1 主要工程量月度施工强度及高峰产能配置表**".to_string());
        lines.push(String::new());

        let mut hdr = vec![
            "强度维度".to_string(),
            "单位".to_string(),
            "总工程量".to_string(),
            "高峰月".to_string(),
            "高峰强度".to_string(),
        ];
        for m in &sched.intensity_months {
            hdr.push(m.month.clone());
        }
        hdr.push("高峰产能与设备配置校核".to_string());
        let sep: Vec<String> = (0..hdr.len()).map(|_| "---".to_string()).collect();
        lines.push(format!("| {} |", hdr.join(" | ")));
        lines.push(format!("| {} |", sep.join(" | ")));

        for s in &sched.intensity_series {
            let mut row = vec![
                s.label.replace('|', "｜").replace('`', ""),
                s.unit.replace('|', "｜").replace('`', ""),
                fmt_g(s.total_qty),
                s.peak_month.clone(),
                fmt_g(s.peak_value),
            ];
            for &mv in &s.monthly_values {
                row.push(if mv <= 0.0 {
                    "0".to_string()
                } else {
                    fmt_g(mv)
                });
            }
            row.push(s.equipment_sizing_hint.replace('|', "｜").replace('`', ""));
            lines.push(format!("| {} |", row.join(" | ")));
        }
        lines.push(String::new());
    }

    lines.join("\n")
}

pub fn build_resource_bus_payload(sched: &ComputedSchedule) -> Value {
    let equip_list: Vec<String> = sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary && !t.equipment.is_empty())
        .map(|t| t.equipment.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let avg_rounded = (sched.avg_single_shift_workers * 10.0).round_ties_even() / 10.0;
    json!({
        "project_name": sched.meta.project_name,
        "start_date": sched.start_date,
        "end_date": sched.end_date,
        "total_work_days": sched.total_work_days,
        "total_calendar_days": sched.total_calendar_days,
        "critical_path": sched.critical_path_names,
        "critical_path_count": sched.critical_path_count,
        "peak_single_shift_workers": sched.peak_single_shift_workers,
        "peak_two_shift_registered_workers": sched.peak_registered_workers,
        "average_single_shift_workers": avg_rounded,
        "peak_worker_date": sched.peak_worker_date,
        "primary_equipment_tags": equip_list,
        "monthly_intensity": {
            "months": sched.intensity_months,
            "series": sched.intensity_series,
        },
    })
}
