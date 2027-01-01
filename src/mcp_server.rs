//! All-in-one deliverable bundle exporter & zero-dependency MCP stdio JSON-RPC 2.0 server.

use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use crate::adm::build_adm_network;
use crate::boq_matcher::import_and_attach_boq_file;
use crate::cpm::{compute_schedule, level_manpower_hard_cap_queue, level_resource_intensity};
use crate::domain_toolkits::{
    analyze_and_calibrate_software_schedule, analyze_construction_claim_tia,
    apply_blind_bid_desensitization, apply_seasonal_weather_derating,
    audit_bidding_compliance_and_staffing, audit_research_grant_compliance,
    export_agile_tracker_csv, export_icalendar_ics, export_mermaid_gantt,
    generate_default_domain_toolkit_markdown, simulate_rush_order_and_countdown,
};
use crate::export_dxf::export_schedule_dxf;
use crate::importers::{
    export_msproject_xml, export_open_gzp, import_schedule_file_with_domain, write_xlsx_schedule,
};
use crate::master_subnet::extract_wbs_subproject;
use crate::models::ScheduleProject;
use crate::nl_mutator::mutate_schedule_by_instruction;
use crate::plan_bridge::{
    build_resource_bus_payload, generate_construction_plan_ch3_ch4_combined_markdown,
    generate_construction_plan_ch3_markdown, generate_construction_plan_ch4_markdown,
    generate_domain_project_plan_markdown,
};
use crate::render_svg::{export_svg_to_png, render_schedule_svg};
use crate::templates_lib::generate_from_engineering_template;
use crate::util::slice_chars;
use crate::xer_reader::export_primavera_xer;

pub fn export_all_deliverables(
    project: &ScheduleProject,
    out_dir: &Path,
    stem: &str,
    view: &str,
    include_png: bool,
) -> Result<Value> {
    fs::create_dir_all(out_dir)?;
    let out = fs::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_path_buf());

    let dom = crate::domain_profiles::normalize_domain(&project.meta.domain);
    let is_const = dom == "construction";
    let mut clean_proj = project.clone();
    if !is_const {
        clean_proj.meta.apply_domain_override(dom);
    }

    let sched = compute_schedule(&clean_proj);
    let adm = build_adm_network(&sched);

    let raw_stem = if !stem.trim().is_empty() {
        stem.trim()
    } else if !sched.meta.project_name.trim().is_empty() {
        sched.meta.project_name.trim()
    } else {
        "schedule"
    };
    let mut safe_stem: String = raw_stem
        .chars()
        .map(|c| {
            if matches!(
                c,
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ' '
            ) {
                '_'
            } else {
                c
            }
        })
        .collect();
    safe_stem = slice_chars(&safe_stem, 60);
    if safe_stem.is_empty() {
        safe_stem = "schedule".to_string();
    }

    let eff_view = if is_const {
        if view.trim().is_empty() {
            "combo"
        } else {
            view
        }
    } else if view.trim().is_empty() || view == "combo" {
        "roadmap"
    } else {
        view
    };

    let json_path = out.join(format!("{}.json", safe_stem));
    fs::write(
        &json_path,
        serde_json::to_string_pretty(&clean_proj.to_json_value())?,
    )?;

    let mut files = serde_json::Map::new();
    files.insert("project_json".into(), json!(json_path.to_string_lossy()));

    if is_const {
        let svg_combo = render_schedule_svg(&sched, Some(&adm), eff_view, 0);
        let svg_path = out.join(format!("{}_{}.svg", safe_stem, eff_view));
        fs::write(&svg_path, &svg_combo)?;

        let svg_gantt_path = out.join(format!("{}_施工进度横道图.svg", safe_stem));
        let svg_gantt_str = render_schedule_svg(&sched, Some(&adm), "gantt", 0);
        fs::write(&svg_gantt_path, &svg_gantt_str)?;

        let svg_net_path = out.join(format!("{}_双代号时标网络图.svg", safe_stem));
        let svg_net_str = render_schedule_svg(&sched, Some(&adm), "network", 0);
        fs::write(&svg_net_path, &svg_net_str)?;

        let svg_intensity_path = out.join(format!("{}_施工强度分布图.svg", safe_stem));
        let svg_intensity_str = render_schedule_svg(&sched, Some(&adm), "intensity", 0);
        fs::write(&svg_intensity_path, &svg_intensity_str)?;

        let svg_banana_path = out.join(format!("{}_S曲线与香蕉包络图.svg", safe_stem));
        let svg_banana_str = render_schedule_svg(&sched, Some(&adm), "banana", 0);
        fs::write(&svg_banana_path, &svg_banana_str)?;

        let svg_spacetime_path = out.join(format!("{}_形象进度时空斜率图.svg", safe_stem));
        let svg_spacetime_str = render_schedule_svg(&sched, Some(&adm), "spacetime", 0);
        fs::write(&svg_spacetime_path, &svg_spacetime_str)?;

        let svg_roadmap_path = out.join(format!("{}_角色泳道路线图.svg", safe_stem));
        let svg_roadmap_str = render_schedule_svg(&sched, Some(&adm), "roadmap", 0);
        fs::write(&svg_roadmap_path, &svg_roadmap_str)?;

        let dxf_path = export_schedule_dxf(
            &sched,
            &out.join(format!("{}_CAD双图施工附图.dxf", safe_stem)),
            eff_view,
        )?;
        let xlsx_path = write_xlsx_schedule(
            &sched,
            &out.join(format!("{}_进度与劳动力台账.xlsx", safe_stem)),
        )?;
        let msp_xml_path = export_msproject_xml(
            &sched,
            &out.join(format!("{}_MSProject互通.xml", safe_stem)),
        )?;
        let p6_xer_path = export_primavera_xer(
            &sched,
            &out.join(format!("{}_PrimaveraP6互通.xer", safe_stem)),
        )?;
        let gzp_path = export_open_gzp(
            &clean_proj,
            &sched,
            &out.join(format!("{}_斑马开放包.gzp", safe_stem)),
        )?;

        let ch3_md_path = out.join(format!("{}_施工方案第3章表3.1-1.md", safe_stem));
        fs::write(
            &ch3_md_path,
            generate_construction_plan_ch3_markdown(&sched),
        )?;

        let ch4_md_path = out.join(format!("{}_施工方案第4章资源配置计划.md", safe_stem));
        fs::write(
            &ch4_md_path,
            generate_construction_plan_ch4_markdown(&sched),
        )?;

        let ch34_md_path = out.join(format!("{}_施工方案第3及4章进度资源合册.md", safe_stem));
        fs::write(
            &ch34_md_path,
            generate_construction_plan_ch3_ch4_combined_markdown(&sched),
        )?;

        let res_bus_path = out.join("resource_bus.json");
        fs::write(
            &res_bus_path,
            serde_json::to_string_pretty(&build_resource_bus_payload(&sched))?,
        )?;

        let mmd_path = out.join(format!("{}_Mermaid甘特代码.mmd", safe_stem));
        fs::write(&mmd_path, export_mermaid_gantt(&sched))?;

        let ics_path = out.join(format!("{}_里程碑日历提醒.ics", safe_stem));
        fs::write(&ics_path, export_icalendar_ics(&sched, true))?;

        let agile_csv_path = out.join(format!("{}_敏捷看板互通.csv", safe_stem));
        fs::write(&agile_csv_path, export_agile_tracker_csv(&sched, 10))?;

        files.insert("svg_primary".into(), json!(svg_path.to_string_lossy()));
        files.insert("svg_gantt".into(), json!(svg_gantt_path.to_string_lossy()));
        files.insert("svg_network".into(), json!(svg_net_path.to_string_lossy()));
        files.insert(
            "svg_intensity".into(),
            json!(svg_intensity_path.to_string_lossy()),
        );
        files.insert(
            "svg_banana_scurve".into(),
            json!(svg_banana_path.to_string_lossy()),
        );
        files.insert(
            "svg_spacetime_slope".into(),
            json!(svg_spacetime_path.to_string_lossy()),
        );
        files.insert(
            "svg_role_roadmap".into(),
            json!(svg_roadmap_path.to_string_lossy()),
        );
        files.insert("autocad_dxf".into(), json!(dxf_path.to_string_lossy()));
        files.insert("excel_xlsx".into(), json!(xlsx_path.to_string_lossy()));
        files.insert(
            "msproject_xml".into(),
            json!(msp_xml_path.to_string_lossy()),
        );
        files.insert(
            "primavera_p6_xer".into(),
            json!(p6_xer_path.to_string_lossy()),
        );
        files.insert("open_zebra_gzp".into(), json!(gzp_path.to_string_lossy()));
        files.insert(
            "mermaid_gantt_mmd".into(),
            json!(mmd_path.to_string_lossy()),
        );
        files.insert(
            "icalendar_ics".into(),
            json!(ics_path.to_string_lossy()),
        );
        files.insert(
            "agile_tracker_csv".into(),
            json!(agile_csv_path.to_string_lossy()),
        );
        files.insert(
            "plan_ch3_markdown".into(),
            json!(ch3_md_path.to_string_lossy()),
        );
        files.insert(
            "plan_ch4_markdown".into(),
            json!(ch4_md_path.to_string_lossy()),
        );
        files.insert(
            "plan_ch3_ch4_combined_markdown".into(),
            json!(ch34_md_path.to_string_lossy()),
        );
        files.insert(
            "resource_bus_json".into(),
            json!(res_bus_path.to_string_lossy()),
        );

        if include_png {
            let primary_png = out.join(format!("{}_{}_300dpi.png", safe_stem, eff_view));
            let gantt_png = out.join(format!("{}_施工进度横道图_300dpi.png", safe_stem));
            let net_png = out.join(format!("{}_双代号时标网络图_300dpi.png", safe_stem));
            match (
                export_svg_to_png(&svg_combo, &primary_png, 2.0),
                export_svg_to_png(&svg_gantt_str, &gantt_png, 2.0),
                export_svg_to_png(&svg_net_str, &net_png, 2.0),
            ) {
                (Ok(p1), Ok(p2), Ok(p3)) => {
                    files.insert("png_primary_300dpi".into(), json!(p1.to_string_lossy()));
                    files.insert("png_gantt_300dpi".into(), json!(p2.to_string_lossy()));
                    files.insert("png_network_300dpi".into(), json!(p3.to_string_lossy()));
                }
                (r1, r2, r3) => {
                    let err_msg = r1
                        .err()
                        .or_else(|| r2.err())
                        .or_else(|| r3.err())
                        .map(|e| e.to_string())
                        .unwrap_or_default();
                    files.insert("png_warning".into(), json!(err_msg));
                }
            }
        }
    } else {
        // Non-construction domains (`software` / `integration` / `research` / `general`):
        // Strict domain-clean deliverable bundle — ZERO construction/concrete/tunnel filenames or content!
        let svg_primary_str = render_schedule_svg(&sched, Some(&adm), eff_view, 0);
        let svg_path = out.join(format!("{}_{}.svg", safe_stem, eff_view));
        fs::write(&svg_path, &svg_primary_str)?;

        let svg_roadmap_path = out.join(format!("{}_角色泳道路线图.svg", safe_stem));
        let svg_roadmap_str = render_schedule_svg(&sched, Some(&adm), "roadmap", 0);
        fs::write(&svg_roadmap_path, &svg_roadmap_str)?;

        let svg_gantt_path = out.join(format!("{}_项目甘特进度图.svg", safe_stem));
        let svg_gantt_str = render_schedule_svg(&sched, Some(&adm), "gantt", 0);
        fs::write(&svg_gantt_path, &svg_gantt_str)?;

        let svg_net_path = out.join(format!("{}_逻辑依赖网络图.svg", safe_stem));
        let svg_net_str = render_schedule_svg(&sched, Some(&adm), "network", 0);
        fs::write(&svg_net_path, &svg_net_str)?;

        let svg_intensity_path = out.join(format!("{}_人力与资源负荷分布图.svg", safe_stem));
        let svg_intensity_str = render_schedule_svg(&sched, Some(&adm), "intensity", 0);
        fs::write(&svg_intensity_path, &svg_intensity_str)?;

        let svg_banana_path = out.join(format!("{}_累计进度S曲线与香蕉图.svg", safe_stem));
        let svg_banana_str = render_schedule_svg(&sched, Some(&adm), "banana", 0);
        fs::write(&svg_banana_path, &svg_banana_str)?;

        let dxf_path = export_schedule_dxf(
            &sched,
            &out.join(format!("{}_AutoCAD进度矢量图.dxf", safe_stem)),
            "gantt",
        )?;
        let xlsx_path = write_xlsx_schedule(
            &sched,
            &out.join(format!("{}_排期与人力工时台账.xlsx", safe_stem)),
        )?;
        let msp_xml_path = export_msproject_xml(
            &sched,
            &out.join(format!("{}_MSProject互通.xml", safe_stem)),
        )?;
        let p6_xer_path = export_primavera_xer(
            &sched,
            &out.join(format!("{}_PrimaveraP6互通.xer", safe_stem)),
        )?;
        let gzp_path = export_open_gzp(
            &clean_proj,
            &sched,
            &out.join(format!("{}_开放项目存档包.gzp", safe_stem)),
        )?;

        let plan_md_path = out.join(format!("{}_项目排期与人力工时总册.md", safe_stem));
        fs::write(&plan_md_path, generate_domain_project_plan_markdown(&sched))?;

        let toolkit_md_path = out.join(format!("{}_领域专项报告.md", safe_stem));
        fs::write(
            &toolkit_md_path,
            generate_default_domain_toolkit_markdown(&clean_proj, &sched),
        )?;

        let res_bus_path = out.join("resource_bus.json");
        fs::write(
            &res_bus_path,
            serde_json::to_string_pretty(&build_resource_bus_payload(&sched))?,
        )?;

        let mmd_path = out.join(format!("{}_Mermaid甘特代码.mmd", safe_stem));
        fs::write(&mmd_path, export_mermaid_gantt(&sched))?;

        let ics_path = out.join(format!("{}_里程碑日历提醒.ics", safe_stem));
        fs::write(&ics_path, export_icalendar_ics(&sched, true))?;

        let agile_csv_path = out.join(format!("{}_敏捷看板互通.csv", safe_stem));
        fs::write(&agile_csv_path, export_agile_tracker_csv(&sched, 10))?;

        files.insert("svg_primary".into(), json!(svg_path.to_string_lossy()));
        files.insert(
            "svg_role_roadmap".into(),
            json!(svg_roadmap_path.to_string_lossy()),
        );
        files.insert("svg_gantt".into(), json!(svg_gantt_path.to_string_lossy()));
        files.insert("svg_network".into(), json!(svg_net_path.to_string_lossy()));
        files.insert(
            "svg_intensity".into(),
            json!(svg_intensity_path.to_string_lossy()),
        );
        files.insert(
            "svg_banana_scurve".into(),
            json!(svg_banana_path.to_string_lossy()),
        );
        files.insert("autocad_dxf".into(), json!(dxf_path.to_string_lossy()));
        files.insert("excel_xlsx".into(), json!(xlsx_path.to_string_lossy()));
        files.insert(
            "msproject_xml".into(),
            json!(msp_xml_path.to_string_lossy()),
        );
        files.insert(
            "primavera_p6_xer".into(),
            json!(p6_xer_path.to_string_lossy()),
        );
        files.insert("open_zebra_gzp".into(), json!(gzp_path.to_string_lossy()));
        files.insert(
            "mermaid_gantt_mmd".into(),
            json!(mmd_path.to_string_lossy()),
        );
        files.insert(
            "icalendar_ics".into(),
            json!(ics_path.to_string_lossy()),
        );
        files.insert(
            "agile_tracker_csv".into(),
            json!(agile_csv_path.to_string_lossy()),
        );
        files.insert(
            "project_plan_markdown".into(),
            json!(plan_md_path.to_string_lossy()),
        );
        files.insert(
            "domain_toolkit_report_md".into(),
            json!(toolkit_md_path.to_string_lossy()),
        );
        files.insert(
            "resource_bus_json".into(),
            json!(res_bus_path.to_string_lossy()),
        );

        if include_png {
            let primary_png = out.join(format!("{}_{}_300dpi.png", safe_stem, eff_view));
            let roadmap_png = out.join(format!("{}_角色泳道路线图_300dpi.png", safe_stem));
            let gantt_png = out.join(format!("{}_项目甘特进度图_300dpi.png", safe_stem));
            match (
                export_svg_to_png(&svg_primary_str, &primary_png, 2.0),
                export_svg_to_png(&svg_roadmap_str, &roadmap_png, 2.0),
                export_svg_to_png(&svg_gantt_str, &gantt_png, 2.0),
            ) {
                (Ok(p1), Ok(p2), Ok(p3)) => {
                    files.insert("png_primary_300dpi".into(), json!(p1.to_string_lossy()));
                    files.insert("png_roadmap_300dpi".into(), json!(p2.to_string_lossy()));
                    files.insert("png_gantt_300dpi".into(), json!(p3.to_string_lossy()));
                }
                (r1, r2, r3) => {
                    let err_msg = r1
                        .err()
                        .or_else(|| r2.err())
                        .or_else(|| r3.err())
                        .map(|e| e.to_string())
                        .unwrap_or_default();
                    files.insert("png_warning".into(), json!(err_msg));
                }
            }
        }
    }

    Ok(json!({
        "ok": true,
        "engine": "open-zebra-rust",
        "domain": sched.meta.domain,
        "project_name": sched.meta.project_name,
        "start_date": sched.start_date,
        "end_date": sched.end_date,
        "total_work_days": sched.total_work_days,
        "total_calendar_days": sched.total_calendar_days,
        "task_count": sched.tasks.len(),
        "adm_node_count": adm.nodes.len(),
        "adm_lane_count": adm.lane_count,
        "critical_path": sched.critical_path_names,
        "peak_single_shift_workers": sched.peak_single_shift_workers,
        "peak_two_shift_registered_workers": sched.peak_registered_workers,
        "warnings": sched.warnings,
        "compression_advice": sched.compression_advice,
        "files": Value::Object(files),
    }))
}

pub fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "zebra_generate_from_template",
            "description": "按工程专业母板（抽蓄/隧洞钻爆 tunnel、深基坑 pit、房建主体高支模 building、钢结构厂房 steel、市政道路管网 road）和主控工程量确定性自动排期并链好 FS/SS+Lag 逻辑，一键生成三图同轴 SVG/原生300DPI PNG、双代号时标网络图、原生分图层 AutoCAD .dxf、Excel .xlsx、MS Project .xml 及施工方案第3章《表3.1-1》。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "domain": {
                        "type": "string",
                        "description": "并列项目排期模式: construction (工程横道图) | software (软件/AI研发) | integration (政企招投标集成) | research (科研课题立项) | general (通用项目/制造运营)"
                    },
                    "template_id": {
                        "type": "string",
                        "description": "行业母板ID: 工程(tunnel|pit|building|steel|road) | 软件(ai_agent|saas_product|mobile_app) | 政企(smart_campus|xinchuang_mig|data_gov) | 科研(nsfc_topic|univ_ent_joint|thesis_capstone) | 通用(mfg_order|product_launch|org_rollout)"
                    },
                    "project_name": {"type": "string", "description": "工程进度计划正式名称"},
                    "start_date": {"type": "string", "description": "计划开工日期 YYYY-MM-DD"},
                    "main_length_m": {"type": "number", "description": "主控长度或规模（如隧洞/道路长度 m，默认 600）"},
                    "contract_limit_days": {"type": "integer", "description": "合同总工期上限日历天（0为不限）"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"}
                },
                "required": ["template_id", "out_dir"]
            }
        },
        {
            "name": "zebra_import_and_convert",
            "description": "将任意 Microsoft Project (.mpp/.xml)、Oracle Primavera P6 (.xer)、Excel/CSV (.xlsx/.xls/.csv，支持负责角色/负责人、小数FTE人力、工作量列)、Mermaid (.mmd)、进度表 (.pdf) 或 JSON 导入 OpenZebra v3.0 Rust 引擎，按所属领域 (domain) 一键导出全套进度、人力与互通交付包。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_file": {"type": "string", "description": "输入文件路径 (.mpp / .xer / .xlsx / .xls / .csv / .mmd / .xml / .pdf / .json)"},
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"},
                    "auto_link": {"type": "boolean", "description": "若缺失前置关系是否自动推导逻辑链（默认 true）"}
                },
                "required": ["input_file", "out_dir"]
            }
        },
        {
            "name": "zebra_build_custom_schedule",
            "description": "传入自定义项目排期与人力列表（支持五大领域 domain、多级 WBS level、负责角色/具体人名、小数 FTE 兼职人力、工作量(人天)÷人数自动算工期、1SS+5/2FS-1 速记搭接、里程碑），精确计算 CPM 六时参数并按领域生成全套交付文件。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": {
                        "type": "object",
                        "description": "包含 meta (domain, project_name, start_date, workweek_days, role_caps...) 与 tasks 数组的完整进度对象"
                    },
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"},
                    "view": {"type": "string", "description": "主视图模式: roadmap | combo | gantt | network | labor"}
                },
                "required": ["project", "out_dir"]
            }
        },
        {
            "name": "zebra_mutate_schedule",
            "description": "@数字员工 自然语言改排期与双模式排人力引擎：对已有进度文件执行中文指令（支持『保死线零延误错峰+缺口清单』与『锁人数硬人力上限自动排队顺延算真实交付日』），自动重算 CPM 并按领域导出全套交付物。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_file": {"type": "string", "description": "输入进度文件路径 (.json / .mpp / .xer / .xlsx / .csv / .mmd / .xml / .gzp)"},
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "instruction": {"type": "string", "description": "中文改期或排人力指令（支持分号分隔多条复合指令）"},
                    "level_category": {"type": "string", "description": "可选：执行排人力/资源调平类别 (role:角色名 | role_all | workers | concrete | earthwork | rebar_steel)"},
                    "level_mode": {"type": "string", "description": "排人力决策模式: zero_delay (模式①保死线零延误+缺口清单) | hard_cap_queue (模式②锁人数硬上限自动排队顺延算真实交付日)"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"}
                },
                "required": ["input_file", "instruction", "out_dir"]
            }
        },
        {
            "name": "zebra_extract_subschedule",
            "description": "从全场总控进度大表（.xer/.mpp/.xlsx/.json）按 WBS 序号、编码或关键词一键抽取独立子项目/专项排期计划，自动锁定总控里程碑红线并按领域导出交付包。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_file": {"type": "string", "description": "总控进度计划文件路径 (.xer / .mpp / .xlsx / .xml / .json)"},
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "selector": {"type": "string", "description": "要抽取的 WBS 分部/阶段序号、编码（如 '2' 或 '1.2'）或名称关键词"},
                    "lock_master_milestones": {"type": "boolean", "description": "是否自动锁定总控节点死线红线（默认 true）"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"}
                },
                "required": ["input_file", "selector", "out_dir"]
            }
        },
        {
            "name": "zebra_attach_boq",
            "description": "将 Excel 或 CSV 清单 (BoQ) 一键智能语义匹配并批量挂载到进度计划对应任务上，自动核算月度强度与资源配置，导出全套交付物。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "schedule_file": {"type": "string", "description": "进度计划文件路径 (.json / .mpp / .xer / .xlsx / .xml)"},
                    "boq_file": {"type": "string", "description": "清单文件路径 (.xlsx / .csv / .tsv / .json)"},
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "replace_existing": {"type": "boolean", "description": "是否清空原有挂量后重新挂载（默认 false 追加合并）"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"}
                },
                "required": ["schedule_file", "boq_file", "out_dir"]
            }
        },
        {
            "name": "zebra_domain_toolkit",
            "description": "五大领域从业者一线痛点专用引擎：①工程施工（冬雨季工效折减 weather_derating / 工期延误索赔冲击推演 TIA claim_tia）；②软件AI研发（PERT三点估时校准+P85上线日+双周Sprint角色容量 software_pert_sprint）；③政企招投标（★废标红线体检+资质社保联动表 bidding_audit / 一键暗标无痕脱敏 blind_bid）；④科研基金申报（年均12人月形审红线+目标相关性直接经费测算依据说明书 research_grant_audit）；⑤通用制造活动（BOM齐套门禁死线+紧急插单冲击推演+T-N倒计时作战表 rush_order_countdown）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_file": {"type": "string", "description": "输入进度文件路径 (.json / .mpp / .xer / .xlsx / .csv / .mmd / .xml)"},
                    "domain": {"type": "string", "description": "可选排期领域覆盖: construction | software | integration | research | general"},
                    "action": {
                        "type": "string",
                        "description": "痛点工具动作: weather_derating | claim_tia | software_pert_sprint | bidding_audit | blind_bid | research_grant_audit | rush_order_countdown"
                    },
                    "impacted_seq": {"type": "integer", "description": "claim_tia 受阻工序序号"},
                    "delay_days": {"type": "integer", "description": "claim_tia 受阻延误天数 / rush_order_countdown 插单工期"},
                    "cause_category": {"type": "string", "description": "claim_tia 责任类别（如：发包人原因/极端罕见气候）"},
                    "event_desc": {"type": "string", "description": "claim_tia 事件简述 / rush_order_countdown 插单名称"},
                    "season_start": {"type": "string", "description": "weather_derating 冬雨季开始日 YYYY-MM-DD"},
                    "season_end": {"type": "string", "description": "weather_derating 冬雨季结束日 YYYY-MM-DD"},
                    "efficiency_ratio": {"type": "number", "description": "weather_derating 折减工效系数 0.4~0.95 / software_pert_sprint 专注度系数 0.5~1.0"},
                    "uncertainty_level": {"type": "string", "description": "software_pert_sprint 不确定性档位 low | medium | high"},
                    "apply_changes": {"type": "boolean", "description": "是否将校准或插单直接写入进度计划（默认 false）"},
                    "bid_max_calendar_days": {"type": "integer", "description": "bidding_audit 招标文件要求最大日历工期"},
                    "min_trial_run_days": {"type": "integer", "description": "bidding_audit 要求最少试运行天数"},
                    "blind_bid_mode": {"type": "boolean", "description": "bidding_audit 是否按暗标规则严查亮标企业词"},
                    "target_direct_budget_wan": {"type": "number", "description": "research_grant_audit 目标直接经费总额(万元)"},
                    "kitting_lead_days": {"type": "integer", "description": "rush_order_countdown 物料/审批齐套提前期天数"},
                    "out_dir": {"type": "string", "description": "交付文件输出目录路径"}
                },
                "required": ["input_file", "action", "out_dir"]
            }
        }
    ])
}

pub fn handle_mcp_tool_call(name: &str, arguments: &Value) -> Result<Value> {
    let out_dir_str = arguments
        .get("out_dir")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("缺少必需参数 out_dir"))?;
    let out_dir = Path::new(out_dir_str);

    match name {
        "zebra_generate_from_template" => {
            let dom_hint = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let default_tid = match crate::domain_profiles::normalize_domain(dom_hint) {
                "software" => "ai_agent",
                "integration" => "smart_campus",
                "research" => "nsfc_topic",
                "general" => "mfg_order",
                _ => "tunnel",
            };
            let tid = arguments
                .get("template_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default_tid);
            let pname = arguments
                .get("project_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let sdate = arguments
                .get("start_date")
                .and_then(|v| v.as_str())
                .unwrap_or("2027-03-01");
            let len_m = arguments
                .get("main_length_m")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let limit = arguments
                .get("contract_limit_days")
                .and_then(|v| v.as_i64())
                .unwrap_or(0) as i32;
            let mut proj =
                generate_from_engineering_template(tid, pname, sdate, len_m, limit, false);
            if !dom_hint.trim().is_empty() {
                proj.meta.apply_domain_override(dom_hint);
            }
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            export_all_deliverables(&proj, out_dir, "", primary_view, true)
        }
        "zebra_import_and_convert" => {
            let input_file = arguments
                .get("input_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 input_file"))?;
            let dom_opt = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let auto_link = arguments
                .get("auto_link")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let (proj, rep) =
                import_schedule_file_with_domain(Path::new(input_file), auto_link, dom_opt)?;
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, out_dir, "", primary_view, true)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("import_report".to_string(), rep);
            }
            Ok(res)
        }
        "zebra_build_custom_schedule" => {
            let proj_val = arguments.get("project").unwrap_or(&Value::Null);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let default_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let view = arguments
                .get("view")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default_view);
            export_all_deliverables(&proj, out_dir, "", view, true)
        }
        "zebra_mutate_schedule" => {
            let input_file = arguments
                .get("input_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 input_file"))?;
            let dom_opt = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let instruction = arguments
                .get("instruction")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let (mut proj, _) =
                import_schedule_file_with_domain(Path::new(input_file), true, dom_opt)?;
            let mut_rep = if !instruction.trim().is_empty() {
                mutate_schedule_by_instruction(&mut proj, instruction)?
            } else {
                json!({"ok": true, "applied_count": 0})
            };
            let level_mode = arguments
                .get("level_mode")
                .and_then(|v| v.as_str())
                .unwrap_or("zero_delay");
            let lvl_rep = arguments
                .get("level_category")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|cat| {
                    if level_mode == "hard_cap_queue" {
                        level_manpower_hard_cap_queue(&mut proj, cat, None)
                    } else {
                        level_resource_intensity(&mut proj, cat, None)
                    }
                });
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, out_dir, "", primary_view, true)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("mutation_report".to_string(), mut_rep);
                if let Some(lr) = lvl_rep {
                    obj.insert("leveling_report".to_string(), lr);
                }
            }
            Ok(res)
        }
        "zebra_extract_subschedule" => {
            let input_file = arguments
                .get("input_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 input_file"))?;
            let dom_opt = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let selector = arguments
                .get("selector")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 selector"))?;
            let lock_ms = arguments
                .get("lock_master_milestones")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let (master_proj, _) =
                import_schedule_file_with_domain(Path::new(input_file), true, dom_opt)?;
            let (sub_proj, sub_rep) = extract_wbs_subproject(&master_proj, selector, lock_ms)?;
            let primary_view = if sub_proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&sub_proj, out_dir, "", primary_view, true)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("subschedule_report".to_string(), sub_rep);
            }
            Ok(res)
        }
        "zebra_attach_boq" => {
            let sched_file = arguments
                .get("schedule_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 schedule_file"))?;
            let boq_file = arguments
                .get("boq_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 boq_file"))?;
            let dom_opt = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let replace_ex = arguments
                .get("replace_existing")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let (mut proj, _) =
                import_schedule_file_with_domain(Path::new(sched_file), true, dom_opt)?;
            let boq_rep = import_and_attach_boq_file(&mut proj, Path::new(boq_file), replace_ex)?;
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, out_dir, "", primary_view, true)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("boq_match_report".to_string(), boq_rep.to_json_value());
            }
            Ok(res)
        }
        "zebra_domain_toolkit" => {
            let input_file = arguments
                .get("input_file")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("缺少必需参数 input_file"))?;
            let dom_opt = arguments
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty());
            let action = arguments
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("bidding_audit");
            let apply_changes = arguments
                .get("apply_changes")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let (mut proj, _) =
                import_schedule_file_with_domain(Path::new(input_file), true, dom_opt)?;
            let tk_report = match action {
                "weather_derating" => {
                    let s1 = arguments
                        .get("season_start")
                        .and_then(|v| v.as_str())
                        .unwrap_or("2027-06-15");
                    let s2 = arguments
                        .get("season_end")
                        .and_then(|v| v.as_str())
                        .unwrap_or("2027-08-15");
                    let eff = arguments
                        .get("efficiency_ratio")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.78);
                    apply_seasonal_weather_derating(&mut proj, "冬雨季施工降效", s1, s2, eff, true)
                }
                "claim_tia" => {
                    let seq = arguments
                        .get("impacted_seq")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(2) as usize;
                    let delay = arguments
                        .get("delay_days")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(10) as i32;
                    let cause = arguments
                        .get("cause_category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("发包人原因（图纸/场地移交迟延）");
                    let desc = arguments
                        .get("event_desc")
                        .and_then(|v| v.as_str())
                        .unwrap_or("发包人前置条件迟延导致工序受阻");
                    analyze_construction_claim_tia(&proj, seq, delay, cause, desc)?
                }
                "software_pert_sprint" => {
                    let unc = arguments
                        .get("uncertainty_level")
                        .and_then(|v| v.as_str())
                        .unwrap_or("medium");
                    let ff = arguments
                        .get("efficiency_ratio")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.80);
                    analyze_and_calibrate_software_schedule(&mut proj, unc, ff, 10, apply_changes)
                }
                "blind_bid" => {
                    apply_blind_bid_desensitization(&mut proj);
                    let sc = compute_schedule(&proj);
                    audit_bidding_compliance_and_staffing(&sc, 0, 15, true)
                }
                "bidding_audit" => {
                    let sc = compute_schedule(&proj);
                    let max_d = arguments
                        .get("bid_max_calendar_days")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i32;
                    let min_tr = arguments
                        .get("min_trial_run_days")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(15) as i32;
                    let blind = arguments
                        .get("blind_bid_mode")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    audit_bidding_compliance_and_staffing(&sc, max_d, min_tr, blind)
                }
                "research_grant_audit" => {
                    let sc = compute_schedule(&proj);
                    let budget = arguments
                        .get("target_direct_budget_wan")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(50.0);
                    audit_research_grant_compliance(&sc, budget, 30.0)
                }
                "rush_order_countdown" => {
                    let lead = arguments
                        .get("kitting_lead_days")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(7) as i32;
                    let r_name = arguments
                        .get("event_desc")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let r_dur = arguments
                        .get("delay_days")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i32;
                    let pred_seq = arguments
                        .get("impacted_seq")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as usize;
                    simulate_rush_order_and_countdown(
                        &mut proj,
                        lead,
                        r_name,
                        r_dur,
                        2,
                        "",
                        pred_seq,
                        apply_changes,
                    )
                }
                other => return Err(anyhow!("未知 action: {}", other)),
            };

            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, out_dir, "", primary_view, true)?;
            fs::create_dir_all(out_dir)?;
            let rep_md = tk_report
                .get("report_markdown")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| serde_json::to_string_pretty(&tk_report).unwrap_or_default());
            let tk_md_path = out_dir.join("专项痛点诊断与业务核算报告.md");
            fs::write(&tk_md_path, rep_md)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("toolkit_report".to_string(), tk_report);
                if let Some(fmap) = obj.get_mut("files").and_then(|f| f.as_object_mut()) {
                    fmap.insert(
                        "domain_toolkit_report_md".to_string(),
                        json!(tk_md_path.to_string_lossy()),
                    );
                }
            }
            Ok(res)
        }
        _ => Err(anyhow!("Unknown tool: {}", name)),
    }
}

pub fn run_mcp_stdio_server() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut use_content_length = false;

    loop {
        let mut first_line = String::new();
        let n = reader.read_line(&mut first_line)?;
        if n == 0 {
            break;
        }
        let stripped = first_line.trim();
        if stripped.is_empty() {
            continue;
        }

        let body_bytes = if stripped.to_ascii_lowercase().starts_with("content-length:") {
            use_content_length = true;
            let len_str = stripped.split_once(':').map(|x| x.1.trim()).unwrap_or("0");
            let length: usize = len_str.parse().unwrap_or(0);
            loop {
                let mut hline = String::new();
                let hn = reader.read_line(&mut hline)?;
                if hn == 0 || hline.trim().is_empty() {
                    break;
                }
            }
            let mut buf = vec![0u8; length];
            reader.read_exact(&mut buf)?;
            buf
        } else {
            stripped.as_bytes().to_vec()
        };

        let Ok(req) = serde_json::from_slice::<Value>(&body_bytes) else {
            continue;
        };
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let Some(msg_id) = req.get("id").cloned().filter(|v| !v.is_null()) else {
            // Notification (e.g. notifications/initialized)
            continue;
        };
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match method {
            "initialize" => {
                let proto = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("2024-11-05");
                json!({
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "open-zebra", "version": env!("CARGO_PKG_VERSION")}
                    }
                })
            }
            "ping" => json!({"jsonrpc": "2.0", "id": msg_id, "result": {}}),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {"tools": mcp_tools_schema()}
            }),
            "tools/call" => {
                let t_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let t_args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match handle_mcp_tool_call(t_name, &t_args) {
                    Ok(payload) => json!({
                        "jsonrpc": "2.0",
                        "id": msg_id,
                        "result": {
                            "content": [{"type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default()}],
                            "isError": false
                        }
                    }),
                    Err(exc) => json!({
                        "jsonrpc": "2.0",
                        "id": msg_id,
                        "result": {
                            "content": [{"type": "text", "text": json!({"ok": false, "error": exc.to_string()}).to_string()}],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": msg_id,
                "error": {"code": -32601, "message": format!("Method not found: {}", method)}
            }),
        };

        let raw = serde_json::to_vec(&resp)?;
        if use_content_length {
            write!(writer, "Content-Length: {}\r\n\r\n", raw.len())?;
            writer.write_all(&raw)?;
        } else {
            writer.write_all(&raw)?;
            writer.write_all(b"\n")?;
        }
        writer.flush()?;
    }

    Ok(())
}
