"""Deterministic Critical Path Method (CPM), WBS rollup, engineering calendar,
resource/labor aggregation, and single-path spotlight engine."""

from __future__ import annotations

import datetime
import math
import re
from dataclasses import dataclass, field
from typing import Any

from .models import HolidayRange, PredecessorLink, ProjectMeta, ScheduleProject, ScheduleTask

_PRED_TOKEN_RE = re.compile(
    r"^\s*([0-9]+(?:\.[0-9]+)*)\s*(FS|SS|FF|SF)?\s*([+-]\s*\d+)?\s*(?:工作日|日历天|日历日|工日|天|日|days?|d)?\s*$",
    re.IGNORECASE,
)


def normalize_predecessor_expr(raw: str) -> str:
    """Normalize real-world MS Project / Zebra / Excel predecessor strings.

    Examples normalized cleanly:
      - '3FS+19 d' -> '3FS+19'
      - '26,59FS-30 d' -> '26, 59FS-30'
      - '15SS+1工日' -> '15SS+1'
      - '8SS + 45 工作日' -> '8SS+45'
    """
    if not raw or not raw.strip():
        return ""
    s = raw.strip()
    # Compact spaces between task id, relation type, sign, and lag digits
    s = re.sub(
        r"(\d+(?:\.\d+)*)\s*(FS|SS|FF|SF)\s*([+-])\s*(\d+)",
        r"\1\2\3\4",
        s,
        flags=re.IGNORECASE,
    )
    s = re.sub(r"(\d+(?:\.\d+)*)\s*(FS|SS|FF|SF)\b", r"\1\2", s, flags=re.IGNORECASE)
    # Strip trailing Chinese/English day unit suffixes even when preceded by spaces
    s = re.sub(
        r"(\d)\s*(?:工作日|日历天|日历日|工日|天|日|days?|d)(?=$|[,，;；\s])",
        r"\1",
        s,
        flags=re.IGNORECASE,
    )
    return s


def parse_date(s: str, fallback: datetime.date | None = None) -> datetime.date:
    txt = (s or "").strip()[:10].replace("/", "-").replace(".", "-")
    m = re.match(r"^(\d{4})-(\d{1,2})-(\d{1,2})$", txt)
    if m:
        try:
            return datetime.date(int(m.group(1)), int(m.group(2)), int(m.group(3)))
        except ValueError:
            pass
    return fallback or datetime.date(2027, 3, 1)


def parse_predecessor_links(
    raw: str,
    total_count: int,
    wbs_to_seq: dict[str, int] | None = None,
    self_seq: int = -1,
) -> tuple[list[PredecessorLink], list[str]]:
    """Parse shorthand like '1', '1SS+5', '3FS+19 d', '15SS+1工日', '26,59FS-30 d', or WBS codes."""
    norm = normalize_predecessor_expr(raw)
    if not norm:
        return [], []
    links: list[PredecessorLink] = []
    warnings: list[str] = []
    tokens = re.split(r"[,，;；\s]+", norm)
    seen: set[tuple[int, str]] = set()
    for tok in tokens:
        if not tok:
            continue
        m = _PRED_TOKEN_RE.match(tok)
        if not m:
            warnings.append(f"无法识别的前置表达式「{tok}」（示例：1、1SS+5、3FS-2）")
            continue
        ref_str, rel_raw, lag_raw = m.group(1), m.group(2), m.group(3)
        target_seq = 0
        if "." in ref_str and wbs_to_seq and ref_str in wbs_to_seq:
            target_seq = wbs_to_seq[ref_str]
        elif ref_str.isdigit():
            val = int(ref_str)
            if 1 <= val <= total_count:
                target_seq = val
            elif wbs_to_seq and ref_str in wbs_to_seq:
                target_seq = wbs_to_seq[ref_str]
        if target_seq <= 0 or target_seq > total_count:
            warnings.append(f"前置序号「{ref_str}」超出有效工序范围 1..{total_count}")
            continue
        if target_seq == self_seq:
            warnings.append(f"工序 {self_seq} 不能将自身设为前置")
            continue
        rel = (rel_raw or "FS").upper()
        lag = int(lag_raw.replace(" ", "")) if lag_raw else 0
        key = (target_seq, rel)
        if key in seen:
            continue
        seen.add(key)
        links.append(PredecessorLink(target_seq=target_seq, rel=rel, lag=lag))
    return links, warnings


class EngineeringCalendar:
    """Maps working-day offsets (0, 1, 2, ...) to real calendar dates skipping stop-work holidays."""

    def __init__(self, start_date: datetime.date, workweek_days: int = 7, holidays: list[HolidayRange] | None = None):
        self.start_date = start_date
        self.workweek_days = max(5, min(7, workweek_days))
        self.stop_ranges: list[tuple[datetime.date, datetime.date, str]] = []
        self.season_ranges: list[tuple[datetime.date, datetime.date, str]] = []
        for h in holidays or []:
            d1 = parse_date(h.start_date, start_date)
            d2 = parse_date(h.end_date, d1)
            if d2 < d1:
                d1, d2 = d2, d1
            if h.skip_work:
                self.stop_ranges.append((d1, d2, h.name))
            else:
                self.season_ranges.append((d1, d2, h.name))
        self._work_to_date_cache: list[datetime.date] = []
        self._ensure_horizon(1600)

    def is_working_day(self, d: datetime.date) -> bool:
        wd = d.weekday()  # 0=Mon .. 6=Sun
        if self.workweek_days == 6 and wd == 6:
            return False
        if self.workweek_days == 5 and wd >= 5:
            return False
        for d1, d2, _ in self.stop_ranges:
            if d1 <= d <= d2:
                return False
        return True

    def _ensure_horizon(self, max_work_offset: int) -> None:
        if len(self._work_to_date_cache) > max_work_offset + 5:
            return
        cur = self._work_to_date_cache[-1] + datetime.timedelta(days=1) if self._work_to_date_cache else self.start_date
        guard = 0
        while len(self._work_to_date_cache) <= max_work_offset + 10 and guard < 20000:
            if self.is_working_day(cur):
                self._work_to_date_cache.append(cur)
            cur += datetime.timedelta(days=1)
            guard += 1
        if not self._work_to_date_cache:
            self._work_to_date_cache.append(self.start_date)

    def work_offset_to_date(self, offset: int) -> datetime.date:
        if offset < 0:
            return self.start_date + datetime.timedelta(days=offset)
        self._ensure_horizon(offset + 2)
        return self._work_to_date_cache[min(offset, len(self._work_to_date_cache) - 1)]

    def date_to_work_offset(self, target: datetime.date) -> int:
        if target <= self.start_date:
            return 0
        self._ensure_horizon((target - self.start_date).days + 10)
        lo, hi = 0, len(self._work_to_date_cache) - 1
        while lo < hi:
            mid = (lo + hi) // 2
            if self._work_to_date_cache[mid] < target:
                lo = mid + 1
            else:
                hi = mid
        return lo


@dataclass
class ComputedTask:
    seq: int
    wbs: str
    level: int
    name: str
    is_summary: bool
    milestone: bool
    duration: int               # working days
    calendar_days: int          # inclusive calendar days span
    quantity: str
    numeric_qty: float
    unit: str
    productivity: float
    predecessors_raw: str
    links: list[PredecessorLink]
    es: int
    ef: int
    ls: int
    lf: int
    tf: int
    ff: int
    is_critical: bool
    start_date: str
    end_date: str
    workers_per_shift: int
    shifts: int
    total_registered_workers: int
    equipment: str
    progress_pct: float
    note: str
    parent_seq: int = 0
    children_seqs: list[int] = field(default_factory=list)

    def to_dict(self) -> dict[str, Any]:
        return {
            "seq": self.seq,
            "wbs": self.wbs,
            "level": self.level,
            "name": self.name,
            "is_summary": self.is_summary,
            "milestone": self.milestone,
            "duration": self.duration,
            "calendar_days": self.calendar_days,
            "quantity": self.quantity,
            "numeric_qty": self.numeric_qty,
            "unit": self.unit,
            "productivity": self.productivity,
            "predecessors": ", ".join(l.format_code() for l in self.links) if self.links else self.predecessors_raw,
            "links": [{"target_seq": l.target_seq, "rel": l.rel, "lag": l.lag, "code": l.format_code()} for l in self.links],
            "es": self.es,
            "ef": self.ef,
            "ls": self.ls,
            "lf": self.lf,
            "tf": self.tf,
            "ff": self.ff,
            "is_critical": self.is_critical,
            "start_date": self.start_date,
            "end_date": self.end_date,
            "workers_per_shift": self.workers_per_shift,
            "shifts": self.shifts,
            "total_registered_workers": self.total_registered_workers,
            "equipment": self.equipment,
            "progress_pct": self.progress_pct,
            "note": self.note,
            "parent_seq": self.parent_seq,
            "children_seqs": self.children_seqs,
        }


@dataclass
class ComputedSchedule:
    meta: ProjectMeta
    tasks: list[ComputedTask]
    total_work_days: int
    total_calendar_days: int
    start_date: str
    end_date: str
    critical_leaf_seqs: list[int]
    critical_path_names: list[str]
    daily_single_shift_workers: list[int]
    daily_registered_workers: list[int]
    peak_single_shift_workers: int
    peak_registered_workers: int
    avg_single_shift_workers: float
    peak_worker_day_offset: int
    peak_worker_date: str
    warnings: list[str]
    compression_advice: list[str]
    spotlight_graph: dict[int, dict[str, list[int]]]

    def to_dict(self) -> dict[str, Any]:
        return {
            "meta": self.meta.to_dict(),
            "total_work_days": self.total_work_days,
            "total_calendar_days": self.total_calendar_days,
            "start_date": self.start_date,
            "end_date": self.end_date,
            "critical_leaf_seqs": self.critical_leaf_seqs,
            "critical_path_names": self.critical_path_names,
            "labor": {
                "daily_single_shift": self.daily_single_shift_workers,
                "daily_registered": self.daily_registered_workers,
                "peak_single_shift": self.peak_single_shift_workers,
                "peak_registered": self.peak_registered_workers,
                "avg_single_shift": round(self.avg_single_shift_workers, 1),
                "peak_day_offset": self.peak_worker_day_offset,
                "peak_date": self.peak_worker_date,
            },
            "warnings": self.warnings,
            "compression_advice": self.compression_advice,
            "spotlight_graph": {str(k): v for k, v in self.spotlight_graph.items()},
            "tasks": [t.to_dict() for t in self.tasks],
        }


def _assign_wbs_codes(tasks: list[ScheduleTask]) -> tuple[list[str], dict[int, int], dict[int, list[int]]]:
    """Derive clean hierarchical WBS codes (1, 1.1, 1.2, 2, 2.1...) and parent/child maps."""
    counters = [0] * 8
    wbs_codes: list[str] = []
    parent_of: dict[int, int] = {}
    children_of: dict[int, list[int]] = {t.seq: [] for t in tasks}
    level_stack: list[tuple[int, int]] = []  # (level, seq)

    for i, t in enumerate(tasks):
        lvl = max(1, min(6, t.level))
        if i == 0:
            lvl = 1
        elif lvl > tasks[i - 1].level + 1:
            lvl = tasks[i - 1].level + 1
        t.level = lvl

        while level_stack and level_stack[-1][0] >= lvl:
            level_stack.pop()
        p_seq = level_stack[-1][1] if level_stack else 0
        parent_of[t.seq] = p_seq
        if p_seq > 0:
            children_of[p_seq].append(t.seq)
        level_stack.append((lvl, t.seq))

        counters[lvl - 1] += 1
        for deeper in range(lvl, len(counters)):
            counters[deeper] = 0
        auto_wbs = ".".join(str(counters[k]) for k in range(lvl))
        wbs_codes.append(t.wbs if t.wbs else auto_wbs)

    return wbs_codes, parent_of, children_of


def _first_leaf_descendant(seq: int, children_of: dict[int, list[int]]) -> int:
    cur = seq
    while children_of.get(cur):
        cur = children_of[cur][0]
    return cur


def _last_leaf_descendant(seq: int, children_of: dict[int, list[int]]) -> int:
    cur = seq
    while children_of.get(cur):
        cur = children_of[cur][-1]
    return cur


def compute_schedule(project: ScheduleProject) -> ComputedSchedule:
    """Run deterministic WBS + CPM six-time calculation + labor dynamic aggregation."""
    meta = project.meta
    base_date = parse_date(meta.start_date)
    cal = EngineeringCalendar(base_date, meta.workweek_days, meta.holidays)
    warnings: list[str] = []

    if not project.tasks:
        s_str = base_date.isoformat()
        return ComputedSchedule(
            meta=meta,
            tasks=[],
            total_work_days=0,
            total_calendar_days=0,
            start_date=s_str,
            end_date=s_str,
            critical_leaf_seqs=[],
            critical_path_names=[],
            daily_single_shift_workers=[],
            daily_registered_workers=[],
            peak_single_shift_workers=0,
            peak_registered_workers=0,
            avg_single_shift_workers=0.0,
            peak_worker_day_offset=0,
            peak_worker_date=s_str,
            warnings=[],
            compression_advice=[],
            spotlight_graph={},
        )

    for i, t in enumerate(project.tasks, 1):
        t.seq = i

    wbs_codes, parent_of, children_of = _assign_wbs_codes(project.tasks)
    wbs_to_seq = {wbs_codes[i]: project.tasks[i].seq for i in range(len(project.tasks))}
    n = len(project.tasks)

    is_summary_map = {t.seq: len(children_of[t.seq]) > 0 for t in project.tasks}

    # Build working durations (quantity / productivity deterministic check!)
    eff_dur: dict[int, int] = {}
    for t in project.tasks:
        if is_summary_map[t.seq]:
            eff_dur[t.seq] = 0
            continue
        if t.milestone:
            eff_dur[t.seq] = 0
            continue
        dur = max(1, t.duration)
        if t.numeric_qty > 0 and t.productivity > 0:
            calc_days = max(1, int(math.ceil(t.numeric_qty / t.productivity)))
            if t.auto_duration:
                dur = calc_days
            elif dur < calc_days:
                warnings.append(
                    f"工效闭合提醒：工序 {t.seq}「{t.name}」按工程量 {t.numeric_qty:g}{t.unit} ÷ 日工效 {t.productivity:g}{t.unit}/d "
                    f"至少需 {calc_days}d，当前计划 {dur}d 偏紧（建议核实并联工作面或调增至 {calc_days}d）。"
                )
        eff_dur[t.seq] = dur

    # Parse predecessor links; remap links pointing to summary tasks onto leaf descendants
    leaf_links: dict[int, list[PredecessorLink]] = {t.seq: [] for t in project.tasks}
    display_links: dict[int, list[PredecessorLink]] = {t.seq: [] for t in project.tasks}
    for t in project.tasks:
        parsed, p_warns = parse_predecessor_links(t.predecessors, n, wbs_to_seq, self_seq=t.seq)
        warnings.extend(p_warns)
        display_links[t.seq] = parsed
        if is_summary_map[t.seq]:
            continue
        resolved: list[PredecessorLink] = []
        for lk in parsed:
            tgt = lk.target_seq
            # Prevent linking to own ancestor summary
            anc = parent_of.get(t.seq, 0)
            is_anc = False
            while anc > 0:
                if anc == tgt:
                    is_anc = True
                    break
                anc = parent_of.get(anc, 0)
            if is_anc:
                warnings.append(f"工序 {t.seq}「{t.name}」忽略了对自身父级分部 {tgt} 的循环前置引用")
                continue
            if is_summary_map[tgt]:
                mapped = _first_leaf_descendant(tgt, children_of) if lk.rel in ("SS", "SF") else _last_leaf_descendant(tgt, children_of)
                resolved.append(PredecessorLink(target_seq=mapped, rel=lk.rel, lag=lk.lag))
            else:
                resolved.append(lk)
        leaf_links[t.seq] = resolved

    # Also inherit parent summary's predecessor links onto child leaves if child has none
    for t in project.tasks:
        if is_summary_map[t.seq]:
            continue
        anc = parent_of.get(t.seq, 0)
        while anc > 0:
            if display_links[anc]:
                for lk in display_links[anc]:
                    mapped = _first_leaf_descendant(lk.target_seq, children_of) if (is_summary_map[lk.target_seq] and lk.rel in ("SS", "SF")) else (
                        _last_leaf_descendant(lk.target_seq, children_of) if is_summary_map[lk.target_seq] else lk.target_seq
                    )
                    if mapped != t.seq:
                        leaf_links[t.seq].append(PredecessorLink(target_seq=mapped, rel=lk.rel, lag=lk.lag))
            anc = parent_of.get(anc, 0)

    leaf_seqs = [t.seq for t in project.tasks if not is_summary_map[t.seq]]
    fixed_offset: dict[int, int] = {}
    for t in project.tasks:
        if not is_summary_map[t.seq] and t.fixed_start:
            f_date = parse_date(t.fixed_start, base_date)
            fixed_offset[t.seq] = cal.date_to_work_offset(f_date)

    es: dict[int, int] = {s: fixed_offset.get(s, 0) for s in leaf_seqs}
    ef: dict[int, int] = {s: es[s] + eff_dur[s] for s in leaf_seqs}

    # Forward relaxation (Bellman-Ford over leaf tasks supporting FS, SS, FF, SF + Lag)
    cycle_detected = False
    max_passes = len(leaf_seqs) + 1
    for pass_idx in range(max_passes):
        changed = False
        for s in leaf_seqs:
            req_es = fixed_offset.get(s, 0)
            dur_s = eff_dur[s]
            for lk in leaf_links[s]:
                p = lk.target_seq
                if p not in es:
                    continue
                if lk.rel == "FS":
                    cand = ef[p] + lk.lag
                elif lk.rel == "SS":
                    cand = es[p] + lk.lag
                elif lk.rel == "FF":
                    cand = ef[p] + lk.lag - dur_s
                elif lk.rel == "SF":
                    cand = es[p] + lk.lag - dur_s
                else:
                    cand = ef[p] + lk.lag
                if cand > req_es:
                    req_es = cand
            req_es = max(0, req_es)
            if req_es != es[s]:
                if pass_idx == max_passes - 1:
                    cycle_detected = True
                    break
                es[s] = req_es
                ef[s] = req_es + dur_s
                changed = True
        if not changed or cycle_detected:
            break

    if cycle_detected:
        warnings.append("检测到前置逻辑存在循环依赖环路，已执行安全截断，请检查前置任务编号。")

    project_horizon = max((ef[s] for s in leaf_seqs), default=0)

    # Backward pass for LS / LF
    lf: dict[int, int] = {s: project_horizon for s in leaf_seqs}
    ls: dict[int, int] = {s: project_horizon - eff_dur[s] for s in leaf_seqs}

    if not cycle_detected:
        for _ in range(len(leaf_seqs)):
            changed = False
            for s in leaf_seqs:
                for lk in leaf_links[s]:
                    p = lk.target_seq
                    if p not in lf:
                        continue
                    dur_p = eff_dur[p]
                    if lk.rel == "FS":
                        allowed_lf = ls[s] - lk.lag
                    elif lk.rel == "SS":
                        allowed_ls = ls[s] - lk.lag
                        allowed_lf = allowed_ls + dur_p
                    elif lk.rel == "FF":
                        allowed_lf = lf[s] - lk.lag
                    elif lk.rel == "SF":
                        allowed_ls = lf[s] - lk.lag
                        allowed_lf = allowed_ls + dur_p
                    else:
                        allowed_lf = ls[s] - lk.lag
                    if allowed_lf < lf[p]:
                        lf[p] = allowed_lf
                        ls[p] = allowed_lf - dur_p
                        changed = True
            if not changed:
                break

    # Build successor adjacency for Free Float (FF) & Spotlight Graph
    succ_links: dict[int, list[tuple[int, PredecessorLink]]] = {s: [] for s in leaf_seqs}
    for s in leaf_seqs:
        for lk in leaf_links[s]:
            if lk.target_seq in succ_links:
                succ_links[lk.target_seq].append((s, lk))

    tf: dict[int, int] = {}
    ff: dict[int, int] = {}
    for s in leaf_seqs:
        tf[s] = max(0, ls[s] - es[s])
        if not succ_links[s]:
            ff[s] = max(0, project_horizon - ef[s])
        else:
            gaps: list[int] = []
            for succ_seq, lk in succ_links[s]:
                if lk.rel == "FS":
                    gaps.append(es[succ_seq] - lk.lag - ef[s])
                elif lk.rel == "SS":
                    gaps.append(es[succ_seq] - lk.lag - es[s])
                elif lk.rel == "FF":
                    gaps.append(ef[succ_seq] - lk.lag - ef[s])
                elif lk.rel == "SF":
                    gaps.append(ef[succ_seq] - lk.lag - es[s])
            ff[s] = max(0, min(gaps)) if gaps else 0

    # Roll up summary WBS tasks bottom-up
    for t in reversed(project.tasks):
        s = t.seq
        if is_summary_map[s]:
            c_seqs = children_of[s]
            es[s] = min(es[c] for c in c_seqs)
            ef[s] = max(ef[c] for c in c_seqs)
            ls[s] = min(ls[c] for c in c_seqs)
            lf[s] = max(lf[c] for c in c_seqs)
            eff_dur[s] = max(0, ef[s] - es[s])
            tf[s] = min(tf[c] for c in c_seqs)
            ff[s] = 0

    # Assemble ComputedTask list with real calendar dates
    computed_tasks: list[ComputedTask] = []
    for idx, t in enumerate(project.tasks):
        s = t.seq
        summary = is_summary_map[s]
        dur_val = eff_dur[s]
        s_date = cal.work_offset_to_date(es[s])
        if dur_val == 0:
            e_date = s_date
            cal_span = 0 if t.milestone else 1
        else:
            e_date = cal.work_offset_to_date(max(es[s], ef[s] - 1))
            cal_span = max(1, (e_date - s_date).days + 1)

        is_crit = (tf[s] <= 0)
        reg_workers = t.workers_per_shift * max(1, t.shifts) if not summary else 0

        computed_tasks.append(
            ComputedTask(
                seq=s,
                wbs=wbs_codes[idx],
                level=t.level,
                name=t.name,
                is_summary=summary,
                milestone=(t.milestone and not summary),
                duration=dur_val,
                calendar_days=cal_span,
                quantity=t.quantity or (f"{t.numeric_qty:g}{t.unit}" if t.numeric_qty > 0 else ""),
                numeric_qty=t.numeric_qty,
                unit=t.unit,
                productivity=t.productivity,
                predecessors_raw=t.predecessors,
                links=display_links[s],
                es=es[s],
                ef=ef[s],
                ls=ls[s],
                lf=lf[s],
                tf=tf[s],
                ff=ff[s],
                is_critical=is_crit,
                start_date=s_date.isoformat(),
                end_date=e_date.isoformat(),
                workers_per_shift=0 if summary else t.workers_per_shift,
                shifts=1 if summary else t.shifts,
                total_registered_workers=reg_workers,
                equipment="" if summary else t.equipment,
                progress_pct=t.progress_pct,
                note=t.note,
                parent_seq=parent_of[s],
                children_seqs=children_of[s],
            )
        )

    task_by_seq = {ct.seq: ct for ct in computed_tasks}

    # Daily labor curve aggregation across working horizon
    horizon = max(1, project_horizon)
    daily_single = [0] * horizon
    daily_reg = [0] * horizon
    for ct in computed_tasks:
        if ct.is_summary or ct.duration <= 0 or ct.workers_per_shift <= 0:
            continue
        for day in range(max(0, ct.es), min(horizon, ct.ef)):
            daily_single[day] += ct.workers_per_shift
            daily_reg[day] += ct.total_registered_workers

    peak_single = max(daily_single, default=0)
    peak_reg = max(daily_reg, default=0)
    avg_single = (sum(daily_single) / len(daily_single)) if daily_single else 0.0
    peak_day_idx = daily_single.index(peak_single) if peak_single > 0 else 0
    peak_date_str = cal.work_offset_to_date(peak_day_idx).isoformat()

    # Critical leaf sequence & ordered primary critical chain
    crit_leaves = [ct.seq for ct in computed_tasks if (not ct.is_summary and ct.is_critical)]
    crit_names = [task_by_seq[s].name for s in crit_leaves]

    # Spotlight upstream/downstream reachability graph for click-to-highlight
    spotlight: dict[int, dict[str, list[int]]] = {}
    for s in leaf_seqs:
        up: set[int] = set()
        stack = [lk.target_seq for lk in leaf_links[s]]
        while stack:
            cur = stack.pop()
            if cur in up or cur not in leaf_links:
                continue
            up.add(cur)
            stack.extend(lk.target_seq for lk in leaf_links[cur])

        down: set[int] = set()
        stack = [succ for succ, _ in succ_links.get(s, [])]
        while stack:
            cur = stack.pop()
            if cur in down or cur not in succ_links:
                continue
            down.add(cur)
            stack.extend(succ for succ, _ in succ_links.get(cur, []))

        spotlight[s] = {"upstream": sorted(up), "downstream": sorted(down)}

    # Summary spotlight = union of children
    for ct in computed_tasks:
        if ct.is_summary:
            up_u: set[int] = set()
            dn_u: set[int] = set()
            desc_leaves: list[int] = []
            q = list(ct.children_seqs)
            while q:
                x = q.pop()
                if is_summary_map.get(x):
                    q.extend(children_of.get(x, []))
                else:
                    desc_leaves.append(x)
            for lf_s in desc_leaves:
                up_u.update(spotlight.get(lf_s, {}).get("upstream", []))
                dn_u.update(spotlight.get(lf_s, {}).get("downstream", []))
            spotlight[ct.seq] = {"upstream": sorted(up_u), "downstream": sorted(dn_u), "descendants": sorted(desc_leaves)}

    proj_start_dt = base_date
    proj_end_dt = cal.work_offset_to_date(max(0, project_horizon - 1)) if project_horizon > 0 else base_date
    total_cal_days = max(1, (proj_end_dt - proj_start_dt).days + 1) if project_horizon > 0 else 0

    # Contract duration check & deterministic compression advice
    compression_advice: list[str] = []
    if meta.contract_limit_days > 0 and total_cal_days > meta.contract_limit_days:
        over = total_cal_days - meta.contract_limit_days
        warnings.append(
            f"合同工期超限预警：当前总日历工期 {total_cal_days}d 超出合同上限 {meta.contract_limit_days}d（超出 {over}d）！"
        )
        crit_sorted = sorted(
            [task_by_seq[s] for s in crit_leaves if task_by_seq[s].duration >= 4],
            key=lambda x: x.duration,
            reverse=True,
        )[:3]
        for ct in crit_sorted:
            cut = max(1, min(over, int(round(ct.duration * 0.2))))
            compression_advice.append(
                f"建议压缩关键工序 [{ct.seq}]「{ct.name}」（当前 {ct.duration}d）：可通过增加并联工作面/改白夜两班制或将后续 FS 改为 SS 流水搭接压缩约 {cut}d。"
            )

    return ComputedSchedule(
        meta=meta,
        tasks=computed_tasks,
        total_work_days=project_horizon,
        total_calendar_days=total_cal_days,
        start_date=proj_start_dt.isoformat(),
        end_date=proj_end_dt.isoformat(),
        critical_leaf_seqs=crit_leaves,
        critical_path_names=crit_names,
        daily_single_shift_workers=daily_single,
        daily_registered_workers=daily_reg,
        peak_single_shift_workers=peak_single,
        peak_registered_workers=peak_reg,
        avg_single_shift_workers=avg_single,
        peak_worker_day_offset=peak_day_idx,
        peak_worker_date=peak_date_str,
        warnings=warnings,
        compression_advice=compression_advice,
        spotlight_graph=spotlight,
    )
