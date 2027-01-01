//! Real-World Practitioner Pain-Point Solvers across all 5 Parallel Domains + Open-Source Interoperability:
//! - Cross-Domain Ecosystem: Bidirectional `Mermaid Gantt` parser/exporter, `.ics` iCalendar milestone feed,
//!   and `Jira / Feishu / Zentao` agile tracker CSV exporter.
//! - Domain 1 (`construction`): Winter/Rainy Seasonal Efficiency Derating + Time Impact Analysis (TIA) Construction Claim Calculator.
//! - Domain 2 (`software`): PERT 3-Point Estimation (`P50` & `P85` + Focus Factor + QA Buffer) & Bi-Weekly Sprint Role Capacity Planner.
//! - Domain 3 (`integration`): Bidding `★` Redline Zero-Disqualification Auditor, 1-Click Blind-Bid (`暗标`) Anonymizer & Cert/Social-Security Matrix.
//! - Domain 4 (`research`): NSFC Grant Annual Person-Month (`<=12m/yr` & PI floor) Auditor & Target-Linked Budget Justification Generator.
//! - Domain 5 (`general`): BOM/Material Kitting Readiness Lock-Date Gate, What-If Rush Order (`紧急插单`) Impact Simulator & `T-N` Countdown Sheet.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use anyhow::{bail, Result};
use chrono::Duration;
use regex::Regex;
use serde_json::{json, Value};

use crate::cpm::{compute_schedule, ComputedSchedule, EngineeringCalendar};
use crate::domain_profiles::{get_domain_profile, infer_task_role, normalize_domain};
use crate::models::{HolidayRange, ProjectMeta, ScheduleProject, ScheduleTask};
use crate::util::{fmt_g, parse_date};

/* =========================================================================
   0. CROSS-DOMAIN OPEN-SOURCE INTEROPERABILITY (Mermaid Gantt / ICS / CSV)
   ========================================================================= */

/// Export any computed schedule into ready-to-paste `Mermaid gantt` syntax for GitHub / Feishu / Notion / Obsidian,
/// carrying lossless `%%` metadata comments for domain, role/assignee & fractional FTE (`0.5`, `2`, etc.).
pub fn export_mermaid_gantt(sched: &ComputedSchedule) -> String {
    let clean_title = sched
        .meta
        .project_name
        .replace([':', ';', '\n', '#'], " ")
        .trim()
        .to_string();
    let dom = normalize_domain(&sched.meta.domain);
    let mut lines = vec![
        "gantt".to_string(),
        format!("    title {}", clean_title),
        format!("    %% open-zebra-domain: {}", dom),
        "    dateFormat YYYY-MM-DD".to_string(),
        "    axisFormat %m-%d".to_string(),
    ];
    if sched.meta.workweek_days == 5 {
        lines.push("    excludes weekends".to_string());
    } else if sched.meta.workweek_days == 6 {
        lines.push("    excludes sunday".to_string());
    }

    let mut has_section = false;
    for t in &sched.tasks {
        let safe_name = t
            .name
            .replace([':', ';', ',', '\n'], " ")
            .trim()
            .to_string();
        if t.is_summary {
            lines.push(format!("    section {}", safe_name));
            has_section = true;
            continue;
        }
        if !has_section {
            lines.push("    section 项目计划".to_string());
            has_section = true;
        }
        let fte = t.effective_registered_fte();
        if !t.role.is_empty() || fte > 0.0 {
            lines.push(format!(
                "    %% oz-meta: role={} | fte={}",
                t.role.replace(['|', '\n'], " ").trim(),
                fmt_g(fte)
            ));
        }
        let mut tags: Vec<&str> = Vec::new();
        if t.is_critical {
            tags.push("crit");
        }
        if t.milestone {
            tags.push("milestone");
        } else if t.progress_pct >= 100.0 {
            tags.push("done");
        } else if t.progress_pct > 0.0 {
            tags.push("active");
        }
        let tag_prefix = if tags.is_empty() {
            String::new()
        } else {
            format!("{}, ", tags.join(", "))
        };
        let fs_preds: Vec<String> = t
            .links
            .iter()
            .filter(|l| l.rel == "FS" && l.lag == 0)
            .map(|l| format!("t{}", l.target_seq))
            .collect();
        let start_expr = if !fs_preds.is_empty() {
            format!("after {}", fs_preds.join(" "))
        } else {
            t.start_date.clone()
        };
        let dur_expr = if t.milestone {
            "0d".to_string()
        } else {
            format!("{}d", t.duration.max(1))
        };
        lines.push(format!(
            "    {} :{}t{}, {}, {}",
            safe_name, tag_prefix, t.seq, start_expr, dur_expr
        ));
    }
    lines.join("\n")
}

/// Parse a `Mermaid gantt` block back into a full `ScheduleProject` with WBS sections, dependencies, milestones, roles, fractional FTE & workweek!
pub fn import_mermaid_gantt(raw: &str) -> Result<ScheduleProject> {
    let mut title = "Mermaid 导入项目排期计划".to_string();
    let mut workweek_days = 0i32;
    let mut explicit_domain = String::new();
    let mut tasks: Vec<ScheduleTask> = Vec::new();
    let mut id_to_seq: HashMap<String, usize> = HashMap::new();
    let mut pending_after: Vec<(usize, Vec<String>)> = Vec::new();
    let mut earliest_start: Option<String> = None;
    let mut in_section = false;
    let mut next_role = String::new();
    let mut next_fte: Option<f64> = None;

    static RE_DATE: OnceLock<Regex> = OnceLock::new();
    static RE_DUR: OnceLock<Regex> = OnceLock::new();
    static RE_INLINE_META: OnceLock<Regex> = OnceLock::new();
    let re_date = RE_DATE.get_or_init(|| Regex::new(r"^\d{4}-\d{1,2}-\d{1,2}$").unwrap());
    let re_dur = RE_DUR.get_or_init(|| Regex::new(r"(?i)^(\d+)\s*([dwmh]?)$").unwrap());
    let re_inline = RE_INLINE_META.get_or_init(|| {
        Regex::new(r"^(.*?)\s*[\[【@]([^\]】·|]+?)(?:[·|\s]+(\d+(?:\.\d+)?)\s*(?:人|FTE|fte))?[\]】]?\s*$").unwrap()
    });

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("```") {
            continue;
        }
        if let Some(comment) = line.strip_prefix("%%") {
            let c = comment.trim();
            if let Some(dom_rest) = c.strip_prefix("open-zebra-domain:") {
                explicit_domain = normalize_domain(dom_rest.trim()).to_string();
            } else if let Some(meta_rest) = c.strip_prefix("oz-meta:") {
                for part in meta_rest.split('|') {
                    let p = part.trim();
                    if let Some(rv) = p.strip_prefix("role=") {
                        next_role = rv.trim().to_string();
                    } else if let Some(fv) = p.strip_prefix("fte=") {
                        if let Ok(f) = fv.trim().parse::<f64>() {
                            next_fte = Some(f.max(0.0));
                        }
                    }
                }
            }
            continue;
        }
        if line.eq_ignore_ascii_case("gantt")
            || line.to_ascii_lowercase().starts_with("dateformat ")
            || line.to_ascii_lowercase().starts_with("axisformat ")
            || line.to_ascii_lowercase().starts_with("tickinterval ")
            || line.to_ascii_lowercase().starts_with("todaymarker ")
        {
            continue;
        }
        let low = line.to_ascii_lowercase();
        if low.starts_with("title ") {
            let t = line[6..].trim();
            if !t.is_empty() {
                title = t.to_string();
            }
            continue;
        }
        if low.starts_with("excludes ") {
            if low.contains("weekend") {
                workweek_days = 5;
            } else if low.contains("sunday") {
                workweek_days = 6;
            }
            continue;
        }
        if low.starts_with("section ") {
            let sec_name = line[8..].trim();
            if !sec_name.is_empty() {
                let seq = tasks.len() + 1;
                tasks.push(ScheduleTask {
                    seq,
                    name: sec_name.to_string(),
                    level: 1,
                    duration: 0,
                    ..ScheduleTask::default()
                });
                in_section = true;
                next_role.clear();
                next_fte = None;
            }
            continue;
        }
        let Some((name_part, spec_part)) = line.split_once(':') else {
            continue;
        };
        let mut task_name = name_part.trim().to_string();
        if task_name.is_empty() {
            continue;
        }
        // Support optional inline `[后端架构·0.5人]` or `@张三` suffix in hand-authored Mermaid files
        if next_role.is_empty() && (task_name.ends_with(']') || task_name.ends_with('】') || task_name.contains('@')) {
            if let Some(caps) = re_inline.captures(&task_name.clone()) {
                let base_nm = caps[1].trim();
                let r_cand = caps[2].trim();
                if !base_nm.is_empty() && !r_cand.is_empty() {
                    task_name = base_nm.to_string();
                    next_role = r_cand.to_string();
                    if let Some(fm) = caps.get(3).and_then(|m| m.as_str().parse::<f64>().ok()) {
                        next_fte = Some(fm);
                    }
                }
            }
        }
        let tokens: Vec<&str> = spec_part.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        let mut is_ms = false;
        let mut pct = 0.0;
        let mut rest: Vec<&str> = Vec::new();
        for tok in tokens {
            match tok.to_ascii_lowercase().as_str() {
                "crit" => {}
                "milestone" => is_ms = true,
                "done" => pct = 100.0,
                "active" => pct = 50.0,
                _ => rest.push(tok),
            }
        }

        let mut task_id = String::new();
        let mut fixed_start = String::new();
        let mut after_ids: Vec<String> = Vec::new();
        let mut dur_days = 5i32;
        let eff_ww_tmp = if workweek_days > 0 { workweek_days } else { 5 };

        for tok in &rest {
            let t_low = tok.to_ascii_lowercase();
            if let Some(after_rest) = t_low.strip_prefix("after ") {
                let orig_after = &tok[6..];
                for aid in orig_after.split_whitespace() {
                    if !aid.trim().is_empty() {
                        after_ids.push(aid.trim().to_string());
                    }
                }
                let _ = after_rest;
            } else if re_date.is_match(tok) {
                if fixed_start.is_empty() {
                    let iso = parse_date(tok, None).format("%Y-%m-%d").to_string();
                    if earliest_start.as_ref().map(|cur| iso < *cur).unwrap_or(true) {
                        earliest_start = Some(iso.clone());
                    }
                    fixed_start = iso;
                } else {
                    let d1 = parse_date(&fixed_start, None);
                    let d2 = parse_date(tok, Some(d1));
                    dur_days = ((d2 - d1).num_days() as i32 + 1).max(1);
                }
            } else if let Some(caps) = re_dur.captures(tok) {
                let n = caps[1].parse::<i32>().unwrap_or(1);
                let u = caps.get(2).map(|m| m.as_str().to_ascii_lowercase()).unwrap_or_default();
                dur_days = match u.as_str() {
                    "w" => (n * eff_ww_tmp).max(1),
                    "m" => (n * 22).max(1),
                    "h" => ((n as f64 / 8.0).ceil() as i32).max(1),
                    _ => n.max(0),
                };
                if dur_days == 0 {
                    is_ms = true;
                }
            } else if task_id.is_empty() {
                task_id = (*tok).to_string();
            }
        }

        let seq = tasks.len() + 1;
        if !task_id.is_empty() {
            id_to_seq.insert(task_id, seq);
        }
        if !after_ids.is_empty() {
            pending_after.push((seq, after_ids));
        }
        let fte_val = if is_ms {
            0.0
        } else {
            next_fte.unwrap_or(2.0)
        };
        let wps_int = if fte_val <= 0.0 {
            0
        } else if fte_val < 1.0 {
            1
        } else {
            fte_val.round() as i32
        };
        tasks.push(ScheduleTask {
            seq,
            name: task_name,
            level: if in_section { 2 } else { 1 },
            duration: if is_ms { 0 } else { dur_days.max(1) },
            fixed_start,
            role: std::mem::take(&mut next_role),
            workers_per_shift: wps_int,
            workers_fte: fte_val,
            shifts: 1,
            progress_pct: pct,
            milestone: is_ms,
            ..ScheduleTask::default()
        });
        next_fte = None;
    }

    if tasks.iter().filter(|t| t.level >= 1).count() == 0 {
        bail!("未能在 Mermaid 文本中识别到有效甘特任务行（示例：`任务名 :t1, 2027-03-01, 5d`）");
    }

    let proj_start = earliest_start.unwrap_or_else(|| "2027-03-01".to_string());
    for (seq, aids) in pending_after {
        let mapped: Vec<String> = aids
            .iter()
            .filter_map(|id| id_to_seq.get(id).map(|sq| sq.to_string()))
            .collect();
        if !mapped.is_empty() {
            tasks[seq - 1].predecessors = mapped.join(", ");
            tasks[seq - 1].fixed_start.clear();
        }
    }
    for t in &mut tasks {
        if t.fixed_start == proj_start && t.predecessors.is_empty() {
            t.fixed_start.clear();
        }
    }

    let resolved_dom = if !explicit_domain.is_empty() {
        explicit_domain
    } else if workweek_days == 5 {
        "software".to_string()
    } else {
        "general".to_string()
    };
    let mut meta = ProjectMeta::for_domain(&resolved_dom);
    meta.project_name = title;
    meta.start_date = proj_start;
    if workweek_days > 0 {
        meta.workweek_days = workweek_days;
    }

    Ok(ScheduleProject { meta, tasks })
}

/// Generate the default domain-specific pain-point toolkit Markdown report for clean domain deliverable bundles.
pub fn generate_default_domain_toolkit_markdown(
    project: &ScheduleProject,
    sched: &ComputedSchedule,
) -> String {
    match normalize_domain(&sched.meta.domain) {
        "software" => {
            let mut clone_p = project.clone();
            analyze_and_calibrate_software_schedule(&mut clone_p, "medium", 0.80, 10, false)
                .get("report_markdown")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        }
        "integration" => audit_bidding_compliance_and_staffing(sched, 0, 15, false)
            .get("report_markdown")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        "research" => audit_research_grant_compliance(sched, 55.0, 30.0)
            .get("report_markdown")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        _ => {
            let mut clone_p = project.clone();
            simulate_rush_order_and_countdown(&mut clone_p, 7, "", 0, 2, "", 0, false)
                .get("report_markdown")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        }
    }
}

/// Export RFC 5545 `.ics` calendar file for milestones & critical deadlines (importable into Feishu / Outlook / Apple / Google Calendar).
pub fn export_icalendar_ics(sched: &ComputedSchedule, milestones_only: bool) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//OpenZebra//Project Schedule Engine//CN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        format!("X-WR-CALNAME:{}", sched.meta.project_name.replace('\n', " ")),
    ];
    let base_dt = parse_date(&sched.start_date, None);
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        if milestones_only && !t.milestone && !t.is_critical {
            continue;
        }
        let ds = parse_date(&t.start_date, Some(base_dt));
        let de = parse_date(&t.end_date, Some(ds)) + Duration::days(1);
        let prefix = if t.milestone {
            "◆里程碑"
        } else if t.is_critical {
            "★关键任务"
        } else {
            "任务"
        };
        let summary = format!("[{}] {}", prefix, t.name.replace(['\n', '\r'], " "));
        let desc = format!(
            "项目：{}｜WBS：{}｜负责岗位：{}｜工期：{}d｜投入人数：{}人",
            sched.meta.project_name.replace('\n', " "),
            t.wbs,
            if t.role.is_empty() { "—" } else { &t.role },
            t.duration,
            t.total_registered_workers
        );
        lines.extend([
            "BEGIN:VEVENT".to_string(),
            format!("UID:openzebra-{}-seq{}@openzebra.local", ds.format("%Y%m%d"), t.seq),
            format!("DTSTAMP:{}T000000Z", ds.format("%Y%m%d")),
            format!("DTSTART;VALUE=DATE:{}", ds.format("%Y%m%d")),
            format!("DTEND;VALUE=DATE:{}", de.format("%Y%m%d")),
            format!("SUMMARY:{}", summary),
            format!("DESCRIPTION:{}", desc),
            "END:VEVENT".to_string(),
        ]);
    }
    lines.push("END:VCALENDAR".to_string());
    lines.join("\r\n")
}

/// Export Jira / Feishu Projects / Zentao compatible Agile CSV with Sprint buckets, Story Points & Original Estimate Hours.
pub fn export_agile_tracker_csv(sched: &ComputedSchedule, sprint_work_days: i32) -> String {
    let sp_len = sprint_work_days.max(5);
    let esc = |s: &str| -> String {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut section_by_seq: HashMap<usize, String> = HashMap::new();
    let mut cur_sec = String::new();
    for t in &sched.tasks {
        if t.is_summary && t.level == 1 {
            cur_sec = t.name.clone();
        }
        section_by_seq.insert(t.seq, cur_sec.clone());
    }

    let mut out = vec![
        "Issue Type,WBS,Summary,Epic/Phase,Assignee Role,Sprint,Story Points,Original Estimate (h),Headcount,Person-Days,Start Date,Due Date,Predecessors,Priority".to_string()
    ];
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        let issue_type = if t.milestone { "Milestone" } else { "Story" };
        let sprint_no = (t.es.max(0) / sp_len) + 1;
        let sprint_lbl = format!("Sprint {}", sprint_no);
        let person_days = t.duration.max(0) * t.total_registered_workers.max(0);
        let story_pts = if t.milestone {
            0
        } else {
            ((person_days as f64) / 2.0).ceil().max(1.0) as i32
        };
        let est_hours = person_days * 8;
        let preds = t
            .links
            .iter()
            .map(|l| l.format_code())
            .collect::<Vec<_>>()
            .join(";");
        let prio = if t.is_critical { "Highest (Critical)" } else { "Medium" };
        out.push(format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            issue_type,
            esc(&t.wbs),
            esc(&t.name),
            esc(section_by_seq.get(&t.seq).map(|s| s.as_str()).unwrap_or("")),
            esc(&t.role),
            esc(&sprint_lbl),
            story_pts,
            est_hours,
            t.total_registered_workers,
            person_days,
            t.start_date,
            t.end_date,
            esc(&preds),
            prio
        ));
    }
    out.join("\n")
}

/* =========================================================================
   1. MODULE 1 (CONSTRUCTION): WINTER/RAINY DERATING & TIME IMPACT CLAIM (TIA)
   ========================================================================= */

/// Apply seasonal weather efficiency derating (`冬雨季/高温施工工效折减`) to outdoor construction tasks
/// overlapping `[season_start, season_end]` and record the seasonal window on `meta.holidays` (`skip_work = false`).
pub fn apply_seasonal_weather_derating(
    project: &mut ScheduleProject,
    season_name: &str,
    season_start: &str,
    season_end: &str,
    efficiency_ratio: f64,
    outdoor_only: bool,
) -> Value {
    let eff = efficiency_ratio.clamp(0.35, 0.95);
    let before = compute_schedule(project);
    let base_dt = parse_date(&project.meta.start_date, None);
    let s1 = parse_date(season_start, Some(base_dt));
    let s2 = parse_date(season_end, Some(s1)).max(s1);
    let cal = EngineeringCalendar::new(base_dt, project.meta.workweek_days, &project.meta.holidays);

    let mut affected = Vec::new();
    for ct in &before.tasks {
        if ct.is_summary || ct.milestone || ct.duration <= 0 {
            continue;
        }
        let is_indoor = ct.name.contains("洞内")
            || ct.name.contains("主洞")
            || ct.name.contains("室内")
            || ct.name.contains("精装")
            || ct.name.contains("机电联调");
        if outdoor_only && is_indoor {
            continue;
        }
        let ts = parse_date(&ct.start_date, Some(base_dt));
        let te = parse_date(&ct.end_date, Some(ts));
        if te < s1 || ts > s2 {
            continue;
        }
        let ov1 = ts.max(s1);
        let ov2 = te.min(s2);
        let mut ov_work_days = 0i32;
        let mut d = ov1;
        while d <= ov2 {
            if cal.is_working_day(d) {
                ov_work_days += 1;
            }
            d += Duration::days(1);
        }
        if ov_work_days <= 0 {
            continue;
        }
        // Required extra working days when efficiency drops to `eff`: ov_days * (1/eff - 1)
        let extra = ((ov_work_days as f64) * (1.0 / eff - 1.0)).ceil().max(1.0) as i32;
        let old_d = project.tasks[ct.seq - 1].duration;
        let new_d = old_d + extra;
        project.tasks[ct.seq - 1].duration = new_d;
        affected.push(json!({
            "seq": ct.seq,
            "name": ct.name,
            "overlap_work_days": ov_work_days,
            "old_duration": old_d,
            "new_duration": new_d,
            "added_days": extra,
        }));
    }

    let lbl = if season_name.trim().is_empty() {
        "冬雨季降效期"
    } else {
        season_name.trim()
    };
    project.meta.holidays.push(HolidayRange {
        name: format!("{}(工效{}%)", lbl, (eff * 100.0).round() as i32),
        start_date: s1.format("%Y-%m-%d").to_string(),
        end_date: s2.format("%Y-%m-%d").to_string(),
        skip_work: false,
    });
    let after = compute_schedule(project);
    json!({
        "season_name": lbl,
        "season_range": format!("{} ~ {}", s1.format("%Y-%m-%d"), s2.format("%Y-%m-%d")),
        "efficiency_pct": (eff * 100.0).round(),
        "affected_count": affected.len(),
        "affected_tasks": affected,
        "before_total_calendar_days": before.total_calendar_days,
        "after_total_calendar_days": after.total_calendar_days,
        "before_end_date": before.end_date,
        "after_end_date": after.end_date,
    })
}

/// Perform Time Impact Analysis (TIA) for construction extension-of-time (EoT) claims (`工期索赔冲击与关键线路转移举证`).
pub fn analyze_construction_claim_tia(
    project: &ScheduleProject,
    impacted_seq: usize,
    delay_work_days: i32,
    cause_category: &str,
    event_desc: &str,
) -> Result<Value> {
    let base_sc = compute_schedule(project);
    if impacted_seq == 0 || impacted_seq > base_sc.tasks.len() {
        bail!("受影响工序序号超出范围");
    }
    let orig_t = &base_sc.tasks[impacted_seq - 1];
    if orig_t.is_summary {
        bail!("请选择具体作业工序（非分部汇总行）进行工期索赔冲击推演");
    }
    let delay = delay_work_days.max(1);
    let base_dt = parse_date(&base_sc.start_date, None);
    let mut cal = EngineeringCalendar::new(base_dt, project.meta.workweek_days, &project.meta.holidays);
    let is_start_block = cause_category.contains("图纸")
        || cause_category.contains("场地")
        || cause_category.contains("移交")
        || cause_category.contains("开工令");
    let mut impacted_proj = project.clone();
    if is_start_block {
        let shifted_start = cal
            .work_offset_to_date(orig_t.es + delay)
            .format("%Y-%m-%d")
            .to_string();
        impacted_proj.tasks[impacted_seq - 1].fixed_start = shifted_start;
    } else {
        impacted_proj.tasks[impacted_seq - 1].duration = orig_t.duration + delay;
    }
    let imp_sc = compute_schedule(&impacted_proj);

    let base_end = parse_date(&base_sc.end_date, None);
    let imp_end = parse_date(&imp_sc.end_date, Some(base_end));
    let net_cal_delay = (imp_end - base_end).num_days().max(0) as i32;
    let absorbed_by_float = orig_t.tf.min(delay);
    let crit_migrated = base_sc.critical_leaf_seqs != imp_sc.critical_leaf_seqs;

    let excusable = !cause_category.contains("施工方") && !cause_category.contains("常规气候");
    let claimable_days = if excusable { net_cal_delay } else { 0 };
    let verdict = if !excusable {
        "不可索赔（属承包人自身原因或投标应预见的常规季节气候风险，须自行采取赶工措施消纳）".to_string()
    } else if net_cal_delay == 0 {
        format!(
            "工期零索赔（虽属「{}」，但受阻工序原有总时差 TF={}d 足以完全吸收本次 {}d 延误，未击穿总工期）",
            cause_category, orig_t.tf, delay
        )
    } else {
        format!(
            "索赔成立：受阻工序原有总时差 TF={}d 吸收 {}d 后击穿关键线路，有权依据合同通用条款申请顺延总工期 **{} 个日历天**（新竣工日 {}）",
            orig_t.tf, absorbed_by_float, claimable_days, imp_sc.end_date
        )
    };

    let md = [
        format!("# 《{}》工期延误冲击推演（TIA）与索赔举证计算书", base_sc.meta.project_name),
        String::new(),
        format!("- **干扰事件描述**：{}（责任归属类别：**{}**）", if event_desc.trim().is_empty() { "现场外部干扰导致作业受阻停滞" } else { event_desc.trim() }, cause_category),
        format!("- **受阻工序**：[{}] `{}`（WBS `{}`，原计划 `{} ~ {}`，原工期 `{}d`，原总时差 `TF = {}d`）", orig_t.seq, orig_t.name, orig_t.wbs, orig_t.start_date, orig_t.end_date, orig_t.duration, orig_t.tf),
        format!(
            "- **直接受阻延误工作天数**：`+{} 个有效作业日`（冲击传导方式：{}）",
            delay,
            if is_start_block {
                format!("前置条件晚到致最早开工推迟 +{}d，同步传导下游 SS/FS 紧后链", delay)
            } else {
                format!("作业期受阻停滞致本工序历时由 {}d 增至 {}d", orig_t.duration, orig_t.duration + delay)
            }
        ),
        String::new(),
        "## 一、基准进度网 vs 受干扰冲击进度网 CPM 对比表".to_string(),
        String::new(),
        "| 核算指标 | 审批基准计划（受阻前） | TIA 冲击推演网（受阻后） | 变化量 / 举证结论 |".to_string(),
        "| --- | --- | --- | --- |".to_string(),
        format!("| 计划总日历工期 | {} 日历天 | {} 日历天 | **+{} 日历天** |", base_sc.total_calendar_days, imp_sc.total_calendar_days, net_cal_delay),
        format!("| 计划竣工日期 | {} | {} | 顺延 {} 天 |", base_sc.end_date, imp_sc.end_date, net_cal_delay),
        format!("| 受阻工序总时差消纳 | 原 TF = {}d | 消纳 {}d 延误 | 净溢出关键延误 {}d |", orig_t.tf, absorbed_by_float, (delay - absorbed_by_float).max(0)),
        format!("| 关键线路是否发生转移 | 原关键工序 {} 项 | 现关键工序 {} 项 | **{}** |", base_sc.critical_leaf_seqs.len(), imp_sc.critical_leaf_seqs.len(), if crit_migrated { "发生关键线路动态转移！" } else { "仍在原主关键线路上" }),
        String::new(),
        format!("- **原基准关键线路**：{}", base_sc.critical_path_names.join(" → ")),
        format!("- **受阻后新关键线路**：{}", imp_sc.critical_path_names.join(" → ")),
        String::new(),
        "## 二、合同工期索赔定性与签证时效提示".to_string(),
        String::new(),
        format!("1. **定量索赔结论**：{}。", verdict),
        "2. **合同程序时效提醒**：请务必在索赔事件发生后 **28 天内**向监理人递交《索赔意向通知书》，并附本 CPM 前后网络对比计算表与现场停工/图纸签收台账作为支撑证据。".to_string(),
        String::new(),
    ]
    .join("\n");

    Ok(json!({
        "impacted_seq": orig_t.seq,
        "impacted_name": orig_t.name,
        "orig_tf": orig_t.tf,
        "delay_work_days": delay,
        "absorbed_by_float": absorbed_by_float,
        "net_calendar_delay_days": net_cal_delay,
        "claimable_calendar_days": claimable_days,
        "critical_path_migrated": crit_migrated,
        "before_end_date": base_sc.end_date,
        "after_end_date": imp_sc.end_date,
        "before_critical_path": base_sc.critical_path_names,
        "after_critical_path": imp_sc.critical_path_names,
        "verdict": verdict,
        "report_markdown": md,
    }))
}

/* =========================================================================
   2. MODULE 2 (SOFTWARE / AI): PERT 3-POINT ESTIMATOR & SPRINT CAPACITY
   ========================================================================= */

/// Apply PERT 3-point estimation (`E = (O + 4M + P)/6` + developer Focus Factor + optional Integration/QA Buffer)
/// to defeat developer "pure-coding-time optimism" and build a bi-weekly Sprint Role Capacity matrix.
pub fn analyze_and_calibrate_software_schedule(
    project: &mut ScheduleProject,
    uncertainty_level: &str, // "low" | "medium" | "high"
    focus_factor: f64,       // e.g. 0.80 (accounts for meetings, code review, on-call context switching)
    sprint_work_days: i32,   // e.g. 10 (2-week sprint)
    apply_changes: bool,
) -> Value {
    let ff = focus_factor.clamp(0.50, 1.0);
    let sp_days = sprint_work_days.clamp(5, 20);
    let p_mult_default = match uncertainty_level {
        "low" => 1.35,
        "high" => 2.10,
        _ => 1.65,
    };

    let base_sc = compute_schedule(project);
    let mut pert_rows = Vec::new();
    let mut sum_variance_crit = 0.0_f64;

    for ct in &base_sc.tasks {
        if ct.is_summary || ct.milestone || ct.duration <= 0 {
            continue;
        }
        let m_raw = ct.duration as f64;
        // AI/LLM/finetuning/migration tasks inherently carry higher tail risk
        let is_high_risk = ct.name.contains("算法")
            || ct.name.contains("微调")
            || ct.name.contains("RAG")
            || ct.name.contains("联调")
            || ct.name.contains("重构");
        let p_mult = if is_high_risk {
            p_mult_default + 0.30
        } else {
            p_mult_default
        };
        let opt = (m_raw * 0.80).max(1.0);
        let most_likely = m_raw / ff;
        let pess = most_likely * p_mult;
        let pert_e = ((opt + 4.0 * most_likely + pess) / 6.0).ceil().max(1.0) as i32;
        let sd = (pess - opt) / 6.0;
        if ct.is_critical {
            sum_variance_crit += sd * sd;
        }
        if apply_changes {
            project.tasks[ct.seq - 1].duration = pert_e;
        }
        pert_rows.push(json!({
            "seq": ct.seq,
            "name": ct.name,
            "role": ct.role,
            "raw_dev_days": ct.duration,
            "optimistic_o": (opt * 10.0).round() / 10.0,
            "most_likely_m": (most_likely * 10.0).round() / 10.0,
            "pessimistic_p": (pess * 10.0).round() / 10.0,
            "pert_expected_days": pert_e,
            "std_dev": (sd * 100.0).round() / 100.0,
        }));
    }

    let eff_sc = if apply_changes {
        compute_schedule(project)
    } else {
        base_sc.clone()
    };
    let crit_sd = sum_variance_crit.sqrt();
    // P85 confidence = P50 + 1.04 * sigma_crit (in working days)
    let p85_extra_work_days = (1.04 * crit_sd).ceil() as i32;
    let base_dt = parse_date(&eff_sc.start_date, None);
    let mut cal = EngineeringCalendar::new(base_dt, eff_sc.meta.workweek_days, &eff_sc.meta.holidays);
    let p85_finish_date = cal
        .work_offset_to_date((eff_sc.total_work_days + p85_extra_work_days - 1).max(0))
        .format("%Y-%m-%d")
        .to_string();

    // Build Sprint 1..N Capacity Utilization Table
    let num_sprints = ((eff_sc.total_work_days.max(1) + sp_days - 1) / sp_days).max(1) as usize;
    let mut sprints = Vec::with_capacity(num_sprints);
    for si in 0..num_sprints {
        let w0 = (si as i32) * sp_days;
        let w1 = ((si as i32 + 1) * sp_days).min(eff_sc.total_work_days.max(1));
        let d0 = cal.work_offset_to_date(w0).format("%Y-%m-%d").to_string();
        let d1 = cal
            .work_offset_to_date((w1 - 1).max(w0))
            .format("%Y-%m-%d")
            .to_string();
        let mut role_pd: BTreeMap<String, i32> = BTreeMap::new();
        let mut active_names: Vec<String> = Vec::new();
        for t in &eff_sc.tasks {
            if t.is_summary || t.milestone || t.duration <= 0 {
                continue;
            }
            let ov = (t.ef.min(w1) - t.es.max(w0)).max(0);
            if ov > 0 {
                *role_pd.entry(t.role.clone()).or_insert(0) += ov * t.total_registered_workers.max(1);
                if active_names.len() < 4 {
                    active_names.push(t.name.clone());
                }
            }
        }
        let total_pd: i32 = role_pd.values().sum();
        let story_points = ((total_pd as f64) / 2.0).ceil() as i32;
        sprints.push(json!({
            "sprint": format!("Sprint {}", si + 1),
            "date_range": format!("{} ~ {}", d0, d1),
            "work_days": w1 - w0,
            "total_person_days": total_pd,
            "estimated_story_points": story_points,
            "role_person_days": role_pd,
            "deliverables": active_names,
        }));
    }

    let mut md_lines = vec![
        format!("# 《{}》PERT 三点工时校准与双周 Sprint 容量规划书", eff_sc.meta.project_name),
        String::new(),
        format!(
            "- **研发有效专注度系数（扣除站会/Code Review/线上排障）**：`{}%` ｜ **不确定性档位**：`{}`",
            (ff * 100.0).round(),
            uncertainty_level
        ),
        format!(
            "- **P50 基准完工日**：`{}`（{} 工作日 / {} 日历天）｜ **P85 高置信度承诺上线日**：`**{}**`（含关键路径标准差缓冲 `+{} 工作日`）",
            eff_sc.end_date, eff_sc.total_work_days, eff_sc.total_calendar_days, p85_finish_date, p85_extra_work_days
        ),
        String::new(),
        "## 一、双周敏捷 Sprint 迭代容量与交付物排期表".to_string(),
        String::new(),
        "| 迭代周期 | 起止日期 | 投入工时(人天) | 折合故事点(SP) | 各岗位人天分布 | 本期核心推进模块 |".to_string(),
        "| --- | --- | --- | --- | --- | --- |".to_string(),
    ];
    for sp in &sprints {
        let rmap = sp["role_person_days"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| format!("{}:{}d", k, v.as_i64().unwrap_or(0)))
                    .collect::<Vec<_>>()
                    .join("、")
            })
            .unwrap_or_default();
        let dels = sp["deliverables"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join("；")
            })
            .unwrap_or_default();
        md_lines.push(format!(
            "| **{}** | {} | **{} 人天** | {} SP | {} | {} |",
            sp["sprint"].as_str().unwrap_or(""),
            sp["date_range"].as_str().unwrap_or(""),
            sp["total_person_days"].as_i64().unwrap_or(0),
            sp["estimated_story_points"].as_i64().unwrap_or(0),
            if rmap.is_empty() { "—" } else { &rmap },
            if dels.is_empty() { "—" } else { &dels }
        ));
    }
    md_lines.push(String::new());

    json!({
        "applied": apply_changes,
        "focus_factor": ff,
        "p50_end_date": eff_sc.end_date,
        "p85_confidence_end_date": p85_finish_date,
        "p85_buffer_work_days": p85_extra_work_days,
        "critical_std_dev_days": (crit_sd * 100.0).round() / 100.0,
        "sprints": sprints,
        "pert_tasks": pert_rows,
        "report_markdown": md_lines.join("\n"),
    })
}

/* =========================================================================
   3. MODULE 3 (BIDDING / INTEGRATION): ZERO-DISQUALIFICATION & BLIND-BID
   ========================================================================= */

/// Audit a gov/enterprise technical bid schedule against mandatory `★` disqualification redlines
/// and generate the linked Staffing + Qualification Certificates + Social Security Compliance Table.
pub fn audit_bidding_compliance_and_staffing(
    sched: &ComputedSchedule,
    bid_max_calendar_days: i32,
    min_trial_run_days: i32,
    blind_bid_mode: bool,
) -> Value {
    let max_days = if bid_max_calendar_days > 0 {
        bid_max_calendar_days
    } else if sched.meta.contract_limit_days > 0 {
        sched.meta.contract_limit_days
    } else {
        sched.total_calendar_days
    };
    let req_trial = min_trial_run_days.max(0);

    let mut checks = Vec::new();
    let mut fatal_count = 0usize;
    let mut warn_count = 0usize;

    // Check 1: Total calendar days vs RFP ★ limit
    if sched.total_calendar_days > max_days {
        fatal_count += 1;
        checks.push(json!({
            "level": "★废标红线",
            "item": "招标实质性总工期响应",
            "detail": format!("当前排期总日历工期 {} 天 > 招标文件上限 {} 天（超期 {} 天），直接触发实质性负偏离废标！", sched.total_calendar_days, max_days, sched.total_calendar_days - max_days)
        }));
    } else {
        checks.push(json!({
            "level": "✓合规通过",
            "item": "招标实质性总工期响应",
            "detail": format!("当前总工期 {} 日历天 ≤ 招标要求 {} 日历天（预留安全余量 {} 天）", sched.total_calendar_days, max_days, max_days - sched.total_calendar_days)
        }));
    }

    // Check 2: Mandatory Trial Run (`试运行`) duration check
    let trial_days: i32 = sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary && (t.name.contains("试运行") || t.name.contains("试运转")))
        .map(|t| t.calendar_days)
        .sum();
    if req_trial > 0 && trial_days < req_trial {
        warn_count += 1;
        checks.push(json!({
            "level": "⚠高危扣分",
            "item": "系统上线试运行考核期",
            "detail": format!("当前排期中「试运行」阶段仅 {} 日历天 < 招标常见要求 {} 天，易被评委判定“盲目赶工期、试运行走过场”扣分！", trial_days, req_trial)
        }));
    } else {
        checks.push(json!({
            "level": "✓合规通过",
            "item": "系统上线试运行考核期",
            "detail": format!("已排定系统稳定试运行期 {} 日历天（满足 ≥{} 天要求）", trial_days, req_trial)
        }));
    }

    // Check 3: Blind-bid (`暗标`) company/person name leak check
    let leak_keywords = [
        "有限公司",
        "有限责任公司",
        "股份公司",
        "集团",
        "工程局",
        "设计院",
        "研究院",
    ];
    let meta_joined = format!(
        "{} {} {} {}",
        sched.meta.project_name, sched.meta.builder_unit, sched.meta.author, sched.meta.approver
    );
    let has_leak = leak_keywords.iter().any(|k| meta_joined.contains(k));
    if blind_bid_mode && has_leak {
        fatal_count += 1;
        checks.push(json!({
            "level": "★废标红线",
            "item": "技术标暗标无痕审查",
            "detail": "检测到项目图签/承建单位字段含真实企业特征词（如“公司/科技/集团”），暗标评审下将按“亮标”直接废标！请点击「一键暗标无痕脱敏」。"
        }));
    } else {
        checks.push(json!({
            "level": "✓合规通过",
            "item": "技术标暗标/署名一致性审查",
            "detail": if blind_bid_mode { "已处于暗标安全口径，无企业名称或敏感亮标水印。".to_string() } else { "明标模式（如招标要求暗标评审，请开启一键暗标脱敏）。".to_string() }
        }));
    }

    // Check 4: Key lifecycle phases & role staffing synchronization
    let has_sec_test = sched
        .tasks
        .iter()
        .any(|t| !t.is_summary && (t.name.contains("等保") || t.name.contains("测试") || t.name.contains("测评")));
    let has_training = sched
        .tasks
        .iter()
        .any(|t| !t.is_summary && t.name.contains("培训"));
    if !has_sec_test || !has_training {
        warn_count += 1;
        checks.push(json!({
            "level": "⚠高危扣分",
            "item": "政企交付关键环节完整性",
            "detail": format!("进度表缺失{}环节，易在“实施方案完整性”评分项丢分。", if !has_sec_test { "「第三方测评/等保安全测试」" } else { "「用户实操培训与演练」" })
        }));
    } else {
        checks.push(json!({
            "level": "✓合规通过",
            "item": "政企交付全生命周期闭环",
            "detail": "勘察深化 → 实施开发 → 测试/等保测评 → 用户培训 → 试运行 → 终验节点完整闭合。"
        }));
    }

    // Generate Linked Staffing + Certs + Social Security Proof Matrix from computed RoleWorkloads
    let role_cert_catalog = |role: &str| -> (&'static str, &'static str, &'static str) {
        if role.contains("PMO") || role.contains("经理") {
            (
                "信息系统项目管理师(高项) + PMP",
                "100% 全周期常驻现场",
                "近6个月社保局参保证明 + 高项官网查询截图 + 项目经理签字承诺函",
            )
        } else if role.contains("架构") {
            (
                "系统架构设计师(高级) / TOGAF",
                "勘察设计及联调期100%驻场",
                "近6个月社保局参保证明 + 高级架构师证书及学信网学历截图",
            )
        } else if role.contains("安全") || role.contains("等保") || role.contains("测试") {
            (
                "CISP 注册信息安全专业人员 + 软件评测师",
                "联调测试及等保整改期全职驻场",
                "近6个月社保局参保证明 + CISP有效期内证书扫描件",
            )
        } else if role.contains("硬件") || role.contains("网络") {
            (
                "HCIE / CCNP 网络工程师 + 弱电集成证",
                "到货上架与部署期100%驻场",
                "近6个月社保局参保证明 + 厂商认证有效期截图",
            )
        } else if role.contains("培训") || role.contains("运维") {
            (
                "ITSS 运维服务工程师 / 数据库认证",
                "试运行及移交期100%常驻保障",
                "近6个月社保局参保证明 + 售后服务驻场承诺书",
            )
        } else {
            (
                "软件设计师(中级) / 信创开发认证",
                "核心开发与现场联调期驻场",
                "近6个月社保局参保证明 + 学历与职称证扫描件",
            )
        }
    };

    let mut md = vec![
        format!("# 《{}》技术标实施进度防废标审查与拟派项目组驻场投入表", sched.meta.project_name),
        String::new(),
        format!(
            "- **符合性自检结论**：废标红线 **{} 项** ｜ 扣分风险 **{} 项** ｜ 计划总工期 **{} 日历天**（{} 至 {}）",
            fatal_count, warn_count, sched.total_calendar_days, sched.start_date, sched.end_date
        ),
        String::new(),
        "## 一、技术标进度与人员章节“防废标/防扣分”逐项核对单".to_string(),
        String::new(),
        "| 审查级别 | 评审核对项 | 自动核验详情与整改指引 |".to_string(),
        "| --- | --- | --- |".to_string(),
    ];
    for c in &checks {
        md.push(format!(
            "| **{}** | {} | {} |",
            c["level"].as_str().unwrap_or(""),
            c["item"].as_str().unwrap_or(""),
            c["detail"].as_str().unwrap_or("")
        ));
    }

    md.extend([
        String::new(),
        "## 二、拟派项目组人员驻场投入、建议资质证书与社保佐证防漏总表（与进度表 100% 闭合）".to_string(),
        String::new(),
        "| 序号 | 项目组岗位角色 | 拟配峰值人数 | 累计驻场/投入(人天) | 驻场方式承诺 | 建议匹配资质证书(冲刺满分) | 标书必备佐证防废标核对项 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ]);
    for (idx, rw) in sched.role_workloads.roles.iter().enumerate() {
        let (certs, mode, proof) = role_cert_catalog(&rw.role);
        md.push(format!(
            "| {} | **{}** | {} 人 | **{} 人天**（{} 人月） | {} | {} | {} |",
            idx + 1,
            rw.role,
            rw.peak_concurrent,
            rw.person_days,
            fmt_g(rw.person_months),
            mode,
            certs,
            proof
        ));
    }
    md.push(String::new());

    json!({
        "fatal_redlines": fatal_count,
        "warning_count": warn_count,
        "trial_run_days": trial_days,
        "checks": checks,
        "report_markdown": md.join("\n"),
    })
}

/// 1-Click Blind-Bid (`暗标`) Desensitization: strips all corporate/personal identifying strings in metadata.
pub fn apply_blind_bid_desensitization(project: &mut ScheduleProject) {
    project.meta.owner_unit = "采购人".to_string();
    project.meta.supervision_unit = "监理机构".to_string();
    project.meta.builder_unit = "投标人".to_string();
    project.meta.author = "拟派技术负责人".to_string();
    project.meta.reviewer = "拟派质量负责人".to_string();
    project.meta.approver = "拟派项目经理".to_string();
    project.meta.drawing_no = "技术标-进度-01".to_string();
}

/* =========================================================================
   4. MODULE 4 (RESEARCH / NSFC): PERSON-MONTH CAP & BUDGET JUSTIFICATION
   ========================================================================= */

/// Audit NSFC / longitudinal research grant annual Person-Month (`<=12m/yr` & PI floor) rules
/// and generate a target-linked Budget Justification Narrative (`经费预算测算依据说明书`).
pub fn audit_research_grant_compliance(
    sched: &ComputedSchedule,
    target_direct_budget_wan: f64,
    equip_cap_pct: f64,
) -> Value {
    let years = ((sched.total_calendar_days.max(30) as f64) / 365.0).max(1.0);
    let max_eq_pct = equip_cap_pct.clamp(10.0, 50.0);

    let mut role_audits = Vec::new();
    let mut alerts: Vec<String> = Vec::new();

    for rw in &sched.role_workloads.roles {
        let per_person_total_pm = if rw.peak_concurrent > 0 {
            rw.person_months / (rw.peak_concurrent as f64)
        } else {
            rw.person_months
        };
        let annual_pm_per_person = ((per_person_total_pm / years) * 10.0).round() / 10.0;
        let is_pi = rw.role.contains("PI") || rw.role.contains("负责人");
        let status = if annual_pm_per_person > 12.0 {
            let msg = format!(
                "形式审查红线：「{}」人均年投入达 {} 个月/年 > 法定 12 个月/年硬上限！请增加该角色参与人数或错峰。",
                rw.role, fmt_g(annual_pm_per_person)
            );
            alerts.push(msg);
            "★超12月/年红线"
        } else if is_pi && annual_pm_per_person < 3.0 {
            let msg = format!(
                "函评失分提醒：课题负责人「{}」年均投入仅 {} 个月/年（国自然建议 PI 每年投入 4~8 个月），易被专家质疑“挂名或精力投入不足”。",
                rw.role, fmt_g(annual_pm_per_person)
            );
            alerts.push(msg);
            "⚠投入偏低(<3月/年)"
        } else {
            "✓符合基金规范"
        };
        role_audits.push(json!({
            "role": rw.role,
            "headcount": rw.peak_concurrent,
            "total_person_months": rw.person_months,
            "annual_pm_per_person": annual_pm_per_person,
            "status": status,
        }));
    }

    // Aggregate direct-cost budget items mapped directly to sub-tasks (defeating "耗材一批" vague justification!)
    let mut equip_wan = 0.0_f64;
    let mut test_compute_wan = 0.0_f64;
    let mut item_traces: Vec<(String, String, f64, String)> = Vec::new();
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        for r in &t.resources {
            if r.unit == "万元" {
                if r.category == "equip_fund" || r.name.contains("仪器") || r.name.contains("设备") {
                    equip_wan += r.quantity;
                } else {
                    test_compute_wan += r.quantity;
                }
                item_traces.push((
                    r.name.clone(),
                    t.name.clone(),
                    r.quantity,
                    format!("{}~{}", t.start_date, t.end_date),
                ));
            }
        }
    }
    // Estimate graduate student labor stipend (`劳务费`) if direct budget target is larger
    let grad_pm: f64 = sched
        .role_workloads
        .roles
        .iter()
        .filter(|r| r.role.contains("博士") || r.role.contains("硕士") || r.role.contains("助理"))
        .map(|r| r.person_months)
        .sum();
    let labor_stipend_wan = ((grad_pm * 0.30) * 10.0).round() / 10.0; // ~3000 RMB / person-month
    let calc_total_wan = ((equip_wan + test_compute_wan + labor_stipend_wan) * 10.0).round() / 10.0;
    let denom = if target_direct_budget_wan > calc_total_wan {
        target_direct_budget_wan
    } else {
        calc_total_wan.max(1.0)
    };
    let equip_pct = ((equip_wan / denom) * 1000.0).round() / 10.0;
    if equip_pct > max_eq_pct {
        alerts.push(format!(
            "经费结构预警：设备费 {:.1} 万元占总直接经费 {:.1}%（超出建议上限 {:.0}%），基金评审易被质疑“以基建采购代替科学实验”！",
            equip_wan, equip_pct, max_eq_pct
        ));
    }

    let mut md = vec![
        format!("# 《{}》课题申报人月合规审查与目标相关性经费预算说明书", sched.meta.project_name),
        String::new(),
        format!(
            "- **研究周期跨度**：`{} ~ {}`（折合 `{:.1}` 个研究年度）｜ **直接经费测算总额**：`**{} 万元**`（其中设备费 `{} 万元 / {}%`、业务与测试化验算力费 `{} 万元`、研究生劳务费 `{} 万元`）",
            sched.start_date, sched.end_date, years, fmt_g(denom), fmt_g(equip_wan), fmt_g(equip_pct), fmt_g(test_compute_wan), fmt_g(labor_stipend_wan)
        ),
        String::new(),
        "## 一、主要参与者年度投入人月数合规核查表（防超 12 月/年形审红线）".to_string(),
        String::new(),
        "| 课题组角色 | 拟投入人数 | 全周期总人月 | 人均年投入(月/年) | 形式审查与函评合理性结论 |".to_string(),
        "| --- | --- | --- | --- | --- |".to_string(),
    ];
    for ra in &role_audits {
        md.push(format!(
            "| **{}** | {} 人 | {} 人月 | **{} 月/年** | {} |",
            ra["role"].as_str().unwrap_or(""),
            ra["headcount"].as_i64().unwrap_or(0),
            fmt_g(ra["total_person_months"].as_f64().unwrap_or(0.0)),
            fmt_g(ra["annual_pm_per_person"].as_f64().unwrap_or(0.0)),
            ra["status"].as_str().unwrap_or("")
        ));
    }

    md.extend([
        String::new(),
        "## 二、紧扣“目标相关性”的直接经费分项测算依据说明（可直接粘贴至申请书预算说明栏）".to_string(),
        String::new(),
        "| 预算支出科目名称 | 对应支撑研究内容/子课题（拒绝空泛描述） | 计划执行时段 | 测算金额(万元) |".to_string(),
        "| --- | --- | --- | --- |".to_string(),
    ]);
    for (iname, tname, q, span) in &item_traces {
        md.push(format!("| **{}** | 支撑「{}」实验与数据获取 | {} | **{}** |", iname, tname, span, fmt_g(*q)));
    }
    if grad_pm > 0.0 {
        md.push(format!(
            "| **劳务费（硕博研究生科研津贴）** | 按排期实际投入研究生共 {} 人月 × 0.30 万元/人月据实测算 | 全研究周期 | **{}** |",
            fmt_g(grad_pm),
            fmt_g(labor_stipend_wan)
        ));
    }
    md.push(String::new());

    json!({
        "study_years": (years * 10.0).round() / 10.0,
        "direct_budget_total_wan": denom,
        "equip_fund_wan": (equip_wan * 10.0).round() / 10.0,
        "equip_ratio_pct": equip_pct,
        "test_compute_fund_wan": (test_compute_wan * 10.0).round() / 10.0,
        "labor_stipend_wan": labor_stipend_wan,
        "alerts": alerts,
        "role_audits": role_audits,
        "report_markdown": md.join("\n"),
    })
}

/* =========================================================================
   5. MODULE 5 (GENERAL / MFG / EVENT): KITTING GATE, RUSH ORDER & T-MINUS
   ========================================================================= */

/// Simulate an urgent Rush Order (`紧急插单 / 突发加戏`) AND generate BOM Kitting Readiness Lock-Dates + `T-N` Countdown Sheet!
#[allow(clippy::too_many_arguments)]
pub fn simulate_rush_order_and_countdown(
    project: &mut ScheduleProject,
    kitting_lead_days: i32,
    rush_task_name: &str,
    rush_duration: i32,
    rush_workers: i32,
    rush_role: &str,
    predecessor_seq: usize,
    commit_rush_order: bool,
) -> Value {
    let lead = kitting_lead_days.clamp(1, 30);
    let base_sc = compute_schedule(project);
    let base_dt = parse_date(&base_sc.start_date, None);
    let end_dt = parse_date(&base_sc.end_date, Some(base_dt));

    // 1. BOM / Material / Approval Kitting Lock-Date Gate (`齐套门禁死线`)
    let mut kitting_gates = Vec::new();
    for t in &base_sc.tasks {
        if t.is_summary || t.milestone || t.duration <= 0 {
            continue;
        }
        let ts = parse_date(&t.start_date, Some(base_dt));
        let lock_dt = (ts - Duration::days(lead as i64)).format("%Y-%m-%d").to_string();
        let mat_desc = if !t.resources.is_empty() {
            t.resources
                .iter()
                .map(|r| format!("{}({}{})", r.name, fmt_g(r.quantity), r.unit))
                .collect::<Vec<_>>()
                .join(" + ")
        } else if !t.quantity.is_empty() {
            t.quantity.clone()
        } else {
            "前置工装/场地/审批齐套确认".to_string()
        };
        kitting_gates.push(json!({
            "seq": t.seq,
            "name": t.name,
            "role": t.role,
            "must_kit_by_date": lock_dt,
            "task_start_date": t.start_date,
            "is_critical": t.is_critical,
            "required_kits": mat_desc,
        }));
    }

    // 2. What-If Rush Order Impact Simulation (`紧急插单雪崩推演`)
    let mut rush_sim = Value::Null;
    if !rush_task_name.trim().is_empty() && rush_duration > 0 {
        let mut trial = project.clone();
        let n_orig = trial.tasks.len();
        let pred_s = predecessor_seq.min(n_orig);
        let new_seq = n_orig + 1;
        let dom = normalize_domain(&trial.meta.domain);
        let r_role = if rush_role.trim().is_empty() {
            infer_task_role(dom, "", rush_task_name)
        } else {
            rush_role.trim().to_string()
        };
        // Insert rush order and tie any downstream tasks that depended on `pred_s` to also wait if sharing same line
        trial.tasks.push(ScheduleTask {
            seq: new_seq,
            name: format!("【急单插单】{}", rush_task_name.trim()),
            level: trial.tasks.last().map(|t| t.level).unwrap_or(1),
            duration: rush_duration,
            role: r_role.clone(),
            workers_per_shift: rush_workers.max(1),
            predecessors: if pred_s > 0 { pred_s.to_string() } else { String::new() },
            ..ScheduleTask::default()
        });
        if pred_s > 0 {
            for (idx, tk) in trial.tasks.iter_mut().enumerate().take(n_orig) {
                if tk.milestone && idx + 1 == n_orig {
                    let p = tk.predecessors.trim();
                    tk.predecessors = if p.is_empty() {
                        new_seq.to_string()
                    } else {
                        format!("{}, {}", p, new_seq)
                    };
                }
            }
        }
        let after_sc = compute_schedule(&trial);
        let after_end = parse_date(&after_sc.end_date, Some(end_dt));
        let delay_cal = (after_end - end_dt).num_days();
        rush_sim = json!({
            "rush_name": rush_task_name.trim(),
            "rush_duration": rush_duration,
            "rush_role": r_role,
            "before_end_date": base_sc.end_date,
            "after_end_date": after_sc.end_date,
            "delivery_delay_calendar_days": delay_cal,
            "before_peak_workers": base_sc.peak_registered_workers,
            "after_peak_workers": after_sc.peak_registered_workers,
            "committed": commit_rush_order,
        });
        if commit_rush_order {
            *project = trial;
        }
    }

    let final_sc = if commit_rush_order {
        compute_schedule(project)
    } else {
        base_sc
    };
    let final_end_dt = parse_date(&final_sc.end_date, Some(base_dt));

    // 3. Build `T-N` Countdown Run-of-Show (`倒计时作战表`)
    let mut md = vec![
        format!("# 《{}》BOM齐套门禁死线与 T-N 倒计时执行作战表", final_sc.meta.project_name),
        String::new(),
        format!(
            "- **最终交付 / 开幕总目标日（T-0 / D-Day）**：`**{}**`（全周期 {} 日历天，前置齐套点检提前期 `{} 天`）",
            final_sc.end_date, final_sc.total_calendar_days, lead
        ),
    ];
    if !rush_sim.is_null() {
        md.push(format!(
            "- **紧急插单冲击评估**：插入「{}」（{}d · {}）后，总交期 `{}` → `{}`（**{}**），并发人力峰值 `{}人` → `{}人`。",
            rush_sim["rush_name"].as_str().unwrap_or(""),
            rush_sim["rush_duration"].as_i64().unwrap_or(0),
            rush_sim["rush_role"].as_str().unwrap_or(""),
            rush_sim["before_end_date"].as_str().unwrap_or(""),
            rush_sim["after_end_date"].as_str().unwrap_or(""),
            {
                let d = rush_sim["delivery_delay_calendar_days"].as_i64().unwrap_or(0);
                if d > 0 { format!("交期顺延 +{} 天！", d) } else { "零延误，原交期受控".to_string() }
            },
            rush_sim["before_peak_workers"].as_i64().unwrap_or(0),
            rush_sim["after_peak_workers"].as_i64().unwrap_or(0),
        ));
    }
    md.extend([
        String::new(),
        "## 一、T-N 倒计时里程碑作战推进单（贴墙指挥版）".to_string(),
        String::new(),
        "| 倒计时牌 | 最晚齐套锁单日 | 任务启动日 ~ 完成日 | 工作任务名称 | 责任部门/岗位 | 齐套物料/前置交付门禁 | 关键卡控 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ]);
    let prof = get_domain_profile(&final_sc.meta.domain);
    let _ = prof;
    let mut sorted_leaves: Vec<&crate::cpm::ComputedTask> =
        final_sc.tasks.iter().filter(|t| !t.is_summary).collect();
    sorted_leaves.sort_by_key(|t| (t.es, t.seq));
    for t in sorted_leaves {
        let ts = parse_date(&t.start_date, Some(base_dt));
        let t_minus = (final_end_dt - ts).num_days().max(0);
        let lock_s = if t.milestone {
            "—".to_string()
        } else {
            (ts - Duration::days(lead as i64)).format("%Y-%m-%d").to_string()
        };
        let badge = if t.milestone && t_minus == 0 {
            "**T-0 (D-Day)**".to_string()
        } else {
            format!("**T-{}d**", t_minus)
        };
        let kit_txt = if !t.resources.is_empty() {
            t.resources
                .iter()
                .map(|r| format!("{}({}{})", r.name, fmt_g(r.quantity), r.unit))
                .collect::<Vec<_>>()
                .join("、")
        } else if !t.quantity.is_empty() {
            t.quantity.clone()
        } else {
            "前置就绪签字".to_string()
        };
        md.push(format!(
            "| {} | {} | {} ~ {} | {} | {} | {} | {} |",
            badge,
            lock_s,
            t.start_date,
            t.end_date,
            if t.milestone { format!("◆ {}", t.name) } else { t.name.clone() },
            if t.role.is_empty() { "—" } else { &t.role },
            kit_txt,
            if t.is_critical { "★关键卡脖子" } else { "可浮动" }
        ));
    }
    md.push(String::new());

    json!({
        "target_dday": final_sc.end_date,
        "kitting_lead_days": lead,
        "kitting_gates": kitting_gates,
        "rush_order_simulation": rush_sim,
        "report_markdown": md.join("\n"),
    })
}
