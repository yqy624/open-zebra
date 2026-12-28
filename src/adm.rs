//! Dual-Code Time-Scaled Network Diagram (国标双代号时标网络图 JGJ/T 121) Engine.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cpm::{ComputedSchedule, ComputedTask};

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
    pub lane_count: usize,
    pub horizon: i32,
}

impl AdmNetwork {
    pub fn to_json_value(&self) -> Value {
        json!({
            "lane_count": self.lane_count,
            "horizon": self.horizon,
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
    let mut lane_intervals: Vec<Vec<(i32, i32)>> = vec![Vec::new()];
    let mut task_lane: HashMap<usize, usize> = HashMap::new();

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

    let root_key = get_node(&mut node_records, "root".to_string(), 0, 0, true);
    let terminal_key = get_node(&mut node_records, "terminal".to_string(), horizon, 0, true);
    node_records.get_mut(&terminal_key).unwrap().order_hint = 9999;

    let mut start_key_of: HashMap<usize, String> = HashMap::new();
    let mut end_key_of: HashMap<usize, String> = HashMap::new();
    let mut raw_dummies: Vec<(String, String, bool, String)> = Vec::new();

    let mut leaves_ordered = leaves.clone();
    leaves_ordered.sort_by_key(|x| (x.es, task_lane[&x.seq], x.seq));

    for &t in &leaves_ordered {
        let s = t.seq;
        let ln = task_lane[&s];
        if t.es == 0 && ln == 0 {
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
        } else if succ_of[&s].is_empty() && ln == 0 && tgt_t == horizon {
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
        lane_count: lane_intervals.len().max(1),
        horizon,
    }
}
