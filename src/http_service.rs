//! Lightweight pure-std multi-threaded HTTP service for OpenZebra Workbench & QuickAgent Studio Plugin.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;

use anyhow::Result;
use serde_json::{json, Value};

use crate::cpm::{compute_schedule, level_manpower_hard_cap_queue, level_resource_intensity};
use crate::importers::import_schedule_file_with_domain;
use crate::master_subnet::extract_wbs_subproject;
use crate::mcp_server::export_all_deliverables;
use crate::models::ScheduleProject;
use crate::nl_mutator::mutate_schedule_by_instruction;
use crate::render_svg::render_schedule_svg;
use crate::templates_lib::generate_from_engineering_template;
use crate::EMBEDDED_WORKBENCH_HTML;

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in q.split('&') {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            map.insert(url_decode(k), url_decode(v));
        } else {
            map.insert(url_decode(part), String::new());
        }
    }
    map
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    write!(
        stream,
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n",
        status,
        reason,
        content_type,
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

fn handle_client(mut stream: TcpStream) {
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0].to_ascii_uppercase();
    let full_target = parts[1];

    let mut content_len = 0usize;
    loop {
        let mut hline = String::new();
        if reader.read_line(&mut hline).unwrap_or(0) == 0 || hline.trim().is_empty() {
            break;
        }
        if let Some((hk, hv)) = hline.split_once(':') {
            if hk.trim().eq_ignore_ascii_case("content-length") {
                content_len = hv
                    .trim()
                    .parse::<usize>()
                    .unwrap_or(0)
                    .min(16 * 1024 * 1024);
            }
        }
    }

    if method == "OPTIONS" {
        let _ = write_http_response(&mut stream, 204, "text/plain; charset=utf-8", b"");
        return;
    }

    let mut body_bytes = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body_bytes).is_err() {
        return;
    }

    let (raw_path, raw_qs) = match full_target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (full_target, ""),
    };
    let route = raw_path.trim_end_matches('/');
    let route = if route.is_empty() { "/" } else { route };
    let qs = parse_query(raw_qs);

    let send_json = |s: &mut TcpStream, code: u16, val: &Value| {
        let raw = serde_json::to_vec(val).unwrap_or_default();
        let _ = write_http_response(s, code, "application/json; charset=utf-8", &raw);
    };

    if method == "GET" {
        if route == "/" {
            let _ = write_http_response(
                &mut stream,
                200,
                "text/html; charset=utf-8",
                EMBEDDED_WORKBENCH_HTML.as_bytes(),
            );
            return;
        }
        if route.ends_with("/health") {
            send_json(
                &mut stream,
                200,
                &json!({"ok": true, "engine": "open-zebra-rust", "version": env!("CARGO_PKG_VERSION")}),
            );
            return;
        }
        if route.ends_with("/import") {
            let target = qs.get("file").map(|s| s.trim()).unwrap_or("");
            let auto_link = qs.get("auto_link").map(|s| s.as_str()) != Some("0");
            let dom_opt = qs
                .get("domain")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            match import_schedule_file_with_domain(Path::new(target), auto_link, dom_opt) {
                Ok((proj, rep)) => {
                    let sched = compute_schedule(&proj);
                    send_json(
                        &mut stream,
                        200,
                        &json!({
                            "ok": true,
                            "project": proj.to_json_value(),
                            "computed": sched.to_json_value(),
                            "report": rep,
                        }),
                    );
                }
                Err(e) => send_json(
                    &mut stream,
                    400,
                    &json!({"ok": false, "error": e.to_string()}),
                ),
            }
            return;
        }
        if route.ends_with("/template") {
            let tid = qs.get("type").map(|s| s.as_str()).unwrap_or("tunnel");
            let name = qs.get("name").map(|s| s.as_str()).unwrap_or("");
            let start = qs.get("start").map(|s| s.as_str()).unwrap_or("2027-03-01");
            let length = qs
                .get("length")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(600.0);
            let mut proj = generate_from_engineering_template(tid, name, start, length, 0, false);
            if let Some(dom) = qs
                .get("domain")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let sched = compute_schedule(&proj);
            send_json(
                &mut stream,
                200,
                &json!({
                    "ok": true,
                    "project": proj.to_json_value(),
                    "computed": sched.to_json_value(),
                }),
            );
            return;
        }
        send_json(
            &mut stream,
            404,
            &json!({"ok": false, "error": format!("Unknown GET endpoint: {}", route)}),
        );
        return;
    }

    if method == "POST" {
        let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
        if route.ends_with("/compute") {
            let proj_val = body.get("project").unwrap_or(&body);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = body
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let sched = compute_schedule(&proj);
            let default_view = if proj.meta.domain == "construction" {
                "combo"
            } else {
                "roadmap"
            };
            let view = body
                .get("view")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default_view);
            let svg = render_schedule_svg(&sched, None, view, 0);
            send_json(
                &mut stream,
                200,
                &json!({"ok": true, "computed": sched.to_json_value(), "svg": svg}),
            );
            return;
        }
        if route.ends_with("/export") {
            let proj_val = body.get("project").unwrap_or(&body);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = body
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let out_dir = body
                .get("out_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("./open-zebra-out");
            let view = body.get("view").and_then(|v| v.as_str()).unwrap_or("");
            match export_all_deliverables(&proj, Path::new(out_dir), "", view, true) {
                Ok(res) => send_json(&mut stream, 200, &res),
                Err(e) => send_json(
                    &mut stream,
                    400,
                    &json!({"ok": false, "error": e.to_string()}),
                ),
            }
            return;
        }
        if route.ends_with("/mutate") {
            let proj_val = body.get("project").unwrap_or(&body);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = body
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let instruction = body.get("instruction").and_then(|v| v.as_str()).unwrap_or("");
            match mutate_schedule_by_instruction(&mut proj, instruction) {
                Ok(rep) => {
                    let sched = compute_schedule(&proj);
                    send_json(
                        &mut stream,
                        200,
                        &json!({
                            "ok": true,
                            "project": proj.to_json_value(),
                            "computed": sched.to_json_value(),
                            "report": rep,
                        }),
                    );
                }
                Err(e) => send_json(
                    &mut stream,
                    400,
                    &json!({"ok": false, "error": e.to_string()}),
                ),
            }
            return;
        }
        if route.ends_with("/level") {
            let proj_val = body.get("project").unwrap_or(&body);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = body
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let cat = body.get("category").and_then(|v| v.as_str()).unwrap_or("auto");
            let rl = body.get("redline").and_then(|v| v.as_f64());
            let mode = body
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("zero_delay");
            let rep = if mode == "hard_cap_queue" {
                level_manpower_hard_cap_queue(&mut proj, cat, rl)
            } else {
                level_resource_intensity(&mut proj, cat, rl)
            };
            let sched = compute_schedule(&proj);
            send_json(
                &mut stream,
                200,
                &json!({
                    "ok": true,
                    "project": proj.to_json_value(),
                    "computed": sched.to_json_value(),
                    "report": rep,
                }),
            );
            return;
        }
        if route.ends_with("/subnet") {
            let proj_val = body.get("project").unwrap_or(&body);
            let mut proj = ScheduleProject::from_json(proj_val);
            if let Some(dom) = body
                .get("domain")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                proj.meta.apply_domain_override(dom);
            }
            let selector = body.get("selector").and_then(|v| v.as_str()).unwrap_or("1");
            let lock_ms = body
                .get("lock_master_milestones")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            match extract_wbs_subproject(&proj, selector, lock_ms) {
                Ok((sub_proj, rep)) => {
                    let sched = compute_schedule(&sub_proj);
                    send_json(
                        &mut stream,
                        200,
                        &json!({
                            "ok": true,
                            "project": sub_proj.to_json_value(),
                            "computed": sched.to_json_value(),
                            "report": rep,
                        }),
                    );
                }
                Err(e) => send_json(
                    &mut stream,
                    400,
                    &json!({"ok": false, "error": e.to_string()}),
                ),
            }
            return;
        }
        send_json(
            &mut stream,
            404,
            &json!({"ok": false, "error": format!("Unknown POST endpoint: {}", route)}),
        );
    }
}

pub fn serve_http(host: &str, port: u16) -> Result<()> {
    let actual_port = if port > 0 {
        port
    } else {
        std::env::var("PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(18945)
    };
    let listener = TcpListener::bind((host, actual_port))?;
    let local_addr = listener.local_addr()?;
    println!(
        "OpenZebra Rust Workbench listening on http://{}/",
        local_addr
    );
    for stream in listener.incoming().flatten() {
        thread::spawn(move || handle_client(stream));
    }
    Ok(())
}
