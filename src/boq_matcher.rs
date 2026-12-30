//! Module A (Part 2): Bill of Quantities (`工程量清单 BoQ`) Smart Parser & Semantic Task Matcher.
//!
//! Parses multi-sheet Excel (`.xlsx`), `.csv`, `.tsv`, or pasted tabular BoQ sheets from Glodon GCCP /
//! bidding quantity schedules and automatically fuzzy-matches & attaches concrete (`m³`), earthwork (`m³`),
//! rebar/steel (`t`), cement/grout (`t`), waterproof/surface (`m²`), masonry (`m³`), and linear (`m`)
//! quantities onto `ScheduleProject` tasks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{bail, Result};
use encoding_rs::GB18030;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cpm::{
    canonical_intensity_meta, classify_engineering_category, compute_schedule,
    normalize_resource_unit,
};
use crate::importers::{parse_csv_or_tsv_text, read_xlsx_all_sheets_rows};
use crate::models::{ScheduleProject, TaskResourceItem};
use crate::util::fmt_g;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BoqRawItem {
    pub row_index: usize,
    pub code: String,
    pub name: String,
    pub spec: String,
    pub unit: String,
    pub quantity: f64,
    pub category: String,
    pub target_hint: String,
    pub station_range: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BoqMatchedItem {
    pub row_index: usize,
    pub code: String,
    pub name: String,
    pub spec: String,
    pub category: String,
    pub category_label: String,
    pub unit: String,
    pub quantity: f64,
    pub matched_task_seq: usize,
    pub matched_task_name: String,
    pub confidence_pct: u8,
    pub match_reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoqMatchReport {
    pub total_items: usize,
    pub matched_items: usize,
    pub unmatched_items: usize,
    pub category_totals: BTreeMap<String, f64>,
    pub items: Vec<BoqMatchedItem>,
}

impl BoqMatchReport {
    pub fn to_json_value(&self) -> Value {
        json!({
            "total_items": self.total_items,
            "matched_items": self.matched_items,
            "unmatched_items": self.unmatched_items,
            "category_totals": self.category_totals,
            "items": self.items,
        })
    }
}

/// Parse station notation like `K0+000~K0+600`, `ZK1+120-ZK1+450`, `DK0+050～DK0+650` into `(start_m, end_m)`.
pub fn parse_station_range_m(text: &str) -> Option<(f64, f64)> {
    static RE_ST: OnceLock<Regex> = OnceLock::new();
    let re = RE_ST.get_or_init(|| {
        Regex::new(
            r"(?i)[A-Z]{0,3}\s*(\d+)\s*\+\s*(\d+(?:\.\d+)?)\s*(?:[~～\-—至到]+)\s*[A-Z]{0,3}\s*(\d+)\s*\+\s*(\d+(?:\.\d+)?)",
        )
        .unwrap()
    });
    let caps = re.captures(text)?;
    let k1 = caps[1].parse::<f64>().ok()?;
    let m1 = caps[2].parse::<f64>().ok()?;
    let k2 = caps[3].parse::<f64>().ok()?;
    let m2 = caps[4].parse::<f64>().ok()?;
    let s1 = k1 * 1000.0 + m1;
    let s2 = k2 * 1000.0 + m2;
    Some(if s1 <= s2 { (s1, s2) } else { (s2, s1) })
}

fn parse_qty_with_embedded_unit(raw_qty: &str, raw_unit: &str) -> Option<(f64, String)> {
    let cleaned_q = raw_qty
        .trim()
        .replace([',', '，', ' '], "")
        .replace("约", "");
    if cleaned_q.is_empty() {
        return None;
    }

    static RE_NUM_UNIT: OnceLock<Regex> = OnceLock::new();
    let re = RE_NUM_UNIT.get_or_init(|| {
        Regex::new(r"^([+-]?\d+(?:\.\d+)?)\s*(万)?\s*([A-Za-z㎡³²项座根束榀台套处个孔延米方吨千克公斤tkgm]*)$")
            .unwrap()
    });

    let caps = re.captures(&cleaned_q)?;
    let mut val = caps[1].parse::<f64>().ok()?;
    if val <= 0.0 {
        return None;
    }
    let has_wan = caps.get(2).is_some_and(|m| !m.as_str().is_empty());
    let emb_u = caps.get(3).map(|m| m.as_str()).unwrap_or("");

    let mut u_str = if !raw_unit.trim().is_empty() {
        raw_unit.trim().to_string()
    } else {
        emb_u.to_string()
    };

    if has_wan || u_str.starts_with('万') {
        val *= 10000.0;
        u_str = u_str.trim_start_matches('万').to_string();
    }
    if u_str.eq_ignore_ascii_case("km") || u_str == "公里" || u_str == "千米" {
        val *= 1000.0;
        u_str = "m".to_string();
    }

    let mut norm_u = normalize_resource_unit(&u_str);
    if norm_u == "kg" {
        val /= 1000.0;
        norm_u = "t".to_string();
    }
    if norm_u.is_empty() {
        norm_u = "项".to_string();
    }
    Some(((val * 100.0).round() / 100.0, norm_u))
}

fn is_summary_or_noise_boq_name(name: &str) -> bool {
    let s = name.trim();
    if s.is_empty() {
        return true;
    }
    let skip_exact = [
        "合计",
        "小计",
        "总计",
        "汇总",
        "本页小计",
        "分部小计",
        "综合合价",
        "规费",
        "税金",
        "安全文明施工费",
        "措施项目",
        "项目名称",
        "清单名称",
    ];
    skip_exact
        .iter()
        .any(|&k| s == k || s.starts_with("合计") || s.ends_with("小计"))
}

pub fn parse_boq_tabular_rows(rows: &[Vec<String>]) -> Vec<BoqRawItem> {
    if rows.is_empty() {
        return Vec::new();
    }

    let mut header_idx: Option<usize> = None;
    let mut col_code: Option<usize> = None;
    let mut col_name: Option<usize> = None;
    let mut col_spec: Option<usize> = None;
    let mut col_unit: Option<usize> = None;
    let mut col_qty: Option<usize> = None;
    let mut col_hint: Option<usize> = None;

    for (r_i, row) in rows.iter().take(15).enumerate() {
        let mut c_name = None;
        let mut c_qty = None;
        let mut c_unit = None;
        let mut c_code = None;
        let mut c_spec = None;
        let mut c_hint = None;

        for (c_i, cell) in row.iter().enumerate() {
            let h = cell.trim().replace([' ', '\n', '\r', '\t'], "");
            let h_low = h.to_ascii_lowercase();
            if h.is_empty() {
                continue;
            }
            if c_hint.is_none()
                && (h.contains("关联工序")
                    || h.contains("对应工序")
                    || h.contains("工序序号")
                    || h_low == "task_seq"
                    || h_low == "wbs")
            {
                c_hint = Some(c_i);
            } else if c_code.is_none()
                && (h.contains("项目编码")
                    || h.contains("清单编码")
                    || h.contains("定额号")
                    || h.contains("子目号")
                    || h == "编码"
                    || h_low == "code")
            {
                c_code = Some(c_i);
            } else if c_name.is_none()
                && (h.contains("项目名称")
                    || h.contains("清单名称")
                    || h.contains("子目名称")
                    || h.contains("分项名称")
                    || h.contains("材料名称")
                    || h.contains("工序名称")
                    || h == "名称"
                    || h_low == "name")
            {
                c_name = Some(c_i);
            } else if c_spec.is_none()
                && (h.contains("项目特征")
                    || h.contains("特征描述")
                    || h.contains("施工部位")
                    || h.contains("规格型号")
                    || h == "部位"
                    || h == "备注"
                    || h_low == "spec")
            {
                c_spec = Some(c_i);
            } else if c_unit.is_none()
                && (h.contains("计量单位") || h == "单位" || h_low == "unit")
            {
                c_unit = Some(c_i);
            } else if c_qty.is_none()
                && (h.contains("工程量")
                    || h.contains("清单量")
                    || h.contains("设计量")
                    || h == "数量"
                    || h_low == "qty"
                    || h_low == "quantity")
            {
                c_qty = Some(c_i);
            }
        }

        if c_name.is_some() && c_qty.is_some() {
            header_idx = Some(r_i);
            col_code = c_code;
            col_name = c_name;
            col_spec = c_spec;
            col_unit = c_unit;
            col_qty = c_qty;
            col_hint = c_hint;
            break;
        }
    }

    let mut out = Vec::new();
    let start_row = header_idx.map(|i| i + 1).unwrap_or(0);

    for (r_offset, row) in rows.iter().enumerate().skip(start_row) {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let get_c = |opt: Option<usize>| -> String {
            opt.and_then(|idx| row.get(idx))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };

        let (code, name, spec, unit_raw, qty_raw, hint) = if header_idx.is_some() {
            (
                get_c(col_code),
                get_c(col_name),
                get_c(col_spec),
                get_c(col_unit),
                get_c(col_qty),
                get_c(col_hint),
            )
        } else {
            // Headerless smart inference: find first non-numeric text cell as name, unit cell, numeric cell
            let non_empty: Vec<&str> = row.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            if non_empty.len() < 2 {
                continue;
            }
            let mut h_hint = String::new();
            let mut idx0 = 0usize;
            if non_empty.len() >= 3 && non_empty[0].chars().all(|c| c.is_ascii_digit() || c == '.') {
                h_hint = non_empty[0].to_string();
                idx0 = 1;
            }
            let cand_name = non_empty.get(idx0).copied().unwrap_or("").to_string();
            if non_empty.len() - idx0 >= 3 {
                // Check whether [name, unit, qty] or [name, qty, unit]
                let a = non_empty[idx0 + 1];
                let b = non_empty[idx0 + 2];
                if parse_qty_with_embedded_unit(b, a).is_some()
                    && a.chars().all(|c| !c.is_ascii_digit() || c == '2' || c == '3')
                {
                    (String::new(), cand_name, String::new(), a.to_string(), b.to_string(), h_hint)
                } else {
                    (String::new(), cand_name, String::new(), b.to_string(), a.to_string(), h_hint)
                }
            } else {
                (
                    String::new(),
                    cand_name,
                    String::new(),
                    String::new(),
                    non_empty.get(idx0 + 1).copied().unwrap_or("").to_string(),
                    h_hint,
                )
            }
        };

        if is_summary_or_noise_boq_name(&name) {
            continue;
        }
        let Some((qty_val, norm_u)) = parse_qty_with_embedded_unit(&qty_raw, &unit_raw) else {
            continue;
        };

        let combined_desc = if spec.is_empty() {
            name.clone()
        } else {
            format!("{} {}", name, spec)
        };
        let cat = classify_engineering_category(&combined_desc, &name, &norm_u);
        let st_range = parse_station_range_m(&combined_desc);

        out.push(BoqRawItem {
            row_index: r_offset + 1,
            code,
            name,
            spec,
            unit: norm_u,
            quantity: qty_val,
            category: cat,
            target_hint: hint,
            station_range: st_range,
        });
    }

    out
}

pub fn parse_boq_file(path: &Path) -> Result<Vec<BoqRawItem>> {
    if !path.is_file() {
        bail!("工程量清单文件不存在：{}", path.display());
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "xlsx" => {
            let sheets = read_xlsx_all_sheets_rows(path)?;
            let mut all_items = Vec::new();
            for (_sname, rows) in sheets {
                let parsed = parse_boq_tabular_rows(&rows);
                all_items.extend(parsed);
            }
            if all_items.is_empty() {
                bail!("未在 Excel 工作簿中识别到有效工程量清单行（需包含项目名称与数量/工程量列）");
            }
            Ok(all_items)
        }
        "csv" | "tsv" | "txt" => {
            let raw = fs::read(path)?;
            let stripped = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
            let text = match std::str::from_utf8(stripped) {
                Ok(s) => s.to_string(),
                Err(_) => GB18030.decode(stripped).0.into_owned(),
            };
            let rows = parse_csv_or_tsv_text(&text);
            let items = parse_boq_tabular_rows(&rows);
            if items.is_empty() {
                bail!("未在清单文本中识别到有效的工程量条目");
            }
            Ok(items)
        }
        "json" => {
            let txt = fs::read_to_string(path)?;
            let val: Value = serde_json::from_str(&txt)?;
            let arr = val
                .get("items")
                .and_then(|v| v.as_array())
                .or_else(|| val.as_array())
                .cloned()
                .unwrap_or_default();
            let mut rows = vec![vec![
                "清单编码".to_string(),
                "项目名称".to_string(),
                "项目特征".to_string(),
                "单位".to_string(),
                "工程量".to_string(),
                "关联工序".to_string(),
            ]];
            for it in arr {
                if let Some(m) = it.as_object() {
                    let gs = |k: &str| -> String {
                        m.get(k)
                            .map(|v| match v {
                                Value::String(s) => s.clone(),
                                Value::Number(n) => n.to_string(),
                                _ => String::new(),
                            })
                            .unwrap_or_default()
                    };
                    rows.push(vec![
                        gs("code"),
                        gs("name"),
                        gs("spec"),
                        gs("unit"),
                        gs("quantity").or_non_empty(gs("qty")),
                        gs("target_seq").or_non_empty(gs("wbs")),
                    ]);
                }
            }
            Ok(parse_boq_tabular_rows(&rows))
        }
        _ => bail!("工程量清单仅支持 .xlsx / .csv / .tsv / .txt / .json 格式"),
    }
}

trait OrNonEmpty {
    fn or_non_empty(self, fallback: Self) -> Self;
}

impl OrNonEmpty for String {
    fn or_non_empty(self, fallback: Self) -> Self {
        if self.trim().is_empty() {
            fallback
        } else {
            self
        }
    }
}

fn extract_concept_tags(text: &str) -> HashSet<&'static str> {
    let groups: &[(&str, &[&str])] = &[
        ("portal_slope", &["洞口", "边仰坡", "刷坡", "截水沟", "套拱", "明洞"]),
        ("pipe_roof", &["管棚", "导向墙", "超前小导管", "超前支护", "超前预注浆"]),
        ("tunnel_excav", &["洞挖", "石方洞挖", "钻爆", "光面爆破", "掘进", "掌子面", "上台阶", "下台阶", "出渣"]),
        ("shotcrete_support", &["初支", "初期支护", "喷射混凝土", "喷射砼", "湿喷", "喷锚", "锚杆", "钢筋网", "钢拱架", "格栅"]),
        ("invert_concrete", &["仰拱", "仰拱填充", "底板浇筑", "底板混凝土", "底板砼", "垫层"]),
        ("waterproof", &["防水板", "EVA", "土工布", "止水带", "止水条", "防排水", "盲管", "防水卷材"]),
        ("lining_concrete", &["二衬", "二次衬砌", "模筑混凝土", "模筑砼", "拱墙衬砌", "衬砌台车", "衬砌"]),
        ("grouting", &["回填灌浆", "固结灌浆", "帷幕灌浆", "注浆", "压浆"]),
        ("pit_pile", &["灌注桩", "围护桩", "排桩", "旋喷桩", "搅拌桩", "止水帷幕", "地连墙", "连续墙"]),
        ("strut_beam", &["冠梁", "腰梁", "内支撑", "砼支撑", "钢支撑", "连系梁"]),
        ("earthwork_open", &["土方开挖", "基坑土方", "分层开挖", "土石方开挖", "清表", "路基挖方", "回填土"]),
        ("rebar_work", &["钢筋制安", "钢筋绑扎", "HRB400", "HPB300", "钢筋笼", "钢筋加工"]),
        ("steel_struct", &["钢柱", "钢梁", "主刚架", "吊车梁", "檩条", "压型钢板", "高强螺栓", "钢结构"]),
        ("building_frame", &["主体结构", "标准层", "高支模", "剪力墙", "梁板柱", "顶板", "地下室结构"]),
        ("masonry_decor", &["砌筑", "加气块", "砌体", "抹灰", "构造柱", "装修", "门窗"]),
        ("road_pave", &["水稳", "水泥稳定", "级配碎石", "沥青", "透层", "粘层", "上面层", "下面层", "雨水", "污水", "管网"]),
    ];

    let mut tags = HashSet::new();
    for &(tag, kws) in groups {
        if kws.iter().any(|kw| text.contains(kw)) {
            tags.insert(tag);
        }
    }
    tags
}

fn char_bigrams(s: &str) -> HashSet<(char, char)> {
    let clean: Vec<char> = s
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '（' | '）' | '(' | ')' | '、' | '，' | ',' | '·' | '-' | '_'))
        .collect();
    let mut out = HashSet::new();
    for w in clean.windows(2) {
        out.insert((w[0], w[1]));
    }
    out
}

pub fn match_boq_to_project(project: &ScheduleProject, boq_items: &[BoqRawItem]) -> BoqMatchReport {
    let sched = compute_schedule(project);
    let parent_names: HashMap<usize, String> = sched
        .tasks
        .iter()
        .map(|t| (t.seq, t.name.clone()))
        .collect();

    struct CandidateLeaf {
        seq: usize,
        wbs: String,
        name: String,
        full_context: String,
        concepts: HashSet<&'static str>,
        bigrams: HashSet<(char, char)>,
        station_range: Option<(f64, f64)>,
        existing_cats: HashSet<String>,
    }

    let candidates: Vec<CandidateLeaf> = sched
        .tasks
        .iter()
        .filter(|t| !t.is_summary && !t.milestone)
        .map(|t| {
            let p_name = if t.parent_seq > 0 {
                parent_names.get(&t.parent_seq).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            let ctx = format!("{} {} {}", p_name, t.name, t.note);
            let concepts = extract_concept_tags(&ctx);
            let bigrams = char_bigrams(&format!("{} {}", t.name, p_name));
            let st = project
                .tasks
                .get(t.seq - 1)
                .and_then(|rt| match (rt.station_start_m, rt.station_end_m) {
                    (Some(a), Some(b)) => Some(if a <= b { (a, b) } else { (b, a) }),
                    _ => None,
                })
                .or_else(|| parse_station_range_m(&ctx));
            let mut ex_cats: HashSet<String> = t.resources.iter().map(|r| r.category.clone()).collect();
            ex_cats.insert(classify_engineering_category(&t.name, "", &t.unit));
            CandidateLeaf {
                seq: t.seq,
                wbs: t.wbs.clone(),
                name: t.name.clone(),
                full_context: ctx,
                concepts,
                bigrams,
                station_range: st,
                existing_cats: ex_cats,
            }
        })
        .collect();

    let mut matched_list = Vec::with_capacity(boq_items.len());
    let mut category_totals: BTreeMap<String, f64> = BTreeMap::new();
    let mut matched_cnt = 0usize;

    for item in boq_items {
        *category_totals.entry(item.category.clone()).or_insert(0.0) += item.quantity;
        let (cat_label, _, _, _) = canonical_intensity_meta(&item.category, &item.unit);

        if candidates.is_empty() {
            matched_list.push(BoqMatchedItem {
                row_index: item.row_index,
                code: item.code.clone(),
                name: item.name.clone(),
                spec: item.spec.clone(),
                category: item.category.clone(),
                category_label: cat_label,
                unit: item.unit.clone(),
                quantity: item.quantity,
                matched_task_seq: 0,
                matched_task_name: String::new(),
                confidence_pct: 0,
                match_reason: "进度表中无可用作业工序".to_string(),
            });
            continue;
        }

        // 1. Check explicit seq / WBS hint
        let hint_trim = item.target_hint.trim();
        if !hint_trim.is_empty() {
            if let Some(cand) = candidates.iter().find(|c| {
                c.wbs == hint_trim || hint_trim.parse::<usize>().ok() == Some(c.seq)
            }) {
                matched_cnt += 1;
                matched_list.push(BoqMatchedItem {
                    row_index: item.row_index,
                    code: item.code.clone(),
                    name: item.name.clone(),
                    spec: item.spec.clone(),
                    category: item.category.clone(),
                    category_label: cat_label,
                    unit: item.unit.clone(),
                    quantity: item.quantity,
                    matched_task_seq: cand.seq,
                    matched_task_name: cand.name.clone(),
                    confidence_pct: 99,
                    match_reason: format!("按指定工序编号/WBS ({}) 精确绑定", hint_trim),
                });
                continue;
            }
        }

        let item_ctx = format!("{} {}", item.name, item.spec);
        let item_concepts = extract_concept_tags(&item_ctx);
        let item_bigrams = char_bigrams(&item_ctx);

        let mut best_seq = 0usize;
        let mut best_name = String::new();
        let mut best_score = -100.0_f64;
        let mut best_reason = String::new();

        for cand in &candidates {
            let mut score = 0.0_f64;
            let mut reasons = Vec::new();

            // Concept tag overlap
            let shared_concepts: Vec<&&str> = item_concepts.intersection(&cand.concepts).collect();
            if !shared_concepts.is_empty() {
                score += 48.0 + ((shared_concepts.len() - 1) as f64) * 14.0;
                reasons.push("专业工艺部位吻合");
            }

            // Direct substring boost
            if cand.name.contains(item.name.trim()) || item.name.contains(cand.name.trim()) {
                score += 36.0;
                reasons.push("名称包含匹配");
            }

            // Bigram Dice similarity
            if !item_bigrams.is_empty() && !cand.bigrams.is_empty() {
                let inter = item_bigrams.intersection(&cand.bigrams).count() as f64;
                let dice = (2.0 * inter) / ((item_bigrams.len() + cand.bigrams.len()) as f64);
                if dice > 0.05 {
                    score += dice * 42.0;
                    if dice >= 0.22 {
                        reasons.push("词根语义高相似");
                    }
                }
            }

            // Category affinity
            if cand.existing_cats.contains(&item.category) {
                score += 18.0;
                reasons.push("主材量纲一致");
            } else if item.category == "rebar_steel"
                && (cand.existing_cats.contains("concrete")
                    || cand.full_context.contains("衬砌")
                    || cand.full_context.contains("仰拱")
                    || cand.full_context.contains("主体")
                    || cand.full_context.contains("桩")
                    || cand.full_context.contains("支撑"))
            {
                score += 15.0;
                reasons.push("钢筋随混凝土结构工序挂载");
            } else if item.category == "cement_grout"
                && (cand.existing_cats.contains("concrete")
                    || cand.full_context.contains("灌浆")
                    || cand.full_context.contains("管棚")
                    || cand.full_context.contains("喷锚"))
            {
                score += 15.0;
                reasons.push("水泥/浆材随灌浆及支护挂载");
            }

            // Station range overlap
            if let (Some((a1, a2)), Some((b1, b2))) = (item.station_range, cand.station_range) {
                let ov = a2.min(b2) - a1.max(b1);
                if ov >= 0.0 {
                    score += 26.0;
                    reasons.push("桩号里程区间重合");
                } else {
                    score -= 15.0;
                }
            }

            if score > best_score {
                best_score = score;
                best_seq = cand.seq;
                best_name = cand.name.clone();
                best_reason = if reasons.is_empty() {
                    "按工程量类别兜底推荐".to_string()
                } else {
                    reasons.join(" + ")
                };
            }
        }

        if best_score >= 16.0 && best_seq > 0 {
            matched_cnt += 1;
            let conf = (42.0 + best_score * 0.62).round().clamp(50.0, 98.0) as u8;
            matched_list.push(BoqMatchedItem {
                row_index: item.row_index,
                code: item.code.clone(),
                name: item.name.clone(),
                spec: item.spec.clone(),
                category: item.category.clone(),
                category_label: cat_label,
                unit: item.unit.clone(),
                quantity: item.quantity,
                matched_task_seq: best_seq,
                matched_task_name: best_name,
                confidence_pct: conf,
                match_reason: best_reason,
            });
        } else {
            matched_list.push(BoqMatchedItem {
                row_index: item.row_index,
                code: item.code.clone(),
                name: item.name.clone(),
                spec: item.spec.clone(),
                category: item.category.clone(),
                category_label: cat_label,
                unit: item.unit.clone(),
                quantity: item.quantity,
                matched_task_seq: 0,
                matched_task_name: String::new(),
                confidence_pct: 0,
                match_reason: "未找到高置信度对应工序（可手动指定）".to_string(),
            });
        }
    }

    for val in category_totals.values_mut() {
        *val = (*val * 100.0).round() / 100.0;
    }

    BoqMatchReport {
        total_items: boq_items.len(),
        matched_items: matched_cnt,
        unmatched_items: boq_items.len().saturating_sub(matched_cnt),
        category_totals,
        items: matched_list,
    }
}

pub fn apply_boq_matches(
    project: &mut ScheduleProject,
    report: &BoqMatchReport,
    replace_existing: bool,
) -> usize {
    if replace_existing {
        for t in &mut project.tasks {
            t.resources.clear();
        }
    }

    let mut applied = 0usize;
    for item in &report.items {
        if item.matched_task_seq == 0 || item.quantity <= 0.0 {
            continue;
        }
        let Some(task) = project.tasks.get_mut(item.matched_task_seq - 1) else {
            continue;
        };
        let display_name = if item.code.is_empty() {
            item.name.clone()
        } else {
            format!("{} ({})", item.name, item.code)
        };
        task.resources.push(TaskResourceItem {
            category: item.category.clone(),
            name: display_name,
            unit: item.unit.clone(),
            quantity: item.quantity,
        });
        if task.quantity.trim().is_empty() {
            task.quantity = format!("{}{}", fmt_g(item.quantity), item.unit);
            task.numeric_qty = item.quantity;
            task.unit = item.unit.clone();
        }
        applied += 1;
    }
    applied
}

pub fn import_and_attach_boq_file(
    project: &mut ScheduleProject,
    boq_path: &Path,
    replace_existing: bool,
) -> Result<BoqMatchReport> {
    let raw_items = parse_boq_file(boq_path)?;
    let report = match_boq_to_project(project, &raw_items);
    apply_boq_matches(project, &report, replace_existing);
    Ok(report)
}
