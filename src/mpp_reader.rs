//! Zero-dependency native Microsoft Project binary (`.mpp`) OLE2 Compound File reader in pure Rust.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{anyhow, bail, Result};
use chrono::{Duration, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};

use crate::models::{ProjectMeta, ScheduleProject, ScheduleTask};
use crate::util::{fmt_g, py_round};

const CFB_MAGIC: &[u8; 8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

#[inline]
fn rd_u16(buf: &[u8], off: usize) -> u16 {
    if off + 2 > buf.len() {
        0
    } else {
        u16::from_le_bytes([buf[off], buf[off + 1]])
    }
}

#[inline]
fn rd_u32(buf: &[u8], off: usize) -> u32 {
    if off + 4 > buf.len() {
        0
    } else {
        u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
    }
}

#[inline]
fn rd_i32(buf: &[u8], off: usize) -> i32 {
    if off + 4 > buf.len() {
        0
    } else {
        i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
    }
}

#[derive(Debug, Clone)]
struct CfbDirNode {
    name: String,
    otype: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: usize,
}

struct CfbContainer<'a> {
    data: &'a [u8],
    sec_size: usize,
    mini_size: usize,
    mini_cutoff: usize,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    nodes: Vec<CfbDirNode>,
    mini_stream: Vec<u8>,
    paths: HashMap<String, usize>,
}

impl<'a> CfbContainer<'a> {
    fn parse(data: &'a [u8]) -> Result<Self> {
        if data.len() < 512 || &data[..8] != CFB_MAGIC {
            bail!("该文件不是有效的 OLE2 复合文档 (.mpp)");
        }
        let sec_shift = rd_u16(data, 0x1E) as usize;
        let mini_shift = rd_u16(data, 0x20) as usize;
        if !(7..=16).contains(&sec_shift) || mini_shift > 12 {
            bail!("无效的 OLE2 扇区偏移参数");
        }
        let sec_size = 1usize << sec_shift;
        let mini_size = 1usize << mini_shift;

        let first_dir_sec = rd_u32(data, 0x30);
        let mini_cutoff = rd_u32(data, 0x38) as usize;
        let first_minifat_sec = rd_u32(data, 0x3C);
        let num_minifat_secs = rd_u32(data, 0x40) as usize;
        let first_difat_sec = rd_u32(data, 0x44);
        let num_difat_secs = rd_u32(data, 0x48) as usize;

        let mut difat = Vec::with_capacity(109 + num_difat_secs * (sec_size / 4));
        for i in 0..109 {
            difat.push(rd_u32(data, 0x4C + i * 4));
        }
        let mut cur_dif = first_difat_sec;
        let ints_per_sec = sec_size / 4;
        for _ in 0..num_difat_secs {
            if cur_dif >= 0xFFFF_FFFE {
                break;
            }
            let off = (cur_dif as usize + 1) * sec_size;
            if off + sec_size > data.len() {
                break;
            }
            for k in 0..(ints_per_sec - 1) {
                difat.push(rd_u32(data, off + k * 4));
            }
            cur_dif = rd_u32(data, off + (ints_per_sec - 1) * 4);
        }

        let mut fat = Vec::new();
        for s in difat {
            if s < 0xFFFF_FFFE {
                let off = (s as usize + 1) * sec_size;
                if off + sec_size <= data.len() {
                    for k in 0..ints_per_sec {
                        fat.push(rd_u32(data, off + k * 4));
                    }
                }
            }
        }

        let mut cfb = Self {
            data,
            sec_size,
            mini_size,
            mini_cutoff,
            fat,
            minifat: Vec::new(),
            nodes: Vec::new(),
            mini_stream: Vec::new(),
            paths: HashMap::new(),
        };

        if first_minifat_sec < 0xFFFF_FFFE && num_minifat_secs > 0 {
            let mf_bytes = cfb.read_fat_chain(first_minifat_sec);
            for k in 0..(mf_bytes.len() / 4) {
                cfb.minifat.push(rd_u32(&mf_bytes, k * 4));
            }
        }

        let dir_bytes = cfb.read_fat_chain(first_dir_sec);
        for chunk in dir_bytes.chunks_exact(128) {
            let nlen = rd_u16(chunk, 64) as usize;
            let otype = chunk[66];
            let left = rd_u32(chunk, 68);
            let right = rd_u32(chunk, 72);
            let child = rd_u32(chunk, 76);
            let start = rd_u32(chunk, 116);
            let size = rd_u32(chunk, 120) as usize;

            let name = if otype != 0 && nlen >= 2 {
                let end = (nlen - 2).min(64);
                decode_utf16le(&chunk[..end])
            } else {
                String::new()
            };
            cfb.nodes.push(CfbDirNode {
                name,
                otype,
                left,
                right,
                child,
                start,
                size,
            });
        }

        if cfb.nodes.is_empty() {
            bail!("OLE2 目录树为空，无法解析 .mpp");
        }

        let root_start = cfb.nodes[0].start;
        let root_size = cfb.nodes[0].size;
        if root_start < 0xFFFF_FFFE && root_size > 0 {
            let mut ms = cfb.read_fat_chain(root_start);
            if ms.len() > root_size {
                ms.truncate(root_size);
            }
            cfb.mini_stream = ms;
        }

        cfb.walk_storage(0, "");
        Ok(cfb)
    }

    fn read_fat_chain(&self, start_sec: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cur = start_sec;
        let mut seen = HashSet::new();
        while cur < 0xFFFF_FFFE && (cur as usize) < self.fat.len() && seen.insert(cur) {
            let off = (cur as usize + 1) * self.sec_size;
            if off + self.sec_size <= self.data.len() {
                out.extend_from_slice(&self.data[off..off + self.sec_size]);
            } else if off < self.data.len() {
                out.extend_from_slice(&self.data[off..]);
            }
            cur = self.fat[cur as usize];
        }
        out
    }

    fn walk_rb(&self, idx: u32, acc: &mut BTreeSet<usize>) {
        if idx == 0xFFFF_FFFF || (idx as usize) >= self.nodes.len() || acc.contains(&(idx as usize))
        {
            return;
        }
        let nd = &self.nodes[idx as usize];
        if nd.otype == 0 {
            return;
        }
        acc.insert(idx as usize);
        self.walk_rb(nd.left, acc);
        self.walk_rb(nd.right, acc);
    }

    fn walk_storage(&mut self, idx: usize, prefix: &str) {
        let child = self.nodes[idx].child;
        let mut kids = BTreeSet::new();
        self.walk_rb(child, &mut kids);
        for k in kids {
            let nm = self.nodes[k].name.trim().to_string();
            let otype = self.nodes[k].otype;
            let p = if prefix.is_empty() {
                nm
            } else {
                format!("{}/{}", prefix, nm)
            };
            self.paths.insert(p.clone(), k);
            if otype == 1 {
                self.walk_storage(k, &p);
            }
        }
    }

    fn read_stream(&self, path: &str) -> Vec<u8> {
        let Some(&idx) = self.paths.get(path) else {
            return Vec::new();
        };
        let nd = &self.nodes[idx];
        if nd.size == 0 || nd.start >= 0xFFFF_FFFE {
            return Vec::new();
        }
        if nd.size < self.mini_cutoff {
            let mut out = Vec::with_capacity(nd.size);
            let mut cur = nd.start;
            let mut seen = HashSet::new();
            while cur < 0xFFFF_FFFE
                && (cur as usize) < self.minifat.len()
                && out.len() < nd.size
                && seen.insert(cur)
            {
                let off = (cur as usize) * self.mini_size;
                let end = (off + self.mini_size).min(self.mini_stream.len());
                if off < end {
                    out.extend_from_slice(&self.mini_stream[off..end]);
                }
                cur = self.minifat[cur as usize];
            }
            if out.len() > nd.size {
                out.truncate(nd.size);
            }
            return out;
        }
        let mut out = self.read_fat_chain(nd.start);
        if out.len() > nd.size {
            out.truncate(nd.size);
        }
        out
    }
}

fn decode_utf16le(raw: &[u8]) -> String {
    let u16s: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&u16s)
}

fn decode_utf16z(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let s = decode_utf16le(raw);
    s.split('\0').next().unwrap_or("").trim().to_string()
}

fn is_unit_word(s: &str) -> bool {
    const UNITS: &[&str] = &[
        "m", "m2", "m3", "m²", "m³", "㎡", "km", "cm", "mm", "项", "座", "根", "束", "榀", "台",
        "套", "处", "个", "孔", "延米", "t", "kg",
    ];
    let low = s.to_lowercase();
    UNITS.contains(&s) || UNITS.contains(&low.as_str())
}

fn parse_custom_qty_unit_note(fields: &HashMap<u16, Vec<u8>>) -> (String, f64, String, String) {
    static RE_NUM: OnceLock<Regex> = OnceLock::new();
    static RE_NUM_UNIT: OnceLock<Regex> = OnceLock::new();
    let re_num = RE_NUM.get_or_init(|| Regex::new(r"^[+-]?\d+(?:\.\d+)?$").unwrap());
    let re_num_unit = RE_NUM_UNIT.get_or_init(|| {
        Regex::new(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²项座根束榀台套处个孔延米t]+)$").unwrap()
    });

    let mut texts = Vec::new();
    for fid in [51u16, 54, 57, 60, 63] {
        if let Some(raw) = fields.get(&fid) {
            let s = decode_utf16z(raw);
            if !s.is_empty() && !matches!(s.as_str(), "无" | "-" | "/") {
                texts.push(s);
            }
        }
    }

    let mut qty_num_s = String::new();
    let mut numeric_qty = 0.0f64;
    let mut unit_s = String::new();
    let mut notes = Vec::new();

    for s in texts {
        if unit_s.is_empty() && is_unit_word(&s) {
            unit_s = s;
        } else if qty_num_s.is_empty() && re_num.is_match(&s) {
            if let Ok(v) = s.parse::<f64>() {
                numeric_qty = v;
                qty_num_s = fmt_g(v);
            }
        } else if qty_num_s.is_empty() {
            if let Some(caps) = re_num_unit.captures(&s) {
                if let Ok(v) = caps[1].parse::<f64>() {
                    numeric_qty = v;
                    qty_num_s = fmt_g(v);
                    if unit_s.is_empty() {
                        unit_s = caps[2].to_string();
                    }
                    continue;
                }
            }
            notes.push(s);
        } else {
            notes.push(s);
        }
    }

    let qty_disp = if !qty_num_s.is_empty() {
        format!("{}{}", qty_num_s, unit_s)
    } else {
        unit_s.clone()
    };
    (qty_disp, numeric_qty, unit_s, notes.join(" "))
}

pub fn import_msproject_mpp(path: &Path) -> Result<(ScheduleProject, Value)> {
    let bytes =
        fs::read(path).map_err(|e| anyhow!("读取 .mpp 失败 ({}): {}", path.display(), e))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MSProject导入进度计划");
    import_msproject_mpp_bytes(&bytes, stem)
}

pub fn import_msproject_mpp_bytes(
    raw_bytes: &[u8],
    title_fallback: &str,
) -> Result<(ScheduleProject, Value)> {
    let cfb = CfbContainer::parse(raw_bytes)?;
    let ver_root = ["114", "112", "19", "18"]
        .into_iter()
        .find(|v| {
            cfb.paths
                .contains_key(&format!("{}/TBkndTask/FixedMeta", v))
        })
        .ok_or_else(|| {
            anyhow!("未在 .mpp 文件中识别出支持的任务表结构（支持 Project 2003~2024 .mpp）")
        })?;

    let fm = cfb.read_stream(&format!("{}/TBkndTask/FixedMeta", ver_root));
    let fd = cfb.read_stream(&format!("{}/TBkndTask/FixedData", ver_root));
    let vm = cfb.read_stream(&format!("{}/TBkndTask/VarMeta", ver_root));
    let vd = cfb.read_stream(&format!("{}/TBkndTask/Var2Data", ver_root));
    let cfm = cfb.read_stream(&format!("{}/TBkndCons/FixedMeta", ver_root));
    let cfd = cfb.read_stream(&format!("{}/TBkndCons/FixedData", ver_root));

    if fm.len() < 16 || vm.len() < 24 {
        bail!(".mpp 任务元数据流不完整");
    }

    // 1. Variable-length task properties
    let v_cnt = rd_u32(&vm, 8) as usize;
    let mut vmap: HashMap<u32, HashMap<u16, Vec<u8>>> = HashMap::new();
    for i in 0..v_cnt {
        let pos = 24 + i * 12;
        if pos + 12 > vm.len() {
            break;
        }
        let uid = rd_u32(&vm, pos);
        let v_off = rd_u32(&vm, pos + 4) as usize;
        let tag = (rd_u32(&vm, pos + 8) & 0xFFFF) as u16;
        if v_off + 4 <= vd.len() {
            let slen = rd_u32(&vd, v_off) as usize;
            if v_off + 4 + slen <= vd.len() {
                vmap.entry(uid)
                    .or_default()
                    .insert(tag, vd[v_off + 4..v_off + 4 + slen].to_vec());
            }
        }
    }

    static RE_GENERIC_TITLE: OnceLock<Regex> = OnceLock::new();
    let re_gen = RE_GENERIC_TITLE
        .get_or_init(|| Regex::new(r"(?i)^(msproj\d*|project\d*|项目\d*)$").unwrap());
    let root_title = vmap
        .get(&0)
        .and_then(|m| m.get(&14))
        .map(|b| decode_utf16z(b))
        .unwrap_or_default();
    let proj_title = if root_title.is_empty()
        || re_gen.is_match(&root_title)
        || (!title_fallback.is_empty() && title_fallback != "MSProject导入进度计划")
    {
        title_fallback.to_string()
    } else {
        root_title
    };

    // 2. Fixed-length task records
    let active_slot_limit = rd_u32(&fm, 8) as usize;
    let body_len = fm.len() - 16;
    let meta_step = if body_len % 47 == 0 {
        47
    } else {
        [48usize, 42, 40, 36, 16, 12]
            .into_iter()
            .find(|&s| body_len % s == 0)
            .unwrap_or(47)
    };
    let max_slots = active_slot_limit.min(body_len / meta_step);
    let mpp_epoch = NaiveDate::from_ymd_opt(1983, 12, 31).unwrap();

    struct RawMppTask {
        row_id: i32,
        uid: u32,
        name: String,
        level: usize,
        duration: i32,
        milestone: bool,
        start_date: String,
        quantity: String,
        numeric_qty: f64,
        unit: String,
        note: String,
    }

    let mut extracted: Vec<RawMppTask> = Vec::new();
    for i in 0..max_slots {
        let em_off = 16 + i * meta_step;
        let fl = rd_u32(&fm, em_off);
        let off = rd_u32(&fm, em_off + 4) as usize;
        if (fl & 0x06) != 0 || off + 176 > fd.len() {
            continue;
        }
        let rec_end = fd.len().min(off + 202);
        let rec = &fd[off..rec_end];
        let row_id = rd_i32(rec, 0);
        let uid_i = rd_i32(rec, 4);
        if row_id <= 0 || uid_i <= 0 {
            continue;
        }
        let uid = uid_i as u32;
        let empty_props = HashMap::new();
        let props = vmap.get(&uid).unwrap_or(&empty_props);
        let name = props.get(&14).map(|b| decode_utf16z(b)).unwrap_or_default();
        if name.is_empty() {
            continue;
        }

        let raw_lvl = rd_u16(rec, 172) as usize;
        let outline_lvl = (if raw_lvl == 0 { 1 } else { raw_lvl }).clamp(1, 6);
        let dur_raw = rd_i32(rec, 84);
        let dur_unit = props
            .get(&179)
            .filter(|b| b.len() >= 2)
            .map(|b| rd_u16(b, 0))
            .unwrap_or(7);
        let dur_div = if matches!((dur_unit & 0xFF) as u8, 39 | 40 | 55) {
            14400.0
        } else {
            4800.0
        };
        let dur_days = py_round(dur_raw as f64 / dur_div).max(0) as i32;

        let mut s_days = rd_u16(rec, 98);
        if !(10000..=35000).contains(&s_days) {
            s_days = rd_u16(rec, 106);
        }
        let s_iso = if (10000..=35000).contains(&s_days) {
            (mpp_epoch + Duration::days(s_days as i64))
                .format("%Y-%m-%d")
                .to_string()
        } else {
            String::new()
        };

        let (qty_disp, numeric_qty, unit_s, note_s) = parse_custom_qty_unit_note(props);
        let is_ms = dur_days == 0;

        extracted.push(RawMppTask {
            row_id,
            uid,
            name,
            level: outline_lvl,
            duration: if is_ms { 0 } else { dur_days.max(1) },
            milestone: is_ms,
            start_date: s_iso,
            quantity: qty_disp,
            numeric_qty,
            unit: unit_s,
            note: note_s,
        });
    }

    if extracted.is_empty() {
        bail!("未能从 .mpp 文件中提取到有效的施工工序行");
    }

    extracted.sort_by_key(|x| x.row_id);
    let uid_to_seq: HashMap<u32, usize> = extracted
        .iter()
        .enumerate()
        .map(|(idx, item)| (item.uid, idx + 1))
        .collect();

    // 3. Predecessor constraint links (TBkndCons)
    let mut preds_by_seq: HashMap<usize, Vec<String>> =
        (1..=extracted.len()).map(|s| (s, Vec::new())).collect();
    let mut link_count = 0usize;

    if cfm.len() >= 16 && cfd.len() >= 20 {
        let cf_cnt = rd_u32(&cfm, 8) as usize;
        let c_body = cfm.len() - 16;
        let c_step = if c_body % 10 == 0 {
            10
        } else {
            [12usize, 16, 8]
                .into_iter()
                .find(|&s| c_body % s == 0)
                .unwrap_or(10)
        };
        let c_slots = cf_cnt.min(c_body / c_step);
        for i in 0..c_slots {
            let cem_off = 16 + i * c_step;
            let fl_c = rd_u32(&cfm, cem_off);
            let off_c = rd_u32(&cfm, cem_off + 4) as usize;
            if (fl_c & 0x06) != 0 || off_c + 20 > cfd.len() {
                continue;
            }
            let pred_uid = rd_u32(&cfd, off_c + 4);
            let succ_uid = rd_u32(&cfd, off_c + 8);
            let rel_code = rd_u16(&cfd, off_c + 12);
            let lag_tenths = rd_i32(&cfd, off_c + 14);
            let lag_units = rd_u16(&cfd, off_c + 18);

            let p_seq = *uid_to_seq.get(&pred_uid).unwrap_or(&0);
            let s_seq = *uid_to_seq.get(&succ_uid).unwrap_or(&0);
            if p_seq == 0 || s_seq == 0 || p_seq == s_seq {
                continue;
            }
            let rel = match rel_code {
                0 => "FF",
                1 => "FS",
                2 => "SF",
                3 => "SS",
                _ => "FS",
            };
            let lag_div = if matches!((lag_units & 0xFF) as u8, 39 | 40 | 55) {
                14400.0
            } else {
                4800.0
            };
            let lag_days = py_round(lag_tenths as f64 / lag_div) as i32;
            let tok = if rel == "FS" && lag_days == 0 {
                format!("{}", p_seq)
            } else if lag_days > 0 {
                format!("{}{}+{}", p_seq, rel, lag_days)
            } else if lag_days < 0 {
                format!("{}{}{}", p_seq, rel, lag_days)
            } else {
                format!("{}{}", p_seq, rel)
            };
            let list = preds_by_seq.get_mut(&s_seq).unwrap();
            if !list.contains(&tok) {
                list.push(tok);
                link_count += 1;
            }
        }
    }

    // 4. Assemble ScheduleTasks & preserve start-date constraints on unlinked root workfaces
    let is_summary: Vec<bool> = (0..extracted.len())
        .map(|i| i + 1 < extracted.len() && extracted[i + 1].level > extracted[i].level)
        .collect();

    let mut leaf_starts: Vec<&str> = extracted
        .iter()
        .enumerate()
        .filter(|(i, x)| !is_summary[*i] && !x.start_date.is_empty())
        .map(|(_, x)| x.start_date.as_str())
        .collect();
    leaf_starts.sort_unstable();
    let mut all_starts: Vec<&str> = extracted
        .iter()
        .filter(|x| !x.start_date.is_empty())
        .map(|x| x.start_date.as_str())
        .collect();
    all_starts.sort_unstable();

    let proj_start = leaf_starts
        .first()
        .or_else(|| all_starts.first())
        .copied()
        .unwrap_or("2027-03-01")
        .to_string();

    let mut tasks = Vec::with_capacity(extracted.len());
    for (i, item) in extracted.into_iter().enumerate() {
        let seq = i + 1;
        let pred_str = preds_by_seq[&seq].join(", ");
        let fixed_s = if !is_summary[i]
            && pred_str.is_empty()
            && !item.start_date.is_empty()
            && item.start_date > proj_start
        {
            item.start_date
        } else {
            String::new()
        };
        tasks.push(ScheduleTask {
            seq,
            name: item.name,
            level: item.level,
            duration: item.duration,
            quantity: item.quantity,
            numeric_qty: item.numeric_qty,
            unit: item.unit,
            predecessors: pred_str,
            fixed_start: fixed_s,
            milestone: item.milestone,
            note: item.note,
            ..ScheduleTask::default()
        });
    }

    let proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: proj_title,
            start_date: proj_start.clone(),
            ..ProjectMeta::default()
        },
        tasks,
    };
    let report = json!({
        "format": format!("msproject-mpp ({})", ver_root),
        "imported_tasks": proj.tasks.len(),
        "imported_links": link_count,
        "auto_linked_tasks": 0,
        "project_start": proj_start,
    });
    Ok((proj, report))
}
