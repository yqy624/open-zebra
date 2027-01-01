//! OpenZebra (`open_zebra`): Pure-Rust Construction Engineering Schedule & Network Diagram Engine.
//!
//! Capabilities:
//! - Deterministic WBS + Critical Path Method (CPM) six-time math (`FS`, `SS`, `FF`, `SF` + positive/negative `Lag`);
//! - National-standard `JGJ/T 121` Dual-Code Time-Scaled Network Diagram (`双代号时标网络图`) layout engine;
//! - Zero-dependency binary Microsoft Project (`.mpp`), MSPDI (`.xml`), and Excel formula (`.xlsx`) importers;
//! - 1:1 field-authentic vector `SVG`, pure-Rust in-memory `300-DPI PNG` (`resvg`), and layered AutoCAD `.dxf` drawings;
//! - Standalone HTML5 single-file workbench embedded directly inside the compiled binary;
//! - Zero-runtime-dependency CLI, local Studio HTTP service, and Model Context Protocol (`MCP`) stdio server.

pub mod adm;
pub mod boq_matcher;
pub mod cpm;
pub mod domain_profiles;
pub mod domain_toolkits;
pub mod export_dxf;
pub mod http_service;
pub mod importers;
pub mod master_subnet;
pub mod mcp_server;
pub mod models;
pub mod mpp_reader;
pub mod nl_mutator;
pub mod plan_bridge;
pub mod render_svg;
pub mod templates_lib;
pub mod util;
pub mod xer_reader;

/// Embedded single-file offline HTML5 workbench (`web/open-zebra.html`), allowing `open-zebra`
/// to serve or export the full interactive UI as a single portable executable anywhere.
pub const EMBEDDED_WORKBENCH_HTML: &str = include_str!("../web/open-zebra.html");
