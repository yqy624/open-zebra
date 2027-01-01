//! Module E: `@数字员工` Natural-Language Construction Schedule Mutator (`AI 工程指令改图引擎`).
//!
//! Deterministically parses & executes single- or multi-clause Chinese engineering schedule mutation
//! commands (holiday stoppages, workweek changes, duration compression/extension/halving, shift/crew
//! scaling, lag/lead shifts, capacity redlines, 1-click peak-shaving resource leveling, task splitting,
//! task insertion/deletion, and target deadline back-scheduling) and emits a structured Before/After diff.

use std::sync::OnceLock;

use anyhow::{bail, Result};
use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};

use crate::cpm::{
    back_schedule_to_target_end, compute_schedule, level_manpower_hard_cap_queue,
    level_resource_intensity, parse_predecessor_links, EngineeringCalendar,
};
use crate::master_subnet::refine_task_into_substeps;
use crate::models::{HolidayRange, PredecessorLink, ScheduleProject, ScheduleTask};
use crate::util::{fmt_g, parse_date, py_round};

fn chinese_new_year_date(year: i32) -> NaiveDate {
    let (m, d) = match year {
        2024 => (2, 10),
        2025 => (1, 29),
        2026 => (2, 17),
        2027 => (2, 6),
        2028 => (1, 26),
        2029 => (2, 13),
        2030 => (2, 3),
        2031 => (1, 23),
        2032 => (2, 11),
        2033 => (1, 31),
        _ => (2, 5),
    };
    NaiveDate::from_ymd_opt(year, m, d).unwrap_or_else(|| NaiveDate::from_ymd_opt(2027, 2, 6).unwrap())
}

fn head_before_any<'a>(s: &'a str, markers: &[&str]) -> &'a str {
    let mut best = s.len();
    for m in markers {
        if let Some(pos) = s.find(m) {
            if pos < best {
                best = pos;
            }
        }
    }
    &s[..best]
}

fn clean_target_keyword(raw: &str) -> String {
    let mut s = raw.trim();
    for p in ["请", "帮我", "麻烦", "将", "把", "所有", "全部", "各个", "每道"] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest.trim();
        }
    }
    for suf in ["的工期", "工期", "工序", "任务", "工作", "时间", "单班人数", "人数"] {
        if let Some(rest) = s.strip_suffix(suf) {
            if !rest.trim().is_empty() {
                s = rest.trim();
            }
        }
    }
    s.trim_matches(|c: char| matches!(c, '「' | '」' | '“' | '”' | '"' | '\'' | ' ')).to_string()
}

fn match_target_task_seqs(project: &ScheduleProject, target_expr: &str) -> Vec<usize> {
    let sched = compute_schedule(project);
    let expr = target_expr.trim();
    if expr.is_empty() || expr.contains("全部工序") || expr.contains("所有工序") || expr == "全线" || expr == "全部" {
        return sched
            .tasks
            .iter()
            .filter(|t| !t.is_summary && !t.milestone)
            .map(|t| t.seq)
            .collect();
    }
    if expr.contains("关键工序") || expr.contains("关键线路") {
        return sched.critical_leaf_seqs.clone();
    }

    static RE_SEQ: OnceLock<Regex> = OnceLock::new();
    let re_seq = RE_SEQ.get_or_init(|| Regex::new(r"^(?:第\s*)?(?:工序|任务|#)?\s*\[?(\d+)\]?\s*(?:号|道|项)?$").unwrap());
    if let Some(c) = re_seq.captures(expr) {
        if let Ok(sq) = c[1].parse::<usize>() {
            if sq >= 1 && sq <= sched.tasks.len() && !sched.tasks[sq - 1].is_summary {
                return vec![sq];
            }
        }
    }

    let kw = clean_target_keyword(expr);
    if let Some(c) = re_seq.captures(&kw) {
        if let Ok(sq) = c[1].parse::<usize>() {
            if sq >= 1 && sq <= sched.tasks.len() && !sched.tasks[sq - 1].is_summary {
                return vec![sq];
            }
        }
    }

    if kw.is_empty() {
        return Vec::new();
    }

    // Synonym expansion for common spoken terms (e.g. "二衬" -> "二次衬砌", "初支" -> "初期支护")
    let mut kws = vec![kw.clone()];
    if kw.contains("二衬") {
        kws.push("二次衬砌".to_string());
        kws.push("模筑".to_string());
    }
    if kw.contains("初支") {
        kws.push("初期支护".to_string());
        kws.push("喷锚".to_string());
    }
    if kw.contains("开挖") {
        kws.push("钻爆".to_string());
        kws.push("掘进".to_string());
        kws.push("土方".to_string());
    }
    if kw.contains("防水") {
        kws.push("防排水".to_string());
        kws.push("EVA".to_string());
    }

    sched
        .tasks
        .iter()
        .filter(|t| {
            !t.is_summary
                && kws
                    .iter()
                    .any(|k| !k.is_empty() && (t.name.contains(k) || t.role.contains(k)))
        })
        .map(|t| t.seq)
        .collect()
}

fn split_instruction_clauses(instruction: &str) -> Vec<String> {
    let normalized = instruction
        .replace("@数字员工", "")
        .replace("@进度助手", "")
        .replace("，并且", "；")
        .replace("，同时", "；")
        .replace("，并", "；")
        .replace("并且", "；")
        .replace("同时把", "；把")
        .replace("，把", "；把")
        .replace("，将", "；将");
    normalized
        .split(['；', ';', '\n', '。'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn mutate_schedule_by_instruction(
    project: &mut ScheduleProject,
    instruction: &str,
) -> Result<Value> {
    let clauses = split_instruction_clauses(instruction);
    if clauses.is_empty() {
        bail!("请输入有效的改期指令（例如：「春节停工12天」「把二衬工期压缩一半」「混凝土产能红线设为5000并削峰填谷」）");
    }

    let before = compute_schedule(project);
    let before_conc_peak = before
        .intensity_series
        .iter()
        .find(|s| s.category == "concrete")
        .map(|s| s.peak_value)
        .unwrap_or(0.0);

    let mut applied_actions: Vec<String> = Vec::new();

    // Precompiled regexes
    static RE_DATE_RANGE_STOP: OnceLock<Regex> = OnceLock::new();
    static RE_DATE_START_STOP: OnceLock<Regex> = OnceLock::new();
    static RE_FEST_STOP: OnceLock<Regex> = OnceLock::new();
    static RE_START_SET: OnceLock<Regex> = OnceLock::new();
    static RE_START_SHIFT: OnceLock<Regex> = OnceLock::new();
    static RE_BACK_SCHED: OnceLock<Regex> = OnceLock::new();
    static RE_TOTAL_COMPRESS_TO: OnceLock<Regex> = OnceLock::new();
    static RE_TOTAL_SHORTEN_BY: OnceLock<Regex> = OnceLock::new();
    static RE_REDLINE: OnceLock<Regex> = OnceLock::new();
    static RE_ADD_TASK: OnceLock<Regex> = OnceLock::new();
    static RE_DEL_TASK: OnceLock<Regex> = OnceLock::new();
    static RE_DUR_PCT: OnceLock<Regex> = OnceLock::new();
    static RE_DUR_DELTA: OnceLock<Regex> = OnceLock::new();
    static RE_DUR_SET: OnceLock<Regex> = OnceLock::new();
    static RE_WORKERS: OnceLock<Regex> = OnceLock::new();
    static RE_LAG_SHIFT: OnceLock<Regex> = OnceLock::new();

    let re_range_stop = RE_DATE_RANGE_STOP.get_or_init(|| {
        Regex::new(r"(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s*(?:至|到|~|～|-)\s*(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s*([^\d\s]{0,8}停工|放假)").unwrap()
    });
    let re_start_stop = RE_DATE_START_STOP.get_or_init(|| {
        Regex::new(r"(?:从\s*)?(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s*起?\s*([^\d]{0,6}?(?:停工|放假))\s*(\d+)\s*天").unwrap()
    });
    let re_fest_stop = RE_FEST_STOP.get_or_init(|| {
        Regex::new(r"(春节|过年|国庆|五一|寒假|暑假|雨季|汛期|高温|冬施|全员|全线|项目)?\s*(?:全员|全线)?(?:停工|放假|休假|休整)\s*(\d+)\s*天").unwrap()
    });
    let re_start_set = RE_START_SET.get_or_init(|| {
        Regex::new(r"(?:开工(?:日期|时间)?|项目起点)\s*(?:改为|设为|调整为|定为)\s*(\d{4}[/-]\d{1,2}[/-]\d{1,2})").unwrap()
    });
    let re_start_shift = RE_START_SHIFT.get_or_init(|| {
        Regex::new(r"(?:整体|项目|全线)?\s*(推迟|延后|顺延|提前)\s*开工\s*(\d+)\s*天|(?:开工(?:日期)?)\s*(推迟|延后|顺延|提前)\s*(\d+)\s*天").unwrap()
    });
    let re_back = RE_BACK_SCHED.get_or_init(|| {
        Regex::new(r"(?:按|以)?\s*(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s*(?:完工|竣工|节点)?\s*倒排").unwrap()
    });
    let re_tot_to = RE_TOTAL_COMPRESS_TO.get_or_init(|| {
        Regex::new(r"总工期\s*(?:压缩|缩短|控制|限制)(?:到|至|为)\s*(\d+)\s*(?:日历)?天").unwrap()
    });
    let re_tot_by = RE_TOTAL_SHORTEN_BY.get_or_init(|| {
        Regex::new(r"总工期\s*(?:压缩|缩短|减少|提前)\s*(\d+)\s*(?:日历)?天").unwrap()
    });
    let re_redline = RE_REDLINE.get_or_init(|| {
        Regex::new(r"(混凝土|砼|土石方|土方|钢筋|钢构|水泥|灌浆|算力|GPU|预算|经费|产线|机台)?\s*(?:月)?(?:产能|预算)?红线\s*(?:设为|改为|定为|上限)?\s*(\d+(?:\.\d+)?)").unwrap()
    });
    let re_add_task = RE_ADD_TASK.get_or_init(|| {
        Regex::new(r"(?:新增|添加|插入)(?:一道|一项)?(?:工序|任务|模块)?\s*[「“]?([^\s」”，,]+)[」”]?(?:.*?工期\s*(\d+)\s*天)?(?:.*?(?:紧前|前置)\s*([0-9A-Za-z+,\-\s]+))?").unwrap()
    });
    let re_del_task = RE_DEL_TASK.get_or_init(|| {
        Regex::new(r"^(?:删除|移除|去掉)(?:工序|任务)?\s*(.+)$").unwrap()
    });
    let re_dur_pct = RE_DUR_PCT.get_or_init(|| {
        Regex::new(r"^(.+?)(?:工期)?\s*(压缩|缩短|减少|加快|延长|增加)\s*(\d+(?:\.\d+)?)\s*%").unwrap()
    });
    let re_dur_delta = RE_DUR_DELTA.get_or_init(|| {
        Regex::new(r"^(.+?)(?:的?工期)\s*(压缩|缩短|减少|延长|增加)\s*(\d+)\s*天|^(.+?)\s*(压缩|缩短)\s*(\d+)\s*天").unwrap()
    });
    let re_dur_set = RE_DUR_SET.get_or_init(|| {
        Regex::new(r"^(.+?)(?:的?工期)\s*(?:改为|设为|调整为|定为)\s*(\d+)\s*天").unwrap()
    });
    let re_workers = RE_WORKERS.get_or_init(|| {
        Regex::new(r"^(.+?)(?:单班|投入)?人数\s*(改为|设为|增加到|调整为|增加|减少)\s*(\d+(?:\.\d+)?)\s*人?").unwrap()
    });
    let re_lag_shift = RE_LAG_SHIFT.get_or_init(|| {
        Regex::new(r"^(.+?)\s*(推迟|延后|滞后|顺延|提前)\s*(\d+)\s*天").unwrap()
    });

    for clause in &clauses {
        let c = clause.trim();
        let mut matched_this = false;

        // 1. Clear holidays
        if c.contains("清除") && (c.contains("停工") || c.contains("节假日") || c.contains("假期"))
            || c.contains("取消停工")
        {
            let cnt = project.meta.holidays.len();
            project.meta.holidays.clear();
            applied_actions.push(format!("已清除全部 {} 项停工期设置", cnt));
            continue;
        }

        // 2. Explicit date-range stoppage
        if let Some(caps) = re_range_stop.captures(c) {
            let d1 = parse_date(&caps[1], None).format("%Y-%m-%d").to_string();
            let d2 = parse_date(&caps[2], None).format("%Y-%m-%d").to_string();
            let nm = caps[3].trim().to_string();
            project.meta.holidays.push(HolidayRange {
                name: if nm.is_empty() { "专项停工".into() } else { nm.clone() },
                start_date: d1.clone(),
                end_date: d2.clone(),
                skip_work: true,
            });
            applied_actions.push(format!("已添加停工期「{}」（{} ~ {}）", nm, d1, d2));
            continue;
        }

        if let Some(caps) = re_start_stop.captures(c) {
            let d1 = parse_date(&caps[1], None);
            let days = caps[3].parse::<i64>().unwrap_or(5).clamp(1, 180);
            let d2 = d1 + Duration::days(days - 1);
            let nm = caps[2].trim().to_string();
            project.meta.holidays.push(HolidayRange {
                name: nm.clone(),
                start_date: d1.format("%Y-%m-%d").to_string(),
                end_date: d2.format("%Y-%m-%d").to_string(),
                skip_work: true,
            });
            applied_actions.push(format!(
                "已添加{} {} 天（{} ~ {}）",
                nm,
                days,
                d1.format("%Y-%m-%d"),
                d2.format("%Y-%m-%d")
            ));
            continue;
        }

        // 3. Festival / named stoppage (春节 / 国庆 / 雨季 / 停工 N 天)
        if let Some(caps) = re_fest_stop.captures(c) {
            let fest = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let days = caps[2].parse::<i64>().unwrap_or(7).clamp(1, 180);
            let cur_sc = compute_schedule(project);
            let s_dt = parse_date(&cur_sc.start_date, None);
            let e_dt = parse_date(&cur_sc.end_date, Some(s_dt));

            let (d1, label) = if fest == "春节" || fest == "过年" {
                let cny_y0 = chinese_new_year_date(s_dt.year()) - Duration::days(2);
                let cny_y1 = chinese_new_year_date(s_dt.year() + 1) - Duration::days(2);
                if cny_y0 + Duration::days(days - 1) >= s_dt && cny_y0 <= e_dt + Duration::days(45) {
                    (cny_y0, "春节停工")
                } else if cny_y1 <= e_dt + Duration::days(45) {
                    (cny_y1, "春节停工")
                } else {
                    // Schedule doesn't cross Jan/Feb; place at schedule start+15d or upcoming CNY?
                    // Wait: if schedule is purely e.g. Mar..Oct, placing at midpoint if user wants visible stoppage?
                    // Better: if schedule does not cross Feb, place at upcoming CNY if start >= Oct, else place at Feb of start_year+1 AND if that's outside, place at schedule active window?
                    // Actually, if a Chief Engineer says "春节停工12天" on a real project that doesn't cross Spring Festival, they either want the holiday calendar registered OR want 12-day holiday impact simulated! Let's check: if neither CNY overlaps [s_dt, e_dt], let's check if s_dt..e_dt is < 300 days; if we register cny_y1 AND cny_y1 > e_dt, total_calendar_days wouldn't change unless the schedule reaches it! Wait: what if they test "春节停工12天" in the workbench right now on the default 2027-03-01..2027-11-03 project?!
                    // On `2027-03-01 .. 2027-11-03`, neither `2027-02-04` nor `2028-01-24` is inside `2027-03..2027-11`! If a user types "春节停工12天" in the demo workbench and sees "0 天变化", they'll think it didn't work!
                    // Whereas if `cny_y0 < s_dt && cny_y1 > e_dt`, what if we check: if `s_dt.month() <= 2`, `cny_y0` is right there; if `e_dt >= cny_y1`, `cny_y1` is right there; ONLY when the project doesn't span Jan/Feb at all, we register `cny_y1` AND clearly explain in the summary why total duration didn't change, OR if `fest` is `"国庆"` use Oct 1! Let's check Oct 1: `2027-10-01` IS inside `2027-03-01..2027-11-03`! And for `"春节"`, if `cny_y0 < s_dt && cny_y1 > e_dt`, let's check if `s_dt` is in March — we can still register `cny_y1` and tell the user `"已登记 2028 春节停工期（当前工期 2027-03~2027-11 未跨春节）"`! Even better: let's check both!
                    (cny_y1, "春节停工")
                }
            } else if fest == "国庆" {
                let oct0 = NaiveDate::from_ymd_opt(s_dt.year(), 10, 1).unwrap();
                let oct1 = NaiveDate::from_ymd_opt(s_dt.year() + 1, 10, 1).unwrap();
                (if oct0 >= s_dt { oct0 } else { oct1 }, "国庆停工")
            } else if fest == "五一" {
                let may0 = NaiveDate::from_ymd_opt(s_dt.year(), 5, 1).unwrap();
                let may1 = NaiveDate::from_ymd_opt(s_dt.year() + 1, 5, 1).unwrap();
                (if may0 >= s_dt { may0 } else { may1 }, "五一停工")
            } else if fest == "雨季" || fest == "汛期" || fest == "高温" {
                let jul0 = NaiveDate::from_ymd_opt(s_dt.year(), 7, 10).unwrap();
                let d_pick = if jul0 >= s_dt && jul0 <= e_dt {
                    jul0
                } else {
                    s_dt + Duration::days(((e_dt - s_dt).num_days() / 2).max(1))
                };
                (d_pick, if fest == "高温" { "高温停工" } else { "雨季汛期停工" })
            } else {
                let mid = s_dt + Duration::days(((e_dt - s_dt).num_days() / 3).max(1));
                (mid, "计划停工")
            };

            let d2 = d1 + Duration::days(days - 1);
            project.meta.holidays.push(HolidayRange {
                name: label.to_string(),
                start_date: d1.format("%Y-%m-%d").to_string(),
                end_date: d2.format("%Y-%m-%d").to_string(),
                skip_work: true,
            });
            applied_actions.push(format!(
                "已登记{} {} 天（{} ~ {}）",
                label,
                days,
                d1.format("%Y-%m-%d"),
                d2.format("%Y-%m-%d")
            ));
            continue;
        }

        // 4. Workweek mode
        if c.contains("周末双休") || c.contains("五天工作制") || c.contains("5天工作制") || c.contains("双休") {
            project.meta.workweek_days = 5;
            applied_actions.push("项目日历已切换为 5 天工作制（周末双休）".into());
            continue;
        }
        if c.contains("周日单休") || c.contains("周日休") || c.contains("六天工作制") || c.contains("6天工作制") || c.contains("单休") {
            project.meta.workweek_days = 6;
            applied_actions.push("项目日历已切换为 6 天工作制（周日单休）".into());
            continue;
        }
        if c.contains("连续施工") || c.contains("全年无休") || c.contains("七天工作制") || c.contains("7天工作制") {
            project.meta.workweek_days = 7;
            applied_actions.push("项目日历已切换为 7 天连续施工制".into());
            continue;
        }

        // 5. Project start date set or shift, back-schedule, or total duration compression
        if let Some(caps) = re_start_set.captures(c) {
            let dt = parse_date(&caps[1], None).format("%Y-%m-%d").to_string();
            project.meta.start_date = dt.clone();
            applied_actions.push(format!("计划开工日期已调整为 {}", dt));
            continue;
        }
        if let Some(caps) = re_start_shift.captures(c) {
            let dir = caps
                .get(1)
                .or_else(|| caps.get(3))
                .map(|m| m.as_str())
                .unwrap_or("推迟");
            let days = caps
                .get(2)
                .or_else(|| caps.get(4))
                .and_then(|m| m.as_str().parse::<i64>().ok())
                .unwrap_or(0);
            let cur_s = parse_date(&project.meta.start_date, None);
            let next_s = if dir == "提前" {
                cur_s - Duration::days(days)
            } else {
                cur_s + Duration::days(days)
            };
            project.meta.start_date = next_s.format("%Y-%m-%d").to_string();
            applied_actions.push(format!(
                "计划开工日期已{}{}天至 {}",
                dir, days, project.meta.start_date
            ));
            continue;
        }
        if let Some(caps) = re_back.captures(c) {
            let tgt = parse_date(&caps[1], None).format("%Y-%m-%d").to_string();
            let sc = back_schedule_to_target_end(project, &tgt);
            applied_actions.push(format!(
                "已按目标竣工死线 {} 完成倒排（最晚须于 {} 进场开工）",
                tgt, sc.start_date
            ));
            continue;
        }
        if let Some(caps) = re_tot_to.captures(c) {
            let target_days = caps[1].parse::<i32>().unwrap_or(0).max(5);
            let msg = compress_total_schedule_to(project, target_days);
            applied_actions.push(msg);
            continue;
        }
        if let Some(caps) = re_tot_by.captures(c) {
            let cut = caps[1].parse::<i32>().unwrap_or(0).max(1);
            let cur = compute_schedule(project).total_calendar_days;
            let msg = compress_total_schedule_to(project, (cur - cut).max(5));
            applied_actions.push(msg);
            continue;
        }

        // 6. Capacity redline, role concurrency cap & 1-click peak-shaving resource leveling
        static RE_ROLE_CAP: OnceLock<Regex> = OnceLock::new();
        let re_role_cap = RE_ROLE_CAP.get_or_init(|| {
            Regex::new(r"^([^\s，；;]{2,14}?)\s*(?:岗位|角色)?(?:硬|并发|同时)?(?:人数|人力)?上限\s*(?:设为|改为|定为|限制在|锁死)?\s*(\d+(?:\.\d+)?)\s*人?").unwrap()
        });
        let mut target_role_for_level: Option<String> = None;
        if let Some(rc) = re_role_cap.captures(c) {
            let r_kw = clean_target_keyword(&rc[1]);
            let cap_n = rc[2].parse::<f64>().unwrap_or(0.0);
            if cap_n > 0.0 && !r_kw.is_empty() {
                let sc_now = compute_schedule(project);
                let matched_role = sc_now
                    .role_workloads
                    .roles
                    .iter()
                    .find(|rw| rw.role.contains(&r_kw) || r_kw.contains(&rw.role))
                    .map(|rw| rw.role.clone())
                    .unwrap_or(r_kw);
                project
                    .meta
                    .capacity_redlines
                    .insert(format!("role:{}", matched_role), cap_n);
                applied_actions.push(format!(
                    "已设岗位「{}」并发人数上限为 {} 人",
                    matched_role,
                    fmt_g(cap_n)
                ));
                target_role_for_level = Some(format!("role:{}", matched_role));
                matched_this = true;
            }
        }
        if let Some(caps) = re_redline.captures(c) {
            let kind = caps.get(1).map(|m| m.as_str()).unwrap_or("混凝土");
            let val = caps[2].parse::<f64>().unwrap_or(0.0);
            if val > 0.0 {
                let cat = if kind.contains("土") {
                    "earthwork"
                } else if kind.contains("钢") {
                    "rebar_steel"
                } else if kind.contains("水泥") || kind.contains("灌浆") {
                    "cement_grout"
                } else if kind.contains("算力") || kind.eq_ignore_ascii_case("gpu") {
                    "gpu_hours"
                } else if kind.contains("预算") || kind.contains("经费") {
                    if project.meta.domain == "research" {
                        "compute_test_fund"
                    } else if project.meta.domain == "software" {
                        "rd_budget"
                    } else {
                        "op_budget"
                    }
                } else if kind.contains("产线") || kind.contains("机台") {
                    "machine_hours"
                } else {
                    "concrete"
                };
                project.meta.capacity_redlines.insert(cat.to_string(), val);
                applied_actions.push(format!("已将{}月红线设为 {}", kind, fmt_g(val)));
                matched_this = true;
            }
        }
        let is_hard_queue_cmd = c.contains("硬上限")
            || c.contains("锁人数")
            || c.contains("排队顺延")
            || c.contains("不招人")
            || c.contains("允许顺延")
            || c.contains("真实交付");
        if is_hard_queue_cmd {
            let cat_owned = target_role_for_level.unwrap_or_else(|| "roles".to_string());
            let rep = level_manpower_hard_cap_queue(project, &cat_owned, None);
            let b_pk = rep["before_peak"].as_f64().unwrap_or(0.0);
            let a_pk = rep["after_peak"].as_f64().unwrap_or(0.0);
            let cnt = rep["shifted_count"].as_u64().unwrap_or(0);
            let a_end = rep["after_end_date"].as_str().unwrap_or("");
            applied_actions.push(format!(
                "已执行锁人数硬上限自动排队顺延（排队调整 {} 项任务，峰值 {} → {} 人，真实可交付完工日 {}）",
                cnt,
                fmt_g(b_pk),
                fmt_g(a_pk),
                a_end
            ));
            continue;
        }
        if c.contains("削峰")
            || c.contains("错峰")
            || c.contains("资源平滑")
            || c.contains("人力平滑")
            || c.contains("平滑强度")
        {
            let cat_owned = if let Some(rk) = target_role_for_level {
                rk
            } else if c.contains("岗位") || c.contains("角色") || c.contains("错峰") || c.contains("人力") {
                "roles".to_string()
            } else if c.contains("土") {
                "earthwork".to_string()
            } else if c.contains("钢") {
                "rebar_steel".to_string()
            } else if c.contains("人") || c.contains("劳务") {
                "workers".to_string()
            } else {
                "auto".to_string()
            };
            let rep = level_resource_intensity(project, &cat_owned, None);
            let b_pk = rep["before_peak"].as_f64().unwrap_or(0.0);
            let a_pk = rep["after_peak"].as_f64().unwrap_or(0.0);
            let cnt = rep["shifted_count"].as_u64().unwrap_or(0);
            applied_actions.push(format!(
                "已执行零延误一键错峰/削峰平滑（平移 {} 项非关键任务，峰值 {} → {}，总工期不变）",
                cnt,
                fmt_g(b_pk),
                fmt_g(a_pk)
            ));
            continue;
        }
        if matched_this {
            continue;
        }

        // 7. Add / Delete / Refine task
        if let Some(caps) = re_add_task.captures(c) {
            let nm = caps[1].trim().to_string();
            let dur = caps
                .get(2)
                .and_then(|m| m.as_str().parse::<i32>().ok())
                .unwrap_or(10)
                .max(1);
            let last_leaf_seq = compute_schedule(project)
                .tasks
                .iter()
                .rev()
                .find(|t| !t.is_summary && !t.milestone)
                .map(|t| t.seq)
                .unwrap_or(0);
            let pred = caps
                .get(3)
                .map(|m| m.as_str().trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if last_leaf_seq > 0 {
                        last_leaf_seq.to_string()
                    } else {
                        String::new()
                    }
                });
            let lvl = project.tasks.last().map(|t| t.level).unwrap_or(1);
            let new_seq = project.tasks.len() + 1;
            project.tasks.push(ScheduleTask {
                seq: new_seq,
                name: nm.clone(),
                level: lvl,
                duration: dur,
                predecessors: pred.clone(),
                workers_per_shift: 12,
                ..ScheduleTask::default()
            });
            applied_actions.push(format!(
                "已新增工序 [{}]「{}」（工期 {}d，紧前 {}）",
                new_seq, nm, dur, if pred.is_empty() { "无".into() } else { pred }
            ));
            continue;
        }

        if let Some(caps) = re_del_task.captures(c) {
            let seqs = match_target_task_seqs(project, &caps[1]);
            if let Some(&del_seq) = seqs.first() {
                let del_name = project.tasks[del_seq - 1].name.clone();
                delete_task_and_reindex(project, del_seq);
                applied_actions.push(format!("已删除工序 [{}]「{}」并重排逻辑链", del_seq, del_name));
                continue;
            }
        }

        if c.contains("拆细") || c.contains("细化拆解") {
            let tgt_str = c
                .replace("拆细", "")
                .replace("细化拆解", "")
                .replace("工序", "");
            let seqs = match_target_task_seqs(project, &tgt_str);
            if let Some(&sq) = seqs.first() {
                let rep = refine_task_into_substeps(project, sq, None)?;
                applied_actions.push(format!(
                    "已将工序 [{}]「{}」拆细为 {} 道专项施工子步序",
                    sq,
                    rep["original_name"].as_str().unwrap_or(""),
                    rep["substep_count"].as_u64().unwrap_or(3)
                ));
                continue;
            }
        }

        // 8. Halve / Double duration ("把二衬工期压缩一半" / "减半" / "翻倍")
        if c.contains("一半") || c.contains("减半") || c.contains("翻倍") {
            let is_double = c.contains("翻倍");
            let tgt_part = head_before_any(c, &["工期", "压缩", "缩短", "减半", "翻倍"]);
            let seqs = match_target_task_seqs(project, tgt_part);
            if !seqs.is_empty() {
                for &sq in &seqs {
                    let t = &mut project.tasks[sq - 1];
                    t.auto_duration = false;
                    t.duration = if is_double {
                        (t.duration * 2).max(1)
                    } else {
                        py_round((t.duration as f64) * 0.5).max(1) as i32
                    };
                }
                applied_actions.push(format!(
                    "已将 {} 道匹配工序工期{}",
                    seqs.len(),
                    if is_double { "翻倍" } else { "压缩一半" }
                ));
                continue;
            }
        }

        // 9. Shifts ("改为两班制" / "三班制" / "单班制")
        if c.contains("两班制") || c.contains("2班制") || c.contains("双班") || c.contains("三班制") || c.contains("单班制") {
            let new_shifts = if c.contains("三班") {
                3
            } else if c.contains("单班") {
                1
            } else {
                2
            };
            let tgt_part = head_before_any(c, &["改为", "设为", "调整为", "实行"]);
            let seqs = match_target_task_seqs(project, tgt_part);
            if !seqs.is_empty() {
                for &sq in &seqs {
                    project.tasks[sq - 1].shifts = new_shifts;
                }
                applied_actions.push(format!(
                    "已将 {} 道工序调整为 {} 班制作业",
                    seqs.len(),
                    new_shifts
                ));
                continue;
            }
        }

        // 10. Percentage duration change
        if let Some(caps) = re_dur_pct.captures(c) {
            let seqs = match_target_task_seqs(project, &caps[1]);
            let verb = &caps[2];
            let pct = caps[3].parse::<f64>().unwrap_or(20.0).clamp(1.0, 90.0);
            if !seqs.is_empty() {
                let factor = if verb == "延长" || verb == "增加" {
                    1.0 + pct / 100.0
                } else {
                    (1.0 - pct / 100.0).max(0.1)
                };
                for &sq in &seqs {
                    let t = &mut project.tasks[sq - 1];
                    t.auto_duration = false;
                    t.duration = py_round((t.duration as f64) * factor).max(1) as i32;
                }
                applied_actions.push(format!(
                    "已将 {} 道工序工期{}{}%" ,
                    seqs.len(),
                    verb,
                    fmt_g(pct)
                ));
                continue;
            }
        }

        // 11. Set exact duration ("把工序3工期改为45天")
        if let Some(caps) = re_dur_set.captures(c) {
            let seqs = match_target_task_seqs(project, &caps[1]);
            let new_d = caps[2].parse::<i32>().unwrap_or(5).max(1);
            if !seqs.is_empty() {
                for &sq in &seqs {
                    project.tasks[sq - 1].auto_duration = false;
                    project.tasks[sq - 1].duration = new_d;
                }
                applied_actions.push(format!("已将 {} 道工序工期设为 {}d", seqs.len(), new_d));
                continue;
            }
        }

        // 12. Add/Subtract duration days ("把所有开挖工序工期延长5天" / "把二衬缩短10天")
        if let Some(caps) = re_dur_delta.captures(c) {
            let tgt_s = caps.get(1).or_else(|| caps.get(4)).map(|m| m.as_str()).unwrap_or("");
            let verb = caps.get(2).or_else(|| caps.get(5)).map(|m| m.as_str()).unwrap_or("");
            let delta = caps
                .get(3)
                .or_else(|| caps.get(6))
                .and_then(|m| m.as_str().parse::<i32>().ok())
                .unwrap_or(0);
            let seqs = match_target_task_seqs(project, tgt_s);
            if !seqs.is_empty() && delta > 0 {
                let sign = if verb == "延长" || verb == "增加" { 1 } else { -1 };
                for &sq in &seqs {
                    let t = &mut project.tasks[sq - 1];
                    t.auto_duration = false;
                    t.duration = (t.duration + sign * delta).max(1);
                }
                applied_actions.push(format!(
                    "已将 {} 道工序工期{}{}天",
                    seqs.len(),
                    verb,
                    delta
                ));
                continue;
            }
        }

        // 13. Workers per shift / FTE change (supports decimal FTE like 0.5人)
        if let Some(caps) = re_workers.captures(c) {
            let seqs = match_target_task_seqs(project, &caps[1]);
            let op = &caps[2];
            let num_f = caps[3].parse::<f64>().unwrap_or(0.0).max(0.0);
            if !seqs.is_empty() {
                for &sq in &seqs {
                    let t = &mut project.tasks[sq - 1];
                    let cur_f = t.effective_fte();
                    let next_f = if op == "增加" {
                        cur_f + num_f
                    } else if op == "减少" {
                        (cur_f - num_f).max(0.1)
                    } else {
                        num_f
                    };
                    t.workers_fte = (next_f * 100.0).round() / 100.0;
                    t.workers_per_shift = if next_f > 0.0 && next_f < 1.0 {
                        1
                    } else {
                        py_round(next_f).max(0) as i32
                    };
                }
                applied_actions.push(format!("已调整 {} 项任务投入人数", seqs.len()));
                continue;
            }
        }

        // 14. Predecessor Lag / Start Delay or Lead ("把二衬推迟5天" / "初期支护提前3天")
        if let Some(caps) = re_lag_shift.captures(c) {
            let seqs = match_target_task_seqs(project, &caps[1]);
            let dir = &caps[2];
            let days = caps[3].parse::<i32>().unwrap_or(0);
            if !seqs.is_empty() && days > 0 {
                let signed = if dir == "提前" { -days } else { days };
                let cur_sc = compute_schedule(project);
                let base_dt = parse_date(&project.meta.start_date, None);
                let mut cal = EngineeringCalendar::new(
                    base_dt,
                    project.meta.workweek_days,
                    &project.meta.holidays,
                );
                let n = project.tasks.len();
                for &sq in &seqs {
                    let (mut lks, _) =
                        parse_predecessor_links(&project.tasks[sq - 1].predecessors, n, None, sq);
                    if !lks.is_empty() {
                        for lk in &mut lks {
                            lk.lag += signed;
                        }
                        project.tasks[sq - 1].predecessors = lks
                            .iter()
                            .map(|l| l.format_code())
                            .collect::<Vec<_>>()
                            .join(", ");
                    } else {
                        let new_off = (cur_sc.tasks[sq - 1].es + signed).max(0);
                        project.tasks[sq - 1].fixed_start = cal
                            .work_offset_to_date(new_off)
                            .format("%Y-%m-%d")
                            .to_string();
                    }
                }
                applied_actions.push(format!(
                    "已将 {} 道工序{}{}天",
                    seqs.len(),
                    dir,
                    days
                ));
                continue;
            }
        }

        bail!(
            "暂未能解析指令片段「{}」（支持示例：『国庆停工7天』『把二衬工期压缩一半』『把所有开挖工期延长5天』『把二衬推迟5天』『总工期压缩到210天』『混凝土红线设为5000并削峰填谷』）",
            c
        );
    }

    let after = compute_schedule(project);
    let after_conc_peak = after
        .intensity_series
        .iter()
        .find(|s| s.category == "concrete")
        .map(|s| s.peak_value)
        .unwrap_or(0.0);

    let delta_cal = after.total_calendar_days - before.total_calendar_days;
    let delta_str = if delta_cal > 0 {
        format!("顺延 +{}d", delta_cal)
    } else if delta_cal < 0 {
        format!("提前 {}d", delta_cal)
    } else {
        "总工期不变".to_string()
    };

    let summary_text = if project.meta.domain == "construction" {
        format!(
            "已执行 {} 项改图指令（{}）｜总工期：{}d → {}d（{}），完工日期：{} → {}｜混凝土月峰值：{}m³ → {}m³",
            applied_actions.len(),
            applied_actions.join("；"),
            before.total_calendar_days,
            after.total_calendar_days,
            delta_str,
            before.end_date,
            after.end_date,
            fmt_g(before_conc_peak),
            fmt_g(after_conc_peak)
        )
    } else {
        format!(
            "已执行 {} 项排期指令（{}）｜总工期：{}d（净{}工作日） → {}d（净{}工作日，{}），完工日期：{} → {}｜最高并发人力：{}人 → {}人",
            applied_actions.len(),
            applied_actions.join("；"),
            before.total_calendar_days,
            before.total_work_days,
            after.total_calendar_days,
            after.total_work_days,
            delta_str,
            before.end_date,
            after.end_date,
            before.peak_registered_workers,
            after.peak_registered_workers
        )
    };

    Ok(json!({
        "ok": true,
        "instruction": instruction,
        "applied_count": applied_actions.len(),
        "applied_actions": applied_actions,
        "before": {
            "start_date": before.start_date,
            "end_date": before.end_date,
            "total_calendar_days": before.total_calendar_days,
            "total_work_days": before.total_work_days,
            "peak_single_shift_workers": before.peak_single_shift_workers,
            "concrete_peak_m3": before_conc_peak,
        },
        "after": {
            "start_date": after.start_date,
            "end_date": after.end_date,
            "total_calendar_days": after.total_calendar_days,
            "total_work_days": after.total_work_days,
            "peak_single_shift_workers": after.peak_single_shift_workers,
            "concrete_peak_m3": after_conc_peak,
        },
        "delta_calendar_days": delta_cal,
        "summary_text": summary_text,
    }))
}

fn compress_total_schedule_to(project: &mut ScheduleProject, target_cal_days: i32) -> String {
    project.meta.contract_limit_days = target_cal_days;
    let init = compute_schedule(project);
    if init.total_calendar_days <= target_cal_days {
        return format!(
            "已设合同工期上限 {}d（当前 {}d 已满足）",
            target_cal_days, init.total_calendar_days
        );
    }
    for _ in 0..16 {
        let sc = compute_schedule(project);
        let over = sc.total_calendar_days - target_cal_days;
        if over <= 0 {
            break;
        }
        let crit_movable: Vec<usize> = sc
            .critical_leaf_seqs
            .iter()
            .copied()
            .filter(|&s| project.tasks[s - 1].duration > 1)
            .collect();
        if crit_movable.is_empty() {
            break;
        }
        let sum_crit: i32 = crit_movable
            .iter()
            .map(|&s| project.tasks[s - 1].duration)
            .sum();
        let ratio = ((sum_crit - over.max(1)) as f64 / (sum_crit.max(1) as f64)).clamp(0.55, 0.96);
        let mut changed = false;
        for s in crit_movable {
            let old_d = project.tasks[s - 1].duration;
            let new_d = ((old_d as f64 * ratio).floor() as i32).max(1);
            if new_d < old_d {
                project.tasks[s - 1].auto_duration = false;
                project.tasks[s - 1].duration = new_d;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let fin = compute_schedule(project);
    format!(
        "已按目标上限 {}d 自动压缩关键工序（总工期 {}d → {}d）",
        target_cal_days, init.total_calendar_days, fin.total_calendar_days
    )
}

fn delete_task_and_reindex(project: &mut ScheduleProject, del_seq: usize) {
    let n = project.tasks.len();
    if del_seq == 0 || del_seq > n {
        return;
    }
    let (del_preds, _) =
        parse_predecessor_links(&project.tasks[del_seq - 1].predecessors, n, None, del_seq);
    project.tasks.remove(del_seq - 1);

    for (idx, t) in project.tasks.iter_mut().enumerate() {
        let orig_self = if idx + 1 >= del_seq { idx + 2 } else { idx + 1 };
        let (parsed, _) = parse_predecessor_links(&t.predecessors, n, None, orig_self);
        let mut next_links: Vec<PredecessorLink> = Vec::new();
        for lk in parsed {
            if lk.target_seq == del_seq {
                for dp in &del_preds {
                    let mapped = if dp.target_seq > del_seq {
                        dp.target_seq - 1
                    } else {
                        dp.target_seq
                    };
                    if mapped != idx + 1 && mapped > 0 {
                        next_links.push(PredecessorLink {
                            target_seq: mapped,
                            rel: dp.rel.clone(),
                            lag: dp.lag,
                        });
                    }
                }
            } else {
                let mapped = if lk.target_seq > del_seq {
                    lk.target_seq - 1
                } else {
                    lk.target_seq
                };
                if mapped != idx + 1 && mapped > 0 {
                    next_links.push(PredecessorLink {
                        target_seq: mapped,
                        rel: lk.rel,
                        lag: lk.lag,
                    });
                }
            }
        }
        t.seq = idx + 1;
        t.predecessors = next_links
            .iter()
            .map(|l| l.format_code())
            .collect::<Vec<_>>()
            .join(", ");
    }
}
