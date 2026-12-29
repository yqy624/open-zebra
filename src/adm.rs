//! Dual-Code Time-Scaled Network Diagram (国标双代号时标网络图 JGJ/T 121) Engine.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cpm::{compute_schedule, ComputedSchedule, ComputedTask};
use crate::models::{ScheduleProject, ScheduleTask};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmPartition {
    pub seq: usize,
    pub wbs: String,
    pub name: String,
    pub start_lane: usize,
    pub lane_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmNode {
    pub num: usize,
    pub time: i32,
    pub lane: usize,
    pub is_critical: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmActivityArrow {
    pub task_seq: usize,
    pub name: String,
    pub i: usize,
    pub j: usize,
    pub lane: usize,
    pub es: i32,
    pub ef: i32,
    pub target_time: i32,
    pub duration: i32,
    pub wave_ff: i32,
    pub tf: i32,
    pub is_critical: bool,
    pub milestone: bool,
    pub quantity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmDummyArrow {
    pub i: usize,
    pub j: usize,
    pub t1: i32,
    pub lane1: usize,
    pub t2: i32,
    pub lane2: usize,
    pub is_critical: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmNetwork {
    pub nodes: Vec<AdmNode>,
    pub activities: Vec<AdmActivityArrow>,
    pub dummies: Vec<AdmDummyArrow>,
    #[serde(default)]
    pub partitions: Vec<AdmPartition>,
    pub lane_count: usize,
    pub horizon: i32,
}

impl AdmNetwork {
    pub fn to_json_value(&self) -> Value {
        json!({
            "lane_count": self.lane_count,
            "horizon": self.horizon,
            "partitions": self.partitions,
            "nodes": self.nodes,
            "activities": self.activities,
            "dummies": self.dummies,
        })
    }
}

#[derive(Debug, Clone)]
struct NodeRec {
    time: i32,
    lane: usize,
    crit: bool,
    order_hint: i32,
}

fn extract_primary_critical_spine(leaves: &[&ComputedTask]) -> Vec<usize> {
    let by_seq: HashMap<usize, &ComputedTask> = leaves.iter().map(|&t| (t.seq, t)).collect();
    let crit_seqs: Vec<usize> = leaves
        .iter()
        .filter(|t| t.is_critical)
        .map(|t| t.seq)
        .collect();
    if crit_seqs.is_empty() {
        return Vec::new();
    }

    let mut sorted_crit: Vec<&ComputedTask> = crit_seqs.iter().map(|s| by_seq[s]).collect();
    sorted_crit.sort_by_key(|t| (t.es, t.ef, t.seq));

    let mut best_len: HashMap<usize, i32> = HashMap::new();
    let mut prev_choice: HashMap<usize, usize> = HashMap::new();

    for t in sorted_crit {
        let s = t.seq;
        let mut bl = t.duration.max(1);
        let mut pc = 0usize;
        for lk in &t.links {
            let p = lk.target_seq;
            if let Some(&p_best) = best_len.get(&p) {
                let pt = by_seq[&p];
                if pt.ef <= t.es {
                    let bonus = if pt.ef == t.es { 1000 } else { 0 };
                    let cand = p_best + t.duration.max(1) + bonus;
                    if cand > bl {
                        bl = cand;
                        pc = p;
                    }
                }
            }
        }
        best_len.insert(s, bl);
        prev_choice.insert(s, pc);
    }

    let end_seq = *crit_seqs
        .iter()
        .max_by_key(|&&s| (by_seq[&s].ef, *best_len.get(&s).unwrap_or(&0)))
        .unwrap();

    let mut spine = Vec::new();
    let mut cur = end_seq;
    while cur > 0 {
        spine.push(cur);
        cur = *prev_choice.get(&cur).unwrap_or(&0);
    }
    spine.reverse();
    spine
}

fn fits_lane(intervals: &[(i32, i32)], a: i32, b: i32) -> bool {
    for &(x1, x2) in intervals {
        if a == b && x1 == x2 && a == x1 {
            return false;
        }
        if a.max(x1) < b.max(a + 1).min(x2.max(x1 + 1)) {
            return false;
        }
    }
    true
}

pub fn build_adm_network(sched: &ComputedSchedule) -> AdmNetwork {
    build_adm_network_with_options(sched, true)
}

pub fn build_adm_network_with_options(
    sched: &ComputedSchedule,
    partition_by_wbs: bool,
) -> AdmNetwork {
    let leaves: Vec<&ComputedTask> = sched.tasks.iter().filter(|t| !t.is_summary).collect();
    let horizon = sched.total_work_days.max(1);
    if leaves.is_empty() {
        return AdmNetwork {
            nodes: vec![AdmNode {
                num: 1,
                time: 0,
                lane: 0,
                is_critical: true,
                label: String::new(),
            }],
            activities: Vec::new(),
            dummies: Vec::new(),
            partitions: Vec::new(),
            lane_count: 1,
            horizon,
        };
    }

    let by_seq: HashMap<usize, &ComputedTask> = leaves.iter().map(|&t| (t.seq, t)).collect();
    let all_by_seq: HashMap<usize, &ComputedTask> =
        sched.tasks.iter().map(|t| (t.seq, t)).collect();

    let mut succ_of: HashMap<usize, Vec<(usize, String, i32)>> =
        leaves.iter().map(|t| (t.seq, Vec::new())).collect();
    let mut pred_of: HashMap<usize, Vec<(usize, String, i32)>> =
        leaves.iter().map(|t| (t.seq, Vec::new())).collect();

    for &t in &leaves {
        for lk in &t.links {
            let p = lk.target_seq;
            if by_seq.contains_key(&p) {
                succ_of
                    .get_mut(&p)
                    .unwrap()
                    .push((t.seq, lk.rel.clone(), lk.lag));
                pred_of
                    .get_mut(&t.seq)
                    .unwrap()
                    .push((p, lk.rel.clone(), lk.lag));
            } else if let Some(&sum_task) = all_by_seq.get(&p).filter(|x| x.is_summary) {
                let mut q: std::collections::VecDeque<usize> =
                    sum_task.children_seqs.iter().copied().collect();
                let mut desc_leaves: Vec<&ComputedTask> = Vec::new();
                while let Some(c) = q.pop_front() {
                    if let Some(&ct) = all_by_seq.get(&c) {
                        if ct.is_summary {
                            q.extend(ct.children_seqs.iter().copied());
                        } else {
                            desc_leaves.push(ct);
                        }
                    }
                }
                if !desc_leaves.is_empty() {
                    let chosen = if lk.rel == "SS" || lk.rel == "SF" {
                        desc_leaves.iter().copied().min_by_key(|x| x.es).unwrap()
                    } else {
                        desc_leaves.iter().copied().max_by_key(|x| x.ef).unwrap()
                    };
                    succ_of
                        .get_mut(&chosen.seq)
                        .unwrap()
                        .push((t.seq, lk.rel.clone(), lk.lag));
                    pred_of
                        .get_mut(&t.seq)
                        .unwrap()
                        .push((chosen.seq, lk.rel.clone(), lk.lag));
                }
            }
        }
    }

    let mut target_time_of: HashMap<usize, i32> = HashMap::new();
    for &t in &leaves {
        let s = t.seq;
        if succ_of[&s].is_empty() {
            target_time_of.insert(s, t.ef.max(horizon));
        } else {
            let mut cand_times = Vec::new();
            for (succ_s, rel, _) in &succ_of[&s] {
                let st = by_seq[succ_s];
                if rel == "FS" || rel == "SS" {
                    if st.es >= t.ef {
                        cand_times.push(st.es);
                    }
                } else if st.ef >= t.ef {
                    cand_times.push(st.ef);
                }
            }
            target_time_of.insert(s, cand_times.into_iter().min().unwrap_or(t.ef));
        }
    }

    let spine_seqs = extract_primary_critical_spine(&leaves);
    let spine_set: HashSet<usize> = spine_seqs.iter().copied().collect();
    let mut lane_intervals: Vec<Vec<(i32, i32)>> = Vec::new();
    let mut task_lane: HashMap<usize, usize> = HashMap::new();
    let mut partitions: Vec<AdmPartition> = Vec::new();

    // Feature B: Group Dual-Code Network lanes into disjoint WBS summary swimlane bands
    let summaries: Vec<&ComputedTask> = sched.tasks.iter().filter(|t| t.is_summary).collect();
    let min_sum_lvl = summaries.iter().map(|t| t.level).min().unwrap_or(1);
    let top_summaries: Vec<&ComputedTask> = summaries
        .into_iter()
        .filter(|t| t.level == min_sum_lvl)
        .collect();
    let top_sum_set: HashSet<usize> = top_summaries.iter().map(|t| t.seq).collect();

    let mut top_anc_of: HashMap<usize, usize> = HashMap::new();
    if partition_by_wbs && top_summaries.len() >= 2 {
        for &t in &leaves {
            let mut cur = t.parent_seq;
            let mut found = 0usize;
            while cur > 0 {
                if top_sum_set.contains(&cur) {
                    found = cur;
                    break;
                }
                cur = all_by_seq.get(&cur).map(|p| p.parent_seq).unwrap_or(0);
            }
            top_anc_of.insert(t.seq, found);
        }
    }

    let mut buckets: Vec<(usize, String, String, Vec<&ComputedTask>)> = Vec::new();
    if partition_by_wbs && top_summaries.len() >= 2 {
        let orphans: Vec<&ComputedTask> = leaves
            .iter()
            .copied()
            .filter(|t| *top_anc_of.get(&t.seq).unwrap_or(&0) == 0 && t.seq < top_summaries[0].seq)
            .collect();
        if !orphans.is_empty() {
            buckets.push((0, "0".into(), "前置总控工序".into(), orphans));
        }
        for sum_t in &top_summaries {
            let grp: Vec<&ComputedTask> = leaves
                .iter()
                .copied()
                .filter(|t| *top_anc_of.get(&t.seq).unwrap_or(&0) == sum_t.seq)
                .collect();
            if !grp.is_empty() {
                buckets.push((sum_t.seq, sum_t.wbs.clone(), sum_t.name.clone(), grp));
            }
        }
        let tail_orphans: Vec<&ComputedTask> = leaves
            .iter()
            .copied()
            .filter(|t| *top_anc_of.get(&t.seq).unwrap_or(&0) == 0 && t.seq > top_summaries[0].seq)
            .collect();
        if !tail_orphans.is_empty() {
            buckets.push((0, "99".into(), "收尾与竣工节点".into(), tail_orphans));
        }
    }

    if buckets.len() >= 2 {
        for (p_seq, p_wbs, p_name, grp) in buckets {
            let band_start = lane_intervals.len();
            lane_intervals.push(Vec::new());

            let mut grp_spine: Vec<&ComputedTask> = grp
                .iter()
                .copied()
                .filter(|t| spine_set.contains(&t.seq))
                .collect();
            grp_spine.sort_by_key(|t| (t.es, t.ef, t.seq));
            for t in grp_spine {
                let s = t.seq;
                let a = t.es;
                let b = t.ef.max(target_time_of[&s]);
                if fits_lane(&lane_intervals[band_start], a, b) {
                    task_lane.insert(s, band_start);
                    lane_intervals[band_start].push((a, b));
                } else {
                    let new_ln = lane_intervals.len();
                    lane_intervals.push(vec![(a, b)]);
                    task_lane.insert(s, new_ln);
                }
            }

            let mut rem: Vec<&ComputedTask> = grp
                .into_iter()
                .filter(|t| !task_lane.contains_key(&t.seq))
                .collect();
            rem.sort_by_key(|x| (!x.is_critical, x.es, -x.duration, x.seq));
            for t in rem {
                let s = t.seq;
                let a = t.es;
                let b = t.ef.max(target_time_of[&s]);
                let mut placed = false;
                let start_try = if t.is_critical {
                    band_start
                } else {
                    let has_spine_in_band = !lane_intervals[band_start].is_empty();
                    if has_spine_in_band && lane_intervals.len() > band_start + 1 {
                        band_start + 1
                    } else {
                        band_start
                    }
                };
                for (ln, lane_vec) in lane_intervals.iter_mut().enumerate().skip(start_try) {
                    if fits_lane(lane_vec, a, b) {
                        task_lane.insert(s, ln);
                        lane_vec.push((a, b));
                        placed = true;
                        break;
                    }
                }
                if !placed && start_try > band_start && fits_lane(&lane_intervals[band_start], a, b)
                {
                    task_lane.insert(s, band_start);
                    lane_intervals[band_start].push((a, b));
                    placed = true;
                }
                if !placed {
                    let new_ln = lane_intervals.len();
                    lane_intervals.push(vec![(a, b)]);
                    task_lane.insert(s, new_ln);
                }
            }

            partitions.push(AdmPartition {
                seq: p_seq,
                wbs: p_wbs,
                name: p_name,
                start_lane: band_start,
                lane_count: (lane_intervals.len() - band_start).max(1),
            });
        }
    } else {
        lane_intervals.push(Vec::new());
        for &s in &spine_seqs {
            let t = by_seq[&s];
            task_lane.insert(s, 0);
            lane_intervals[0].push((t.es, t.ef.max(target_time_of[&s])));
        }

        let mut remaining: Vec<&ComputedTask> = leaves
            .iter()
            .copied()
            .filter(|t| !spine_set.contains(&t.seq))
            .collect();
        remaining.sort_by_key(|x| (!x.is_critical, x.es, -x.duration, x.seq));

        for t in remaining {
            let s = t.seq;
            let a = t.es;
            let b = t.ef.max(target_time_of[&s]);
            let preds: Vec<usize> = pred_of[&s]
                .iter()
                .filter_map(|(p, _, _)| task_lane.get(p).copied())
                .collect();
            let preferred = if preds.is_empty() {
                1
            } else {
                preds.into_iter().min().unwrap_or(1).max(1)
            };

            let mut candidate_lanes = Vec::new();
            if t.is_critical {
                candidate_lanes.push(0);
            }
            for ln in preferred..lane_intervals.len() {
                candidate_lanes.push(ln);
            }
            for ln in 1..preferred.min(lane_intervals.len()) {
                candidate_lanes.push(ln);
            }

            let mut placed = false;
            for ln in candidate_lanes {
                if ln < lane_intervals.len() && fits_lane(&lane_intervals[ln], a, b) {
                    task_lane.insert(s, ln);
                    lane_intervals[ln].push((a, b));
                    placed = true;
                    break;
                }
            }
            if !placed {
                let new_ln = lane_intervals.len();
                lane_intervals.push(vec![(a, b)]);
                task_lane.insert(s, new_ln);
            }
        }
    }

    let mut node_records: HashMap<String, NodeRec> = HashMap::new();
    let get_node = |records: &mut HashMap<String, NodeRec>,
                    key: String,
                    time: i32,
                    lane: usize,
                    crit: bool|
     -> String {
        records
            .entry(key.clone())
            .and_modify(|r| {
                if crit {
                    r.crit = true;
                }
            })
            .or_insert(NodeRec {
                time,
                lane,
                crit,
                order_hint: 0,
            });
        key
    };

    let root_lane = spine_seqs
        .first()
        .and_then(|s| task_lane.get(s).copied())
        .unwrap_or(0);
    let term_lane = spine_seqs
        .last()
        .and_then(|s| task_lane.get(s).copied())
        .unwrap_or(0);

    let root_key = get_node(&mut node_records, "root".to_string(), 0, root_lane, true);
    let terminal_key = get_node(
        &mut node_records,
        "terminal".to_string(),
        horizon,
        term_lane,
        true,
    );
    node_records.get_mut(&terminal_key).unwrap().order_hint = 9999;

    let mut start_key_of: HashMap<usize, String> = HashMap::new();
    let mut end_key_of: HashMap<usize, String> = HashMap::new();
    let mut raw_dummies: Vec<(String, String, bool, String)> = Vec::new();

    let mut leaves_ordered = leaves.clone();
    leaves_ordered.sort_by_key(|x| (x.es, task_lane[&x.seq], x.seq));

    for &t in &leaves_ordered {
        let s = t.seq;
        let ln = task_lane[&s];
        if t.es == 0 && ln == root_lane {
            start_key_of.insert(s, root_key.clone());
        } else if pred_of[&s].len() == 1 && pred_of[&s][0].1 == "FS" && pred_of[&s][0].2 == 0 {
            let p_seq = pred_of[&s][0].0;
            let pt = by_seq[&p_seq];
            if pt.ef == t.es && task_lane[&p_seq] == ln {
                let shared = get_node(
                    &mut node_records,
                    format!("handoff_t{}_l{}", t.es, ln),
                    t.es,
                    ln,
                    t.is_critical,
                );
                start_key_of.insert(s, shared);
            } else {
                let sk = get_node(
                    &mut node_records,
                    format!("start_{}", s),
                    t.es,
                    ln,
                    t.is_critical,
                );
                start_key_of.insert(s, sk);
            }
        } else {
            let sk = get_node(
                &mut node_records,
                format!("start_{}", s),
                t.es,
                ln,
                t.is_critical,
            );
            if pred_of[&s].is_empty() {
                raw_dummies.push((
                    root_key.clone(),
                    sk.clone(),
                    t.is_critical && t.es == 0,
                    String::new(),
                ));
            }
            start_key_of.insert(s, sk);
        }
    }

    let mut used_pairs: HashSet<(String, String)> = HashSet::new();
    for &t in &leaves_ordered {
        let s = t.seq;
        let ln = task_lane[&s];
        let tgt_t = target_time_of[&s];
        let s_key = start_key_of[&s].clone();

        let handoff_cand = format!("handoff_t{}_l{}", tgt_t, ln);
        let candidate_end = if node_records.contains_key(&handoff_cand) && tgt_t >= t.ef {
            Some(handoff_cand)
        } else if succ_of[&s].is_empty() && ln == term_lane && tgt_t == horizon {
            Some(terminal_key.clone())
        } else {
            None
        };

        let chosen_end = match &candidate_end {
            Some(ce) if ce != &s_key && !used_pairs.contains(&(s_key.clone(), ce.clone())) => {
                if t.is_critical {
                    node_records.get_mut(ce).unwrap().crit = true;
                }
                ce.clone()
            }
            _ => {
                let ek = get_node(
                    &mut node_records,
                    format!("end_{}", s),
                    tgt_t,
                    ln,
                    t.is_critical,
                );
                if let Some(ce) = &candidate_end {
                    if ce != &ek {
                        raw_dummies.push((ek.clone(), ce.clone(), t.is_critical, String::new()));
                    }
                } else if succ_of[&s].is_empty() && ek != terminal_key {
                    raw_dummies.push((
                        ek.clone(),
                        terminal_key.clone(),
                        t.is_critical,
                        String::new(),
                    ));
                }
                ek
            }
        };
        used_pairs.insert((s_key, chosen_end.clone()));
        end_key_of.insert(s, chosen_end);
    }

    for &t in &leaves {
        let s = t.seq;
        for (p_seq, rel, lag) in &pred_of[&s] {
            let pt = by_seq[p_seq];
            let is_crit_link = pt.is_critical && t.is_critical;
            match rel.as_str() {
                "FS" => {
                    let mut src_k = end_key_of[p_seq].clone();
                    let dst_k = start_key_of[&s].clone();
                    if src_k != dst_k {
                        let lbl = if *lag != 0 {
                            format!("FS{:+ }d", lag).replace(' ', "")
                        } else {
                            String::new()
                        };
                        if node_records[&src_k].time > node_records[&dst_k].time {
                            src_k = get_node(
                                &mut node_records,
                                format!("fs_anchor_{}_{}", p_seq, pt.ef),
                                pt.ef,
                                task_lane[p_seq],
                                is_crit_link,
                            );
                        }
                        if node_records[&src_k].time <= node_records[&dst_k].time {
                            raw_dummies.push((src_k, dst_k, is_crit_link, lbl));
                        }
                    }
                }
                "SS" => {
                    let src_k = start_key_of[p_seq].clone();
                    let dst_k = start_key_of[&s].clone();
                    if src_k != dst_k && node_records[&src_k].time <= node_records[&dst_k].time {
                        let lbl = if *lag != 0 {
                            format!("SS{:+}d", lag)
                        } else {
                            "SS".to_string()
                        };
                        raw_dummies.push((src_k, dst_k, is_crit_link, lbl));
                    }
                }
                "FF" => {
                    let src_k = end_key_of[p_seq].clone();
                    let dst_k = end_key_of[&s].clone();
                    if src_k != dst_k && node_records[&src_k].time <= node_records[&dst_k].time {
                        let lbl = if *lag != 0 {
                            format!("FF{:+}d", lag)
                        } else {
                            "FF".to_string()
                        };
                        raw_dummies.push((src_k, dst_k, is_crit_link, lbl));
                    }
                }
                "SF" => {
                    let src_k = start_key_of[p_seq].clone();
                    let dst_k = end_key_of[&s].clone();
                    if src_k != dst_k && node_records[&src_k].time <= node_records[&dst_k].time {
                        let lbl = if *lag != 0 {
                            format!("SF{:+}d", lag)
                        } else {
                            "SF".to_string()
                        };
                        raw_dummies.push((src_k, dst_k, is_crit_link, lbl));
                    }
                }
                _ => {}
            }
        }
    }

    let mut adj: HashMap<String, BTreeSet<String>> = node_records
        .keys()
        .map(|k| (k.clone(), BTreeSet::new()))
        .collect();
    let mut indeg: HashMap<String, usize> = node_records.keys().map(|k| (k.clone(), 0)).collect();

    for &t in &leaves {
        let u = &start_key_of[&t.seq];
        let v = &end_key_of[&t.seq];
        if u != v && adj.get_mut(u).unwrap().insert(v.clone()) {
            *indeg.get_mut(v).unwrap() += 1;
        }
    }

    let mut dedup_dummies: Vec<(String, String, bool, String)> = Vec::new();
    let mut seen_dummy: HashSet<(String, String)> = HashSet::new();
    for (u, v, crit, lbl) in raw_dummies {
        if u == v
            || used_pairs.contains(&(u.clone(), v.clone()))
            || seen_dummy.contains(&(u.clone(), v.clone()))
        {
            continue;
        }
        if adj.get(&v).is_some_and(|s| s.contains(&u)) {
            continue;
        }
        seen_dummy.insert((u.clone(), v.clone()));
        if adj.get_mut(&u).unwrap().insert(v.clone()) {
            *indeg.get_mut(&v).unwrap() += 1;
        }
        dedup_dummies.push((u, v, crit, lbl));
    }

    let mut ready: Vec<String> = indeg
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut ordered_keys: Vec<String> = Vec::with_capacity(node_records.len());

    while !ready.is_empty() {
        ready.sort_by(|a, b| {
            let ra = &node_records[a];
            let rb = &node_records[b];
            (ra.time, ra.order_hint, ra.lane, a).cmp(&(rb.time, rb.order_hint, rb.lane, b))
        });
        let cur = ready.remove(0);
        if let Some(neighbors) = adj.get(&cur) {
            for nxt in neighbors {
                let d = indeg.get_mut(nxt).unwrap();
                *d -= 1;
                if *d == 0 {
                    ready.push(nxt.clone());
                }
            }
        }
        ordered_keys.push(cur);
    }

    if ordered_keys.len() < node_records.len() {
        let existing: HashSet<&String> = ordered_keys.iter().collect();
        let mut rem: Vec<String> = node_records
            .keys()
            .filter(|k| !existing.contains(k))
            .cloned()
            .collect();
        rem.sort_by(|a, b| {
            let ra = &node_records[a];
            let rb = &node_records[b];
            (ra.time, ra.lane, a).cmp(&(rb.time, rb.lane, b))
        });
        ordered_keys.extend(rem);
    }

    let mut key_to_num: HashMap<String, usize> = HashMap::new();
    let mut adm_nodes = Vec::with_capacity(ordered_keys.len());
    for (idx0, k) in ordered_keys.iter().enumerate() {
        let num = idx0 + 1;
        let rec = &node_records[k];
        key_to_num.insert(k.clone(), num);
        adm_nodes.push(AdmNode {
            num,
            time: rec.time,
            lane: rec.lane,
            is_critical: rec.crit,
            label: String::new(),
        });
    }

    let mut adm_activities = Vec::with_capacity(leaves.len());
    for &t in &leaves {
        let s = t.seq;
        let i_num = key_to_num[&start_key_of[&s]];
        let j_num = key_to_num[&end_key_of[&s]];
        let tgt_t = node_records[&end_key_of[&s]].time;
        let wave_len = (tgt_t - t.ef).max(0);
        adm_activities.push(AdmActivityArrow {
            task_seq: s,
            name: t.name.clone(),
            i: i_num,
            j: j_num,
            lane: task_lane[&s],
            es: t.es,
            ef: t.ef,
            target_time: tgt_t,
            duration: t.duration,
            wave_ff: wave_len,
            tf: t.tf,
            is_critical: t.is_critical,
            milestone: t.milestone,
            quantity: t.quantity.clone(),
        });
    }

    let mut adm_dummies = Vec::new();
    for (u, v, crit, lbl) in dedup_dummies {
        let i_num = key_to_num[&u];
        let j_num = key_to_num[&v];
        if i_num >= j_num {
            continue;
        }
        let ru = &node_records[&u];
        let rv = &node_records[&v];
        adm_dummies.push(AdmDummyArrow {
            i: i_num,
            j: j_num,
            t1: ru.time,
            lane1: ru.lane,
            t2: rv.time,
            lane2: rv.lane,
            is_critical: crit,
            label: lbl,
        });
    }

    AdmNetwork {
        nodes: adm_nodes,
        activities: adm_activities,
        dummies: adm_dummies,
        partitions,
        lane_count: lane_intervals.len().max(1),
        horizon,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogicIssue {
    pub category: String,
    pub severity: String,
    pub task_seq: usize,
    pub task_name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogicAuditReport {
    pub is_closed: bool,
    pub issue_count: usize,
    pub dangling_sinks: Vec<usize>,
    pub open_starts: Vec<usize>,
    pub issues: Vec<LogicIssue>,
}

/// Feature D: National-Standard `JGJ/T 121` Network Logic Doctor (`国标网络图逻辑体检医生`).
pub fn audit_network_logic(sched: &ComputedSchedule) -> LogicAuditReport {
    let leaves: Vec<&ComputedTask> = sched.tasks.iter().filter(|t| !t.is_summary).collect();
    if leaves.len() <= 1 {
        return LogicAuditReport {
            is_closed: true,
            issue_count: 0,
            dangling_sinks: Vec::new(),
            open_starts: Vec::new(),
            issues: Vec::new(),
        };
    }

    let by_seq: HashMap<usize, &ComputedTask> = leaves.iter().map(|&t| (t.seq, t)).collect();
    let all_by_seq: HashMap<usize, &ComputedTask> =
        sched.tasks.iter().map(|t| (t.seq, t)).collect();

    let mut succ_count: HashMap<usize, usize> = leaves.iter().map(|t| (t.seq, 0)).collect();
    let mut pred_list: HashMap<usize, Vec<(usize, String, i32)>> =
        leaves.iter().map(|t| (t.seq, Vec::new())).collect();

    for &t in &leaves {
        for lk in &t.links {
            let p = lk.target_seq;
            if by_seq.contains_key(&p) {
                *succ_count.get_mut(&p).unwrap() += 1;
                pred_list
                    .get_mut(&t.seq)
                    .unwrap()
                    .push((p, lk.rel.clone(), lk.lag));
            } else if let Some(&sum_t) = all_by_seq.get(&p).filter(|x| x.is_summary) {
                let mut q: std::collections::VecDeque<usize> =
                    sum_t.children_seqs.iter().copied().collect();
                while let Some(c) = q.pop_front() {
                    if let Some(&ct) = all_by_seq.get(&c) {
                        if ct.is_summary {
                            q.extend(ct.children_seqs.iter().copied());
                        } else if let Some(cnt) = succ_count.get_mut(&ct.seq) {
                            *cnt += 1;
                            pred_list
                                .get_mut(&t.seq)
                                .unwrap()
                                .push((ct.seq, lk.rel.clone(), lk.lag));
                        }
                    }
                }
            }
        }
    }

    let horizon = sched.total_work_days.max(1);
    let mut issues = Vec::new();

    // 1. Open starts (more than 1 start task, or unlinked start with es > 0)
    let start_leaves: Vec<&ComputedTask> = leaves
        .iter()
        .copied()
        .filter(|t| pred_list[&t.seq].is_empty())
        .collect();
    let mut open_starts = Vec::new();
    for (idx, &t) in start_leaves.iter().enumerate() {
        if idx > 0 || t.es > 0 {
            open_starts.push(t.seq);
            issues.push(LogicIssue {
                category: "OPEN_START".into(),
                severity: "warning".into(),
                task_seq: t.seq,
                task_name: t.name.clone(),
                detail: format!(
                    "工序 [{}]「{}」缺少紧前逻辑（当前在开工第 {}d 悬空启动），违反 JGJ/T 121 单一起点闭合原则。",
                    t.seq, t.name, t.es
                ),
            });
        }
    }

    // 2. Dangling sinks (sinks finishing before horizon, or multiple unclosed terminal sinks)
    let sink_leaves: Vec<&ComputedTask> = leaves
        .iter()
        .copied()
        .filter(|t| succ_count[&t.seq] == 0)
        .collect();
    let mut dangling_sinks = Vec::new();
    let sole_terminal = sink_leaves.len() == 1 && sink_leaves[0].ef >= horizon;
    if !sole_terminal {
        for (idx, &t) in sink_leaves.iter().enumerate() {
            let is_last_at_horizon = idx + 1 == sink_leaves.len() && t.ef >= horizon && t.milestone;
            if !is_last_at_horizon {
                dangling_sinks.push(t.seq);
                issues.push(LogicIssue {
                    category: "DANGLING_SINK".into(),
                    severity: "warning".into(),
                    task_seq: t.seq,
                    task_name: t.name.clone(),
                    detail: format!(
                        "工序 [{}]「{}」（完工日 {}）无任何紧后工序收口，属于断头工作。",
                        t.seq, t.name, t.end_date
                    ),
                });
            }
        }
    }

    // 3. Excessive negative lag & 4. Redundant transitive links
    for &t in &leaves {
        let direct_preds: Vec<usize> = t.links.iter().map(|l| l.target_seq).collect();
        for lk in &t.links {
            if lk.lag < 0 {
                if let Some(&pt) = all_by_seq.get(&lk.target_seq) {
                    if (lk.rel == "FS" && -lk.lag >= pt.duration && pt.duration > 0)
                        || lk.lag <= -20
                    {
                        issues.push(LogicIssue {
                            category: "EXCESSIVE_LEAD".into(),
                            severity: "info".into(),
                            task_seq: t.seq,
                            task_name: t.name.clone(),
                            detail: format!(
                                "前置「{}」存在大幅负搭接（{}d），建议改为 SS 正搭接以符合现场工序流水习惯。",
                                lk.format_code(),
                                lk.lag
                            ),
                        });
                    }
                }
            }
            if lk.rel == "FS" && lk.lag <= 0 && direct_preds.len() >= 2 {
                let is_redundant = direct_preds.iter().any(|&other| {
                    other != lk.target_seq
                        && sched
                            .spotlight_graph
                            .get(&other)
                            .is_some_and(|sp| sp.upstream.contains(&lk.target_seq))
                });
                if is_redundant {
                    issues.push(LogicIssue {
                        category: "REDUNDANT_LINK".into(),
                        severity: "info".into(),
                        task_seq: t.seq,
                        task_name: t.name.clone(),
                        detail: format!(
                            "前置「{}」已被同行的其他紧前链传递覆盖，属于冗余前置关系。",
                            lk.format_code()
                        ),
                    });
                }
            }
        }
    }

    LogicAuditReport {
        is_closed: dangling_sinks.is_empty() && open_starts.is_empty(),
        issue_count: issues.len(),
        dangling_sinks,
        open_starts,
        issues,
    }
}

/// Feature D: One-Click Auto-Close & De-Redundancy (`一键自动收口修复`) for `JGJ/T 121` compliance.
pub fn auto_close_network_logic(project: &mut ScheduleProject) -> usize {
    let sched = compute_schedule(project);
    let report = audit_network_logic(&sched);
    if report.issues.is_empty() {
        return 0;
    }

    let mut fixed = 0usize;
    let first_leaf_seq = sched
        .tasks
        .iter()
        .find(|t| !t.is_summary)
        .map(|t| t.seq)
        .unwrap_or(1);

    // 1. Remove redundant transitive FS<=0 links
    for ct in &sched.tasks {
        if ct.is_summary || ct.links.len() < 2 {
            continue;
        }
        let direct_preds: Vec<usize> = ct.links.iter().map(|l| l.target_seq).collect();
        let mut kept = Vec::new();
        let mut removed_any = false;
        for lk in &ct.links {
            let redundant = lk.rel == "FS"
                && lk.lag <= 0
                && direct_preds.iter().any(|&other| {
                    other != lk.target_seq
                        && sched
                            .spotlight_graph
                            .get(&other)
                            .is_some_and(|sp| sp.upstream.contains(&lk.target_seq))
                });
            if redundant {
                removed_any = true;
                fixed += 1;
            } else {
                kept.push(lk.format_code());
            }
        }
        if removed_any {
            if let Some(raw) = project.tasks.get_mut(ct.seq - 1) {
                raw.predecessors = kept.join(", ");
            }
        }
    }

    // 2. Anchor unlinked secondary OPEN_START tasks to `first_leaf_seq`
    let first_es = sched
        .tasks
        .get(first_leaf_seq.saturating_sub(1))
        .map(|t| t.es)
        .unwrap_or(0);
    for &s in &report.open_starts {
        if s == first_leaf_seq {
            if let Some(raw) = project.tasks.get_mut(s - 1) {
                if !raw.fixed_start.is_empty() {
                    raw.fixed_start.clear();
                    fixed += 1;
                }
            }
            continue;
        }
        let cur_es = sched.tasks[s - 1].es;
        let lag = (cur_es - first_es).max(0);
        let code = if lag > 0 {
            format!("{}SS+{}", first_leaf_seq, lag)
        } else {
            format!("{}SS", first_leaf_seq)
        };
        if let Some(raw) = project.tasks.get_mut(s - 1) {
            raw.predecessors = code;
            raw.fixed_start.clear();
            fixed += 1;
        }
    }

    // 3. Close DANGLING_SINK open-end tasks into a single terminal completion milestone
    if !report.dangling_sinks.is_empty() {
        let last_leaf = sched.tasks.iter().rev().find(|t| !t.is_summary);
        if let Some(lt) = last_leaf.filter(|t| t.milestone && t.ef >= sched.total_work_days) {
            let mut existing: Vec<String> = lt.links.iter().map(|l| l.format_code()).collect();
            let existing_seqs: HashSet<usize> = lt.links.iter().map(|l| l.target_seq).collect();
            for &ds in &report.dangling_sinks {
                if ds != lt.seq && !existing_seqs.contains(&ds) {
                    existing.push(ds.to_string());
                    fixed += 1;
                }
            }
            if let Some(raw) = project.tasks.get_mut(lt.seq - 1) {
                raw.predecessors = existing.join(", ");
            }
        } else {
            let new_seq = project.tasks.len() + 1;
            let last_lvl = project.tasks.last().map(|t| t.level).unwrap_or(1);
            let preds = report
                .dangling_sinks
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            fixed += report.dangling_sinks.len();
            project.tasks.push(ScheduleTask {
                seq: new_seq,
                level: last_lvl,
                name: "工程竣工移交收口（里程碑）".into(),
                duration: 0,
                milestone: true,
                predecessors: preds,
                ..ScheduleTask::default()
            });
        }
    }

    fixed
}
