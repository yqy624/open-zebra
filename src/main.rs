//! Command-line interface for OpenZebra (`open-zebra`).

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use open_zebra::http_service::serve_http;
use open_zebra::importers::import_schedule_file;
use open_zebra::mcp_server::{export_all_deliverables, handle_mcp_tool_call, run_mcp_stdio_server};
use open_zebra::models::ScheduleProject;
use open_zebra::templates_lib::generate_from_engineering_template;
use open_zebra::EMBEDDED_WORKBENCH_HTML;

#[derive(Parser)]
#[command(
    name = "open-zebra",
    version,
    about = "OpenZebra (开源斑马级施工进度 Rust 引擎): MS Project(.mpp/.xml)/Excel(.xlsx) -> 1:1 WBS横道图 + 国标双代号时标网络图 + 劳动力曲线 + 原生300DPI PNG + AutoCAD DXF + 施工方案表3.1-1"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// 将工作台或引擎导出的 SVG 等比排入横向图纸，生成单页矢量 PDF
    Pdf {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "A3", value_parser = ["A0","A1","A2","A3","A4"])]
        paper: String,
    },
    /// 按五大并列项目域（工程横道图/软件AI/政企招投标/科研课题/通用排期）母板自动生成全套进度、人力与资源交付包
    Template {
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long = "type", default_value = "tunnel")]
        template_type: String,
        #[arg(long, default_value = "")]
        name: String,
        #[arg(long, default_value = "2027-03-01")]
        start: String,
        #[arg(long, default_value_t = 600.0)]
        length: f64,
        #[arg(long, default_value_t = 0)]
        limit: i32,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 导入任意 MS Project (.mpp/.xml)、Excel (.xlsx/.xls/.csv) 或进度表 PDF 并导出全套图纸与 CAD .dxf
    Import {
        input_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long = "no-auto-link")]
        no_auto_link: bool,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 从 OpenZebra JSON 工程文件导出全套交付物
    Export {
        json_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "combo")]
        view: String,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 导出可放入 U 盘免安装双击使用的独立单文件 HTML 工作台（直接内置于二进制中）
    BundleHtml {
        #[arg(short = 'o', long = "output")]
        output: PathBuf,
    },
    /// 启动标准 MCP (Model Context Protocol) stdio 服务
    Mcp,
    /// 启动本地交互工作台与 HTTP API 服务
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
    /// 以 CLI JSON 模式执行单个工具调用
    Tool {
        tool_name: String,
        #[arg(long = "args-json", default_value = "")]
        args_json: String,
    },
    /// @数字员工 自然语言改图或一键削峰填谷并导出全套交付物
    Mutate {
        input_file: PathBuf,
        #[arg(short = 'i', long = "instruction")]
        instruction: String,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 从总控进度大表 (.xer/.mpp/.xlsx) 按 WBS 一键抽取专项施工方案子计划
    Subnet {
        input_file: PathBuf,
        #[arg(short = 's', long = "selector")]
        selector: String,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long = "no-lock")]
        no_lock: bool,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 导入 Excel/CSV《工程量清单 (BoQ)》自动匹配挂载工程量并重算强度与资源表
    Boq {
        schedule_file: PathBuf,
        #[arg(long = "boq")]
        boq_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long = "replace")]
        replace: bool,
        #[arg(long = "no-png")]
        no_png: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.cmd {
        Some(Commands::Pdf {
            input,
            output,
            paper,
        }) => {
            open_zebra::render_svg::export_pdf(&fs::read_to_string(input)?, &output, &paper)?;
        }
        Some(Commands::Mcp) => {
            run_mcp_stdio_server()?;
        }
        Some(Commands::Serve { host, port }) => {
            serve_http(&host, port)?;
        }
        Some(Commands::Template {
            domain,
            template_type,
            name,
            start,
            length,
            limit,
            out_dir,
            no_png,
        }) => {
            let mut proj = generate_from_engineering_template(
                &template_type,
                &name,
                &start,
                length,
                limit,
                false,
            );
            if !domain.trim().is_empty() {
                proj.meta.domain =
                    open_zebra::domain_profiles::normalize_domain(&domain).to_string();
            }
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let res = export_all_deliverables(&proj, &out_dir, "", primary_view, !no_png)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Import {
            input_file,
            out_dir,
            no_auto_link,
            no_png,
        }) => {
            let (proj, rep) = import_schedule_file(&input_file, !no_auto_link)?;
            let mut res = export_all_deliverables(&proj, &out_dir, "", "combo", !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("import_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Export {
            json_file,
            out_dir,
            view,
            no_png,
        }) => {
            let txt = fs::read_to_string(&json_file)?;
            let val: Value = serde_json::from_str(&txt)?;
            let proj = ScheduleProject::from_json(&val);
            let res = export_all_deliverables(&proj, &out_dir, "", &view, !no_png)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::BundleHtml { output }) => {
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(&output, EMBEDDED_WORKBENCH_HTML.as_bytes())?;
            let full = fs::canonicalize(&output).unwrap_or(output);
            println!(
                "{}",
                json!({
                    "ok": true,
                    "standalone_html": full.to_string_lossy(),
                    "bytes": EMBEDDED_WORKBENCH_HTML.len()
                })
            );
        }
        Some(Commands::Tool {
            tool_name,
            args_json,
        }) => {
            let raw_json = if !args_json.trim().is_empty() {
                args_json
            } else {
                let mut s = String::new();
                io::stdin().read_to_string(&mut s)?;
                s
            };
            let parsed_args: Value = if raw_json.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&raw_json)?
            };
            let res = handle_mcp_tool_call(&tool_name, &parsed_args)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Mutate {
            input_file,
            instruction,
            out_dir,
            no_png,
        }) => {
            let (mut proj, _) = import_schedule_file(&input_file, true)?;
            let rep = open_zebra::nl_mutator::mutate_schedule_by_instruction(&mut proj, &instruction)?;
            let mut res = export_all_deliverables(&proj, &out_dir, "", "combo", !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("mutation_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Subnet {
            input_file,
            selector,
            out_dir,
            no_lock,
            no_png,
        }) => {
            let (master, _) = import_schedule_file(&input_file, true)?;
            let (sub_proj, rep) =
                open_zebra::master_subnet::extract_wbs_subproject(&master, &selector, !no_lock)?;
            let mut res = export_all_deliverables(&sub_proj, &out_dir, "", "combo", !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("subschedule_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Boq {
            schedule_file,
            boq_file,
            out_dir,
            replace,
            no_png,
        }) => {
            let (mut proj, _) = import_schedule_file(&schedule_file, true)?;
            let rep = open_zebra::boq_matcher::import_and_attach_boq_file(&mut proj, &boq_file, replace)?;
            let mut res = export_all_deliverables(&proj, &out_dir, "", "combo", !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("boq_match_report".to_string(), rep.to_json_value());
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        None => {
            use clap::CommandFactory;
            Cli::command().print_help()?;
            println!();
        }
    }

    Ok(())
}
