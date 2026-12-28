"""AI / Rule-Driven Construction Topology Templates & Auto-Logic Linker.

Addresses Chief Engineer's two core workflows:
1. "输入隧道开挖、长度多少米或房建工程，AI先把工序逻辑关系链得大差不差，人工只需微调天数"
2. "把没写前置关系的 Excel 工期表丢进去，自动识别层级并把前置/后置逻辑全部链好"
"""

from __future__ import annotations

import datetime
import math
import re
from typing import Any

from .cpm import parse_date
from .models import HolidayRange, ProjectMeta, ScheduleProject, ScheduleTask


def generate_from_engineering_template(
    template_id: str,
    project_name: str = "",
    start_date: str = "2027-03-01",
    main_length_m: float = 0.0,
    contract_limit_days: int = 0,
    include_spring_festival_stop: bool = False,
) -> ScheduleProject:
    """Build a ready-to-compute WBS + FS/SS+Lag engineering schedule from a domain template."""
    tid = (template_id or "tunnel").strip().lower()
    holidays: list[HolidayRange] = []
    if include_spring_festival_stop:
        holidays.append(HolidayRange(name="春节停工休假", start_date="2027-02-06", end_date="2027-02-16", skip_work=True))

    if tid in ("tunnel", "pumped_storage", "cavern", "隧洞", "抽水蓄能"):
        L = main_length_m if main_length_m > 0 else 600.0
        # Deterministic parallel drill-and-blast productivity: ~3.0 m/d class III, ~2.0 m/d class IV -> weighted ~2.6 m/d
        exc_days = max(15, int(math.ceil(L / 2.6)))
        sup_lag = min(6, max(3, exc_days // 15))
        lining_days = max(12, int(math.ceil(L / 9.0)))
        lining_lag = max(12, exc_days // 3)
        pname = project_name or f"抽水蓄能/交通隧洞（主洞 {L:g}m）开挖支护与衬砌施工进度计划"
        rows = [
            dict(name="一、施工准备与洞口工程", level=1, duration=0),
            dict(name="施工测量控制网复测与临建风水电布置", level=2, duration=10, quantity="1项", workers=14, shifts=1, equipment="全站仪/空压机站"),
            dict(name="洞口边仰坡截水沟与分层刷坡喷锚支护", level=2, duration=12, quantity="2850m²", predecessors="2FS-3", workers=20, shifts=1, equipment="湿喷台车1台"),
            dict(name="洞口超前大管棚施作与套拱混凝土浇筑", level=2, duration=9, quantity="42根×30m", predecessors="3", workers=16, shifts=2, equipment="管棚钻机2台"),
            dict(name="进洞条件联合验收（里程碑）", level=2, duration=0, milestone=True, predecessors="4"),
            dict(name="二、主洞钻爆掘进与初期支护（白夜两班平行流水）", level=1, duration=0),
            dict(name="主洞上台阶光面爆破掘进出渣", level=2, duration=exc_days, quantity=f"{L:g}m", numeric_qty=L, unit="m", productivity=2.6, predecessors="5", workers=24, shifts=2, equipment="三臂凿岩台车1台+侧卸装载机"),
            dict(name="初期支护（系统锚杆+钢筋网+湿喷混凝土平行跟进）", level=2, duration=exc_days, quantity=f"{L:g}m", predecessors=f"7SS+{sup_lag}", workers=16, shifts=2, equipment="混凝土湿喷机械手1台", note="滞后掌子面平行施作"),
            dict(name="Ⅳ/Ⅴ类围岩段钢拱架安装与随机预应力锚索", level=2, duration=max(10, exc_days // 2), quantity=f"{round(L*0.35):g}m", predecessors=f"7SS+{sup_lag+4}", workers=14, shifts=2, equipment="锚索钻机2台"),
            dict(name="主洞全线贯通里程碑", level=2, duration=0, milestone=True, predecessors="7, 8, 9"),
            dict(name="三、仰拱填充、防排水与二衬台车模筑混凝土", level=1, duration=0),
            dict(name="仰拱开挖浇筑与仰拱回填层流水推进", level=2, duration=lining_days, quantity=f"{L:g}m", predecessors=f"7SS+{lining_lag}", workers=18, shifts=2, equipment="仰拱栈桥1座"),
            dict(name="环纵向盲管与EVA防水板铺设焊接", level=2, duration=lining_days, quantity=f"{round(L*18):g}m²", predecessors="12SS+6", workers=12, shifts=1, equipment="爬焊机4台"),
            dict(name="液压钢模台车二次衬砌混凝土浇筑与养护", level=2, duration=lining_days + 5, quantity=f"{L:g}m", numeric_qty=L, unit="m", productivity=9.0, predecessors="13SS+5", workers=22, shifts=2, equipment="12m液压衬砌台车1台"),
            dict(name="四、回填固结灌浆、监测消缺与分部验收", level=1, duration=0),
            dict(name="拱顶回填灌浆与无损雷达检测", level=2, duration=12, quantity=f"{L:g}m", predecessors="14FS+7", workers=10, shifts=1, equipment="灌浆泵2台+地质雷达", note="二衬养护达龄期后进场"),
            dict(name="洞内路面电缆沟施工、场地清理及专项竣工验收", level=2, duration=10, quantity="1项", predecessors="16", workers=16, shifts=1),
            dict(name="隧洞工程完工移交（里程碑）", level=2, duration=0, milestone=True, predecessors="17"),
        ]
    elif tid in ("pit", "deep_pit", "基坑", "深基坑"):
        pname = project_name or "深基坑围护桩、内支撑与分层土方开挖专项施工进度计划"
        rows = [
            dict(name="一、测量放线与止水围护桩施工", level=1, duration=0),
            dict(name="场地平整、地下管线物探及导墙施工", level=2, duration=7, quantity="340m", workers=14, shifts=1),
            dict(name="三轴水泥土搅拌桩止水帷幕施工", level=2, duration=16, quantity="340延米", predecessors="2SS+3", workers=18, shifts=2, equipment="三轴搅拌桩机1台"),
            dict(name="钻孔灌注围护排桩施工", level=2, duration=20, quantity="168根", predecessors="3SS+4", workers=24, shifts=2, equipment="旋挖钻机2台"),
            dict(name="冠梁及挡土墙钢筋混凝土施工与养护", level=2, duration=10, quantity="340m", predecessors="4", workers=18, shifts=1),
            dict(name="二、疏干降水与分层分块土方开挖支撑", level=1, duration=0),
            dict(name="坑内管井成井及预降水运行（地下水位降至坑底以下1m）", level=2, duration=10, quantity="22口井", predecessors="4SS+10", workers=8, shifts=2),
            dict(name="第一层土方开挖至第一道支撑底标高", level=2, duration=8, quantity="18500m³", predecessors="5FS+5, 7", workers=16, shifts=2, equipment="挖机3台+渣土车"),
            dict(name="第一道钢筋混凝土内支撑浇筑及养护达80%强度", level=2, duration=12, quantity="420m³", predecessors="8SS+3", workers=26, shifts=1),
            dict(name="第二层土方分段盆式开挖及人工清底至设计基底", level=2, duration=11, quantity="24000m³", predecessors="9FS+5", workers=20, shifts=2, equipment="长臂挖机2台"),
            dict(name="基坑开挖到底验槽里程碑", level=2, duration=0, milestone=True, predecessors="10"),
            dict(name="三、基底垫层、防水底板与换撑拆撑", level=1, duration=0),
            dict(name="随挖随浇C20素混凝土垫层及砖胎膜砌筑", level=2, duration=6, quantity="3600m²", predecessors="10SS+4", workers=18, shifts=1),
            dict(name="地下室底板防水卷材铺贴与大体积底板浇筑", level=2, duration=14, quantity="4300m³", predecessors="11, 13", workers=38, shifts=2, equipment="汽车天泵2台"),
            dict(name="负二层结构及传力带换撑施工、内支撑静力切割拆除", level=2, duration=15, quantity="1项", predecessors="14FS+7", workers=22, shifts=1, equipment="绳锯切割机3台"),
            dict(name="深基坑安全封底移交里程碑", level=2, duration=0, milestone=True, predecessors="15"),
        ]
    elif tid in ("steel", "plant", "钢结构", "厂房"):
        pname = project_name or "工业钢结构厂房基础、主刚架吊装与围护机电施工进度计划"
        rows = [
            dict(name="一、独立基础与地脚螺栓预埋", level=1, duration=0),
            dict(name="测量轴网测设与独立基础土方开挖垫层", level=2, duration=8, quantity="36座基础", workers=16, shifts=1),
            dict(name="独立基础钢筋绑扎、高精度地脚螺栓模具预埋及浇筑", level=2, duration=14, quantity="680m³", predecessors="2SS+3", workers=26, shifts=1),
            dict(name="基础回填夯实与柱底二次找平交接验收", level=2, duration=7, quantity="36座", predecessors="3FS+3", workers=14, shifts=1),
            dict(name="二、主钢构吊装与高强螺栓终拧焊接", level=1, duration=0),
            dict(name="钢柱、柱间支撑及行车梁首跨标准框架吊装校正", level=2, duration=12, quantity="480t", predecessors="4", workers=22, shifts=1, equipment="50t汽车吊2台"),
            dict(name="大跨度屋面钢梁拼装双机抬吊与高强螺栓初终拧", level=2, duration=14, quantity="560t", predecessors="6SS+4", workers=26, shifts=1, equipment="80t汽车吊2台+登高车4台"),
            dict(name="屋面檩条、隅撑、系杆次结构安装及焊缝无损探伤", level=2, duration=10, quantity="210t", predecessors="7SS+5", workers=18, shifts=1),
            dict(name="主体钢结构封顶验收（里程碑）", level=2, duration=0, milestone=True, predecessors="7, 8"),
            dict(name="三、防火防腐涂装、金属屋墙面围护与地坪机电", level=1, duration=0),
            dict(name="钢构件现场补漆与薄型防火涂料喷涂", level=2, duration=11, quantity="12500m²", predecessors="9", workers=16, shifts=1),
            dict(name="屋面双层保温压型彩钢板及天沟虹吸排水安装", level=2, duration=12, quantity="8600m²", predecessors="11SS+3", workers=20, shifts=1),
            dict(name="墙面彩钢板包边、采光带与电动卷帘门窗安装", level=2, duration=10, quantity="6200m²", predecessors="12SS+4", workers=18, shifts=1),
            dict(name="厂房金刚砂耐磨地坪浇筑切缝与防雷接地机电调试", level=2, duration=14, quantity="8400m²", predecessors="12SS+5", workers=24, shifts=2, equipment="激光整平机1台"),
            dict(name="厂房整体竣工联合验收（里程碑）", level=2, duration=0, milestone=True, predecessors="13, 14"),
        ]
    elif tid in ("road", "municipal", "市政", "道路"):
        L = main_length_m if main_length_m > 0 else 1200.0
        pname = project_name or f"市政道路改造及雨污水管网工程（全长 {L:g}m）分段流水进度计划"
        rows = [
            dict(name="一、交通导改与旧路破除清表", level=1, duration=0),
            dict(name="交安封闭围挡、交通导改标识及地下管线探沟核查", level=2, duration=5, quantity=f"{L:g}m", workers=14, shifts=1),
            dict(name="旧路面铣刨破除及外运消纳", level=2, duration=8, quantity=f"{round(L*14):g}m²", predecessors="2SS+2", workers=18, shifts=1, equipment="铣刨机1台+破碎锤2台"),
            dict(name="二、地下雨污水管网与路基分层回填", level=1, duration=0),
            dict(name="污水管道沟槽开挖支护、管道铺设及闭水试验", level=2, duration=16, quantity=f"{L:g}m", predecessors="3SS+3", workers=22, shifts=1, equipment="挖机2台+25t吊车"),
            dict(name="雨水管道及检查井砌筑、中粗砂分层回填压实", level=2, duration=14, quantity=f"{L:g}m", predecessors="5SS+5", workers=20, shifts=1),
            dict(name="路床整形碾压与弯沉检测交验", level=2, duration=8, quantity=f"{round(L*15):g}m²", predecessors="5, 6", workers=14, shifts=1, equipment="22t振动压路机2台"),
            dict(name="三、水稳基层、路缘石与沥青面层摊铺", level=1, duration=0),
            dict(name="两层5%水泥稳定碎石基层摊铺碾压与7天保湿养生", level=2, duration=14, quantity=f"{round(L*15):g}m²", predecessors="7", workers=20, shifts=1, equipment="水稳摊铺机2台"),
            dict(name="花岗岩侧平石安砌与人行道透水砖铺装", level=2, duration=12, quantity=f"{round(L*2):g}m", predecessors="9SS+5", workers=24, shifts=1),
            dict(name="透层封层喷洒及粗细粒式改性沥青混凝土摊铺", level=2, duration=7, quantity=f"{round(L*14):g}m²", predecessors="9FS+7", workers=26, shifts=1, equipment="沥青摊铺机2台+双钢轮压路机", note="水稳基层7d养护期满摊铺"),
            dict(name="热熔交通标线施划、路灯调试及竣工放行（里程碑）", level=2, duration=4, predecessors="10, 11", workers=12, shifts=1),
        ]
    else:
        # Default: Building Main Structure & High-Formwork Concrete
        pname = project_name or "房建主体结构、高支模现浇混凝土与二次结构装修总进度计划"
        rows = [
            dict(name="一、地下室及基础工程", level=1, duration=0),
            dict(name="桩基检测、承台地梁砖胎膜及底板钢筋绑扎", level=2, duration=12, quantity="2600m²", workers=32, shifts=1),
            dict(name="地下室底板混凝土浇筑及地下室墙柱顶板施工", level=2, duration=18, quantity="3100m³", predecessors="2", workers=45, shifts=2, equipment="塔吊2台+地泵1台"),
            dict(name="正负零结构交接及地下室外墙防水回填", level=2, duration=10, quantity="1项", predecessors="3", workers=22, shifts=1),
            dict(name="二、地上主体结构标准层流水施工", level=1, duration=0),
            dict(name="1～5层主体框架/剪力墙满堂架支模、钢筋与混凝土流水", level=2, duration=30, quantity="5层×6d/层", predecessors="4SS+4", workers=58, shifts=1, equipment="塔吊2台+施工电梯"),
            dict(name="6～10层主体框架结构流水施工与高支模专家验收段", level=2, duration=30, quantity="5层×6d/层", predecessors="6", workers=58, shifts=1),
            dict(name="屋面构架层浇筑及主体结构封顶里程碑", level=2, duration=0, milestone=True, predecessors="7"),
            dict(name="三、二次砌体、屋面防水与内外装修机电穿插", level=1, duration=0),
            dict(name="加气块二次结构砌筑构造柱（提前穿插流水）", level=2, duration=28, quantity="1800m³", predecessors="6FS+10", workers=30, shifts=1, note="主体验收分段穿插"),
            dict(name="机电消防风管水电主干管桥架预埋安装", level=2, duration=32, quantity="全楼", predecessors="10SS+5", workers=26, shifts=1),
            dict(name="屋面保温找坡防水卷材及刚性保护层施工", level=2, duration=14, quantity="1450m²", predecessors="8", workers=16, shifts=1),
            dict(name="内外墙抹灰、外墙保温真石漆及门窗幕墙安装", level=2, duration=26, quantity="16800m²", predecessors="10, 12SS+4", workers=36, shifts=1),
            dict(name="室内精装地砖吊顶、电梯水电联调与消防专项竣工验收", level=2, duration=18, quantity="1项", predecessors="11, 13", workers=28, shifts=1),
            dict(name="竣工备案移交（里程碑）", level=2, duration=0, milestone=True, predecessors="14"),
        ]

    meta = ProjectMeta(
        project_name=pname,
        start_date=start_date,
        contract_limit_days=contract_limit_days,
        holidays=holidays,
    )
    tasks = [ScheduleTask.from_dict(r, i + 1) for i, r in enumerate(rows)]
    return ScheduleProject(meta=meta, tasks=tasks)


# Construction phase keywords for intelligent auto-chaining of bare Excel sheets without predecessors
_PARALLEL_KEYWORDS = (
    ("开挖", "支护", 3),
    ("掘进", "支护", 3),
    ("掘进", "初期支护", 3),
    ("止水帷幕", "灌注桩", 4),
    ("围护桩", "降水", 5),
    ("仰拱", "防水", 5),
    ("防水", "衬砌", 4),
    ("二次衬砌", "灌浆", 7),  # FS+7 curing
    ("水稳", "沥青", -7),     # marker for FS+7 curing
    ("砌筑", "机电", 5),
    ("砌筑", "水电", 5),
    ("屋面板", "墙面板", 3),
    ("彩钢", "地坪", 4),
)


def auto_link_bare_tasks(
    tasks: list[ScheduleTask],
    parsed_dates: list[tuple[str, str]] | None = None,
    explicit_durations: list[bool] | None = None,
) -> int:
    """Automatically infer FS and SS+Lag dependencies for unlinked tasks (e.g. imported from Excel).

    - Preserves any existing formula-extracted or explicit `t.predecessors`, filling ONLY unlinked leaves.
    - If staggered start/end dates exist in the Excel rows (`parsed_dates`), reverse-engineers
      `FS+lag` or `SS+lag` across all earlier tasks (strictly acyclic) so the schedule is 100% live-linked!
    - Otherwise uses construction engineering domain phase rules + sequential/parallel heuristics.
    Returns number of tasks linked.
    """
    if len(tasks) <= 1:
        return 0

    # Determine which rows are WBS summary parents
    is_summary = [False] * len(tasks)
    for i in range(len(tasks) - 1):
        if tasks[i + 1].level > tasks[i].level:
            is_summary[i] = True

    leaf_indices = [i for i in range(len(tasks)) if not is_summary[i]]
    if len(leaf_indices) <= 1:
        return 0

    existing_links = sum(1 for i in leaf_indices if tasks[i].predecessors.strip())
    linked_count = 0

    # Mode A: Reverse-engineer links from existing Excel start/end dates!
    has_valid_dates = False
    non_empty_starts: list[str] = []
    if parsed_dates and len(parsed_dates) == len(tasks):
        non_empty_starts = [parsed_dates[i][0] for i in leaf_indices if parsed_dates[i][0]]
        has_valid_dates = (
            len(non_empty_starts) >= max(2, len(leaf_indices) // 2)
            and len(set(non_empty_starts)) >= 2
        )

    if has_valid_dates and parsed_dates:
        base_dt = min(parse_date(s) for s in non_empty_starts)
        starts: dict[int, int] = {}
        ends: dict[int, int] = {}
        dated_leaves: list[int] = []

        for idx in leaf_indices:
            s_raw, e_raw = parsed_dates[idx]
            if not s_raw:
                continue
            dated_leaves.append(idx)
            sd = parse_date(s_raw, base_dt)
            starts[idx] = max(0, (sd - base_dt).days)
            has_exp_dur = bool(explicit_durations and idx < len(explicit_durations) and explicit_durations[idx])
            if not tasks[idx].milestone and not has_exp_dur and e_raw:
                ed = parse_date(e_raw, sd)
                tasks[idx].duration = max(1, (ed - sd).days + 1)
            ends[idx] = starts[idx] + (0 if tasks[idx].milestone else max(1, tasks[idx].duration))

        # Sort dated leaves chronologically so inferred edges strictly go earlier -> later (zero cycles!)
        ordered = sorted(dated_leaves, key=lambda idx: (starts[idx], ends[idx], idx))
        anchor_idx = ordered[0]
        anchor_seq = tasks[anchor_idx].seq

        for order_pos, cur_i in enumerate(ordered):
            if order_pos == 0:
                continue
            if tasks[cur_i].predecessors.strip():
                continue
            s_cur = starts[cur_i]
            prior_candidates = ordered[:order_pos]

            # 1) Exact FS+0 handoff (prefer closest preceding row in table)
            exact_fs = [c for c in prior_candidates if ends[c] == s_cur]
            if exact_fs:
                chosen = min(exact_fs, key=lambda c: abs(cur_i - c))
                tasks[cur_i].predecessors = f"{tasks[chosen].seq}"
                linked_count += 1
                continue

            # 2) Short positive FS+lag (1..30 days gap, prefer smallest lag then closest row)
            near_fs = [c for c in prior_candidates if 0 < (s_cur - ends[c]) <= 30]
            if near_fs:
                chosen = min(near_fs, key=lambda c: (s_cur - ends[c], abs(cur_i - c)))
                lag = s_cur - ends[chosen]
                tasks[cur_i].predecessors = f"{tasks[chosen].seq}FS+{lag}"
                linked_count += 1
                continue

            # 3) Overlapping SS+lag (prefer closest preceding overlapping task)
            overlaps = [c for c in prior_candidates if starts[c] <= s_cur < ends[c]]
            if overlaps:
                chosen = min(overlaps, key=lambda c: (abs(cur_i - c), s_cur - starts[c]))
                lag = s_cur - starts[chosen]
                tasks[cur_i].predecessors = f"{tasks[chosen].seq}SS+{lag}" if lag > 0 else f"{tasks[chosen].seq}SS"
                linked_count += 1
                continue

            # 4) Fallback: anchor to project start leaf with SS+s_cur
            tasks[cur_i].predecessors = f"{anchor_seq}SS+{s_cur}" if s_cur > 0 else f"{anchor_seq}SS"
            linked_count += 1

        # Link any undated auxiliary leaf rows in a partially-dated table to their nearest preceding leaf
        for pos, cur_i in enumerate(leaf_indices):
            if cur_i in starts or tasks[cur_i].predecessors.strip():
                continue
            if pos > 0:
                tasks[cur_i].predecessors = f"{tasks[leaf_indices[pos - 1]].seq}"
            elif anchor_idx != cur_i:
                tasks[cur_i].predecessors = f"{anchor_seq}"
            else:
                continue
            linked_count += 1

        return linked_count

    if existing_links > 0:
        return 0

    # Mode B: Construction craft domain heuristic auto-chaining
    for pos in range(1, len(leaf_indices)):
        cur_i = leaf_indices[pos]
        prev_i = leaf_indices[pos - 1]
        cur_t = tasks[cur_i]
        prev_t = tasks[prev_i]
        expr = f"{prev_t.seq}"

        for kw_a, kw_b, lag_hint in _PARALLEL_KEYWORDS:
            if kw_a in prev_t.name and kw_b in cur_t.name:
                if lag_hint < 0 or (kw_a == "二次衬砌" and kw_b == "灌浆"):
                    expr = f"{prev_t.seq}FS+{abs(lag_hint)}"
                else:
                    lag = min(lag_hint, max(1, prev_t.duration // 2))
                    expr = f"{prev_t.seq}SS+{lag}"
                break

        # Curing keywords -> add +7d FS lag automatically
        if expr == f"{prev_t.seq}" and re.search(r"(养护|水稳|底板浇筑|二衬)", prev_t.name) and re.search(r"(拆撑|沥青|灌浆|回填)", cur_t.name):
            expr = f"{prev_t.seq}FS+7"

        cur_t.predecessors = expr
        linked_count += 1

    return linked_count
