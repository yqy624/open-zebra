//! Module C: Master Schedule (`P6 .xer / MS Project .mpp`) <-> Special Construction Plan
//! Sub-Schedule Extractor, Milestone Redline Anchor, and Coarse-to-Fine Process Refiner.

use std::collections::{HashMap, HashSet};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cpm::{compute_schedule, parse_predecessor_links, ComputedSchedule};
use crate::models::{
    MasterBaselineAnchor, PredecessorLink, ProjectMeta, ScheduleProject, ScheduleTask,
    TaskResourceItem,
};
use crate::util::fmt_g;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WbsBranchInfo {
    pub seq: usize,
    pub wbs: String,
    pub level: usize,
    pub name: String,
    pub leaf_count: usize,
    pub start_date: String,
    pub end_date: String,
    pub calendar_days: i32,
    pub critical_leaf_count: usize,
}

pub fn list_wbs_branches(sched: &ComputedSchedule) -> Vec<WbsBranchInfo> {
    let mut out = Vec::new();
    for t in &sched.tasks {
        if !t.is_summary {
            continue;
        }
        // Count all descendant leaf tasks
        let mut leaf_cnt = 0usize;
        let mut crit_cnt = 0usize;
        let mut stack = t.children_seqs.clone();
        while let Some(cs) = stack.pop() {
            if let Some(child) = sched.tasks.get(cs - 1) {
                if child.is_summary {
                    stack.extend(child.children_seqs.iter().copied());
                } else {
                    leaf_cnt += 1;
                    if child.is_critical {
                        crit_cnt += 1;
                    }
                }
            }
        }
        out.push(WbsBranchInfo {
            seq: t.seq,
            wbs: t.wbs.clone(),
            level: t.level,
            name: t.name.clone(),
            leaf_count: leaf_cnt,
            start_date: t.start_date.clone(),
            end_date: t.end_date.clone(),
            calendar_days: t.calendar_days,
            critical_leaf_count: crit_cnt,
        });
    }
    out
}

/// Extract an independent Special Construction Plan sub-schedule from a Master Schedule
/// by WBS summary `seq`, exact `wbs` code, or branch keyword substring.
pub fn extract_wbs_subproject(
    master: &ScheduleProject,
    selector: &str,
    lock_master_milestones: bool,
) -> Result<(ScheduleProject, Value)> {
    let master_sched = compute_schedule(master);
    if master_sched.tasks.is_empty() {
        bail!("总控进度计划为空，无法抽取子网");
    }

    let sel = selector.trim();
    if sel.is_empty() {
        bail!("请指定要抽取的 WBS 分部序号、WBS 编码或分项关键词");
    }

    // Resolve root summary task (or matching WBS prefix / keyword subset)
    let root_opt = if let Ok(sq) = sel.parse::<usize>() {
        master_sched
            .tasks
            .iter()
            .find(|t| t.seq == sq)
            .or_else(|| master_sched.tasks.iter().find(|t| t.wbs == sel))
    } else {
        master_sched
            .tasks
            .iter()
            .find(|t| t.wbs == sel)
            .or_else(|| {
                master_sched
                    .tasks
                    .iter()
                    .find(|t| t.is_summary && t.name.contains(sel))
            })
            .or_else(|| master_sched.tasks.iter().find(|t| t.name.contains(sel)))
    };

    let selected_seqs: Vec<usize> = if let Some(root) = root_opt {
        if root.is_summary {
            let mut set = HashSet::new();
            set.insert(root.seq);
            let mut stack = root.children_seqs.clone();
            while let Some(cs) = stack.pop() {
                if set.insert(cs) {
                    if let Some(ch) = master_sched.tasks.get(cs - 1) {
                        stack.extend(ch.children_seqs.iter().copied());
                    }
                }
            }
            let mut ordered: Vec<usize> = set.into_iter().collect();
            ordered.sort_unstable();
            ordered
        } else {
            // Collect all tasks matching keyword
            let mut m: Vec<usize> = master_sched
                .tasks
                .iter()
                .filter(|t| !t.is_summary && t.name.contains(sel))
                .map(|t| t.seq)
                .collect();
            if m.is_empty() {
                m.push(root.seq);
            }
            m
        }
    } else {
        bail!("未在总控计划中找到匹配「{}」的 WBS 分部或工序", sel);
    };

    let sel_set: HashSet<usize> = selected_seqs.iter().copied().collect();
    let first_ct = &master_sched.tasks[selected_seqs[0] - 1];
    let branch_name = first_ct
        .name
        .trim_start_matches(|c: char| {
            matches!(
                c,
                '一' | '二' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '、' | '.' | ' '
            )
        })
        .trim()
        .to_string();
    let clean_branch = if branch_name.is_empty() {
        first_ct.name.clone()
    } else {
        branch_name
    };

    // Compute exact master window across extracted leaf tasks
    let leaf_cts: Vec<_> = selected_seqs
        .iter()
        .map(|&s| &master_sched.tasks[s - 1])
        .filter(|t| !t.is_summary)
        .collect();
    if leaf_cts.is_empty() {
        bail!("所选分部下无有效作业子工序");
    }

    let branch_start = leaf_cts
        .iter()
        .map(|t| t.start_date.as_str())
        .min()
        .unwrap_or(&master_sched.start_date)
        .to_string();
    let branch_end = leaf_cts
        .iter()
        .map(|t| t.end_date.as_str())
        .max()
        .unwrap_or(&master_sched.end_date)
        .to_string();
    let d1 = crate::util::parse_date(&branch_start, None);
    let d2 = crate::util::parse_date(&branch_end, Some(d1));
    let branch_cal_days = ((d2 - d1).num_days() as i32 + 1).max(1);

    let min_level = selected_seqs
        .iter()
        .map(|&s| master.tasks[s - 1].level)
        .min()
        .unwrap_or(1)
        .max(1);

    // Build old_seq -> new_seq mapping (if lock_master_milestones, we reserve seq 1 for interface handoff if external predecessors exist)
    let mut external_pred_count = 0usize;
    for &old_s in &selected_seqs {
        let ct = &master_sched.tasks[old_s - 1];
        for lk in &ct.links {
            if !sel_set.contains(&lk.target_seq) {
                external_pred_count += 1;
            }
        }
    }

    let insert_handoff_ms = lock_master_milestones && external_pred_count > 0;
    let seq_shift = if insert_handoff_ms { 1usize } else { 0usize };

    let mut old_to_new: HashMap<usize, usize> = HashMap::new();
    for (idx, &old_s) in selected_seqs.iter().enumerate() {
        old_to_new.insert(old_s, idx + 1 + seq_shift);
    }

    let mut new_tasks: Vec<ScheduleTask> = Vec::new();
    if insert_handoff_ms {
        new_tasks.push(ScheduleTask {
            seq: 1,
            name: format!("总控前置接口移交（受控起点 {}）", branch_start),
            wbs: String::new(),
            level: 1,
            duration: 0,
            milestone: true,
            note: format!("承接总控计划 {} 项外部前置工序移交", external_pred_count),
            ..ScheduleTask::default()
        });
    }

    for &old_s in &selected_seqs {
        let raw_t = &master.tasks[old_s - 1];
        let ct = &master_sched.tasks[old_s - 1];
        let new_seq = old_to_new[&old_s];
        let rebased_lvl = (raw_t.level.saturating_sub(min_level) + 1).clamp(1, 6);

        let mut new_links: Vec<PredecessorLink> = Vec::new();
        let mut had_external = false;
        for lk in &ct.links {
            if let Some(&mapped_seq) = old_to_new.get(&lk.target_seq) {
                new_links.push(PredecessorLink {
                    target_seq: mapped_seq,
                    rel: lk.rel.clone(),
                    lag: lk.lag,
                });
            } else {
                had_external = true;
            }
        }

        let mut fixed_s = raw_t.fixed_start.clone();
        if !ct.is_summary && new_links.is_empty() {
            if insert_handoff_ms && had_external {
                new_links.push(PredecessorLink {
                    target_seq: 1,
                    rel: "FS".to_string(),
                    lag: 0,
                });
            }
            if lock_master_milestones && ct.start_date > branch_start && fixed_s.is_empty() {
                fixed_s = ct.start_date.clone();
            }
        }

        let pred_str = new_links
            .iter()
            .map(|l| l.format_code())
            .collect::<Vec<_>>()
            .join(", ");

        new_tasks.push(ScheduleTask {
            seq: new_seq,
            name: raw_t.name.clone(),
            wbs: String::new(),
            level: rebased_lvl,
            duration: raw_t.duration,
            quantity: raw_t.quantity.clone(),
            numeric_qty: raw_t.numeric_qty,
            unit: raw_t.unit.clone(),
            productivity: raw_t.productivity,
            auto_duration: raw_t.auto_duration,
            predecessors: pred_str,
            fixed_start: fixed_s,
            role: raw_t.role.clone(),
            workers_per_shift: raw_t.workers_per_shift,
            workers_fte: raw_t.workers_fte,
            effort_person_days: raw_t.effort_person_days,
            shifts: raw_t.shifts,
            equipment: raw_t.equipment.clone(),
            progress_pct: raw_t.progress_pct,
            milestone: raw_t.milestone,
            note: raw_t.note.clone(),
            resources: raw_t.resources.clone(),
            station_start_m: raw_t.station_start_m,
            station_end_m: raw_t.station_end_m,
        });
    }

    let is_const =
        crate::domain_profiles::normalize_domain(&master.meta.domain) == "construction";
    let sub_suffix = if is_const {
        "专项施工进度计划"
    } else {
        "专项排期子计划"
    };
    let mut sub_meta = ProjectMeta {
        project_name: format!("{} · {}{}", master.meta.project_name, clean_branch, sub_suffix),
        start_date: branch_start.clone(),
        contract_limit_days: if lock_master_milestones {
            branch_cal_days
        } else {
            0
        },
        ..master.meta.clone()
    };
    if lock_master_milestones {
        sub_meta.master_baseline = Some(MasterBaselineAnchor {
            master_project_name: master.meta.project_name.clone(),
            branch_wbs: first_ct.wbs.clone(),
            branch_name: clean_branch.clone(),
            master_start_date: branch_start.clone(),
            master_end_date: branch_end.clone(),
            master_calendar_days: branch_cal_days,
        });
    }

    let sub_proj = ScheduleProject {
        meta: sub_meta,
        tasks: new_tasks,
    };
    let sub_sched = compute_schedule(&sub_proj);

    let report = json!({
        "master_project_name": master.meta.project_name,
        "master_total_tasks": master.tasks.len(),
        "branch_wbs": first_ct.wbs,
        "branch_name": clean_branch,
        "extracted_tasks": sub_proj.tasks.len(),
        "external_interfaces_bridged": external_pred_count,
        "master_start_date": branch_start,
        "master_end_date": branch_end,
        "master_calendar_days": branch_cal_days,
        "sub_start_date": sub_sched.start_date,
        "sub_end_date": sub_sched.end_date,
        "sub_calendar_days": sub_sched.total_calendar_days,
        "milestone_aligned": sub_sched.end_date <= branch_end,
    });

    Ok((sub_proj, report))
}

/// Decompose a coarse leaf task into 3 overlapping/sequential special-plan sub-steps while
/// preserving total duration, attached resource quantities, and downstream links.
pub fn refine_task_into_substeps(
    project: &mut ScheduleProject,
    target_seq: usize,
    custom_steps: Option<Vec<(String, f64)>>,
) -> Result<Value> {
    let before = compute_schedule(project);
    let Some(ct) = before.tasks.get(target_seq.saturating_sub(1)) else {
        bail!("未找到工序序号 {}", target_seq);
    };
    if ct.is_summary || ct.milestone || ct.duration < 3 {
        bail!("仅支持对工期 ≥ 3 天的非汇总作业工序执行专项步序拆细");
    }

    let raw_orig = project.tasks[target_seq - 1].clone();
    let total_d = ct.duration;

    let steps: Vec<(String, f64)> = custom_steps.unwrap_or_else(|| {
        if raw_orig.name.contains("开挖") || raw_orig.name.contains("钻爆") || raw_orig.name.contains("掘进") {
            vec![
                (format!("{}·超前地质预报与测量放线", raw_orig.name), 0.15),
                (format!("{}·钻爆掘进与机械装运出渣", raw_orig.name), 0.55),
                (format!("{}·初期支护锚网喷紧跟封闭", raw_orig.name), 0.30),
            ]
        } else if raw_orig.name.contains("混凝土")
            || raw_orig.name.contains("二衬")
            || raw_orig.name.contains("衬砌")
            || raw_orig.name.contains("仰拱")
            || raw_orig.name.contains("主体")
        {
            vec![
                (format!("{}·钢筋绑扎及止水预埋件安装", raw_orig.name), 0.35),
                (format!("{}·模板/台车定位加固验收", raw_orig.name), 0.20),
                (format!("{}·混凝土分层浇筑与带模养护", raw_orig.name), 0.45),
            ]
        } else {
            vec![
                (format!("{}·技术交底与作业面准备", raw_orig.name), 0.20),
                (format!("{}·主体分项施工作业", raw_orig.name), 0.60),
                (format!("{}·质量自检与工序验收移交", raw_orig.name), 0.20),
            ]
        }
    });

    let k = steps.len().max(1);
    let mut durs: Vec<i32> = steps
        .iter()
        .map(|(_, share)| ((total_d as f64) * share).round().max(1.0) as i32)
        .collect();
    let sum_d: i32 = durs.iter().sum();
    if sum_d != total_d {
        let diff = total_d - sum_d;
        let max_idx = durs
            .iter()
            .enumerate()
            .max_by_key(|(_, &v)| v)
            .map(|(i, _)| i)
            .unwrap_or(0);
        durs[max_idx] = (durs[max_idx] + diff).max(1);
    }

    // Replace task at `target_seq - 1` with: Parent summary row + `k` child rows!
    let shift = k; // 1 task becomes (1 summary + k children) -> net +k tasks!
    let n_orig = project.tasks.len();

    // First rewrite predecessor references across all OTHER tasks
    for (idx, t) in project.tasks.iter_mut().enumerate() {
        if idx + 1 == target_seq || t.predecessors.trim().is_empty() {
            continue;
        }
        let (parsed, _) = parse_predecessor_links(&t.predecessors, n_orig, None, idx + 1);
        if parsed.is_empty() {
            continue;
        }
        let remapped: Vec<String> = parsed
            .into_iter()
            .map(|mut lk| {
                if lk.target_seq == target_seq {
                    // If SS/SF -> point to first child (target_seq + 1); if FS/FF -> point to last child (target_seq + k)
                    lk.target_seq = if lk.rel == "SS" || lk.rel == "SF" {
                        target_seq + 1
                    } else {
                        target_seq + k
                    };
                } else if lk.target_seq > target_seq {
                    lk.target_seq += shift;
                }
                lk.format_code()
            })
            .collect();
        t.predecessors = remapped.join(", ");
    }

    // Also remap `raw_orig.predecessors` if it pointed to tasks > target_seq
    let orig_first_preds = if raw_orig.predecessors.trim().is_empty() {
        String::new()
    } else {
        let (parsed, _) = parse_predecessor_links(&raw_orig.predecessors, n_orig, None, target_seq);
        parsed
            .into_iter()
            .map(|mut lk| {
                if lk.target_seq > target_seq {
                    lk.target_seq += shift;
                }
                lk.format_code()
            })
            .collect::<Vec<_>>()
            .join(", ")
    };

    let parent_lvl = raw_orig.level.clamp(1, 5);
    let child_lvl = (parent_lvl + 1).clamp(2, 6);

    let summary_row = ScheduleTask {
        seq: target_seq,
        name: raw_orig.name.clone(),
        wbs: String::new(),
        level: parent_lvl,
        duration: total_d,
        ..ScheduleTask::default()
    };

    let mut replacement = Vec::with_capacity(k + 1);
    replacement.push(summary_row);

    let res_source = if !raw_orig.resources.is_empty() {
        raw_orig.resources.clone()
    } else {
        ct.resources.clone()
    };

    for (si, ((sname, share), &sdur)) in steps.iter().zip(durs.iter()).enumerate() {
        let child_seq = target_seq + 1 + si;
        let child_pred = if si == 0 {
            orig_first_preds.clone()
        } else {
            format!("{}", child_seq - 1)
        };
        let child_res: Vec<TaskResourceItem> = res_source
            .iter()
            .map(|r| TaskResourceItem {
                category: r.category.clone(),
                name: r.name.clone(),
                unit: r.unit.clone(),
                quantity: ((r.quantity * share) * 100.0).round() / 100.0,
            })
            .filter(|r| r.quantity > 0.0)
            .collect();
        let child_qty = if raw_orig.numeric_qty > 0.0 {
            let qv = ((raw_orig.numeric_qty * share) * 10.0).round() / 10.0;
            format!("{}{}", fmt_g(qv), raw_orig.unit)
        } else {
            String::new()
        };

        replacement.push(ScheduleTask {
            seq: child_seq,
            name: sname.clone(),
            wbs: String::new(),
            level: child_lvl,
            duration: sdur,
            quantity: child_qty,
            numeric_qty: if raw_orig.numeric_qty > 0.0 {
                ((raw_orig.numeric_qty * share) * 10.0).round() / 10.0
            } else {
                0.0
            },
            unit: raw_orig.unit.clone(),
            predecessors: child_pred,
            fixed_start: if si == 0 {
                raw_orig.fixed_start.clone()
            } else {
                String::new()
            },
            workers_per_shift: raw_orig.workers_per_shift,
            role: raw_orig.role.clone(),
            shifts: raw_orig.shifts,
            equipment: raw_orig.equipment.clone(),
            milestone: false,
            note: raw_orig.note.clone(),
            resources: child_res,
            station_start_m: raw_orig.station_start_m,
            station_end_m: raw_orig.station_end_m,
            ..ScheduleTask::default()
        });
    }

    project
        .tasks
        .splice((target_seq - 1)..target_seq, replacement);
    for (idx, t) in project.tasks.iter_mut().enumerate() {
        t.seq = idx + 1;
    }

    let after = compute_schedule(project);
    Ok(json!({
        "refined_seq": target_seq,
        "original_name": raw_orig.name,
        "substep_count": k,
        "before_total_calendar_days": before.total_calendar_days,
        "after_total_calendar_days": after.total_calendar_days,
    }))
}
