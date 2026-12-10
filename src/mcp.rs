// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! MCP (Model Context Protocol) server.
//!
//! Two transports, same tool surface:
//! - `--mcp`      : newline-delimited JSON-RPC over stdin/stdout (Claude Code,
//!                  Claude Desktop, Cursor, any MCP client).
//! - `--serve A:B`: HTTP JSON-RPC on a loopback address, for agents that live
//!                  in a browser or another process.
//!
//! Every tool is file-based and synchronous: the caller passes OBJ paths and
//! gets JSON metrics back. Nothing is printed to stdout outside the protocol.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::agent::{self, Planner};
use crate::batch;
use crate::llm::LlmConfig;
use crate::mesh;
use crate::remesh::{self, Params};

const PROTOCOL_VERSION: &str = "2025-06-18";
const SERVER_NAME: &str = "remesh-studio";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:8766";

// ---------------------------------------------------------------------------
// Transports
// ---------------------------------------------------------------------------

pub fn serve_stdio() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("stdin: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle_message(&message),
            Err(err) => Some(error_response(
                Value::Null,
                -32700,
                &format!("parse error: {err}"),
            )),
        };
        if let Some(response) = response {
            writeln!(stdout, "{response}").map_err(|e| format!("stdout: {e}"))?;
            stdout.flush().map_err(|e| format!("stdout: {e}"))?;
        }
    }
    Ok(())
}

pub fn serve_http(addr: Option<&str>) -> Result<(), String> {
    let addr = addr.unwrap_or(DEFAULT_HTTP_ADDR);
    let listener = TcpListener::bind(addr).map_err(|e| format!("Cannot bind {addr}: {e}"))?;
    eprintln!("Remesh Studio MCP (HTTP JSON-RPC) on http://{addr}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || {
                    if let Err(err) = handle_http(stream) {
                        eprintln!("http error: {err}");
                    }
                });
            }
            Err(err) => eprintln!("accept error: {err}"),
        }
    }
    Ok(())
}

fn handle_http(mut stream: TcpStream) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);

    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?;
    let method = request_line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();

    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        let read = reader.read_line(&mut header).map_err(|e| e.to_string())?;
        if read == 0 || header == "\r\n" || header == "\n" {
            break;
        }
        if let Some(rest) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = rest.trim().parse().unwrap_or(0);
        }
    }

    if method == "OPTIONS" {
        return respond(&mut stream, 204, "");
    }
    if method != "POST" {
        return respond(&mut stream, 405, "{\"error\":\"POST JSON-RPC only\"}");
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    }
    let text = String::from_utf8_lossy(&body);
    let response = respond_body(&text);
    respond(&mut stream, 200, &response)
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) -> Result<(), String> {
    let reason = match status {
        204 => "No Content",
        405 => "Method Not Allowed",
        _ => "OK",
    };
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Headers: content-type, authorization\r\n\
         Access-Control-Allow-Methods: POST, OPTIONS\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(headers.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(|e| e.to_string())?;
    let _ = stream.flush();
    Ok(())
}

fn respond_body(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(messages)) => {
            let responses: Vec<Value> = messages.iter().filter_map(handle_message).collect();
            Value::Array(responses).to_string()
        }
        Ok(message) => handle_message(&message)
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string()),
        Err(err) => error_response(Value::Null, -32700, &format!("parse error: {err}")).to_string(),
    }
}

// ---------------------------------------------------------------------------
// JSON-RPC dispatch
// ---------------------------------------------------------------------------

fn handle_message(message: &Value) -> Option<Value> {
    let id = message.get("id").cloned();
    if id.is_none() {
        // Notifications (initialized, cancelled, ...) need no reply.
        return None;
    }
    let id = id.expect("checked");
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let params = message.get("params").cloned().unwrap_or(Value::Null);

    match method.as_str() {
        "initialize" => {
            let client_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            Some(result_response(
                id,
                json!({
                    "protocolVersion": client_version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": "Quad remesher. Call list_presets first, then list_meshes/inspect_mesh, \
                                     then remesh or ai_remesh. batch_remesh handles folders and writes a JSONL dataset log."
                }),
            ))
        }
        "ping" | "logging/setLevel" => Some(result_response(id, json!({}))),
        "tools/list" => Some(result_response(id, json!({ "tools": tools() }))),
        "tools/call" => Some(handle_tools_call(id, &params)),
        "resources/list" => Some(result_response(id, json!({ "resources": [] }))),
        "prompts/list" => Some(result_response(id, json!({ "prompts": [] }))),
        other => Some(error_response(
            id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

fn handle_tools_call(id: Value, params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match call_tool(&name, &arguments) {
        Ok(text) => result_response(
            id,
            json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
        ),
        Err(err) => result_response(
            id,
            json!({ "content": [{ "type": "text", "text": err }], "isError": true }),
        ),
    }
}

fn result_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

// ---------------------------------------------------------------------------
// Tool definitions
// ---------------------------------------------------------------------------

fn tools() -> Value {
    json!([
        {
            "name": "list_presets",
            "description": "Engine capabilities, parameter ranges, presets, acceptance rules and typical runtimes. Call this before planning any remesh.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_meshes",
            "description": "List supported mesh files (obj, glb, gltf, usd*, fbx, stl, ply, dae, abc) in a folder.",
            "inputSchema": {
                "type": "object",
                "properties": { "directory": { "type": "string", "description": "Absolute folder path" } },
                "required": ["directory"]
            }
        },
        {
            "name": "inspect_mesh",
            "description": "Measure a mesh without modifying it: triangle/vertex counts, quads, surface area, bounding-box diagonal, boundary and non-manifold edges. Accepts obj, glb, gltf, usda, usdz natively; usd/usdc/fbx/stl/ply/dae/abc through Blender.",
            "inputSchema": {
                "type": "object",
                "properties": { "input": { "type": "string", "description": "Absolute path to a supported mesh file" } },
                "required": ["input"]
            }
        },
        {
            "name": "remesh",
            "description": "Quad-remesh a mesh with explicit parameters. Writes the result OBJ and returns quality metrics. Same format support as inspect_mesh.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "output": { "type": "string", "description": "Where to write the quad OBJ" },
                    "target_quads": { "type": "integer", "minimum": 100, "maximum": 400000, "default": 20000 },
                    "resolution": { "type": "integer", "minimum": 0, "maximum": 320, "default": 0, "description": "0 = auto from target_quads" },
                    "smooth": { "type": "integer", "minimum": 0, "maximum": 8, "default": 2 }
                },
                "required": ["input", "output"]
            }
        },
        {
            "name": "ai_remesh",
            "description": "Natural-language remeshing: plan parameters, run, measure, and revise up to N times. Uses an OpenAI-compatible model when llm_base is provided, otherwise keyword heuristics. Returns the full decision log.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string" },
                    "output": { "type": "string" },
                    "prompt": { "type": "string", "description": "e.g. 'game-ready prop, about 8k quads, crisp edges'" },
                    "llm_base": { "type": "string", "description": "e.g. http://127.0.0.1:11434/v1" },
                    "llm_model": { "type": "string" },
                    "llm_key": { "type": "string" },
                    "iterations": { "type": "integer", "minimum": 1, "maximum": 5, "default": 3 }
                },
                "required": ["input", "output", "prompt"]
            }
        },
        {
            "name": "batch_remesh",
            "description": "Remesh every supported mesh file in a folder, write results to an output folder and append one JSONL record per run to runs.jsonl.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_dir": { "type": "string" },
                    "output_dir": { "type": "string", "description": "Defaults to <input_dir>/remesh_out" },
                    "target_quads": { "type": "integer", "default": 20000 },
                    "smooth": { "type": "integer", "default": 2 },
                    "prompt": { "type": "string", "description": "Optional: let the agent plan each mesh" },
                    "llm_base": { "type": "string" },
                    "llm_model": { "type": "string" }
                },
                "required": ["input_dir"]
            }
        }
    ])
}

// ---------------------------------------------------------------------------
// Tool implementations
// ---------------------------------------------------------------------------

fn call_tool(name: &str, args: &Value) -> Result<String, String> {
    match name {
        "list_presets" => tool_presets(),
        "list_meshes" => tool_list_meshes(args),
        "inspect_mesh" => tool_inspect(args),
        "remesh" => tool_remesh(args),
        "ai_remesh" => tool_ai_remesh(args),
        "batch_remesh" => tool_batch(args),
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn required_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.to_string())
        .ok_or_else(|| format!("Missing required string argument '{key}'"))
}

fn optional_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.to_string())
}

fn optional_u32(args: &Value, key: &str, default: u32) -> u32 {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|value| value as u32)
        .unwrap_or(default)
}

fn planner_from(args: &Value) -> Planner {
    match optional_str(args, "llm_base") {
        Some(base_url) => Planner::Llm(LlmConfig {
            base_url,
            model: optional_str(args, "llm_model").unwrap_or_else(|| LlmConfig::default().model),
            api_key: optional_str(args, "llm_key"),
        }),
        None => Planner::Heuristic,
    }
}

fn tool_presets() -> Result<String, String> {
    Ok(json!({
        "engine": "voxel SDF + surface nets + Laplacian relaxation",
        "output": "pure quads, watertight on closed input",
        "formats": {
            "native": ["obj", "glb", "gltf", "usda", "usdz (ASCII layer)"],
            "via_blender": ["usd", "usdc", "fbx", "stl", "ply", "dae", "abc", "usdz (binary layer)"],
            "notes": "Blender is optional and auto-detected, or set REMESH_BLENDER."
        },
        "parameter_ranges": {
            "target_quads": [100, 400000],
            "resolution": [0, 320],
            "smooth": [0, 8]
        },
        "presets": [
            { "name": "game-ready", "target_quads": 8000, "smooth": 2, "use_for": "runtime props" },
            { "name": "hero", "target_quads": 25000, "smooth": 2, "use_for": "close-up assets" },
            { "name": "scan", "target_quads": 60000, "smooth": 2, "use_for": "3D scans and prints" },
            { "name": "hard-surface", "target_quads": 12000, "smooth": 1, "use_for": "crisp edges (corners still round in v0.3)" }
        ],
        "acceptance_rules": {
            "watertight": "boundary_edges == 0 and nonmanifold_edges == 0",
            "quad_budget_tolerance": 0.35,
            "max_degenerate_ratio": 0.01
        },
        "caveats": [
            "Uniform quads only: no edge flow, no feature preservation yet.",
            "Sharp corners are rounded; smooth=0 keeps the most detail.",
            "resolution 0 derives the grid from target_quads."
        ],
        "typical_runtime_seconds": { "2000_quads": 0.03, "8000_quads": 0.05, "30000_quads": 0.15, "60000_quads": 0.3 }
    })
    .to_string())
}

fn tool_list_meshes(args: &Value) -> Result<String, String> {
    let directory = required_str(args, "directory")?;
    let files = batch::collect_mesh_files(Path::new(&directory))?;
    let names: Vec<String> = files
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    Ok(json!({
        "directory": directory,
        "count": names.len(),
        "files": names
    })
    .to_string())
}

fn tool_inspect(args: &Value) -> Result<String, String> {
    let input = required_str(args, "input")?;
    let mesh = crate::import::load(Path::new(&input))?;
    let facts = agent::facts_for(&mesh);
    let (min, max) = mesh.bounds();
    Ok(json!({
        "input": input,
        "quads_in_source": mesh.quad_count(),
        "facts": facts,
        "bounds": {
            "min": [min.x, min.y, min.z],
            "max": [max.x, max.y, max.z]
        }
    })
    .to_string())
}

fn tool_remesh(args: &Value) -> Result<String, String> {
    let input = required_str(args, "input")?;
    let output = required_str(args, "output")?;
    let params = Params {
        target_quads: optional_u32(args, "target_quads", 20_000).clamp(100, 400_000),
        resolution: optional_u32(args, "resolution", 0).min(320),
        smooth_iterations: optional_u32(args, "smooth", 2).min(8),
        symmetry: None,
        adaptive: false,
    };

    let mesh = crate::import::load(Path::new(&input))?;
    let quad = remesh::remesh(&mesh.positions, &mesh.tris, &params)?;
    mesh::save_quad_obj(&quad.positions, &quad.quads, Path::new(&output))?;

    Ok(json!({
        "output": output,
        "quads": quad.stats.quads,
        "vertices": quad.stats.verts,
        "grid": quad.stats.resolution,
        "seconds": quad.stats.seconds,
        "boundary_edges": quad.stats.boundary_edges,
        "nonmanifold_edges": quad.stats.nonmanifold_edges,
        "degenerate_quads": quad.stats.degenerate_quads,
        "regular_quads": quad.stats.regular_quads,
        "mean_edge": quad.stats.mean_edge,
        "volume": quad.stats.volume,
        "deviation_mean": quad.stats.deviation_mean,
        "params": {
            "target_quads": params.target_quads,
            "resolution": params.resolution,
            "smooth": params.smooth_iterations
        }
    })
    .to_string())
}

fn tool_ai_remesh(args: &Value) -> Result<String, String> {
    let input = required_str(args, "input")?;
    let output = required_str(args, "output")?;
    let prompt = required_str(args, "prompt")?;
    let iterations = optional_u32(args, "iterations", 3).clamp(1, 5);
    let planner = planner_from(args);

    let mesh = crate::import::load(Path::new(&input))?;
    let (quad, steps) = agent::run(&mesh, &prompt, &planner, iterations, |_| {})?;
    mesh::save_quad_obj(&quad.positions, &quad.quads, Path::new(&output))?;

    let step_log: Vec<Value> = steps
        .iter()
        .map(|step| {
            json!({
                "iteration": step.iteration,
                "planner": step.planner,
                "note": step.note,
                "plan": &step.plan,
                "verdict": step.verdict,
                "accepted": step.accepted,
                "stats": &step.stats,
            })
        })
        .collect();

    Ok(json!({
        "output": output,
        "prompt": prompt,
        "planner": planner.label(),
        "accepted": steps.last().map(|step| step.accepted).unwrap_or(false),
        "steps": step_log,
        "quads": quad.stats.quads,
        "boundary_edges": quad.stats.boundary_edges,
        "nonmanifold_edges": quad.stats.nonmanifold_edges,
        "degenerate_quads": quad.stats.degenerate_quads,
        "deviation_mean": quad.stats.deviation_mean,
        "seconds": quad.stats.seconds
    })
    .to_string())
}

fn tool_batch(args: &Value) -> Result<String, String> {
    let input_dir = PathBuf::from(required_str(args, "input_dir")?);
    let output_dir = optional_str(args, "output_dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| input_dir.join("remesh_out"));
    let log_path = output_dir.join("runs.jsonl");
    let params = Params {
        target_quads: optional_u32(args, "target_quads", 20_000).clamp(100, 400_000),
        resolution: optional_u32(args, "resolution", 0).min(320),
        smooth_iterations: optional_u32(args, "smooth", 2).min(8),
        symmetry: None,
        adaptive: false,
    };
    let prompt = optional_str(args, "prompt");
    let planner = planner_from(args);

    let summary = batch::run(
        &input_dir,
        &output_dir,
        params,
        prompt.as_deref(),
        Some(&planner),
        &log_path,
        false,
    )?;

    Ok(json!({
        "processed": summary.processed,
        "failed": summary.failed,
        "quads": summary.quads,
        "seconds": summary.seconds,
        "output_dir": output_dir.display().to_string(),
        "log": summary.log_path.display().to_string()
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_reports_server_info() {
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        });
        let response = handle_message(&message).expect("response");
        assert_eq!(response["result"]["serverInfo"]["name"], SERVER_NAME);
        assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn tools_list_exposes_the_full_surface() {
        let message = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let response = handle_message(&message).expect("response");
        let tools = response["result"]["tools"].as_array().expect("tools array");
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        for expected in [
            "list_presets",
            "list_meshes",
            "inspect_mesh",
            "remesh",
            "ai_remesh",
            "batch_remesh",
        ] {
            assert!(names.contains(&expected), "missing tool {expected}");
        }
    }

    #[test]
    fn unknown_method_is_a_protocol_error() {
        let message = json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" });
        let response = handle_message(&message).expect("response");
        assert_eq!(response["error"]["code"], -32601);
    }

    #[test]
    fn missing_arguments_become_tool_errors() {
        let message = json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "inspect_mesh", "arguments": {} }
        });
        let response = handle_message(&message).expect("response");
        assert_eq!(response["result"]["isError"], true);
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("text");
        assert!(text.contains("input"));
    }

    #[test]
    fn notifications_get_no_reply() {
        let message = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle_message(&message).is_none());
    }
}
