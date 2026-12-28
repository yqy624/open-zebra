"""Command-line interface for OpenZebra (`open-zebra`)."""

from __future__ import annotations

import argparse
import json
import pathlib
import shutil
import sys

from .http_service import serve_http
from .importers import import_schedule_file
from .mcp_server import export_all_deliverables, handle_mcp_tool_call, run_mcp_stdio_server
from .models import ScheduleProject
from .templates_lib import generate_from_engineering_template


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="open-zebra",
        description="OpenZebra (开源斑马级施工进度引擎): Excel/Project -> WBS横道图 + 双代号时标网络图 + 劳动力曲线 + AutoCAD DXF + 施工方案表3.1-1",
    )
    sub = parser.add_subparsers(dest="cmd")

    p_tpl = sub.add_parser("template", help="按工程专业工艺母板自动生成全套进度图与 CAD/Word 交付包")
    p_tpl.add_argument("--type", default="tunnel", help="tunnel | pit | building | steel | road")
    p_tpl.add_argument("--name", default="", help="工程名称")
    p_tpl.add_argument("--start", default="2027-03-01", help="开工日期 YYYY-MM-DD")
    p_tpl.add_argument("--length", type=float, default=600.0, help="主控工程规模/长度(m)")
    p_tpl.add_argument("--limit", type=int, default=0, help="合同总工期上限日历天")
    p_tpl.add_argument("--out-dir", required=True, help="输出目录")
    p_tpl.add_argument("--no-png", action="store_true", help="跳过无头浏览器 PNG 光栅化")

    p_imp = sub.add_parser("import", help="导入任意 MS Project (.mpp/.xml)、Excel (.xlsx/.xls/.csv) 或进度表 PDF 并导出全套图纸与 CAD .dxf")
    p_imp.add_argument("input_file", help="输入的 .mpp / .xlsx / .xls / .csv / .xml / .pdf / .json 文件路径")
    p_imp.add_argument("--out-dir", required=True, help="输出目录")
    p_imp.add_argument("--no-auto-link", action="store_true", help="禁用空白前置关系自动推导")
    p_imp.add_argument("--no-png", action="store_true", help="跳过无头浏览器 PNG 光栅化")

    p_exp = sub.add_parser("export", help="从 OpenZebra JSON 工程文件导出全套交付物")
    p_exp.add_argument("json_file", help="OpenZebra .json 文件路径")
    p_exp.add_argument("--out-dir", required=True, help="输出目录")
    p_exp.add_argument("--view", default="combo", choices=["combo", "gantt", "network", "labor"])
    p_exp.add_argument("--no-png", action="store_true")

    p_wb = sub.add_parser("bundle-html", help="复制生成可放入 U 盘免安装双击使用的独立单文件 HTML 工作台")
    p_wb.add_argument("-o", "--output", required=True, help="目标 .html 文件路径")

    sub.add_parser("mcp", help="启动标准 MCP (Model Context Protocol) stdio 服务")

    p_srv = sub.add_parser("serve", help="启动本地交互工作台与 HTTP API 服务")
    p_srv.add_argument("--host", default="127.0.0.1")
    p_srv.add_argument("--port", type=int, default=18945)

    # QuickAgent command_tool JSON stdin runner
    p_tool = sub.add_parser("tool", help="以 CLI JSON 模式执行单个工具调用")
    p_tool.add_argument("tool_name")
    p_tool.add_argument("--args-json", default="")

    args = parser.parse_args(argv)

    if args.cmd == "mcp":
        run_mcp_stdio_server()
        return 0

    if args.cmd == "serve":
        serve_http(args.host, args.port)
        return 0

    if args.cmd == "template":
        proj = generate_from_engineering_template(
            template_id=args.type,
            project_name=args.name,
            start_date=args.start,
            main_length_m=args.length,
            contract_limit_days=args.limit,
        )
        res = export_all_deliverables(proj, args.out_dir, include_png=not args.no_png)
        print(json.dumps(res, ensure_ascii=False, indent=2))
        return 0

    if args.cmd == "import":
        proj, rep = import_schedule_file(args.input_file, auto_link=not args.no_auto_link)
        res = export_all_deliverables(proj, args.out_dir, include_png=not args.no_png)
        res["import_report"] = rep
        print(json.dumps(res, ensure_ascii=False, indent=2))
        return 0

    if args.cmd == "export":
        data = json.loads(pathlib.Path(args.json_file).read_text(encoding="utf-8"))
        proj = ScheduleProject.from_dict(data)
        res = export_all_deliverables(proj, args.out_dir, view=args.view, include_png=not args.no_png)
        print(json.dumps(res, ensure_ascii=False, indent=2))
        return 0

    if args.cmd == "bundle-html":
        src = pathlib.Path(__file__).resolve().parent.parent / "web" / "open-zebra.html"
        dst = pathlib.Path(args.output).expanduser().resolve()
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dst)
        print(json.dumps({"ok": True, "standalone_html": str(dst), "bytes": dst.stat().st_size}, ensure_ascii=False))
        return 0

    if args.cmd == "tool":
        raw_json = args.args_json or sys.stdin.read()
        parsed_args = json.loads(raw_json) if raw_json.strip() else {}
        res = handle_mcp_tool_call(args.tool_name, parsed_args)
        print(json.dumps(res, ensure_ascii=False, indent=2))
        return 0

    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
