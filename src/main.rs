//! Command-line interface for OpenZebra (`open-zebra`).

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use open_zebra::http_service::serve_http;
use open_zebra::importers::import_schedule_file_with_domain;
use open_zebra::mcp_server::{export_all_deliverables, handle_mcp_tool_call, run_mcp_stdio_server};
use open_zebra::models::ScheduleProject;
use open_zebra::templates_lib::generate_from_engineering_template;
use open_zebra::EMBEDDED_WORKBENCH_HTML;

#[derive(Parser)]
#[command(
    name = "open-zebra",
    version,
    about = "OpenZebra v3.0 (全行业通用排工期·排人力·排资源纯 Rust 引擎): 一套零依赖单文件离线双核引擎，打通软件/AI研发、政企招投标、科研立项、制造运营与工程施工五大领域（支持 MS Project .mpp/.xml、Primavera P6 .xer、Excel/CSV、Mermaid .mmd、AutoCAD .dxf、双模式排人力与 MCP 服务）"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// 将工作台或引擎导出的 SVG 等比排入横向版面，生成单页矢量 PDF
    Pdf {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "A3", value_parser = ["A0","A1","A2","A3","A4"])]
        paper: String,
    },
    /// 按五大并列项目域（软件AI/政企招投标/科研课题/通用制造运营/工程施工）母板自动生成全套排期、人力与资源交付包
    Template {
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long = "type", default_value = "")]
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
    /// 导入任意 MS Project (.mpp/.xml)、P6 (.xer)、Excel/CSV (.xlsx/.xls/.csv)、Mermaid (.mmd) 或 PDF 并按领域导出全套交付物
    Import {
        input_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long = "no-auto-link")]
        no_auto_link: bool,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 从 OpenZebra JSON 项目文件按领域导出全套交付物
    Export {
        json_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long, default_value = "")]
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
    /// @数字员工 自然语言改排期、双模式排人力（零延误错峰 / 硬人力上限排队顺延）并按领域导出交付物
    Mutate {
        input_file: PathBuf,
        #[arg(short = 'i', long = "instruction")]
        instruction: String,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 从总控进度大表 (.xer/.mpp/.xlsx/.json) 按 WBS 一键抽取子项目排期计划
    Subnet {
        input_file: PathBuf,
        #[arg(short = 's', long = "selector")]
        selector: String,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        domain: String,
        #[arg(long = "no-lock")]
        no_lock: bool,
        #[arg(long = "no-png")]
        no_png: bool,
    },
    /// 导入 Excel/CSV 清单 (BoQ) 自动匹配挂载工程量/规模指标并重算强度与资源表
    Boq {
        schedule_file: PathBuf,
        #[arg(long = "boq")]
        boq_file: PathBuf,
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
        #[arg(long, default_value = "")]
        domain: String,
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
            let effective_type = if !template_type.trim().is_empty() {
                template_type.trim().to_string()
            } else {
                match domain.trim().to_ascii_lowercase().as_str() {
                    "software" | "ai" | "dev" | "rd" => "ai_agent".to_string(),
                    "integration" | "gov" | "bidding" => "smart_campus".to_string(),
                    "research" | "nsfc" | "academic" => "nsfc_topic".to_string(),
                    "general" | "mfg" | "ops" | "event" => "mfg_order".to_string(),
                    _ => "tunnel".to_string(),
                }
            };
            let mut proj = generate_from_engineering_template(
                &effective_type,
                &name,
                &start,
                length,
                limit,
                false,
            );
            if !domain.trim().is_empty() {
                proj.meta.apply_domain_override(&domain);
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
            domain,
            no_auto_link,
            no_png,
        }) => {
            let dom_opt = (!domain.trim().is_empty()).then_some(domain.as_str());
            let (proj, rep) =
                import_schedule_file_with_domain(&input_file, !no_auto_link, dom_opt)?;
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, &out_dir, "", primary_view, !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("import_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Export {
            json_file,
            out_dir,
            domain,
            view,
            no_png,
        }) => {
            let txt = fs::read_to_string(&json_file)?;
            let val: Value = serde_json::from_str(&txt)?;
            let mut proj = ScheduleProject::from_json(&val);
            if !domain.trim().is_empty() {
                proj.meta.apply_domain_override(&domain);
            }
            let eff_view = if !view.trim().is_empty() {
                view.as_str()
            } else if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let res = export_all_deliverables(&proj, &out_dir, "", eff_view, !no_png)?;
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
            domain,
            no_png,
        }) => {
            let dom_opt = (!domain.trim().is_empty()).then_some(domain.as_str());
            let (mut proj, _) = import_schedule_file_with_domain(&input_file, true, dom_opt)?;
            let rep = open_zebra::nl_mutator::mutate_schedule_by_instruction(&mut proj, &instruction)?;
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, &out_dir, "", primary_view, !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("mutation_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Subnet {
            input_file,
            selector,
            out_dir,
            domain,
            no_lock,
            no_png,
        }) => {
            let dom_opt = (!domain.trim().is_empty()).then_some(domain.as_str());
            let (master, _) = import_schedule_file_with_domain(&input_file, true, dom_opt)?;
            let (sub_proj, rep) =
                open_zebra::master_subnet::extract_wbs_subproject(&master, &selector, !no_lock)?;
            let primary_view = if sub_proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&sub_proj, &out_dir, "", primary_view, !no_png)?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("subschedule_report".to_string(), rep);
            }
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Some(Commands::Boq {
            schedule_file,
            boq_file,
            out_dir,
            domain,
            replace,
            no_png,
        }) => {
            let dom_opt = (!domain.trim().is_empty()).then_some(domain.as_str());
            let (mut proj, _) = import_schedule_file_with_domain(&schedule_file, true, dom_opt)?;
            let rep = open_zebra::boq_matcher::import_and_attach_boq_file(&mut proj, &boq_file, replace)?;
            let primary_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let mut res = export_all_deliverables(&proj, &out_dir, "", primary_view, !no_png)?;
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
