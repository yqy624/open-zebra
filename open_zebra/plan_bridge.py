"""Bridge to Formal Construction Organization Design / Special Construction Plan (专项施工方案第3章).

Outputs:
  1. Locked 7-column Markdown table `表3.1-1 施工计划工期表` (zero backticks, strict column closure);
  2. `resource_bus.json` dictionary with explicit single-shift peak vs two-shift registered total workers;
  3. Critical path & schedule guarantee narrative ready for Word `.docx` assembly.
"""

from __future__ import annotations

from typing import Any

from .cpm import ComputedSchedule


def generate_construction_plan_ch3_markdown(sched: ComputedSchedule) -> str:
    """Generate Chapter 3.1 progress narrative + locked 7-column Table 3.1-1."""
    crit_str = " → ".join(sched.critical_path_names) if sched.critical_path_names else "主体控制线路"
    has_two_shift = any((not t.is_summary and t.shifts >= 2) for t in sched.tasks)
    if sched.peak_single_shift_workers > 0:
        shift_clause = (
            f"现场关键控制性工序实行白夜两班制作业，全周期单班作业面最高同时作业人数为{sched.peak_single_shift_workers}人"
            f"（出现在{sched.peak_worker_date}），白夜两班制施工作业班组在册配置总人数峰值为{sched.peak_registered_workers}人，"
            f"日均单班作业人数为{sched.avg_single_shift_workers:.1f}人。"
            if has_two_shift
            else f"现场施工作业全周期高峰同时作业人数为{sched.peak_single_shift_workers}人（出现在{sched.peak_worker_date}），"
                 f"日均作业人数为{sched.avg_single_shift_workers:.1f}人。"
        )
    else:
        shift_clause = ""

    lines = [
        "## 3.1 施工进度计划",
        "",
        f"本工程《{sched.meta.project_name}》计划开工日期为{sched.start_date}，计划完工日期为{sched.end_date}，"
        f"计划总日历工期为{sched.total_calendar_days}d（有效施工作业天数为{sched.total_work_days}d）。"
        f"经关键路径法（CPM）与双代号时标网络图拓扑核算，本工程关键控制线路为：{crit_str}。"
        f"{shift_clause}各分部分项工序排期与逻辑搭接详见表3.1-1及附图《施工进度计划横道图及双代号时标网络图》。",
        "",
        "**表3.1-1 施工计划工期表**",
        "",
        "| 序号 | 施工部位（或工序名称） | 工程量/进尺 | 计划开始时间 | 计划完成时间 | 工期（d） | 备注 |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]

    for t in sched.tasks:
        qty_cell = t.quantity if t.quantity else "/"
        pred_desc = ("紧前：" + "、".join(l.format_code() for l in t.links)) if t.links else ("起始工序" if not t.is_summary else "分部汇总")
        crit_tag = "关键工序" if (t.is_critical and not t.is_summary) else ("里程碑节点" if t.milestone else "")
        note_parts = [x for x in (crit_tag, pred_desc, t.equipment, t.note) if x]
        note_cell = "；".join(note_parts) if note_parts else "/"
        dur_cell = "0（节点）" if t.milestone else str(t.calendar_days)
        name_cell = t.name.replace("|", "｜").replace("`", "")
        lines.append(
            f"| {t.seq} | {name_cell} | {qty_cell} | {t.start_date} | {t.end_date} | {dur_cell} | {note_cell} |"
        )

    lines.extend([
        "",
        "注：表中各工序持续时间已按现场投入并联机械台班真实循环工效核算闭合，关键线路工序实行日巡查与前锋线周纠偏动态管控。",
        "",
    ])
    return "\n".join(lines)


def build_resource_bus_payload(sched: ComputedSchedule) -> dict[str, Any]:
    """Structured resource_bus.json payload ensuring Chapter 1/3/6 consistency."""
    equip_list = sorted({t.equipment for t in sched.tasks if (not t.is_summary and t.equipment)})
    return {
        "project_name": sched.meta.project_name,
        "start_date": sched.start_date,
        "end_date": sched.end_date,
        "total_work_days": sched.total_work_days,
        "total_calendar_days": sched.total_calendar_days,
        "critical_path": sched.critical_path_names,
        "peak_single_shift_workers": sched.peak_single_shift_workers,
        "peak_two_shift_registered_workers": sched.peak_registered_workers,
        "average_single_shift_workers": round(sched.avg_single_shift_workers, 1),
        "peak_worker_date": sched.peak_worker_date,
        "primary_equipment_tags": equip_list,
    }
