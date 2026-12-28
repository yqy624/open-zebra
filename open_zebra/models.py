"""Core data models for OpenZebra construction schedules."""

from __future__ import annotations

from dataclasses import dataclass, field, asdict
from typing import Any


@dataclass
class HolidayRange:
    """Non-working or reduced-efficiency period on the engineering calendar."""
    name: str
    start_date: str  # YYYY-MM-DD
    end_date: str    # YYYY-MM-DD (inclusive)
    skip_work: bool = True  # True = full work stoppage; False = annotated season window


@dataclass
class PredecessorLink:
    """Parsed dependency link such as 1FS+0, 1SS+5, 3FF+2, 2FS-1."""
    target_seq: int
    rel: str = "FS"   # FS | SS | FF | SF
    lag: int = 0      # working days (+/-)

    def format_code(self) -> str:
        rel_str = "" if (self.rel == "FS" and self.lag == 0) else self.rel
        if self.lag > 0:
            return f"{self.target_seq}{rel_str}+{self.lag}"
        if self.lag < 0:
            return f"{self.target_seq}{rel_str}{self.lag}"
        return f"{self.target_seq}{rel_str}"


@dataclass
class ScheduleTask:
    """Input task row (supports WBS summary rows, leaf activities, and 0-day milestones)."""
    seq: int
    name: str
    wbs: str = ""
    level: int = 1                 # 1 = top-level, 2 = child, 3 = grandchild...
    duration: int = 5              # working days (0 = milestone)
    quantity: str = ""             # e.g. "850m" or "12500m³"
    numeric_qty: float = 0.0       # optional numeric quantity for deterministic calc
    unit: str = ""                 # e.g. "m", "m³", "t"
    productivity: float = 0.0      # daily output (e.g. 3.0 m/d); if >0 & auto_calc, drives duration
    auto_duration: bool = False
    predecessors: str = ""         # e.g. "1SS+5, 2FS+2"
    fixed_start: str = ""          # optional YYYY-MM-DD constraint (Start No Earlier Than)
    workers_per_shift: int = 0     # single-shift concurrent crew size
    shifts: int = 1                # 1 = single shift, 2 = day/night two-shift
    equipment: str = ""            # primary equipment tag, e.g. "三臂凿岩台车1台"
    progress_pct: float = 0.0      # 0..100 for actual progress front-line (前锋线)
    milestone: bool = False
    note: str = ""

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, raw: dict[str, Any], fallback_seq: int = 1) -> "ScheduleTask":
        seq = int(raw.get("seq") or fallback_seq)
        dur_raw = raw.get("duration", raw.get("dur", 5))
        try:
            dur = max(0, int(round(float(dur_raw))))
        except (TypeError, ValueError):
            dur = 5
        ms = bool(raw.get("milestone", False)) or dur == 0
        if ms:
            dur = 0
        lvl = max(1, min(6, int(raw.get("level", 1) or 1)))
        n_qty = float(raw.get("numeric_qty", 0.0) or 0.0)
        prod = float(raw.get("productivity", 0.0) or 0.0)
        auto_d = bool(raw.get("auto_duration", False))
        wps = max(0, int(raw.get("workers_per_shift", raw.get("workers", 0)) or 0))
        shifts = max(1, min(3, int(raw.get("shifts", 1) or 1)))
        pct = max(0.0, min(100.0, float(raw.get("progress_pct", 0.0) or 0.0)))
        return cls(
            seq=seq,
            name=str(raw.get("name") or f"工序 {seq}").strip(),
            wbs=str(raw.get("wbs") or "").strip(),
            level=lvl,
            duration=dur,
            quantity=str(raw.get("quantity") or "").strip(),
            numeric_qty=n_qty,
            unit=str(raw.get("unit") or "").strip(),
            productivity=prod,
            auto_duration=auto_d,
            predecessors=str(raw.get("predecessors", raw.get("pred", "")) or "").strip(),
            fixed_start=str(raw.get("fixed_start", raw.get("fixedStart", "")) or "").strip(),
            workers_per_shift=wps,
            shifts=shifts,
            equipment=str(raw.get("equipment") or "").strip(),
            progress_pct=pct,
            milestone=ms,
            note=str(raw.get("note") or "").strip(),
        )


@dataclass
class ProjectMeta:
    """Engineering drawing title block & schedule constraints."""
    project_name: str = "新建工程施工总进度计划"
    owner_unit: str = "建设单位"
    supervision_unit: str = "监理单位"
    builder_unit: str = "施工总承包单位"
    drawing_no: str = "施组-进度-01"
    author: str = "技术负责人"
    reviewer: str = "项目总工"
    approver: str = "项目经理"
    start_date: str = "2027-03-01"
    contract_limit_days: int = 0   # >0 checks contract limit & suggests compression
    status_date: str = ""          # optional YYYY-MM-DD inspection date for 前锋线
    workweek_days: int = 7         # 7 = full engineering calendar, 6 = Sunday off, 5 = Mon-Fri
    holidays: list[HolidayRange] = field(default_factory=list)

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> "ProjectMeta":
        hols = [
            HolidayRange(
                name=str(h.get("name") or "停工期"),
                start_date=str(h.get("start_date") or ""),
                end_date=str(h.get("end_date") or ""),
                skip_work=bool(h.get("skip_work", True)),
            )
            for h in (raw.get("holidays") or [])
            if isinstance(h, dict) and h.get("start_date") and h.get("end_date")
        ]
        return cls(
            project_name=str(raw.get("project_name", raw.get("projName", "新建工程施工总进度计划"))).strip(),
            owner_unit=str(raw.get("owner_unit", raw.get("ownerUnit", ""))).strip(),
            supervision_unit=str(raw.get("supervision_unit", "")).strip(),
            builder_unit=str(raw.get("builder_unit", raw.get("builderUnit", ""))).strip(),
            drawing_no=str(raw.get("drawing_no", "施组-进度-01")).strip(),
            author=str(raw.get("author", "技术部")).strip(),
            reviewer=str(raw.get("reviewer", "项目总工")).strip(),
            approver=str(raw.get("approver", "项目经理")).strip(),
            start_date=str(raw.get("start_date", raw.get("projStart", "2027-03-01"))).strip() or "2027-03-01",
            contract_limit_days=max(0, int(raw.get("contract_limit_days", 0) or 0)),
            status_date=str(raw.get("status_date", "")).strip(),
            workweek_days=max(5, min(7, int(raw.get("workweek_days", 7) or 7))),
            holidays=hols,
        )


@dataclass
class ScheduleProject:
    """Complete serializable OpenZebra project document."""
    meta: ProjectMeta
    tasks: list[ScheduleTask]

    def to_dict(self) -> dict[str, Any]:
        return {
            "schema": "open-zebra/v1",
            "meta": self.meta.to_dict(),
            "tasks": [t.to_dict() for t in self.tasks],
        }

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> "ScheduleProject":
        meta_raw = raw.get("meta") if isinstance(raw.get("meta"), dict) else raw
        meta = ProjectMeta.from_dict(meta_raw)
        tasks_raw = raw.get("tasks") or []
        tasks = [
            ScheduleTask.from_dict(t, i + 1)
            for i, t in enumerate(tasks_raw)
            if isinstance(t, dict)
        ]
        for idx, task in enumerate(tasks, 1):
            task.seq = idx
        return cls(meta=meta, tasks=tasks)
