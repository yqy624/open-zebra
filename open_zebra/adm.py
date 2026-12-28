"""Dual-Code Time-Scaled Network Diagram (国标双代号时标网络图 JGJ/T 121) Engine.

Deterministically transforms a computed PDM schedule (supporting FS, SS, FF, SF + Lag)
into a national-standard Time-Scaled Arrow Diagram (ADM):
  - Circle event nodes ①, ②, ..., Ⓝ strictly ordered with i < j and t(i) <= t(j);
  - Primary Critical Path aligned on Spine Lane 0 as a straight double-red horizontal line;
  - Real work arrows running horizontally from ES to EF on assigned non-overlapping swimlanes;
  - Horizontal wavy lines (水平波形线) representing Free Float (FF) from EF to target event time;
  - Dashed dummy/connector arrows (虚工作 / 搭接联系线) guaranteeing unique (i, j) pairs and full logic equivalence.
"""

from __future__ import annotations

from dataclasses import dataclass, asdict
from typing import Any

from .cpm import ComputedSchedule, ComputedTask


@dataclass
class AdmNode:
    num: int          # 1-based dual-code circle number ①, ②...
    time: int         # working-day coordinate on time axis
    lane: int         # 0 = primary critical spine, 1..L = parallel swimlanes
    is_critical: bool
    label: str = ""


@dataclass
class AdmActivityArrow:
    task_seq: int
    name: str
    i: int            # start node number
    j: int            # end node number (strictly i < j)
    lane: int
    es: int
    ef: int
    target_time: int  # t(j) >= ef; wave length = target_time - ef
    duration: int
    wave_ff: int      # horizontal wavy free-float length
    tf: int
    is_critical: bool
    milestone: bool
    quantity: str


@dataclass
class AdmDummyArrow:
    i: int
    j: int
    t1: int
    lane1: int
    t2: int
    lane2: int
    is_critical: bool
    label: str = ""   # e.g. "SS+5" when representing overlapped lead/lag


@dataclass
class AdmNetwork:
    nodes: list[AdmNode]
    activities: list[AdmActivityArrow]
    dummies: list[AdmDummyArrow]
    lane_count: int
    horizon: int

    def to_dict(self) -> dict[str, Any]:
        return {
            "lane_count": self.lane_count,
            "horizon": self.horizon,
            "nodes": [asdict(n) for n in self.nodes],
            "activities": [asdict(a) for a in self.activities],
            "dummies": [asdict(d) for d in self.dummies],
        }


def _extract_primary_critical_spine(leaves: list[ComputedTask]) -> list[int]:
    """Find the longest continuous critical chain from t=0 to horizon to place on Spine Lane 0."""
    by_seq = {t.seq: t for t in leaves}
    crit_seqs = [t.seq for t in leaves if t.is_critical]
    if not crit_seqs:
        return []

    best_len: dict[int, int] = {}
    prev_choice: dict[int, int] = {}

    for t in sorted((by_seq[s] for s in crit_seqs), key=lambda x: (x.es, x.ef, x.seq)):
        s = t.seq
        best_len[s] = max(1, t.duration)
        prev_choice[s] = 0
        for lk in t.links:
            p = lk.target_seq
            if p not in best_len:
                continue
            pt = by_seq[p]
            # Continuous critical handoff (no overlap on the same horizontal line!)
            if pt.ef <= t.es:
                cand = best_len[p] + max(1, t.duration) + (1000 if pt.ef == t.es else 0)
                if cand > best_len[s]:
                    best_len[s] = cand
                    prev_choice[s] = p

    end_seq = max(crit_seqs, key=lambda s: (by_seq[s].ef, best_len.get(s, 0)))
    spine: list[int] = []
    cur = end_seq
    while cur > 0:
        spine.append(cur)
        cur = prev_choice.get(cur, 0)
    spine.reverse()
    return spine


def build_adm_network(sched: ComputedSchedule) -> AdmNetwork:
    """Convert a ComputedSchedule into a layout-ready Dual-Code Time-Scaled Network."""
    leaves = [t for t in sched.tasks if not t.is_summary]
    horizon = max(1, sched.total_work_days)
    if not leaves:
        return AdmNetwork(
            nodes=[AdmNode(num=1, time=0, lane=0, is_critical=True)],
            activities=[],
            dummies=[],
            lane_count=1,
            horizon=horizon,
        )

    by_seq = {t.seq: t for t in leaves}

    # Build leaf-level successor map
    succ_of: dict[int, list[tuple[int, str, int]]] = {t.seq: [] for t in leaves}
    pred_of: dict[int, list[tuple[int, str, int]]] = {t.seq: [] for t in leaves}
    for t in leaves:
        for lk in t.links:
            p = lk.target_seq
            if p in by_seq:
                succ_of[p].append((t.seq, lk.rel, lk.lag))
                pred_of[t.seq].append((p, lk.rel, lk.lag))
            else:
                # Remap summary predecessor to last/first leaf inside that summary
                sum_task = next((x for x in sched.tasks if x.seq == p and x.is_summary), None)
                if sum_task:
                    q = list(sum_task.children_seqs)
                    desc_leaves: list[ComputedTask] = []
                    while q:
                        c = q.pop(0)
                        ct = next((x for x in sched.tasks if x.seq == c), None)
                        if ct:
                            if ct.is_summary:
                                q.extend(ct.children_seqs)
                            else:
                                desc_leaves.append(ct)
                    if desc_leaves:
                        chosen = min(desc_leaves, key=lambda x: x.es) if lk.rel in ("SS", "SF") else max(desc_leaves, key=lambda x: x.ef)
                        succ_of[chosen.seq].append((t.seq, lk.rel, lk.lag))
                        pred_of[t.seq].append((chosen.seq, lk.rel, lk.lag))

    # Determine visual target_time for each activity arrow (= earliest dependent point >= ef, or horizon for terminal tasks)
    target_time_of: dict[int, int] = {}
    for t in leaves:
        s = t.seq
        if not succ_of[s]:
            target_time_of[s] = max(t.ef, horizon)
        else:
            cand_times: list[int] = []
            for succ_s, rel, _lag in succ_of[s]:
                st = by_seq[succ_s]
                if rel in ("FS", "SS"):
                    if st.es >= t.ef:
                        cand_times.append(st.es)
                else:
                    if st.ef >= t.ef:
                        cand_times.append(st.ef)
            target_time_of[s] = min(cand_times) if cand_times else t.ef

    # Step 1: Swimlane assignment (Lane 0 reserved for Primary Critical Spine)
    spine_seqs = _extract_primary_critical_spine(leaves)
    spine_set = set(spine_seqs)
    lane_intervals: list[list[tuple[int, int]]] = [[]]
    task_lane: dict[int, int] = {}

    for s in spine_seqs:
        t = by_seq[s]
        task_lane[s] = 0
        lane_intervals[0].append((t.es, max(t.ef, target_time_of[s])))

    def _fits(intervals: list[tuple[int, int]], a: int, b: int) -> bool:
        for x1, x2 in intervals:
            if a == b and x1 == x2 and a == x1:
                return False
            if max(a, x1) < min(max(b, a + 1), max(x2, x1 + 1)):
                return False
        return True

    remaining = [t for t in sorted(leaves, key=lambda x: (not x.is_critical, x.es, -x.duration, x.seq)) if t.seq not in spine_set]
    for t in remaining:
        s = t.seq
        a, b = t.es, max(t.ef, target_time_of[s])
        preferred = 1
        preds = [p for p, _, _ in pred_of[s] if p in task_lane]
        if preds:
            preferred = max(1, min(task_lane[p] for p in preds))
        placed = False
        # Search outward from preferred lane (never clobbering Spine Lane 0 unless Lane 0 is free & task is critical)
        candidate_lanes = ([0] if t.is_critical else []) + list(range(preferred, len(lane_intervals))) + list(range(1, preferred))
        for ln in candidate_lanes:
            if ln < len(lane_intervals) and _fits(lane_intervals[ln], a, b):
                task_lane[s] = ln
                lane_intervals[ln].append((a, b))
                placed = True
                break
        if not placed:
            new_ln = len(lane_intervals)
            lane_intervals.append([(a, b)])
            task_lane[s] = new_ln

    # Step 2: Construct ADM internal event nodes keyed by (time, lane, tag)
    # Every node has an internal key; we merge clean FS handoffs on the same lane & time!
    node_records: dict[str, dict[str, Any]] = {}

    def get_node(key: str, time_val: int, lane_val: int, crit: bool = False) -> str:
        if key not in node_records:
            node_records[key] = {"key": key, "time": time_val, "lane": lane_val, "crit": crit, "order_hint": 0}
        else:
            if crit:
                node_records[key]["crit"] = True
        return key

    root_key = get_node("root", 0, 0, True)
    terminal_key = get_node("terminal", horizon, 0, True)
    node_records[terminal_key]["order_hint"] = 9999

    start_key_of: dict[int, str] = {}
    end_key_of: dict[int, str] = {}
    raw_dummies: list[tuple[str, str, bool, str]] = []

    # Assign start event nodes
    for t in sorted(leaves, key=lambda x: (x.es, task_lane[x.seq], x.seq)):
        s = t.seq
        ln = task_lane[s]
        if t.es == 0 and ln == 0:
            start_key_of[s] = root_key
        elif len(pred_of[s]) == 1 and pred_of[s][0][1] == "FS" and pred_of[s][0][2] == 0:
            p_seq = pred_of[s][0][0]
            pt = by_seq[p_seq]
            if pt.ef == t.es and task_lane[p_seq] == ln:
                shared_key = get_node(f"handoff_t{t.es}_l{ln}", t.es, ln, t.is_critical)
                start_key_of[s] = shared_key
            else:
                start_key_of[s] = get_node(f"start_{s}", t.es, ln, t.is_critical)
        else:
            start_key_of[s] = get_node(f"start_{s}", t.es, ln, t.is_critical)
            if not pred_of[s]:
                # Connect unlinked start to project root node ①
                raw_dummies.append((root_key, start_key_of[s], t.is_critical and t.es == 0, ""))

    # Assign end event nodes & guard against duplicate (start_key, end_key) parallel real edges
    used_pairs: set[tuple[str, str]] = set()
    for t in sorted(leaves, key=lambda x: (x.es, task_lane[x.seq], x.seq)):
        s = t.seq
        ln = task_lane[s]
        tgt_t = target_time_of[s]
        s_key = start_key_of[s]

        # Can this task land directly on a same-lane successor handoff node or terminal node?
        candidate_end: str | None = None
        handoff_candidate = f"handoff_t{tgt_t}_l{ln}"
        if handoff_candidate in node_records and tgt_t >= t.ef:
            candidate_end = handoff_candidate
        elif not succ_of[s] and ln == 0 and tgt_t == horizon:
            candidate_end = terminal_key

        if candidate_end and candidate_end != s_key and (s_key, candidate_end) not in used_pairs:
            end_key_of[s] = candidate_end
            if t.is_critical:
                node_records[candidate_end]["crit"] = True
        else:
            e_key = get_node(f"end_{s}", tgt_t, ln, t.is_critical)
            end_key_of[s] = e_key
            if candidate_end and candidate_end != e_key:
                raw_dummies.append((e_key, candidate_end, t.is_critical, ""))
            elif not succ_of[s] and e_key != terminal_key:
                raw_dummies.append((e_key, terminal_key, t.is_critical, ""))

        used_pairs.add((s_key, end_key_of[s]))

    # Wire remaining dependency links as dashed dummy/lag connectors
    for t in leaves:
        s = t.seq
        for p_seq, rel, lag in pred_of[s]:
            pt = by_seq[p_seq]
            is_crit_link = pt.is_critical and t.is_critical
            if rel == "FS":
                src_k = end_key_of[p_seq]
                dst_k = start_key_of[s]
                if src_k != dst_k:
                    lbl = f"FS{lag:+d}d" if lag != 0 else ""
                    # Ensure time monotonicity t(src) <= t(dst); if end_key moved past start_key due to another branch, anchor at ef
                    if node_records[src_k]["time"] > node_records[dst_k]["time"]:
                        mid_k = get_node(f"fs_anchor_{p_seq}_{pt.ef}", pt.ef, task_lane[p_seq], is_crit_link)
                        src_k = mid_k
                    if node_records[src_k]["time"] <= node_records[dst_k]["time"]:
                        raw_dummies.append((src_k, dst_k, is_crit_link, lbl))
            elif rel == "SS":
                src_k = start_key_of[p_seq]
                dst_k = start_key_of[s]
                if src_k != dst_k and node_records[src_k]["time"] <= node_records[dst_k]["time"]:
                    lbl = f"SS{lag:+d}d" if lag != 0 else "SS"
                    raw_dummies.append((src_k, dst_k, is_crit_link, lbl))
            elif rel == "FF":
                src_k = end_key_of[p_seq]
                dst_k = end_key_of[s]
                if src_k != dst_k and node_records[src_k]["time"] <= node_records[dst_k]["time"]:
                    lbl = f"FF{lag:+d}d" if lag != 0 else "FF"
                    raw_dummies.append((src_k, dst_k, is_crit_link, lbl))
            elif rel == "SF":
                src_k = start_key_of[p_seq]
                dst_k = end_key_of[s]
                if src_k != dst_k and node_records[src_k]["time"] <= node_records[dst_k]["time"]:
                    lbl = f"SF{lag:+d}d" if lag != 0 else "SF"
                    raw_dummies.append((src_k, dst_k, is_crit_link, lbl))

    # Step 3: Topological ordering at identical timestamps so EVERY edge (real & dummy) satisfies i < j!
    adj: dict[str, set[str]] = {k: set() for k in node_records}
    indeg: dict[str, int] = {k: 0 for k in node_records}

    for t in leaves:
        u, v = start_key_of[t.seq], end_key_of[t.seq]
        if u != v and v not in adj[u]:
            adj[u].add(v)
            indeg[v] += 1

    dedup_dummies: list[tuple[str, str, bool, str]] = []
    seen_dummy: set[tuple[str, str]] = set()
    for u, v, crit, lbl in raw_dummies:
        if u == v or (u, v) in used_pairs or (u, v) in seen_dummy:
            continue
        # Guard against same-timestamp 2-cycles
        if u in adj.get(v, set()):
            continue
        seen_dummy.add((u, v))
        dedup_dummies.append((u, v, crit, lbl))
        if v not in adj[u]:
            adj[u].add(v)
            indeg[v] += 1

    # Priority Kahn topological sort keyed by (time, order_hint, lane, key)
    ready = [k for k, deg in indeg.items() if deg == 0]
    ordered_keys: list[str] = []
    while ready:
        ready.sort(key=lambda k: (node_records[k]["time"], node_records[k]["order_hint"], node_records[k]["lane"], k))
        cur = ready.pop(0)
        ordered_keys.append(cur)
        for nxt in sorted(adj[cur]):
            indeg[nxt] -= 1
            if indeg[nxt] == 0:
                ready.append(nxt)

    # Append any residual keys safely sorted by time
    if len(ordered_keys) < len(node_records):
        rem = [k for k in node_records if k not in set(ordered_keys)]
        rem.sort(key=lambda k: (node_records[k]["time"], node_records[k]["lane"], k))
        ordered_keys.extend(rem)

    key_to_num: dict[str, int] = {}
    adm_nodes: list[AdmNode] = []
    for idx, k in enumerate(ordered_keys, 1):
        rec = node_records[k]
        key_to_num[k] = idx
        adm_nodes.append(
            AdmNode(
                num=idx,
                time=int(rec["time"]),
                lane=int(rec["lane"]),
                is_critical=bool(rec["crit"]),
            )
        )

    adm_activities: list[AdmActivityArrow] = []
    for t in leaves:
        s = t.seq
        i_num = key_to_num[start_key_of[s]]
        j_num = key_to_num[end_key_of[s]]
        tgt_t = node_records[end_key_of[s]]["time"]
        wave_len = max(0, tgt_t - t.ef)
        adm_activities.append(
            AdmActivityArrow(
                task_seq=s,
                name=t.name,
                i=i_num,
                j=j_num,
                lane=task_lane[s],
                es=t.es,
                ef=t.ef,
                target_time=tgt_t,
                duration=t.duration,
                wave_ff=wave_len,
                tf=t.tf,
                is_critical=t.is_critical,
                milestone=t.milestone,
                quantity=t.quantity,
            )
        )

    adm_dummies: list[AdmDummyArrow] = []
    for u, v, crit, lbl in dedup_dummies:
        i_num, j_num = key_to_num[u], key_to_num[v]
        if i_num >= j_num:
            continue
        ru, rv = node_records[u], node_records[v]
        adm_dummies.append(
            AdmDummyArrow(
                i=i_num,
                j=j_num,
                t1=int(ru["time"]),
                lane1=int(ru["lane"]),
                t2=int(rv["time"]),
                lane2=int(rv["lane"]),
                is_critical=crit,
                label=lbl,
            )
        )

    return AdmNetwork(
        nodes=adm_nodes,
        activities=adm_activities,
        dummies=adm_dummies,
        lane_count=max(1, len(lane_intervals)),
        horizon=horizon,
    )
