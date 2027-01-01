//! Pure-Rust Excel (`.xlsx`/`.csv`/`.tsv`), MS Project (`.mpp`/`.xml`), `.pdf`, and `.gzp` importers & exporters.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{anyhow, bail, Result};
use chrono::{Duration, NaiveDate};
use encoding_rs::GB18030;
use flate2::read::{GzDecoder, ZlibDecoder};
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::Reader;
use regex::Regex;
use rusqlite::Connection;
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::cpm::{normalize_predecessor_expr, ComputedSchedule};
use crate::models::{ProjectMeta, ScheduleProject, ScheduleTask};
use crate::mpp_reader::import_msproject_mpp;
use crate::templates_lib::auto_link_bare_tasks;
use crate::util::{char_count, fmt_g, parse_date, py_round, slice_chars, xml_escape};
use crate::xer_reader::import_primavera_xer;

const XLSX_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const MSP_NS: &str = "http://schemas.microsoft.com/project";

fn col_letters_to_idx(letters: &str) -> usize {
    let mut idx = 0usize;
    for ch in letters.chars() {
        let up = ch.to_ascii_uppercase();
        if up.is_ascii_uppercase() {
            idx = idx * 26 + ((up as u8 - b'A') as usize + 1);
        }
    }
    idx.saturating_sub(1)
}

fn idx_to_col_letters(idx0: usize) -> String {
    let mut n = idx0 + 1;
    let mut out = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        n = (n - 1) / 26;
        out.push((b'A' + rem as u8) as char);
    }
    out.into_iter().rev().collect()
}

fn excel_serial_to_iso(val_str: &str) -> String {
    let Ok(num) = val_str.trim().parse::<f64>() else {
        return String::new();
    };
    if (35000.0..=65000.0).contains(&num) {
        let base = NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
        let dt = base + Duration::days(py_round(num));
        return dt.format("%Y-%m-%d").to_string();
    }
    String::new()
}

fn clean_float_str(val_str: &str) -> String {
    let s = val_str.trim();
    if s.is_empty() {
        return String::new();
    }
    static RE_FLT: OnceLock<Regex> = OnceLock::new();
    let re = RE_FLT.get_or_init(|| Regex::new(r"^[+-]?\d+\.\d+$").unwrap());
    if re.is_match(s) {
        if let Ok(f) = s.parse::<f64>() {
            let rounded = (f * 10000.0).round() / 10000.0;
            if (f - rounded).abs() < 1e-7 {
                return fmt_g(rounded);
            }
        }
    }
    s.to_string()
}

fn local_tag_name(raw_name: &[u8]) -> &[u8] {
    match raw_name.iter().rposition(|&b| b == b':') {
        Some(pos) => &raw_name[pos + 1..],
        None => raw_name,
    }
}

fn attr_val(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if local_tag_name(a.key.as_ref()) == key {
            if let Ok(v) = a.unescape_value() {
                return Some(v.into_owned());
            }
        }
    }
    None
}

fn resolve_xml_ref(r: &BytesRef<'_>) -> Option<char> {
    if let Ok(Some(ch)) = r.resolve_char_ref() {
        return Some(ch);
    }
    match r.decode().ok().as_deref() {
        Some("amp") => Some('&'),
        Some("lt") => Some('<'),
        Some("gt") => Some('>'),
        Some("quot") => Some('"'),
        Some("apos") => Some('\''),
        _ => None,
    }
}

fn parse_shared_strings(xml_bytes: &[u8]) -> Vec<String> {
    let mut reader = Reader::from_reader(xml_bytes);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut cur_si = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match local_tag_name(e.name().as_ref()) {
                b"si" => {
                    in_si = true;
                    cur_si.clear();
                }
                b"t" if in_si => {
                    in_t = true;
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_si && in_t => {
                if let Ok(txt) = e.xml_content() {
                    cur_si.push_str(&txt);
                }
            }
            Ok(Event::GeneralRef(r)) if in_si && in_t => {
                if let Some(ch) = resolve_xml_ref(&r) {
                    cur_si.push(ch);
                }
            }
            Ok(Event::End(ref e)) => match local_tag_name(e.name().as_ref()) {
                b"t" => in_t = false,
                b"si" => {
                    in_si = false;
                    out.push(cur_si.clone());
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

pub type RichSheetData = (
    Vec<Vec<String>>,
    Vec<Vec<String>>,
    Vec<usize>,
    HashSet<usize>,
);

fn parse_worksheet_xml(xml_bytes: &[u8], shared_strings: &[String]) -> RichSheetData {
    let mut reader = Reader::from_reader(xml_bytes);
    let mut buf = Vec::new();

    let mut hidden_cols: HashSet<usize> = HashSet::new();
    let mut rows_out: Vec<Vec<String>> = Vec::new();
    let mut formulas_out: Vec<Vec<String>> = Vec::new();
    let mut excel_rows_out: Vec<usize> = Vec::new();

    let mut row_fallback = 0usize;
    let mut cur_r_num = 0usize;
    let mut cells_map: HashMap<usize, String> = HashMap::new();
    let mut forms_map: HashMap<usize, String> = HashMap::new();
    let mut max_col: isize = -1;

    let mut in_c = false;
    let mut cur_col_idx = 0usize;
    let mut cur_c_type = String::new();
    let mut in_f = false;
    let mut in_v = false;
    let mut in_is_t = false;
    let mut in_is = false;
    let mut cur_f_txt = String::new();
    let mut cur_v_txt = String::new();
    let mut cur_is_txt = String::new();

    let handle_col_tag = |e: &BytesStart<'_>, hidden: &mut HashSet<usize>| {
        if let Some(h) = attr_val(e, b"hidden") {
            if matches!(h.as_str(), "1" | "true" | "True") {
                let c_min = attr_val(e, b"min")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                let c_max = attr_val(e, b"max")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(c_min);
                if c_min >= 1 {
                    for c1 in c_min..=c_max.max(c_min) {
                        hidden.insert(c1 - 1);
                    }
                }
            }
        }
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => {
                if local_tag_name(e.name().as_ref()) == b"col" {
                    handle_col_tag(e, &mut hidden_cols);
                }
            }
            Ok(Event::Start(ref e)) => match local_tag_name(e.name().as_ref()) {
                b"col" => handle_col_tag(e, &mut hidden_cols),
                b"row" => {
                    row_fallback += 1;
                    cur_r_num = attr_val(e, b"r")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(row_fallback);
                    cells_map.clear();
                    forms_map.clear();
                    max_col = -1;
                }
                b"c" => {
                    in_c = true;
                    let ref_s = attr_val(e, b"r").unwrap_or_default();
                    let letters: String = ref_s
                        .chars()
                        .take_while(|c| c.is_ascii_alphabetic())
                        .collect();
                    cur_col_idx = if !letters.is_empty() {
                        col_letters_to_idx(&letters)
                    } else {
                        (max_col + 1).max(0) as usize
                    };
                    if (cur_col_idx as isize) > max_col {
                        max_col = cur_col_idx as isize;
                    }
                    cur_c_type = attr_val(e, b"t").unwrap_or_default();
                    cur_f_txt.clear();
                    cur_v_txt.clear();
                    cur_is_txt.clear();
                }
                b"f" if in_c => in_f = true,
                b"v" if in_c => in_v = true,
                b"is" if in_c => in_is = true,
                b"t" if in_c && in_is => in_is_t = true,
                _ => {}
            },
            Ok(Event::Text(e)) if in_c => {
                if let Ok(txt) = e.xml_content() {
                    if in_f {
                        cur_f_txt.push_str(&txt);
                    } else if in_v {
                        cur_v_txt.push_str(&txt);
                    } else if in_is_t {
                        cur_is_txt.push_str(&txt);
                    }
                }
            }
            Ok(Event::GeneralRef(r)) if in_c => {
                if let Some(ch) = resolve_xml_ref(&r) {
                    if in_f {
                        cur_f_txt.push(ch);
                    } else if in_v {
                        cur_v_txt.push(ch);
                    } else if in_is_t {
                        cur_is_txt.push(ch);
                    }
                }
            }
            Ok(Event::End(ref e)) => match local_tag_name(e.name().as_ref()) {
                b"f" => in_f = false,
                b"v" => in_v = false,
                b"t" => in_is_t = false,
                b"is" => in_is = false,
                b"c" => {
                    in_c = false;
                    if !hidden_cols.contains(&cur_col_idx) {
                        let val = if cur_c_type == "s" {
                            cur_v_txt
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|idx| shared_strings.get(idx).cloned())
                                .unwrap_or_default()
                        } else if cur_c_type == "inlineStr" {
                            cur_is_txt.clone()
                        } else {
                            clean_float_str(&cur_v_txt)
                        };
                        cells_map.insert(cur_col_idx, val.trim().to_string());
                        if !cur_f_txt.trim().is_empty() {
                            forms_map.insert(cur_col_idx, cur_f_txt.trim().to_string());
                        }
                    }
                }
                b"row" if max_col >= 0 => {
                    let len = (max_col as usize) + 1;
                    let row_vals: Vec<String> = (0..len)
                        .map(|i| cells_map.get(&i).cloned().unwrap_or_default())
                        .collect();
                    let row_forms: Vec<String> = (0..len)
                        .map(|i| forms_map.get(&i).cloned().unwrap_or_default())
                        .collect();
                    if row_vals.iter().any(|x| !x.is_empty())
                        || row_forms.iter().any(|x| !x.is_empty())
                    {
                        rows_out.push(row_vals);
                        formulas_out.push(row_forms);
                        excel_rows_out.push(cur_r_num);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    (rows_out, formulas_out, excel_rows_out, hidden_cols)
}

pub fn read_xlsx_sheet_rich(path: &Path) -> Result<RichSheetData> {
    let file =
        File::open(path).map_err(|e| anyhow!("无法打开 Excel 文件 {}: {}", path.display(), e))?;
    let mut zf = ZipArchive::new(file).map_err(|e| anyhow!("无效的 .xlsx 压缩容器: {}", e))?;

    let shared_strings = if let Ok(mut ss_entry) = zf.by_name("xl/sharedStrings.xml") {
        let mut ss_bytes = Vec::new();
        ss_entry.read_to_end(&mut ss_bytes)?;
        parse_shared_strings(&ss_bytes)
    } else {
        Vec::new()
    };

    let mut sheet_candidates: Vec<String> = (0..zf.len())
        .filter_map(|i| zf.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .collect();
    sheet_candidates.sort();

    if sheet_candidates.is_empty() {
        bail!("Excel 文件中未找到工作表 (xl/worksheets/sheet*.xml)");
    }

    for sheet_name in sheet_candidates {
        let mut entry = zf.by_name(&sheet_name)?;
        let mut xml_bytes = Vec::new();
        entry.read_to_end(&mut xml_bytes)?;
        let (rows, forms, ex_rows, hid) = parse_worksheet_xml(&xml_bytes, &shared_strings);
        if !rows.is_empty() {
            return Ok((rows, forms, ex_rows, hid));
        }
    }

    Ok((Vec::new(), Vec::new(), Vec::new(), HashSet::new()))
}

pub fn read_xlsx_rows(path: &Path) -> Result<Vec<Vec<String>>> {
    let (rows, _, _, _) = read_xlsx_sheet_rich(path)?;
    Ok(rows)
}

pub fn read_xlsx_all_sheets_rows(path: &Path) -> Result<Vec<(String, Vec<Vec<String>>)>> {
    let file =
        File::open(path).map_err(|e| anyhow!("无法打开 Excel 文件 {}: {}", path.display(), e))?;
    let mut zf = ZipArchive::new(file).map_err(|e| anyhow!("无效的 .xlsx 压缩容器: {}", e))?;

    let shared_strings = if let Ok(mut ss_entry) = zf.by_name("xl/sharedStrings.xml") {
        let mut ss_bytes = Vec::new();
        ss_entry.read_to_end(&mut ss_bytes)?;
        parse_shared_strings(&ss_bytes)
    } else {
        Vec::new()
    };

    let mut sheet_candidates: Vec<String> = (0..zf.len())
        .filter_map(|i| zf.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .collect();
    sheet_candidates.sort();

    let mut out = Vec::new();
    for sheet_name in sheet_candidates {
        let mut entry = zf.by_name(&sheet_name)?;
        let mut xml_bytes = Vec::new();
        entry.read_to_end(&mut xml_bytes)?;
        let (rows, _, _, _) = parse_worksheet_xml(&xml_bytes, &shared_strings);
        if !rows.is_empty() {
            out.push((sheet_name, rows));
        }
    }
    Ok(out)
}

#[derive(Clone)]
enum XlsxCell {
    Num(i64),
    Float(f64),
    Str(String),
}

fn build_sheet_xml(rows: &[Vec<XlsxCell>]) -> Vec<u8> {
    let mut out = String::with_capacity(rows.len() * 256 + 200);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(&format!(r#"<worksheet xmlns="{}"><sheetData>"#, XLSX_NS));
    for (r0, row) in rows.iter().enumerate() {
        let r_idx = r0 + 1;
        out.push_str(&format!(r#"<row r="{}">"#, r_idx));
        for (c_idx, cell) in row.iter().enumerate() {
            let cell_ref = format!("{}{}", idx_to_col_letters(c_idx), r_idx);
            match cell {
                XlsxCell::Num(n) => {
                    out.push_str(&format!(r#"<c r="{}"><v>{}</v></c>"#, cell_ref, n));
                }
                XlsxCell::Float(f) => {
                    out.push_str(&format!(r#"<c r="{}"><v>{}</v></c>"#, cell_ref, fmt_g(*f)));
                }
                XlsxCell::Str(s) => {
                    out.push_str(&format!(
                        r#"<c r="{}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                        cell_ref,
                        xml_escape(s)
                    ));
                }
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData></worksheet>");
    out.into_bytes()
}

pub fn write_xlsx_schedule(sched: &ComputedSchedule, out_path: &Path) -> Result<PathBuf> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let is_const = crate::domain_profiles::normalize_domain(&sched.meta.domain) == "construction";
    let prof = crate::domain_profiles::get_domain_profile(&sched.meta.domain);

    let mut sheet1: Vec<Vec<XlsxCell>> = vec![
        vec![XlsxCell::Str(sched.meta.project_name.clone())],
        vec![
            XlsxCell::Str(format!("计划开始：{}", sched.start_date)),
            XlsxCell::Str(format!("计划完成：{}", sched.end_date)),
            XlsxCell::Str(format!(
                "总工期：{}日历天（净{}工作日）",
                sched.total_calendar_days, sched.total_work_days
            )),
            XlsxCell::Str(format!(
                "总投入工时：{}人天（{}人月）",
                fmt_g(if sched.role_workloads.total_fte_person_days > 0.0 {
                    sched.role_workloads.total_fte_person_days
                } else {
                    sched.role_workloads.total_person_days as f64
                }),
                fmt_g(sched.role_workloads.total_person_months)
            )),
            XlsxCell::Str(format!(
                "并发人力峰值：{}人",
                sched.peak_registered_workers
            )),
        ],
        [
            "序号",
            "WBS编码",
            "大纲层级",
            if is_const { "施工部位（或工序名称）" } else { prof.task_noun },
            if is_const { "工程量/进尺" } else { prof.qty_label },
            "工期(d)",
            "前置逻辑关系",
            "计划开始时间",
            "计划完成时间",
            "总时差TF(d)",
            "自由时差FF(d)",
            if is_const { "是否关键工序" } else { "是否关键任务" },
            prof.role_label,
            prof.workers_label,
            if is_const { "班制" } else { "工作量(人天)" },
            if is_const { "主控机械/备注" } else { "环境/设备/备注" },
        ]
        .into_iter()
        .map(|s| XlsxCell::Str(s.to_string()))
        .collect(),
    ];

    for t in &sched.tasks {
        let mut notes = Vec::new();
        if !t.equipment.is_empty() {
            notes.push(t.equipment.as_str());
        }
        if !t.note.is_empty() {
            notes.push(t.note.as_str());
        }
        let note_combo = notes.join(" · ");
        let pred_str = if !t.links.is_empty() {
            t.links
                .iter()
                .map(|l| l.format_code())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            t.predecessors_raw.clone()
        };
        let crit_label = if t.is_critical && !t.is_summary {
            "关键"
        } else if t.is_summary {
            if is_const { "分部汇总" } else { "阶段汇总" }
        } else {
            "非关键"
        };
        let role_cell = if t.is_summary {
            XlsxCell::Str(String::new())
        } else {
            XlsxCell::Str(t.role.clone())
        };
        let fte_shift = if t.workers_fte > 0.0 {
            t.workers_fte
        } else {
            t.workers_per_shift.max(0) as f64
        };
        let workers_cell = if t.is_summary || fte_shift <= 0.0 {
            XlsxCell::Str(String::new())
        } else if (fte_shift - fte_shift.round()).abs() > 1e-6 {
            XlsxCell::Float(fte_shift)
        } else {
            XlsxCell::Num(fte_shift.round() as i64)
        };
        let col15_cell = if t.is_summary {
            XlsxCell::Str(String::new())
        } else if is_const {
            XlsxCell::Str(format!("{}班制", t.shifts))
        } else {
            XlsxCell::Float(t.effort_person_days)
        };

        sheet1.push(vec![
            XlsxCell::Num(t.seq as i64),
            XlsxCell::Str(t.wbs.clone()),
            XlsxCell::Num(t.level as i64),
            XlsxCell::Str(format!(
                "{}{}",
                "  ".repeat(t.level.saturating_sub(1)),
                t.name
            )),
            XlsxCell::Str(t.quantity.clone()),
            XlsxCell::Num(t.duration as i64),
            XlsxCell::Str(pred_str),
            XlsxCell::Str(t.start_date.clone()),
            XlsxCell::Str(t.end_date.clone()),
            XlsxCell::Num(t.tf as i64),
            XlsxCell::Num(t.ff as i64),
            XlsxCell::Str(crit_label.to_string()),
            role_cell,
            workers_cell,
            col15_cell,
            XlsxCell::Str(note_combo),
        ]);
    }

    let mut sheet2: Vec<Vec<XlsxCell>> = vec![vec![
        XlsxCell::Str("工作日序号".to_string()),
        XlsxCell::Str(if is_const {
            "单班同时作业人数(人)".to_string()
        } else {
            "当日同时并发人数(人)".to_string()
        }),
        XlsxCell::Str(if is_const {
            "白夜两班在册总人数(人)".to_string()
        } else {
            "全班次累计投入人数(人)".to_string()
        }),
    ]];
    for (idx0, (&w_single, &w_reg)) in sched
        .daily_single_shift_workers
        .iter()
        .zip(sched.daily_registered_workers.iter())
        .enumerate()
    {
        sheet2.push(vec![
            XlsxCell::Num((idx0 + 1) as i64),
            XlsxCell::Num(w_single as i64),
            XlsxCell::Num(w_reg as i64),
        ]);
    }

    let mut sheet3_hdr = vec![
        XlsxCell::Str(if is_const {
            "施工强度维度".to_string()
        } else {
            "资源与预算维度".to_string()
        }),
        XlsxCell::Str("单位".to_string()),
        XlsxCell::Str(if is_const {
            "总工程量".to_string()
        } else {
            "总投入量".to_string()
        }),
        XlsxCell::Str("高峰月份".to_string()),
        XlsxCell::Str("高峰月用量".to_string()),
        XlsxCell::Str("月均用量".to_string()),
    ];
    for mb in &sched.intensity_months {
        sheet3_hdr.push(XlsxCell::Str(mb.month.clone()));
    }
    sheet3_hdr.push(XlsxCell::Str("高峰产能与资源配置校核建议".to_string()));
    let mut sheet3: Vec<Vec<XlsxCell>> = vec![sheet3_hdr];

    for s in &sched.intensity_series {
        let mut r = vec![
            XlsxCell::Str(s.label.clone()),
            XlsxCell::Str(s.unit.clone()),
            XlsxCell::Float(s.total_qty),
            XlsxCell::Str(s.peak_month.clone()),
            XlsxCell::Float(s.peak_value),
            XlsxCell::Float(s.avg_monthly),
        ];
        for &mv in &s.monthly_values {
            r.push(XlsxCell::Float(mv));
        }
        r.push(XlsxCell::Str(s.equipment_sizing_hint.clone()));
        sheet3.push(r);
    }

    if !sched.intensity_months.is_empty() {
        let mut w_row = vec![
            XlsxCell::Str(if is_const {
                "当月单班高峰作业人数".to_string()
            } else {
                "当月最高并发人数".to_string()
            }),
            XlsxCell::Str("人".to_string()),
            XlsxCell::Num(sched.peak_single_shift_workers as i64),
            XlsxCell::Str(sched.peak_worker_date.chars().take(7).collect()),
            XlsxCell::Num(sched.peak_single_shift_workers as i64),
            XlsxCell::Float((sched.avg_single_shift_workers * 10.0).round() / 10.0),
        ];
        for mb in &sched.intensity_months {
            w_row.push(XlsxCell::Num(mb.peak_workers as i64));
        }
        w_row.push(XlsxCell::Str(format!(
            "全周期并发人数峰值 {} 人",
            sched.peak_registered_workers
        )));
        sheet3.push(w_row);
    }

    let mut sheet4: Vec<Vec<XlsxCell>> = Vec::new();
    if is_const {
        let ch4 = crate::plan_bridge::build_chapter4_resource_plan(sched);
        sheet4.push(vec![XlsxCell::Str(
            "第4章 资源配置计划 · 表4.2-1 主要施工机械及特种设备进出场计划表".to_string(),
        )]);
        sheet4.push(
            [
                "序号",
                "机械设备名称",
                "规格型号/产能指标",
                "配置数量",
                "拟进场日期",
                "拟退场日期",
                "投入施工部位及工序",
            ]
            .into_iter()
            .map(|s| XlsxCell::Str(s.to_string()))
            .collect(),
        );
        for eq in &ch4.equipment {
            sheet4.push(vec![
                XlsxCell::Num(eq.seq as i64),
                XlsxCell::Str(eq.equip_name.clone()),
                XlsxCell::Str(eq.spec_hint.clone()),
                XlsxCell::Str(eq.count_desc.clone()),
                XlsxCell::Str(eq.entry_date.clone()),
                XlsxCell::Str(eq.exit_date.clone()),
                XlsxCell::Str(eq.work_parts.clone()),
            ]);
        }
        sheet4.push(vec![XlsxCell::Str(String::new())]);
        sheet4.push(vec![XlsxCell::Str(
            "表4.3-1 主要工程材料及砂石骨料分月进场供应计划表".to_string(),
        )]);
        let mut m_hdr = vec![
            XlsxCell::Str("材料及骨料名称".to_string()),
            XlsxCell::Str("单位".to_string()),
            XlsxCell::Str("总需求量".to_string()),
            XlsxCell::Str("高峰供应月".to_string()),
            XlsxCell::Str("高峰月供应量".to_string()),
        ];
        for m in &ch4.months {
            m_hdr.push(XlsxCell::Str(m.clone()));
        }
        m_hdr.push(XlsxCell::Str("储备保障说明".to_string()));
        sheet4.push(m_hdr);
        for mat in &ch4.materials {
            let mut r = vec![
                XlsxCell::Str(mat.material_name.clone()),
                XlsxCell::Str(mat.unit.clone()),
                XlsxCell::Float(mat.total_qty),
                XlsxCell::Str(mat.peak_month.clone()),
                XlsxCell::Float(mat.peak_qty),
            ];
            for &mv in &mat.monthly_values {
                r.push(XlsxCell::Float(mv));
            }
            r.push(XlsxCell::Str(mat.supply_note.clone()));
            sheet4.push(r);
        }
    } else {
        sheet4.push(vec![XlsxCell::Str(format!(
            "{} · 分{}人力工时（人天 / 人月）负荷矩阵",
            sched.meta.project_name, prof.role_label
        ))]);
        let mut r_hdr = vec![
            XlsxCell::Str(prof.role_label.to_string()),
            XlsxCell::Str("承担任务数".to_string()),
            XlsxCell::Str("累计工时(人天)".to_string()),
            XlsxCell::Str("折合人月".to_string()),
            XlsxCell::Str("最高并发(人)".to_string()),
        ];
        for mb in &sched.intensity_months {
            r_hdr.push(XlsxCell::Str(format!("{}工时(人天)", mb.month)));
        }
        r_hdr.push(XlsxCell::Str("核心负责任务".to_string()));
        sheet4.push(r_hdr);
        for rw in &sched.role_workloads.roles {
            let mut r = vec![
                XlsxCell::Str(rw.role.clone()),
                XlsxCell::Num(rw.task_count as i64),
                XlsxCell::Float(if rw.fte_person_days > 0.0 {
                    rw.fte_person_days
                } else {
                    rw.person_days as f64
                }),
                XlsxCell::Float(rw.person_months),
                XlsxCell::Float(if rw.peak_concurrent_fte > 0.0 {
                    rw.peak_concurrent_fte
                } else {
                    rw.peak_concurrent as f64
                }),
            ];
            for &mpd in &rw.monthly_fte_days {
                r.push(XlsxCell::Float(mpd));
            }
            r.push(XlsxCell::Str(rw.sample_tasks.join("、")));
            sheet4.push(r);
        }
    }

    let content_types = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
        r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
        r#"<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
        r#"<Override PartName="/xl/worksheets/sheet3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
        r#"<Override PartName="/xl/worksheets/sheet4.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
        r#"</Types>"#
    );
    let root_rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#,
        r#"</Relationships>"#
    );
    let (sn1, sn2, sn3, sn4) = if is_const {
        (
            "施工计划工期表",
            "劳动力动态曲线数据",
            "月度施工强度与资源配置表",
            "第4章资源配置计划表",
        )
    } else {
        (
            "项目排期与里程碑表",
            "团队人力并发负荷",
            "月度资源与预算强度表",
            "分岗位工时与人月矩阵",
        )
    };
    let workbook_xml = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<workbook xmlns="{}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
            r#"<sheets>"#,
            r#"<sheet name="{}" sheetId="1" r:id="rId1"/>"#,
            r#"<sheet name="{}" sheetId="2" r:id="rId2"/>"#,
            r#"<sheet name="{}" sheetId="3" r:id="rId3"/>"#,
            r#"<sheet name="{}" sheetId="4" r:id="rId4"/>"#,
            r#"</sheets></workbook>"#
        ),
        XLSX_NS, sn1, sn2, sn3, sn4
    );
    let wb_rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>"#,
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/>"#,
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet4.xml"/>"#,
        r#"</Relationships>"#
    );

    let file = File::create(out_path)?;
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zw.start_file("[Content_Types].xml", opts)?;
    zw.write_all(content_types.as_bytes())?;

    zw.start_file("_rels/.rels", opts)?;
    zw.write_all(root_rels.as_bytes())?;

    zw.start_file("xl/workbook.xml", opts)?;
    zw.write_all(workbook_xml.as_bytes())?;

    zw.start_file("xl/_rels/workbook.xml.rels", opts)?;
    zw.write_all(wb_rels.as_bytes())?;

    zw.start_file("xl/worksheets/sheet1.xml", opts)?;
    zw.write_all(&build_sheet_xml(&sheet1))?;

    zw.start_file("xl/worksheets/sheet2.xml", opts)?;
    zw.write_all(&build_sheet_xml(&sheet2))?;

    zw.start_file("xl/worksheets/sheet3.xml", opts)?;
    zw.write_all(&build_sheet_xml(&sheet3))?;

    zw.start_file("xl/worksheets/sheet4.xml", opts)?;
    zw.write_all(&build_sheet_xml(&sheet4))?;

    zw.finish()?;
    Ok(out_path.to_path_buf())
}

fn infer_level_from_text(wbs_str: &str, name_str: &str, explicit_lvl: &str) -> usize {
    let exp = explicit_lvl.trim();
    if !exp.is_empty() && exp.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(v) = exp.parse::<usize>() {
            return v.clamp(1, 6);
        }
    }
    static RE_DOTTED: OnceLock<Regex> = OnceLock::new();
    static RE_CN_L1: OnceLock<Regex> = OnceLock::new();
    static RE_CN_L2: OnceLock<Regex> = OnceLock::new();
    static RE_NUM_L2: OnceLock<Regex> = OnceLock::new();

    let re_dotted = RE_DOTTED.get_or_init(|| Regex::new(r"^\d+(\.\d+)+$").unwrap());
    let re_cn_l1 = RE_CN_L1.get_or_init(|| Regex::new(r"^[一二三四五六七八九十]+[、.．]").unwrap());
    let re_cn_l2 = RE_CN_L2.get_or_init(|| Regex::new(r"^（[一二三四五六七八九十]+）").unwrap());
    let re_num_l2 = RE_NUM_L2.get_or_init(|| Regex::new(r"^\d+\.\d+\b").unwrap());

    let w = wbs_str.trim();
    if re_dotted.is_match(w) {
        return (w.matches('.').count() + 1).min(6);
    }

    let stripped = name_str.trim_start_matches([' ', '\t', '　']);
    let indent_spaces = char_count(name_str).saturating_sub(char_count(stripped));
    if re_cn_l1.is_match(stripped) {
        return 1;
    }
    if re_cn_l2.is_match(stripped) || re_num_l2.is_match(stripped) {
        return 2;
    }
    if indent_spaces >= 4 {
        return 3;
    }
    if indent_spaces >= 2 {
        return 2;
    }
    1
}

pub fn parse_tabular_rows_to_project(
    rows: &[Vec<String>],
    project_name_hint: &str,
    auto_link: bool,
    formulas: Option<&[Vec<String>]>,
    excel_row_nums: Option<&[usize]>,
    hidden_cols: Option<&HashSet<usize>>,
) -> Result<(ScheduleProject, Value)> {
    if rows.is_empty() {
        bail!("导入表格为空，未检测到任何工序数据行");
    }

    let empty_hid = HashSet::new();
    let hidden_set = hidden_cols.unwrap_or(&empty_hid);

    let header_patterns: &[(&str, &str)] = &[
        (
            "wbs",
            r"(?i)^(wbs|wbs编码|大纲编码|大纲数字|大纲号|分级编码|项目编码)$",
        ),
        ("level", r"(?i)^(层级|大纲级别|大纲层级|level|outline)$"),
        ("seq", r"(?i)^(序号|标识号|编号|id|no\.?|任务号)$"),
        (
            "role",
            r"(?i)(负责角色|负责岗位|课题组角色|课题组成员角色|项目组岗位|负责部门|主责工种|角色|岗位|负责人|责任人|班组|工种|^role$|^assignee|^owner$|^team$)",
        ),
        (
            "effort",
            r"(?i)^(工作量|工作量\(人天\)|工作量（人天）|总工时|人天|人日|工时|effort|man-?days|person-?days|originalestimate\(h\))$",
        ),
        (
            "workers",
            r"(?i)(投入人数|驻场人数|驻场/投入人数|单班人数|人数|人力|劳动力|作业人员|班组人数|工人数|fte|headcount|workers|labor)",
        ),
        (
            "name",
            r"(?i)(工序|任务名|工作名|工作项|工作阶段|研究阶段|施工部位|分部分项|功能模块|交付工作项|研究内容|子课题|名称|任务|项目|summary|task|activity)",
        ),
        ("unit", r"(?i)^(单位|计量单位|unit)$"),
        (
            "quantity",
            r"(?i)(工程量|进尺|数量|方量|交付物|交付规模|考核指标|目标产出|长度|面积|体积|重量|qty)",
        ),
        (
            "productivity",
            r"(?i)(施工强度|日进尺|日工效|日均产出|工效|速率|指标|productivity)",
        ),
        (
            "duration",
            r"(?i)(工期|天数|历时|持续时间|作业天|工作日|日历天|duration|days)",
        ),
        ("pred", r"(?i)(前置|紧前|逻辑关系|依赖|predecessors?)"),
        ("start", r"(?i)(开始|开工|start)"),
        ("end", r"(?i)(完成|结束|竣工|完工|duedate|finish|end)"),
        ("shifts", r"(?i)(班制|班次|shifts)"),
        (
            "note",
            r"(?i)(备注|机械|主控设备|算力|环境|说明|note|remark|equipment)",
        ),
    ];
    let compiled_pats: Vec<(&str, Regex)> = header_patterns
        .iter()
        .map(|&(k, p)| (k, Regex::new(p).unwrap()))
        .collect();
    let re_unit_hint = Regex::new(r"[（(]([A-Za-z㎡³²]+)[)）]").unwrap();

    let mut header_row_idx: isize = -1;
    let mut col_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut title_from_banner = String::new();
    let mut header_unit_hint = String::new();

    for (r_i, row) in rows.iter().take(10).enumerate() {
        let non_empty: Vec<String> = row
            .iter()
            .enumerate()
            .filter(|(idx_c, c)| !hidden_set.contains(idx_c) && !c.trim().is_empty())
            .map(|(_, c)| c.trim().to_string())
            .collect();
        if non_empty.len() == 1
            && char_count(&non_empty[0]) >= 6
            && (non_empty[0].contains("计划")
                || non_empty[0].contains("工程")
                || non_empty[0].contains("横道图"))
        {
            title_from_banner = non_empty[0].clone();
        }

        let mut candidate_map: BTreeMap<String, usize> = BTreeMap::new();
        for (c_i, cell) in row.iter().enumerate() {
            if hidden_set.contains(&c_i) {
                continue;
            }
            let clean: String = cell
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_lowercase();
            if clean.is_empty() || clean.contains('：') || clean.contains(':') {
                continue;
            }
            for (field_key, re) in &compiled_pats {
                if !candidate_map.contains_key(*field_key) && re.is_match(&clean) {
                    candidate_map.insert((*field_key).to_string(), c_i);
                    if *field_key == "quantity" {
                        if let Some(caps) = re_unit_hint.captures(cell) {
                            header_unit_hint = caps[1].to_string();
                        }
                    }
                    break;
                }
            }
        }
        if candidate_map.contains_key("name") && candidate_map.len() >= 2 {
            header_row_idx = r_i as isize;
            col_map = candidate_map;
            break;
        }
    }

    let data_start_idx = if header_row_idx < 0 {
        let vis_cols: Vec<usize> = (0..rows[0].len())
            .filter(|c_i| !hidden_set.contains(c_i))
            .collect();
        let first: Vec<&str> = vis_cols.iter().map(|&i| rows[0][i].as_str()).collect();
        let re_seq_num = Regex::new(r"^\d+(?:\.\d+)*$").unwrap();
        if first.len() >= 2 && re_seq_num.is_match(first[0].trim()) {
            col_map.insert("seq".to_string(), vis_cols[0]);
            col_map.insert("name".to_string(), vis_cols[1]);
            if vis_cols.len() >= 3 {
                col_map.insert("duration".to_string(), vis_cols[2]);
            }
            if vis_cols.len() >= 4 {
                col_map.insert("pred".to_string(), vis_cols[3]);
            }
        } else if !vis_cols.is_empty() {
            col_map.insert("name".to_string(), vis_cols[0]);
            if vis_cols.len() >= 2 {
                col_map.insert("duration".to_string(), vis_cols[1]);
            }
            if vis_cols.len() >= 3 {
                col_map.insert("pred".to_string(), vis_cols[2]);
            }
        }
        0usize
    } else {
        (header_row_idx as usize) + 1
    };

    let data_rows = &rows[data_start_idx..];
    let data_formulas = formulas
        .filter(|f| f.len() == rows.len())
        .map(|f| &f[data_start_idx..]);
    let data_excel_rows = excel_row_nums
        .filter(|er| er.len() == rows.len())
        .map(|er| &er[data_start_idx..]);

    let get_cell = |r: &[String], key: &str| -> String {
        col_map
            .get(key)
            .and_then(|&idx| r.get(idx))
            .cloned()
            .unwrap_or_default()
    };
    let get_form = |f_row: Option<&[String]>, key: &str| -> String {
        f_row
            .and_then(|fr| col_map.get(key).and_then(|&idx| fr.get(idx)))
            .cloned()
            .unwrap_or_default()
    };

    let re_date_ymd = Regex::new(r"^(\d{4})-(\d{1,2})-(\d{1,2})").unwrap();
    let norm_date = |raw_d: &str| -> String {
        let s = raw_d.trim();
        if s.is_empty() {
            return String::new();
        }
        let serial_iso = excel_serial_to_iso(s);
        if !serial_iso.is_empty() {
            return serial_iso;
        }
        let head = slice_chars(s, 10)
            .replace(['/', '.'], "-")
            .replace(['年', '月'], "-")
            .replace('日', "");
        if let Some(caps) = re_date_ymd.captures(&head) {
            if let (Ok(y), Ok(m), Ok(d)) = (
                caps[1].parse::<i32>(),
                caps[2].parse::<u32>(),
                caps[3].parse::<u32>(),
            ) {
                if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                    return dt.format("%Y-%m-%d").to_string();
                }
            }
        }
        String::new()
    };

    let re_dotted_wbs = Regex::new(r"^\d+\.\d+(?:\.\d+)*$").unwrap();
    let re_cn_l1 = Regex::new(r"^[一二三四五六七八九十]+[、.．]").unwrap();
    let re_qty_num_u = Regex::new(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²]*)$").unwrap();
    let re_first_float = Regex::new(r"(\d+(?:\.\d+)?)").unwrap();
    let re_first_int = Regex::new(r"(\d+)").unwrap();

    // Preserve insertion order for raw_id_to_seq alongside fast lookup
    let mut raw_id_order: Vec<String> = Vec::new();
    let mut raw_id_to_seq: HashMap<String, usize> = HashMap::new();
    let insert_raw_id =
        |order: &mut Vec<String>, map: &mut HashMap<String, usize>, k: String, v: usize| {
            if !map.contains_key(&k) {
                order.push(k.clone());
            }
            map.insert(k, v);
        };

    let mut excel_row_to_idx: HashMap<usize, usize> = HashMap::new();
    let mut tasks: Vec<ScheduleTask> = Vec::new();
    let mut parsed_dates: Vec<(String, String)> = Vec::new();
    let mut explicit_durations: Vec<bool> = Vec::new();
    let mut raw_preds: Vec<String> = Vec::new();
    let mut task_start_formulas: Vec<String> = Vec::new();
    let mut task_end_formulas: Vec<String> = Vec::new();
    let mut has_any_outline_wbs = false;

    for (row_offset, r) in data_rows.iter().enumerate() {
        let name_val = get_cell(r, "name");
        if name_val.trim().is_empty() {
            continue;
        }
        if matches!(name_val.trim(), "合计" | "总计" | "编制说明") {
            continue;
        }
        let task_idx = tasks.len();
        let seq_num = task_idx + 1;
        let orig_seq = clean_float_str(get_cell(r, "seq").trim());
        let mut wbs_val = clean_float_str(get_cell(r, "wbs").trim());

        if wbs_val.is_empty() && !orig_seq.is_empty() && re_dotted_wbs.is_match(&orig_seq) {
            wbs_val = orig_seq.clone();
            has_any_outline_wbs = true;
        } else if !wbs_val.is_empty() && wbs_val.contains('.') {
            has_any_outline_wbs = true;
        }

        if !orig_seq.is_empty() {
            insert_raw_id(
                &mut raw_id_order,
                &mut raw_id_to_seq,
                orig_seq.clone(),
                seq_num,
            );
        }
        if !wbs_val.is_empty() && (wbs_val.contains('.') || !raw_id_to_seq.contains_key(&wbs_val)) {
            insert_raw_id(
                &mut raw_id_order,
                &mut raw_id_to_seq,
                wbs_val.clone(),
                seq_num,
            );
        }
        if let Some(ex_rows) = data_excel_rows {
            if let Some(&ex_r) = ex_rows.get(row_offset) {
                excel_row_to_idx.insert(ex_r, task_idx);
                let ex_key = ex_r.to_string();
                if !raw_id_to_seq.contains_key(&ex_key) {
                    insert_raw_id(&mut raw_id_order, &mut raw_id_to_seq, ex_key, seq_num);
                }
            }
        }

        let mut lvl = infer_level_from_text(&wbs_val, &name_val, &get_cell(r, "level"));
        if !tasks.is_empty()
            && lvl == 1
            && wbs_val.is_empty()
            && !re_cn_l1.is_match(name_val.trim())
            && tasks.iter().any(|prev| re_cn_l1.is_match(&prev.name))
        {
            lvl = 2;
        }

        let raw_qty = clean_float_str(&get_cell(r, "quantity"));
        let mut raw_unit = get_cell(r, "unit").trim().to_string();
        if matches!(raw_unit.as_str(), "无" | "-" | "/") {
            raw_unit.clear();
        }
        let mut eff_unit = if !raw_unit.is_empty() {
            raw_unit.clone()
        } else {
            header_unit_hint.clone()
        };
        let mut numeric_qty = 0.0f64;
        let qty_display = if let Some(caps) = re_qty_num_u.captures(&raw_qty) {
            numeric_qty = caps[1].parse::<f64>().unwrap_or(0.0);
            if !caps[2].is_empty() {
                eff_unit = caps[2].to_string();
            }
            if raw_qty.is_empty() {
                String::new()
            } else {
                format!("{}{}", clean_float_str(&caps[1]), eff_unit)
            }
        } else if !raw_qty.is_empty() && !raw_unit.is_empty() && !raw_qty.ends_with(&raw_unit) {
            format!("{}{}", raw_qty, raw_unit)
        } else {
            raw_qty
        };

        let prod_txt = clean_float_str(&get_cell(r, "productivity"));
        let prod_val = re_first_float
            .captures(&prod_txt)
            .and_then(|c| c[1].parse::<f64>().ok())
            .unwrap_or(0.0);

        let dur_txt = clean_float_str(&get_cell(r, "duration"));
        let dur_cap = re_first_float.captures(&dur_txt);
        let mut has_exp_dur = dur_cap.is_some();
        let mut dur_int: i32 = dur_cap
            .and_then(|c| c[1].parse::<f64>().ok())
            .map(|f| py_round(f) as i32)
            .unwrap_or(-1);

        let s_iso = norm_date(&get_cell(r, "start"));
        let e_iso = norm_date(&get_cell(r, "end"));
        if dur_int < 0 {
            if !s_iso.is_empty() && !e_iso.is_empty() {
                let d1 = parse_date(&s_iso, None);
                let d2 = parse_date(&e_iso, Some(d1));
                dur_int = ((d2 - d1).num_days() as i32 + 1).max(0);
            } else if numeric_qty > 0.0 && prod_val > 0.0 {
                dur_int = (py_round(numeric_qty / prod_val) as i32).max(1);
                has_exp_dur = true;
            } else if name_val.contains("里程碑") || name_val.contains("节点") {
                dur_int = 0;
            }
        }

        let is_ms = dur_int == 0
            && (name_val.contains("里程碑")
                || name_val.contains("验收")
                || name_val.contains("节点")
                || name_val.contains("贯通")
                || name_val.contains("封顶")
                || name_val.contains("移交")
                || name_val.contains("拆迁")
                || has_exp_dur);

        let role_val = get_cell(r, "role").trim().to_string();
        let effort_txt = clean_float_str(&get_cell(r, "effort"));
        let mut effort_val = re_first_float
            .captures(&effort_txt)
            .and_then(|c| c[1].parse::<f64>().ok())
            .unwrap_or(0.0);
        // If imported from Jira/Agile CSV `Original Estimate (h)` header, convert hours -> 8h person-days
        if effort_val > 0.0 {
            if let Some(&ef_ci) = col_map.get("effort") {
                if header_row_idx >= 0 {
                    let hdr_raw = rows[header_row_idx as usize]
                        .get(ef_ci)
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    if hdr_raw.contains("(h)") || hdr_raw.contains("小时") || hdr_raw.contains("hour") {
                        effort_val = ((effort_val / 8.0) * 100.0).round() / 100.0;
                    }
                }
            }
        }

        let w_txt = get_cell(r, "workers");
        let workers_fte_val = re_first_float
            .captures(w_txt.trim())
            .and_then(|c| c[1].parse::<f64>().ok())
            .unwrap_or(0.0)
            .max(0.0);
        let workers_int = if workers_fte_val > 0.0 && workers_fte_val < 1.0 {
            1
        } else {
            py_round(workers_fte_val).max(0) as i32
        };

        let sh_txt = get_cell(r, "shifts");
        let shifts_int = if sh_txt.contains('2')
            || sh_txt.contains('两')
            || sh_txt.contains('双')
            || sh_txt.contains('夜')
        {
            2
        } else {
            1
        };

        if dur_int < 0 && effort_val > 0.0 && workers_fte_val > 0.0 {
            dur_int = (effort_val / (workers_fte_val * shifts_int as f64))
                .ceil()
                .max(1.0) as i32;
            has_exp_dur = true;
        }
        let _ = &re_first_int;

        let f_row = data_formulas.and_then(|df| df.get(row_offset).map(|v| v.as_slice()));
        task_start_formulas.push(get_form(f_row, "start"));
        task_end_formulas.push(get_form(f_row, "end"));

        tasks.push(ScheduleTask {
            seq: seq_num,
            name: name_val.trim().to_string(),
            wbs: wbs_val,
            level: lvl,
            duration: if is_ms {
                0
            } else if dur_int > 0 {
                dur_int
            } else {
                5
            },
            quantity: qty_display,
            numeric_qty,
            unit: eff_unit,
            productivity: prod_val,
            predecessors: String::new(),
            role: role_val,
            workers_per_shift: workers_int,
            workers_fte: (workers_fte_val * 100.0).round() / 100.0,
            effort_person_days: effort_val,
            shifts: shifts_int,
            milestone: is_ms,
            note: get_cell(r, "note").trim().to_string(),
            ..ScheduleTask::default()
        });
        parsed_dates.push((s_iso, e_iso));
        explicit_durations.push(has_exp_dur);
        raw_preds.push(get_cell(r, "pred").trim().to_string());
    }

    if tasks.is_empty() {
        bail!("未能从表格中提取到有效的施工工序行");
    }

    if !has_any_outline_wbs && tasks.iter().all(|t| t.level == 1) {
        let dated_count = parsed_dates.iter().filter(|(s, _)| !s.is_empty()).count();
        if dated_count >= 2 {
            let no_own = parsed_dates[0].0.is_empty()
                && parsed_dates[0].1.is_empty()
                && raw_preds[0].is_empty();
            let prefix = if char_count(&tasks[0].name) >= 3 {
                slice_chars(&tasks[0].name, 4)
            } else {
                String::new()
            };
            if no_own && !prefix.is_empty() {
                let matching_after: Vec<usize> = (1..tasks.len())
                    .filter(|&j| tasks[j].name.contains(&prefix))
                    .collect();
                if matching_after.len() >= 2 {
                    let last_child = *matching_after.last().unwrap();
                    for j in 1..tasks.len().min(last_child + 2) {
                        if tasks[j].name.contains(&prefix) || parsed_dates[j].0.is_empty() {
                            tasks[j].level = 2;
                        }
                    }
                }
            }
        }
    }

    if has_any_outline_wbs {
        for t in &mut tasks {
            if t.wbs.is_empty() && t.level == 1 {
                for k in &raw_id_order {
                    if raw_id_to_seq.get(k) == Some(&t.seq) && k.chars().all(|c| c.is_ascii_digit())
                    {
                        t.wbs = k.clone();
                        break;
                    }
                }
            }
        }
    }

    let is_summary: Vec<bool> = (0..tasks.len())
        .map(|i| i + 1 < tasks.len() && tasks[i + 1].level > tasks[i].level)
        .collect();

    // Remap original Excel IDs in explicit predecessor column without lookbehind
    let re_pred_remap =
        Regex::new(r"(?i)(^|[^A-Za-z0-9.])(\d+(?:\.\d+)*)(FS|SS|FF|SF)?([+-]\d+)?").unwrap();
    for (i, rp) in raw_preds.iter().enumerate() {
        if rp.is_empty() {
            continue;
        }
        let norm_rp = normalize_predecessor_expr(rp);
        let remapped = re_pred_remap.replace_all(&norm_rp, |caps: &regex::Captures<'_>| {
            let lead = &caps[1];
            let ref_id = &caps[2];
            let rel_part = caps
                .get(3)
                .map(|m| m.as_str().to_ascii_uppercase())
                .unwrap_or_default();
            let lag_part = caps.get(4).map(|m| m.as_str()).unwrap_or("");
            let mapped = raw_id_to_seq.get(ref_id).copied().unwrap_or_else(|| {
                if ref_id.chars().all(|c| c.is_ascii_digit()) {
                    ref_id.parse::<usize>().unwrap_or(0)
                } else {
                    0
                }
            });
            if mapped > 0 {
                format!("{}{}{}{}", lead, mapped, rel_part, lag_part)
            } else {
                caps[0].to_string()
            }
        });
        tasks[i].predecessors = remapped.into_owned();
    }

    // Extract exact dependencies directly from Excel Start/End cell formulas (<f>F4+1</f>, <f>E3+3</f>)
    let mut formula_linked_count = 0usize;
    if let Some(&start_col_idx) = col_map.get("start") {
        if !excel_row_to_idx.is_empty() {
            let start_col_let = idx_to_col_letters(start_col_idx).to_ascii_uppercase();
            let end_col_let = col_map
                .get("end")
                .map(|&idx| idx_to_col_letters(idx).to_ascii_uppercase())
                .unwrap_or_default();

            let mut end_equated_to: HashMap<usize, Vec<usize>> = HashMap::new();
            if !end_col_let.is_empty() {
                let re_end_eq =
                    Regex::new(&format!(r"\b({})(\d+)\b", regex::escape(&end_col_let))).unwrap();
                for i in 0..tasks.len() {
                    if is_summary[i] {
                        continue;
                    }
                    let fe = task_end_formulas[i].to_ascii_uppercase().replace('$', "");
                    if !fe.is_empty() {
                        for caps in re_end_eq.captures_iter(&fe) {
                            if let Ok(ex_r) = caps[2].parse::<usize>() {
                                if let Some(&tgt_idx) = excel_row_to_idx.get(&ex_r) {
                                    if tgt_idx < tasks.len() && tgt_idx != i && !is_summary[tgt_idx]
                                    {
                                        end_equated_to.entry(i).or_default().push(tgt_idx);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let re_cell_ref = Regex::new(r"\b([A-Z]+)(\d+)\b").unwrap();
            let re_tail_off = Regex::new(r"^\s*([+-]\s*\d+)").unwrap();

            for i in 0..tasks.len() {
                if is_summary[i] || !tasks[i].predecessors.trim().is_empty() {
                    continue;
                }
                let fs_raw = task_start_formulas[i].to_ascii_uppercase().replace('$', "");
                if fs_raw.is_empty() {
                    continue;
                }
                let mut extracted_tokens: Vec<String> = Vec::new();
                let s_cur_iso = &parsed_dates[i].0;

                for m_ref in re_cell_ref.captures_iter(&fs_raw) {
                    let full_m = m_ref.get(0).unwrap();
                    let c_let = &m_ref[1];
                    let r_str = &m_ref[2];
                    if c_let != start_col_let && (end_col_let.is_empty() || c_let != end_col_let) {
                        continue;
                    }
                    let Ok(ex_r) = r_str.parse::<usize>() else {
                        continue;
                    };
                    let Some(&tgt_idx) = excel_row_to_idx.get(&ex_r) else {
                        continue;
                    };
                    if tgt_idx == i {
                        continue;
                    }
                    let tgt_seq = tasks[tgt_idx].seq;
                    let (s_tgt_iso, e_tgt_iso) = &parsed_dates[tgt_idx];

                    let tail = &fs_raw[full_m.end()..];
                    let k_off = re_tail_off
                        .captures(tail)
                        .and_then(|c| c[1].replace(' ', "").parse::<i32>().ok())
                        .unwrap_or(0);

                    if !end_col_let.is_empty() && c_let == end_col_let {
                        let lag = if !s_cur_iso.is_empty() && !s_tgt_iso.is_empty() {
                            let exp_fs0 = if is_summary[tgt_idx] && !e_tgt_iso.is_empty() {
                                parse_date(e_tgt_iso, None) + Duration::days(1)
                            } else {
                                parse_date(s_tgt_iso, None)
                                    + Duration::days(tasks[tgt_idx].duration as i64)
                            };
                            (parse_date(s_cur_iso, None) - exp_fs0).num_days() as i32
                        } else if k_off > 0 {
                            (k_off - 1).max(0)
                        } else {
                            k_off
                        };
                        let tok = if lag == 0 {
                            format!("{}", tgt_seq)
                        } else if lag > 0 {
                            format!("{}FS+{}", tgt_seq, lag)
                        } else {
                            format!("{}FS{}", tgt_seq, lag)
                        };
                        if !extracted_tokens.contains(&tok) {
                            extracted_tokens.push(tok);
                        }
                        if let Some(co_list) = end_equated_to.get(&tgt_idx) {
                            for &co_idx in co_list {
                                if co_idx != i {
                                    let co_seq = tasks[co_idx].seq;
                                    let co_tok = if lag == 0 {
                                        format!("{}", co_seq)
                                    } else if lag > 0 {
                                        format!("{}FS+{}", co_seq, lag)
                                    } else {
                                        format!("{}FS{}", co_seq, lag)
                                    };
                                    if !extracted_tokens.contains(&co_tok) {
                                        extracted_tokens.push(co_tok);
                                    }
                                }
                            }
                        }
                    } else if c_let == start_col_let {
                        let lag = if !s_cur_iso.is_empty() && !s_tgt_iso.is_empty() {
                            (parse_date(s_cur_iso, None) - parse_date(s_tgt_iso, None)).num_days()
                                as i32
                        } else {
                            k_off
                        };
                        let tok = if lag > 0 {
                            format!("{}SS+{}", tgt_seq, lag)
                        } else if lag < 0 {
                            format!("{}SS{}", tgt_seq, lag)
                        } else {
                            format!("{}SS", tgt_seq)
                        };
                        if !extracted_tokens.contains(&tok) {
                            extracted_tokens.push(tok);
                        }
                    }
                }

                if !extracted_tokens.is_empty() {
                    tasks[i].predecessors = extracted_tokens.join(", ");
                    formula_linked_count += 1;
                }
            }
        }
    }

    let mut leaf_valid_starts: Vec<&str> = (0..tasks.len())
        .filter(|&i| !is_summary[i] && !parsed_dates[i].0.is_empty())
        .map(|i| parsed_dates[i].0.as_str())
        .collect();
    leaf_valid_starts.sort_unstable();
    let mut all_valid_starts: Vec<&str> = parsed_dates
        .iter()
        .filter(|(s, _)| !s.is_empty())
        .map(|(s, _)| s.as_str())
        .collect();
    all_valid_starts.sort_unstable();

    let proj_start = leaf_valid_starts
        .first()
        .or_else(|| all_valid_starts.first())
        .copied()
        .unwrap_or("2027-03-01")
        .to_string();

    let any_explicit_col_preds = raw_preds.iter().any(|rp| !rp.trim().is_empty());
    let mut auto_linked_count = 0usize;
    if auto_link && !any_explicit_col_preds {
        auto_linked_count =
            auto_link_bare_tasks(&mut tasks, Some(&parsed_dates), Some(&explicit_durations));
    }

    if any_explicit_col_preds {
        for (i, t) in tasks.iter_mut().enumerate() {
            if !is_summary[i] && t.predecessors.trim().is_empty() {
                let s_iso = &parsed_dates[i].0;
                if !s_iso.is_empty() && s_iso.as_str() > proj_start.as_str() {
                    t.fixed_start = s_iso.clone();
                }
            }
        }
    }

    let proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: if title_from_banner.is_empty() {
                project_name_hint.to_string()
            } else {
                title_from_banner
            },
            start_date: proj_start.clone(),
            ..ProjectMeta::default()
        },
        tasks,
    };
    let report = json!({
        "imported_tasks": proj.tasks.len(),
        "formula_linked_tasks": formula_linked_count,
        "auto_linked_tasks": auto_linked_count,
        "detected_columns": col_map,
        "project_start": proj_start,
    });
    Ok((proj, report))
}

pub fn import_pdf_schedule_table(path: &Path, auto_link: bool) -> Result<(ScheduleProject, Value)> {
    let output = Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()
        .map_err(|_| {
            anyhow!("系统未安装 pdftotext，无法直接解析 PDF 进度表；请先导出为 .xlsx 或 .xml")
        })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || stdout.trim().is_empty() {
        bail!(
            "无法从 PDF 提取进度计划文本表格：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let lines: Vec<&str> = stdout.lines().collect();
    let mut title_hint = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("PDF导入进度计划")
        .to_string();
    let re_ws = Regex::new(r"\s+").unwrap();
    for ln in lines.iter().take(12) {
        let s = ln.trim();
        if char_count(s) >= 6
            && (s.contains("进度计划") || s.contains("横道图"))
            && !s.contains("标识号")
            && !s.contains("大纲")
        {
            title_hint = re_ws.replace_all(s, " ").into_owned();
            break;
        }
    }

    let row_re = Regex::new(
        r"(?i)^\s*(\d+)\s+(\d+(?:\.\d+)*)\s+(.+?)\s+(\d+)\s*(?:d|天|工日|工作日|日)?\s+(\d{4}[/-]\d{1,2}[/-]\d{1,2})\s+(\d{4}[/-]\d{1,2}[/-]\d{1,2})(.*)$",
    )
    .unwrap();
    // Lookahead-free version matching trailing 2+ spaces or end of string
    let pred_prefix_re = Regex::new(
        r"(?i)^\s{0,14}((?:\d+(?:\.\d+)*(?:\s*(?:FS|SS|FF|SF)\s*(?:[+-]\s*\d+)?\s*(?:工作日|日历天|工日|天|日|d)?)?)(?:\s*[,，;；]\s*\d+(?:\.\d+)*(?:\s*(?:FS|SS|FF|SF)\s*(?:[+-]\s*\d+)?\s*(?:工作日|日历天|工日|天|日|d)?)?)*)(?:\s{2,}|$)",
    )
    .unwrap();
    let qty_tail_re = Regex::new(
        r"(?i)^(.*?)(?:\s*(m³|m²|㎡|m3|m2|km|m|项|座|根|榀|台|套|t|无)\s*(\d+(?:\.\d+)?)?|\s+(\d+(?:\.\d+)?))$",
    )
    .unwrap();
    let re_year = Regex::new(r"^20\d{2}$").unwrap();

    let mut matrix: Vec<Vec<String>> = vec![[
        "标识号",
        "大纲数字",
        "任务名称",
        "单位",
        "工程量",
        "工期",
        "开始时间",
        "完成时间",
        "前置任务",
    ]
    .into_iter()
    .map(|s| s.to_string())
    .collect()];

    for ln in lines {
        let Some(caps) = row_re.captures(ln) else {
            continue;
        };
        let seq_s = caps[1].to_string();
        let wbs_s = caps[2].to_string();
        let mid_clean = caps[3].trim();
        let dur_s = caps[4].to_string();
        let start_s = caps[5].to_string();
        let end_s = caps[6].to_string();
        let tail = &caps[7];

        let mut unit_s = String::new();
        let mut qty_s = String::new();
        let mut name_s = mid_clean.to_string();

        if let Some(mq) = qty_tail_re.captures(mid_clean) {
            if !mq[1].trim().is_empty() {
                if let Some(u_m) = mq.get(2) {
                    name_s = mq[1].trim().to_string();
                    if u_m.as_str() != "无" {
                        unit_s = u_m.as_str().to_string();
                    }
                    qty_s = mq
                        .get(3)
                        .map(|m| m.as_str().to_string())
                        .unwrap_or_default();
                } else if let Some(q4) = mq.get(4) {
                    if mid_clean.ends_with(&format!(" {}", q4.as_str())) {
                        name_s = mq[1].trim().to_string();
                        qty_s = q4.as_str().to_string();
                    }
                }
            }
        }

        let mut pred_s = String::new();
        if let Some(mp) = pred_prefix_re.captures(tail) {
            let cand = mp[1].trim();
            if !re_year.is_match(cand) {
                pred_s = cand.to_string();
            }
        }

        matrix.push(vec![
            seq_s, wbs_s, name_s, unit_s, qty_s, dur_s, start_s, end_s, pred_s,
        ]);
    }

    if matrix.len() <= 1 {
        bail!("该 PDF 为纯图形或扫描件，未检测到结构化进度计划表列（标识号/大纲/工期/开始/完成）");
    }

    let (proj, mut rep) =
        parse_tabular_rows_to_project(&matrix, &title_hint, auto_link, None, None, None)?;
    if let Some(obj) = rep.as_object_mut() {
        obj.insert("format".to_string(), json!("pdf-schedule-table"));
    }
    Ok((proj, rep))
}

pub fn parse_csv_or_tsv_text(text: &str) -> Vec<Vec<String>> {
    let first_line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let delim = if first_line.matches('\t').count() >= 1 {
        '\t'
    } else {
        ','
    };
    parse_csv_text(text, delim)
}

fn parse_csv_text(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == delim {
            row.push(cur.clone());
            cur.clear();
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(cur.clone());
            cur.clear();
            rows.push(row);
            row = Vec::new();
        } else if ch == '\n' {
            row.push(cur.clone());
            cur.clear();
            rows.push(row);
            row = Vec::new();
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        rows.push(row);
    }
    rows
}

pub fn import_msproject_xml_bytes(
    xml_bytes: &[u8],
    stem_fallback: &str,
) -> Result<ScheduleProject> {
    let mut reader = Reader::from_reader(xml_bytes);
    let mut buf = Vec::new();

    let mut proj_title = String::new();
    let mut proj_name = String::new();
    let mut proj_start = String::new();

    #[derive(Default, Clone)]
    struct RawXmlPred {
        pred_uid: String,
        rel_type: String,
        link_lag: String,
    }
    #[derive(Default, Clone)]
    struct RawXmlTask {
        uid: String,
        id: String,
        name: String,
        outline_level: String,
        duration: String,
        milestone: String,
        outline_number: String,
        wbs: String,
        notes: String,
        preds: Vec<RawXmlPred>,
    }

    let mut stack: Vec<String> = Vec::new();
    let mut cur_task: Option<RawXmlTask> = None;
    let mut cur_pred: Option<RawXmlPred> = None;
    let mut raw_tasks: Vec<RawXmlTask> = Vec::new();
    let mut cur_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(local_tag_name(e.name().as_ref())).into_owned();
                if tag == "Task" && stack.last().is_some_and(|p| p == "Tasks") {
                    cur_task = Some(RawXmlTask::default());
                } else if tag == "PredecessorLink" && cur_task.is_some() {
                    cur_pred = Some(RawXmlPred::default());
                }
                cur_text.clear();
                stack.push(tag);
            }
            Ok(Event::Text(e)) => {
                if let Ok(t) = e.xml_content() {
                    cur_text.push_str(&t);
                }
            }
            Ok(Event::GeneralRef(r)) => {
                if let Some(ch) = resolve_xml_ref(&r) {
                    cur_text.push(ch);
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(local_tag_name(e.name().as_ref())).into_owned();
                let val = cur_text.trim().to_string();
                let depth = stack.len();
                if let Some(ref mut pr) = cur_pred {
                    match tag.as_str() {
                        "PredecessorUID" => pr.pred_uid = val,
                        "Type" => pr.rel_type = val,
                        "LinkLag" => pr.link_lag = val,
                        "PredecessorLink" => {
                            if let Some(ref mut tk) = cur_task {
                                tk.preds.push(pr.clone());
                            }
                            cur_pred = None;
                        }
                        _ => {}
                    }
                } else if let Some(ref mut tk) = cur_task {
                    match tag.as_str() {
                        "UID" => tk.uid = val,
                        "ID" => tk.id = val,
                        "Name" => tk.name = val,
                        "OutlineLevel" => tk.outline_level = val,
                        "Duration" => tk.duration = val,
                        "Milestone" => tk.milestone = val,
                        "OutlineNumber" => tk.outline_number = val,
                        "WBS" => tk.wbs = val,
                        "Notes" => tk.notes = val,
                        "Task" => {
                            raw_tasks.push(tk.clone());
                            cur_task = None;
                        }
                        _ => {}
                    }
                } else if depth == 2 {
                    match tag.as_str() {
                        "Title" => proj_title = val,
                        "Name" => proj_name = val,
                        "StartDate" => proj_start = val,
                        _ => {}
                    }
                }
                stack.pop();
                cur_text.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if raw_tasks.is_empty() {
        bail!("MS Project XML 中未找到有效 <Tasks> 节点");
    }

    let title = if !proj_title.is_empty() {
        proj_title
    } else if !proj_name.is_empty() {
        proj_name
    } else {
        stem_fallback.to_string()
    };
    let start_raw = if proj_start.len() >= 10 {
        proj_start[..10].to_string()
    } else {
        "2027-03-01".to_string()
    };

    let re_pt_h = Regex::new(r"PT(\d+)H").unwrap();
    let re_p_d = Regex::new(r"P(\d+)D").unwrap();

    struct ParsedXmlItem {
        seq: usize,
        name: String,
        wbs: String,
        level: usize,
        duration: i32,
        milestone: bool,
        note: String,
        raw_preds: Vec<(String, String, i32)>,
    }

    let mut items: Vec<ParsedXmlItem> = Vec::new();
    let mut uid_to_seq: HashMap<String, usize> = HashMap::new();

    for tk in raw_tasks {
        let outline_lvl = tk.outline_level.parse::<usize>().unwrap_or(1);
        if tk.uid == "0" || tk.id == "0" || outline_lvl == 0 || tk.name.is_empty() {
            continue;
        }
        let seq = items.len() + 1;
        uid_to_seq.insert(tk.uid.clone(), seq);

        let dur_iso = if tk.duration.is_empty() {
            "PT40H0M0S"
        } else {
            tk.duration.as_str()
        };
        let days = if let Some(c) = re_p_d.captures(dur_iso) {
            c[1].parse::<i32>().unwrap_or(1)
        } else if let Some(c) = re_pt_h.captures(dur_iso) {
            let h = c[1].parse::<f64>().unwrap_or(8.0);
            py_round(h / 8.0).max(0) as i32
        } else {
            1
        };

        let ms = tk.milestone == "1" || days == 0;
        let wbs = if !tk.outline_number.is_empty() {
            tk.outline_number
        } else {
            tk.wbs
        };
        let mut raw_preds = Vec::new();
        for pl in tk.preds {
            if pl.pred_uid.is_empty() {
                continue;
            }
            let p_type = match pl.rel_type.as_str() {
                "0" => "FF",
                "1" | "" => "FS",
                "2" => "SF",
                "3" => "SS",
                _ => "FS",
            };
            let lag_tenths = pl.link_lag.parse::<i64>().unwrap_or(0);
            let lag_days = py_round(lag_tenths as f64 / 4800.0) as i32;
            raw_preds.push((pl.pred_uid, p_type.to_string(), lag_days));
        }

        items.push(ParsedXmlItem {
            seq,
            name: tk.name,
            wbs,
            level: outline_lvl.max(1),
            duration: if ms { 0 } else { days.max(1) },
            milestone: ms,
            note: tk.notes,
            raw_preds,
        });
    }

    let mut tasks = Vec::with_capacity(items.len());
    for item in items {
        let mut pred_tokens = Vec::new();
        for (p_uid, rel, lag) in item.raw_preds {
            if let Some(&tgt) = uid_to_seq.get(&p_uid) {
                if tgt > 0 {
                    let tok = if rel == "FS" && lag == 0 {
                        format!("{}", tgt)
                    } else if lag > 0 {
                        format!("{}{}+{}", tgt, rel, lag)
                    } else if lag < 0 {
                        format!("{}{}{}", tgt, rel, lag)
                    } else {
                        format!("{}{}", tgt, rel)
                    };
                    pred_tokens.push(tok);
                }
            }
        }
        tasks.push(ScheduleTask {
            seq: item.seq,
            name: item.name,
            wbs: item.wbs,
            level: item.level,
            duration: item.duration,
            predecessors: pred_tokens.join(", "),
            milestone: item.milestone,
            note: item.note,
            ..ScheduleTask::default()
        });
    }

    Ok(ScheduleProject {
        meta: ProjectMeta {
            project_name: title,
            start_date: start_raw,
            ..ProjectMeta::default()
        },
        tasks,
    })
}

pub fn import_msproject_xml(path: &Path) -> Result<ScheduleProject> {
    let bytes = fs::read(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MSProject");
    import_msproject_xml_bytes(&bytes, stem)
}

pub fn export_msproject_xml(sched: &ComputedSchedule, out_path: &Path) -> Result<PathBuf> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let esc = |s: &str| -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };

    let mut lines = vec![
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#.to_string(),
        format!(r#"<Project xmlns="{}">"#, MSP_NS),
        format!("  <Name>{}</Name>", esc(&sched.meta.project_name)),
        format!("  <Title>{}</Title>", esc(&sched.meta.project_name)),
        format!("  <StartDate>{}T08:00:00</StartDate>", sched.start_date),
        format!("  <FinishDate>{}T17:00:00</FinishDate>", sched.end_date),
        "  <CalendarUID>1</CalendarUID>".to_string(),
        "  <MinutesPerDay>480</MinutesPerDay>".to_string(),
        "  <MinutesPerWeek>3360</MinutesPerWeek>".to_string(),
        "  <DaysPerMonth>30</DaysPerMonth>".to_string(),
        "  <Tasks>".to_string(),
        "    <Task>".to_string(),
        "      <UID>0</UID><ID>0</ID>".to_string(),
        format!("      <Name>{}</Name>", esc(&sched.meta.project_name)),
        "      <OutlineLevel>0</OutlineLevel><Summary>1</Summary>".to_string(),
        "    </Task>".to_string(),
    ];

    for t in &sched.tasks {
        let hours = t.duration * 8;
        lines.extend([
            "    <Task>".to_string(),
            format!("      <UID>{}</UID>", t.seq),
            format!("      <ID>{}</ID>", t.seq),
            format!("      <Name>{}</Name>", esc(&t.name)),
            "      <Active>1</Active>".to_string(),
            "      <Manual>0</Manual>".to_string(),
            format!("      <WBS>{}</WBS>", esc(&t.wbs)),
            format!("      <OutlineNumber>{}</OutlineNumber>", esc(&t.wbs)),
            format!("      <OutlineLevel>{}</OutlineLevel>", t.level),
            format!("      <Start>{}T08:00:00</Start>", t.start_date),
            format!("      <Finish>{}T17:00:00</Finish>", t.end_date),
            format!("      <Duration>PT{}H0M0S</Duration>", hours),
            "      <DurationFormat>7</DurationFormat>".to_string(),
            format!(
                "      <Milestone>{}</Milestone>",
                if t.milestone { 1 } else { 0 }
            ),
            format!(
                "      <Summary>{}</Summary>",
                if t.is_summary { 1 } else { 0 }
            ),
            format!(
                "      <Critical>{}</Critical>",
                if t.is_critical { 1 } else { 0 }
            ),
        ]);

        if !t.note.is_empty() || !t.quantity.is_empty() {
            let mut parts = Vec::new();
            if !t.quantity.is_empty() {
                parts.push(format!("工程量:{}", t.quantity));
            }
            if !t.equipment.is_empty() {
                parts.push(t.equipment.clone());
            }
            if !t.note.is_empty() {
                parts.push(t.note.clone());
            }
            lines.push(format!("      <Notes>{}</Notes>", esc(&parts.join(" | "))));
        }

        for lk in &t.links {
            let m_type = match lk.rel.as_str() {
                "FF" => 0,
                "FS" => 1,
                "SF" => 2,
                "SS" => 3,
                _ => 1,
            };
            let lag_tenths = lk.lag * 4800;
            lines.extend([
                "      <PredecessorLink>".to_string(),
                format!("        <PredecessorUID>{}</PredecessorUID>", lk.target_seq),
                format!("        <Type>{}</Type>", m_type),
                "        <CrossProject>0</CrossProject>".to_string(),
                format!("        <LinkLag>{}</LinkLag>", lag_tenths),
                "        <LagFormat>7</LagFormat>".to_string(),
                "      </PredecessorLink>".to_string(),
            ]);
        }
        lines.push("    </Task>".to_string());
    }

    lines.push("  </Tasks>".to_string());
    lines.push("</Project>".to_string());
    fs::write(out_path, lines.join("\n"))?;
    Ok(out_path.to_path_buf())
}

pub fn export_open_gzp(
    project: &ScheduleProject,
    sched: &ComputedSchedule,
    out_path: &Path,
) -> Result<PathBuf> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_xml = std::env::temp_dir().join(format!(
        "openzebra_gzp_xml_{}_{}.xml",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let _ = export_msproject_xml(sched, &tmp_xml);
    let xml_bytes = fs::read(&tmp_xml).unwrap_or_default();
    let _ = fs::remove_file(&tmp_xml);

    let file = File::create(out_path)?;
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zw.start_file("project.json", opts)?;
    zw.write_all(serde_json::to_string_pretty(&project.to_json_value())?.as_bytes())?;

    if !xml_bytes.is_empty() {
        zw.start_file("schedule.xml", opts)?;
        zw.write_all(&xml_bytes)?;
    }

    zw.start_file("manifest.json", opts)?;
    zw.write_all(
        serde_json::to_string_pretty(&json!({
            "container": "open-zebra-gzp/v2.7",
            "project_name": sched.meta.project_name,
            "task_count": sched.tasks.len(),
            "start_date": sched.start_date,
            "end_date": sched.end_date,
        }))?
        .as_bytes(),
    )?;
    zw.finish()?;
    Ok(out_path.to_path_buf())
}

fn read_pb_varint(buf: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while pos < buf.len() && shift < 64 {
        let b = buf[pos];
        pos += 1;
        val |= ((b & 0x7f) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some((val, pos));
        }
        shift += 7;
    }
    None
}

fn detect_glodon_drm_v2_envelope(raw: &[u8]) -> Option<u64> {
    if raw.len() < 28 || raw[0] != 0x08 || raw[1] != 0x02 || raw[2] != 0x12 {
        return None;
    }
    let (hdr_len, mut pos) = read_pb_varint(raw, 3)?;
    let hdr_end = pos.checked_add(hdr_len as usize)?;
    if hdr_end > raw.len() {
        return None;
    }
    let mut uncomp_bytes = 0u64;
    while pos < hdr_end {
        let (tag, p1) = read_pb_varint(raw, pos)?;
        pos = p1;
        match (tag >> 3, tag & 7) {
            (1, 0) => {
                let (v, p2) = read_pb_varint(raw, pos)?;
                uncomp_bytes = v;
                pos = p2;
            }
            (_, 0) => {
                let (_, p2) = read_pb_varint(raw, pos)?;
                pos = p2;
            }
            (_, 2) => {
                let (ln, p2) = read_pb_varint(raw, pos)?;
                pos = p2.checked_add(ln as usize)?;
            }
            _ => return None,
        }
    }
    Some(uncomp_bytes)
}

fn parse_gzp_payload_bytes(
    payload: &[u8],
    stem: &str,
    auto_link: bool,
    fmt_prefix: &str,
) -> Option<(ScheduleProject, Value)> {
    let trimmed = payload
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &payload[i..])
        .unwrap_or(&[]);
    if trimmed.starts_with(b"{") {
        if let Ok(val) = serde_json::from_slice::<Value>(trimmed) {
            let proj = ScheduleProject::from_json(&val);
            if !proj.tasks.is_empty() {
                return Some((
                    proj.clone(),
                    json!({"format": format!("{}-json", fmt_prefix), "imported_tasks": proj.tasks.len()}),
                ));
            }
        }
    }
    if trimmed.starts_with(b"<") {
        if let Ok(proj) = import_msproject_xml_bytes(payload, stem) {
            return Some((
                proj.clone(),
                json!({"format": format!("{}-xml", fmt_prefix), "imported_tasks": proj.tasks.len()}),
            ));
        }
    }
    if let Ok(txt) = std::str::from_utf8(payload) {
        if txt.lines().count() >= 2 && (txt.contains('\t') || txt.contains(',')) {
            let rows = parse_csv_or_tsv_text(txt);
            if let Ok((proj, mut rep)) =
                parse_tabular_rows_to_project(&rows, stem, auto_link, None, None, None)
            {
                if !proj.tasks.is_empty() {
                    if let Some(obj) = rep.as_object_mut() {
                        obj.insert("format".to_string(), json!(format!("{}-csv", fmt_prefix)));
                    }
                    return Some((proj, rep));
                }
            }
        }
    }
    None
}

fn probe_import_zebra_gzp(path: &Path, auto_link: bool) -> Result<(ScheduleProject, Value)> {
    let raw = fs::read(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("斑马进度");

    if raw.starts_with(b"PK\x03\x04") {
        // Check if the .gzp itself is an OOXML .xlsx workbook renamed to .gzp
        if let Ok(mut zf) = ZipArchive::new(Cursor::new(&raw)) {
            if zf.by_name("xl/workbook.xml").is_ok() {
                let (rows, forms, ex_rows, hid) = read_xlsx_sheet_rich(path)?;
                let (proj, mut rep) = parse_tabular_rows_to_project(
                    &rows,
                    stem,
                    auto_link,
                    Some(&forms),
                    Some(&ex_rows),
                    Some(&hid),
                )?;
                if let Some(obj) = rep.as_object_mut() {
                    obj.insert("format".to_string(), json!("gzp-xlsx"));
                }
                return Ok((proj, rep));
            }
            // Prefer project.json first, then .xml / .xlsx / .csv / .sqlite inside zip
            if let Ok(mut pjson) = zf.by_name("project.json") {
                let mut buf = Vec::new();
                if pjson.read_to_end(&mut buf).is_ok() {
                    if let Some(res) = parse_gzp_payload_bytes(&buf, stem, auto_link, "gzp-zip") {
                        return Ok(res);
                    }
                }
            }
            for i in 0..zf.len() {
                if let Ok(mut entry) = zf.by_index(i) {
                    let low = entry.name().to_ascii_lowercase();
                    if low == "manifest.json" {
                        continue;
                    }
                    let mut buf = Vec::new();
                    if entry.read_to_end(&mut buf).is_ok() {
                        if low.ends_with(".json") || low.ends_with(".xml") || low.ends_with(".csv") || low.ends_with(".tsv") {
                            if let Some(res) = parse_gzp_payload_bytes(&buf, stem, auto_link, "gzp-zip") {
                                return Ok(res);
                            }
                        } else if low.ends_with(".xlsx") {
                            let tmp_xlsx = std::env::temp_dir().join(format!(
                                "openzebra_gzp_inner_{}_{}.xlsx",
                                std::process::id(),
                                i
                            ));
                            if fs::write(&tmp_xlsx, &buf).is_ok() {
                                let res = import_schedule_file(&tmp_xlsx, auto_link);
                                let _ = fs::remove_file(&tmp_xlsx);
                                if let Ok((proj, mut rep)) = res {
                                    if let Some(obj) = rep.as_object_mut() {
                                        obj.insert("format".to_string(), json!("gzp-zip-xlsx"));
                                    }
                                    return Ok((proj, rep));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Check GZIP-compressed .gzp (0x1f 0x8b)
    if raw.starts_with(&[0x1f, 0x8b]) {
        let mut dec = GzDecoder::new(Cursor::new(&raw));
        let mut out = Vec::new();
        if dec.read_to_end(&mut out).is_ok() {
            if let Some(res) = parse_gzp_payload_bytes(&out, stem, auto_link, "gzp-gzip") {
                return Ok(res);
            }
        }
    }

    // Check ZLIB-compressed .gzp (0x78 0x01 / 0x78 0x5e / 0x78 0x9c / 0x78 0xda)
    if raw.len() > 2 && raw[0] == 0x78 && matches!(raw[1], 0x01 | 0x5e | 0x9c | 0xda) {
        let mut dec = ZlibDecoder::new(Cursor::new(&raw));
        let mut out = Vec::new();
        if dec.read_to_end(&mut out).is_ok() {
            if let Some(res) = parse_gzp_payload_bytes(&out, stem, auto_link, "gzp-zlib") {
                return Ok(res);
            }
        }
    }

    if let Some(res) = parse_gzp_payload_bytes(&raw, stem, auto_link, "gzp") {
        return Ok(res);
    }

    if raw.starts_with(b"SQLite format 3") {
        let conn = Connection::open(path)?;
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
        let tables: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .flatten()
            .collect();
        for tb in tables {
            let mut cstmt =
                conn.prepare(&format!("PRAGMA table_info('{}')", tb.replace('\'', "''")))?;
            let cols: Vec<String> = cstmt
                .query_map([], |r| r.get::<_, String>(1))?
                .flatten()
                .collect();
            let has_task_col = cols.iter().any(|c| {
                let cl = c.to_ascii_lowercase();
                cl.contains("name") || c.contains("名称") || c.contains("工序") || c.contains("任务")
            });
            if cols.len() >= 2 && has_task_col {
                let mut dstmt =
                    conn.prepare(&format!("SELECT * FROM '{}'", tb.replace('\'', "''")))?;
                let col_cnt = cols.len();
                let mut matrix = vec![cols];
                let mut rows = dstmt.query([])?;
                while let Some(r) = rows.next()? {
                    let mut rv = Vec::with_capacity(col_cnt);
                    for ci in 0..col_cnt {
                        let s = r
                            .get_ref(ci)
                            .ok()
                            .map(|v| match v {
                                rusqlite::types::ValueRef::Null => String::new(),
                                rusqlite::types::ValueRef::Integer(i) => i.to_string(),
                                rusqlite::types::ValueRef::Real(f) => fmt_g(f),
                                rusqlite::types::ValueRef::Text(t) => {
                                    String::from_utf8_lossy(t).into_owned()
                                }
                                rusqlite::types::ValueRef::Blob(_) => String::new(),
                            })
                            .unwrap_or_default();
                        rv.push(s);
                    }
                    matrix.push(rv);
                }
                if matrix.len() > 1 {
                    let (proj, mut rep) =
                        parse_tabular_rows_to_project(&matrix, stem, auto_link, None, None, None)?;
                    if let Some(obj) = rep.as_object_mut() {
                        obj.insert("format".to_string(), json!("gzp-sqlite"));
                    }
                    return Ok((proj, rep));
                }
            }
        }
    }

    if let Some(uncomp_bytes) = detect_glodon_drm_v2_envelope(&raw) {
        let kb = (uncomp_bytes as f64 / 1024.0).round() as u64;
        bail!(
            "检测到广联达斑马云端账号加密容器 v2（原始未压缩进度数据约 {} KB）；受账号加密保护无法直接脱壳，请在斑马中点击「文件 → 导出 → Project(.xml) 或 Excel(.xlsx)」后拖入即可 100% 无损还原全部工序与逻辑链。",
            kb.max(1)
        );
    }

    bail!("该 .gzp 文件采用了私有二进制加密封装；请在斑马或 Project 中将其导出为 Excel (.xlsx) 或 Project (.xml)，直接拖入即可 1 秒无损转换。")
}

pub fn import_schedule_file(path: &Path, auto_link: bool) -> Result<(ScheduleProject, Value)> {
    import_schedule_file_with_domain(path, auto_link, None)
}

pub fn import_schedule_file_with_domain(
    path: &Path,
    auto_link: bool,
    domain_override: Option<&str>,
) -> Result<(ScheduleProject, Value)> {
    let (mut proj, rep) = import_schedule_file_inner(path, auto_link)?;
    if let Some(dom) = domain_override.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        proj.meta.apply_domain_override(dom);
    } else if proj.meta.domain != "construction" {
        let cur = proj.meta.domain.clone();
        proj.meta.apply_domain_override(&cur);
    }
    Ok((proj, rep))
}

fn import_schedule_file_inner(path: &Path, auto_link: bool) -> Result<(ScheduleProject, Value)> {
    if !path.is_file() {
        bail!("文件不存在：{}", path.display());
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("导入施工进度计划");

    match ext.as_str() {
        "json" => {
            let txt = fs::read_to_string(path)?;
            let val: Value = serde_json::from_str(&txt)?;
            let proj = ScheduleProject::from_json(&val);
            let cnt = proj.tasks.len();
            Ok((
                proj,
                json!({"format": "json", "imported_tasks": cnt, "auto_linked_tasks": 0}),
            ))
        }
        "xlsx" => {
            let (rows, forms, ex_rows, hid) = read_xlsx_sheet_rich(path)?;
            let (proj, mut rep) = parse_tabular_rows_to_project(
                &rows,
                stem,
                auto_link,
                Some(&forms),
                Some(&ex_rows),
                Some(&hid),
            )?;
            if let Some(obj) = rep.as_object_mut() {
                obj.insert("format".to_string(), json!("xlsx"));
            }
            Ok((proj, rep))
        }
        "xls" => {
            let soffice = ["libreoffice", "soffice"]
                .into_iter()
                .find(|cmd| Command::new(cmd).arg("--version").output().is_ok())
                .ok_or_else(|| {
                    anyhow!("解析老版二进制 .xls 需要系统安装 LibreOffice，或请先另存为 .xlsx")
                })?;
            let tmp_dir = std::env::temp_dir().join(format!(
                "openzebra_xls_{}_{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            fs::create_dir_all(&tmp_dir)?;
            let status = Command::new(soffice)
                .args(["--headless", "--convert-to", "xlsx", "--outdir"])
                .arg(&tmp_dir)
                .arg(path)
                .status();
            let res = (|| -> Result<(ScheduleProject, Value)> {
                if !status.is_ok_and(|s| s.success()) {
                    bail!("LibreOffice 转换 .xls 失败");
                }
                let converted = fs::read_dir(&tmp_dir)?
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.extension().and_then(|s| s.to_str()) == Some("xlsx"))
                    .ok_or_else(|| anyhow!("未能将 .xls 转换为 .xlsx"))?;
                let (mut proj, mut rep) = import_schedule_file(&converted, auto_link)?;
                if proj.meta.project_name.is_empty() {
                    proj.meta.project_name = stem.to_string();
                }
                if let Some(obj) = rep.as_object_mut() {
                    obj.insert("format".to_string(), json!("xls"));
                }
                Ok((proj, rep))
            })();
            let _ = fs::remove_dir_all(&tmp_dir);
            res
        }
        "pdf" => import_pdf_schedule_table(path, auto_link),
        "mmd" | "mermaid" => {
            let txt = fs::read_to_string(path)?;
            let proj = crate::domain_toolkits::import_mermaid_gantt(&txt)?;
            let cnt = proj.tasks.len();
            Ok((
                proj,
                json!({"format": "mermaid-gantt", "imported_tasks": cnt, "auto_linked_tasks": 0}),
            ))
        }
        "csv" | "tsv" | "txt" | "md" => {
            let raw_bytes = fs::read(path)?;
            let stripped_bom = raw_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw_bytes);
            let text = match std::str::from_utf8(stripped_bom) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    let (cow, _, _) = GB18030.decode(stripped_bom);
                    cow.into_owned()
                }
            };
            let trimmed_low = text.trim_start().to_ascii_lowercase();
            if trimmed_low.starts_with("gantt")
                || trimmed_low.starts_with("```mermaid")
                || text.lines().any(|l| l.trim().eq_ignore_ascii_case("gantt"))
            {
                let proj = crate::domain_toolkits::import_mermaid_gantt(&text)?;
                let cnt = proj.tasks.len();
                return Ok((
                    proj,
                    json!({"format": "mermaid-gantt", "imported_tasks": cnt, "auto_linked_tasks": 0}),
                ));
            }
            let first_line = text.lines().next().unwrap_or("");
            let delim = if ext == "tsv" || first_line.matches('\t').count() >= 2 {
                '\t'
            } else {
                ','
            };
            let rows = parse_csv_text(&text, delim);
            let (proj, mut rep) =
                parse_tabular_rows_to_project(&rows, stem, auto_link, None, None, None)?;
            if let Some(obj) = rep.as_object_mut() {
                obj.insert("format".to_string(), json!(ext));
            }
            Ok((proj, rep))
        }
        "mpp" => import_msproject_mpp(path),
        "xer" => import_primavera_xer(path, auto_link),
        "xml" => {
            let proj = import_msproject_xml(path)?;
            let cnt = proj.tasks.len();
            Ok((
                proj,
                json!({"format": "msproject-xml", "imported_tasks": cnt, "auto_linked_tasks": 0}),
            ))
        }
        "gzp" | "zpet" => probe_import_zebra_gzp(path, auto_link),
        _ => bail!(
            "暂不支持的文件后缀 .{}（支持 .mpp [MS Project] / .xer [Primavera P6] / .xlsx / .xls / .csv / .mmd [Mermaid] / .xml / .pdf / .json）",
            ext
        ),
    }
}
