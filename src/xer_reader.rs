//! Zero-dependency native Oracle Primavera P6 (`.xer`) schedule importer.
//!
//! Supports:
//! - Automatic `UTF-8` vs Chinese `GB18030` / `GBK` byte-stream detection (safely handling
//!   Windows-1252 `0x80` Euro symbols inside P6 `CURRTYPE` tables without failing decoding);
//! - Full multi-table `ERMHDR` / `%T` / `%F` / `%R` parsing across `PROJECT`, `CALENDAR`,
//!   `PROJWBS`, `TASK`, `TASKPRED`, `RSRC`, and `TASKRSRC`;
//! - Recursive `PROJWBS` tree reconstruction into collapsible WBS summary levels;
//! - Calendar-aware `day_hr_cnt` conversion (`target_drtn_hr_cnt` & `lag_hr_cnt` +/- hours -> days),
//!   `PR_FS` / `PR_SS` / `PR_FF` / `PR_SF` predecessor links, milestones (`TT_Mile` / `TT_FinMile`),
//!   start constraints (`CS_MSO` / `CS_MSOA` / `CS_SNET`), and labor/quantity resource assignments.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use encoding_rs::GB18030;
use serde_json::{json, Value};

use crate::cpm::{
    canonical_intensity_meta, classify_engineering_category, normalize_resource_unit,
    ComputedSchedule, ComputedTask,
};
use crate::models::{
    PredecessorLink, ProjectMeta, ScheduleProject, ScheduleTask, TaskResourceItem,
};
use crate::templates_lib::auto_link_bare_tasks;
use crate::util::fmt_g;

/// Decode raw `.xer` bytes, automatically distinguishing UTF-8 from Chinese `GB18030`
/// even when Primavera P6 embeds a lone `0x80` (`€`) byte in `CURRTYPE`.
pub fn decode_xer_bytes(raw: &[u8]) -> (String, &'static str) {
    let bytes = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "UTF-8");
    }

    let mut utf8_cjk_triplets = 0usize;
    let mut invalid_utf8_seqs = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 < 0x80 {
            i += 1;
        } else if (0xC2..=0xDF).contains(&b0) {
            if i + 1 < bytes.len() && (0x80..=0xBF).contains(&bytes[i + 1]) {
                i += 2;
            } else {
                invalid_utf8_seqs += 1;
                i += 1;
            }
        } else if (0xE0..=0xEF).contains(&b0) {
            if i + 2 < bytes.len()
                && (0x80..=0xBF).contains(&bytes[i + 1])
                && (0x80..=0xBF).contains(&bytes[i + 2])
            {
                if (0xE4..=0xE9).contains(&b0) {
                    utf8_cjk_triplets += 1;
                }
                i += 3;
            } else {
                invalid_utf8_seqs += 1;
                i += 1;
            }
        } else if (0xF0..=0xF4).contains(&b0) {
            if i + 3 < bytes.len()
                && (0x80..=0xBF).contains(&bytes[i + 1])
                && (0x80..=0xBF).contains(&bytes[i + 2])
                && (0x80..=0xBF).contains(&bytes[i + 3])
            {
                i += 4;
            } else {
                invalid_utf8_seqs += 1;
                i += 1;
            }
        } else {
            invalid_utf8_seqs += 1;
            i += 1;
        }
    }

    if utf8_cjk_triplets >= 2 && invalid_utf8_seqs <= 3 {
        (String::from_utf8_lossy(bytes).into_owned(), "UTF-8-lossy")
    } else {
        let (cow, _, _) = GB18030.decode(bytes);
        (cow.into_owned(), "GB18030")
    }
}

fn extract_iso_date(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 10 {
        let head = &s[..10];
        let bytes = head.as_bytes();
        if bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[..4].iter().all(|b| b.is_ascii_digit())
            && bytes[5..7].iter().all(|b| b.is_ascii_digit())
            && bytes[8..10].iter().all(|b| b.is_ascii_digit())
        {
            return head.to_string();
        }
    }
    String::new()
}

#[derive(Debug, Clone)]
struct XerCalendar {
    day_hr: f64,
    workweek_days: i32,
    is_default: bool,
}

#[derive(Debug, Clone)]
struct XerProjectRow {
    proj_id: String,
    short_name: String,
    clndr_id: String,
    plan_start: String,
    is_primary_flag: bool,
}

#[derive(Debug, Clone)]
struct XerWbsNode {
    wbs_id: String,
    proj_id: String,
    parent_wbs_id: String,
    is_proj_root: bool,
    seq_num: i64,
    short_name: String,
    name: String,
    order: usize,
}

#[derive(Debug, Clone)]
struct XerTaskRow {
    task_id: String,
    proj_id: String,
    wbs_id: String,
    clndr_id: String,
    task_type: String,
    status_code: String,
    task_code: String,
    task_name: String,
    target_drtn_hr: Option<f64>,
    remain_drtn_hr: Option<f64>,
    phys_pct: f64,
    start_date: String,
    cstr_type: String,
    cstr_date: String,
    order: usize,
}

#[derive(Debug, Clone)]
struct XerPredRow {
    task_id: String,
    pred_task_id: String,
    pred_type: String,
    lag_hr: f64,
}

#[derive(Debug, Clone, Default)]
struct XerTaskResourceAgg {
    labor_workers: f64,
    nonlabor_qty: f64,
    nonlabor_name: String,
    mat_items: Vec<(String, f64)>,
}

enum EmittedRow<'a> {
    WbsSummary { level: usize, name: String },
    Activity { level: usize, row: &'a XerTaskRow },
}

fn build_col_map(cols: &[&str]) -> HashMap<String, usize> {
    let mut m = HashMap::with_capacity(cols.len());
    for (idx, &name) in cols.iter().enumerate() {
        m.insert(name.trim().to_ascii_lowercase(), idx);
    }
    m
}

fn cell<'a>(vals: &[&'a str], cols: &HashMap<String, usize>, key: &str) -> &'a str {
    cols.get(key)
        .and_then(|&idx| vals.get(idx))
        .map(|s| s.trim())
        .unwrap_or("")
}

pub fn import_primavera_xer(path: &Path, auto_link: bool) -> Result<(ScheduleProject, Value)> {
    let raw = fs::read(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Primavera P6 进度计划");
    import_primavera_xer_bytes(&raw, stem, auto_link)
}

pub fn import_primavera_xer_bytes(
    raw: &[u8],
    fallback_name: &str,
    auto_link: bool,
) -> Result<(ScheduleProject, Value)> {
    let (text, detected_encoding) = decode_xer_bytes(raw);
    let first_non_empty = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if !first_non_empty.starts_with("ERMHDR") && !text.contains("%T\tTASK") {
        bail!("不是有效的 Primavera P6 (.xer) 进度文件（缺少 ERMHDR 文件头或 TASK 工序表）");
    }

    let mut cur_table = String::new();
    let mut cur_cols: HashMap<String, usize> = HashMap::new();

    let mut calendars: HashMap<String, XerCalendar> = HashMap::new();
    let mut projects: Vec<XerProjectRow> = Vec::new();
    let mut wbs_list: Vec<XerWbsNode> = Vec::new();
    let mut tasks_all: Vec<XerTaskRow> = Vec::new();
    let mut preds_all: Vec<XerPredRow> = Vec::new();
    let mut rsrc_types: HashMap<String, (String, String)> = HashMap::new(); // rsrc_id -> (rsrc_type, rsrc_name)
    let mut raw_taskrsrc: Vec<(String, String, f64, f64)> = Vec::new(); // (task_id, rsrc_id, qty_per_hr, target_qty)

    for (line_idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("%T\t") {
            cur_table = rest.trim().to_ascii_uppercase();
            cur_cols.clear();
            continue;
        }
        if let Some(rest) = line.strip_prefix("%F\t") {
            let parts: Vec<&str> = rest.split('\t').collect();
            cur_cols = build_col_map(&parts);
            continue;
        }
        let Some(rest) = line.strip_prefix("%R\t") else {
            continue;
        };
        if cur_cols.is_empty() {
            continue;
        }
        let vals: Vec<&str> = rest.split('\t').collect();

        match cur_table.as_str() {
            "CALENDAR" => {
                let cid = cell(&vals, &cur_cols, "clndr_id");
                if cid.is_empty() {
                    continue;
                }
                let day_hr = cell(&vals, &cur_cols, "day_hr_cnt")
                    .parse::<f64>()
                    .ok()
                    .filter(|&v| (1.0..=24.0).contains(&v))
                    .unwrap_or(8.0);
                let week_hr = cell(&vals, &cur_cols, "week_hr_cnt")
                    .parse::<f64>()
                    .ok()
                    .unwrap_or(56.0);
                let cname = cell(&vals, &cur_cols, "clndr_name");
                let workweek_days = if cname.contains("7天")
                    || cname.contains("7-Day")
                    || cname.contains("连续")
                {
                    7
                } else if cname.contains("6天") || cname.contains("6-Day") {
                    6
                } else if cname.contains("5天")
                    || cname.contains("5-Day")
                    || cname.contains("双休")
                {
                    5
                } else {
                    (week_hr / day_hr).round().clamp(5.0, 7.0) as i32
                };
                let is_default = cell(&vals, &cur_cols, "default_flag").eq_ignore_ascii_case("Y");
                calendars.insert(
                    cid.to_string(),
                    XerCalendar {
                        day_hr,
                        workweek_days,
                        is_default,
                    },
                );
            }
            "PROJECT" => {
                let pid = cell(&vals, &cur_cols, "proj_id");
                if !pid.is_empty() {
                    let is_primary_flag = cell(&vals, &cur_cols, "export_flag")
                        .eq_ignore_ascii_case("Y")
                        || cell(&vals, &cur_cols, "project_flag").eq_ignore_ascii_case("Y");
                    projects.push(XerProjectRow {
                        proj_id: pid.to_string(),
                        short_name: cell(&vals, &cur_cols, "proj_short_name").to_string(),
                        clndr_id: cell(&vals, &cur_cols, "clndr_id").to_string(),
                        plan_start: extract_iso_date(cell(&vals, &cur_cols, "plan_start_date")),
                        is_primary_flag,
                    });
                }
            }
            "PROJWBS" => {
                let wid = cell(&vals, &cur_cols, "wbs_id");
                if !wid.is_empty() {
                    let seq_num = cell(&vals, &cur_cols, "seq_num")
                        .parse::<f64>()
                        .map(|v| v as i64)
                        .unwrap_or(0);
                    wbs_list.push(XerWbsNode {
                        wbs_id: wid.to_string(),
                        proj_id: cell(&vals, &cur_cols, "proj_id").to_string(),
                        parent_wbs_id: cell(&vals, &cur_cols, "parent_wbs_id").to_string(),
                        is_proj_root: cell(&vals, &cur_cols, "proj_node_flag")
                            .eq_ignore_ascii_case("Y"),
                        seq_num,
                        short_name: cell(&vals, &cur_cols, "wbs_short_name").to_string(),
                        name: cell(&vals, &cur_cols, "wbs_name").to_string(),
                        order: line_idx,
                    });
                }
            }
            "TASK" => {
                let tid = cell(&vals, &cur_cols, "task_id");
                if tid.is_empty() {
                    continue;
                }
                let ttype = cell(&vals, &cur_cols, "task_type");
                if ttype.eq_ignore_ascii_case("TT_WBS") {
                    continue;
                }
                let tname = cell(&vals, &cur_cols, "task_name");
                let tcode = cell(&vals, &cur_cols, "task_code");
                if tname.is_empty() && tcode.is_empty() {
                    continue;
                }
                let target_drtn_hr = cell(&vals, &cur_cols, "target_drtn_hr_cnt")
                    .parse::<f64>()
                    .ok();
                let remain_drtn_hr = cell(&vals, &cur_cols, "remain_drtn_hr_cnt")
                    .parse::<f64>()
                    .ok();
                let phys_pct = cell(&vals, &cur_cols, "phys_complete_pct")
                    .parse::<f64>()
                    .unwrap_or(0.0)
                    .clamp(0.0, 100.0);

                let start_date = [
                    "target_start_date",
                    "early_start_date",
                    "act_start_date",
                    "restart_date",
                ]
                .into_iter()
                .map(|k| extract_iso_date(cell(&vals, &cur_cols, k)))
                .find(|s| !s.is_empty())
                .unwrap_or_default();

                tasks_all.push(XerTaskRow {
                    task_id: tid.to_string(),
                    proj_id: cell(&vals, &cur_cols, "proj_id").to_string(),
                    wbs_id: cell(&vals, &cur_cols, "wbs_id").to_string(),
                    clndr_id: cell(&vals, &cur_cols, "clndr_id").to_string(),
                    task_type: ttype.to_string(),
                    status_code: cell(&vals, &cur_cols, "status_code").to_string(),
                    task_code: tcode.to_string(),
                    task_name: if tname.is_empty() {
                        tcode.to_string()
                    } else {
                        tname.to_string()
                    },
                    target_drtn_hr,
                    remain_drtn_hr,
                    phys_pct,
                    start_date,
                    cstr_type: cell(&vals, &cur_cols, "cstr_type").to_string(),
                    cstr_date: extract_iso_date(cell(&vals, &cur_cols, "cstr_date")),
                    order: line_idx,
                });
            }
            "TASKPRED" => {
                let tid = cell(&vals, &cur_cols, "task_id");
                let pid = cell(&vals, &cur_cols, "pred_task_id");
                if !tid.is_empty() && !pid.is_empty() {
                    let lag_hr = cell(&vals, &cur_cols, "lag_hr_cnt")
                        .parse::<f64>()
                        .unwrap_or(0.0);
                    preds_all.push(XerPredRow {
                        task_id: tid.to_string(),
                        pred_task_id: pid.to_string(),
                        pred_type: cell(&vals, &cur_cols, "pred_type").to_string(),
                        lag_hr,
                    });
                }
            }
            "RSRC" => {
                let rid = cell(&vals, &cur_cols, "rsrc_id");
                if !rid.is_empty() {
                    rsrc_types.insert(
                        rid.to_string(),
                        (
                            cell(&vals, &cur_cols, "rsrc_type").to_string(),
                            cell(&vals, &cur_cols, "rsrc_name").to_string(),
                        ),
                    );
                }
            }
            "TASKRSRC" => {
                let tid = cell(&vals, &cur_cols, "task_id");
                if !tid.is_empty() {
                    let rid = cell(&vals, &cur_cols, "rsrc_id").to_string();
                    let q_hr = cell(&vals, &cur_cols, "target_qty_per_hr")
                        .parse::<f64>()
                        .unwrap_or(0.0);
                    let q_tot = cell(&vals, &cur_cols, "target_qty")
                        .parse::<f64>()
                        .unwrap_or(0.0);
                    raw_taskrsrc.push((tid.to_string(), rid, q_hr, q_tot));
                }
            }
            _ => {}
        }
    }

    if tasks_all.is_empty() {
        bail!("未能在该 .xer 文件的 TASK 表中找到有效施工工序");
    }

    // Choose primary project if multiple projects exist in the .xer container
    let mut task_counts_by_proj: HashMap<&str, usize> = HashMap::new();
    for t in &tasks_all {
        *task_counts_by_proj.entry(t.proj_id.as_str()).or_insert(0) += 1;
    }
    let primary_proj_id: String = if task_counts_by_proj.len() <= 1 {
        tasks_all[0].proj_id.clone()
    } else {
        projects
            .iter()
            .filter(|p| task_counts_by_proj.contains_key(p.proj_id.as_str()))
            .max_by_key(|p| {
                (
                    p.is_primary_flag,
                    task_counts_by_proj
                        .get(p.proj_id.as_str())
                        .copied()
                        .unwrap_or(0),
                )
            })
            .map(|p| p.proj_id.clone())
            .unwrap_or_else(|| tasks_all[0].proj_id.clone())
    };

    let selected_proj = projects.iter().find(|p| p.proj_id == primary_proj_id);
    let default_cal = selected_proj
        .and_then(|p| calendars.get(&p.clndr_id))
        .or_else(|| calendars.values().find(|c| c.is_default))
        .cloned()
        .unwrap_or(XerCalendar {
            day_hr: 8.0,
            workweek_days: 7,
            is_default: true,
        });

    let proj_tasks: Vec<&XerTaskRow> = tasks_all
        .iter()
        .filter(|t| t.proj_id == primary_proj_id)
        .collect();
    let proj_wbs: Vec<&XerWbsNode> = wbs_list
        .iter()
        .filter(|w| w.proj_id == primary_proj_id)
        .collect();

    // Aggregate TASKRSRC per task_id
    let mut rsrc_by_task: HashMap<String, XerTaskResourceAgg> = HashMap::new();
    for (tid, rid, q_hr, q_tot) in raw_taskrsrc {
        let (rtype, rname) = rsrc_types
            .get(&rid)
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .unwrap_or(("RT_Labor", ""));
        let agg = rsrc_by_task.entry(tid).or_default();
        if rtype.eq_ignore_ascii_case("RT_Labor") {
            if q_hr > 0.0 {
                agg.labor_workers += q_hr;
            }
        } else if q_tot > 0.0 {
            if agg.nonlabor_qty <= 0.0 {
                agg.nonlabor_qty = q_tot;
                agg.nonlabor_name = rname.to_string();
            }
            agg.mat_items.push((rname.to_string(), q_tot));
        }
    }

    // Reconstruct WBS tree & project title
    let wbs_by_id: HashMap<&str, &XerWbsNode> =
        proj_wbs.iter().map(|w| (w.wbs_id.as_str(), *w)).collect();
    let root_wbs = proj_wbs
        .iter()
        .copied()
        .find(|w| w.is_proj_root)
        .or_else(|| {
            proj_wbs
                .iter()
                .copied()
                .find(|w| !wbs_by_id.contains_key(w.parent_wbs_id.as_str()))
        });

    let project_name = root_wbs
        .map(|w| w.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            selected_proj
                .map(|p| p.short_name.trim())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(fallback_name)
        .to_string();

    let mut tasks_by_wbs: HashMap<&str, Vec<&XerTaskRow>> = HashMap::new();
    for &t in &proj_tasks {
        tasks_by_wbs.entry(t.wbs_id.as_str()).or_default().push(t);
    }
    for list in tasks_by_wbs.values_mut() {
        list.sort_by_key(|t| t.order);
    }

    let mut children_by_wbs: HashMap<&str, Vec<&XerWbsNode>> = HashMap::new();
    let mut top_wbs: Vec<&XerWbsNode> = Vec::new();
    for &w in &proj_wbs {
        if wbs_by_id.contains_key(w.parent_wbs_id.as_str()) && w.parent_wbs_id != w.wbs_id {
            children_by_wbs
                .entry(w.parent_wbs_id.as_str())
                .or_default()
                .push(w);
        } else {
            top_wbs.push(w);
        }
    }
    let sort_wbs = |slice: &mut Vec<&XerWbsNode>| {
        slice.sort_by_key(|w| (w.seq_num, w.order));
    };
    sort_wbs(&mut top_wbs);
    for list in children_by_wbs.values_mut() {
        sort_wbs(list);
    }

    // Mark active WBS nodes (those containing at least one descendant task)
    fn mark_active<'a>(
        wid: &'a str,
        children_by_wbs: &HashMap<&'a str, Vec<&'a XerWbsNode>>,
        tasks_by_wbs: &HashMap<&'a str, Vec<&'a XerTaskRow>>,
        active: &mut HashSet<&'a str>,
        visiting: &mut HashSet<&'a str>,
    ) -> bool {
        if !visiting.insert(wid) {
            return false;
        }
        let mut has = tasks_by_wbs.get(wid).is_some_and(|v| !v.is_empty());
        if let Some(kids) = children_by_wbs.get(wid) {
            for k in kids {
                if mark_active(
                    k.wbs_id.as_str(),
                    children_by_wbs,
                    tasks_by_wbs,
                    active,
                    visiting,
                ) {
                    has = true;
                }
            }
        }
        if has {
            active.insert(wid);
        }
        has
    }

    let mut active_wbs: HashSet<&str> = HashSet::new();
    let mut visiting_wbs: HashSet<&str> = HashSet::new();
    for w in &top_wbs {
        mark_active(
            w.wbs_id.as_str(),
            &children_by_wbs,
            &tasks_by_wbs,
            &mut active_wbs,
            &mut visiting_wbs,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_wbs_subtree<'a>(
        w: &'a XerWbsNode,
        level: usize,
        skip_self_summary: bool,
        active_wbs: &HashSet<&'a str>,
        children_by_wbs: &HashMap<&'a str, Vec<&'a XerWbsNode>>,
        tasks_by_wbs: &HashMap<&'a str, Vec<&'a XerTaskRow>>,
        emitted_task_ids: &mut HashSet<&'a str>,
        out: &mut Vec<EmittedRow<'a>>,
    ) {
        if !active_wbs.contains(w.wbs_id.as_str()) {
            return;
        }
        let child_level = if skip_self_summary {
            level
        } else {
            let label = if !w.name.trim().is_empty() {
                w.name.trim().to_string()
            } else if !w.short_name.trim().is_empty() {
                w.short_name.trim().to_string()
            } else {
                format!("分部 {}", w.wbs_id)
            };
            let clamped = level.clamp(1, 5);
            out.push(EmittedRow::WbsSummary {
                level: clamped,
                name: label,
            });
            (clamped + 1).min(6)
        };

        if let Some(tlist) = tasks_by_wbs.get(w.wbs_id.as_str()) {
            for &t in tlist {
                if emitted_task_ids.insert(t.task_id.as_str()) {
                    out.push(EmittedRow::Activity {
                        level: child_level.clamp(1, 6),
                        row: t,
                    });
                }
            }
        }
        if let Some(kids) = children_by_wbs.get(w.wbs_id.as_str()) {
            for &k in kids {
                emit_wbs_subtree(
                    k,
                    child_level,
                    false,
                    active_wbs,
                    children_by_wbs,
                    tasks_by_wbs,
                    emitted_task_ids,
                    out,
                );
            }
        }
    }

    let mut emitted: Vec<EmittedRow<'_>> = Vec::new();
    let mut emitted_task_ids: HashSet<&str> = HashSet::new();
    let skip_single_root = top_wbs.len() == 1 && top_wbs[0].is_proj_root;
    for &w in &top_wbs {
        emit_wbs_subtree(
            w,
            1,
            skip_single_root && w.is_proj_root,
            &active_wbs,
            &children_by_wbs,
            &tasks_by_wbs,
            &mut emitted_task_ids,
            &mut emitted,
        );
    }
    for &t in &proj_tasks {
        if emitted_task_ids.insert(t.task_id.as_str()) {
            emitted.push(EmittedRow::Activity { level: 1, row: t });
        }
    }

    let mut task_id_to_seq: HashMap<&str, usize> = HashMap::new();
    let mut task_id_to_day_hr: HashMap<&str, f64> = HashMap::new();
    let mut leaf_start_dates: Vec<&str> = Vec::new();

    for (idx, item) in emitted.iter().enumerate() {
        if let EmittedRow::Activity { row, .. } = item {
            let seq = idx + 1;
            let day_hr = calendars
                .get(&row.clndr_id)
                .map(|c| c.day_hr)
                .unwrap_or(default_cal.day_hr);
            task_id_to_seq.insert(row.task_id.as_str(), seq);
            task_id_to_day_hr.insert(row.task_id.as_str(), day_hr);
            if !row.start_date.is_empty() {
                leaf_start_dates.push(row.start_date.as_str());
            }
        }
    }

    leaf_start_dates.sort_unstable();
    let proj_start = leaf_start_dates
        .first()
        .copied()
        .map(str::to_string)
        .or_else(|| {
            selected_proj
                .map(|p| p.plan_start.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "2027-03-01".to_string());

    let mut preds_by_seq: HashMap<usize, Vec<String>> = HashMap::new();
    let mut total_links = 0usize;
    for pr in &preds_all {
        let Some(&p_seq) = task_id_to_seq.get(pr.pred_task_id.as_str()) else {
            continue;
        };
        let Some(&s_seq) = task_id_to_seq.get(pr.task_id.as_str()) else {
            continue;
        };
        if p_seq == s_seq {
            continue;
        }
        let succ_day_hr = task_id_to_day_hr
            .get(pr.task_id.as_str())
            .copied()
            .unwrap_or(default_cal.day_hr);
        let rel = match pr.pred_type.to_ascii_uppercase().as_str() {
            "PR_SS" | "SS" => "SS",
            "PR_FF" | "FF" => "FF",
            "PR_SF" | "SF" => "SF",
            _ => "FS",
        };
        let lag_days = (pr.lag_hr / succ_day_hr).round() as i32;
        let code = PredecessorLink {
            target_seq: p_seq,
            rel: rel.to_string(),
            lag: lag_days,
        }
        .format_code();
        let entry = preds_by_seq.entry(s_seq).or_default();
        if !entry.contains(&code) {
            entry.push(code);
            total_links += 1;
        }
    }

    let mut out_tasks: Vec<ScheduleTask> = Vec::with_capacity(emitted.len());
    for (idx, item) in emitted.into_iter().enumerate() {
        let seq = idx + 1;
        match item {
            EmittedRow::WbsSummary { level, name } => {
                out_tasks.push(ScheduleTask {
                    seq,
                    name,
                    level,
                    duration: 1,
                    ..ScheduleTask::default()
                });
            }
            EmittedRow::Activity { level, row } => {
                let day_hr = task_id_to_day_hr
                    .get(row.task_id.as_str())
                    .copied()
                    .unwrap_or(default_cal.day_hr);
                let raw_hr = row
                    .target_drtn_hr
                    .or(row.remain_drtn_hr)
                    .unwrap_or(day_hr)
                    .max(0.0);
                let is_mile = row.task_type.eq_ignore_ascii_case("TT_Mile")
                    || row.task_type.eq_ignore_ascii_case("TT_FinMile")
                    || raw_hr == 0.0;
                let duration = if is_mile {
                    0
                } else {
                    (raw_hr / day_hr).round().max(1.0) as i32
                };

                let progress_pct = if row.status_code.eq_ignore_ascii_case("TK_Complete") {
                    100.0
                } else if row.phys_pct > 0.0 {
                    row.phys_pct
                } else if row.status_code.eq_ignore_ascii_case("TK_Active") && raw_hr > 0.0 {
                    let rem = row.remain_drtn_hr.unwrap_or(raw_hr).clamp(0.0, raw_hr);
                    ((1.0 - rem / raw_hr) * 100.0).round().clamp(0.0, 99.0)
                } else {
                    0.0
                };

                let pred_str = preds_by_seq
                    .remove(&seq)
                    .map(|v| v.join(", "))
                    .unwrap_or_default();

                let has_start_cstr = matches!(
                    row.cstr_type.as_str(),
                    "CS_MSO" | "CS_MSOA" | "CS_SNET" | "CS_MANDSTART"
                ) && !row.cstr_date.is_empty();
                let fixed_start = if has_start_cstr && row.cstr_date > proj_start {
                    row.cstr_date.clone()
                } else if pred_str.is_empty()
                    && !row.start_date.is_empty()
                    && row.start_date > proj_start
                {
                    row.start_date.clone()
                } else {
                    String::new()
                };

                let r_agg = rsrc_by_task.get(&row.task_id);
                let workers_per_shift = r_agg
                    .map(|r| r.labor_workers.round() as i32)
                    .unwrap_or(0)
                    .max(0);
                let (quantity, numeric_qty) = match r_agg {
                    Some(r) if r.nonlabor_qty > 0.0 => {
                        let q_str = if r.nonlabor_name.is_empty() {
                            fmt_g(r.nonlabor_qty)
                        } else {
                            format!("{} {}", fmt_g(r.nonlabor_qty), r.nonlabor_name)
                        };
                        (q_str, r.nonlabor_qty)
                    }
                    _ => (String::new(), 0.0),
                };

                let mut parsed_resources: Vec<TaskResourceItem> = Vec::new();
                if let Some(r) = r_agg {
                    for (raw_rname, rq) in &r.mat_items {
                        if *rq <= 0.0 {
                            continue;
                        }
                        let (clean_nm, raw_u) = if let Some((n_part, u_part)) =
                            raw_rname.rsplit_once('(').or_else(|| raw_rname.rsplit_once('（'))
                        {
                            let u_clean = u_part.trim_end_matches([')', '）']).trim();
                            (n_part.trim().to_string(), normalize_resource_unit(u_clean))
                        } else {
                            (raw_rname.trim().to_string(), String::new())
                        };
                        let cat = classify_engineering_category(&row.task_name, &clean_nm, &raw_u);
                        let (_, canon_u, _, _) = canonical_intensity_meta(&cat, &raw_u);
                        let final_u = if raw_u.is_empty() { canon_u } else { raw_u };
                        parsed_resources.push(TaskResourceItem {
                            category: cat,
                            name: if clean_nm.is_empty() {
                                row.task_name.clone()
                            } else {
                                clean_nm
                            },
                            unit: final_u,
                            quantity: *rq,
                        });
                    }
                }
                let (quantity, numeric_qty, unit) = if let Some(first_r) = parsed_resources.first()
                {
                    (
                        format!("{}{}", fmt_g(first_r.quantity), first_r.unit),
                        first_r.quantity,
                        first_r.unit.clone(),
                    )
                } else {
                    (quantity, numeric_qty, String::new())
                };

                let note = if row.task_code.is_empty() {
                    String::new()
                } else {
                    format!("作业代码:{}", row.task_code)
                };

                out_tasks.push(ScheduleTask {
                    seq,
                    name: row.task_name.clone(),
                    wbs: String::new(),
                    level,
                    duration,
                    quantity,
                    numeric_qty,
                    unit,
                    productivity: 0.0,
                    auto_duration: false,
                    predecessors: pred_str,
                    fixed_start,
                    workers_per_shift,
                    shifts: 1,
                    equipment: String::new(),
                    progress_pct,
                    milestone: is_mile,
                    note,
                    resources: parsed_resources,
                    ..ScheduleTask::default()
                });
            }
        }
    }

    let mut auto_linked = 0usize;
    if total_links == 0 && auto_link {
        auto_linked = auto_link_bare_tasks(&mut out_tasks, None, None);
    }

    let meta = ProjectMeta {
        project_name,
        start_date: proj_start,
        workweek_days: default_cal.workweek_days,
        ..ProjectMeta::default()
    };

    let report = json!({
        "format": "primavera-p6-xer",
        "encoding": detected_encoding,
        "imported_tasks": out_tasks.len(),
        "imported_activities": proj_tasks.len(),
        "imported_links": total_links,
        "auto_linked_tasks": auto_linked,
        "day_hours": default_cal.day_hr,
        "workweek_days": default_cal.workweek_days,
    });

    Ok((
        ScheduleProject {
            meta,
            tasks: out_tasks,
        },
        report,
    ))
}

fn sanitize_xer_field(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn extract_existing_task_code(note: &str) -> Option<String> {
    for part in note.split(['|', ';', '；']) {
        let trimmed = part.trim();
        if let Some(code) = trimmed
            .strip_prefix("作业代码:")
            .or_else(|| trimmed.strip_prefix("作业代码："))
        {
            let clean = sanitize_xer_field(code);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn first_leaf_under(
    seq: usize,
    by_seq: &HashMap<usize, &ComputedTask>,
    pick_last: bool,
) -> Option<usize> {
    let t = by_seq.get(&seq)?;
    if !t.is_summary {
        return Some(t.seq);
    }
    if t.children_seqs.is_empty() {
        return None;
    }
    if pick_last {
        for &ch in t.children_seqs.iter().rev() {
            if let Some(leaf) = first_leaf_under(ch, by_seq, true) {
                return Some(leaf);
            }
        }
    } else {
        for &ch in &t.children_seqs {
            if let Some(leaf) = first_leaf_under(ch, by_seq, false) {
                return Some(leaf);
            }
        }
    }
    None
}

/// Build an authentic Primavera P6 (`ERMHDR 22.12`) `.xer` exchange file string
/// containing `CURRTYPE`, `FINTMPL`, `OBS`, `PROJECT`, `CALENDAR`, `PROJWBS`,
/// `RSRC`, `TASK`, `TASKPRED`, `TASKRSRC`, and `%E`.
pub fn build_primavera_xer_string(sched: &ComputedSchedule) -> String {
    let proj_id = 1000usize;
    let clndr_id = 6590usize;
    let root_wbs_id = 2000usize;
    let labor_rsrc_id = 9001usize;
    let day_hr = 8i32;
    let workweek = sched.meta.workweek_days.clamp(5, 7);
    let week_hr = workweek * day_hr;
    let cal_name = match workweek {
        5 => "5天工作制",
        6 => "6天工作制",
        _ => "7天工作制",
    };
    let proj_title = {
        let s = sanitize_xer_field(&sched.meta.project_name);
        if s.is_empty() {
            "工程施工进度计划".to_string()
        } else {
            s
        }
    };
    let short_code: String = {
        let ascii: String = sanitize_xer_field(&sched.meta.drawing_no)
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(18)
            .collect();
        if ascii.is_empty() {
            "OPENZEBRA-P6".to_string()
        } else {
            ascii
        }
    };

    // Build P6 clndr_data S-expression (1=Sunday .. 7=Saturday)
    let mut dow_entries = String::new();
    for d in 1..=7 {
        let is_work = match workweek {
            5 => (2..=6).contains(&d),
            6 => (2..=7).contains(&d),
            _ => true,
        };
        if is_work {
            dow_entries.push_str(&format!("(0||{}()((0||0(s|08:00|f|16:00)())))", d));
        } else {
            dow_entries.push_str(&format!("(0||{}()())", d));
        }
    }
    let clndr_data = format!(
        "(0||CalendarData()((0||DaysOfWeek()({}))(0||Exceptions()())))",
        dow_entries
    );

    let mut lines: Vec<String> = Vec::with_capacity(sched.tasks.len() * 3 + 40);
    lines.push(format!(
        "ERMHDR\t22.12\t{}\tProject\tADMIN\tAdministrator\tdbxDatabaseNoName\tProject Management\tCNY",
        sched.start_date
    ));

    // 1. CURRTYPE
    lines.extend([
        "%T\tCURRTYPE".to_string(),
        "%F\tcurr_id\tdecimal_digit_cnt\tcurr_symbol\tdecimal_symbol\tdigit_group_symbol\tpos_curr_fmt_type\tneg_curr_fmt_type\tcurr_type\tcurr_short_name\tgroup_digit_cnt\tbase_exch_rate".to_string(),
        "%R\t1\t2\t￥\t.\t,\t#1.1\t(#1.1)\tChinese Yuan\tCNY\t3\t1".to_string(),
    ]);

    // 2. FINTMPL
    lines.extend([
        "%T\tFINTMPL".to_string(),
        "%F\tfintmpl_id\tfintmpl_name\tdefault_flag".to_string(),
        "%R\t1\tDefault\tY".to_string(),
    ]);

    // 3. OBS
    lines.extend([
        "%T\tOBS".to_string(),
        "%F\tobs_id\tparent_obs_id\tseq_num\tobs_name".to_string(),
        "%R\t1\t\t1\tEnterprise".to_string(),
    ]);

    // 4. PROJECT
    lines.extend([
        "%T\tPROJECT".to_string(),
        "%F\tproj_id\tfy_start_month_num\trsrc_self_add_flag\tallow_complete_flag\trsrc_multi_assign_flag\tcheckout_flag\tproject_flag\texport_flag\tstep_complete_flag\tcost_qty_recalc_flag\tbatch_sum_flag\tname_sep_char\tdef_complete_pct_type\tproj_short_name\tclndr_id\ttask_code_base\ttask_code_step\tpriority_num\twbs_max_sum_level\tstrgy_priority_num\tcritical_drtn_hr_cnt\tdef_cost_per_qty\tplan_start_date\tfintmpl_id".to_string(),
        format!(
            "%R\t{}\t1\tY\tY\tY\tN\tY\tY\tN\tN\tY\t.\tCP_Drtn\t{}\t{}\t1000\t10\t10\t2\t500\t0\t0.0000\t{} 08:00\t1",
            proj_id, short_code, clndr_id, sched.start_date
        ),
    ]);

    // 5. CALENDAR
    lines.extend([
        "%T\tCALENDAR".to_string(),
        "%F\tclndr_id\tdefault_flag\tclndr_name\tproj_id\tclndr_type\tday_hr_cnt\tweek_hr_cnt\tmonth_hr_cnt\tyear_hr_cnt\trsrc_private\tclndr_data".to_string(),
        format!(
            "%R\t{}\tY\t{}\t{}\tCA_Project\t{}\t{}\t240\t2920\tN\t{}",
            clndr_id, cal_name, proj_id, day_hr, week_hr, clndr_data
        ),
    ]);

    // 6. PROJWBS (Root + every summary task)
    lines.extend([
        "%T\tPROJWBS".to_string(),
        "%F\twbs_id\tproj_id\tobs_id\tseq_num\test_wt\tproj_node_flag\tsum_data_flag\tstatus_code\twbs_short_name\twbs_name\tparent_wbs_id".to_string(),
        format!(
            "%R\t{}\t{}\t1\t1\t1\tY\tN\tWS_Open\t{}\t{}\t",
            root_wbs_id, proj_id, short_code, proj_title
        ),
    ]);

    let by_seq: HashMap<usize, &ComputedTask> = sched.tasks.iter().map(|t| (t.seq, t)).collect();
    for t in &sched.tasks {
        if t.is_summary {
            let wid = root_wbs_id + t.seq;
            let parent_wid = if t.parent_seq > 0
                && by_seq.get(&t.parent_seq).is_some_and(|p| p.is_summary)
            {
                root_wbs_id + t.parent_seq
            } else {
                root_wbs_id
            };
            let short = if t.wbs.trim().is_empty() {
                format!("W{}", t.seq)
            } else {
                sanitize_xer_field(&t.wbs)
            };
            let wname = {
                let s = sanitize_xer_field(&t.name);
                if s.is_empty() {
                    format!("分部 {}", t.seq)
                } else {
                    s
                }
            };
            lines.push(format!(
                "%R\t{}\t{}\t1\t{}\t1\tN\tN\tWS_Open\t{}\t{}\t{}",
                wid,
                proj_id,
                t.seq * 10,
                short,
                wname,
                parent_wid
            ));
        }
    }

    // 7. RSRC (labor + material engineering quantities)
    let has_labor = sched
        .tasks
        .iter()
        .any(|t| !t.is_summary && t.workers_per_shift > 0);
    let mut mat_catalog: Vec<(String, String)> = Vec::new();
    let mut mat_id_map: HashMap<(String, String), usize> = HashMap::new();
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        for r in &t.resources {
            if r.quantity <= 0.0 {
                continue;
            }
            let key = (
                sanitize_xer_field(&r.name),
                sanitize_xer_field(&r.unit),
            );
            if !mat_id_map.contains_key(&key) {
                let rid = 9101 + mat_catalog.len();
                mat_id_map.insert(key.clone(), rid);
                mat_catalog.push(key);
            }
        }
    }
    if has_labor || !mat_catalog.is_empty() {
        lines.extend([
            "%T\tRSRC".to_string(),
            "%F\trsrc_id\trsrc_short_name\trsrc_name\trsrc_type\tclndr_id\tcurr_id\tactive_flag\tauto_compute_act_flag\tdef_qty_per_hr".to_string(),
        ]);
        if has_labor {
            lines.push(format!(
                "%R\t{}\tCREW\t综合施工班组\tRT_Labor\t{}\t1\tY\tY\t1",
                labor_rsrc_id, clndr_id
            ));
        }
        for (idx, (m_name, m_unit)) in mat_catalog.iter().enumerate() {
            let rid = 9101 + idx;
            let disp = if m_unit.is_empty() {
                m_name.clone()
            } else {
                format!("{}({})", m_name, m_unit)
            };
            lines.push(format!(
                "%R\t{}\tMAT{}\t{}\tRT_Mat\t{}\t1\tY\tY\t1",
                rid,
                idx + 1,
                disp,
                clndr_id
            ));
        }
    }

    // 8. TASK
    lines.extend([
        "%T\tTASK".to_string(),
        "%F\ttask_id\tproj_id\twbs_id\tclndr_id\tphys_complete_pct\tcomplete_pct_type\ttask_type\tduration_type\tstatus_code\ttask_code\ttask_name\ttotal_float_hr_cnt\tfree_float_hr_cnt\tremain_drtn_hr_cnt\ttarget_drtn_hr_cnt\ttarget_start_date\ttarget_end_date\tearly_start_date\tearly_end_date\tact_start_date\tact_end_date\tcstr_type\tcstr_date".to_string(),
    ]);

    let mut used_codes: HashSet<String> = HashSet::new();
    let mut next_code_num = 1000usize;
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        let tid = 10000 + t.seq;
        let wid = if t.parent_seq > 0 && by_seq.get(&t.parent_seq).is_some_and(|p| p.is_summary) {
            root_wbs_id + t.parent_seq
        } else {
            root_wbs_id
        };
        let is_mile = t.milestone || t.duration <= 0;
        let ttype = if is_mile { "TT_FinMile" } else { "TT_Task" };
        let pct = t.progress_pct.clamp(0.0, 100.0);
        let status = if pct >= 100.0 {
            "TK_Complete"
        } else if pct > 0.0 {
            "TK_Active"
        } else {
            "TK_NotStart"
        };
        let target_hr = if is_mile { 0 } else { t.duration.max(1) * day_hr };
        let remain_hr = if pct >= 100.0 {
            0
        } else {
            ((target_hr as f64) * (1.0 - pct / 100.0)).round() as i32
        };

        let mut tcode = extract_existing_task_code(&t.note).unwrap_or_default();
        if tcode.is_empty() || used_codes.contains(&tcode) {
            loop {
                let cand = format!("A{}", next_code_num);
                next_code_num += 10;
                if !used_codes.contains(&cand) {
                    tcode = cand;
                    break;
                }
            }
        }
        used_codes.insert(tcode.clone());

        let tname = {
            let s = sanitize_xer_field(&t.name);
            if s.is_empty() {
                format!("工序 {}", t.seq)
            } else {
                s
            }
        };
        let tf_hr = t.tf * day_hr;
        let ff_hr = t.ff * day_hr;
        let s_dt = format!("{} 08:00", t.start_date);
        let e_dt = format!("{} 16:00", t.end_date);
        let act_s = if pct > 0.0 { s_dt.as_str() } else { "" };
        let act_e = if pct >= 100.0 { e_dt.as_str() } else { "" };
        let (cstr_type, cstr_dt) = if t.links.is_empty() && t.start_date > sched.start_date {
            ("CS_MSOA", s_dt.clone())
        } else {
            ("", String::new())
        };

        lines.push(format!(
            "%R\t{}\t{}\t{}\t{}\t{}\tCP_Drtn\t{}\tDT_FixedDUR2\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            tid,
            proj_id,
            wid,
            clndr_id,
            fmt_g(pct),
            ttype,
            status,
            tcode,
            tname,
            tf_hr,
            ff_hr,
            remain_hr,
            target_hr,
            s_dt,
            e_dt,
            s_dt,
            e_dt,
            act_s,
            act_e,
            cstr_type,
            cstr_dt
        ));
    }

    // 9. TASKPRED (resolve summary targets down to concrete leaf tasks)
    lines.extend([
        "%T\tTASKPRED".to_string(),
        "%F\ttask_pred_id\ttask_id\tpred_task_id\tproj_id\tpred_proj_id\tpred_type\tlag_hr_cnt"
            .to_string(),
    ]);
    let mut pred_id = 1usize;
    let mut seen_edges: HashSet<(usize, usize, String, i32)> = HashSet::new();
    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        // Collect direct links, or inherited ancestor summary links if leaf has none
        let mut eff_links: Vec<&PredecessorLink> = t.links.iter().collect();
        if eff_links.is_empty() {
            let mut cur_p = t.parent_seq;
            while cur_p > 0 {
                if let Some(pt) = by_seq.get(&cur_p) {
                    if !pt.links.is_empty() {
                        let first_leaf = first_leaf_under(pt.seq, &by_seq, false);
                        if first_leaf == Some(t.seq) {
                            eff_links.extend(pt.links.iter());
                        }
                        break;
                    }
                    cur_p = pt.parent_seq;
                } else {
                    break;
                }
            }
        }

        for lk in eff_links {
            let pick_last = matches!(lk.rel.as_str(), "FS" | "FF");
            let Some(pred_leaf_seq) = first_leaf_under(lk.target_seq, &by_seq, pick_last) else {
                continue;
            };
            if pred_leaf_seq == t.seq {
                continue;
            }
            let p_type = match lk.rel.as_str() {
                "SS" => "PR_SS",
                "FF" => "PR_FF",
                "SF" => "PR_SF",
                _ => "PR_FS",
            };
            let lag_hr = lk.lag * day_hr;
            let edge_key = (t.seq, pred_leaf_seq, p_type.to_string(), lag_hr);
            if !seen_edges.insert(edge_key) {
                continue;
            }
            lines.push(format!(
                "%R\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                pred_id,
                10000 + t.seq,
                10000 + pred_leaf_seq,
                proj_id,
                proj_id,
                p_type,
                lag_hr
            ));
            pred_id += 1;
        }
    }

    // 10. TASKRSRC
    if has_labor || !mat_catalog.is_empty() {
        lines.extend([
            "%T\tTASKRSRC".to_string(),
            "%F\ttaskrsrc_id\ttask_id\tproj_id\trsrc_id\trsrc_type\ttarget_qty_per_hr\ttarget_qty"
                .to_string(),
        ]);
        let mut tr_id = 1usize;
        for t in &sched.tasks {
            if t.is_summary {
                continue;
            }
            let hrs = (t.duration.max(1) * day_hr) as f64;
            if t.workers_per_shift > 0 {
                let tot_qty = t.workers_per_shift * (t.duration.max(1) * day_hr);
                lines.push(format!(
                    "%R\t{}\t{}\t{}\t{}\tRT_Labor\t{}\t{}",
                    tr_id,
                    10000 + t.seq,
                    proj_id,
                    labor_rsrc_id,
                    t.workers_per_shift,
                    tot_qty
                ));
                tr_id += 1;
            }
            for r in &t.resources {
                if r.quantity <= 0.0 {
                    continue;
                }
                let key = (
                    sanitize_xer_field(&r.name),
                    sanitize_xer_field(&r.unit),
                );
                if let Some(&rid) = mat_id_map.get(&key) {
                    let q_hr = ((r.quantity / hrs.max(1.0)) * 1000.0).round() / 1000.0;
                    lines.push(format!(
                        "%R\t{}\t{}\t{}\t{}\tRT_Mat\t{}\t{}",
                        tr_id,
                        10000 + t.seq,
                        proj_id,
                        rid,
                        fmt_g(q_hr),
                        fmt_g(r.quantity)
                    ));
                    tr_id += 1;
                }
            }
        }
    }

    lines.push("%E".to_string());
    lines.push(String::new());
    lines.join("\r\n")
}

pub fn export_primavera_xer(sched: &ComputedSchedule, out_path: &Path) -> Result<PathBuf> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let content = build_primavera_xer_string(sched);
    fs::write(out_path, content.as_bytes())?;
    Ok(out_path.to_path_buf())
}
