//! Bridge to Formal Construction Organization Design / Special Construction Plan
//! (`专项施工方案 第3章 施工进度计划` + `第4章 资源配置计划` 全套四张闭合标准表).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use chrono::Duration;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cpm::{ComputedSchedule, ComputedTask};
use crate::util::{fmt_g, parse_date};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter4TradeRow {
    pub trade_name: String,
    pub cert_note: String,
    pub monthly_peaks: Vec<i32>,
    pub peak_workers: i32,
    pub main_tasks_desc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter4EquipmentRow {
    pub seq: usize,
    pub equip_name: String,
    pub spec_hint: String,
    pub count_desc: String,
    pub entry_date: String,
    pub exit_date: String,
    pub work_parts: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter4MaterialRow {
    pub material_name: String,
    pub unit: String,
    pub total_qty: f64,
    pub peak_month: String,
    pub peak_qty: f64,
    pub monthly_values: Vec<f64>,
    pub supply_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter4InstrumentRow {
    pub seq: usize,
    pub name: String,
    pub model_accuracy: String,
    pub unit: String,
    pub count: usize,
    pub entry_date: String,
    pub purpose: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter4ResourcePlan {
    pub months: Vec<String>,
    pub trades: Vec<Chapter4TradeRow>,
    pub equipment: Vec<Chapter4EquipmentRow>,
    pub materials: Vec<Chapter4MaterialRow>,
    pub instruments: Vec<Chapter4InstrumentRow>,
}

fn decompose_task_trades(t: &ComputedTask) -> Vec<(&'static str, &'static str, f64)> {
    let n = &t.name;
    if n.contains("钻爆") || n.contains("洞挖") || n.contains("掘进") {
        vec![
            ("凿岩风钻及台车操作工", "熟练特种作业", 0.35),
            ("爆破作业工及安全员", "持公安爆破作业证", 0.15),
            ("挖装出渣机械司助", "持特种机械操作证", 0.25),
            ("辅助及文明施工普工", "三级安全教育合格", 0.25),
        ]
    } else if n.contains("开挖") || n.contains("土方") || n.contains("清表") || n.contains("路基") {
        vec![
            ("挖掘装载及运输司助", "持工程机械操作证", 0.40),
            ("测量放线及修坡技工", "持工程测量上岗证", 0.20),
            ("现场配合及防护普工", "三级安全教育合格", 0.40),
        ]
    } else if n.contains("初支")
        || n.contains("喷锚")
        || n.contains("管棚")
        || n.contains("支护")
        || n.contains("桩")
        || n.contains("帷幕")
    {
        vec![
            ("喷锚及钻孔注浆支护工", "专项工艺考核合格", 0.40),
            ("钢筋及钢拱架加工工", "熟练技工", 0.25),
            ("电焊及气割作业工", "持应急局熔化焊接证", 0.20),
            ("拌浆及辅助普工", "三级安全教育合格", 0.15),
        ]
    } else if n.contains("二衬")
        || n.contains("衬砌")
        || n.contains("混凝土")
        || n.contains("浇筑")
        || n.contains("仰拱")
        || n.contains("主体")
        || n.contains("冠梁")
        || n.contains("支撑")
        || n.contains("底板")
    {
        vec![
            ("混凝土浇筑及振捣工", "专项交底考核合格", 0.35),
            ("模板及液压台车安装工", "熟练技工", 0.25),
            ("钢筋制安绑扎工", "熟练技工", 0.28),
            ("脚手架搭设架子工", "持建筑架子工特种证", 0.12),
        ]
    } else if n.contains("钢构") || n.contains("钢柱") || n.contains("刚架") || n.contains("吊装") {
        vec![
            ("起重信号司索工", "持建筑起重司索信号证", 0.25),
            ("钢结构吊装拼装工", "持高处作业特种证", 0.40),
            ("二氧化碳气体保护焊工", "持焊工特种作业操作证", 0.25),
            ("施工临时用电电工", "持低压电工特种作业证", 0.10),
        ]
    } else if n.contains("防水") || n.contains("防排水") || n.contains("水稳") || n.contains("沥青") || n.contains("砌") {
        vec![
            ("防水焊缝/摊铺专业技工", "专项工艺实操合格", 0.55),
            ("质检试验及测量工", "持试验/测量员证", 0.15),
            ("材料转运及辅助普工", "三级安全教育合格", 0.30),
        ]
    } else {
        vec![
            ("工程测量及试验检测工", "持测量/试验员上岗证", 0.30),
            ("机电保障电工及机修工", "持电工特种作业操作证", 0.25),
            ("综合施工作业技工", "三级安全教育合格", 0.45),
        ]
    }
}

pub fn build_chapter4_resource_plan(sched: &ComputedSchedule) -> Chapter4ResourcePlan {
    let months: Vec<String> = sched.intensity_months.iter().map(|m| m.month.clone()).collect();
    let num_m = months.len();
    let horizon = sched.total_work_days.max(1) as usize;
    let base_dt = parse_date(&sched.start_date, None);

    // 1. Build daily headcount by trade across [0..horizon) so monthly peaks are exact
    let mut trade_order: Vec<&'static str> = Vec::new();
    let mut trade_cert: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    let mut trade_daily: BTreeMap<&'static str, Vec<i32>> = BTreeMap::new();
    let mut trade_tasks: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();

    for t in &sched.tasks {
        if t.is_summary || t.duration <= 0 || t.total_registered_workers <= 0 {
            continue;
        }
        let total_reg = t.total_registered_workers;
        let splits = decompose_task_trades(t);
        let mut allocated = 0i32;
        let mut counts: Vec<(&'static str, &'static str, i32)> = Vec::with_capacity(splits.len());
        for (idx, &(tr_name, cert, share)) in splits.iter().enumerate() {
            let cnt = if idx + 1 == splits.len() {
                (total_reg - allocated).max(1)
            } else {
                ((total_reg as f64) * share).round().max(1.0) as i32
            };
            allocated += cnt;
            counts.push((tr_name, cert, cnt));
        }

        let d_start = (t.es.max(0) as usize).min(horizon);
        let d_end = (t.ef.max(0) as usize).min(horizon).max(d_start);
        for (tr_name, cert, cnt) in counts {
            if !trade_daily.contains_key(tr_name) {
                trade_order.push(tr_name);
                trade_cert.insert(tr_name, cert);
                trade_daily.insert(tr_name, vec![0i32; horizon]);
            }
            if let Some(vec_d) = trade_daily.get_mut(tr_name) {
                for slot in &mut vec_d[d_start..d_end] {
                    *slot += cnt;
                }
            }
            let entry = trade_tasks.entry(tr_name).or_default();
            if entry.len() < 3 && !entry.contains(&t.name) {
                entry.push(t.name.clone());
            }
        }
    }

    let mut trades = Vec::with_capacity(trade_order.len());
    for tr_name in trade_order {
        let vec_d = &trade_daily[tr_name];
        let mut m_peaks = Vec::with_capacity(num_m);
        for mb in &sched.intensity_months {
            let s_i = (mb.start_offset.max(0) as usize).min(horizon);
            let e_i = (mb.end_offset.max(0) as usize).min(horizon).max(s_i);
            let pk = vec_d[s_i..e_i].iter().copied().max().unwrap_or(0);
            m_peaks.push(pk);
        }
        let overall_pk = vec_d.iter().copied().max().unwrap_or(0);
        trades.push(Chapter4TradeRow {
            trade_name: tr_name.to_string(),
            cert_note: trade_cert.get(tr_name).copied().unwrap_or("").to_string(),
            monthly_peaks: m_peaks,
            peak_workers: overall_pk,
            main_tasks_desc: trade_tasks
                .get(tr_name)
                .map(|v| v.join("、"))
                .unwrap_or_default(),
        });
    }

    // 2. Build Equipment Entry/Exit Schedule strictly linked to Chapter 3 task dates
    static RE_EQ_SPLIT: OnceLock<Regex> = OnceLock::new();
    static RE_EQ_CNT: OnceLock<Regex> = OnceLock::new();
    let re_split = RE_EQ_SPLIT.get_or_init(|| Regex::new(r"[+＋、，,;；/]+").unwrap());
    let re_cnt = RE_EQ_CNT.get_or_init(|| Regex::new(r"^(.*?)(\d+\s*[台套座辆榀部线组])$").unwrap());

    struct EqAccum {
        spec: String,
        count_desc: String,
        min_start: String,
        max_end: String,
        parts: Vec<String>,
    }
    let mut eq_map: BTreeMap<String, EqAccum> = BTreeMap::new();
    let mut eq_keys_ordered: Vec<String> = Vec::new();

    for t in &sched.tasks {
        if t.is_summary || t.equipment.trim().is_empty() {
            continue;
        }
        for tok in re_split.split(&t.equipment) {
            let clean_tok = tok.trim();
            if clean_tok.is_empty() {
                continue;
            }
            let (ename, cnt_s) = if let Some(caps) = re_cnt.captures(clean_tok) {
                let n = caps[1].trim();
                (
                    if n.is_empty() { clean_tok } else { n }.to_string(),
                    caps[2].replace(' ', ""),
                )
            } else {
                (clean_tok.to_string(), "1台/套".to_string())
            };

            // Entry date = 3 days prior to task start for assembly/inspection, clamped >= project start
            let t_sd = parse_date(&t.start_date, Some(base_dt));
            let prep_dt = (t_sd - Duration::days(3)).max(base_dt);
            let entry_iso = prep_dt.format("%Y-%m-%d").to_string();

            if !eq_map.contains_key(&ename) {
                eq_keys_ordered.push(ename.clone());
                eq_map.insert(
                    ename.clone(),
                    EqAccum {
                        spec: "国标合格在检设备".to_string(),
                        count_desc: cnt_s,
                        min_start: entry_iso,
                        max_end: t.end_date.clone(),
                        parts: vec![t.name.clone()],
                    },
                );
            } else if let Some(acc) = eq_map.get_mut(&ename) {
                if entry_iso < acc.min_start {
                    acc.min_start = entry_iso;
                }
                if t.end_date > acc.max_end {
                    acc.max_end = t.end_date.clone();
                }
                if acc.parts.len() < 3 && !acc.parts.contains(&t.name) {
                    acc.parts.push(t.name.clone());
                }
            }
        }
    }

    // Also include batching plant / primary intensity sizing rows so peak capacity is reflected in Table 4.2-1
    for s in &sched.intensity_series {
        let (_, _, unit_cap, eq_label) = crate::cpm::canonical_intensity_meta(&s.category, &s.unit);
        let key = format!("{}（高峰产能校核配置）", eq_label);
        if !eq_map.contains_key(&key) && !eq_keys_ordered.iter().any(|k| k.contains(eq_label)) {
            eq_keys_ordered.push(key.clone());
            eq_map.insert(
                key,
                EqAccum {
                    spec: format!("单套月有效产能 ≥{}{}", fmt_g(unit_cap), s.unit),
                    count_desc: format!("{}套", s.recommended_units),
                    min_start: sched.start_date.clone(),
                    max_end: sched.end_date.clone(),
                    parts: vec![format!("全周期{}（高峰月 {}）", s.label, s.peak_month)],
                },
            );
        }
    }

    let equipment: Vec<Chapter4EquipmentRow> = eq_keys_ordered
        .into_iter()
        .enumerate()
        .filter_map(|(i, k)| {
            let acc = eq_map.remove(&k)?;
            Some(Chapter4EquipmentRow {
                seq: i + 1,
                equip_name: k,
                spec_hint: acc.spec,
                count_desc: acc.count_desc,
                entry_date: acc.min_start,
                exit_date: acc.max_end,
                work_parts: acc.parts.join("、"),
            })
        })
        .collect();

    // 3. Build Monthly Material & Aggregate Supply Plan closed 1:1 with Chapter 3 intensity
    let mut materials: Vec<Chapter4MaterialRow> = Vec::new();
    for s in &sched.intensity_series {
        if s.category == "earthwork" || s.category == "linear_advance" {
            continue;
        }
        let mat_name = match s.category.as_str() {
            "concrete" => "商品/拌合结构混凝土".to_string(),
            "rebar_steel" => "HRB400E钢筋及型钢构件".to_string(),
            "cement_grout" => "P.O 42.5散装水泥及灌浆料".to_string(),
            "waterproof_surface" => "高分子防水板及专项面层主材".to_string(),
            "masonry" => "蒸压加气混凝土砌块及砌筑砂浆".to_string(),
            _ => s.label.clone(),
        };
        materials.push(Chapter4MaterialRow {
            material_name: mat_name,
            unit: s.unit.clone(),
            total_qty: s.total_qty,
            peak_month: s.peak_month.clone(),
            peak_qty: s.peak_value,
            monthly_values: s.monthly_values.clone(),
            supply_note: "按月计划提前5d锁仓备料，现场保持高峰月15%安全库存".to_string(),
        });

        // Append derived Sand, Gravel & Cement raw material supply rows when concrete exists!
        if s.category == "concrete" {
            if let Some(ref mix) = s.concrete_mix {
                let r1 = |v: f64| (v * 10.0).round() / 10.0;
                materials.push(Chapter4MaterialRow {
                    material_name: "↳ 混凝土配套散装水泥（派生核算）".to_string(),
                    unit: "t".to_string(),
                    total_qty: mix.cement_total_t,
                    peak_month: s.peak_month.clone(),
                    peak_qty: mix.cement_peak_t,
                    monthly_values: s.monthly_values.iter().map(|&v| r1(v * 0.34)).collect(),
                    supply_note: "配比折算 0.34t/m³，配套100t散装水泥罐周转储备".to_string(),
                });
                materials.push(Chapter4MaterialRow {
                    material_name: "↳ 混凝土配套机制砂/细骨料（派生核算）".to_string(),
                    unit: "t".to_string(),
                    total_qty: mix.sand_total_t,
                    peak_month: s.peak_month.clone(),
                    peak_qty: mix.sand_peak_t,
                    monthly_values: s.monthly_values.iter().map(|&v| r1(v * 0.76)).collect(),
                    supply_note: "配比折算 0.76t/m³，砂石料场分仓防雨堆存".to_string(),
                });
                materials.push(Chapter4MaterialRow {
                    material_name: "↳ 混凝土配套级配碎石/粗骨料（派生核算）".to_string(),
                    unit: "t".to_string(),
                    total_qty: mix.gravel_total_t,
                    peak_month: s.peak_month.clone(),
                    peak_qty: mix.gravel_peak_t,
                    monthly_values: s.monthly_values.iter().map(|&v| r1(v * 1.12)).collect(),
                    supply_note: format!(
                        "配比折算 1.12t/m³（毛料开采加工月峰值约 {}t）",
                        fmt_g(mix.raw_quarry_peak_t)
                    ),
                });
            }
        }
    }

    // 4. Build Domain-Matched Survey, Monitoring & Testing Instruments Table 4.4-1
    let all_names: String = sched
        .tasks
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let mut inst_specs: Vec<(&str, &str, &str, usize, &str)> = vec![
        ("智能全站仪", "1\" / ±(1mm+1.5ppm)", "台", 2, "导线控制网复测及施工坐标放样"),
        ("精密电子水准仪", "±0.5mm/km", "台", 2, "高程控制测量与沉降基准联测"),
        ("混凝土回弹仪及坍落度筒", "ZC3-A / 100×200×300mm", "套", 2, "现场浇筑工作性能与实体强度抽检"),
    ];
    if all_names.contains("洞") || all_names.contains("钻爆") || all_names.contains("二衬") {
        inst_specs.extend([
            ("三维激光断面扫描仪", "测距精度 ±2mm", "台", 1, "隧洞开挖超欠挖断面轮廓与初支二衬厚度检测"),
            ("双通道地质雷达探地仪", "100MHz/400MHz/900MHz", "套", 1, "掌子面超前地质预报及衬砌拱顶脱空无损检测"),
            ("数显收敛计及拱顶沉降尺", "分辨率 0.01mm", "套", 2, "围岩净空收敛与拱顶下沉必测监控量测"),
        ]);
    } else if all_names.contains("基坑") || all_names.contains("排桩") || all_names.contains("支撑") {
        inst_specs.extend([
            ("深层水平位移测斜仪", "±0.02mm/500mm", "套", 2, "基坑围护桩墙深层水平位移连续监测"),
            ("振弦式频率读数仪（轴力/水位）", "分辨率 0.1Hz", "套", 2, "内支撑轴力计及坑外地下水位动态监测"),
        ]);
    } else if all_names.contains("钢构") || all_names.contains("刚架") {
        inst_specs.extend([
            ("数字超声波焊缝探伤仪", "0.5~15MHz", "台", 1, "一级/二级钢结构对接焊缝内部缺陷无损探伤"),
            ("数显高强螺栓扭矩扳手", "精度 ±3%", "把", 3, "大六角高强螺栓初拧及终拧扭矩检验"),
        ]);
    } else if all_names.contains("路基") || all_names.contains("沥青") || all_names.contains("管网") {
        inst_specs.extend([
            ("压实度灌砂筒及弯沉仪", "Φ150mm / 5.4m贝克曼梁", "套", 2, "路基及水稳基层压实度与回弹弯沉检测"),
            ("红外沥青测温仪及闭水压力表", "-30~350℃ / 0.4级", "套", 2, "沥青摊铺碾压温度管控及管网闭水严密性试验"),
        ]);
    }

    let instruments: Vec<Chapter4InstrumentRow> = inst_specs
        .into_iter()
        .enumerate()
        .map(|(i, (nm, acc, u, cnt, purp))| Chapter4InstrumentRow {
            seq: i + 1,
            name: nm.to_string(),
            model_accuracy: acc.to_string(),
            unit: u.to_string(),
            count: cnt,
            entry_date: sched.start_date.clone(),
            purpose: purp.to_string(),
        })
        .collect();

    Chapter4ResourcePlan {
        months,
        trades,
        equipment,
        materials,
        instruments,
    }
}

pub fn generate_construction_plan_ch3_markdown(sched: &ComputedSchedule) -> String {
    let crit_str = if sched.critical_path_names.is_empty() {
        "主体控制线路".to_string()
    } else {
        sched.critical_path_names.join(" → ")
    };
    let parallel_crit_clause = if sched.critical_path_count > 1 {
        format!("（存在并列关键控制线路共{}条）", sched.critical_path_count)
    } else {
        String::new()
    };
    let has_two_shift = sched.tasks.iter().any(|t| !t.is_summary && t.shifts >= 2);
    let shift_clause = if sched.peak_single_shift_workers > 0 {
        if has_two_shift {
            format!(
                "现场关键控制性工序实行白夜两班制作业，全周期单班作业面最高同时作业人数为{}人（出现在{}），白夜两班制施工作业班组在册配置总人数峰值为{}人，日均单班作业人数为{:.1}人。",
                sched.peak_single_shift_workers,
                sched.peak_worker_date,
                sched.peak_registered_workers,
                sched.avg_single_shift_workers
            )
        } else {
            format!(
                "现场施工作业全周期高峰同时作业人数为{}人（出现在{}），日均作业人数为{:.1}人。",
                sched.peak_single_shift_workers,
                sched.peak_worker_date,
                sched.avg_single_shift_workers
            )
        }
    } else {
        String::new()
    };

    let mut lines = vec![
        "## 3.1 施工进度计划".to_string(),
        String::new(),
        format!(
            "本工程《{}》计划开工日期为{}，计划完工日期为{}，计划总日历工期为{}d（有效施工作业天数为{}d）。经关键路径法（CPM）与双代号时标网络图拓扑核算，本工程关键控制线路{}为：{}。{}各分部分项工序排期与逻辑搭接详见表3.1-1及附图《施工进度计划横道图及双代号时标网络图》。",
            sched.meta.project_name,
            sched.start_date,
            sched.end_date,
            sched.total_calendar_days,
            sched.total_work_days,
            parallel_crit_clause,
            crit_str,
            shift_clause
        ),
        String::new(),
        "**表3.1-1 施工计划工期表**".to_string(),
        String::new(),
        "| 序号 | 施工部位（或工序名称） | 工程量/进尺 | 计划开始时间 | 计划完成时间 | 工期（d） | 备注 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];

    for t in &sched.tasks {
        let qty_cell = if t.quantity.is_empty() {
            "/"
        } else {
            t.quantity.as_str()
        };
        let pred_desc = if !t.links.is_empty() {
            format!(
                "紧前：{}",
                t.links
                    .iter()
                    .map(|l| l.format_code())
                    .collect::<Vec<_>>()
                    .join("、")
            )
        } else if !t.is_summary {
            "起始工序".to_string()
        } else {
            "分部汇总".to_string()
        };
        let crit_tag = if t.is_critical && !t.is_summary {
            "关键工序"
        } else if t.milestone {
            "里程碑节点"
        } else {
            ""
        };
        let mut note_parts = Vec::new();
        if !crit_tag.is_empty() {
            note_parts.push(crit_tag.to_string());
        }
        if !pred_desc.is_empty() {
            note_parts.push(pred_desc);
        }
        if !t.equipment.is_empty() {
            note_parts.push(t.equipment.clone());
        }
        if !t.note.is_empty() {
            note_parts.push(t.note.clone());
        }
        let note_cell = if note_parts.is_empty() {
            "/".to_string()
        } else {
            note_parts.join("；")
        };
        let dur_cell = if t.milestone {
            "0（节点）".to_string()
        } else {
            t.calendar_days.to_string()
        };
        let name_cell = t.name.replace('|', "｜").replace('`', "");
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            t.seq, name_cell, qty_cell, t.start_date, t.end_date, dur_cell, note_cell
        ));
    }

    lines.push(String::new());
    lines.push("注：表中各工序持续时间已按现场投入并联机械台班真实循环工效核算闭合，关键线路工序实行日巡查与前锋线周纠偏动态管控。".to_string());
    lines.push(String::new());

    if !sched.intensity_series.is_empty() && !sched.intensity_months.is_empty() {
        lines.push("## 3.2 主要工程量月度施工强度与高峰机械产能校核".to_string());
        lines.push(String::new());
        let peak_summaries: Vec<String> = sched
            .intensity_series
            .iter()
            .take(4)
            .map(|s| {
                format!(
                    "{}总量为{}{}，高峰月出现在{}（月高峰强度{}{}，{}）",
                    s.label,
                    fmt_g(s.total_qty),
                    s.unit,
                    s.peak_month,
                    fmt_g(s.peak_value),
                    s.unit,
                    s.equipment_sizing_hint
                )
            })
            .collect();
        lines.push(format!(
            "依据各分项工序有效作业日历按月精准分摊叠加，本工程{}。各维度月度施工强度分解与拌合站/主力机械配置校核详见表3.2-1及附图《主要工程量月度施工强度分布图》。",
            peak_summaries.join("；")
        ));
        lines.push(String::new());
        lines.push("**表3.2-1 主要工程量月度施工强度及高峰产能配置表**".to_string());
        lines.push(String::new());

        let mut hdr = vec![
            "强度维度".to_string(),
            "单位".to_string(),
            "总工程量".to_string(),
            "高峰月".to_string(),
            "高峰强度".to_string(),
        ];
        for m in &sched.intensity_months {
            hdr.push(m.month.clone());
        }
        hdr.push("高峰产能与设备配置校核".to_string());
        let sep: Vec<String> = (0..hdr.len()).map(|_| "---".to_string()).collect();
        lines.push(format!("| {} |", hdr.join(" | ")));
        lines.push(format!("| {} |", sep.join(" | ")));

        for s in &sched.intensity_series {
            let mut row = vec![
                s.label.replace('|', "｜").replace('`', ""),
                s.unit.replace('|', "｜").replace('`', ""),
                fmt_g(s.total_qty),
                s.peak_month.clone(),
                fmt_g(s.peak_value),
            ];
            for &mv in &s.monthly_values {
                row.push(if mv <= 0.0 {
                    "0".to_string()
                } else {
                    fmt_g(mv)
                });
            }
            row.push(s.equipment_sizing_hint.replace('|', "｜").replace('`', ""));
            lines.push(format!("| {} |", row.join(" | ")));
        }
        lines.push(String::new());
    }

    lines.join("\n")
}

/// Module F: Generate formal Chapter 4 (`第4章 资源配置计划`) with all 4 closed tables
/// (`表4.1-1 劳动力计划表`, `表4.2-1 主要施工机械设备配置表`, `表4.3-1 主要材料及骨料分月进场计划表`, `表4.4-1 测量监测及试验检测仪器配置表`).
pub fn generate_construction_plan_ch4_markdown(sched: &ComputedSchedule) -> String {
    let ch4 = build_chapter4_resource_plan(sched);
    let clean = |s: &str| s.replace('|', "｜").replace('`', "");

    let mut lines = vec![
        "# 第4章 资源配置计划".to_string(),
        String::new(),
        "## 4.1 劳动力配置计划".to_string(),
        String::new(),
        format!(
            "依据第3章施工总进度计划（{} ～ {}，总日历工期 {}d）各工序作业强度与班制安排，本工程高峰期单班同时在岗作业人数为 {} 人，在册总人数峰值为 {} 人（高峰出现在 {}）。全部特种作业人员（爆破工、电焊工、建筑电工、架子工、起重信号司索工等）均实行 100% 持证上岗与人证合一核验。各工种分月动态投入计划详见表4.1-1。",
            sched.start_date,
            sched.end_date,
            sched.total_calendar_days,
            sched.peak_single_shift_workers,
            sched.peak_registered_workers,
            sched.peak_worker_date
        ),
        String::new(),
        "**表4.1-1 劳动力按工种分月动态投入计划表（单位：人）**".to_string(),
        String::new(),
    ];

    let mut t1_hdr = vec!["序号".to_string(), "工种名称".to_string(), "高峰在册人数".to_string()];
    for m in &ch4.months {
        t1_hdr.push(m.clone());
    }
    t1_hdr.push("主要负责施工工序与持证要求".to_string());
    let t1_sep: Vec<String> = (0..t1_hdr.len()).map(|_| "---".to_string()).collect();
    lines.push(format!("| {} |", t1_hdr.join(" | ")));
    lines.push(format!("| {} |", t1_sep.join(" | ")));

    if ch4.trades.is_empty() {
        let mut empty_r = vec!["1".to_string(), "综合施工作业班组".to_string(), "0".to_string()];
        for _ in &ch4.months {
            empty_r.push("0".to_string());
        }
        empty_r.push("按工序实际需求动态投入".to_string());
        lines.push(format!("| {} |", empty_r.join(" | ")));
    } else {
        for (i, tr) in ch4.trades.iter().enumerate() {
            let mut r = vec![
                (i + 1).to_string(),
                clean(&tr.trade_name),
                tr.peak_workers.to_string(),
            ];
            for &mp in &tr.monthly_peaks {
                r.push(mp.to_string());
            }
            r.push(clean(&format!("{}（{}）", tr.main_tasks_desc, tr.cert_note)));
            lines.push(format!("| {} |", r.join(" | ")));
        }
    }

    lines.extend([
        String::new(),
        "## 4.2 主要施工机械及特种设备配置计划".to_string(),
        String::new(),
        "结合第3章关键线路工期节点与月度高峰施工强度产能校核，各主力施工机械均提前 3d 进场完成组装调试与报验，进退场时间与第3章对应工序起止日期严格联动闭合，详见表4.2-1。".to_string(),
        String::new(),
        "**表4.2-1 主要施工机械及特种设备进出场配置计划表**".to_string(),
        String::new(),
        "| 序号 | 机械设备名称 | 规格型号/产能指标 | 配置数量 | 拟进场日期 | 拟退场日期 | 投入施工部位及工序 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ]);

    if ch4.equipment.is_empty() {
        lines.push(format!(
            "| 1 | 综合主力施工作业机组 | 国标合格在检设备 | 2套 | {} | {} | 全线主体及附属工序 |",
            sched.start_date, sched.end_date
        ));
    } else {
        for eq in &ch4.equipment {
            lines.push(format!(
                "| {} | {} | {} | {} | {} | {} | {} |",
                eq.seq,
                clean(&eq.equip_name),
                clean(&eq.spec_hint),
                clean(&eq.count_desc),
                eq.entry_date,
                eq.exit_date,
                clean(&eq.work_parts)
            ));
        }
    }

    lines.extend([
        String::new(),
        "## 4.3 主要工程材料及砂石骨料分月进场供应计划".to_string(),
        String::new(),
        "依据第3章表3.2-1月度工程量施工强度分布及混凝土配合比骨料折算平衡，制定主要工程材料与砂石骨料分月供应计划（见表4.3-1），确保高峰施工月拌合站与料场连续稳定供应。".to_string(),
        String::new(),
        "**表4.3-1 主要工程材料及砂石骨料分月进场供应计划表**".to_string(),
        String::new(),
    ]);

    let mut t3_hdr = vec![
        "材料及骨料名称".to_string(),
        "单位".to_string(),
        "总需求量".to_string(),
        "高峰供应月".to_string(),
        "高峰月供应量".to_string(),
    ];
    for m in &ch4.months {
        t3_hdr.push(m.clone());
    }
    t3_hdr.push("进场储备与保障措施".to_string());
    let t3_sep: Vec<String> = (0..t3_hdr.len()).map(|_| "---".to_string()).collect();
    lines.push(format!("| {} |", t3_hdr.join(" | ")));
    lines.push(format!("| {} |", t3_sep.join(" | ")));

    if ch4.materials.is_empty() {
        let mut r = vec![
            "主体工程专项主材".to_string(),
            "批".to_string(),
            "1".to_string(),
            sched.start_date.chars().take(7).collect(),
            "1".to_string(),
        ];
        for _ in &ch4.months {
            r.push("/".to_string());
        }
        r.push("按施工图预算清单分批进场复检".to_string());
        lines.push(format!("| {} |", r.join(" | ")));
    } else {
        for mat in &ch4.materials {
            let mut r = vec![
                clean(&mat.material_name),
                clean(&mat.unit),
                fmt_g(mat.total_qty),
                mat.peak_month.clone(),
                fmt_g(mat.peak_qty),
            ];
            for &mv in &mat.monthly_values {
                r.push(if mv <= 0.0 {
                    "0".to_string()
                } else {
                    fmt_g(mv)
                });
            }
            r.push(clean(&mat.supply_note));
            lines.push(format!("| {} |", r.join(" | ")));
        }
    }

    lines.extend([
        String::new(),
        "## 4.4 主要测量、监控量测及试验检测仪器配置计划".to_string(),
        String::new(),
        "本工程所配测量、监控量测及试验检测仪器均经法定计量检定机构检定合格且在有效期内，于开工前完成进场标定，详见表4.4-1。".to_string(),
        String::new(),
        "**表4.4-1 主要测量、监控量测及试验检测仪器配置计划表**".to_string(),
        String::new(),
        "| 序号 | 仪器设备名称 | 规格型号/精度指标 | 单位 | 数量 | 进场日期 | 主要用途及检测部位 |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ]);

    for inst in &ch4.instruments {
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            inst.seq,
            clean(&inst.name),
            clean(&inst.model_accuracy),
            clean(&inst.unit),
            inst.count,
            inst.entry_date,
            clean(&inst.purpose)
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

pub fn generate_domain_project_plan_markdown(sched: &ComputedSchedule) -> String {
    let dom = crate::domain_profiles::normalize_domain(&sched.meta.domain);
    if dom == "construction" {
        return generate_construction_plan_ch3_ch4_combined_markdown_inner(sched);
    }
    let prof = crate::domain_profiles::get_domain_profile(dom);
    let clean = |s: &str| s.replace('|', "｜").replace('\n', " ");
    let mut lines = vec![
        format!("# {} · {}", clean(&sched.meta.project_name), prof.report_title),
        String::new(),
        format!(
            "- **项目排期模式**：{}（每周 {} 个工作日）｜**计划周期**：{} 至 {}（共 **{} 个日历天 / {} 个有效工作日**）",
            prof.full_title,
            sched.meta.workweek_days,
            sched.start_date,
            sched.end_date,
            sched.total_calendar_days,
            sched.total_work_days
        ),
        format!(
            "- **总人力工时投入**：累计 **{} 人天**（按 {} 人天/人月折算共 **{} 人月**），最高同时投入峰值 **{} 人**（出现于 {}）",
            sched.role_workloads.total_person_days,
            fmt_g(sched.role_workloads.std_person_month_days),
            fmt_g(sched.role_workloads.total_person_months),
            sched.peak_registered_workers,
            sched.peak_worker_date
        ),
        format!(
            "- **主关键路径（{} 项关键任务）**：{}",
            sched.critical_leaf_seqs.len(),
            if sched.critical_path_names.is_empty() {
                "—".to_string()
            } else {
                sched.critical_path_names.join(" → ")
            }
        ),
        String::new(),
        "## 一、项目总体进度排期与里程碑节点表".to_string(),
        String::new(),
        format!(
            "| 序号 | WBS | {}名称 | {} | {} | 工期(工作日) | 计划开始 | 计划完成 | 前置依赖 | 投入人数 | 关键节点 |",
            prof.task_noun, prof.role_label, prof.qty_label
        ),
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];

    for t in &sched.tasks {
        let nm = if t.is_summary {
            format!("**{}**", clean(&t.name))
        } else if t.milestone {
            format!("◆ {}", clean(&t.name))
        } else {
            format!(
                "{}{}",
                "　".repeat(t.level.saturating_sub(1)),
                clean(&t.name)
            )
        };
        let pred = if t.links.is_empty() {
            "—".to_string()
        } else {
            t.links
                .iter()
                .map(|l| l.format_code())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let crit_tag = if t.milestone {
            "里程碑".to_string()
        } else if t.is_summary {
            "阶段汇总".to_string()
        } else if t.is_critical {
            "★关键".to_string()
        } else {
            format!("TF={}d", t.tf)
        };
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            t.seq,
            t.wbs,
            nm,
            if t.is_summary || t.role.is_empty() {
                "—".to_string()
            } else {
                clean(&t.role)
            },
            if t.quantity.is_empty() {
                "—".to_string()
            } else {
                clean(&t.quantity)
            },
            if t.milestone {
                "0(节点)".to_string()
            } else {
                format!("{}d", t.duration)
            },
            t.start_date,
            t.end_date,
            pred,
            if t.is_summary || t.effective_registered_fte() <= 0.0 {
                "—".to_string()
            } else {
                format!("{}人", fmt_g(t.effective_registered_fte()))
            },
            crit_tag
        ));
    }

    lines.extend([
        String::new(),
        format!("## 二、按{}分月人力负荷与工时（人天 / 人月）投入矩阵", prof.role_label),
        String::new(),
    ]);
    let m_hdrs: Vec<String> = sched
        .intensity_months
        .iter()
        .map(|m| format!("{}峰值/人天", m.month))
        .collect();
    lines.push(format!(
        "| {} | 承担任务数 | 累计工时(人天) | 折合人月 | 并发峰值(人) | {} | 核心负责任务 |",
        prof.role_label,
        if m_hdrs.is_empty() {
            "分月投入".to_string()
        } else {
            m_hdrs.join(" | ")
        }
    ));
    let sep_cols = vec!["---"; 6 + m_hdrs.len().max(1)];
    lines.push(format!("| {} |", sep_cols.join(" | ")));
    for rw in &sched.role_workloads.roles {
        let m_cells = if sched.intensity_months.is_empty() {
            "—".to_string()
        } else {
            rw.monthly_peak_ftes
                .iter()
                .zip(rw.monthly_fte_days.iter())
                .map(|(&pk, &pd)| {
                    if pd <= 0.0 {
                        "—".to_string()
                    } else {
                        format!("{}人/{}人天", fmt_g(pk), fmt_g(pd))
                    }
                })
                .collect::<Vec<_>>()
                .join(" | ")
        };
        let eff_pd = if rw.fte_person_days > 0.0 {
            fmt_g(rw.fte_person_days)
        } else {
            rw.person_days.to_string()
        };
        let eff_pk = if rw.peak_concurrent_fte > 0.0 {
            fmt_g(rw.peak_concurrent_fte)
        } else {
            rw.peak_concurrent.to_string()
        };
        lines.push(format!(
            "| **{}** | {}项 | **{}** | {} | {}人 | {} | {} |",
            clean(&rw.role),
            rw.task_count,
            eff_pd,
            fmt_g(rw.person_months),
            eff_pk,
            m_cells,
            clean(&rw.sample_tasks.join("、"))
        ));
    }

    lines.extend([
        String::new(),
        format!("## 三、{}分月投入计划表", prof.resource_section_title),
        String::new(),
    ]);
    if sched.intensity_series.is_empty() {
        lines.push("当前计划暂未挂载专项算力、设备或预算分项。".to_string());
    } else {
        let m_only: Vec<String> = sched.intensity_months.iter().map(|m| m.month.clone()).collect();
        lines.push(format!(
            "| 资源/预算维度 | 单位 | 总投入量 | 高峰月份 | 高峰月用量 | {} | 资源保障与配置说明 |",
            m_only.join(" | ")
        ));
        let sep_r = vec!["---"; 6 + m_only.len()];
        lines.push(format!("| {} |", sep_r.join(" | ")));
        for s in &sched.intensity_series {
            let mv_str = s
                .monthly_values
                .iter()
                .map(|&v| if v <= 0.0 { "—".to_string() } else { fmt_g(v) })
                .collect::<Vec<_>>()
                .join(" | ");
            lines.push(format!(
                "| **{}** | {} | **{}** | {} | {} | {} | {} |",
                clean(&s.label),
                clean(&s.unit),
                fmt_g(s.total_qty),
                s.peak_month,
                fmt_g(s.peak_value),
                mv_str,
                clean(&s.equipment_sizing_hint)
            ));
        }
    }

    lines.push(String::new());
    lines.join("\n")
}

fn generate_construction_plan_ch3_ch4_combined_markdown_inner(sched: &ComputedSchedule) -> String {
    format!(
        "# 第3章 施工进度计划\n\n{}\n\n{}",
        generate_construction_plan_ch3_markdown(sched),
        generate_construction_plan_ch4_markdown(sched)
    )
}

pub fn generate_construction_plan_ch3_ch4_combined_markdown(sched: &ComputedSchedule) -> String {
    generate_domain_project_plan_markdown(sched)
}

pub fn build_resource_bus_payload(sched: &ComputedSchedule) -> Value {
    let is_const = crate::domain_profiles::normalize_domain(&sched.meta.domain) == "construction";
    let equip_list: Vec<String> = sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary && !t.equipment.is_empty())
        .map(|t| t.equipment.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let avg_rounded = (sched.avg_single_shift_workers * 10.0).round_ties_even() / 10.0;
    let mut payload = json!({
        "domain": sched.meta.domain,
        "project_name": sched.meta.project_name,
        "start_date": sched.start_date,
        "end_date": sched.end_date,
        "total_work_days": sched.total_work_days,
        "total_calendar_days": sched.total_calendar_days,
        "critical_path": sched.critical_path_names,
        "critical_path_count": sched.critical_path_count,
        "peak_single_shift_workers": sched.peak_single_shift_workers,
        "peak_two_shift_registered_workers": sched.peak_registered_workers,
        "average_single_shift_workers": avg_rounded,
        "peak_worker_date": sched.peak_worker_date,
        "role_workloads": sched.role_workloads,
        "primary_equipment_tags": equip_list,
        "monthly_intensity": {
            "months": sched.intensity_months,
            "series": sched.intensity_series,
        },
        "banana_curve": {
            "monthly_points": sched.banana_curve.monthly_points,
            "envelope_status": sched.banana_curve.envelope_status,
        },
    });
    if is_const {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "spacetime_summary".to_string(),
                json!({
                    "total_length_m": sched.spacetime.total_length_m,
                    "step_checks": sched.spacetime.step_checks,
                }),
            );
            obj.insert(
                "chapter4_resource_plan".to_string(),
                json!(build_chapter4_resource_plan(sched)),
            );
        }
    }
    payload
}
