//! Comprehensive Rust End-to-End Integration Test Suite for OpenZebra.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::NaiveDate;
use serde_json::{json, Value};
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use open_zebra::adm::build_adm_network;
use open_zebra::cpm::compute_schedule;
use open_zebra::importers::{
    export_msproject_xml, import_msproject_xml, import_schedule_file, read_xlsx_rows,
    write_xlsx_schedule,
};
use open_zebra::mcp_server::export_all_deliverables;
use open_zebra::models::{HolidayRange, ProjectMeta, ScheduleProject, ScheduleTask};
use open_zebra::plan_bridge::generate_construction_plan_ch3_markdown;
use open_zebra::render_svg::render_schedule_svg;
use open_zebra::templates_lib::generate_from_engineering_template;

#[test]
fn test_cpm_wbs_ss_lag_and_holiday_calendar() {
    let proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: "测试抽蓄交通洞".into(),
            start_date: "2027-02-04".into(),
            contract_limit_days: 40,
            holidays: vec![HolidayRange {
                name: "春节停工".into(),
                start_date: "2027-02-06".into(),
                end_date: "2027-02-10".into(),
                skip_work: true,
            }],
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "一、洞口与掘进分部".into(),
                level: 1,
                duration: 0,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "洞口测量与管棚".into(),
                level: 2,
                duration: 5,
                workers_per_shift: 12,
                shifts: 1,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 3,
                name: "主洞钻爆掘进".into(),
                level: 2,
                duration: 20,
                numeric_qty: 60.0,
                unit: "m".into(),
                productivity: 3.0,
                predecessors: "2".into(),
                workers_per_shift: 24,
                shifts: 2,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 4,
                name: "初期支护平行跟进".into(),
                level: 2,
                duration: 20,
                predecessors: "3SS+4".into(),
                workers_per_shift: 16,
                shifts: 2,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 5,
                name: "二衬台车浇筑".into(),
                level: 2,
                duration: 12,
                predecessors: "3SS+10, 4FF+4".into(),
                workers_per_shift: 20,
                shifts: 2,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 6,
                name: "贯通移交里程碑".into(),
                level: 2,
                duration: 0,
                milestone: true,
                predecessors: "5".into(),
                ..ScheduleTask::default()
            },
        ],
    };

    let sc = compute_schedule(&proj);
    let by_seq: HashMap<usize, _> = sc.tasks.iter().map(|t| (t.seq, t)).collect();

    assert_eq!(by_seq[&2].start_date, "2027-02-04");
    assert_eq!(by_seq[&2].end_date, "2027-02-13");
    assert_eq!(by_seq[&3].es, 5);
    assert_eq!(by_seq[&4].es, 9);
    assert_eq!(by_seq[&4].ef, 29);
    assert_eq!(by_seq[&5].es, 21);
    assert_eq!(by_seq[&5].ef, 33);
    assert!(by_seq[&1].is_summary);
    assert_eq!(by_seq[&1].es, 0);
    assert_eq!(by_seq[&1].ef, 33);
    assert_eq!(sc.peak_single_shift_workers, 60);
    assert_eq!(sc.peak_registered_workers, 120);
    assert_eq!(sc.spotlight_graph[&4].upstream, vec![2, 3]);
    assert_eq!(sc.spotlight_graph[&4].downstream, vec![5, 6]);
}

#[test]
fn test_adm_dual_code_invariants_across_all_five_templates() {
    for tid in ["tunnel", "pit", "building", "steel", "road"] {
        let proj = generate_from_engineering_template(tid, "", "2027-03-01", 800.0, 0, false);
        let sc = compute_schedule(&proj);
        let net = build_adm_network(&sc);
        let node_by_num: HashMap<usize, _> = net.nodes.iter().map(|nd| (nd.num, nd)).collect();

        assert!(net.nodes.len() >= 5, "{}", tid);
        let mut seen_real_pairs: HashSet<(usize, usize)> = HashSet::new();
        for act in &net.activities {
            assert!(act.i < act.j, "{}: {} violated i < j", tid, act.name);
            let ni = node_by_num[&act.i];
            let nj = node_by_num[&act.j];
            assert!(
                ni.time <= nj.time,
                "{}: time inversion on {}",
                tid,
                act.name
            );
            assert!(
                seen_real_pairs.insert((act.i, act.j)),
                "{}: duplicate parallel real edge ({},{})",
                tid,
                act.i,
                act.j
            );
            assert!(act.wave_ff >= 0);
        }

        for dm in &net.dummies {
            assert!(dm.i < dm.j, "{}: dummy violated i < j", tid);
            assert!(dm.t1 <= dm.t2, "{}: dummy backward in time", tid);
        }

        for vw in ["combo", "gantt", "network", "labor"] {
            let svg = render_schedule_svg(&sc, Some(&net), vw, 2);
            assert!(svg.starts_with("<svg"));
            assert!(svg.ends_with("</svg>"));
        }
    }
}

#[test]
fn test_bare_excel_xlsx_auto_link_and_msproject_xml_roundtrip() {
    let td = tempdir().unwrap();
    let tdir = td.path();
    let bare = ScheduleProject {
        meta: ProjectMeta {
            project_name: "裸Excel测试表".into(),
            start_date: "2027-04-01".into(),
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "施工测量与场地平整".into(),
                duration: 6,
                workers_per_shift: 10,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "主洞钻爆掘进".into(),
                duration: 30,
                quantity: "90m".into(),
                workers_per_shift: 22,
                shifts: 2,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 3,
                name: "初期支护喷锚跟进".into(),
                duration: 30,
                quantity: "90m".into(),
                workers_per_shift: 14,
                shifts: 2,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 4,
                name: "二次衬砌混凝土浇筑".into(),
                duration: 18,
                quantity: "90m".into(),
                workers_per_shift: 20,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 5,
                name: "拱顶回填灌浆".into(),
                duration: 8,
                workers_per_shift: 10,
                ..ScheduleTask::default()
            },
        ],
    };

    let bare_sc = compute_schedule(&bare);
    let xlsx_p = write_xlsx_schedule(&bare_sc, &tdir.join("bare.xlsx")).unwrap();
    let rows = read_xlsx_rows(&xlsx_p).unwrap();
    assert!(rows.len() >= 7);

    let (imported_proj, rep) = import_schedule_file(&xlsx_p, true).unwrap();
    assert_eq!(imported_proj.tasks.len(), 5);
    assert!(rep["auto_linked_tasks"].as_u64().unwrap_or(0) >= 4);
    assert!(imported_proj.tasks[2].predecessors.contains("SS+"));
    assert!(imported_proj.tasks[4].predecessors.contains("FS+7"));

    let imp_sc = compute_schedule(&imported_proj);
    let xml_p = export_msproject_xml(&imp_sc, &tdir.join("proj.xml")).unwrap();
    let re_proj = import_msproject_xml(&xml_p).unwrap();
    assert_eq!(re_proj.tasks.len(), 5);
    assert!(re_proj.tasks[2].predecessors.contains("SS+3"));
    assert!(re_proj.tasks[4].predecessors.contains("FS+7"));

    let md = generate_construction_plan_ch3_markdown(&imp_sc);
    assert!(md.contains(
        "| 序号 | 施工部位（或工序名称） | 工程量/进尺 | 计划开始时间 | 计划完成时间 | 工期（d） | 备注 |"
    ));
    assert!(!md.contains('`'));
}

#[test]
fn test_real_world_excel_formulas_hidden_cols_units_and_manual_cascade() {
    let td = tempdir().unwrap();
    let xlsx_p = td.path().join("formula_schedule.xlsx");
    let sheet_xml = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<cols><col min="4" max="4" width="11" hidden="1" customWidth="1"/></cols>"#,
        r#"<sheetData>"#,
        r#"<row r="1">"#,
        r#"<c r="A1" t="inlineStr"><is><t>序号</t></is></c>"#,
        r#"<c r="B1" t="inlineStr"><is><t>项目</t></is></c>"#,
        r#"<c r="C1" t="inlineStr"><is><t>工期</t></is></c>"#,
        r#"<c r="E1" t="inlineStr"><is><t>开始时间</t></is></c>"#,
        r#"<c r="F1" t="inlineStr"><is><t>完成时间</t></is></c>"#,
        r#"</row>"#,
        r#"<row r="2"><c r="A2" t="inlineStr"><is><t>1</t></is></c><c r="B2" t="inlineStr"><is><t>综合试验室工程</t></is></c><c r="C2"><f>F2-E2+1</f><v>23</v></c><c r="E2"><f>E3</f><v>46327</v></c><c r="F2"><f>F8</f><v>46349</v></c></row>"#,
        r#"<row r="3"><c r="A3" t="inlineStr"><is><t>1.1</t></is></c><c r="B3" t="inlineStr"><is><t>场地施工</t></is></c><c r="C3"><f>F3-E3+1</f><v>8</v></c><c r="E3"><f>E4</f><v>46327</v></c><c r="F3"><f>F6</f><v>46334</v></c></row>"#,
        r#"<row r="4"><c r="A4" t="inlineStr"><is><t>1.1.1</t></is></c><c r="B4" t="inlineStr"><is><t>场地清表</t></is></c><c r="C4"><v>1</v></c><c r="D4"><v>999</v></c><c r="E4"><v>46327</v></c><c r="F4"><f>E4+C4-1</f><v>46327</v></c></row>"#,
        r#"<row r="5"><c r="A5" t="inlineStr"><is><t>1.1.2</t></is></c><c r="B5" t="inlineStr"><is><t>水沟混凝土浇筑</t></is></c><c r="C5"><v>5</v></c><c r="D5"><v>888</v></c><c r="E5"><f>F4+1</f><v>46328</v></c><c r="F5"><f>E5+C5-1</f><v>46332</v></c></row>"#,
        r#"<row r="6"><c r="A6" t="inlineStr"><is><t>1.1.3</t></is></c><c r="B6" t="inlineStr"><is><t>底板混凝土浇筑</t></is></c><c r="C6"><v>7</v></c><c r="E6"><f>F4+1</f><v>46328</v></c><c r="F6"><f>E6+C6-1</f><v>46334</v></c></row>"#,
        r#"<row r="7"><c r="A7" t="inlineStr"><is><t>1.2</t></is></c><c r="B7" t="inlineStr"><is><t>厂房改建与板房安装</t></is></c><c r="C7"><v>1</v></c><c r="E7"><f>E3+3</f><v>46330</v></c><c r="F7"><f>E7+C7-1</f><v>46330</v></c></row>"#,
        r#"<row r="8"><c r="A8" t="inlineStr"><is><t>1.3</t></is></c><c r="B8" t="inlineStr"><is><t>主体板房安装</t></is></c><c r="C8"><v>13</v></c><c r="E8"><f>F6+3</f><v>46337</v></c><c r="F8"><f>E8+C8-1</f><v>46349</v></c></row>"#,
        r#"</sheetData></worksheet>"#,
    );

    {
        let f = File::create(&xlsx_p).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("[Content_Types].xml", opts).unwrap();
        zw.write_all(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
                r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                r#"<Default Extension="xml" ContentType="application/xml"/></Types>"#
            )
            .as_bytes(),
        )
        .unwrap();
        zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        zw.write_all(sheet_xml.as_bytes()).unwrap();
        zw.finish().unwrap();
    }

    let (mut proj, rep) = import_schedule_file(&xlsx_p, true).unwrap();
    assert_eq!(rep["imported_tasks"].as_u64(), Some(7));
    assert!(rep["formula_linked_tasks"].as_u64().unwrap_or(0) >= 4);
    let sc = compute_schedule(&proj);
    assert!(
        sc.warnings.is_empty(),
        "Unexpected warnings: {:?}",
        sc.warnings
    );
    assert_eq!(sc.start_date, "2026-11-01");
    assert_eq!(sc.total_calendar_days, 23);

    let by_seq: HashMap<usize, _> = sc.tasks.iter().map(|t| (t.seq, t)).collect();
    assert_eq!(by_seq[&4].links[0].format_code(), "3");
    assert_eq!(by_seq[&5].links[0].format_code(), "3");
    assert_eq!(by_seq[&6].links[0].format_code(), "2SS+3");
    assert_eq!(by_seq[&7].links[0].format_code(), "5FS+2");

    proj.tasks[4].duration = 12;
    let sc_after = compute_schedule(&proj);
    assert_eq!(sc_after.total_calendar_days, 28);
    assert_eq!(sc_after.end_date, "2026-11-28");

    proj.tasks[6].predecessors = "3FS+2 d, 5SS+1工日".into();
    let sc_units = compute_schedule(&proj);
    assert!(sc_units.warnings.is_empty(), "{:?}", sc_units.warnings);

    // Ensure repository contains zero leaked confidential project names
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    check_no_confidential_strings(&repo_root);
}

fn check_no_confidential_strings(dir: &Path) {
    let needle = ['富', '民'].iter().collect::<String>();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "target" | "__pycache__") {
            continue;
        }
        if p.is_dir() {
            check_no_confidential_strings(&p);
        } else if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
            if matches!(
                ext,
                "rs" | "py" | "md" | "html" | "json" | "xml" | "svg" | "dxf" | "toml"
            ) && name != "test_open_zebra.py"
                && name != "open_zebra_tests.rs"
            {
                let txt = fs::read_to_string(&p).unwrap_or_default();
                assert!(
                    !txt.contains(&needle),
                    "Confidential project name found in {}",
                    p.display()
                );
            }
        }
    }
}

#[test]
fn test_native_msproject_mpp_binary_reader() {
    let epoch = NaiveDate::from_ymd_opt(1983, 12, 31).unwrap();
    let d_start = (NaiveDate::from_ymd_opt(2027, 3, 1).unwrap() - epoch).num_days() as u16;

    let mut vd: Vec<u8> = Vec::new();
    let mut vm_recs: Vec<u8> = Vec::new();
    let mut add_var = |uid: u32, fid: u16, text: &str| {
        let mut raw = Vec::new();
        for u in text.encode_utf16().chain(std::iter::once(0u16)) {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        let off = vd.len() as u32;
        vd.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        vd.extend_from_slice(&raw);
        vm_recs.extend_from_slice(&uid.to_le_bytes());
        vm_recs.extend_from_slice(&off.to_le_bytes());
        let tag: u32 = (0x0B40 << 16) | (fid as u32);
        vm_recs.extend_from_slice(&tag.to_le_bytes());
    };

    add_var(10, 14, "隧洞开挖支护分部");
    add_var(11, 14, "主洞上台阶开挖");
    add_var(11, 51, "m");
    add_var(11, 54, "60");
    add_var(12, 14, "初期支护跟进");
    add_var(12, 51, "60");
    add_var(12, 54, "m");
    add_var(99, 14, "已删除废弃工序");

    let mut vm = Vec::new();
    for v in [
        0xFADF_ADBAu32,
        0,
        (vm_recs.len() / 12) as u32,
        0,
        0,
        vd.len() as u32,
    ] {
        vm.extend_from_slice(&v.to_le_bytes());
    }
    vm.extend_from_slice(&vm_recs);

    let mut fd: Vec<u8> = Vec::new();
    let mut fm_recs: Vec<u8> = Vec::new();
    let mut add_task_slot = |fl: u32, row_id: i32, uid: i32, lvl: u16, dur_d: i32, s_off: u16| {
        let off = fd.len() as u32;
        let mut rec = vec![0u8; 202];
        rec[0..4].copy_from_slice(&row_id.to_le_bytes());
        rec[4..8].copy_from_slice(&uid.to_le_bytes());
        rec[84..88].copy_from_slice(&(dur_d * 4800).to_le_bytes());
        rec[96..98].copy_from_slice(&5400u16.to_le_bytes());
        rec[98..100].copy_from_slice(&(d_start + s_off).to_le_bytes());
        rec[100..102].copy_from_slice(&10800u16.to_le_bytes());
        rec[102..104].copy_from_slice(
            &(d_start + s_off + dur_d.saturating_sub(1).max(0) as u16).to_le_bytes(),
        );
        rec[172..174].copy_from_slice(&lvl.to_le_bytes());
        fd.extend_from_slice(&rec);

        let mut em = vec![0u8; 47];
        em[0..4].copy_from_slice(&fl.to_le_bytes());
        em[4..8].copy_from_slice(&off.to_le_bytes());
        fm_recs.extend_from_slice(&em);
    };

    add_task_slot(0x0000_0004, -65536, 0, 0, 0, 0);
    add_task_slot(0x0015_0000, 0, 0, 0, 0, 0);
    add_task_slot(0x0016_0000, 1, 10, 1, 35, 0);
    add_task_slot(0x0000_0002, 2, 99, 2, 99, 0); // deleted
    add_task_slot(0x0018_0000, 2, 11, 2, 20, 0);
    add_task_slot(0x0018_0000, 3, 12, 2, 30, 5);

    let mut fm = Vec::new();
    for v in [0xFADF_ADBAu32, 4, 6, fd.len() as u32] {
        fm.extend_from_slice(&v.to_le_bytes());
    }
    fm.extend_from_slice(&fm_recs);

    let mut cfd: Vec<u8> = Vec::new();
    let mut cfm_recs: Vec<u8> = Vec::new();
    let push_cons = |cfd: &mut Vec<u8>, id: u32, p: u32, s: u32, rel: u16, lag: i32, u: u16| {
        cfd.extend_from_slice(&id.to_le_bytes());
        cfd.extend_from_slice(&p.to_le_bytes());
        cfd.extend_from_slice(&s.to_le_bytes());
        cfd.extend_from_slice(&rel.to_le_bytes());
        cfd.extend_from_slice(&lag.to_le_bytes());
        cfd.extend_from_slice(&u.to_le_bytes());
    };
    push_cons(&mut cfd, 1, 99, 11, 1, 0, 7);
    cfm_recs.extend_from_slice(&0x02u32.to_le_bytes());
    cfm_recs.extend_from_slice(&0u32.to_le_bytes());
    cfm_recs.extend_from_slice(&1u16.to_le_bytes());

    push_cons(&mut cfd, 2, 11, 12, 3, 5 * 4800, 7);
    cfm_recs.extend_from_slice(&0x00u32.to_le_bytes());
    cfm_recs.extend_from_slice(&20u32.to_le_bytes());
    cfm_recs.extend_from_slice(&221u16.to_le_bytes());

    let mut cfm = Vec::new();
    for v in [0xFADF_ADBAu32, 4, 2, cfd.len() as u32] {
        cfm.extend_from_slice(&v.to_le_bytes());
    }
    cfm.extend_from_slice(&cfm_recs);

    let streams = [fm, fd, vm, vd, cfm, cfd];
    let sec = 512usize;
    let dir_nsec = 3usize; // 10 entries -> 1280B -> 3 sectors (1536B)
    let mut payload = Vec::new();
    let mut stream_secs: Vec<(u32, u32)> = Vec::new();
    let mut fat: Vec<u32> = vec![0xFFFF_FFFD];
    for k in 0..dir_nsec {
        fat.push(if k + 1 < dir_nsec {
            (1 + k + 1) as u32
        } else {
            0xFFFF_FFFE
        });
    }
    let mut cur_sec = (1 + dir_nsec) as u32;
    for sb in &streams {
        let st = cur_sec;
        let n_s = sb.len().div_ceil(sec).max(1);
        payload.extend_from_slice(sb);
        payload.resize(payload.len() + (n_s * sec - sb.len()), 0);
        for k in 0..n_s {
            fat.push(if k + 1 < n_s {
                cur_sec + (k as u32) + 1
            } else {
                0xFFFF_FFFE
            });
        }
        cur_sec += n_s as u32;
        stream_secs.push((st, sb.len() as u32));
    }
    fat.resize(128, 0xFFFF_FFFF);
    let mut fat_bytes = Vec::with_capacity(512);
    for v in &fat[..128] {
        fat_bytes.extend_from_slice(&v.to_le_bytes());
    }

    let dir_entry = |name: &str,
                     otype: u8,
                     left: u32,
                     right: u32,
                     child: u32,
                     start: u32,
                     size: u32|
     -> Vec<u8> {
        let mut b = vec![0u8; 128];
        let mut nb = Vec::new();
        for u in name.encode_utf16().chain(std::iter::once(0u16)) {
            nb.extend_from_slice(&u.to_le_bytes());
        }
        b[..nb.len()].copy_from_slice(&nb);
        b[64..66].copy_from_slice(&(nb.len() as u16).to_le_bytes());
        b[66] = otype;
        b[67] = 1;
        b[68..72].copy_from_slice(&left.to_le_bytes());
        b[72..76].copy_from_slice(&right.to_le_bytes());
        b[76..80].copy_from_slice(&child.to_le_bytes());
        b[116..120].copy_from_slice(&start.to_le_bytes());
        b[120..124].copy_from_slice(&size.to_le_bytes());
        b
    };
    let none = 0xFFFF_FFFFu32;
    let mut dir_data = Vec::new();
    dir_data.extend(dir_entry("Root Entry", 5, none, none, 1, 0xFFFF_FFFE, 0));
    dir_data.extend(dir_entry("   114", 1, none, none, 2, 0, 0));
    dir_data.extend(dir_entry("TBkndTask", 1, none, 3, 5, 0, 0));
    dir_data.extend(dir_entry("TBkndCons", 1, none, none, 8, 0, 0));
    dir_data.extend(dir_entry(
        "FixedMeta",
        2,
        none,
        none,
        none,
        stream_secs[0].0,
        stream_secs[0].1,
    ));
    dir_data.extend(dir_entry(
        "FixedData",
        2,
        4,
        6,
        none,
        stream_secs[1].0,
        stream_secs[1].1,
    ));
    dir_data.extend(dir_entry(
        "VarMeta",
        2,
        none,
        7,
        none,
        stream_secs[2].0,
        stream_secs[2].1,
    ));
    dir_data.extend(dir_entry(
        "Var2Data",
        2,
        none,
        none,
        none,
        stream_secs[3].0,
        stream_secs[3].1,
    ));
    dir_data.extend(dir_entry(
        "FixedMeta",
        2,
        none,
        9,
        none,
        stream_secs[4].0,
        stream_secs[4].1,
    ));
    dir_data.extend(dir_entry(
        "FixedData",
        2,
        none,
        none,
        none,
        stream_secs[5].0,
        stream_secs[5].1,
    ));
    dir_data.resize(dir_nsec * sec, 0);

    let mut hdr = vec![0u8; 512];
    hdr[0..8].copy_from_slice(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    hdr[0x18..0x1A].copy_from_slice(&0x003Eu16.to_le_bytes());
    hdr[0x1A..0x1C].copy_from_slice(&0x0003u16.to_le_bytes());
    hdr[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes());
    hdr[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes());
    hdr[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    hdr[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes());
    hdr[0x30..0x34].copy_from_slice(&1u32.to_le_bytes());
    hdr[0x3C..0x40].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
    hdr[0x44..0x48].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
    hdr[0x4C..0x50].copy_from_slice(&0u32.to_le_bytes());
    for idx_d in 1..109 {
        let off = 0x4C + idx_d * 4;
        hdr[off..off + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    }

    let mut full_cfb = Vec::new();
    full_cfb.extend_from_slice(&hdr);
    full_cfb.extend_from_slice(&fat_bytes);
    full_cfb.extend_from_slice(&dir_data);
    full_cfb.extend_from_slice(&payload);

    let td = tempdir().unwrap();
    let mpp_p = td.path().join("synthetic_test.mpp");
    fs::write(&mpp_p, &full_cfb).unwrap();

    let (proj, rep) = import_schedule_file(&mpp_p, true).unwrap();
    assert!(rep["format"]
        .as_str()
        .unwrap_or("")
        .contains("msproject-mpp"));
    assert_eq!(rep["imported_tasks"].as_u64(), Some(3));
    assert_eq!(rep["imported_links"].as_u64(), Some(1));

    let sc = compute_schedule(&proj);
    assert!(sc.warnings.is_empty());
    assert_eq!(sc.total_calendar_days, 35);
    assert_eq!(sc.tasks[1].quantity, "60m");
    assert_eq!(sc.tasks[2].quantity, "60m");
    assert_eq!(sc.tasks[2].links[0].format_code(), "2SS+5");
}

#[test]
fn test_full_deliverables_native_png_dxf_verified_by_cad_and_mcp_stdio() {
    let td = tempdir().unwrap();
    let tdir = td.path();
    let proj = generate_from_engineering_template(
        "tunnel",
        "某抽水蓄能电站交通洞施工进度计划",
        "2027-03-01",
        600.0,
        0,
        false,
    );
    let res = export_all_deliverables(&proj, tdir, "", "combo", true).unwrap();
    assert_eq!(res["ok"].as_bool(), Some(true));

    let files = res["files"].as_object().expect("files map");
    for key in [
        "project_json",
        "svg_primary",
        "svg_gantt",
        "svg_network",
        "autocad_dxf",
        "excel_xlsx",
        "msproject_xml",
        "plan_ch3_markdown",
        "resource_bus_json",
        "png_primary_300dpi",
        "png_gantt_300dpi",
        "png_network_300dpi",
    ] {
        let p_str = files
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("Missing output key {}: {:?}", key, files));
        let p = Path::new(p_str);
        assert!(p.is_file(), "File not created: {}", p.display());
        let len = fs::metadata(p).unwrap().len();
        assert!(
            len > 500,
            "File unexpectedly small ({}B): {}",
            len,
            p.display()
        );
    }

    // Verify PNG header magic bytes (pure native resvg PNG!)
    let png_bytes = fs::read(files["png_primary_300dpi"].as_str().unwrap()).unwrap();
    assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

    // Verify AutoCAD .dxf with `maiyulao-cad` if installed
    let home_cad = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join(".local/bin/maiyulao-cad"))
        .unwrap_or_default();
    if home_cad.is_file() {
        let out = Command::new(&home_cad)
            .args(["inspect", files["autocad_dxf"].as_str().unwrap(), "--json"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "maiyulao-cad rejected DXF: {} {}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // Verify compiled `open-zebra mcp` binary via JSON-RPC 2.0 stdio
    let bin = env!("CARGO_BIN_EXE_open-zebra");
    let mcp_out_dir = tdir.join("mcp_out");
    let reqs = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}).to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "zebra_generate_from_template",
                "arguments": {"template_id": "pit", "out_dir": mcp_out_dir.to_string_lossy()}
            }
        }).to_string(),
    ].join("\n") + "\n";

    let mut child = Command::new(bin)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(reqs.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "MCP server failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let resp_lines: Vec<Value> = stdout_str
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(resp_lines.len(), 3);
    assert_eq!(
        resp_lines[1]["result"]["tools"].as_array().unwrap().len(),
        7
    );
    let call_txt = resp_lines[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let call_payload: Value = serde_json::from_str(call_txt).unwrap();
    assert_eq!(call_payload["ok"].as_bool(), Some(true));
    assert!(mcp_out_dir.join("resource_bus.json").is_file());
}

#[test]
fn test_native_primavera_p6_xer_gb18030_and_euro_byte_reader() {
    use encoding_rs::GB18030;

    let td = tempdir().unwrap();
    let xer_path = td.path().join("p6_schedule.xer");

    let xer_text = [
        "ERMHDR\t22.12\t2026-09-01\tProject\tADMIN\tAdministrator\tdbxDatabaseNoName\tProject Management\tU",
        "%T\tCURRTYPE",
        "%F\tcurr_id\tcurr_symbol\tcurr_short_name",
        "%R\t15\tEUR_PLACEHOLDER\tEUR",
        "%T\tCALENDAR",
        "%F\tclndr_id\tdefault_flag\tclndr_name\tday_hr_cnt\tweek_hr_cnt",
        "%R\t6590\tY\t7天工作制\t8\t40",
        "%T\tPROJECT",
        "%F\tproj_id\tproject_flag\tproj_short_name\tclndr_id\tplan_start_date",
        "%R\t4524\tY\tHYDROPOWER-P6\t6590\t2026-10-01 08:00",
        "%T\tPROJWBS",
        "%F\twbs_id\tproj_id\tparent_wbs_id\tproj_node_flag\tseq_num\twbs_short_name\twbs_name",
        "%R\t100\t4524\t\tY\t1\tROOT\t某水电站枢纽总进度计划",
        "%R\t110\t4524\t100\tN\t10\tWBS1\t洞口场坪及环保水处理工程",
        "%T\tRSRC",
        "%F\trsrc_id\trsrc_type\trsrc_name",
        "%R\t901\tRT_Labor\t综合施工班组",
        "%T\tTASK",
        "%F\ttask_id\tproj_id\twbs_id\tclndr_id\ttask_type\tstatus_code\ttask_code\ttask_name\ttarget_drtn_hr_cnt\tremain_drtn_hr_cnt\tphys_complete_pct\ttarget_start_date\ttarget_end_date\tcstr_type\tcstr_date",
        "%R\t5001\t4524\t110\t6590\tTT_Task\tTK_NotStart\tA7455\t洞口喷播及场坪（含污水处理系统）\t488\t488\t0\t2026-10-01 08:00\t2026-11-30 16:00\t\t",
        "%R\t5002\t4524\t110\t6590\tTT_Task\tTK_NotStart\tA7460\t污水处理设备安装与联调\t240\t240\t0\t2026-11-21 08:00\t2026-12-20 16:00\t\t",
        "%R\t5003\t4524\t110\t6590\tTT_FinMile\tTK_NotStart\tA7470\t环保专项调试验收里程碑\t0\t0\t0\t2026-12-20 16:00\t2026-12-20 16:00\t\t",
        "%T\tTASKPRED",
        "%F\ttask_pred_id\ttask_id\tpred_task_id\tpred_type\tlag_hr_cnt",
        "%R\t801\t5002\t5001\tPR_FS\t-80",
        "%R\t802\t5003\t5002\tPR_FS\t0",
        "%T\tTASKRSRC",
        "%F\ttask_id\trsrc_id\ttarget_qty_per_hr\ttarget_qty",
        "%R\t5001\t901\t18\t8784",
        "%E",
    ]
    .join("\r\n");

    let (encoded, _, _) = GB18030.encode(&xer_text);
    // Inject raw 0x80 Euro byte into CURRTYPE just like real Primavera P6 exports
    let raw_bytes = encoded
        .as_ref()
        .windows(b"EUR_PLACEHOLDER".len())
        .position(|w| w == b"EUR_PLACEHOLDER")
        .map(|pos| {
            let mut v = Vec::with_capacity(encoded.len());
            v.extend_from_slice(&encoded[..pos]);
            v.push(0x80);
            v.extend_from_slice(&encoded[pos + b"EUR_PLACEHOLDER".len()..]);
            v
        })
        .unwrap();
    fs::write(&xer_path, &raw_bytes).unwrap();

    let (proj, rep) = import_schedule_file(&xer_path, true).unwrap();
    assert_eq!(rep["format"].as_str(), Some("primavera-p6-xer"));
    assert_eq!(rep["encoding"].as_str(), Some("GB18030"));
    assert_eq!(proj.meta.project_name, "某水电站枢纽总进度计划");
    assert_eq!(proj.meta.start_date, "2026-10-01");
    assert_eq!(proj.meta.workweek_days, 7);

    // 1 WBS summary + 3 TASK activities = 4 rows
    assert_eq!(proj.tasks.len(), 4);
    assert_eq!(proj.tasks[0].name, "洞口场坪及环保水处理工程");
    assert_eq!(proj.tasks[1].name, "洞口喷播及场坪（含污水处理系统）");
    assert_eq!(proj.tasks[1].duration, 61); // 488h / 8h = 61d
    assert_eq!(proj.tasks[1].workers_per_shift, 18);
    assert_eq!(proj.tasks[1].note, "作业代码:A7455");
    assert_eq!(proj.tasks[2].predecessors, "2FS-10"); // -80h / 8h = -10d lead
    assert!(proj.tasks[3].milestone);

    let sc = compute_schedule(&proj);
    assert!(sc.warnings.is_empty(), "Unexpected warnings: {:?}", sc.warnings);
    assert_eq!(sc.tasks[1].start_date, "2026-10-01");
    assert_eq!(sc.tasks[1].end_date, "2026-11-30");
    assert_eq!(sc.tasks[2].start_date, "2026-11-21");
    assert_eq!(sc.tasks[2].end_date, "2026-12-20");
    assert_eq!(sc.total_calendar_days, 81);

    // Export back to Primavera P6 (.xer) and verify 100% lossless round-trip re-import
    let out_xer = open_zebra::xer_reader::export_primavera_xer(&sc, &td.path().join("roundtrip.xer")).unwrap();
    let (re_proj, re_rep) = import_schedule_file(&out_xer, true).unwrap();
    assert_eq!(re_rep["format"].as_str(), Some("primavera-p6-xer"));
    assert_eq!(re_proj.meta.project_name, "某水电站枢纽总进度计划");
    assert_eq!(re_proj.tasks.len(), 4);
    assert_eq!(re_proj.tasks[0].name, "洞口场坪及环保水处理工程");
    assert_eq!(re_proj.tasks[1].name, "洞口喷播及场坪（含污水处理系统）");
    assert_eq!(re_proj.tasks[1].duration, 61);
    assert_eq!(re_proj.tasks[1].workers_per_shift, 18);
    assert_eq!(re_proj.tasks[1].note, "作业代码:A7455");
    assert_eq!(re_proj.tasks[2].predecessors, "2FS-10");
    assert!(re_proj.tasks[3].milestone);
    let re_sc = compute_schedule(&re_proj);
    assert_eq!(re_sc.total_calendar_days, 81);
    assert_eq!(re_sc.tasks[1].start_date, "2026-10-01");
    assert_eq!(re_sc.tasks[2].end_date, "2026-12-20");
}

#[test]
fn test_zebra_v25_flagship_features_abcde() {
    use open_zebra::adm::{
        audit_network_logic, auto_close_network_logic, build_adm_network_with_options,
    };
    use open_zebra::cpm::{
        back_schedule_to_target_end, extract_period_schedule, straighten_frontline,
    };
    use open_zebra::export_dxf::export_schedule_dxf;

    let td = tempdir().unwrap();

    // Feature B: WBS Partition Swimlanes on multi-section tunnel schedule
    let mut tunnel = generate_from_engineering_template("tunnel", "", "2027-03-01", 600.0, 0, false);
    let sc_tun = compute_schedule(&tunnel);
    let net_zoned = build_adm_network(&sc_tun);
    assert_eq!(net_zoned.partitions.len(), 4);
    for w in net_zoned.partitions.windows(2) {
        assert_eq!(w[0].start_lane + w[0].lane_count, w[1].start_lane);
    }
    let net_flat = build_adm_network_with_options(&sc_tun, false);
    assert!(net_flat.partitions.is_empty());

    // Feature A: Dual-Code Network & DXF Frontline + 1-Click Straighten Frontline
    tunnel.meta.status_date = "2027-03-10".into();
    tunnel.tasks[1].progress_pct = 40.0; // lagging behind day 9
    let sc_fl = compute_schedule(&tunnel);
    let svg_net = render_schedule_svg(&sc_fl, Some(&net_zoned), "network", 0);
    assert!(svg_net.contains("class=\"net-frontline\""));
    assert!(svg_net.contains("class=\"net-zone-tag\""));
    let dxf_p = export_schedule_dxf(&sc_fl, &td.path().join("frontline.dxf"), "combo").unwrap();
    let dxf_txt = fs::read_to_string(&dxf_p).unwrap();
    assert!(dxf_txt.contains("10_FRONTLINE"));

    let mut fl_proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: "前锋线纠偏测试".into(),
            start_date: "2027-03-01".into(),
            status_date: "2027-03-08".into(),
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "路基清表".into(),
                duration: 10,
                progress_pct: 40.0, // 6d remaining at day 7 -> finishes day 13 (+3d delay)
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "管网开挖".into(),
                duration: 10,
                predecessors: "1".into(),
                ..ScheduleTask::default()
            },
        ],
    };
    let fl_res = straighten_frontline(&mut fl_proj, "2027-03-08");
    assert_eq!(fl_res["delay_calendar_days"].as_i64(), Some(3));
    assert_eq!(fl_res["after_total_calendar_days"].as_i64(), Some(23));

    // Feature C: Weekly / Monthly Period Sub-Schedule Extraction
    let per = extract_period_schedule(&sc_tun, "2027-03-01", "2027-03-07");
    assert_eq!(per["period_calendar_days"].as_i64(), Some(7));
    assert!(per["task_count"].as_u64().unwrap_or(0) >= 1);

    // Feature D: National-Standard JGJ/T 121 Network Logic Doctor & Auto-Close
    let mut broken = ScheduleProject {
        meta: ProjectMeta {
            project_name: "逻辑体检测试".into(),
            start_date: "2027-03-01".into(),
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "主线工序A".into(),
                duration: 5,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "主线工序B".into(),
                duration: 8,
                predecessors: "1".into(),
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 3,
                name: "主线工序C（含冗余前置1）".into(),
                duration: 6,
                predecessors: "1, 2".into(),
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 4,
                name: "悬空支线（无紧前无紧后断头）".into(),
                duration: 4,
                fixed_start: "2027-03-04".into(),
                ..ScheduleTask::default()
            },
        ],
    };
    let audit_before = audit_network_logic(&compute_schedule(&broken));
    assert!(!audit_before.is_closed);
    assert!(!audit_before.open_starts.is_empty());
    assert!(!audit_before.dangling_sinks.is_empty());
    assert!(audit_before
        .issues
        .iter()
        .any(|x| x.category == "REDUNDANT_LINK"));

    let fixed_cnt = auto_close_network_logic(&mut broken);
    assert!(fixed_cnt >= 3);
    let audit_after = audit_network_logic(&compute_schedule(&broken));
    assert!(audit_after.is_closed, "Expected closed network: {:?}", audit_after);
    assert_eq!(audit_after.issue_count, 0);

    // Feature E: Back-Schedule from Target Completion Deadline (respecting holidays & workweek)
    let mut back_proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: "倒排测试".into(),
            start_date: "2027-03-01".into(),
            workweek_days: 6,
            holidays: vec![HolidayRange {
                name: "清明停工".into(),
                start_date: "2027-04-04".into(),
                end_date: "2027-04-05".into(),
                skip_work: true,
            }],
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "基础施工".into(),
                duration: 12,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "主体吊装".into(),
                duration: 10,
                predecessors: "1".into(),
                ..ScheduleTask::default()
            },
        ],
    };
    let back_sc = back_schedule_to_target_end(&mut back_proj, "2027-04-20");
    assert_eq!(back_sc.end_date, "2027-04-20");
    assert_eq!(back_proj.tasks[0].duration, 12);
    assert_eq!(back_proj.tasks[1].duration, 10);
}

#[test]
fn test_zebra_v26_resource_quantities_monthly_intensity_and_parallel_crit_paths() {
    use open_zebra::export_dxf::export_schedule_dxf;
    use open_zebra::models::TaskResourceItem;
    use open_zebra::xer_reader::export_primavera_xer;

    let td = tempdir().unwrap();

    // 1. Verify default 600m Tunnel Template multi-resource seeding & 100% monthly sum closure
    let tunnel = generate_from_engineering_template("tunnel", "", "2027-03-01", 600.0, 0, false);
    let sc_tun = compute_schedule(&tunnel);
    assert!(!sc_tun.intensity_months.is_empty());
    assert!(sc_tun.intensity_series.len() >= 4);

    // Check EVA waterproof sheet (10800 m² over 67 days) and Concrete / Earthwork / Rebar conservation
    let wp = sc_tun
        .intensity_series
        .iter()
        .find(|s| s.category == "waterproof_surface")
        .expect("Expected waterproof_surface series");
    // 2850 m² portal slope + 10800 m² EVA sheet = 13650 m²
    assert!((wp.total_qty - 13650.0).abs() < 0.2);
    for s in &sc_tun.intensity_series {
        let sum_m: f64 = s.monthly_values.iter().sum();
        assert!(
            (sum_m - s.total_qty).abs() < 0.2,
            "Monthly sum {} != total_qty {} for {}",
            sum_m,
            s.total_qty,
            s.category
        );
        assert!(s.recommended_units >= 1);
    }

    // 2. Verify standalone intensity SVG, combo_intensity SVG, DXF layer 11_INTENSITY_CHART, XLSX Sheet 3, Ch3 Table 3.2-1, and P6 .xer RT_Mat roundtrip
    let svg_int = render_schedule_svg(&sc_tun, None, "intensity", 0);
    assert!(svg_int.contains("class=\"intensity-bar\""));
    assert!(svg_int.contains("主要工程量月度施工强度图"));
    let svg_int_conc = render_schedule_svg(&sc_tun, None, "intensity:concrete", 0);
    assert!(svg_int_conc.contains("混凝土浇筑强度"));

    let dxf_p = export_schedule_dxf(&sc_tun, &td.path().join("intensity.dxf"), "combo").unwrap();
    let dxf_txt = fs::read_to_string(&dxf_p).unwrap();
    assert!(dxf_txt.contains("11_INTENSITY_CHART"));

    let xlsx_p = write_xlsx_schedule(&sc_tun, &td.path().join("intensity.xlsx")).unwrap();
    let zf = File::open(&xlsx_p).unwrap();
    let mut zarch = zip::ZipArchive::new(zf).unwrap();
    assert!(zarch.by_name("xl/worksheets/sheet3.xml").is_ok());

    let ch3_md = generate_construction_plan_ch3_markdown(&sc_tun);
    assert!(ch3_md.contains("表3.1-1 施工计划工期表"));
    assert!(ch3_md.contains("表3.2-1 主要工程量月度施工强度及高峰产能配置表"));
    assert!(!ch3_md.contains('`'));

    let xer_p = export_primavera_xer(&sc_tun, &td.path().join("mat_roundtrip.xer")).unwrap();
    let xer_txt = fs::read_to_string(&xer_p).unwrap();
    assert!(xer_txt.contains("RT_Mat"));
    let (re_proj, _) = import_schedule_file(&xer_p, false).unwrap();
    let re_sc = compute_schedule(&re_proj);
    assert!(re_sc.intensity_series.len() >= 4);

    // 3. Verify Parallel Critical Path Count == 2 on diamond parallel critical schedule
    let parallel_proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: "并列双关键线路测试".into(),
            start_date: "2027-03-01".into(),
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "进场准备".into(),
                duration: 5,
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "左线隧洞掘进".into(),
                duration: 40,
                predecessors: "1".into(),
                resources: vec![TaskResourceItem {
                    category: "earthwork".into(),
                    name: "左线石方".into(),
                    unit: "m³".into(),
                    quantity: 20000.0,
                }],
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 3,
                name: "右线隧洞掘进".into(),
                duration: 40,
                predecessors: "1".into(),
                resources: vec![TaskResourceItem {
                    category: "earthwork".into(),
                    name: "右线石方".into(),
                    unit: "m³".into(),
                    quantity: 20000.0,
                }],
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 4,
                name: "双洞贯通联合验收".into(),
                duration: 0,
                milestone: true,
                predecessors: "2, 3".into(),
                ..ScheduleTask::default()
            },
        ],
    };
    let p_sc = compute_schedule(&parallel_proj);
    assert_eq!(p_sc.critical_path_count, 2);
}

#[test]
fn test_zebra_v27_gzp_boq_leveling_subnet_spacetime_banana_nl_and_ch4() {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use open_zebra::boq_matcher::import_and_attach_boq_file;
    use open_zebra::cpm::level_resource_intensity;
    use open_zebra::export_dxf::export_schedule_dxf;
    use open_zebra::importers::export_open_gzp;
    use open_zebra::master_subnet::{
        extract_wbs_subproject, list_wbs_branches, refine_task_into_substeps,
    };
    use open_zebra::mcp_server::handle_mcp_tool_call;
    use open_zebra::models::TaskResourceItem;
    use open_zebra::nl_mutator::mutate_schedule_by_instruction;
    use open_zebra::plan_bridge::{
        generate_construction_plan_ch3_ch4_combined_markdown,
        generate_construction_plan_ch4_markdown,
    };
    use std::io::Write;

    let td = tempdir().unwrap();

    // === Module A: .gzp open container roundtrip + GZIP .gzp + DRM v2 diagnostic + BoQ Smart Matcher ===
    let tunnel = generate_from_engineering_template("tunnel", "", "2027-03-01", 600.0, 0, false);
    let sc_tun = compute_schedule(&tunnel);
    let gzp_path = export_open_gzp(&tunnel, &sc_tun, &td.path().join("open_pkg.gzp")).unwrap();
    let (gzp_reloaded, gzp_rep) = import_schedule_file(&gzp_path, false).unwrap();
    assert_eq!(gzp_reloaded.tasks.len(), tunnel.tasks.len());
    assert_eq!(gzp_rep["format"].as_str(), Some("gzp-zip-json"));

    // GZIP-compressed .gzp containing JSON
    let gz_gzp_path = td.path().join("compressed.gzp");
    {
        let f = File::create(&gz_gzp_path).unwrap();
        let mut enc = GzEncoder::new(f, Compression::default());
        enc.write_all(serde_json::to_string(&tunnel.to_json_value()).unwrap().as_bytes())
            .unwrap();
        enc.finish().unwrap();
    }
    let (gz_proj, gz_rep) = import_schedule_file(&gz_gzp_path, false).unwrap();
    assert_eq!(gz_proj.tasks.len(), tunnel.tasks.len());
    assert_eq!(gz_rep["format"].as_str(), Some("gzp-gzip-json"));

    // Synthetic Glodon DRM v2 Protobuf envelope detection (0x08 0x02 0x12 0x16 0x08 0x80 0x40 0x12 0x10 [16B] 0x1a 0x10 [16B])
    let drm_path = td.path().join("drm_v2.gzp");
    let mut drm_bytes = vec![0x08, 0x02, 0x12, 0x15, 0x08, 0x80, 0x40, 0x12, 0x10];
    drm_bytes.extend([0xAAu8; 16]);
    drm_bytes.extend([0x1a, 0x10]);
    drm_bytes.extend([0x55u8; 16]);
    fs::write(&drm_path, &drm_bytes).unwrap();
    let drm_err = import_schedule_file(&drm_path, false).unwrap_err().to_string();
    assert!(
        drm_err.contains("加密容器 v2"),
        "Expected DRM v2 diagnostic, got: {}",
        drm_err
    );

    // BoQ CSV smart matching onto a bare tunnel schedule
    let mut bare_tun = tunnel.clone();
    for t in &mut bare_tun.tasks {
        t.resources.clear();
    }
    let boq_csv_path = td.path().join("boq_list.csv");
    fs::write(
        &boq_csv_path,
        "清单编码,项目名称,项目特征,计量单位,工程量\n\
         040301001,主洞光面爆破石方洞挖,III类围岩钻爆,m³,45000\n\
         040302001,二次衬砌C35模筑混凝土,12m液压台车,m³,9800\n\
         040302002,二衬HRB400E钢筋制安,综合绑扎,t,540\n\
         ,小计,,m³,55340\n",
    )
    .unwrap();
    let boq_rep = import_and_attach_boq_file(&mut bare_tun, &boq_csv_path, true).unwrap();
    assert_eq!(boq_rep.total_items, 3);
    assert_eq!(boq_rep.matched_items, 3);
    let sc_boq = compute_schedule(&bare_tun);
    let conc_boq = sc_boq
        .intensity_series
        .iter()
        .find(|s| s.category == "concrete")
        .unwrap();
    assert!((conc_boq.total_qty - 9800.0).abs() < 0.2);
    assert!(conc_boq.concrete_mix.is_some());

    // === Module B: Capacity Redline + 1-Click Peak Shaving Resource Leveling (Zero Delay!) ===
    let mut lvl_proj = ScheduleProject {
        meta: ProjectMeta {
            project_name: "拌合站削峰填谷测试".into(),
            start_date: "2027-03-01".into(),
            ..ProjectMeta::default()
        },
        tasks: vec![
            ScheduleTask {
                seq: 1,
                name: "关键主线洞身浇筑A".into(),
                duration: 30,
                resources: vec![TaskResourceItem {
                    category: "concrete".into(),
                    name: "主线C30混凝土".into(),
                    unit: "m³".into(),
                    quantity: 4000.0,
                }],
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 2,
                name: "关键主线洞身浇筑B".into(),
                duration: 30,
                predecessors: "1".into(),
                resources: vec![TaskResourceItem {
                    category: "concrete".into(),
                    name: "主线后段混凝土".into(),
                    unit: "m³".into(),
                    quantity: 1200.0,
                }],
                ..ScheduleTask::default()
            },
            ScheduleTask {
                seq: 3,
                name: "非关键附属挡墙浇筑（含30天总时差）".into(),
                duration: 25,
                resources: vec![TaskResourceItem {
                    category: "concrete".into(),
                    name: "挡墙C25混凝土".into(),
                    unit: "m³".into(),
                    quantity: 3000.0,
                }],
                ..ScheduleTask::default()
            },
        ],
    };
    let sc_before_lvl = compute_schedule(&lvl_proj);
    let pk_before = sc_before_lvl.intensity_series[0].peak_value;
    assert!(pk_before >= 6800.0, "Expected initial March spike >= 6800, got {}", pk_before);

    let lvl_rep = level_resource_intensity(&mut lvl_proj, "concrete", Some(4500.0));
    assert_eq!(lvl_rep["duration_unchanged"].as_bool(), Some(true));
    assert!(lvl_rep["shifted_count"].as_u64().unwrap_or(0) >= 1);
    let sc_after_lvl = compute_schedule(&lvl_proj);
    assert_eq!(sc_after_lvl.total_calendar_days, sc_before_lvl.total_calendar_days);
    let pk_after = sc_after_lvl.intensity_series[0].peak_value;
    assert!(
        pk_after < pk_before - 2000.0,
        "Expected peak shaved by >2000 m³, before={} after={}",
        pk_before,
        pk_after
    );
    let svg_rl = render_schedule_svg(&sc_after_lvl, None, "intensity", 0);
    assert!(svg_rl.contains("class=\"intensity-redline\""));

    // === Module C: Master Schedule -> Special Plan Sub-Schedule Slicer & Task Refiner ===
    let branches = list_wbs_branches(&sc_tun);
    assert_eq!(branches.len(), 4);
    let (mut sub_proj, sub_rep) = extract_wbs_subproject(&tunnel, "二、主洞", true).unwrap();
    assert_eq!(sub_rep["milestone_aligned"].as_bool(), Some(true));
    assert!(sub_proj.meta.master_baseline.is_some());
    let sub_sc_before = compute_schedule(&sub_proj);
    let leaf_to_split = sub_sc_before
        .tasks
        .iter()
        .find(|t| !t.is_summary && !t.milestone && t.duration >= 10)
        .unwrap()
        .seq;
    let ref_rep = refine_task_into_substeps(&mut sub_proj, leaf_to_split, None).unwrap();
    assert_eq!(ref_rep["substep_count"].as_u64(), Some(3));
    let sub_sc_after = compute_schedule(&sub_proj);
    assert_eq!(
        sub_sc_after.total_calendar_days,
        sub_sc_before.total_calendar_days
    );

    // === Module D: Linear Time-Location Slope Chart (`spacetime`) & Banana S-Curve (`banana`) ===
    assert!(sc_tun.spacetime.total_length_m >= 600.0);
    assert!(!sc_tun.spacetime.activities.is_empty());
    assert!(!sc_tun.spacetime.step_checks.is_empty());
    for (&es_p, &ls_p) in sc_tun
        .banana_curve
        .daily_es_pct
        .iter()
        .zip(sc_tun.banana_curve.daily_ls_pct.iter())
    {
        assert!(es_p + 1e-6 >= ls_p);
    }
    assert_eq!(*sc_tun.banana_curve.daily_es_pct.last().unwrap(), 100.0);
    assert_eq!(*sc_tun.banana_curve.daily_ls_pct.last().unwrap(), 100.0);

    let svg_st = render_schedule_svg(&sc_tun, None, "spacetime", 0);
    assert!(svg_st.contains("class=\"spacetime-line"));
    assert!(svg_st.contains("K0+000"));
    let svg_ban = render_schedule_svg(&sc_tun, None, "banana", 0);
    assert!(svg_ban.contains("class=\"banana-envelope\""));
    assert!(svg_ban.contains("class=\"banana-es\""));

    let dxf_st = export_schedule_dxf(&sc_tun, &td.path().join("spacetime.dxf"), "spacetime").unwrap();
    assert!(fs::read_to_string(&dxf_st).unwrap().contains("13_SPACETIME_SLOPE"));
    let dxf_ban = export_schedule_dxf(&sc_tun, &td.path().join("banana.dxf"), "banana").unwrap();
    assert!(fs::read_to_string(&dxf_ban).unwrap().contains("12_SCURVE_BANANA"));

    // === Module E: `@数字员工` Multi-Clause Natural-Language Schedule Mutator & MCP Tools ===
    let mut nl_proj = tunnel.clone();
    let nl_rep = mutate_schedule_by_instruction(
        &mut nl_proj,
        "国庆停工7天；把二次衬砌工期压缩一半；新增工序 洞内机电联调 工期10天",
    )
    .unwrap();
    assert_eq!(nl_rep["applied_count"].as_u64(), Some(3));
    assert!(nl_proj.meta.holidays.iter().any(|h| h.name.contains("国庆")));
    assert_eq!(nl_proj.tasks.last().unwrap().name, "洞内机电联调");

    let json_in = td.path().join("mcp_in.json");
    fs::write(&json_in, serde_json::to_string(&tunnel.to_json_value()).unwrap()).unwrap();
    let mcp_mut_out = td.path().join("mcp_mut_out");
    let mcp_res = handle_mcp_tool_call(
        "zebra_mutate_schedule",
        &serde_json::json!({
            "input_file": json_in.to_string_lossy(),
            "instruction": "把所有开挖工期延长5天",
            "out_dir": mcp_mut_out.to_string_lossy(),
        }),
    )
    .unwrap();
    assert_eq!(mcp_res["ok"].as_bool(), Some(true));
    assert!(mcp_res["files"]["plan_ch4_markdown"].as_str().is_some());
    assert!(mcp_res["files"]["svg_spacetime_slope"].as_str().is_some());
    assert!(mcp_res["files"]["svg_banana_scurve"].as_str().is_some());

    // === Module F: Chapter 4 Resource Configuration Four Standard Tables + XLSX Sheet 4 ===
    let ch4_md = generate_construction_plan_ch4_markdown(&sc_tun);
    assert!(ch4_md.contains("表4.1-1 劳动力按工种分月动态投入计划表"));
    assert!(ch4_md.contains("表4.2-1 主要施工机械及特种设备进出场配置计划表"));
    assert!(ch4_md.contains("表4.3-1 主要工程材料及砂石骨料分月进场供应计划表"));
    assert!(ch4_md.contains("表4.4-1 主要测量、监控量测及试验检测仪器配置计划表"));
    assert!(ch4_md.contains("混凝土配套机制砂/细骨料"));
    assert!(!ch4_md.contains('`'));

    let ch34_md = generate_construction_plan_ch3_ch4_combined_markdown(&sc_tun);
    assert!(ch34_md.contains("表3.1-1") && ch34_md.contains("表4.2-1"));

    let xlsx4_p = write_xlsx_schedule(&sc_tun, &td.path().join("ch4_full.xlsx")).unwrap();
    let mut z4 = zip::ZipArchive::new(File::open(&xlsx4_p).unwrap()).unwrap();
    assert!(z4.by_name("xl/worksheets/sheet4.xml").is_ok());
}

#[test]
fn test_zebra_v28_five_parallel_domains_role_workloads_and_roadmap() {
    use open_zebra::mcp_server::handle_mcp_tool_call;
    use open_zebra::nl_mutator::mutate_schedule_by_instruction;
    use open_zebra::plan_bridge::generate_construction_plan_ch3_ch4_combined_markdown;
    let td = tempdir().unwrap();

    // 1. Verify all 5 parallel domains generate valid schedules, roles, resources & domain reports
    for (dom, tid, expected_ww) in [
        ("construction", "tunnel", 7),
        ("software", "ai_agent", 5),
        ("integration", "smart_campus", 6),
        ("research", "nsfc_topic", 5),
        ("general", "mfg_order", 6),
    ] {
        let proj = generate_from_engineering_template(tid, "", "2027-03-01", 600.0, 0, false);
        assert_eq!(proj.meta.domain, dom);
        assert_eq!(proj.meta.workweek_days, expected_ww);
        let sc = compute_schedule(&proj);
        assert!(sc.total_calendar_days >= sc.total_work_days);
        assert!(sc.role_workloads.total_person_days > 0);
        assert!(sc.role_workloads.roles.len() >= 4);
        assert!(!sc.intensity_series.is_empty());

        let svg_rm = render_schedule_svg(&sc, None, "roadmap", 0);
        assert!(svg_rm.contains("class=\"roadmap-swimlane\""));
        assert!(svg_rm.contains("class=\"roadmap-card"));

        let md = generate_construction_plan_ch3_ch4_combined_markdown(&sc);
        if dom == "construction" {
            assert!(md.contains("表3.1-1") && md.contains("表4.1-1"));
        } else {
            assert!(md.contains("项目总体进度排期与里程碑节点表"));
            assert!(md.contains("累计工时(人天)") && md.contains("折合人月"));
        }
    }

    // 2. Role concurrency redline & zero-delay 1-click role manpower peak-shaving
    let mut sw_proj = open_zebra::models::ScheduleProject::from_json(&serde_json::json!({
        "meta": { "domain": "software", "project_name": "AI中台排期", "start_date": "2027-03-01", "workweek_days": 5 },
        "tasks": [
            { "name": "核心网关开发A", "duration": 10, "role": "后端架构", "workers": 4 },
            { "name": "核心联调发布B", "duration": 10, "predecessors": "1", "role": "后端架构", "workers": 2 },
            { "name": "非关键数据导入工具", "duration": 6, "role": "后端架构", "workers": 3 }
        ]
    }));
    let sc_before = compute_schedule(&sw_proj);
    let be_role = sc_before
        .role_workloads
        .roles
        .iter()
        .find(|r| r.role == "后端架构")
        .unwrap();
    assert_eq!(be_role.peak_concurrent, 7); // 4 + 3 colliding at start!

    let mut_rep = mutate_schedule_by_instruction(
        &mut sw_proj,
        "后端架构并发上限设为5人；人力一键错峰平滑",
    )
    .unwrap();
    assert_eq!(mut_rep["applied_count"].as_u64(), Some(2));
    let sc_after = compute_schedule(&sw_proj);
    assert_eq!(sc_after.total_work_days, sc_before.total_work_days); // Zero delay!
    let af_role = sc_after
        .role_workloads
        .roles
        .iter()
        .find(|r| r.role == "后端架构")
        .unwrap();
    assert_eq!(af_role.peak_concurrent, 5); // Shifted task 3 behind task 1 (2 + 3 = 5 <= 5)!
    assert_eq!(af_role.over_cap_days, 0);

    // 3. MCP tool call with `domain: "software"`
    let mcp_out = td.path().join("mcp_sw");
    let res = handle_mcp_tool_call(
        "zebra_generate_from_template",
        &serde_json::json!({
            "domain": "software",
            "template_id": "ai_agent",
            "out_dir": mcp_out.to_string_lossy()
        }),
    )
    .unwrap();
    assert!(res["files"]["svg_role_roadmap"].as_str().is_some());
}

#[test]
fn test_zebra_v29_five_domain_pain_point_toolkits_and_mermaid_ics_csv() {
    use open_zebra::cpm::level_resource_intensity;
    use open_zebra::domain_toolkits::{
        analyze_and_calibrate_software_schedule, analyze_construction_claim_tia,
        apply_blind_bid_desensitization, apply_seasonal_weather_derating,
        audit_bidding_compliance_and_staffing, audit_research_grant_compliance,
        export_agile_tracker_csv, export_icalendar_ics, export_mermaid_gantt,
        import_mermaid_gantt, simulate_rush_order_and_countdown,
    };
    use open_zebra::mcp_server::handle_mcp_tool_call;

    let td = tempdir().unwrap();

    // 0. Cross-domain Mermaid Gantt export & re-import roundtrip + .ics + Agile CSV + Explainable Leveling Log
    let mut sw = generate_from_engineering_template("ai_agent", "AI智能体研发排期", "2027-03-01", 600.0, 0, false);
    let sw_sc = compute_schedule(&sw);
    let mmd = export_mermaid_gantt(&sw_sc);
    assert!(mmd.starts_with("gantt"));
    assert!(mmd.contains("excludes weekends"));
    assert!(mmd.contains("section "));
    assert!(mmd.contains(":crit"));

    let mmd_path = td.path().join("roadmap.mmd");
    fs::write(&mmd_path, &mmd).unwrap();
    let (re_proj, re_rep) = import_schedule_file(&mmd_path, false).unwrap();
    assert_eq!(re_rep["format"].as_str(), Some("mermaid-gantt"));
    assert_eq!(re_proj.meta.workweek_days, 5);
    assert_eq!(re_proj.tasks.len(), sw.tasks.len());
    let re_sc = compute_schedule(&re_proj);
    assert!(re_sc.warnings.is_empty());

    let parsed_direct = import_mermaid_gantt(&format!("```mermaid\n{}\n```", mmd)).unwrap();
    assert_eq!(parsed_direct.tasks.len(), sw.tasks.len());

    let ics = export_icalendar_ics(&sw_sc, true);
    assert!(ics.contains("BEGIN:VCALENDAR") && ics.contains("BEGIN:VEVENT") && ics.contains("END:VCALENDAR"));
    let csv_ag = export_agile_tracker_csv(&sw_sc, 10);
    assert!(csv_ag.starts_with("Issue Type,WBS,Summary,Epic/Phase,Assignee Role,Sprint,Story Points"));
    assert!(csv_ag.contains("Sprint 1"));

    // White-Box Explainable Leveling Log
    let mut lvl_proj = open_zebra::models::ScheduleProject::from_json(&serde_json::json!({
        "meta": { "domain": "software", "project_name": "白盒错峰测试", "start_date": "2027-03-01", "workweek_days": 5, "role_caps": { "后端架构": 5 } },
        "tasks": [
            { "name": "网关主干A", "duration": 8, "role": "后端架构", "workers": 4 },
            { "name": "网关主干B", "duration": 8, "predecessors": "1", "role": "后端架构", "workers": 2 },
            { "name": "旁路迁移脚本", "duration": 5, "role": "后端架构", "workers": 3 }
        ]
    }));
    let lvl_rep = level_resource_intensity(&mut lvl_proj, "role:后端架构", None);
    let exp_logs = lvl_rep["explainable_log"].as_array().unwrap();
    assert!(!exp_logs.is_empty());
    assert!(exp_logs[0].as_str().unwrap().contains("利用原总时差 TF="));

    // 1. Domain 1 (`construction`): Seasonal Weather Derating & Time Impact Claim (TIA)
    let mut pit = generate_from_engineering_template("pit", "市政深基坑工程", "2027-06-01", 600.0, 0, false);
    let pit_before = compute_schedule(&pit);
    let w_rep = apply_seasonal_weather_derating(&mut pit, "主汛期梅雨降效", "2027-06-10", "2027-07-15", 0.75, true);
    assert!(w_rep["affected_count"].as_u64().unwrap() > 0);
    assert!(w_rep["after_total_calendar_days"].as_i64().unwrap() > pit_before.total_calendar_days as i64);

    let pit_sc = compute_schedule(&pit);
    let crit_leaf = pit_sc.tasks.iter().find(|t| !t.is_summary && !t.milestone && t.is_critical).unwrap().seq;
    let tia = analyze_construction_claim_tia(&pit, crit_leaf, 12, "发包人原因（施工图纸迟延交付）", "支护深化变更图纸晚到12天").unwrap();
    assert!(tia["claimable_calendar_days"].as_i64().unwrap() >= 12);
    assert!(tia["report_markdown"].as_str().unwrap().contains("工期延误冲击推演（TIA）与索赔举证计算书"));

    // 2. Domain 2 (`software`): PERT 3-Point Estimation (`P50` & `P85`) + Bi-Weekly Sprint Capacity
    let pert_rep = analyze_and_calibrate_software_schedule(&mut sw, "medium", 0.80, 10, true);
    assert!(pert_rep["applied"].as_bool().unwrap());
    assert!(pert_rep["p85_buffer_work_days"].as_i64().unwrap() >= 1);
    assert!(!pert_rep["sprints"].as_array().unwrap().is_empty());
    assert!(pert_rep["report_markdown"].as_str().unwrap().contains("双周敏捷 Sprint 迭代容量与交付物排期表"));

    // 3. Domain 3 (`integration`): Bidding `★` Redline Audit + 1-Click Blind-Bid Desensitization
    let mut bid = generate_from_engineering_template("smart_campus", "某政务园区信息化建设项目", "2027-03-01", 600.0, 120, false);
    bid.meta.builder_unit = "某某数字科技股份有限公司".to_string();
    let bid_sc1 = compute_schedule(&bid);
    let audit1 = audit_bidding_compliance_and_staffing(&bid_sc1, 60, 30, true);
    assert!(audit1["fatal_redlines"].as_u64().unwrap() >= 2); // Over 60d limit + corporate name leak in blind bid!
    apply_blind_bid_desensitization(&mut bid);
    assert_eq!(bid.meta.builder_unit, "投标人");
    let bid_sc2 = compute_schedule(&bid);
    let audit2 = audit_bidding_compliance_and_staffing(&bid_sc2, 300, 15, true);
    assert_eq!(audit2["fatal_redlines"].as_u64(), Some(0));
    assert!(audit2["report_markdown"].as_str().unwrap().contains("近6个月社保局参保证明"));

    // 4. Domain 4 (`research`): NSFC Annual Person-Month (`<=12m/yr`) & Target-Linked Budget Justification
    let nsfc = generate_from_engineering_template("nsfc_topic", "国家自然科学基金面上项目", "2027-01-01", 600.0, 0, false);
    let nsfc_sc = compute_schedule(&nsfc);
    let grant_rep = audit_research_grant_compliance(&nsfc_sc, 55.0, 30.0);
    assert!(grant_rep["direct_budget_total_wan"].as_f64().unwrap() >= 55.0);
    assert!(!grant_rep["role_audits"].as_array().unwrap().is_empty());
    assert!(grant_rep["report_markdown"].as_str().unwrap().contains("紧扣“目标相关性”的直接经费分项测算依据说明"));

    // 5. Domain 5 (`general`): BOM Kitting Gate + Rush Order Simulation + `T-N` Countdown
    let mut mfg = generate_from_engineering_template("mfg_order", "非标产线交付排产", "2027-03-01", 600.0, 0, false);
    let mfg_sc_before = compute_schedule(&mfg);
    let last_work_seq = mfg_sc_before
        .tasks
        .iter()
        .rev()
        .find(|t| !t.is_summary && !t.milestone)
        .unwrap()
        .seq;
    let rush_rep = simulate_rush_order_and_countdown(
        &mut mfg,
        7,
        "海外VIP客户加急定制模组",
        10,
        4,
        "总装调试班",
        last_work_seq,
        true,
    );
    assert!(!rush_rep["kitting_gates"].as_array().unwrap().is_empty());
    assert!(rush_rep["rush_order_simulation"]["delivery_delay_calendar_days"].as_i64().unwrap() >= 10);
    assert!(rush_rep["report_markdown"].as_str().unwrap().contains("T-N 倒计时里程碑作战推进单"));

    // 6. Verify 7th MCP tool `zebra_domain_toolkit` end-to-end
    let bid_json = td.path().join("bid.json");
    fs::write(&bid_json, serde_json::to_string(&bid.to_json_value()).unwrap()).unwrap();
    let mcp_tk_out = td.path().join("mcp_tk_out");
    let tk_res = handle_mcp_tool_call(
        "zebra_domain_toolkit",
        &serde_json::json!({
            "input_file": bid_json.to_string_lossy(),
            "action": "bidding_audit",
            "blind_bid_mode": true,
            "out_dir": mcp_tk_out.to_string_lossy()
        }),
    )
    .unwrap();
    assert_eq!(tk_res["ok"].as_bool(), Some(true));
    assert!(tk_res["files"]["mermaid_gantt_mmd"].as_str().is_some());
    assert!(tk_res["files"]["icalendar_ics"].as_str().is_some());
    assert!(tk_res["files"]["agile_tracker_csv"].as_str().is_some());
    assert!(tk_res["files"]["domain_toolkit_report_md"].as_str().is_some());
}

#[test]
fn test_zebra_v30_clean_domain_exports_role_fte_roundtrip_and_hard_cap_queue() {
    use open_zebra::cpm::{level_manpower_hard_cap_queue, level_resource_intensity};
    use open_zebra::domain_toolkits::export_mermaid_gantt;
    use open_zebra::importers::import_schedule_file_with_domain;
    use open_zebra::nl_mutator::mutate_schedule_by_instruction;

    let td = tempdir().unwrap();

    // 1. A1 & A3: Non-construction deliverable export must have ZERO construction/concrete/tunnel leaks
    for (dom, tid, expected_doc_no) in [
        ("software", "ai_agent", "PMO-PLAN-01"),
        ("integration", "smart_campus", "BID-PLAN-01"),
        ("research", "nsfc_topic", "RES-PLAN-01"),
        ("general", "mfg_order", "OPS-PLAN-01"),
    ] {
        let proj = generate_from_engineering_template(tid, "", "2027-03-01", 600.0, 0, false);
        assert_eq!(proj.meta.domain, dom);
        assert_eq!(proj.meta.drawing_no, expected_doc_no);

        let out_dir = td.path().join(format!("export_{}", dom));
        let res = export_all_deliverables(&proj, &out_dir, "", "roadmap", false).unwrap();
        assert_eq!(res["ok"].as_bool(), Some(true));
        assert_eq!(res["domain"].as_str(), Some(dom));
        assert!(res["files"].get("plan_ch3_markdown").is_none());
        assert!(res["files"].get("plan_ch4_markdown").is_none());
        assert!(res["files"].get("svg_spacetime_slope").is_none());
        assert!(res["files"]["project_plan_markdown"].as_str().is_some());
        assert!(res["files"]["domain_toolkit_report_md"].as_str().is_some());

        for entry in fs::read_dir(&out_dir).unwrap().flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            for forbidden_name in ["施工", "时空斜率", "斑马开放包"] {
                assert!(
                    !fname.contains(forbidden_name),
                    "Domain {} leaked construction filename: {}",
                    dom,
                    fname
                );
            }
            let p = entry.path();
            if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                if matches!(ext, "md" | "json" | "svg" | "dxf" | "mmd") {
                    let body = fs::read_to_string(&p).unwrap();
                    for forbidden_txt in [
                        "混凝土",
                        "细骨料",
                        "拌合站",
                        "施组-进度-01",
                        "建设单位",
                        "监理单位",
                        "施工总承包单位",
                        "项目总工",
                    ] {
                        assert!(
                            !body.contains(forbidden_txt),
                            "Domain {} file {} leaked construction string '{}'",
                            dom,
                            fname,
                            forbidden_txt
                        );
                    }
                }
            }
        }
    }

    // 2. A2 & B2 & B4: CSV + XLSX + Mermaid import/export roundtrip with `负责角色/负责人`, fractional `0.5` FTE, and `工作量(人天)` -> duration
    let csv_path = td.path().join("team_schedule.csv");
    let csv_text = concat!(
        "任务名称,工期,前置,负责角色,人数,工作量\n",
        "混合检索(RAG)与多路重排引擎开发,10,,后端架构,2,\n",
        "管理后台兼职前端联调,8,1SS+2,张三,0.5,\n",
        "评测基准集清洗(按工作量推算),,1,张三,0.5,3\n",
        "高并发压测优化(按20人天÷4人算工期),,2,后端架构,4,20\n"
    );
    fs::write(&csv_path, csv_text).unwrap();

    let (sw_imp, imp_rep) =
        import_schedule_file_with_domain(&csv_path, false, Some("software")).unwrap();
    assert_eq!(imp_rep["imported_tasks"].as_u64(), Some(4));
    assert_eq!(sw_imp.meta.domain, "software");
    assert_eq!(sw_imp.meta.workweek_days, 5);
    assert_eq!(sw_imp.meta.drawing_no, "PMO-PLAN-01");
    assert_eq!(sw_imp.tasks[0].role, "后端架构");
    assert!((sw_imp.tasks[0].effective_fte() - 2.0).abs() < 1e-6);
    assert_eq!(sw_imp.tasks[1].role, "张三");
    assert!((sw_imp.tasks[1].effective_fte() - 0.5).abs() < 1e-6);
    assert_eq!(sw_imp.tasks[2].duration, 6); // 3 person-days / 0.5 FTE = 6 workdays
    assert_eq!(sw_imp.tasks[3].duration, 5); // 20 person-days / 4 FTE = 5 workdays

    let sw_imp_sc = compute_schedule(&sw_imp);
    // Verify roadmap SVG clean card truncation (no half-cut unmatched opening parenthesis like `混合检索(RA (10d`)
    let rm_svg = render_schedule_svg(&sw_imp_sc, None, "roadmap", 0);
    assert!(!rm_svg.contains("混合检索(RA ("));
    assert!(rm_svg.contains("<title>[1] 混合检索(RAG)与多路重排引擎开发"));

    // Verify XLSX roundtrip preserves `负责角色` and has zero concrete Sheet 4 in software domain
    let sw_xlsx = write_xlsx_schedule(&sw_imp_sc, &td.path().join("sw_roundtrip.xlsx")).unwrap();
    let (xlsx_re, _) =
        import_schedule_file_with_domain(&sw_xlsx, false, Some("software")).unwrap();
    assert_eq!(xlsx_re.tasks[0].role, "后端架构");
    assert_eq!(xlsx_re.tasks[1].role, "张三");

    // Verify Mermaid `.mmd` lossless role + fractional 0.5 FTE + software domain roundtrip
    let mmd_str = export_mermaid_gantt(&sw_imp_sc);
    assert!(mmd_str.contains("%% open-zebra-domain: software"));
    assert!(mmd_str.contains("fte=0.5"));
    let mmd_file = td.path().join("sw_roundtrip.mmd");
    fs::write(&mmd_file, &mmd_str).unwrap();
    let (mmd_re, _) = import_schedule_file_with_domain(&mmd_file, false, None).unwrap();
    assert_eq!(mmd_re.meta.domain, "software");
    let mmd_re_sc = compute_schedule(&mmd_re);
    let mmd_leaves: Vec<_> = mmd_re_sc.tasks.iter().filter(|t| !t.is_summary).collect();
    assert_eq!(mmd_leaves.len(), 4);
    assert_eq!(mmd_leaves[0].role, "后端架构");
    assert_eq!(mmd_leaves[1].role, "张三");
    assert!((mmd_leaves[1].effective_registered_fte() - 0.5).abs() < 1e-6);

    // 3. B1 & B2: Two parallel `TF=0` critical tasks (`10d`, `2` `后端架构` each) with team cap of ONLY `2` backend devs!
    let base_parallel = ScheduleProject::from_json(&json!({
        "meta": {
            "domain": "software",
            "project_name": "2名后端排期死锁实测",
            "start_date": "2027-03-01",
            "workweek_days": 5,
            "role_caps": { "后端架构": 2 }
        },
        "tasks": [
            { "name": "核心支付网关重构", "duration": 10, "role": "后端架构", "workers": 2 },
            { "name": "核心订单账务引擎", "duration": 10, "role": "后端架构", "workers": 2 },
            { "name": "张三兼职脚本A", "duration": 5, "role": "张三", "workers_fte": 0.6 },
            { "name": "张三兼职脚本B", "duration": 5, "role": "张三", "workers_fte": 0.8 }
        ]
    }));
    let sc_init = compute_schedule(&base_parallel);
    assert_eq!(sc_init.total_work_days, 10);
    // Verify individual assignee `张三` concurrent FTE 0.6 + 0.8 = 1.4 > 1.0 triggers `分身撞车预警`
    assert!(sc_init.warnings.iter().any(|w| w.contains("分身撞车预警") && w.contains("张三")));

    // Mode ①: Zero-Delay Peak Shaving -> cannot move TF=0 tasks without delaying deadline, so must emit `shortage_gaps` (`人力缺口协调清单`)
    let mut p_mode1 = base_parallel.clone();
    let rep_m1 = level_resource_intensity(&mut p_mode1, "role:后端架构", Some(2.0));
    assert_eq!(rep_m1["total_work_days"].as_i64(), Some(10));
    let gaps = rep_m1["shortage_gaps"].as_array().unwrap();
    assert!(!gaps.is_empty());
    assert_eq!(gaps[0]["shortage_fte"].as_f64(), Some(2.0));
    assert_eq!(gaps[0]["shortage_person_days"].as_f64(), Some(20.0));
    assert!(rep_m1["explainable_log"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s.as_str().unwrap_or("").contains("人力缺口协调清单")));

    // Mode ②: Hard Manpower Cap Auto-Queueing -> strictly enforces `后端架构 <= 2` & `张三 <= 1`, extending finish date to true deliverable date!
    let mut p_mode2 = base_parallel.clone();
    let rep_m2 = level_manpower_hard_cap_queue(&mut p_mode2, "role_all", None);
    assert_eq!(rep_m2["mode"].as_str(), Some("hard_cap_queue"));
    assert_eq!(rep_m2["after_work_days"].as_i64(), Some(20)); // +10 workdays queued!
    assert_eq!(rep_m2["added_work_days"].as_i64(), Some(10));
    let sc_m2 = compute_schedule(&p_mode2);
    let be_after = sc_m2
        .role_workloads
        .roles
        .iter()
        .find(|r| r.role == "后端架构")
        .unwrap();
    assert_eq!(be_after.peak_concurrent, 2);
    assert_eq!(be_after.over_cap_days, 0);
    let zs_after = sc_m2
        .role_workloads
        .roles
        .iter()
        .find(|r| r.role == "张三")
        .unwrap();
    assert!(zs_after.peak_concurrent_fte <= 1.0 + 1e-6);
    assert_eq!(zs_after.over_cap_days, 0);
    assert!(rep_m2["explainable_log"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s.as_str().unwrap_or("").contains("真实最快可交付完工日为")));

    // Also test `@数字员工` NL instruction trigger for Mode ②
    let mut p_nl = base_parallel.clone();
    let nl_rep = mutate_schedule_by_instruction(&mut p_nl, "后端架构硬上限2人自动排队顺延").unwrap();
    assert!(nl_rep["applied_count"].as_u64().unwrap() >= 1);
    let sc_nl = compute_schedule(&p_nl);
    assert_eq!(sc_nl.total_work_days, 20);
}
