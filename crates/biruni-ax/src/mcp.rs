use crate::plugins::{
    run_fab_bundle_plugin, run_lcsc_import, run_panelizer, run_via_stitching,
};
use biruni_checks::{RuleSet, run_drc, run_erc};
use biruni_engine::{Command, Engine, Transaction, command_registry};
use biruni_fab::{FabPreset, build_bom};
use biruni_render::{
    Appearance, RenderOptions, RenderTargetKind, render_snapshot_png_bytes, save_snapshot_png,
};
use biruni_router::{AutorouteOptions, autoroute_board, fill_all_zones, tune_net};
use biruni_sim::run_simulation;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Runs the Kelvin-compatible MCP 2025-06-18 JSON-RPC 2.0 server over stdio.
pub fn run_mcp_stdio_server(initial_project: Option<PathBuf>, full_tools: bool) -> Result<(), String> {
    let mut engine = match initial_project {
        Some(p) => Engine::open(&p)?,
        None => Engine::default(),
    };
    let rules = RuleSet::default();

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            let err = json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": "Parse error" }
            });
            writeln!(stdout, "{}", err).map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
            continue;
        };

        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notifications have no `id` and expect no reply
        if id.is_none() || method.starts_with("notifications/") {
            continue;
        }
        let req_id = id.unwrap();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "birunicad-mcp",
                        "title": "BiruniCAD Agent-Native EDA MCP Server",
                        "version": biruni_engine::version()
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": build_mcp_tools_list(full_tools)
                }
            }),
            "tools/call" => {
                let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match handle_mcp_tool_call(&mut engine, &rules, tool_name, &args) {
                    Ok(content) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": content,
                            "isError": false
                        }
                    }),
                    Err(err_text) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": err_text }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {}", method)
                }
            }),
        };

        writeln!(stdout, "{}", response).map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn build_mcp_tools_list(full_tools: bool) -> Vec<Value> {
    // Kelvin's 4 primary high-efficiency tools: `open`, `search`, `do`, `render`
    let mut tools = vec![
        json!({
            "name": "open",
            "title": "Open or inspect KiCad 9/10 project",
            "description": "Opens a .kicad_pro, .kicad_pcb, .kicad_sch, or project folder (or returns the current open design digest when path is omitted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Optional path to KiCad project or '.'" }
                }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": true,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "search",
            "title": "Search parts, nets, libraries, violations, and commands",
            "description": "Unified search across placed schematic symbols, PCB footprints, nets, stock KiCad libraries, and BiruniCAD commands.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "scope": { "type": "string", "enum": ["all", "parts", "nets", "symbols", "footprints", "commands"] }
                },
                "required": ["query"]
            },
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "do",
            "title": "Execute EDA transaction, checks, routing, simulation, or export",
            "description": "Applies atomic Engine commands, runs DRC/ERC checks, batch autorouting, zone refill, KiCad 10 time-domain tuning, SPICE simulation, undo/redo, or saves files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["apply", "propose", "check", "autoroute", "fill_zones", "tune", "sim", "bom", "via_stitch", "panelize", "lcsc_import", "fab_bundle", "undo", "redo", "save"]
                    },
                    "label": { "type": "string" },
                    "commands": { "type": "array", "items": { "type": "object" } },
                    "params": { "type": "object" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "render",
            "title": "Render Schematic, PCB, 3D Studio, or Gerber snapshot PNG",
            "description": "Renders the open design to a high-DPI PNG image (returned as base64 and optionally saved to disk).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "view": { "type": "string", "enum": ["board", "schematic", "3d", "gerber"] },
                    "theme": { "type": "string", "enum": ["porcelain", "cold"] },
                    "highlight_ref": { "type": "string" },
                    "highlight_net": { "type": "string" },
                    "save": { "type": "string", "description": "Optional output PNG path" }
                }
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": true,
                "idempotentHint": false,
                "openWorldHint": false
            }
        }),
    ];

    if full_tools {
        for spec in command_registry() {
            tools.push(json!({
                "name": spec.name.replace('.', "_"),
                "title": spec.summary,
                "description": format!("[{}] {}", spec.category, spec.summary),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "params": { "type": "object" }
                    }
                }
            }));
        }
    }

    tools
}

fn handle_mcp_tool_call(
    engine: &mut Engine,
    rules: &RuleSet,
    tool_name: &str,
    args: &Value,
) -> Result<Vec<Value>, String> {
    match tool_name {
        "open" => {
            if let Some(p) = args.get("path").and_then(|v| v.as_str()) {
                if !p.is_empty() {
                    *engine = Engine::open(Path::new(p))?;
                }
            }
            let digest = engine.digest();
            Ok(vec![json!({
                "type": "text",
                "text": serde_json::to_string_pretty(&digest).unwrap_or_default()
            })])
        }
        "search" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("all");
            let results = execute_unified_search(engine, q, scope);
            Ok(vec![json!({
                "type": "text",
                "text": serde_json::to_string_pretty(&results).unwrap_or_default()
            })])
        }
        "render" => {
            let view = match args.get("view").and_then(|v| v.as_str()).unwrap_or("board") {
                "schematic" | "sch" => RenderTargetKind::Schematic,
                "3d" | "studio" => RenderTargetKind::Studio3D,
                "gerber" => RenderTargetKind::Gerber,
                _ => RenderTargetKind::Board,
            };
            let appearance = match args.get("theme").and_then(|v| v.as_str()) {
                Some("cold" | "dark") => Appearance::Cold,
                _ => Appearance::Porcelain,
            };
            let opts = RenderOptions {
                appearance,
                highlight_ref: args
                    .get("highlight_ref")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                highlight_net: args
                    .get("highlight_net")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                ..RenderOptions::default()
            };
            let drc = run_drc(&engine.pcb, &engine.project, rules);
            if let Some(save_path) = args.get("save").and_then(|v| v.as_str()) {
                save_snapshot_png(engine, view, &drc.violations, &opts, Path::new(save_path))?;
            }
            let png_bytes = render_snapshot_png_bytes(engine, view, &drc.violations, &opts)?;
            let b64 = base64_encode(&png_bytes);
            Ok(vec![
                json!({
                    "type": "text",
                    "text": format!("Rendered {:?} ({} bytes PNG)", view, png_bytes.len())
                }),
                json!({
                    "type": "image",
                    "data": b64,
                    "mimeType": "image/png"
                }),
            ])
        }
        "do" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("check");
            let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
            let reply_json = match action {
                "check" => {
                    let drc = run_drc(&engine.pcb, &engine.project, rules);
                    let erc = run_erc(&engine.schematic);
                    json!({
                        "drc_errors": drc.error_count(),
                        "drc_warnings": drc.warning_count(),
                        "unconnected_items": drc.unconnected_count,
                        "erc_errors": erc.error_count(),
                        "erc_warnings": erc.warning_count(),
                        "drc_violations": drc.violations,
                        "erc_violations": erc.violations,
                    })
                }
                "apply" | "propose" => {
                    let label = args
                        .get("label")
                        .and_then(|v| v.as_str())
                        .unwrap_or("MCP Agent Edit");
                    let cmds_val = args
                        .get("commands")
                        .cloned()
                        .unwrap_or_else(|| json!([]));
                    let cmds: Vec<Command> = serde_json::from_value(cmds_val)
                        .map_err(|e| format!("Invalid command payload: {}", e))?;
                    let tx = Transaction::agent("mcp-client", label, cmds);
                    if action == "propose" {
                        let pid = engine.propose(tx);
                        json!({ "proposed_id": pid, "pending_proposals": engine.proposals.len() })
                    } else {
                        let applied = engine.apply(tx).map_err(|r| r.reason)?;
                        let drc = run_drc(&engine.pcb, &engine.project, rules);
                        json!({
                            "applied": applied,
                            "drc_errors_after": drc.error_count(),
                            "unconnected_after": drc.unconnected_count,
                        })
                    }
                }
                "autoroute" => {
                    let res = autoroute_board(&engine.pcb, &AutorouteOptions::default());
                    let mut cmds = vec![Command::PcbAddTrackBatch {
                        tracks: res.added_tracks.clone(),
                        replace_net_ids: Vec::new(),
                    }];
                    for v in &res.added_vias {
                        cmds.push(Command::PcbAddVia {
                            at: v.at,
                            size: v.size,
                            drill: v.drill,
                            layers: v.layers.clone(),
                            net_name: engine.pcb.net_name(v.net_id).to_string(),
                        });
                    }
                    if !res.added_tracks.is_empty() {
                        let _ = engine.apply(Transaction::agent("autorouter", "Autoroute board", cmds));
                    }
                    json!({
                        "routed_connections": res.routed_connections,
                        "failed_connections": res.failed_connections,
                        "failed_nets": res.failed_nets,
                        "total_routed_length_mm": res.total_routed_length_mm,
                    })
                }
                "fill_zones" => {
                    let stats = fill_all_zones(&mut engine.pcb);
                    serde_json::to_value(stats).unwrap_or(Value::Null)
                }
                "tune" => {
                    let net = params.get("net").and_then(|v| v.as_str()).unwrap_or("VCC");
                    let use_td = params.get("delay_ps").is_some();
                    let target = params
                        .get("delay_ps")
                        .or_else(|| params.get("length_mm"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(180.0);
                    let out = tune_net(&engine.pcb, net, use_td, target, 2.0, 0.8)?;
                    let _ = engine.apply(Transaction::agent(
                        "tuner",
                        format!("Tune net {}", net),
                        vec![Command::PcbAddTrackBatch {
                            tracks: out.replacement_tracks.clone(),
                            replace_net_ids: vec![out.net_id],
                        }],
                    ));
                    serde_json::to_value(out).unwrap_or(Value::Null)
                }
                "sim" => {
                    let cmd = params
                        .get("command")
                        .and_then(|v| v.as_str())
                        .unwrap_or(".tran 20u 10m");
                    let sim = run_simulation(&engine.schematic, cmd)?;
                    json!({
                        "engine": sim.engine_used,
                        "dc_operating_point": sim.dc_operating_point,
                        "trace_names": sim.traces.iter().map(|t| &t.name).collect::<Vec<_>>(),
                    })
                }
                "bom" => {
                    let rows = build_bom(&engine.schematic, &engine.pcb, &engine.project);
                    serde_json::to_value(rows).unwrap_or(Value::Null)
                }
                "via_stitch" => {
                    let net = params.get("net").and_then(|v| v.as_str()).unwrap_or("GND");
                    let pitch = params.get("pitch_mm").and_then(|v| v.as_f64()).unwrap_or(4.0);
                    let rep = run_via_stitching(engine, net, pitch, 0.6, 0.3)?;
                    serde_json::to_value(rep).unwrap_or(Value::Null)
                }
                "panelize" => {
                    let cols = params.get("cols").and_then(|v| v.as_u64()).unwrap_or(2) as usize;
                    let rows = params.get("rows").and_then(|v| v.as_u64()).unwrap_or(2) as usize;
                    let rep = run_panelizer(engine, cols, rows, 3.0)?;
                    serde_json::to_value(rep).unwrap_or(Value::Null)
                }
                "lcsc_import" => {
                    let code = params.get("lcsc").and_then(|v| v.as_str()).unwrap_or("C25804");
                    let r = params.get("reference").and_then(|v| v.as_str()).unwrap_or("R99");
                    let val = params.get("value").and_then(|v| v.as_str()).unwrap_or("10k");
                    let rep = run_lcsc_import(engine, code, r, val, "0603", biruni_engine::V2::new(100.0, 100.0))?;
                    serde_json::to_value(rep).unwrap_or(Value::Null)
                }
                "fab_bundle" => {
                    let out = params.get("out").and_then(|v| v.as_str()).unwrap_or("fab_bundle.zip");
                    let rep = run_fab_bundle_plugin(engine, FabPreset::Jlcpcb, Path::new(out))?;
                    serde_json::to_value(rep).unwrap_or(Value::Null)
                }
                "undo" => json!({ "undid": engine.undo() }),
                "redo" => json!({ "redid": engine.redo() }),
                "save" => {
                    let saved = engine.save()?;
                    json!({ "saved_files": saved })
                }
                other => return Err(format!("Unknown do action: {}", other)),
            };
            Ok(vec![json!({
                "type": "text",
                "text": serde_json::to_string_pretty(&reply_json).unwrap_or_default()
            })])
        }
        other => Err(format!("Unknown tool: {}", other)),
    }
}

pub fn execute_unified_search(engine: &mut Engine, query: &str, scope: &str) -> Value {
    let q = query.trim().to_ascii_lowercase();
    let mut parts = Vec::new();
    if matches!(scope, "all" | "parts") {
        for fp in &engine.pcb.footprints {
            if q.is_empty()
                || fp.reference.to_ascii_lowercase().contains(&q)
                || fp.value.to_ascii_lowercase().contains(&q)
            {
                parts.push(json!({
                    "reference": fp.reference,
                    "value": fp.value,
                    "footprint": fp.lib_id,
                    "layer": fp.layer,
                    "at": [fp.at.x, fp.at.y],
                    "dnp": fp.dnp,
                }));
            }
        }
    }
    let mut nets = Vec::new();
    if matches!(scope, "all" | "nets") {
        for n in &engine.pcb.nets {
            if n.id > 0 && (q.is_empty() || n.name.to_ascii_lowercase().contains(&q)) {
                let (len_mm, delay_ps) = engine.pcb.net_length_and_delay(n.id);
                nets.push(json!({
                    "id": n.id,
                    "name": n.name,
                    "routed_length_mm": len_mm,
                    "delay_ps": delay_ps,
                }));
            }
        }
    }
    let mut commands = Vec::new();
    if matches!(scope, "all" | "commands") {
        for c in command_registry() {
            if q.is_empty()
                || c.name.to_ascii_lowercase().contains(&q)
                || c.summary.to_ascii_lowercase().contains(&q)
            {
                commands.push(c);
            }
        }
    }
    let sym_hits = if matches!(scope, "all" | "symbols") {
        engine.libraries.search_symbols(query, 15)
    } else {
        Vec::new()
    };
    let fp_hits = if matches!(scope, "all" | "footprints") {
        engine.libraries.search_footprints(query, 15)
    } else {
        Vec::new()
    };

    json!({
        "parts": parts,
        "nets": nets,
        "commands": commands,
        "library_symbols": sym_hits,
        "library_footprints": fp_hits,
    })
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
