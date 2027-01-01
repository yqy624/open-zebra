//! Deterministic Critical Path Method (CPM), WBS rollup, engineering calendar,
//! resource/labor aggregation, and single-path spotlight engine.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::models::{
    HolidayRange, PredecessorLink, ProjectMeta, ScheduleProject, ScheduleTask, TaskResourceItem,
};
use crate::util::{fmt_g, parse_date, py_round};

fn pred_token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*([0-9]+(?:\.[0-9]+)*)\s*(FS|SS|FF|SF)?\s*([+-]\s*\d+)?\s*(?:工作日|日历天|日历日|工日|天|日|days?|d)?\s*$",
        )
        .unwrap()
    })
}

/// Normalize real-world MS Project / Zebra / Excel predecessor strings without regex lookaround.
/// Examples:
///   - `'3FS+19 d'` -> `'3FS+19'`
///   - `'26,59FS-30 d'` -> `'26,59FS-30'`
///   - `'15SS+1工日'` -> `'15SS+1'`
pub fn normalize_predecessor_expr(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    static RE_LAG: OnceLock<Regex> = OnceLock::new();
    static RE_REL: OnceLock<Regex> = OnceLock::new();
    static RE_UNIT: OnceLock<Regex> = OnceLock::new();

    let re_lag = RE_LAG.get_or_init(|| {
        Regex::new(r"(?i)(\d+(?:\.\d+)*)\s*(FS|SS|FF|SF)\s*([+-])\s*(\d+)").unwrap()
    });
    let re_rel =
        RE_REL.get_or_init(|| Regex::new(r"(?i)(\d+(?:\.\d+)*)\s*(FS|SS|FF|SF)\b").unwrap());
    let re_unit = RE_UNIT.get_or_init(|| {
        Regex::new(r"(?i)(\d)\s*(?:工作日|日历天|日历日|工日|天|日|days?|d)($|[,，;；\s])").unwrap()
    });

    let s1 = re_lag.replace_all(trimmed, "$1$2$3$4");
    let s2 = re_rel.replace_all(&s1, "$1$2");
    // Apply twice in case adjacent tokens share a single separator character
    let s3 = re_unit.replace_all(&s2, "$1$2");
    let s4 = re_unit.replace_all(&s3, "$1$2");
    s4.into_owned()
}

pub fn parse_predecessor_links(
    raw: &str,
    total_count: usize,
    wbs_to_seq: Option<&HashMap<String, usize>>,
    self_seq: usize,
) -> (Vec<PredecessorLink>, Vec<String>) {
    let norm = normalize_predecessor_expr(raw);
    if norm.is_empty() {
        return (Vec::new(), Vec::new());
    }
    static SPLIT_RE: OnceLock<Regex> = OnceLock::new();
    let split_re = SPLIT_RE.get_or_init(|| Regex::new(r"[,，;；\s]+").unwrap());

    let mut links = Vec::new();
    let mut warnings = Vec::new();
    let mut seen: HashSet<(usize, String)> = HashSet::new();

    for tok in split_re.split(&norm) {
        if tok.is_empty() {
            continue;
        }
        let Some(caps) = pred_token_re().captures(tok) else {
            warnings.push(format!(
                "无法识别的前置表达式「{}」（示例：1、1SS+5、3FS-2）",
                tok
            ));
            continue;
        };
        let ref_str = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let rel_raw = caps.get(2).map(|m| m.as_str()).unwrap_or("FS");
        let lag_raw = caps.get(3).map(|m| m.as_str());

        let mut target_seq: usize = 0;
        if ref_str.contains('.') {
            if let Some(map) = wbs_to_seq {
                if let Some(&sq) = map.get(ref_str) {
                    target_seq = sq;
                }
            }
        } else if ref_str.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(val) = ref_str.parse::<usize>() {
                if (1..=total_count).contains(&val) {
                    target_seq = val;
                } else if let Some(map) = wbs_to_seq {
                    if let Some(&sq) = map.get(ref_str) {
                        target_seq = sq;
                    }
                }
            }
        }

        if target_seq == 0 || target_seq > total_count {
            warnings.push(format!(
                "前置序号「{}」超出有效工序范围 1..{}",
                ref_str, total_count
            ));
            continue;
        }
        if target_seq == self_seq {
            warnings.push(format!("工序 {} 不能将自身设为前置", self_seq));
            continue;
        }

        let rel = rel_raw.to_ascii_uppercase();
        let lag = match lag_raw {
            Some(l) => l.replace(' ', "").parse::<i32>().unwrap_or(0),
            None => 0,
        };
        let key = (target_seq, rel.clone());
        if seen.insert(key) {
            links.push(PredecessorLink {
                target_seq,
                rel,
                lag,
            });
        }
    }
    (links, warnings)
}

#[derive(Debug, Clone)]
pub struct EngineeringCalendar {
    pub start_date: NaiveDate,
    pub workweek_days: i32,
    pub stop_ranges: Vec<(NaiveDate, NaiveDate, String)>,
    pub season_ranges: Vec<(NaiveDate, NaiveDate, String)>,
    work_to_date_cache: Vec<NaiveDate>,
}

impl EngineeringCalendar {
    pub fn new(start_date: NaiveDate, workweek_days: i32, holidays: &[HolidayRange]) -> Self {
        let ww = workweek_days.clamp(5, 7);
        let mut stop_ranges = Vec::new();
        let mut season_ranges = Vec::new();
        for h in holidays {
            let mut d1 = parse_date(&h.start_date, Some(start_date));
            let mut d2 = parse_date(&h.end_date, Some(d1));
            if d2 < d1 {
                std::mem::swap(&mut d1, &mut d2);
            }
            if h.skip_work {
                stop_ranges.push((d1, d2, h.name.clone()));
            } else {
                season_ranges.push((d1, d2, h.name.clone()));
            }
        }
        let mut cal = Self {
            start_date,
            workweek_days: ww,
            stop_ranges,
            season_ranges,
            work_to_date_cache: Vec::new(),
        };
        cal.ensure_horizon(1600);
        cal
    }

    pub fn is_working_day(&self, d: NaiveDate) -> bool {
        let wd = d.weekday().num_days_from_monday(); // 0=Mon .. 6=Sun
        if self.workweek_days == 6 && wd == 6 {
            return false;
        }
        if self.workweek_days == 5 && wd >= 5 {
            return false;
        }
        for (d1, d2, _) in &self.stop_ranges {
            if *d1 <= d && d <= *d2 {
                return false;
            }
        }
        true
    }

    fn ensure_horizon(&mut self, max_work_offset: usize) {
        if self.work_to_date_cache.len() > max_work_offset + 5 {
            return;
        }
        let mut cur = match self.work_to_date_cache.last() {
            Some(&last) => last + Duration::days(1),
            None => self.start_date,
        };
        let mut guard = 0usize;
        while self.work_to_date_cache.len() <= max_work_offset + 10 && guard < 30000 {
            if self.is_working_day(cur) {
                self.work_to_date_cache.push(cur);
            }
            cur += Duration::days(1);
            guard += 1;
        }
        if self.work_to_date_cache.is_empty() {
            self.work_to_date_cache.push(self.start_date);
        }
    }

    pub fn work_offset_to_date(&mut self, offset: i32) -> NaiveDate {
        if offset < 0 {
            return self.start_date + Duration::days(offset as i64);
        }
        let u = offset as usize;
        self.ensure_horizon(u + 2);
        let idx = u.min(self.work_to_date_cache.len() - 1);
        self.work_to_date_cache[idx]
    }

    pub fn date_to_work_offset(&mut self, target: NaiveDate) -> i32 {
        if target <= self.start_date {
            return 0;
        }
        let diff_days = (target - self.start_date).num_days().max(0) as usize;
        self.ensure_horizon(diff_days + 10);
        let mut lo = 0usize;
        let mut hi = self.work_to_date_cache.len() - 1;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.work_to_date_cache[mid] < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo as i32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IntensityMonthBucket {
    pub month: String,
    pub label: String,
    pub start_offset: i32,
    pub end_offset: i32,
    pub work_days: i32,
    pub peak_workers: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConcreteMixDemand {
    pub cement_total_t: f64,
    pub flyash_total_t: f64,
    pub sand_total_t: f64,
    pub gravel_total_t: f64,
    pub raw_quarry_total_t: f64,
    pub cement_peak_t: f64,
    pub flyash_peak_t: f64,
    pub sand_peak_t: f64,
    pub gravel_peak_t: f64,
    pub raw_quarry_peak_t: f64,
}

impl ConcreteMixDemand {
    pub fn from_concrete_m3(total_m3: f64, peak_m3: f64) -> Self {
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        // Standard C30/C35 structural concrete mix: Cement 0.34t/m³, Flyash 0.08t/m³, Sand 0.76t/m³, Gravel 1.12t/m³, Quarry loss 1.18
        Self {
            cement_total_t: r1(total_m3 * 0.34),
            flyash_total_t: r1(total_m3 * 0.08),
            sand_total_t: r1(total_m3 * 0.76),
            gravel_total_t: r1(total_m3 * 1.12),
            raw_quarry_total_t: r1(total_m3 * (0.76 + 1.12) * 1.18),
            cement_peak_t: r1(peak_m3 * 0.34),
            flyash_peak_t: r1(peak_m3 * 0.08),
            sand_peak_t: r1(peak_m3 * 0.76),
            gravel_peak_t: r1(peak_m3 * 1.12),
            raw_quarry_peak_t: r1(peak_m3 * (0.76 + 1.12) * 1.18),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IntensityDimensionSeries {
    pub category: String,
    pub label: String,
    pub unit: String,
    pub total_qty: f64,
    pub monthly_values: Vec<f64>,
    pub peak_month: String,
    pub peak_value: f64,
    pub avg_monthly: f64,
    pub active_months: usize,
    pub default_unit_monthly_cap: f64,
    pub recommended_units: usize,
    pub equipment_sizing_hint: String,
    #[serde(default)]
    pub redline_cap: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub over_redline_months: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete_mix: Option<ConcreteMixDemand>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BananaMonthPoint {
    pub month: String,
    pub end_offset: i32,
    pub es_pct: f64,
    pub ls_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BananaCurveSummary {
    pub daily_es_pct: Vec<f64>,
    pub daily_ls_pct: Vec<f64>,
    pub monthly_points: Vec<BananaMonthPoint>,
    pub actual_day_offset: Option<i32>,
    pub actual_pct: Option<f64>,
    pub envelope_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpacetimeActivityLine {
    pub seq: usize,
    pub wbs: String,
    pub name: String,
    pub stage_kind: String,
    pub color_hex: String,
    pub es: i32,
    pub ef: i32,
    pub start_date: String,
    pub end_date: String,
    pub station_start_m: f64,
    pub station_end_m: f64,
    pub daily_advance_m: f64,
    pub is_critical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpacetimeStepCheck {
    pub front_seq: usize,
    pub front_name: String,
    pub back_seq: usize,
    pub back_name: String,
    pub min_gap_m: f64,
    pub min_gap_day: i32,
    pub safe_threshold_m: f64,
    pub is_collision: bool,
    pub is_tight_warning: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SpacetimeChartModel {
    pub total_length_m: f64,
    pub station_prefix: String,
    pub activities: Vec<SpacetimeActivityLine>,
    pub step_checks: Vec<SpacetimeStepCheck>,
}

pub fn canonical_intensity_meta(category: &str, fallback_unit: &str) -> (String, String, f64, &'static str) {
    if let Some(dm) = crate::domain_profiles::domain_resource_meta(category, fallback_unit) {
        return dm;
    }
    match category {
        "concrete" => (
            "混凝土浇筑强度".to_string(),
            "m³".to_string(),
            6000.0,
            "HZS60/90拌合站或主力泵送机组",
        ),
        "earthwork" => (
            "土石方开挖填筑强度".to_string(),
            "m³".to_string(),
            18000.0,
            "主力挖装/钻爆出渣作业机组",
        ),
        "rebar_steel" => (
            "钢筋及钢构制安强度".to_string(),
            "t".to_string(),
            300.0,
            "数控钢筋加工线/钢构吊装机组",
        ),
        "cement_grout" => (
            "水泥及灌浆主材强度".to_string(),
            "t".to_string(),
            1200.0,
            "100t散装水泥储罐及自动制浆站",
        ),
        "waterproof_surface" => (
            "防排水及专项面层强度".to_string(),
            "m²".to_string(),
            6000.0,
            "防排水焊接/面层摊铺作业台班",
        ),
        "masonry" => (
            "砌体工程施工强度".to_string(),
            "m³".to_string(),
            900.0,
            "二次结构专业砌筑班组",
        ),
        "linear_advance" => (
            "线性掘进/管线施工进尺".to_string(),
            "m".to_string(),
            150.0,
            "掌子面/流水段掘进作业面",
        ),
        other => (
            if other.is_empty() || other == "custom" {
                format!(
                    "专项工程量强度({})",
                    if fallback_unit.is_empty() {
                        "项"
                    } else {
                        fallback_unit
                    }
                )
            } else {
                other.to_string()
            },
            if fallback_unit.is_empty() {
                "项".to_string()
            } else {
                fallback_unit.to_string()
            },
            1000.0,
            "专项主控机械/作业台班",
        ),
    }
}

pub fn normalize_resource_unit(raw_unit: &str) -> String {
    let u = raw_unit.trim();
    match u.to_lowercase().as_str() {
        "m3" | "m³" | "方" | "立方" | "立方米" | "立米" => "m³".to_string(),
        "m2" | "m²" | "㎡" | "平方" | "平方米" | "平米" => "m²".to_string(),
        "t" | "吨" | "ton" | "tons" => "t".to_string(),
        "kg" | "千克" | "公斤" => "kg".to_string(),
        "m" | "米" | "延米" => "m".to_string(),
        _ => u.to_string(),
    }
}

pub fn classify_engineering_category(task_name: &str, item_name: &str, norm_unit: &str) -> String {
    let combined = format!("{} {}", task_name, item_name);
    if (combined.contains("水泥") || combined.contains("灌浆") || combined.contains("注浆"))
        && (norm_unit == "t" || norm_unit.is_empty())
    {
        return "cement_grout".to_string();
    }
    if (norm_unit == "t"
        || combined.contains("钢筋")
        || combined.contains("钢构")
        || combined.contains("钢柱")
        || combined.contains("钢梁")
        || combined.contains("钢拱架")
        || combined.contains("檩条"))
        && (norm_unit == "t" || norm_unit == "kg" || norm_unit.is_empty())
    {
        return "rebar_steel".to_string();
    }
    if norm_unit == "m³" {
        if combined.contains("砌筑") || combined.contains("加气块") || combined.contains("砌体") {
            return "masonry".to_string();
        }
        if combined.contains("混凝土")
            || combined.contains("砼")
            || combined.contains("浇筑")
            || combined.contains("二衬")
            || combined.contains("衬砌")
            || combined.contains("湿喷")
            || combined.contains("喷射")
            || combined.contains("喷锚")
            || combined.contains("垫层")
            || combined.contains("底板")
            || combined.contains("支撑")
            || combined.contains("冠梁")
            || combined.contains("灌注桩")
            || combined.contains("套拱")
            || combined.contains("仰拱")
            || combined.contains("框架")
            || combined.contains("剪力墙")
        {
            return "concrete".to_string();
        }
        return "earthwork".to_string();
    }
    if norm_unit == "m²" {
        return "waterproof_surface".to_string();
    }
    if norm_unit == "m" {
        return "linear_advance".to_string();
    }
    "custom".to_string()
}

pub fn resolve_task_resources(t: &ScheduleTask) -> Vec<TaskResourceItem> {
    if !t.resources.is_empty() {
        let mut out = Vec::with_capacity(t.resources.len());
        for r in &t.resources {
            if r.quantity <= 0.0 {
                continue;
            }
            let mut u = normalize_resource_unit(&r.unit);
            let mut q = r.quantity;
            if u == "kg" {
                q /= 1000.0;
                u = "t".to_string();
            }
            let cat = if r.category.trim().is_empty() || r.category == "auto" {
                classify_engineering_category(&t.name, &r.name, &u)
            } else {
                r.category.trim().to_string()
            };
            let (_, canon_u, _, _) = canonical_intensity_meta(&cat, &u);
            let final_u = if u.is_empty() { canon_u } else { u };
            out.push(TaskResourceItem {
                category: cat,
                name: r.name.clone(),
                unit: final_u,
                quantity: q,
            });
        }
        return out;
    }

    // Fallback: Zero-friction auto-classification from task.numeric_qty / task.quantity + unit
    static RE_QTY_PARSE: OnceLock<Regex> = OnceLock::new();
    let re = RE_QTY_PARSE.get_or_init(|| {
        Regex::new(r"^([+-]?\d+(?:\.\d+)?)\s*(m³|m3|立方米|立方|立米|方|m²|m2|㎡|平方米|平方|平米|t|吨|ton|kg|千克|公斤|延米|m|米)$").unwrap()
    });

    let (mut q_val, raw_u) = if t.numeric_qty > 0.0 && !t.unit.trim().is_empty() {
        (t.numeric_qty, t.unit.trim().to_string())
    } else if let Some(caps) = re.captures(t.quantity.trim()) {
        let n = caps[1].parse::<f64>().unwrap_or(0.0);
        (n, caps[2].to_string())
    } else {
        return Vec::new();
    };

    if q_val <= 0.0 {
        return Vec::new();
    }
    let mut norm_u = normalize_resource_unit(&raw_u);
    if norm_u == "kg" {
        q_val /= 1000.0;
        norm_u = "t".to_string();
    }
    if !matches!(norm_u.as_str(), "m³" | "m²" | "t" | "m") {
        return Vec::new();
    }
    let cat = classify_engineering_category(&t.name, "", &norm_u);
    vec![TaskResourceItem {
        category: cat,
        name: t.name.clone(),
        unit: norm_u,
        quantity: q_val,
    }]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotlightEntry {
    pub upstream: Vec<usize>,
    pub downstream: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descendants: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputedTask {
    pub seq: usize,
    pub wbs: String,
    pub level: usize,
    pub name: String,
    pub is_summary: bool,
    pub milestone: bool,
    pub duration: i32,
    pub calendar_days: i32,
    pub quantity: String,
    pub numeric_qty: f64,
    pub unit: String,
    pub productivity: f64,
    pub predecessors_raw: String,
    pub links: Vec<PredecessorLink>,
    pub es: i32,
    pub ef: i32,
    pub ls: i32,
    pub lf: i32,
    pub tf: i32,
    pub ff: i32,
    pub is_critical: bool,
    pub start_date: String,
    pub end_date: String,
    pub role: String,
    pub workers_per_shift: i32,
    #[serde(default)]
    pub workers_fte: f64,
    #[serde(default)]
    pub effort_person_days: f64,
    pub shifts: i32,
    pub total_registered_workers: i32,
    pub equipment: String,
    pub progress_pct: f64,
    pub note: String,
    pub resources: Vec<TaskResourceItem>,
    pub parent_seq: usize,
    pub children_seqs: Vec<usize>,
}

impl ComputedTask {
    pub fn effective_registered_fte(&self) -> f64 {
        if self.is_summary || self.milestone || self.duration <= 0 {
            0.0
        } else if self.workers_fte > 0.0 {
            self.workers_fte * (self.shifts.max(1) as f64)
        } else {
            self.total_registered_workers.max(0) as f64
        }
    }

    pub fn to_json_value(&self) -> Value {
        let pred_disp = if !self.links.is_empty() {
            self.links
                .iter()
                .map(|l| l.format_code())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            self.predecessors_raw.clone()
        };
        let links_json: Vec<Value> = self
            .links
            .iter()
            .map(|l| {
                json!({
                    "target_seq": l.target_seq,
                    "rel": l.rel,
                    "lag": l.lag,
                    "code": l.format_code(),
                })
            })
            .collect();
        json!({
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
            "predecessors": pred_disp,
            "links": links_json,
            "es": self.es,
            "ef": self.ef,
            "ls": self.ls,
            "lf": self.lf,
            "tf": self.tf,
            "ff": self.ff,
            "is_critical": self.is_critical,
            "start_date": self.start_date,
            "end_date": self.end_date,
            "role": self.role,
            "workers_per_shift": self.workers_per_shift,
            "workers_fte": self.workers_fte,
            "effort_person_days": self.effort_person_days,
            "shifts": self.shifts,
            "total_registered_workers": self.total_registered_workers,
            "equipment": self.equipment,
            "progress_pct": self.progress_pct,
            "note": self.note,
            "resources": self.resources,
            "parent_seq": self.parent_seq,
            "children_seqs": self.children_seqs,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputedSchedule {
    pub meta: ProjectMeta,
    pub tasks: Vec<ComputedTask>,
    pub total_work_days: i32,
    pub total_calendar_days: i32,
    pub start_date: String,
    pub end_date: String,
    pub critical_leaf_seqs: Vec<usize>,
    pub critical_path_names: Vec<String>,
    pub critical_path_count: usize,
    pub daily_single_shift_workers: Vec<i32>,
    pub daily_registered_workers: Vec<i32>,
    pub peak_single_shift_workers: i32,
    pub peak_registered_workers: i32,
    pub avg_single_shift_workers: f64,
    pub peak_worker_day_offset: usize,
    pub peak_worker_date: String,
    pub intensity_months: Vec<IntensityMonthBucket>,
    pub intensity_series: Vec<IntensityDimensionSeries>,
    pub role_workloads: crate::domain_profiles::RoleWorkloadSummary,
    pub banana_curve: BananaCurveSummary,
    pub spacetime: SpacetimeChartModel,
    pub warnings: Vec<String>,
    pub compression_advice: Vec<String>,
    pub spotlight_graph: BTreeMap<usize, SpotlightEntry>,
}

impl ComputedSchedule {
    pub fn to_json_value(&self) -> Value {
        let mut spot_obj = serde_json::Map::new();
        for (k, v) in &self.spotlight_graph {
            spot_obj.insert(
                k.to_string(),
                serde_json::to_value(v).unwrap_or(Value::Null),
            );
        }
        let avg_rounded = (self.avg_single_shift_workers * 10.0).round_ties_even() / 10.0;
        json!({
            "meta": self.meta,
            "total_work_days": self.total_work_days,
            "total_calendar_days": self.total_calendar_days,
            "start_date": self.start_date,
            "end_date": self.end_date,
            "critical_leaf_seqs": self.critical_leaf_seqs,
            "critical_path_names": self.critical_path_names,
            "critical_path_count": self.critical_path_count,
            "labor": {
                "daily_single_shift": self.daily_single_shift_workers,
                "daily_registered": self.daily_registered_workers,
                "peak_single_shift": self.peak_single_shift_workers,
                "peak_registered": self.peak_registered_workers,
                "avg_single_shift": avg_rounded,
                "peak_day_offset": self.peak_worker_day_offset,
                "peak_date": self.peak_worker_date,
            },
            "intensity": {
                "months": self.intensity_months,
                "series": self.intensity_series,
            },
            "role_workloads": self.role_workloads,
            "banana_curve": self.banana_curve,
            "spacetime": self.spacetime,
            "warnings": self.warnings,
            "compression_advice": self.compression_advice,
            "spotlight_graph": Value::Object(spot_obj),
            "tasks": self.tasks.iter().map(|t| t.to_json_value()).collect::<Vec<_>>(),
        })
    }
}

type WbsHierarchy = (
    Vec<String>,
    HashMap<usize, usize>,
    HashMap<usize, Vec<usize>>,
);

fn assign_wbs_codes(tasks: &mut [ScheduleTask]) -> WbsHierarchy {
    let mut counters = [0usize; 8];
    let mut wbs_codes = Vec::with_capacity(tasks.len());
    let mut parent_of: HashMap<usize, usize> = HashMap::new();
    let mut children_of: HashMap<usize, Vec<usize>> =
        tasks.iter().map(|t| (t.seq, Vec::new())).collect();
    let mut level_stack: Vec<(usize, usize)> = Vec::new();

    for i in 0..tasks.len() {
        let mut lvl = tasks[i].level.clamp(1, 6);
        if i == 0 {
            lvl = 1;
        } else if lvl > tasks[i - 1].level + 1 {
            lvl = tasks[i - 1].level + 1;
        }
        tasks[i].level = lvl;

        while let Some(&(top_lvl, _)) = level_stack.last() {
            if top_lvl >= lvl {
                level_stack.pop();
            } else {
                break;
            }
        }
        let p_seq = level_stack.last().map(|&(_, s)| s).unwrap_or(0);
        let cur_seq = tasks[i].seq;
        parent_of.insert(cur_seq, p_seq);
        if p_seq > 0 {
            if let Some(ch) = children_of.get_mut(&p_seq) {
                ch.push(cur_seq);
            }
        }
        level_stack.push((lvl, cur_seq));

        counters[lvl - 1] += 1;
        for item in counters.iter_mut().skip(lvl) {
            *item = 0;
        }
        let auto_wbs = (0..lvl)
            .map(|k| counters[k].to_string())
            .collect::<Vec<_>>()
            .join(".");
        wbs_codes.push(if tasks[i].wbs.is_empty() {
            auto_wbs
        } else {
            tasks[i].wbs.clone()
        });
    }
    (wbs_codes, parent_of, children_of)
}

fn first_leaf_descendant(seq: usize, children_of: &HashMap<usize, Vec<usize>>) -> usize {
    let mut cur = seq;
    while let Some(ch) = children_of.get(&cur) {
        if ch.is_empty() {
            break;
        }
        cur = ch[0];
    }
    cur
}

fn last_leaf_descendant(seq: usize, children_of: &HashMap<usize, Vec<usize>>) -> usize {
    let mut cur = seq;
    while let Some(ch) = children_of.get(&cur) {
        if ch.is_empty() {
            break;
        }
        cur = *ch.last().unwrap();
    }
    cur
}

pub fn compute_schedule(project: &ScheduleProject) -> ComputedSchedule {
    let mut tasks_in = project.tasks.clone();
    let meta = project.meta.clone();
    let base_date = parse_date(&meta.start_date, None);
    let mut cal = EngineeringCalendar::new(base_date, meta.workweek_days, &meta.holidays);
    let mut warnings = Vec::new();

    if tasks_in.is_empty() {
        let s_str = base_date.format("%Y-%m-%d").to_string();
        return ComputedSchedule {
            meta,
            tasks: Vec::new(),
            total_work_days: 0,
            total_calendar_days: 0,
            start_date: s_str.clone(),
            end_date: s_str.clone(),
            critical_leaf_seqs: Vec::new(),
            critical_path_names: Vec::new(),
            critical_path_count: 0,
            daily_single_shift_workers: Vec::new(),
            daily_registered_workers: Vec::new(),
            peak_single_shift_workers: 0,
            peak_registered_workers: 0,
            avg_single_shift_workers: 0.0,
            peak_worker_day_offset: 0,
            peak_worker_date: s_str,
            intensity_months: Vec::new(),
            intensity_series: Vec::new(),
            role_workloads: crate::domain_profiles::RoleWorkloadSummary::default(),
            banana_curve: BananaCurveSummary::default(),
            spacetime: SpacetimeChartModel::default(),
            warnings,
            compression_advice: Vec::new(),
            spotlight_graph: BTreeMap::new(),
        };
    }

    for (i, t) in tasks_in.iter_mut().enumerate() {
        t.seq = i + 1;
    }

    let (wbs_codes, parent_of, children_of) = assign_wbs_codes(&mut tasks_in);
    let mut wbs_to_seq: HashMap<String, usize> = HashMap::new();
    for (i, code) in wbs_codes.iter().enumerate() {
        wbs_to_seq.insert(code.clone(), tasks_in[i].seq);
    }
    let n = tasks_in.len();

    let is_summary_map: HashMap<usize, bool> = tasks_in
        .iter()
        .map(|t| {
            let has_children = children_of.get(&t.seq).is_some_and(|c| !c.is_empty());
            (t.seq, has_children)
        })
        .collect();

    let mut eff_dur: HashMap<usize, i32> = HashMap::new();
    for t in &tasks_in {
        if is_summary_map[&t.seq] || t.milestone {
            eff_dur.insert(t.seq, 0);
            continue;
        }
        let mut dur = t.duration.max(1);
        if t.numeric_qty > 0.0 && t.productivity > 0.0 {
            let calc_days = ((t.numeric_qty / t.productivity).ceil() as i32).max(1);
            if t.auto_duration {
                dur = calc_days;
            } else if dur < calc_days {
                warnings.push(format!(
                    "工效闭合提醒：工序 {}「{}」按工程量 {}{} ÷ 日工效 {}{}/d 至少需 {}d，当前计划 {}d 偏紧（建议核实并联工作面或调增至 {}d）。",
                    t.seq,
                    t.name,
                    fmt_g(t.numeric_qty),
                    t.unit,
                    fmt_g(t.productivity),
                    t.unit,
                    calc_days,
                    dur,
                    calc_days
                ));
            }
        }
        if !t.milestone && t.auto_duration && t.effort_person_days > 0.0 && t.effective_fte() > 0.0 {
            dur = (t.effort_person_days / (t.effective_fte() * t.shifts.max(1) as f64))
                .ceil()
                .max(1.0) as i32;
        }
        eff_dur.insert(t.seq, dur);
    }

    let mut leaf_links: HashMap<usize, Vec<PredecessorLink>> =
        tasks_in.iter().map(|t| (t.seq, Vec::new())).collect();
    let mut display_links: HashMap<usize, Vec<PredecessorLink>> =
        tasks_in.iter().map(|t| (t.seq, Vec::new())).collect();

    for t in &tasks_in {
        let (parsed, p_warns) =
            parse_predecessor_links(&t.predecessors, n, Some(&wbs_to_seq), t.seq);
        warnings.extend(p_warns);
        display_links.insert(t.seq, parsed.clone());
        if is_summary_map[&t.seq] {
            continue;
        }
        let mut resolved = Vec::new();
        for lk in parsed {
            let tgt = lk.target_seq;
            let mut anc = *parent_of.get(&t.seq).unwrap_or(&0);
            let mut is_anc = false;
            while anc > 0 {
                if anc == tgt {
                    is_anc = true;
                    break;
                }
                anc = *parent_of.get(&anc).unwrap_or(&0);
            }
            if is_anc {
                warnings.push(format!(
                    "工序 {}「{}」忽略了对自身父级分部 {} 的循环前置引用",
                    t.seq, t.name, tgt
                ));
                continue;
            }
            if is_summary_map[&tgt] {
                let mapped = if lk.rel == "SS" || lk.rel == "SF" {
                    first_leaf_descendant(tgt, &children_of)
                } else {
                    last_leaf_descendant(tgt, &children_of)
                };
                resolved.push(PredecessorLink {
                    target_seq: mapped,
                    rel: lk.rel,
                    lag: lk.lag,
                });
            } else {
                resolved.push(lk);
            }
        }
        leaf_links.insert(t.seq, resolved);
    }

    for t in &tasks_in {
        if is_summary_map[&t.seq] {
            continue;
        }
        let mut anc = *parent_of.get(&t.seq).unwrap_or(&0);
        while anc > 0 {
            if let Some(d_lks) = display_links.get(&anc) {
                for lk in d_lks {
                    let mapped = if is_summary_map[&lk.target_seq] {
                        if lk.rel == "SS" || lk.rel == "SF" {
                            first_leaf_descendant(lk.target_seq, &children_of)
                        } else {
                            last_leaf_descendant(lk.target_seq, &children_of)
                        }
                    } else {
                        lk.target_seq
                    };
                    if mapped != t.seq {
                        if let Some(ll) = leaf_links.get_mut(&t.seq) {
                            ll.push(PredecessorLink {
                                target_seq: mapped,
                                rel: lk.rel.clone(),
                                lag: lk.lag,
                            });
                        }
                    }
                }
            }
            anc = *parent_of.get(&anc).unwrap_or(&0);
        }
    }

    let leaf_seqs: Vec<usize> = tasks_in
        .iter()
        .filter(|t| !is_summary_map[&t.seq])
        .map(|t| t.seq)
        .collect();

    let mut fixed_offset: HashMap<usize, i32> = HashMap::new();
    for t in &tasks_in {
        if !is_summary_map[&t.seq] && !t.fixed_start.is_empty() {
            let f_date = parse_date(&t.fixed_start, Some(base_date));
            fixed_offset.insert(t.seq, cal.date_to_work_offset(f_date));
        }
    }

    let mut es: HashMap<usize, i32> = leaf_seqs
        .iter()
        .map(|&s| (s, *fixed_offset.get(&s).unwrap_or(&0)))
        .collect();
    let mut ef: HashMap<usize, i32> = leaf_seqs
        .iter()
        .map(|&s| (s, es[&s] + eff_dur[&s]))
        .collect();

    let mut cycle_detected = false;
    let max_passes = leaf_seqs.len() + 1;
    for pass_idx in 0..max_passes {
        let mut changed = false;
        for &s in &leaf_seqs {
            let mut req_es = *fixed_offset.get(&s).unwrap_or(&0);
            let dur_s = eff_dur[&s];
            for lk in &leaf_links[&s] {
                let p = lk.target_seq;
                if !es.contains_key(&p) {
                    continue;
                }
                let cand = match lk.rel.as_str() {
                    "FS" => ef[&p] + lk.lag,
                    "SS" => es[&p] + lk.lag,
                    "FF" => ef[&p] + lk.lag - dur_s,
                    "SF" => es[&p] + lk.lag - dur_s,
                    _ => ef[&p] + lk.lag,
                };
                if cand > req_es {
                    req_es = cand;
                }
            }
            req_es = req_es.max(0);
            if req_es != es[&s] {
                if pass_idx == max_passes - 1 {
                    cycle_detected = true;
                    break;
                }
                es.insert(s, req_es);
                ef.insert(s, req_es + dur_s);
                changed = true;
            }
        }
        if !changed || cycle_detected {
            break;
        }
    }

    if cycle_detected {
        warnings.push(
            "检测到前置逻辑存在循环依赖环路，已执行安全截断，请检查前置任务编号。".to_string(),
        );
    }

    let project_horizon = leaf_seqs.iter().map(|s| ef[s]).max().unwrap_or(0);

    let mut lf: HashMap<usize, i32> = leaf_seqs.iter().map(|&s| (s, project_horizon)).collect();
    let mut ls: HashMap<usize, i32> = leaf_seqs
        .iter()
        .map(|&s| (s, project_horizon - eff_dur[&s]))
        .collect();

    if !cycle_detected {
        for _ in 0..leaf_seqs.len() {
            let mut changed = false;
            for &s in &leaf_seqs {
                for lk in &leaf_links[&s] {
                    let p = lk.target_seq;
                    if !lf.contains_key(&p) {
                        continue;
                    }
                    let dur_p = eff_dur[&p];
                    let allowed_lf = match lk.rel.as_str() {
                        "FS" => ls[&s] - lk.lag,
                        "SS" => (ls[&s] - lk.lag) + dur_p,
                        "FF" => lf[&s] - lk.lag,
                        "SF" => (lf[&s] - lk.lag) + dur_p,
                        _ => ls[&s] - lk.lag,
                    };
                    if allowed_lf < lf[&p] {
                        lf.insert(p, allowed_lf);
                        ls.insert(p, allowed_lf - dur_p);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    let mut succ_links: HashMap<usize, Vec<(usize, PredecessorLink)>> =
        leaf_seqs.iter().map(|&s| (s, Vec::new())).collect();
    for &s in &leaf_seqs {
        for lk in &leaf_links[&s] {
            if let Some(vec) = succ_links.get_mut(&lk.target_seq) {
                vec.push((s, lk.clone()));
            }
        }
    }

    let mut tf: HashMap<usize, i32> = HashMap::new();
    let mut ff: HashMap<usize, i32> = HashMap::new();
    for &s in &leaf_seqs {
        tf.insert(s, (ls[&s] - es[&s]).max(0));
        let succs = &succ_links[&s];
        if succs.is_empty() {
            ff.insert(s, (project_horizon - ef[&s]).max(0));
        } else {
            let mut min_gap: Option<i32> = None;
            for (succ_seq, lk) in succs {
                let gap = match lk.rel.as_str() {
                    "FS" => es[succ_seq] - lk.lag - ef[&s],
                    "SS" => es[succ_seq] - lk.lag - es[&s],
                    "FF" => ef[succ_seq] - lk.lag - ef[&s],
                    "SF" => ef[succ_seq] - lk.lag - es[&s],
                    _ => es[succ_seq] - lk.lag - ef[&s],
                };
                min_gap = Some(match min_gap {
                    Some(cur) => cur.min(gap),
                    None => gap,
                });
            }
            ff.insert(s, min_gap.unwrap_or(0).max(0));
        }
    }

    for t in tasks_in.iter().rev() {
        let s = t.seq;
        if is_summary_map[&s] {
            let c_seqs = &children_of[&s];
            let es_s = c_seqs.iter().map(|c| es[c]).min().unwrap_or(0);
            let ef_s = c_seqs.iter().map(|c| ef[c]).max().unwrap_or(0);
            let ls_s = c_seqs.iter().map(|c| ls[c]).min().unwrap_or(0);
            let lf_s = c_seqs.iter().map(|c| lf[c]).max().unwrap_or(0);
            let tf_s = c_seqs.iter().map(|c| tf[c]).min().unwrap_or(0);
            es.insert(s, es_s);
            ef.insert(s, ef_s);
            ls.insert(s, ls_s);
            lf.insert(s, lf_s);
            eff_dur.insert(s, (ef_s - es_s).max(0));
            tf.insert(s, tf_s);
            ff.insert(s, 0);
        }
    }

    let mut computed_tasks = Vec::with_capacity(tasks_in.len());
    for (idx, t) in tasks_in.iter().enumerate() {
        let s = t.seq;
        let summary = is_summary_map[&s];
        let dur_val = eff_dur[&s];
        let s_date = cal.work_offset_to_date(es[&s]);
        let (e_date, cal_span) = if dur_val == 0 {
            (s_date, if t.milestone { 0 } else { 1 })
        } else {
            let ed = cal.work_offset_to_date(es[&s].max(ef[&s] - 1));
            let sp = ((ed - s_date).num_days() as i32 + 1).max(1);
            (ed, sp)
        };
        let is_crit = tf[&s] <= 0;
        let reg_workers = if summary {
            0
        } else {
            t.workers_per_shift * t.shifts.max(1)
        };
        let qty = if !t.quantity.is_empty() {
            t.quantity.clone()
        } else if t.numeric_qty > 0.0 {
            format!("{}{}", fmt_g(t.numeric_qty), t.unit)
        } else {
            String::new()
        };

        let resolved_resources = if summary {
            Vec::new()
        } else {
            resolve_task_resources(t)
        };

        let resolved_role = if summary {
            String::new()
        } else {
            crate::domain_profiles::infer_task_role(&meta.domain, &t.role, &t.name)
        };

        computed_tasks.push(ComputedTask {
            seq: s,
            wbs: wbs_codes[idx].clone(),
            level: t.level,
            name: t.name.clone(),
            is_summary: summary,
            milestone: t.milestone && !summary,
            duration: dur_val,
            calendar_days: cal_span,
            quantity: qty,
            numeric_qty: t.numeric_qty,
            unit: t.unit.clone(),
            productivity: t.productivity,
            predecessors_raw: t.predecessors.clone(),
            links: display_links[&s].clone(),
            es: es[&s],
            ef: ef[&s],
            ls: ls[&s],
            lf: lf[&s],
            tf: tf[&s],
            ff: ff[&s],
            is_critical: is_crit,
            start_date: s_date.format("%Y-%m-%d").to_string(),
            end_date: e_date.format("%Y-%m-%d").to_string(),
            role: resolved_role,
            workers_per_shift: if summary { 0 } else { t.workers_per_shift },
            workers_fte: if summary { 0.0 } else { t.effective_fte() },
            effort_person_days: if summary || dur_val <= 0 {
                0.0
            } else if t.effort_person_days > 0.0 {
                t.effort_person_days
            } else {
                ((dur_val as f64) * t.effective_fte() * (t.shifts.max(1) as f64) * 100.0).round()
                    / 100.0
            },
            shifts: if summary { 1 } else { t.shifts },
            total_registered_workers: reg_workers,
            equipment: if summary {
                String::new()
            } else {
                t.equipment.clone()
            },
            progress_pct: t.progress_pct,
            note: t.note.clone(),
            resources: resolved_resources,
            parent_seq: parent_of[&s],
            children_seqs: children_of[&s].clone(),
        });
    }

    let task_by_seq: HashMap<usize, &ComputedTask> =
        computed_tasks.iter().map(|ct| (ct.seq, ct)).collect();

    let horizon = project_horizon.max(1) as usize;
    let mut daily_single_f = vec![0.0_f64; horizon];
    let mut daily_reg_f = vec![0.0_f64; horizon];
    for ct in &computed_tasks {
        let fte_shift = if ct.workers_fte > 0.0 {
            ct.workers_fte
        } else {
            ct.workers_per_shift.max(0) as f64
        };
        if ct.is_summary || ct.duration <= 0 || fte_shift <= 0.0 {
            continue;
        }
        let fte_reg = fte_shift * (ct.shifts.max(1) as f64);
        let d_start = ct.es.max(0) as usize;
        let d_end = (ct.ef.max(0) as usize).min(horizon);
        for day in d_start..d_end {
            daily_single_f[day] += fte_shift;
            daily_reg_f[day] += fte_reg;
        }
    }
    let daily_single: Vec<i32> = daily_single_f.iter().map(|&v| v.ceil() as i32).collect();
    let daily_reg: Vec<i32> = daily_reg_f.iter().map(|&v| v.ceil() as i32).collect();

    let peak_single = daily_single.iter().copied().max().unwrap_or(0);
    let peak_reg = daily_reg.iter().copied().max().unwrap_or(0);
    let avg_single = if daily_single.is_empty() {
        0.0
    } else {
        daily_single.iter().map(|&x| x as f64).sum::<f64>() / (daily_single.len() as f64)
    };
    let peak_day_idx = if peak_single > 0 {
        daily_single
            .iter()
            .position(|&x| x == peak_single)
            .unwrap_or(0)
    } else {
        0
    };
    let peak_date_str = cal
        .work_offset_to_date(peak_day_idx as i32)
        .format("%Y-%m-%d")
        .to_string();

    let crit_leaves: Vec<usize> = computed_tasks
        .iter()
        .filter(|ct| !ct.is_summary && ct.is_critical)
        .map(|ct| ct.seq)
        .collect();
    let crit_names: Vec<String> = crit_leaves
        .iter()
        .map(|s| task_by_seq[s].name.clone())
        .collect();

    // Count distinct parallel critical paths across the critical tight-link DAG
    let critical_path_count = if crit_leaves.is_empty() {
        0
    } else if cycle_detected {
        1
    } else {
        let crit_set: HashSet<usize> = crit_leaves.iter().copied().collect();
        let mut crit_preds: HashMap<usize, Vec<usize>> =
            crit_leaves.iter().map(|&s| (s, Vec::new())).collect();
        let mut crit_out_deg: HashMap<usize, usize> =
            crit_leaves.iter().map(|&s| (s, 0usize)).collect();
        for &s in &crit_leaves {
            let dur_s = eff_dur[&s];
            for lk in &leaf_links[&s] {
                let p = lk.target_seq;
                if !crit_set.contains(&p) {
                    continue;
                }
                let cand = match lk.rel.as_str() {
                    "FS" => ef[&p] + lk.lag,
                    "SS" => es[&p] + lk.lag,
                    "FF" => ef[&p] + lk.lag - dur_s,
                    "SF" => es[&p] + lk.lag - dur_s,
                    _ => ef[&p] + lk.lag,
                };
                if cand == es[&s] {
                    if let Some(pv) = crit_preds.get_mut(&s) {
                        if !pv.contains(&p) {
                            pv.push(p);
                            *crit_out_deg.entry(p).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        let mut ordered_crit = crit_leaves.clone();
        ordered_crit.sort_by_key(|&s| (es[&s], ef[&s], eff_dur[&s] > 0, s));
        let mut path_ways: HashMap<usize, usize> = HashMap::new();
        for &s in &ordered_crit {
            let preds = &crit_preds[&s];
            let ways = if preds.is_empty() {
                1usize
            } else {
                preds
                    .iter()
                    .map(|p| path_ways.get(p).copied().unwrap_or(1))
                    .fold(0usize, |acc, x| acc.saturating_add(x))
                    .clamp(1, 99)
            };
            path_ways.insert(s, ways);
        }
        let sink_sum: usize = ordered_crit
            .iter()
            .filter(|&&s| crit_out_deg.get(&s).copied().unwrap_or(0) == 0 && ef[&s] >= project_horizon)
            .map(|s| path_ways.get(s).copied().unwrap_or(1))
            .fold(0usize, |acc, x| acc.saturating_add(x));
        sink_sum.clamp(1, 99)
    };

    // Build exact co-axial calendar month buckets and prorate attached/classified quantities
    let mut intensity_months: Vec<IntensityMonthBucket> = Vec::new();
    let mut day_to_month_idx: Vec<usize> = Vec::with_capacity(horizon);
    for (d_idx, &day_w) in daily_single.iter().enumerate() {
        let dt = cal.work_offset_to_date(d_idx as i32);
        let ym = format!("{:04}-{:02}", dt.year(), dt.month());
        let need_new = intensity_months
            .last()
            .map(|b| b.month != ym)
            .unwrap_or(true);
        if need_new {
            let lbl = format!("{}年{}月", dt.year(), dt.month());
            intensity_months.push(IntensityMonthBucket {
                month: ym,
                label: lbl,
                start_offset: d_idx as i32,
                end_offset: (d_idx + 1) as i32,
                work_days: 1,
                peak_workers: day_w,
            });
        } else if let Some(last_b) = intensity_months.last_mut() {
            last_b.end_offset = (d_idx + 1) as i32;
            last_b.work_days += 1;
            last_b.peak_workers = last_b.peak_workers.max(day_w);
        }
        day_to_month_idx.push(intensity_months.len() - 1);
    }

    let num_months = intensity_months.len();
    let mut dim_accum: HashMap<(String, String), Vec<f64>> = HashMap::new();
    if num_months > 0 {
        for ct in &computed_tasks {
            if ct.is_summary || ct.resources.is_empty() {
                continue;
            }
            let d_start = (ct.es.max(0) as usize).min(horizon.saturating_sub(1));
            let d_end = if ct.duration > 0 {
                (ct.ef.max(0) as usize).min(horizon).max(d_start + 1)
            } else {
                (d_start + 1).min(horizon)
            };
            let span_days = (d_end - d_start).max(1) as f64;
            for res in &ct.resources {
                if res.quantity <= 0.0 {
                    continue;
                }
                let key = (res.category.clone(), res.unit.clone());
                let vec_m = dim_accum
                    .entry(key)
                    .or_insert_with(|| vec![0.0f64; num_months]);
                let daily_q = res.quantity / span_days;
                for day_idx in &day_to_month_idx[d_start..d_end] {
                    vec_m[*day_idx] += daily_q;
                }
            }
        }
    }

    let cat_rank = |c: &str| -> usize {
        match c {
            "concrete" => 1,
            "earthwork" => 2,
            "rebar_steel" => 3,
            "cement_grout" => 4,
            "waterproof_surface" => 5,
            "masonry" => 6,
            "linear_advance" => 7,
            _ => 8,
        }
    };
    let mut dim_keys: Vec<(String, String)> = dim_accum.keys().cloned().collect();
    dim_keys.sort_by(|a, b| {
        cat_rank(&a.0)
            .cmp(&cat_rank(&b.0))
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut intensity_series: Vec<IntensityDimensionSeries> = Vec::with_capacity(dim_keys.len());
    for key in dim_keys {
        let vals = dim_accum.remove(&key).unwrap_or_default();
        let total_qty: f64 = vals.iter().sum();
        if total_qty <= 1e-6 {
            continue;
        }
        let mut peak_val = 0.0f64;
        let mut peak_m_idx = 0usize;
        let mut active_m = 0usize;
        for (mi, &mv) in vals.iter().enumerate() {
            if mv > 1e-6 {
                active_m += 1;
            }
            if mv > peak_val {
                peak_val = mv;
                peak_m_idx = mi;
            }
        }
        let peak_month = intensity_months
            .get(peak_m_idx)
            .map(|b| b.month.clone())
            .unwrap_or_default();
        let avg_monthly = total_qty / (active_m.max(1) as f64);
        let (label, canon_unit, def_unit_cap, eq_label) = canonical_intensity_meta(&key.0, &key.1);
        let unit_cap = meta
            .unit_caps
            .get(&key.0)
            .copied()
            .filter(|&v| v > 0.0)
            .unwrap_or(def_unit_cap);
        let redline_cap = meta
            .capacity_redlines
            .get(&key.0)
            .copied()
            .filter(|&v| v > 0.0)
            .unwrap_or(0.0);
        let rec_units = if unit_cap > 0.0 {
            ((peak_val * 1.15) / unit_cap).ceil().max(1.0) as usize
        } else {
            1
        };
        let mut rounded_vals: Vec<f64> = vals.iter().map(|v| (v * 10.0).round() / 10.0).collect();
        let total_rounded = (total_qty * 10.0).round() / 10.0;
        let sum_rounded: f64 = rounded_vals.iter().sum();
        let diff = ((total_rounded - sum_rounded) * 10.0).round() / 10.0;
        if diff.abs() >= 0.05 && !rounded_vals.is_empty() {
            rounded_vals[peak_m_idx] =
                ((rounded_vals[peak_m_idx] + diff) * 10.0).round().max(0.0) / 10.0;
        }
        let peak_rounded = rounded_vals
            .get(peak_m_idx)
            .copied()
            .unwrap_or((peak_val * 10.0).round() / 10.0);
        let avg_rounded = (avg_monthly * 10.0).round() / 10.0;

        let mut over_redline_months = Vec::new();
        if redline_cap > 0.0 {
            for (mi, &mv) in rounded_vals.iter().enumerate() {
                if mv > redline_cap + 0.05 {
                    if let Some(mb) = intensity_months.get(mi) {
                        over_redline_months.push(mb.month.clone());
                    }
                }
            }
            if !over_redline_months.is_empty() {
                warnings.push(format!(
                    "产能红线超限预警：{} 在 {} 等 {} 个月（峰值 {}{}）超出设定月产能红线 {}{}，建议执行「一键削峰填谷」或增配{}",
                    label,
                    over_redline_months.join("、"),
                    over_redline_months.len(),
                    fmt_g(peak_rounded),
                    canon_unit,
                    fmt_g(redline_cap),
                    canon_unit,
                    eq_label
                ));
            }
        }

        let concrete_mix = if key.0 == "concrete" {
            Some(ConcreteMixDemand::from_concrete_m3(total_rounded, peak_rounded))
        } else {
            None
        };

        let hint = if let Some(ref mix) = concrete_mix {
            format!(
                "高峰月 {} 达 {}{}（不均衡系数1.15），建议配置 ≥{} 套{}；对应高峰月需散装水泥 {}t、机制砂 {}t、碎石 {}t（毛料加工 {}t）",
                peak_month,
                fmt_g(peak_rounded),
                canon_unit,
                rec_units,
                eq_label,
                fmt_g(mix.cement_peak_t),
                fmt_g(mix.sand_peak_t),
                fmt_g(mix.gravel_peak_t),
                fmt_g(mix.raw_quarry_peak_t)
            )
        } else {
            format!(
                "高峰月 {} 达 {}{}（不均衡系数1.15），按单套月有效产能 {}{} 校核，建议至少配置 {} 套{}",
                peak_month,
                fmt_g(peak_rounded),
                canon_unit,
                fmt_g(unit_cap),
                canon_unit,
                rec_units,
                eq_label
            )
        };
        intensity_series.push(IntensityDimensionSeries {
            category: key.0,
            label,
            unit: canon_unit,
            total_qty: total_rounded,
            monthly_values: rounded_vals,
            peak_month,
            peak_value: peak_rounded,
            avg_monthly: avg_rounded,
            active_months: active_m.max(1),
            default_unit_monthly_cap: unit_cap,
            recommended_units: rec_units,
            equipment_sizing_hint: hint,
            redline_cap,
            over_redline_months,
            concrete_mix,
        });
    }

    let mut spotlight: BTreeMap<usize, SpotlightEntry> = BTreeMap::new();
    for &s in &leaf_seqs {
        let mut up: BTreeSet<usize> = BTreeSet::new();
        let mut stack: Vec<usize> = leaf_links[&s].iter().map(|l| l.target_seq).collect();
        while let Some(cur) = stack.pop() {
            if up.contains(&cur) || !leaf_links.contains_key(&cur) {
                continue;
            }
            up.insert(cur);
            stack.extend(leaf_links[&cur].iter().map(|l| l.target_seq));
        }

        let mut down: BTreeSet<usize> = BTreeSet::new();
        let mut dstack: Vec<usize> = succ_links
            .get(&s)
            .map(|v| v.iter().map(|(succ, _)| *succ).collect())
            .unwrap_or_default();
        while let Some(cur) = dstack.pop() {
            if down.contains(&cur) || !succ_links.contains_key(&cur) {
                continue;
            }
            down.insert(cur);
            if let Some(v) = succ_links.get(&cur) {
                dstack.extend(v.iter().map(|(succ, _)| *succ));
            }
        }
        spotlight.insert(
            s,
            SpotlightEntry {
                upstream: up.into_iter().collect(),
                downstream: down.into_iter().collect(),
                descendants: None,
            },
        );
    }

    for ct in &computed_tasks {
        if ct.is_summary {
            let mut up_u = BTreeSet::new();
            let mut dn_u = BTreeSet::new();
            let mut desc_leaves = BTreeSet::new();
            let mut q = ct.children_seqs.clone();
            while let Some(x) = q.pop() {
                if *is_summary_map.get(&x).unwrap_or(&false) {
                    if let Some(ch) = children_of.get(&x) {
                        q.extend(ch.iter().copied());
                    }
                } else {
                    desc_leaves.insert(x);
                }
            }
            for &lf_s in &desc_leaves {
                if let Some(ent) = spotlight.get(&lf_s) {
                    up_u.extend(ent.upstream.iter().copied());
                    dn_u.extend(ent.downstream.iter().copied());
                }
            }
            spotlight.insert(
                ct.seq,
                SpotlightEntry {
                    upstream: up_u.into_iter().collect(),
                    downstream: dn_u.into_iter().collect(),
                    descendants: Some(desc_leaves.into_iter().collect()),
                },
            );
        }
    }

    let proj_start_dt = base_date;
    let proj_end_dt = if project_horizon > 0 {
        cal.work_offset_to_date((project_horizon - 1).max(0))
    } else {
        base_date
    };
    let total_cal_days = if project_horizon > 0 {
        ((proj_end_dt - proj_start_dt).num_days() as i32 + 1).max(1)
    } else {
        0
    };

    let mut compression_advice = Vec::new();
    if meta.contract_limit_days > 0 && total_cal_days > meta.contract_limit_days {
        let over = total_cal_days - meta.contract_limit_days;
        warnings.push(format!(
            "合同工期超限预警：当前总日历工期 {}d 超出合同上限 {}d（超出 {}d）！",
            total_cal_days, meta.contract_limit_days, over
        ));
        let mut crit_cands: Vec<&ComputedTask> = crit_leaves
            .iter()
            .map(|s| task_by_seq[s])
            .filter(|ct| ct.duration >= 4)
            .collect();
        crit_cands.sort_by_key(|a| std::cmp::Reverse(a.duration));
        for ct in crit_cands.into_iter().take(3) {
            let cut = (py_round(ct.duration as f64 * 0.2) as i32).min(over).max(1);
            compression_advice.push(format!(
                "建议压缩关键工序 [{}]「{}」（当前 {}d）：可通过增加并联工作面/改白夜两班制或将后续 FS 改为 SS 流水搭接压缩约 {}d。",
                ct.seq, ct.name, ct.duration, cut
            ));
        }
    }

    if let Some(ref mb) = meta.master_baseline {
        if !mb.master_end_date.is_empty() {
            let m_end = parse_date(&mb.master_end_date, Some(proj_start_dt));
            if proj_end_dt > m_end {
                let over_m = (proj_end_dt - m_end).num_days();
                warnings.push(format!(
                    "总控里程碑红线预警：本专项子计划「{}」当前完工日 {} 滞后于总控计划《{}》规定节点 {} 共 {} 天！",
                    mb.branch_name,
                    proj_end_dt.format("%Y-%m-%d"),
                    mb.master_project_name,
                    mb.master_end_date,
                    over_m
                ));
            }
        }
    }

    let role_workloads = crate::domain_profiles::compute_role_workloads(
        &meta.domain,
        &computed_tasks,
        project_horizon,
        &intensity_months,
        &meta.capacity_redlines,
    );
    for rw in &role_workloads.roles {
        if rw.is_person_conflict {
            warnings.push(format!(
                "分身撞车预警：负责人/单人岗「{}」最高同时被分配 {} 人力（负荷 {}%），共 {} 个工作日重叠撞车，请执行「硬人力上限自动排队顺延」！",
                rw.role,
                fmt_g(rw.peak_concurrent_fte),
                (rw.peak_concurrent_fte * 100.0).round() as i32,
                rw.over_cap_days
            ));
        } else if rw.redline_cap_fte > 0.0 && rw.over_cap_days > 0 {
            warnings.push(format!(
                "岗位人力并发超载预警：角色「{}」最高同时需 {} 人，超出设定并发上限 {} 人（共 {} 个工作日超载），建议执行「按岗位人力错峰/硬上限排队顺延」！",
                rw.role,
                fmt_g(rw.peak_concurrent_fte),
                fmt_g(rw.redline_cap_fte),
                rw.over_cap_days
            ));
        }
    }

    let banana_curve = build_banana_curve(
        &computed_tasks,
        project_horizon,
        &intensity_months,
        &meta.status_date,
        &mut cal,
    );
    let spacetime = build_spacetime_model(&computed_tasks, &project.tasks);

    ComputedSchedule {
        meta,
        tasks: computed_tasks,
        total_work_days: project_horizon,
        total_calendar_days: total_cal_days,
        start_date: proj_start_dt.format("%Y-%m-%d").to_string(),
        end_date: proj_end_dt.format("%Y-%m-%d").to_string(),
        critical_leaf_seqs: crit_leaves,
        critical_path_names: crit_names,
        critical_path_count,
        daily_single_shift_workers: daily_single,
        daily_registered_workers: daily_reg,
        peak_single_shift_workers: peak_single,
        peak_registered_workers: peak_reg,
        avg_single_shift_workers: avg_single,
        peak_worker_day_offset: peak_day_idx,
        peak_worker_date: peak_date_str,
        intensity_months,
        intensity_series,
        role_workloads,
        banana_curve,
        spacetime,
        warnings,
        compression_advice,
        spotlight_graph: spotlight,
    }
}

fn build_banana_curve(
    tasks: &[ComputedTask],
    project_horizon: i32,
    months: &[IntensityMonthBucket],
    status_date: &str,
    cal: &mut EngineeringCalendar,
) -> BananaCurveSummary {
    let h = project_horizon.max(1) as usize;
    let mut daily_es_w = vec![0.0_f64; h];
    let mut daily_ls_w = vec![0.0_f64; h];
    let mut total_w = 0.0_f64;
    let mut earned_w = 0.0_f64;
    let mut any_progress = false;

    for t in tasks {
        if t.is_summary || t.duration <= 0 {
            continue;
        }
        let w = (t.duration as f64) * (t.workers_per_shift.max(1) as f64);
        total_w += w;
        if t.progress_pct > 0.0 {
            any_progress = true;
            earned_w += w * (t.progress_pct.clamp(0.0, 100.0) / 100.0);
        }
        let es_i = (t.es.max(0) as usize).min(h);
        let ef_i = (t.ef.max(0) as usize).min(h).max(es_i);
        if ef_i > es_i {
            let dw = w / ((ef_i - es_i) as f64);
            for slot in &mut daily_es_w[es_i..ef_i] {
                *slot += dw;
            }
        }
        let ls_i = (t.ls.max(0) as usize).min(h);
        let lf_i = (t.lf.max(0) as usize).min(h).max(ls_i);
        if lf_i > ls_i {
            let dw = w / ((lf_i - ls_i) as f64);
            for slot in &mut daily_ls_w[ls_i..lf_i] {
                *slot += dw;
            }
        }
    }

    let denom = total_w.max(1e-6);
    let mut daily_es_pct = Vec::with_capacity(h + 1);
    let mut daily_ls_pct = Vec::with_capacity(h + 1);
    daily_es_pct.push(0.0);
    daily_ls_pct.push(0.0);

    let mut cum_es = 0.0_f64;
    let mut cum_ls = 0.0_f64;
    for d in 0..h {
        cum_es += daily_es_w[d];
        cum_ls += daily_ls_w[d];
        let p_es = ((cum_es / denom) * 1000.0).round().clamp(0.0, 1000.0) / 10.0;
        let p_ls = ((cum_ls / denom) * 1000.0).round().clamp(0.0, 1000.0) / 10.0;
        daily_es_pct.push(p_es);
        daily_ls_pct.push(p_ls.min(p_es));
    }
    if let Some(last) = daily_es_pct.last_mut() {
        *last = 100.0;
    }
    if let Some(last) = daily_ls_pct.last_mut() {
        *last = 100.0;
    }

    let monthly_points: Vec<BananaMonthPoint> = months
        .iter()
        .map(|mb| {
            let idx = (mb.end_offset.max(0) as usize).min(h);
            BananaMonthPoint {
                month: mb.month.clone(),
                end_offset: mb.end_offset,
                es_pct: daily_es_pct[idx],
                ls_pct: daily_ls_pct[idx],
            }
        })
        .collect();

    let (actual_day_offset, actual_pct, envelope_status) =
        if !status_date.trim().is_empty() || any_progress {
            let st_off = if !status_date.trim().is_empty() {
                let dt = parse_date(status_date, Some(cal.start_date));
                cal.date_to_work_offset(dt).clamp(0, h as i32)
            } else {
                (h as i32) / 2
            };
            let act_p = ((earned_w / denom) * 1000.0).round().clamp(0.0, 1000.0) / 10.0;
            let idx = st_off as usize;
            let es_at = daily_es_pct[idx];
            let ls_at = daily_ls_pct[idx];
            let state = if act_p > es_at + 0.5 {
                "超前于最早S曲线".to_string()
            } else if act_p + 0.5 < ls_at {
                "滞后于最晚S曲线预警".to_string()
            } else {
                "包络安全区内".to_string()
            };
            (Some(st_off), Some(act_p), state)
        } else {
            (None, None, String::new())
        };

    BananaCurveSummary {
        daily_es_pct,
        daily_ls_pct,
        monthly_points,
        actual_day_offset,
        actual_pct,
        envelope_status,
    }
}

fn classify_linear_stage(name: &str) -> (&'static str, &'static str, usize, bool) {
    // Returns (stage_kind, color_hex, sequence_order, is_portal_short_span)
    if name.contains("边仰坡") || name.contains("洞口") || name.contains("截水沟") || name.contains("交桩") {
        ("洞口及导引准备", "#64748b", 0, true)
    } else if name.contains("管棚") || name.contains("导向墙") || name.contains("超前") {
        ("超前支护管棚", "#0284c7", 1, true)
    } else if name.contains("开挖") || name.contains("钻爆") || name.contains("掘进") || name.contains("清表") || name.contains("路基") {
        ("掌子面开挖/路基先行", "#dc2626", 2, false)
    } else if name.contains("初支") || name.contains("初期支护") || name.contains("喷锚") || name.contains("围护") || name.contains("排桩") || name.contains("管网") || name.contains("雨水") || name.contains("污水") {
        ("初期支护/管线跟进", "#2563eb", 3, false)
    } else if name.contains("仰拱") || name.contains("底板") || name.contains("水稳") || name.contains("基层") {
        ("仰拱填充/结构基层", "#0d9488", 4, false)
    } else if name.contains("防水") || name.contains("防排水") || name.contains("EVA") {
        ("防排水铺设", "#7c3aed", 5, false)
    } else if name.contains("二衬") || name.contains("二次衬砌") || name.contains("衬砌") || name.contains("主体") || name.contains("沥青") || name.contains("面层") {
        ("二衬台车/主体面层", "#ea580c", 6, false)
    } else if name.contains("灌浆") || name.contains("沟槽") || name.contains("路面") || name.contains("附属") || name.contains("标线") {
        ("回填灌浆/附属收尾", "#16a34a", 7, false)
    } else {
        ("专项推进工序", "#475569", 8, false)
    }
}

fn build_spacetime_model(
    computed_tasks: &[ComputedTask],
    raw_tasks: &[ScheduleTask],
) -> SpacetimeChartModel {
    // 1. Determine total linear span in meters
    let mut max_len = 0.0_f64;
    for (idx, ct) in computed_tasks.iter().enumerate() {
        if ct.is_summary {
            continue;
        }
        if let Some(rt) = raw_tasks.get(idx) {
            if let Some(se) = rt.station_end_m {
                max_len = max_len.max(se);
            }
            if let Some(ss) = rt.station_start_m {
                max_len = max_len.max(ss);
            }
        }
        if let Some((_, s2)) = crate::boq_matcher::parse_station_range_m(&format!("{} {}", ct.name, ct.note)) {
            max_len = max_len.max(s2);
        }
        if normalize_resource_unit(&ct.unit) == "m" && ct.numeric_qty >= 50.0 {
            max_len = max_len.max(ct.numeric_qty);
        }
        for r in &ct.resources {
            if r.unit == "m" && r.quantity >= 50.0 {
                max_len = max_len.max(r.quantity);
            }
        }
    }
    if max_len < 50.0 {
        max_len = 600.0;
    }
    max_len = (max_len * 10.0).round() / 10.0;

    let mut activities = Vec::new();
    let mut stage_reps: Vec<(usize, SpacetimeActivityLine)> = Vec::new();

    for (idx, ct) in computed_tasks.iter().enumerate() {
        if ct.is_summary || ct.milestone || ct.duration <= 0 {
            continue;
        }
        let rt = raw_tasks.get(idx);
        let (kind, color, order_rank, is_portal) = classify_linear_stage(&ct.name);

        let (s_start, s_end) = if let Some((Some(a), Some(b))) =
            rt.map(|r| (r.station_start_m, r.station_end_m))
        {
            (a.max(0.0), b.max(a))
        } else if let Some((a, b)) =
            crate::boq_matcher::parse_station_range_m(&format!("{} {}", ct.name, ct.note))
        {
            (a, b)
        } else if is_portal {
            let span = if ct.numeric_qty > 5.0 && ct.numeric_qty <= max_len * 0.4 && normalize_resource_unit(&ct.unit) == "m" {
                ct.numeric_qty
            } else {
                (max_len * 0.08).clamp(25.0, 50.0)
            };
            (0.0, span)
        } else if ct.name.contains("一段") || ct.name.contains("1段") || ct.name.contains("首段") || ct.name.contains("前半") {
            (0.0, max_len * 0.5)
        } else if ct.name.contains("二段") || ct.name.contains("2段") || ct.name.contains("次段") || ct.name.contains("后半") {
            (max_len * 0.5, max_len)
        } else {
            (0.0, max_len)
        };

        let span_m = (s_end - s_start).abs();
        let adv = ((span_m / (ct.duration.max(1) as f64)) * 100.0).round() / 100.0;
        let line = SpacetimeActivityLine {
            seq: ct.seq,
            wbs: ct.wbs.clone(),
            name: ct.name.clone(),
            stage_kind: kind.to_string(),
            color_hex: color.to_string(),
            es: ct.es,
            ef: ct.ef,
            start_date: ct.start_date.clone(),
            end_date: ct.end_date.clone(),
            station_start_m: (s_start * 10.0).round() / 10.0,
            station_end_m: (s_end * 10.0).round() / 10.0,
            daily_advance_m: adv,
            is_critical: ct.is_critical,
        };
        if !is_portal && (s_end - s_start) >= max_len * 0.35 && (2..=7).contains(&order_rank) {
            stage_reps.push((order_rank, line.clone()));
        }
        activities.push(line);
    }

    // Check spatial step distance between consecutive full-line advancing stages
    stage_reps.sort_by_key(|(rk, ln)| (*rk, ln.es, ln.seq));
    let mut step_checks = Vec::new();
    for pair in stage_reps.windows(2) {
        let (rk1, f) = &pair[0];
        let (rk2, b) = &pair[1];
        if rk1 == rk2 && (f.station_start_m - b.station_start_m).abs() > 1.0 {
            continue;
        }
        let ov_start = f.es.max(b.es);
        let ov_end = f.ef.min(b.ef);
        if ov_end <= ov_start {
            continue;
        }
        let pos_at = |ln: &SpacetimeActivityLine, t_day: i32| -> f64 {
            let ratio = ((t_day - ln.es) as f64 / ((ln.ef - ln.es).max(1) as f64)).clamp(0.0, 1.0);
            ln.station_start_m + (ln.station_end_m - ln.station_start_m) * ratio
        };
        let mut min_gap = f64::INFINITY;
        let mut min_day = ov_start;
        for d in [ov_start, (ov_start + ov_end) / 2, ov_end] {
            let gap = pos_at(f, d) - pos_at(b, d);
            if gap < min_gap {
                min_gap = gap;
                min_day = d;
            }
        }
        let min_gap_r = (min_gap * 10.0).round() / 10.0;
        let safe_thresh = if *rk1 == 2 && *rk2 >= 4 {
            25.0
        } else {
            12.0
        };
        let is_col = min_gap_r < -0.5;
        let is_tight = !is_col && min_gap_r < safe_thresh;
        let note = if is_col {
            format!(
                "空间交叉追尾预警：「{}」在第 {} 作业日超越前序「{}」达 {}m，违反流水安全步距！",
                b.name,
                min_day,
                f.name,
                fmt_g(min_gap_r.abs())
            )
        } else if is_tight {
            format!(
                "步距偏紧提醒：「{}」与「{}」最小安全步距 {}m（建议 ≥{}m）",
                f.name,
                b.name,
                fmt_g(min_gap_r),
                fmt_g(safe_thresh)
            )
        } else {
            format!("安全流水步距 ≥ {}m（受控）", fmt_g(min_gap_r))
        };
        step_checks.push(SpacetimeStepCheck {
            front_seq: f.seq,
            front_name: f.name.clone(),
            back_seq: b.seq,
            back_name: b.name.clone(),
            min_gap_m: min_gap_r,
            min_gap_day: min_day,
            safe_threshold_m: safe_thresh,
            is_collision: is_col,
            is_tight_warning: is_tight,
            note,
        });
    }

    SpacetimeChartModel {
        total_length_m: max_len,
        station_prefix: "K".to_string(),
        activities,
        step_checks,
    }
}

/// Module B: 1-Click Peak Shaving / Resource Leveling (`一键削峰填谷 · 资源平滑`).
/// Shifts non-critical tasks (`TF > 0`) within their available slack window so total project
/// duration (`total_work_days` & `total_calendar_days`) NEVER increases while minimizing peak
/// monthly resource intensity (and redline exceedance + variance).
pub fn level_resource_intensity(
    project: &mut ScheduleProject,
    target_category: &str,
    custom_redline: Option<f64>,
) -> Value {
    let before = compute_schedule(project);
    let horizon = before.total_work_days;
    let active_cat = if target_category.trim().is_empty() || target_category == "auto" {
        if before.intensity_series.iter().any(|s| s.category == "concrete") {
            "concrete".to_string()
        } else if let Some(first) = before.intensity_series.first() {
            first.category.clone()
        } else {
            "workers".to_string()
        }
    } else {
        target_category.trim().to_string()
    };

    if let Some(rl) = custom_redline.filter(|&v| v > 0.0) {
        if active_cat != "workers" && active_cat != "roles" {
            project
                .meta
                .capacity_redlines
                .insert(active_cat.clone(), rl);
        }
    }

    let base_sched = compute_schedule(project);
    let base_dt = parse_date(&project.meta.start_date, None);
    let mut cal =
        EngineeringCalendar::new(base_dt, project.meta.workweek_days, &project.meta.holidays);

    let get_metric = |sc: &ComputedSchedule| -> (f64, usize, f64) {
        if active_cat == "roles" {
            let max_pk = sc
                .role_workloads
                .roles
                .iter()
                .map(|r| r.peak_concurrent)
                .max()
                .unwrap_or(0) as f64;
            let over_days: usize = sc.role_workloads.roles.iter().map(|r| r.over_cap_days).sum();
            let sq_peaks: f64 = sc
                .role_workloads
                .roles
                .iter()
                .map(|r| (r.peak_concurrent as f64) * (r.peak_concurrent as f64))
                .sum();
            let worker_sq: f64 = sc
                .daily_registered_workers
                .iter()
                .map(|&w| (w as f64) * (w as f64))
                .sum();
            (
                max_pk,
                over_days,
                4000.0 * (over_days as f64) + 500.0 * max_pk + 40.0 * sq_peaks + 0.02 * worker_sq,
            )
        } else if let Some(role_name) = active_cat.strip_prefix("role:") {
            if let Some(rw) = sc.role_workloads.roles.iter().find(|r| r.role == role_name) {
                let pk = rw.peak_concurrent as f64;
                let excess = if rw.redline_cap > 0 {
                    (pk - (rw.redline_cap as f64)).max(0.0)
                } else {
                    0.0
                };
                let m_sq: f64 = rw
                    .monthly_peaks
                    .iter()
                    .map(|&v| (v as f64) * (v as f64))
                    .sum();
                (
                    pk,
                    rw.over_cap_days,
                    6000.0 * excess + 400.0 * (rw.over_cap_days as f64) + 1000.0 * pk + m_sq,
                )
            } else {
                (0.0, 0, 0.0)
            }
        } else if active_cat == "workers" {
            let pk = sc.peak_single_shift_workers as f64;
            let sq: f64 = sc
                .daily_single_shift_workers
                .iter()
                .map(|&w| (w as f64) * (w as f64))
                .sum();
            (pk, 0, 1000.0 * pk + sq * 0.02)
        } else if let Some(s) = sc.intensity_series.iter().find(|s| s.category == active_cat) {
            let excess = if s.redline_cap > 0.0 {
                (s.peak_value - s.redline_cap).max(0.0)
            } else {
                0.0
            };
            let over_cnt = s.over_redline_months.len();
            let sq: f64 = s.monthly_values.iter().map(|&v| v * v).sum();
            let obj = 5000.0 * excess
                + 800.0 * (over_cnt as f64)
                + 1000.0 * s.peak_value
                + sq / s.avg_monthly.max(1.0);
            (s.peak_value, over_cnt, obj)
        } else {
            (0.0, 0, 0.0)
        }
    };

    let (before_peak, before_over_cnt, mut best_obj) = get_metric(&base_sched);

    // Collect movable leaf tasks (TF > 0, duration > 0) sorted by descending resource contribution
    let mut movable: Vec<(usize, f64)> = base_sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary && !t.milestone && t.duration > 0 && t.tf > 0)
        .map(|t| {
            let weight = if active_cat == "workers" || active_cat == "roles" {
                t.effective_registered_fte() * (t.duration as f64)
            } else if let Some(role_name) = active_cat.strip_prefix("role:") {
                if t.role == role_name {
                    t.effective_registered_fte() * (t.duration as f64)
                } else {
                    0.0
                }
            } else {
                let direct: f64 = t
                    .resources
                    .iter()
                    .filter(|r| r.category == active_cat)
                    .map(|r| r.quantity)
                    .sum();
                if direct > 0.0 {
                    direct
                } else {
                    0.1
                }
            };
            (t.seq, weight)
        })
        .filter(|(_, w)| *w >= 0.5)
        .collect();
    movable.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    for _pass in 0..3 {
        let mut improved_in_pass = false;
        for &(seq, _) in &movable {
            let cur_sc = compute_schedule(project);
            let ct = &cur_sc.tasks[seq - 1];
            if ct.ls <= 0 {
                continue;
            }
            // Determine minimum unconstrained ES if fixed_start is cleared
            let orig_fixed = project.tasks[seq - 1].fixed_start.clone();
            project.tasks[seq - 1].fixed_start.clear();
            let unfixed_sc = compute_schedule(project);
            let min_es = unfixed_sc.tasks[seq - 1].es;
            let max_ls = unfixed_sc.tasks[seq - 1].ls;
            project.tasks[seq - 1].fixed_start = orig_fixed.clone();

            if max_ls <= min_es {
                continue;
            }

            let span = max_ls - min_es;
            let step = if span <= 36 { 1 } else { (span / 24).max(1) };
            let mut candidates: Vec<i32> = (min_es..=max_ls).step_by(step as usize).collect();
            if !candidates.contains(&max_ls) {
                candidates.push(max_ls);
            }

            let mut best_fixed_for_task = orig_fixed;
            let mut task_improved = false;

            for cand_es in candidates {
                project.tasks[seq - 1].fixed_start = if cand_es <= min_es {
                    String::new()
                } else {
                    cal.work_offset_to_date(cand_es)
                        .format("%Y-%m-%d")
                        .to_string()
                };
                let trial_sc = compute_schedule(project);
                if trial_sc.total_work_days > horizon {
                    continue;
                }
                let (_, _, obj) = get_metric(&trial_sc);
                if obj + 1e-4 < best_obj {
                    best_obj = obj;
                    best_fixed_for_task = project.tasks[seq - 1].fixed_start.clone();
                    task_improved = true;
                }
            }

            project.tasks[seq - 1].fixed_start = best_fixed_for_task;
            if task_improved {
                improved_in_pass = true;
            }
        }
        if !improved_in_pass {
            break;
        }
    }

    let after_sched = compute_schedule(project);
    let (after_peak, after_over_cnt, _) = get_metric(&after_sched);

    let mut shifted_tasks = Vec::new();
    let mut explainable_log = Vec::new();
    for (bt, at) in base_sched.tasks.iter().zip(after_sched.tasks.iter()) {
        if !bt.is_summary && bt.es != at.es {
            let delta = at.es - bt.es;
            let reason = format!(
                "[#{}] {}（{}）：原 {} → 新 {}（利用原总时差 TF={}d 向后错峰 {:+}d，剩余 TF={}d，总工期零延误）",
                bt.seq,
                bt.name,
                if bt.role.is_empty() { "综合岗" } else { &bt.role },
                bt.start_date,
                at.start_date,
                bt.tf,
                delta,
                at.tf
            );
            explainable_log.push(reason.clone());
            shifted_tasks.push(json!({
                "seq": bt.seq,
                "name": bt.name,
                "role": bt.role,
                "orig_tf": bt.tf,
                "remaining_tf": at.tf,
                "before_start": bt.start_date,
                "after_start": at.start_date,
                "shift_work_days": delta,
                "reason": reason,
            }));
        }
    }

    // Mode ① Enhancement: Compute exact《人力缺口协调清单》for any role still exceeding cap due to TF=0 critical tasks
    let mut shortage_gaps = Vec::new();
    let h_after = after_sched.total_work_days.max(1) as usize;
    for rw in &after_sched.role_workloads.roles {
        if rw.redline_cap_fte > 0.0 && rw.over_cap_days > 0 {
            if active_cat.starts_with("role:") && active_cat.strip_prefix("role:") != Some(rw.role.as_str()) {
                continue;
            }
            let mut daily = vec![0.0_f64; h_after];
            for t in &after_sched.tasks {
                if !t.is_summary && !t.milestone && t.duration > 0 && t.role == rw.role {
                    let fte = t.effective_registered_fte();
                    let s = (t.es.max(0) as usize).min(h_after);
                    let e = (t.ef.max(0) as usize).min(h_after).max(s);
                    for slot in &mut daily[s..e] {
                        *slot += fte;
                    }
                }
            }
            let mut d = 0usize;
            while d < h_after {
                if daily[d] > rw.redline_cap_fte + 1e-6 {
                    let gs = d;
                    let mut peak_in_win = daily[d];
                    let mut excess_pd = 0.0_f64;
                    while d < h_after && daily[d] > rw.redline_cap_fte + 1e-6 {
                        peak_in_win = peak_in_win.max(daily[d]);
                        excess_pd += daily[d] - rw.redline_cap_fte;
                        d += 1;
                    }
                    let ge = d - 1;
                    let s_iso = cal.work_offset_to_date(gs as i32).format("%Y-%m-%d").to_string();
                    let e_iso = cal.work_offset_to_date(ge as i32).format("%Y-%m-%d").to_string();
                    let gap_fte = ((peak_in_win - rw.redline_cap_fte) * 100.0).round() / 100.0;
                    let ex_pd = (excess_pd * 100.0).round() / 100.0;
                    let gap_msg = format!(
                        "⚠ 人力缺口协调清单：{} ~ {} 期间【{}】峰值需 {} 人 > 现有上限 {} 人，刚性缺口 +{} 人（累计缺口 {} 人天）；因并行任务位于关键路径(TF=0)，保死线模式下无法继续平移，建议协调借调/外包或切换「锁人数·硬上限自动排队顺延」计算真实交付日",
                        s_iso,
                        e_iso,
                        rw.role,
                        fmt_g(peak_in_win),
                        fmt_g(rw.redline_cap_fte),
                        fmt_g(gap_fte),
                        fmt_g(ex_pd)
                    );
                    explainable_log.push(gap_msg.clone());
                    shortage_gaps.push(json!({
                        "role": rw.role,
                        "start_date": s_iso,
                        "end_date": e_iso,
                        "peak_fte": peak_in_win,
                        "cap_fte": rw.redline_cap_fte,
                        "shortage_fte": gap_fte,
                        "shortage_person_days": ex_pd,
                        "advice": gap_msg,
                    }));
                } else {
                    d += 1;
                }
            }
        }
    }

    let reduction = ((before_peak - after_peak) * 10.0).round() / 10.0;
    let reduction_pct = if before_peak > 1e-6 {
        (((before_peak - after_peak) / before_peak) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    json!({
        "mode": "zero_delay_slack",
        "target_category": active_cat,
        "before_peak": before_peak,
        "after_peak": after_peak,
        "peak_reduction": reduction,
        "peak_reduction_pct": reduction_pct,
        "before_over_redline_months": before_over_cnt,
        "after_over_redline_months": after_over_cnt,
        "total_work_days": after_sched.total_work_days,
        "total_calendar_days": after_sched.total_calendar_days,
        "duration_unchanged": after_sched.total_work_days == base_sched.total_work_days,
        "shifted_count": shifted_tasks.len(),
        "shifted_tasks": shifted_tasks,
        "shortage_gaps": shortage_gaps,
        "explainable_log": explainable_log,
    })
}

/// Mode ② (v3.0 Core): Hard Manpower Cap Resource-Constrained Auto-Queueing (`锁人数 · 硬人力上限自动排队顺延`).
/// Strictly enforces per-role / per-assignee FTE ceilings (`capacity_redlines["role:<name>"]` or `1.0` for individual names),
/// queueing colliding parallel tasks (even when `TF == 0` on the critical path) to compute the true earliest deliverable finish date!
pub fn level_manpower_hard_cap_queue(
    project: &mut ScheduleProject,
    target_category: &str,
    explicit_cap: Option<f64>,
) -> Value {
    let mut active_cat = target_category.trim().to_string();
    if active_cat.is_empty() || active_cat == "auto" {
        active_cat = "roles".to_string();
    }
    if let Some(cap_val) = explicit_cap.filter(|&x| x > 0.0) {
        if active_cat.starts_with("role:") {
            project
                .meta
                .capacity_redlines
                .insert(active_cat.clone(), cap_val);
        }
    }

    let base_sched = compute_schedule(project);
    let base_dt = parse_date(&base_sched.meta.start_date, None);
    let mut cal = EngineeringCalendar::new(
        base_dt,
        project.meta.workweek_days,
        &project.meta.holidays,
    );

    // Build active hard caps map `role -> cap_fte`
    let mut role_caps: HashMap<String, f64> = HashMap::new();
    if let Some(r_name) = active_cat.strip_prefix("role:") {
        let cur_pk = base_sched
            .role_workloads
            .roles
            .iter()
            .find(|r| r.role == r_name)
            .map(|r| r.peak_concurrent_fte)
            .unwrap_or(1.0);
        let cap = explicit_cap
            .filter(|&x| x > 0.0)
            .or_else(|| project.meta.capacity_redlines.get(&active_cat).copied())
            .or_else(|| {
                if crate::domain_profiles::looks_like_individual_person(r_name) {
                    Some(1.0)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| (cur_pk - 1.0).max(1.0));
        project
            .meta
            .capacity_redlines
            .insert(active_cat.clone(), cap);
        role_caps.insert(r_name.to_string(), cap);
    } else {
        for rw in &base_sched.role_workloads.roles {
            if rw.redline_cap_fte > 0.0 {
                role_caps.insert(rw.role.clone(), rw.redline_cap_fte);
            }
        }
        if role_caps.is_empty() {
            if let Some(top_rw) = base_sched
                .role_workloads
                .roles
                .iter()
                .max_by(|a, b| {
                    a.peak_concurrent_fte
                        .partial_cmp(&b.peak_concurrent_fte)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            {
                let cap = explicit_cap
                    .filter(|&x| x > 0.0)
                    .unwrap_or_else(|| (top_rw.peak_concurrent_fte - 1.0).max(1.0));
                project
                    .meta
                    .capacity_redlines
                    .insert(format!("role:{}", top_rw.role), cap);
                role_caps.insert(top_rw.role.clone(), cap);
            }
        }
    }

    let metric_for = |sc: &ComputedSchedule, caps: &HashMap<String, f64>| -> (f64, usize) {
        let mut max_pk = 0.0_f64;
        let mut over_days = 0usize;
        for rw in &sc.role_workloads.roles {
            if let Some(&c) = caps.get(&rw.role) {
                max_pk = max_pk.max(rw.peak_concurrent_fte);
                if rw.peak_concurrent_fte > c + 1e-6 {
                    over_days += rw.over_cap_days.max(1);
                }
            }
        }
        (max_pk, over_days)
    };
    let (before_peak, before_over_days) = metric_for(&base_sched, &role_caps);

    // Resolve leaf-to-leaf precedence DAG so topological RCPSP respects summary-inherited links too
    let n = base_sched.tasks.len();
    let mut is_sum = vec![false; n + 1];
    let mut children_of: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut parent_of: HashMap<usize, usize> = HashMap::new();
    let mut stack_p: Vec<(usize, usize)> = Vec::new();
    for t in &base_sched.tasks {
        is_sum[t.seq] = t.is_summary;
        while let Some(&(pl, _)) = stack_p.last() {
            if pl >= t.level {
                stack_p.pop();
            } else {
                break;
            }
        }
        let p = stack_p.last().map(|x| x.1).unwrap_or(0);
        parent_of.insert(t.seq, p);
        if p > 0 {
            children_of.entry(p).or_default().push(t.seq);
        }
        stack_p.push((t.level, t.seq));
    }
    let first_leaf = |mut sq: usize, ch: &HashMap<usize, Vec<usize>>| -> usize {
        while let Some(v) = ch.get(&sq).filter(|v| !v.is_empty()) {
            sq = v[0];
        }
        sq
    };
    let last_leaf = |mut sq: usize, ch: &HashMap<usize, Vec<usize>>| -> usize {
        while let Some(v) = ch.get(&sq).filter(|v| !v.is_empty()) {
            sq = *v.last().unwrap();
        }
        sq
    };

    let mut leaf_preds: HashMap<usize, Vec<PredecessorLink>> = HashMap::new();
    for ct in &base_sched.tasks {
        if ct.is_summary {
            continue;
        }
        let mut lks = Vec::new();
        for lk in &ct.links {
            let mapped = if is_sum[lk.target_seq] {
                if lk.rel == "SS" || lk.rel == "SF" {
                    first_leaf(lk.target_seq, &children_of)
                } else {
                    last_leaf(lk.target_seq, &children_of)
                }
            } else {
                lk.target_seq
            };
            if mapped > 0 && mapped != ct.seq {
                lks.push(PredecessorLink {
                    target_seq: mapped,
                    rel: lk.rel.clone(),
                    lag: lk.lag,
                });
            }
        }
        let mut anc = *parent_of.get(&ct.seq).unwrap_or(&0);
        while anc > 0 {
            for lk in &base_sched.tasks[anc - 1].links {
                let mapped = if is_sum[lk.target_seq] {
                    if lk.rel == "SS" || lk.rel == "SF" {
                        first_leaf(lk.target_seq, &children_of)
                    } else {
                        last_leaf(lk.target_seq, &children_of)
                    }
                } else {
                    lk.target_seq
                };
                if mapped > 0 && mapped != ct.seq {
                    lks.push(PredecessorLink {
                        target_seq: mapped,
                        rel: lk.rel.clone(),
                        lag: lk.lag,
                    });
                }
            }
            anc = *parent_of.get(&anc).unwrap_or(&0);
        }
        leaf_preds.insert(ct.seq, lks);
    }

    // Serial Schedule Generation Scheme (SSGS) with topological readiness & priority (ES, TF, LS, seq)
    let leaf_seqs: Vec<usize> = base_sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary)
        .map(|t| t.seq)
        .collect();
    let max_sim_days = (base_sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary)
        .map(|t| t.duration.max(1) as usize)
        .sum::<usize>()
        + (base_sched.total_work_days.max(30) as usize)
        + 120)
        .max(365);
    cal.ensure_horizon(max_sim_days + 30);

    let mut usage: HashMap<String, Vec<f64>> = role_caps
        .keys()
        .map(|r| (r.clone(), vec![0.0_f64; max_sim_days]))
        .collect();
    let mut scheduled_es: HashMap<usize, i32> = HashMap::new();
    let mut scheduled_ef: HashMap<usize, i32> = HashMap::new();
    let mut indivisible_notes: Vec<String> = Vec::new();

    let mut remaining: BTreeSet<usize> = leaf_seqs.iter().copied().collect();
    while !remaining.is_empty() {
        let mut ready: Vec<usize> = remaining
            .iter()
            .copied()
            .filter(|&sq| {
                leaf_preds
                    .get(&sq)
                    .map(|ps| ps.iter().all(|p| !remaining.contains(&p.target_seq)))
                    .unwrap_or(true)
            })
            .collect();
        if ready.is_empty() {
            // Fallback in case of user-authored cyclic link
            ready.push(*remaining.iter().next().unwrap());
        }
        ready.sort_by_key(|&sq| {
            let ct = &base_sched.tasks[sq - 1];
            (ct.es, ct.tf, ct.ls, sq)
        });
        let sq = ready[0];
        remaining.remove(&sq);

        let ct = &base_sched.tasks[sq - 1];
        let dur = if ct.milestone { 0 } else { ct.duration.max(0) };
        let mut dep_es = 0i32;
        let raw_fixed = project.tasks[sq - 1].fixed_start.trim();
        if !raw_fixed.is_empty() {
            let f_dt = parse_date(raw_fixed, Some(base_dt));
            dep_es = cal.date_to_work_offset(f_dt).max(0);
        }
        if let Some(ps) = leaf_preds.get(&sq) {
            for lk in ps {
                let p_es = *scheduled_es.get(&lk.target_seq).unwrap_or(&0);
                let p_ef = *scheduled_ef.get(&lk.target_seq).unwrap_or(&0);
                let req = match lk.rel.as_str() {
                    "SS" => p_es + lk.lag,
                    "FF" => p_ef + lk.lag - dur,
                    "SF" => p_es + lk.lag - dur,
                    _ => p_ef + lk.lag,
                };
                if req > dep_es {
                    dep_es = req;
                }
            }
        }

        let mut chosen_es = dep_es;
        if dur > 0 {
            if let Some(&cap) = role_caps.get(&ct.role) {
                let t_fte = ct.effective_registered_fte();
                if t_fte > 0.0 {
                    let eff_cap = if t_fte > cap + 1e-6 {
                        indivisible_notes.push(format!(
                            "提示：单任务 [#{}]「{}」自身投入 {} 人 > 设定上限 {} 人（已禁止其他同岗任务与其并行，若需严格 ≤{} 人请将该任务投入人数调至 ≤{} 人）",
                            ct.seq,
                            ct.name,
                            fmt_g(t_fte),
                            fmt_g(cap),
                            fmt_g(cap),
                            fmt_g(cap)
                        ));
                        t_fte
                    } else {
                        cap
                    };
                    let u_arr = usage.get_mut(&ct.role).unwrap();
                    let dur_u = dur as usize;
                    let mut cand = (dep_es.max(0)) as usize;
                    while cand + dur_u < max_sim_days {
                        if u_arr[cand..cand + dur_u]
                            .iter()
                            .all(|&u| u + t_fte <= eff_cap + 1e-6)
                        {
                            break;
                        }
                        cand += 1;
                    }
                    for slot in &mut u_arr[cand..(cand + dur_u).min(max_sim_days)] {
                        *slot += t_fte;
                    }
                    chosen_es = cand as i32;
                }
            }
        }

        if chosen_es > ct.es {
            project.tasks[sq - 1].fixed_start = cal
                .work_offset_to_date(chosen_es)
                .format("%Y-%m-%d")
                .to_string();
        }
        scheduled_es.insert(sq, chosen_es);
        scheduled_ef.insert(sq, chosen_es + dur);
    }

    let after_sched = compute_schedule(project);
    let (after_peak, after_over_days) = metric_for(&after_sched, &role_caps);
    let added_work_days = (after_sched.total_work_days - base_sched.total_work_days).max(0);
    let added_cal_days = (after_sched.total_calendar_days - base_sched.total_calendar_days).max(0);

    let cap_desc = role_caps
        .iter()
        .map(|(r, c)| format!("{}≤{}人", r, fmt_g(*c)))
        .collect::<Vec<_>>()
        .join("、");
    let mut explainable_log = vec![format!(
        "📌 硬人力上限排期结论：原计划完工日 {}（峰值并发 {} 人） → 按硬上限（{}）自动排队顺延后，真实最快可交付完工日为 {}（顺延 +{} 工作日 / +{} 日历天），并发峰值降至 {} 人（超载天数 {} 天）",
        base_sched.end_date,
        fmt_g(before_peak),
        cap_desc,
        after_sched.end_date,
        added_work_days,
        added_cal_days,
        fmt_g(after_peak),
        after_over_days
    )];
    explainable_log.extend(indivisible_notes);

    let mut shifted_tasks = Vec::new();
    for (bt, at) in base_sched.tasks.iter().zip(after_sched.tasks.iter()) {
        if !bt.is_summary && bt.es != at.es {
            let delta = at.es - bt.es;
            let reason = format!(
                "[#{}] {}（{} · {}人）：原 {} → 排队顺延至 {}（等待同岗前序任务释放人力，推迟 {:+} 个工作日）",
                bt.seq,
                bt.name,
                if bt.role.is_empty() { "综合岗" } else { &bt.role },
                fmt_g(bt.effective_registered_fte()),
                bt.start_date,
                at.start_date,
                delta
            );
            explainable_log.push(reason.clone());
            shifted_tasks.push(json!({
                "seq": bt.seq,
                "name": bt.name,
                "role": bt.role,
                "fte": bt.effective_registered_fte(),
                "before_start": bt.start_date,
                "after_start": at.start_date,
                "shift_work_days": delta,
                "reason": reason,
            }));
        }
    }

    json!({
        "mode": "hard_cap_queue",
        "target_category": active_cat,
        "before_peak": before_peak,
        "after_peak": after_peak,
        "before_over_days": before_over_days,
        "after_over_days": after_over_days,
        "before_end_date": base_sched.end_date,
        "after_end_date": after_sched.end_date,
        "before_work_days": base_sched.total_work_days,
        "after_work_days": after_sched.total_work_days,
        "added_work_days": added_work_days,
        "before_calendar_days": base_sched.total_calendar_days,
        "after_calendar_days": after_sched.total_calendar_days,
        "added_calendar_days": added_cal_days,
        "shifted_count": shifted_tasks.len(),
        "shifted_tasks": shifted_tasks,
        "explainable_log": explainable_log,
    })
}

/// Feature A: Straighten the Frontline (`一键拉直前锋线`) at `status_date`.
/// Uncompleted leaf tasks behind or crossing `status_date` have their remaining duration
/// (`ceil(duration * (1 - progress_pct/100))`) rescheduled starting from `status_date`,
/// propagating downstream impacts across all successor chains.
pub fn straighten_frontline(project: &mut ScheduleProject, status_date: &str) -> Value {
    let before = compute_schedule(project);
    let base_dt = parse_date(&before.meta.start_date, None);
    let st_str = if status_date.trim().is_empty() {
        if !project.meta.status_date.trim().is_empty() {
            project.meta.status_date.trim().to_string()
        } else {
            let mid = (before.total_work_days / 2).max(1);
            let mut tmp_cal =
                EngineeringCalendar::new(base_dt, before.meta.workweek_days, &before.meta.holidays);
            tmp_cal
                .work_offset_to_date(mid)
                .format("%Y-%m-%d")
                .to_string()
        }
    } else {
        status_date.trim().to_string()
    };
    project.meta.status_date = st_str.clone();

    let mut cal =
        EngineeringCalendar::new(base_dt, before.meta.workweek_days, &before.meta.holidays);
    let st_dt = parse_date(&st_str, Some(base_dt));
    let st_off = cal.date_to_work_offset(st_dt).max(1);

    let mut adjusted = Vec::new();
    for ct in &before.tasks {
        if ct.is_summary || ct.milestone {
            continue;
        }
        let pct = ct.progress_pct.clamp(0.0, 100.0);
        if pct >= 100.0 {
            continue;
        }
        if ct.es < st_off || pct > 0.0 {
            let rem_dur = ((ct.duration as f64) * (1.0 - pct / 100.0)).ceil() as i32;
            let new_dur = rem_dur.max(1);
            if let Some(raw) = project.tasks.get_mut(ct.seq - 1) {
                if ct.es < st_off {
                    raw.fixed_start = st_str.clone();
                }
                raw.duration = new_dur;
                raw.progress_pct = 0.0;
                adjusted.push(json!({
                    "seq": ct.seq,
                    "name": ct.name,
                    "prev_duration": ct.duration,
                    "prev_progress_pct": pct,
                    "remaining_duration": new_dur,
                }));
            }
        }
    }

    let after = compute_schedule(project);
    let before_end = parse_date(&before.end_date, Some(base_dt));
    let after_end = parse_date(&after.end_date, Some(base_dt));
    let delay_days = (after_end - before_end).num_days();

    json!({
        "status_date": st_str,
        "before_end_date": before.end_date,
        "after_end_date": after.end_date,
        "before_total_calendar_days": before.total_calendar_days,
        "after_total_calendar_days": after.total_calendar_days,
        "delay_calendar_days": delay_days,
        "critical_path_changed": before.critical_leaf_seqs != after.critical_leaf_seqs,
        "adjusted_count": adjusted.len(),
        "adjusted_tasks": adjusted,
    })
}

/// Feature E: Back-schedule (`以终为始 · 按目标竣工死线一键倒排开工日期`) keeping task durations
/// and topological links intact while respecting project workweek & holiday calendars.
pub fn back_schedule_to_target_end(
    project: &mut ScheduleProject,
    target_end_date: &str,
) -> ComputedSchedule {
    let cur_sched = compute_schedule(project);
    let old_base = parse_date(&project.meta.start_date, None);
    let target_end = parse_date(target_end_date, Some(old_base));

    let fixed_deltas: Vec<Option<i64>> = project
        .tasks
        .iter()
        .map(|t| {
            if t.fixed_start.trim().is_empty() {
                None
            } else {
                Some((parse_date(&t.fixed_start, Some(old_base)) - old_base).num_days())
            }
        })
        .collect();

    let apply_start = |proj: &mut ScheduleProject, cand_start: NaiveDate| {
        proj.meta.start_date = cand_start.format("%Y-%m-%d").to_string();
        for (i, delta) in fixed_deltas.iter().enumerate() {
            if let Some(d) = delta {
                proj.tasks[i].fixed_start = (cand_start + Duration::days(*d))
                    .format("%Y-%m-%d")
                    .to_string();
            }
        }
    };

    let span_bound = (cur_sched.total_calendar_days.max(cur_sched.total_work_days) as i64) * 3 + 30;
    let mut lo = -span_bound;
    let mut hi = 0i64;
    let mut trial = project.clone();

    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        let cand = target_end + Duration::days(mid);
        apply_start(&mut trial, cand);
        let sc = compute_schedule(&trial);
        let end_dt = parse_date(&sc.end_date, Some(cand));
        if end_dt <= target_end {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }

    let chosen_start = target_end + Duration::days(lo);
    apply_start(project, chosen_start);
    let exact_limit = ((target_end - chosen_start).num_days() as i32 + 1).max(1);
    project.meta.contract_limit_days = exact_limit;
    compute_schedule(project)
}

/// Feature C: Extract Weekly / Monthly Period Sub-Schedule (`周计划 / 月计划一键截取`).
pub fn extract_period_schedule(
    sched: &ComputedSchedule,
    period_start: &str,
    period_end: &str,
) -> Value {
    let base_dt = parse_date(&sched.meta.start_date, None);
    let mut p1 = parse_date(period_start, Some(base_dt));
    let mut p2 = parse_date(period_end, Some(p1));
    if p2 < p1 {
        std::mem::swap(&mut p1, &mut p2);
    }
    let cal = EngineeringCalendar::new(base_dt, sched.meta.workweek_days, &sched.meta.holidays);
    let mut items = Vec::new();
    let mut peak_workers = 0i32;

    for t in &sched.tasks {
        if t.is_summary {
            continue;
        }
        let ts = parse_date(&t.start_date, Some(base_dt));
        let te = parse_date(&t.end_date, Some(ts));
        if te < p1 || ts > p2 {
            continue;
        }
        let ov_start = ts.max(p1);
        let ov_end = te.min(p2);
        let mut active_days = 0i32;
        let mut cur = ov_start;
        while cur <= ov_end {
            if cal.is_working_day(cur) {
                active_days += 1;
            }
            cur += Duration::days(1);
        }
        if t.milestone {
            active_days = 0;
        }
        let share = if t.duration > 0 {
            ((active_days as f64) / (t.duration as f64)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let period_qty = if t.numeric_qty > 0.0 {
            format!("{}{}", fmt_g(t.numeric_qty * share), t.unit)
        } else {
            t.quantity.clone()
        };
        peak_workers = peak_workers.max(t.workers_per_shift);
        items.push(json!({
            "seq": t.seq,
            "wbs": t.wbs,
            "name": t.name,
            "period_start": ov_start.format("%Y-%m-%d").to_string(),
            "period_end": ov_end.format("%Y-%m-%d").to_string(),
            "period_work_days": active_days,
            "period_share_pct": (share * 1000.0).round() / 10.0,
            "period_quantity": period_qty,
            "workers_per_shift": t.workers_per_shift,
            "is_critical": t.is_critical,
            "milestone": t.milestone,
        }));
    }

    json!({
        "period_start": p1.format("%Y-%m-%d").to_string(),
        "period_end": p2.format("%Y-%m-%d").to_string(),
        "period_calendar_days": (p2 - p1).num_days() + 1,
        "task_count": items.len(),
        "max_single_shift_workers_per_task": peak_workers,
        "tasks": items,
    })
}
