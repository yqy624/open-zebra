"""All-in-one deliverable bundle exporter & zero-dependency MCP stdio server."""

from __future__ import annotations

import json
import pathlib
import sys
from typing import Any

from .adm import build_adm_network
from .cpm import ComputedSchedule, compute_schedule
from .export_dxf import export_schedule_dxf
from .importers import export_msproject_xml, import_schedule_file, write_xlsx_schedule
from .models import ScheduleProject
from .plan_bridge import build_resource_bus_payload, generate_construction_plan_ch3_markdown
from .render_svg import export_svg_to_png, render_schedule_svg
from .templates_lib import generate_from_engineering_template


def export_all_deliverables(
    project: ScheduleProject,
    out_dir: pathlib.Path | str,
    stem: str = "",
    view: str = "combo",
    include_png: bool = True,
) -> dict[str, Any]:
    """Compute schedule and write full engineering deliverables suite into out_dir."""
    out = pathlib.Path(out_dir).expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)

    sched: ComputedSchedule = compute_schedule(project)
    adm = build_adm_network(sched)

    safe_stem = (stem or sched.meta.project_name or "schedule").strip()
    for bad in r'\/:*?"<>| ':
        safe_stem = safe_stem.replace(bad, "_")
    safe_stem = safe_stem[:60] or "schedule"

    json_path = out / f"{safe_stem}.json"
    json_path.write_text(json.dumps(project.to_dict(), ensure_ascii=False, indent=2), encoding="utf-8")

    svg_combo = render_schedule_svg(sched, adm, view=view)
    svg_path = out / f"{safe_stem}_{view}.svg"
    svg_path.write_text(svg_combo, encoding="utf-8")

    svg_gantt_path = out / f"{safe_stem}_施工进度横道图.svg"
    svg_gantt_str = render_schedule_svg(sched, adm, view="gantt")
    svg_gantt_path.write_text(svg_gantt_str, encoding="utf-8")

    svg_net_path = out / f"{safe_stem}_双代号时标网络图.svg"
    svg_net_str = render_schedule_svg(sched, adm, view="network")
    svg_net_path.write_text(svg_net_str, encoding="utf-8")

    dxf_path = export_schedule_dxf(sched, out / f"{safe_stem}_CAD双图施工附图.dxf", view=view)
    xlsx_path = write_xlsx_schedule(sched, out / f"{safe_stem}_进度与劳动力台账.xlsx")
    msp_xml_path = export_msproject_xml(sched, out / f"{safe_stem}_MSProject互通.xml")

    ch3_md_path = out / f"{safe_stem}_施工方案第3章表3.1-1.md"
    ch3_md_path.write_text(generate_construction_plan_ch3_markdown(sched), encoding="utf-8")

    res_bus_path = out / "resource_bus.json"
    res_bus_path.write_text(json.dumps(build_resource_bus_payload(sched), ensure_ascii=False, indent=2), encoding="utf-8")

    files: dict[str, str] = {
        "project_json": str(json_path),
        "svg_primary": str(svg_path),
        "svg_gantt": str(svg_gantt_path),
        "svg_network": str(svg_net_path),
        "autocad_dxf": str(dxf_path),
        "excel_xlsx": str(xlsx_path),
        "msproject_xml": str(msp_xml_path),
        "plan_ch3_markdown": str(ch3_md_path),
        "resource_bus_json": str(res_bus_path),
    }

    if include_png:
        try:
            png_path = export_svg_to_png(svg_combo, out / f"{safe_stem}_{view}_300dpi.png", scale=2.0)
            gantt_png_path = export_svg_to_png(svg_gantt_str, out / f"{safe_stem}_施工进度横道图_300dpi.png", scale=2.0)
            net_png_path = export_svg_to_png(svg_net_str, out / f"{safe_stem}_双代号时标网络图_300dpi.png", scale=2.0)
            files["png_primary_300dpi"] = str(png_path)
            files["png_gantt_300dpi"] = str(gantt_png_path)
            files["png_network_300dpi"] = str(net_png_path)
        except Exception as exc:
            files["png_warning"] = str(exc)

    return {
        "ok": True,
        "project_name": sched.meta.project_name,
        "start_date": sched.start_date,
        "end_date": sched.end_date,
        "total_work_days": sched.total_work_days,
        "total_calendar_days": sched.total_calendar_days,
        "task_count": len(sched.tasks),
        "adm_node_count": len(adm.nodes),
        "adm_lane_count": adm.lane_count,
        "critical_path": sched.critical_path_names,
        "peak_single_shift_workers": sched.peak_single_shift_workers,
        "peak_two_shift_registered_workers": sched.peak_registered_workers,
        "warnings": sched.warnings,
        "compression_advice": sched.compression_advice,
        "files": files,
    }


MCP_TOOLS: list[dict[str, Any]] = [
    {
        "name": "zebra_generate_from_template",
        "description": "按工程专业母板（抽蓄/隧洞钻爆 tunnel、深基坑 pit、房建主体高支模 building、钢结构厂房 steel、市政道路管网 road）和主控工程量确定性自动排期并链好 FS/SS+Lag 逻辑，一键生成三图同轴 SVG/300DPI PNG、双代号时标网络图、原生分图层 AutoCAD .dxf、Excel .xlsx、MS Project .xml 及施工方案第3章《表3.1-1》。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "template_id": {
                    "type": "string",
                    "description": "工艺母板类型: tunnel | pit | building | steel | road",
                },
                "project_name": {"type": "string", "description": "工程进度计划正式名称"},
                "start_date": {"type": "string", "description": "计划开工日期 YYYY-MM-DD"},
                "main_length_m": {"type": "number", "description": "主控长度或规模（如隧洞/道路长度 m，默认 600）"},
                "contract_limit_days": {"type": "integer", "description": "合同总工期上限日历天（0为不限）"},
                "out_dir": {"type": "string", "description": "交付文件输出目录路径"},
            },
            "required": ["template_id", "out_dir"],
        },
    },
    {
        "name": "zebra_import_and_convert",
        "description": "将任意 Microsoft Project 二进制源文件 (.mpp) 或 (.xml)、工程 Excel (.xlsx/.xls/.csv) 工期表、进度表 (.pdf) 或 JSON 直接导入 OpenZebra；自动解析公式与层级并补齐 FS/SS+Lag 逻辑链，一键导出三图同轴高清 PNG/SVG、双代号时标网络图、原生分图层 AutoCAD .dxf、Project .xml 与施工方案《表3.1-1》。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "input_file": {"type": "string", "description": "输入文件路径 (.mpp / .xlsx / .xls / .csv / .xml / .pdf / .json)"},
                "out_dir": {"type": "string", "description": "交付文件输出目录路径"},
                "auto_link": {"type": "boolean", "description": "若缺失前置关系是否自动推导施工逻辑链（默认 true）"},
            },
            "required": ["input_file", "out_dir"],
        },
    },
    {
        "name": "zebra_build_custom_schedule",
        "description": "传入自定义工序列表（支持多级 WBS level、工程量÷日工效确定性算工期、1SS+5/2FS-1 速记搭接、单班人数与两班制、里程碑），精确计算 CPM 六时参数并生成横道图 + 双代号时标网络图 + 劳动力动态曲线 + AutoCAD .dxf + 方案第3章表3.1-1 全套交付文件。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "project": {
                    "type": "object",
                    "description": "包含 meta (project_name, start_date, owner_unit, builder_unit, contract_limit_days...) 与 tasks 数组的完整进度对象",
                },
                "out_dir": {"type": "string", "description": "交付文件输出目录路径"},
                "view": {"type": "string", "description": "主视图模式: combo | gantt | network | labor"},
            },
            "required": ["project", "out_dir"],
        },
    },
]


def handle_mcp_tool_call(name: str, arguments: dict[str, Any]) -> dict[str, Any]:
    if name == "zebra_generate_from_template":
        proj = generate_from_engineering_template(
            template_id=str(arguments.get("template_id") or "tunnel"),
            project_name=str(arguments.get("project_name") or ""),
            start_date=str(arguments.get("start_date") or "2027-03-01"),
            main_length_m=float(arguments.get("main_length_m") or 0.0),
            contract_limit_days=int(arguments.get("contract_limit_days") or 0),
        )
        return export_all_deliverables(proj, arguments["out_dir"])

    if name == "zebra_import_and_convert":
        proj, rep = import_schedule_file(
            arguments["input_file"],
            auto_link=bool(arguments.get("auto_link", True)),
        )
        res = export_all_deliverables(proj, arguments["out_dir"])
        res["import_report"] = rep
        return res

    if name == "zebra_build_custom_schedule":
        proj_dict = arguments.get("project") or {}
        proj = ScheduleProject.from_dict(proj_dict)
        return export_all_deliverables(
            proj,
            arguments["out_dir"],
            view=str(arguments.get("view") or "combo"),
        )

    raise ValueError(f"Unknown tool: {name}")


def run_mcp_stdio_server() -> None:
    """Zero-dependency MCP stdio server supporting both newline JSON-RPC and Content-Length framing."""
    stdin = sys.stdin.buffer
    stdout = sys.stdout.buffer

    use_content_length = False

    def _send(msg: dict[str, Any]) -> None:
        raw = json.dumps(msg, ensure_ascii=False).encode("utf-8")
        if use_content_length:
            header = f"Content-Length: {len(raw)}\r\n\r\n".encode("ascii")
            stdout.write(header + raw)
        else:
            stdout.write(raw + b"\n")
        stdout.flush()

    while True:
        first_line = stdin.readline()
        if not first_line:
            break
        stripped = first_line.strip()
        if not stripped:
            continue

        if stripped.lower().startswith(b"content-length:"):
            use_content_length = True
            length = int(stripped.split(b":", 1)[1].strip())
            while True:
                hline = stdin.readline()
                if not hline or hline in (b"\r\n", b"\n"):
                    break
            body_bytes = stdin.read(length)
        else:
            body_bytes = stripped

        try:
            req = json.loads(body_bytes.decode("utf-8"))
        except Exception:
            continue

        method = req.get("method", "")
        msg_id = req.get("id")
        params = req.get("params") or {}

        if msg_id is None:
            # JSON-RPC notification (e.g. notifications/initialized)
            continue

        try:
            if method == "initialize":
                proto = params.get("protocolVersion") or "2024-11-05"
                _send({
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "open-zebra", "version": "1.0.0"},
                    },
                })
            elif method == "ping":
                _send({"jsonrpc": "2.0", "id": msg_id, "result": {}})
            elif method == "tools/list":
                _send({"jsonrpc": "2.0", "id": msg_id, "result": {"tools": MCP_TOOLS}})
            elif method == "tools/call":
                t_name = str(params.get("name") or "")
                t_args = params.get("arguments") or {}
                payload = handle_mcp_tool_call(t_name, t_args)
                _send({
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "result": {
                        "content": [{"type": "text", "text": json.dumps(payload, ensure_ascii=False, indent=2)}],
                        "isError": False,
                    },
                })
            else:
                _send({
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "error": {"code": -32601, "message": f"Method not found: {method}"},
                })
        except Exception as exc:
            _send({
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {
                    "content": [{"type": "text", "text": json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=False)}],
                    "isError": True,
                },
            })
