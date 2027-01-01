//! Core data models for OpenZebra construction schedules.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::util::py_round;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MasterBaselineAnchor {
    pub master_project_name: String,
    pub branch_wbs: String,
    pub branch_name: String,
    pub master_start_date: String,
    pub master_end_date: String,
    pub master_calendar_days: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HolidayRange {
    pub name: String,
    pub start_date: String,
    pub end_date: String,
    pub skip_work: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PredecessorLink {
    pub target_seq: usize,
    pub rel: String, // FS | SS | FF | SF
    pub lag: i32,    // working days (+/-)
}

impl PredecessorLink {
    pub fn format_code(&self) -> String {
        let rel_str = if self.rel == "FS" && self.lag == 0 {
            ""
        } else {
            self.rel.as_str()
        };
        if self.lag > 0 {
            format!("{}{}+{}", self.target_seq, rel_str, self.lag)
        } else if self.lag < 0 {
            format!("{}{}{}", self.target_seq, rel_str, self.lag)
        } else {
            format!("{}{}", self.target_seq, rel_str)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskResourceItem {
    #[serde(default)]
    pub category: String,
    pub name: String,
    pub unit: String,
    pub quantity: f64,
}

fn is_zero_f64(v: &f64) -> bool {
    *v <= 0.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScheduleTask {
    pub seq: usize,
    pub name: String,
    pub wbs: String,
    pub level: usize,
    pub duration: i32,
    pub quantity: String,
    pub numeric_qty: f64,
    pub unit: String,
    pub productivity: f64,
    pub auto_duration: bool,
    pub predecessors: String,
    pub fixed_start: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    pub workers_per_shift: i32,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub workers_fte: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub effort_person_days: f64,
    pub shifts: i32,
    pub equipment: String,
    pub progress_pct: f64,
    pub milestone: bool,
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<TaskResourceItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_start_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_end_m: Option<f64>,
}

impl ScheduleTask {
    /// Effective per-shift FTE supporting fractional part-time allocation (e.g. `0.5` FTE).
    pub fn effective_fte(&self) -> f64 {
        if self.workers_fte > 0.0 {
            self.workers_fte
        } else {
            self.workers_per_shift.max(0) as f64
        }
    }
}

impl Default for ScheduleTask {
    fn default() -> Self {
        Self {
            seq: 1,
            name: "工序 1".to_string(),
            wbs: String::new(),
            level: 1,
            duration: 5,
            quantity: String::new(),
            numeric_qty: 0.0,
            unit: String::new(),
            productivity: 0.0,
            auto_duration: false,
            predecessors: String::new(),
            fixed_start: String::new(),
            role: String::new(),
            workers_per_shift: 0,
            workers_fte: 0.0,
            effort_person_days: 0.0,
            shifts: 1,
            equipment: String::new(),
            progress_pct: 0.0,
            milestone: false,
            note: String::new(),
            resources: Vec::new(),
            station_start_m: None,
            station_end_m: None,
        }
    }
}

fn val_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string().trim().to_string(),
    }
}

fn val_f64(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn val_i64(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(py_round)),
        Some(Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .ok()
            .or_else(|| s.trim().parse::<f64>().ok().map(py_round)),
        Some(Value::Bool(b)) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

fn val_bool(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(s)) => {
            let t = s.trim().to_ascii_lowercase();
            !t.is_empty() && t != "false" && t != "0" && t != "no"
        }
        _ => default,
    }
}

impl ScheduleTask {
    pub fn from_json(raw: &Value, fallback_seq: usize) -> Self {
        let obj = raw.as_object();
        let get = |k: &str| obj.and_then(|m| m.get(k));

        let seq = val_i64(get("seq"))
            .filter(|&x| x > 0)
            .map(|x| x as usize)
            .unwrap_or(fallback_seq);

        let dur_opt = get("duration").or_else(|| get("dur"));
        let mut dur = match dur_opt {
            Some(v) if !v.is_null() => val_f64(Some(v))
                .map(|f| py_round(f).max(0) as i32)
                .unwrap_or(5),
            _ => 5,
        };
        let ms = val_bool(get("milestone"), false) || dur == 0;
        if ms {
            dur = 0;
        }
        let lvl = val_i64(get("level"))
            .filter(|&x| x > 0)
            .unwrap_or(1)
            .clamp(1, 6) as usize;
        let numeric_qty = val_f64(get("numeric_qty")).unwrap_or(0.0);
        let productivity = val_f64(get("productivity")).unwrap_or(0.0);
        let auto_duration = val_bool(get("auto_duration"), false);
        let raw_workers_f = val_f64(
            get("workers_fte")
                .or_else(|| get("fte"))
                .or_else(|| get("workers_per_shift"))
                .or_else(|| get("workers")),
        )
        .unwrap_or(0.0)
        .max(0.0);
        let wps = if raw_workers_f > 0.0 && raw_workers_f < 1.0 {
            1
        } else {
            py_round(raw_workers_f).max(0) as i32
        };
        let workers_fte = if raw_workers_f > 0.0 {
            (raw_workers_f * 100.0).round() / 100.0
        } else {
            0.0
        };
        let effort_person_days = val_f64(
            get("effort_person_days")
                .or_else(|| get("effort"))
                .or_else(|| get("man_days"))
                .or_else(|| get("person_days")),
        )
        .unwrap_or(0.0)
        .max(0.0);
        let shifts = val_i64(get("shifts"))
            .filter(|&x| x > 0)
            .unwrap_or(1)
            .clamp(1, 3) as i32;
        if !ms && dur_opt.is_none() && effort_person_days > 0.0 && raw_workers_f > 0.0 {
            dur = (effort_person_days / (raw_workers_f * shifts as f64))
                .ceil()
                .max(1.0) as i32;
        }
        let pct = val_f64(get("progress_pct"))
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);
        let raw_name = val_str(get("name"));
        let name = if raw_name.is_empty() {
            format!("任务 {}", seq)
        } else {
            raw_name
        };

        let mut resources = Vec::new();
        if let Some(Value::Array(arr)) = get("resources") {
            for item in arr {
                if let Some(rm) = item.as_object() {
                    let q = val_f64(rm.get("quantity").or_else(|| rm.get("qty"))).unwrap_or(0.0);
                    if q > 0.0 {
                        let rname = val_str(rm.get("name"));
                        let runit = val_str(rm.get("unit"));
                        let rcat = val_str(rm.get("category"));
                        resources.push(TaskResourceItem {
                            category: rcat,
                            name: if rname.is_empty() {
                                "工程量".to_string()
                            } else {
                                rname
                            },
                            unit: runit,
                            quantity: q,
                        });
                    }
                }
            }
        }

        let station_start_m = val_f64(get("station_start_m").or_else(|| get("stationStartM")));
        let station_end_m = val_f64(get("station_end_m").or_else(|| get("stationEndM")));

        Self {
            seq,
            name,
            wbs: val_str(get("wbs")),
            level: lvl,
            duration: dur,
            quantity: val_str(get("quantity")),
            numeric_qty,
            unit: val_str(get("unit")),
            productivity,
            auto_duration,
            predecessors: val_str(get("predecessors").or_else(|| get("pred"))),
            fixed_start: val_str(get("fixed_start").or_else(|| get("fixedStart"))),
            role: val_str(
                get("role")
                    .or_else(|| get("assignee"))
                    .or_else(|| get("owner"))
                    .or_else(|| get("owner_role"))
                    .or_else(|| get("team")),
            ),
            workers_per_shift: wps,
            workers_fte,
            effort_person_days,
            shifts,
            equipment: val_str(get("equipment")),
            progress_pct: pct,
            milestone: ms,
            note: val_str(get("note")),
            resources,
            station_start_m,
            station_end_m,
        }
    }
}

fn default_domain_str() -> String {
    "construction".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectMeta {
    #[serde(default = "default_domain_str")]
    pub domain: String,
    pub project_name: String,
    pub owner_unit: String,
    pub supervision_unit: String,
    pub builder_unit: String,
    pub drawing_no: String,
    pub author: String,
    pub reviewer: String,
    pub approver: String,
    pub start_date: String,
    pub contract_limit_days: i32,
    pub status_date: String,
    pub workweek_days: i32,
    pub holidays: Vec<HolidayRange>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unit_caps: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capacity_redlines: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_baseline: Option<MasterBaselineAnchor>,
}

impl Default for ProjectMeta {
    fn default() -> Self {
        Self {
            domain: "construction".to_string(),
            project_name: "新建工程施工总进度计划".to_string(),
            owner_unit: "建设单位".to_string(),
            supervision_unit: "监理单位".to_string(),
            builder_unit: "施工总承包单位".to_string(),
            drawing_no: "施组-进度-01".to_string(),
            author: "技术负责人".to_string(),
            reviewer: "项目总工".to_string(),
            approver: "项目经理".to_string(),
            start_date: "2027-03-01".to_string(),
            contract_limit_days: 0,
            status_date: String::new(),
            workweek_days: 7,
            holidays: Vec::new(),
            unit_caps: BTreeMap::new(),
            capacity_redlines: BTreeMap::new(),
            master_baseline: None,
        }
    }
}

impl ProjectMeta {
    pub fn for_domain(domain: &str) -> Self {
        let dom = crate::domain_profiles::normalize_domain(domain);
        let prof = crate::domain_profiles::get_domain_profile(dom);
        Self {
            domain: dom.to_string(),
            project_name: prof.default_project_name.to_string(),
            owner_unit: prof.owner_label.to_string(),
            supervision_unit: prof.supervision_label.to_string(),
            builder_unit: prof.builder_label.to_string(),
            drawing_no: prof.default_drawing_no.to_string(),
            author: prof.default_author.to_string(),
            reviewer: prof.default_reviewer.to_string(),
            approver: prof.default_approver.to_string(),
            start_date: "2027-03-01".to_string(),
            contract_limit_days: 0,
            status_date: String::new(),
            workweek_days: prof.default_workweek,
            holidays: Vec::new(),
            unit_caps: BTreeMap::new(),
            capacity_redlines: BTreeMap::new(),
            master_baseline: None,
        }
    }

    /// Apply a target domain and scrub any leftover construction-default boilerplate strings.
    pub fn apply_domain_override(&mut self, domain_hint: &str) {
        let trimmed = domain_hint.trim();
        if trimmed.is_empty() {
            return;
        }
        let dom = crate::domain_profiles::normalize_domain(trimmed);
        let old_dom = self.domain.clone();
        let prof = crate::domain_profiles::get_domain_profile(dom);
        self.domain = dom.to_string();
        if old_dom != dom {
            self.workweek_days = prof.default_workweek;
        }
        if dom != "construction" {
            if self.project_name.is_empty() || self.project_name == "新建工程施工总进度计划" {
                self.project_name = prof.default_project_name.to_string();
            }
            if self.owner_unit.is_empty() || self.owner_unit == "建设单位" {
                self.owner_unit = prof.owner_label.to_string();
            }
            if self.supervision_unit.is_empty() || self.supervision_unit == "监理单位" {
                self.supervision_unit = prof.supervision_label.to_string();
            }
            if self.builder_unit.is_empty() || self.builder_unit == "施工总承包单位" {
                self.builder_unit = prof.builder_label.to_string();
            }
            if self.drawing_no.is_empty() || self.drawing_no == "施组-进度-01" {
                self.drawing_no = prof.default_drawing_no.to_string();
            }
            if self.author.is_empty() || self.author == "技术负责人" || self.author == "技术部" {
                self.author = prof.default_author.to_string();
            }
            if self.reviewer.is_empty() || self.reviewer == "项目总工" {
                self.reviewer = prof.default_reviewer.to_string();
            }
            if self.approver.is_empty() || self.approver == "项目经理" {
                self.approver = prof.default_approver.to_string();
            }
        }
    }

    pub fn from_json(raw: &Value) -> Self {
        let obj = raw.as_object();
        let get = |k: &str| obj.and_then(|m| m.get(k));

        let mut holidays = Vec::new();
        if let Some(Value::Array(arr)) = get("holidays") {
            for h in arr {
                if let Some(hm) = h.as_object() {
                    let sd = val_str(hm.get("start_date"));
                    let ed = val_str(hm.get("end_date"));
                    if !sd.is_empty() && !ed.is_empty() {
                        let nm = val_str(hm.get("name"));
                        holidays.append(&mut vec![HolidayRange {
                            name: if nm.is_empty() {
                                "停工期".to_string()
                            } else {
                                nm
                            },
                            start_date: sd,
                            end_date: ed,
                            skip_work: val_bool(hm.get("skip_work"), true),
                        }]);
                    }
                }
            }
        }

        let str_or = |v: Option<&Value>, def: &str| -> String {
            match v {
                None | Some(Value::Null) => def.to_string(),
                Some(x) => val_str(Some(x)),
            }
        };

        let sd_raw = str_or(get("start_date").or_else(|| get("projStart")), "2027-03-01");
        let start_date = if sd_raw.is_empty() {
            "2027-03-01".to_string()
        } else {
            sd_raw
        };

        let mut unit_caps = BTreeMap::new();
        if let Some(Value::Object(m)) = get("unit_caps") {
            for (k, v) in m {
                if let Some(fv) = val_f64(Some(v)).filter(|&x| x > 0.0) {
                    unit_caps.insert(k.trim().to_string(), fv);
                }
            }
        }
        let mut capacity_redlines = BTreeMap::new();
        if let Some(Value::Object(m)) = get("capacity_redlines") {
            for (k, v) in m {
                if let Some(fv) = val_f64(Some(v)).filter(|&x| x > 0.0) {
                    capacity_redlines.insert(k.trim().to_string(), fv);
                }
            }
        }
        if let Some(Value::Object(m)) = get("role_caps") {
            for (k, v) in m {
                if let Some(fv) = val_f64(Some(v)).filter(|&x| x > 0.0) {
                    let rk = if k.trim().starts_with("role:") {
                        k.trim().to_string()
                    } else {
                        format!("role:{}", k.trim())
                    };
                    capacity_redlines.insert(rk, fv);
                }
            }
        }
        let master_baseline = get("master_baseline").and_then(|v| {
            let bm = v.as_object()?;
            let ms = val_str(bm.get("master_start_date"));
            let me = val_str(bm.get("master_end_date"));
            if ms.is_empty() && me.is_empty() {
                return None;
            }
            Some(MasterBaselineAnchor {
                master_project_name: val_str(bm.get("master_project_name")),
                branch_wbs: val_str(bm.get("branch_wbs")),
                branch_name: val_str(bm.get("branch_name")),
                master_start_date: ms,
                master_end_date: me,
                master_calendar_days: val_i64(bm.get("master_calendar_days")).unwrap_or(0) as i32,
            })
        });

        let domain = crate::domain_profiles::normalize_domain(&val_str(get("domain"))).to_string();
        let prof = crate::domain_profiles::get_domain_profile(&domain);
        let def_ww = prof.default_workweek as i64;

        let mut meta = Self {
            domain: domain.clone(),
            project_name: str_or(
                get("project_name").or_else(|| get("projName")),
                prof.default_project_name,
            ),
            owner_unit: str_or(get("owner_unit").or_else(|| get("ownerUnit")), ""),
            supervision_unit: str_or(get("supervision_unit"), ""),
            builder_unit: str_or(get("builder_unit").or_else(|| get("builderUnit")), ""),
            drawing_no: str_or(get("drawing_no"), prof.default_drawing_no),
            author: str_or(get("author"), prof.default_author),
            reviewer: str_or(get("reviewer"), prof.default_reviewer),
            approver: str_or(get("approver"), prof.default_approver),
            start_date,
            contract_limit_days: val_i64(get("contract_limit_days")).unwrap_or(0).max(0) as i32,
            status_date: str_or(get("status_date"), ""),
            workweek_days: val_i64(get("workweek_days"))
                .filter(|&x| x > 0)
                .unwrap_or(def_ww)
                .clamp(5, 7) as i32,
            holidays,
            unit_caps,
            capacity_redlines,
            master_baseline,
        };
        if domain != "construction" {
            meta.apply_domain_override(&domain);
        }
        meta
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScheduleProject {
    pub meta: ProjectMeta,
    pub tasks: Vec<ScheduleTask>,
}

impl ScheduleProject {
    pub fn to_json_value(&self) -> Value {
        json!({
            "schema": "open-zebra/v1",
            "meta": self.meta,
            "tasks": self.tasks,
        })
    }

    pub fn from_json(raw: &Value) -> Self {
        let meta_val = raw.get("meta").filter(|v| v.is_object()).unwrap_or(raw);
        let meta = ProjectMeta::from_json(meta_val);
        let mut tasks = Vec::new();
        if let Some(Value::Array(arr)) = raw.get("tasks") {
            for (i, item) in arr.iter().enumerate() {
                if item.is_object() {
                    tasks.push(ScheduleTask::from_json(item, i + 1));
                }
            }
        }
        for (idx, task) in tasks.iter_mut().enumerate() {
            task.seq = idx + 1;
        }
        Self { meta, tasks }
    }
}
