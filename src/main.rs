// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use remesh_studio::app;
#[cfg(not(target_arch = "wasm32"))]
use remesh_studio::gpu_bake;
#[cfg(not(target_arch = "wasm32"))]
use remesh_studio::mcp;
use remesh_studio::{agent, bake, batch, export, field, import, llm, mesh, remesh, uv};

#[cfg(not(target_arch = "wasm32"))]
use eframe::egui;
use serde_json::json;

use agent::Planner;
use llm::LlmConfig;

#[cfg(target_arch = "wasm32")]
fn main() {
    // The web shell is initialized from the wasm-bindgen entry point in a
    // follow-up task; this keeps the core compilable for wasm CI today.
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|arg| arg == "--mcp") {
        if let Err(err) = mcp::serve_stdio() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--serve") {
        let addr = args
            .get(pos + 1)
            .filter(|value| value.contains(':'))
            .map(String::as_str);
        if let Err(err) = mcp::serve_http(addr) {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--pipeline") {
        run_pipeline(&args[pos + 1..]);
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--benchmark") {
        match args.get(pos + 1) {
            Some(path) => run_benchmark(path),
            None => {
                eprintln!("usage: remesh-studio --benchmark <mesh.obj>");
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--field-remesh") {
        run_field_remesh(&args[pos + 1..]);
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--inspect") {
        match args.get(pos + 1) {
            Some(path) => run_inspect(path),
            None => {
                eprintln!("usage: remesh-studio --inspect <mesh.obj>");
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|arg| arg == "--list") {
        match args.get(pos + 1) {
            Some(dir) => run_list(dir),
            None => {
                eprintln!("usage: remesh-studio --list <directory>");
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|a| a == "--headless") {
        run_headless(&args[pos + 1..]);
        return Ok(());
    }

    let window_size = std::env::var("REMESH_WINDOW")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some((width.trim().parse().ok()?, height.trim().parse().ok()?))
        })
        .unwrap_or((1400.0f32, 880.0f32));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([window_size.0, window_size.1])
            .with_min_inner_size([980.0, 620.0])
            .with_title("Remesh Studio"),
        ..Default::default()
    };

    eframe::run_native(
        "Remesh Studio",
        options,
        Box::new(|cc| Ok(Box::new(app::RemeshApp::new(cc)))),
    )
}

struct Cli {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    batch: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    log: Option<PathBuf>,
    params: remesh::Params,
    json: bool,
    ai_prompt: Option<String>,
    llm: Option<LlmConfig>,
    iterations: u32,
    unwrap: Option<uv::Projection>,
    bake_from: Option<PathBuf>,
}

const USAGE: &str = "usage:
  remesh-studio --headless <in.obj> <out.obj> [--quads N] [--resolution N] [--smooth N] [--symmetry x|y|z] [--adaptive] [--unwrap planar|cylindrical|lscm] [--json]
  remesh-studio --headless <in.obj> <out.obj> --ai \"prompt\" [--llm-base URL] [--llm-model M] [--llm-key K] [--iterations N] [--json]
  remesh-studio --headless --batch <dir> [--out <dir>] [--log <file>] [--ai \"prompt\"] [--llm-base URL] [--quads N]
  remesh-studio --mcp                          # MCP server over stdin/stdout
  remesh-studio --serve [127.0.0.1:8766]       # MCP server over HTTP JSON-RPC
  remesh-studio --pipeline <in> <out-dir>       # remesh -> UV -> bake -> export
  remesh-studio --benchmark <mesh.obj>         # compare voxel QEF vs field-aligned
  remesh-studio --field-remesh <in> <out.obj> [--multires]  # field-aligned quad-dominant mesh
  remesh-studio --inspect <mesh.obj>           # measure a mesh, no changes
  remesh-studio --list <directory>             # list .obj files";

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut params = remesh::Params::default();
    let mut json = false;
    let mut ai_prompt: Option<String> = None;
    let mut llm_base: Option<String> = None;
    let mut llm_model: Option<String> = None;
    let mut llm_key: Option<String> = None;
    let mut iterations = 3u32;
    let mut batch: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut log: Option<PathBuf> = None;
    let mut unwrap: Option<uv::Projection> = None;
    let mut bake_from: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--batch" => {
                i += 1;
                batch = args.get(i).map(PathBuf::from);
            }
            "--out" => {
                i += 1;
                out_dir = args.get(i).map(PathBuf::from);
            }
            "--log" => {
                i += 1;
                log = args.get(i).map(PathBuf::from);
            }
            "--quads" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    params.target_quads = v;
                }
            }
            "--resolution" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    params.resolution = v;
                }
            }
            "--smooth" => {
                i += 1;
                if let Some(v) = args.get(i).and_then(|s| s.parse().ok()) {
                    params.smooth_iterations = v;
                }
            }
            "--ai" => {
                i += 1;
                ai_prompt = args.get(i).cloned();
            }
            "--llm-base" => {
                i += 1;
                llm_base = args.get(i).cloned();
            }
            "--llm-model" => {
                i += 1;
                llm_model = args.get(i).cloned();
            }
            "--llm-key" => {
                i += 1;
                llm_key = args.get(i).cloned();
            }
            "--iterations" => {
                i += 1;
                iterations = args
                    .get(i)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(iterations);
            }
            "--adaptive" => params.adaptive = true,
            "--symmetry" => {
                params.symmetry = Some(match args.get(i + 1).map(String::as_str) {
                    Some("y") => 1,
                    Some("z") => 2,
                    _ => 0,
                });
                i += 1;
            }
            "--unwrap" => {
                unwrap = Some(match args.get(i + 1).map(String::as_str) {
                    Some("cylindrical") => {
                        i += 1;
                        uv::Projection::Cylindrical
                    }
                    Some("lscm") => {
                        i += 1;
                        uv::Projection::Lscm
                    }
                    _ => uv::Projection::Planar,
                });
            }
            "--bake" => {
                i += 1;
                bake_from = args.get(i).map(PathBuf::from);
            }
            other => positional.push(PathBuf::from(other)),
        }
        i += 1;
    }

    if batch.is_none() && positional.len() < 2 {
        return Err(USAGE.to_string());
    }

    let llm = llm_base.map(|base| LlmConfig {
        base_url: base,
        model: llm_model.unwrap_or_else(|| LlmConfig::default().model),
        api_key: llm_key,
    });

    Ok(Cli {
        input: positional.first().cloned(),
        output: positional.get(1).cloned(),
        batch,
        out_dir,
        log,
        params,
        json,
        ai_prompt,
        llm,
        iterations,
        unwrap,
        bake_from,
    })
}

fn planner_for(cli: &Cli) -> Planner {
    match &cli.llm {
        Some(cfg) => Planner::Llm(cfg.clone()),
        None => Planner::Heuristic,
    }
}

fn run_headless(args: &[String]) {
    let cli = match parse_args(args) {
        Ok(cli) => cli,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };

    if let Some(dir) = cli.batch.clone() {
        run_batch(&cli, &dir);
        return;
    }

    let (Some(input), Some(output)) = (cli.input.clone(), cli.output.clone()) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };

    let mesh = match import::load(&input) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };

    let started = std::time::Instant::now();

    let quad = match &cli.ai_prompt {
        Some(prompt) => {
            let planner = planner_for(&cli);
            match agent::run(&mesh, prompt, &planner, cli.iterations, |step| {
                if !cli.json {
                    let resolution = if step.plan.resolution == 0 {
                        "auto".to_string()
                    } else {
                        step.plan.resolution.to_string()
                    };
                    println!(
                        "[{}] {}  -  {}\n    plan: {} quads, resolution {}, relax {}",
                        step.iteration,
                        step.planner,
                        step.note,
                        step.plan.target_quads,
                        resolution,
                        step.plan.smooth_iterations
                    );
                    if let Some(stats) = &step.stats {
                        println!(
                            "    result: {} quads, {} boundary, {} degenerate, deviation {:.5}",
                            stats.quads,
                            stats.boundary_edges,
                            stats.degenerate_quads,
                            stats.deviation_mean
                        );
                    }
                    println!("    verdict: {}", step.verdict);
                }
            }) {
                Ok((quad, steps)) => {
                    if cli.json {
                        let payload = json!({
                            "input": input.display().to_string(),
                            "output": output.display().to_string(),
                            "prompt": prompt,
                            "planner": planner.label(),
                            "steps": steps.iter().map(|step| json!({
                                "iteration": step.iteration,
                                "note": step.note,
                                "plan": &step.plan,
                                "verdict": step.verdict,
                                "accepted": step.accepted,
                                "stats": &step.stats,
                            })).collect::<Vec<_>>(),
                            "quads": quad.stats.quads,
                            "vertices": quad.stats.verts,
                            "grid": quad.stats.resolution,
                            "seconds": started.elapsed().as_secs_f32(),
                            "boundary_edges": quad.stats.boundary_edges,
                            "nonmanifold_edges": quad.stats.nonmanifold_edges,
                            "volume": quad.stats.volume,
                            "mean_edge": quad.stats.mean_edge,
                            "max_edge": quad.stats.max_edge,
                            "regular_quads": quad.stats.regular_quads,
                            "degenerate_quads": quad.stats.degenerate_quads,
                            "deviation_mean": quad.stats.deviation_mean,
                            "deviation_max": quad.stats.deviation_max,
                            "field_alignment": quad.stats.field_alignment,
                            "field_singularities": quad.stats.field_singularities,
                            "field_creases": quad.stats.field_creases,
                            "symmetry_error": quad.stats.symmetry_error,
                        });
                        println!("{payload}");
                    }
                    quad
                }
                Err(err) => {
                    eprintln!("agent failed: {err}");
                    std::process::exit(1);
                }
            }
        }
        None => match remesh::remesh(&mesh.positions, &mesh.tris, &cli.params) {
            Ok(quad) => quad,
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
    };

    let stats = quad.stats.clone();
    if let Err(err) = save_quad_mesh(&quad, &output) {
        eprintln!("{err}");
        std::process::exit(1);
    }

    if let Some(projection) = cli.unwrap {
        let mut source = mesh::Mesh::default();
        source.positions = quad.positions.clone();
        source.tris.reserve(quad.quads.len() * 2);
        for q in &quad.quads {
            source.tris.push([q[0], q[1], q[2]]);
            source.tris.push([q[0], q[2], q[3]]);
        }
        match uv::unwrap(&source, projection, 1024) {
            Ok(unwrapped) => {
                let uv_path = output.with_extension("uv.obj");
                if let Err(err) = uv::save_obj_with_uv(&uv_path, &unwrapped) {
                    eprintln!("unwrap save failed: {err}");
                    std::process::exit(1);
                }
                println!(
                    "unwrap:   {} charts, distortion {:.3}, wrote {}",
                    unwrapped.chart_count,
                    unwrapped.distortion,
                    uv_path.display()
                );
                let glb_path = output.with_extension("uv.glb");
                if let Err(err) = export::save_glb_with_uv(
                    &glb_path,
                    &unwrapped.positions,
                    &unwrapped.tris,
                    &unwrapped.uv,
                ) {
                    eprintln!("UV GLB save failed: {err}");
                    std::process::exit(1);
                }
                println!("unwrap:   wrote {}", glb_path.display());
                if let Some(high_path) = cli.bake_from.as_ref() {
                    match import::load(high_path) {
                        Ok(high) => {
                            let maps = bake::bake(&unwrapped, &high, 1024, stats.mean_edge * 4.0);
                            let stem = output
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("remeshed");
                            let dir = output.parent().unwrap_or(std::path::Path::new("."));
                            for (name, texture) in [
                                ("albedo", &maps.albedo),
                                ("normal", &maps.normal),
                                ("ao", &maps.ao),
                            ] {
                                let path = dir.join(format!("{stem}_{name}.png"));
                                if let Err(err) = bake::save_png(texture, &path) {
                                    eprintln!("bake PNG failed: {err}");
                                    std::process::exit(1);
                                }
                                println!("bake:     wrote {}", path.display());
                            }
                        }
                        Err(err) => {
                            eprintln!("bake source failed: {err}");
                            std::process::exit(1);
                        }
                    }
                }
            }
            Err(err) => {
                eprintln!("unwrap failed: {err}");
                std::process::exit(1);
            }
        }
    }

    if cli.json && cli.ai_prompt.is_none() {
        println!(
            "{{\"input\":\"{}\",\"output\":\"{}\",\"quads\":{},\"vertices\":{},\"grid\":{},\"voxel\":{:.6},\"seconds\":{:.3},\"boundary_edges\":{},\"nonmanifold_edges\":{},\"volume\":{:.6},\"mean_edge\":{:.6},\"max_edge\":{:.6},\"regular_quads\":{},\"degenerate_quads\":{},\"deviation_mean\":{:.6},\"deviation_max\":{:.6},\"field_alignment\":{:.6},\"field_singularities\":{},\"field_creases\":{},\"symmetry_error\":{:.6}}}",
            escape(&input.display().to_string()),
            escape(&output.display().to_string()),
            stats.quads,
            stats.verts,
            stats.resolution,
            stats.voxel_size,
            started.elapsed().as_secs_f32(),
            stats.boundary_edges,
            stats.nonmanifold_edges,
            stats.volume,
            stats.mean_edge,
            stats.max_edge,
            stats.regular_quads,
            stats.degenerate_quads,
            stats.deviation_mean,
            stats.deviation_max,
            stats.field_alignment,
            stats.field_singularities,
            stats.field_creases,
            stats.symmetry_error
        );
        return;
    }

    if cli.ai_prompt.is_some() {
        return;
    }

    println!("input:      {}", input.display());
    println!("output:     {}", output.display());
    println!("quads:      {}", stats.quads);
    println!("vertices:   {}", stats.verts);
    println!("grid:       {}^3", stats.resolution);
    println!("voxel:      {:.6}", stats.voxel_size);
    println!("time:       {:.3} s", started.elapsed().as_secs_f32());
    println!(
        "topology:   {} boundary edges, {} non-manifold edges",
        stats.boundary_edges, stats.nonmanifold_edges
    );
    println!("volume:     {:.6}", stats.volume);
    println!(
        "edges:      mean {:.6}, max {:.6}",
        stats.mean_edge, stats.max_edge
    );
    println!(
        "regularity: {} of {} quads, {} degenerate",
        stats.regular_quads, stats.quads, stats.degenerate_quads
    );
    println!(
        "deviation:  mean {:.6}, max {:.6} (band-limited)",
        stats.deviation_mean, stats.deviation_max
    );
    println!(
        "field:      alignment {:.3}, {} singularities, {} crease verts",
        stats.field_alignment, stats.field_singularities, stats.field_creases
    );
    println!("symmetry:   error {:.6}", stats.symmetry_error);
}

fn save_quad_mesh(quad: &remesh::QuadMesh, output: &Path) -> Result<(), String> {
    mesh::save_quad_obj(&quad.positions, &quad.quads, output)
}

fn run_batch(cli: &Cli, dir: &Path) {
    let out_dir = cli
        .out_dir
        .clone()
        .unwrap_or_else(|| dir.join("remesh_out"));
    let log = cli
        .log
        .clone()
        .unwrap_or_else(|| out_dir.join("runs.jsonl"));
    let planner = planner_for(cli);
    let prompt = cli.ai_prompt.as_deref();

    match batch::run(
        dir,
        &out_dir,
        cli.params,
        prompt,
        Some(&planner),
        &log,
        true,
    ) {
        Ok(summary) => {
            if cli.json {
                println!(
                    "{}",
                    json!({
                        "processed": summary.processed,
                        "failed": summary.failed,
                        "quads": summary.quads,
                        "seconds": summary.seconds,
                        "log": summary.log_path.display().to_string(),
                        "output_dir": out_dir.display().to_string(),
                    })
                );
            } else {
                println!(
                    "processed {} file(s), {} failed, {} quads total in {:.2}s",
                    summary.processed, summary.failed, summary.quads, summary.seconds
                );
                println!("output: {}", out_dir.display());
                println!("log:    {}", summary.log_path.display());
            }
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

/// Full asset pipeline: remesh the source, unwrap it, bake high-poly detail
/// onto the cage, then write OBJ + GLB + three PNG maps into one directory.
fn run_pipeline(args: &[String]) {
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let (Some(input), Some(out_dir)) = (positional.first(), positional.get(1)) else {
        eprintln!("usage: remesh-studio --pipeline <in> <out-dir>");
        std::process::exit(2);
    };
    let out_dir = std::path::Path::new(out_dir);
    if let Err(err) = std::fs::create_dir_all(out_dir) {
        eprintln!("{err}");
        std::process::exit(1);
    }

    let high = match import::load(std::path::Path::new(input)) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };
    let quad = match remesh::remesh(&high.positions, &high.tris, &remesh::Params::default()) {
        Ok(quad) => quad,
        Err(err) => {
            eprintln!("remesh failed: {err}");
            std::process::exit(1);
        }
    };
    let mut low = mesh::Mesh::default();
    low.label = quad.stats.quads.to_string();
    low.positions = quad.positions.clone();
    for q in &quad.quads {
        low.tris.push([q[0], q[1], q[2]]);
        low.tris.push([q[0], q[2], q[3]]);
    }
    let unwrapped = match uv::unwrap(&low, uv::Projection::Lscm, 1024) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("unwrap failed: {err}");
            std::process::exit(1);
        }
    };
    let (min, max) = low.bounds();
    let ray_distance = (max - min).length().max(1e-4) * 0.02;
    let maps = bake_maps_for_pipeline(&unwrapped, &high, ray_distance, args);

    let obj_path = out_dir.join("model.obj");
    let glb_path = out_dir.join("model.glb");
    if let Err(err) = uv::save_obj_with_uv(&obj_path, &unwrapped) {
        eprintln!("OBJ export failed: {err}");
        std::process::exit(1);
    }
    if let Err(err) = export::save_glb_with_uv(
        &glb_path,
        &unwrapped.positions,
        &unwrapped.tris,
        &unwrapped.uv,
    ) {
        eprintln!("GLB export failed: {err}");
        std::process::exit(1);
    }
    for (name, texture) in [
        ("albedo", &maps.albedo),
        ("normal", &maps.normal),
        ("ao", &maps.ao),
    ] {
        let path = out_dir.join(format!("{name}.png"));
        if let Err(err) = bake::save_png(texture, &path) {
            eprintln!("PNG export failed: {err}");
            std::process::exit(1);
        }
    }
    println!("pipeline: source       {}", input);
    println!(
        "pipeline: remesh       {} quads, flow {:.3}",
        quad.quads.len(),
        quad.stats.field_alignment
    );
    println!(
        "pipeline: UV           {} charts, distortion {:.3}",
        unwrapped.chart_count, unwrapped.distortion
    );
    println!(
        "pipeline: bake         {}x{} albedo / normal / AO",
        maps.normal.width, maps.normal.height
    );
    println!("pipeline: wrote        {}", out_dir.display());
}

#[cfg(not(target_arch = "wasm32"))]
fn bake_maps_for_pipeline(
    unwrapped: &uv::UvMesh,
    high: &mesh::Mesh,
    ray_distance: f32,
    args: &[String],
) -> bake::BakeMaps {
    if args.iter().any(|a| a == "--gpu") {
        match gpu_bake::gpu_bake_timed(unwrapped, high, 1024, ray_distance) {
            Ok((maps, timings)) => {
                println!(
                    "pipeline: GPU bake {:?} kernel, {:?} setup",
                    timings.compute, timings.setup
                );
                maps
            }
            Err(err) => {
                eprintln!("GPU bake unavailable ({err}); using CPU fallback");
                bake::bake(unwrapped, high, 1024, ray_distance)
            }
        }
    } else {
        bake::bake(unwrapped, high, 1024, ray_distance)
    }
}

#[cfg(target_arch = "wasm32")]
fn bake_maps_for_pipeline(
    unwrapped: &uv::UvMesh,
    high: &mesh::Mesh,
    ray_distance: f32,
    _args: &[String],
) -> bake::BakeMaps {
    bake::bake(unwrapped, high, 1024, ray_distance)
}

fn group_int(value: usize) -> String {
    let raw = value.to_string();
    let mut out = String::new();
    for (index, ch) in raw.chars().enumerate() {
        if index > 0 && (raw.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A/B benchmark: voxel QEF vs cross-field quad extraction on one mesh.
fn run_benchmark(path: &str) {
    let mesh = match import::load(std::path::Path::new(path)) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };
    if mesh.tris.is_empty() {
        eprintln!("Input mesh has no triangles.");
        std::process::exit(1);
    }

    let voxel = match remesh::remesh(&mesh.positions, &mesh.tris, &remesh::Params::default()) {
        Ok(quad) => quad,
        Err(err) => {
            eprintln!("voxel remesh failed: {err}");
            std::process::exit(1);
        }
    };
    let started = remesh_studio::time::Timer::now();
    let (min, max) = mesh.bounds();
    let diagonal = (max - min).length().max(1e-4);
    let spacing = diagonal / remesh::Params::default().target_quads.max(100) as f32 * 2.0;
    let frame = field::FrameField::build(&mesh.positions, &mesh.tris, spacing, 0.5, 16, 6);
    let field_out = frame.extract_field_quads(&mesh.positions, &mesh.tris);
    let field_seconds = started.seconds();

    println!("Benchmark: {path}");
    println!(
        "  input:               {} tris, {} verts",
        group_int(mesh.tri_count()),
        group_int(mesh.vert_count())
    );
    println!(
        "  {:22} {:>9} {:>9} {:>9} {:>9}",
        "algorithm", "quads", "regular", "flow", "seconds"
    );
    println!(
        "  {:22} {:>9} {:>8.0}% {:>9.3} {:>9.3}",
        "Voxel QEF",
        group_int(voxel.stats.quads),
        voxel.stats.regular_quads as f32 * 100.0 / voxel.stats.quads.max(1) as f32,
        voxel.stats.field_alignment,
        voxel.stats.seconds
    );
    println!(
        "  {:22} {:>9} {:>9} {:>9.3} {:>9.3}",
        "Field-aligned",
        group_int(field_out.quads.len()),
        "—",
        field_out.edge_alignment,
        field_seconds
    );
    println!(
        "  field singularities: {}, creases: {}",
        frame.singularities(),
        frame.crease_count()
    );
    println!(
        "  voxel deviation:     mean {:.5}, max {:.5}",
        voxel.stats.deviation_mean, voxel.stats.deviation_max
    );
}

fn run_field_remesh(args: &[String]) {
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let (Some(input), Some(output)) = (positional.first(), positional.get(1)) else {
        eprintln!("usage: remesh-studio --field-remesh <in> <out.obj>");
        std::process::exit(2);
    };
    let mesh = match import::load(std::path::Path::new(input)) {
        Ok(mesh) => mesh,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };
    if mesh.tris.is_empty() {
        eprintln!("Input mesh has no triangles.");
        std::process::exit(1);
    }
    let (min, max) = mesh.bounds();
    let diagonal = (max - min).length().max(1e-4);
    let spacing = diagonal / 40.0;
    let mut frame = if args.iter().any(|a| a == "--multires") {
        field::FrameField::build_multires(&mesh.positions, &mesh.tris, spacing, 0.5, 16, 6, 2)
    } else {
        field::FrameField::build(&mesh.positions, &mesh.tris, spacing, 0.5, 16, 6)
    };
    let removed = frame.reduce_singularities(&mesh.positions, 2);
    if removed > 0 {
        println!("field:      cancelled {removed} singularities");
    }
    let out = frame.extract_field_quads(&mesh.positions, &mesh.tris);
    if let Err(err) = mesh::save_quad_obj(&out.positions, &out.quads, std::path::Path::new(output))
    {
        eprintln!("{err}");
        std::process::exit(1);
    }
    println!("input:      {}", input);
    println!("output:     {}", output);
    println!("quads:      {}", out.quads.len());
    println!("triangles:  {} (not mergeable)", out.tris.len());
    println!("quad ratio: {:.3}", out.quad_ratio);
    println!("flow:       edge alignment {:.3}", out.edge_alignment);
    println!(
        "field:      alignment {:.3}, {} singularities, {} crease verts",
        frame.alignment(),
        frame.singularities(),
        frame.crease_count()
    );
}

fn run_inspect(path: &str) {
    match import::load(Path::new(path)) {
        Ok(mesh) => {
            let facts = agent::facts_for(&mesh);
            let (min, max) = mesh.bounds();
            println!(
                "{}",
                json!({
                    "input": path,
                    "quads_in_source": mesh.quad_count(),
                    "facts": facts,
                    "bounds": {
                        "min": [min.x, min.y, min.z],
                        "max": [max.x, max.y, max.z]
                    }
                })
            );
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

fn run_list(directory: &str) {
    match batch::collect_mesh_files(Path::new(directory)) {
        Ok(files) => {
            let names: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
            println!(
                "{}",
                json!({ "directory": directory, "count": names.len(), "files": names })
            );
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

fn escape(path: &str) -> String {
    path.replace('\\', "\\\\").replace('"', "\\\"")
}
