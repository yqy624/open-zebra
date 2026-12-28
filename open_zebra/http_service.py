"""Local HTTP service for OpenZebra Workbench & QuickAgent Studio Plugin."""

from __future__ import annotations

import http.server
import json
import os
import pathlib
import socketserver
import urllib.parse
from typing import Any

from .cpm import compute_schedule
from .importers import import_schedule_file
from .mcp_server import export_all_deliverables
from .models import ScheduleProject
from .render_svg import render_schedule_svg
from .templates_lib import generate_from_engineering_template


def _web_html_path() -> pathlib.Path:
    return pathlib.Path(__file__).resolve().parent.parent / "web" / "open-zebra.html"


class OpenZebraHttpHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt: str, *args: Any) -> None:
        return

    def send_json(self, payload: dict[str, Any], status: int = 200) -> None:
        raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(raw)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(raw)

    def read_json_body(self) -> dict[str, Any]:
        length = int(self.headers.get("Content-Length") or "0")
        if length <= 0:
            return {}
        return json.loads(self.rfile.read(min(length, 16 * 1024 * 1024)).decode("utf-8"))

    def do_GET(self) -> None:
        parsed = urllib.parse.urlsplit(self.path)
        route = parsed.path.rstrip("/") or "/"
        qs = dict(urllib.parse.parse_qsl(parsed.query))

        try:
            if route == "/":
                html_bytes = _web_html_path().read_bytes()
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(html_bytes)))
                self.end_headers()
                self.wfile.write(html_bytes)
                return

            if route.endswith("/health"):
                self.send_json({"ok": True, "engine": "open-zebra", "version": "1.0.0"})
                return

            if route.endswith("/import"):
                target = qs.get("file", "").strip()
                proj, rep = import_schedule_file(target, auto_link=qs.get("auto_link", "1") != "0")
                sched = compute_schedule(proj)
                self.send_json({"ok": True, "project": proj.to_dict(), "computed": sched.to_dict(), "report": rep})
                return

            if route.endswith("/template"):
                proj = generate_from_engineering_template(
                    template_id=qs.get("type", "tunnel"),
                    project_name=qs.get("name", ""),
                    start_date=qs.get("start", "2027-03-01"),
                    main_length_m=float(qs.get("length", "600") or "600"),
                )
                sched = compute_schedule(proj)
                self.send_json({"ok": True, "project": proj.to_dict(), "computed": sched.to_dict()})
                return

            self.send_json({"ok": False, "error": f"Unknown GET endpoint: {route}"}, status=404)
        except Exception as exc:
            self.send_json({"ok": False, "error": str(exc)}, status=400)

    def do_POST(self) -> None:
        parsed = urllib.parse.urlsplit(self.path)
        route = parsed.path.rstrip("/")
        try:
            body = self.read_json_body()
            if route.endswith("/compute"):
                proj = ScheduleProject.from_dict(body.get("project") or body)
                sched = compute_schedule(proj)
                svg = render_schedule_svg(sched, view=str(body.get("view") or "combo"))
                self.send_json({"ok": True, "computed": sched.to_dict(), "svg": svg})
                return

            if route.endswith("/export"):
                proj = ScheduleProject.from_dict(body.get("project") or body)
                out_dir = str(body.get("out_dir") or "./open-zebra-out")
                res = export_all_deliverables(proj, out_dir, view=str(body.get("view") or "combo"))
                self.send_json(res)
                return

            self.send_json({"ok": False, "error": f"Unknown POST endpoint: {route}"}, status=404)
        except Exception as exc:
            self.send_json({"ok": False, "error": str(exc)}, status=400)


class _ReusableServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def serve_http(host: str = "127.0.0.1", port: int = 0) -> None:
    actual_port = port or int(os.environ.get("PORT", "18945") or "18945")
    srv = _ReusableServer((host, actual_port), OpenZebraHttpHandler)
    print(f"OpenZebra Workbench listening on http://{host}:{actual_port}/", flush=True)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        srv.server_close()
