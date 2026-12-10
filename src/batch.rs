// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Batch processing over a folder of OBJ files, with dataset logging.
//!
//! Every run appends one JSON line to the dataset log. That log is the raw
//! material for later parameter prediction and quality scoring: it records the
//! input facts, the chosen parameters, and the measured result.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::agent::{self, Planner};
use crate::mesh::Mesh;
use crate::remesh::{self, Params, Stats};

pub struct Summary {
    pub processed: usize,
    pub failed: usize,
    pub quads: usize,
    pub seconds: f32,
    pub log_path: PathBuf,
}

pub fn collect_mesh_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && crate::import::is_supported(path))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("No supported mesh files in {}", dir.display()));
    }
    Ok(files)
}

pub fn run(
    input_dir: &Path,
    output_dir: &Path,
    params: Params,
    prompt: Option<&str>,
    planner: Option<&Planner>,
    log_path: &Path,
    verbose: bool,
) -> Result<Summary, String> {
    let started = std::time::Instant::now();
    let files = collect_mesh_files(input_dir)?;
    fs::create_dir_all(output_dir)
        .map_err(|e| format!("Cannot create {}: {e}", output_dir.display()))?;
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    }

    let mut summary = Summary {
        processed: 0,
        failed: 0,
        quads: 0,
        seconds: 0.0,
        log_path: log_path.to_path_buf(),
    };

    for file in files {
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("mesh")
            .to_string();
        let output = output_dir.join(format!("{stem}_quad.obj"));

        let mesh = match crate::import::load(&file) {
            Ok(mesh) => mesh,
            Err(err) => {
                summary.failed += 1;
                append_record(
                    log_path,
                    &file,
                    &output,
                    "load-failed",
                    None,
                    &params,
                    Some(&err),
                );
                eprintln!("{}: {err}", file.display());
                continue;
            }
        };

        let result = match prompt {
            Some(request) => {
                let heuristic;
                let planner_ref = match planner {
                    Some(planner) => planner,
                    None => {
                        heuristic = Planner::Heuristic;
                        &heuristic
                    }
                };
                agent::run(&mesh, request, planner_ref, 3, |_| {}).map(|(quad, _)| quad)
            }
            None => remesh::remesh(&mesh.positions, &mesh.tris, &params),
        };

        match result {
            Ok(quad) => {
                let stats = quad.stats.clone();
                let mut out = Mesh {
                    label: format!("{stem}_quad"),
                    positions: quad.positions,
                    tris: Vec::new(),
                    quad_faces: quad.quads,
                    ..Default::default()
                };
                for q in &out.quad_faces {
                    out.tris.push([q[0], q[1], q[2]]);
                    out.tris.push([q[0], q[2], q[3]]);
                }
                match out.save_obj(&output) {
                    Ok(()) => {
                        summary.processed += 1;
                        summary.quads += stats.quads;
                        append_record(log_path, &file, &output, "ok", Some(&stats), &params, None);
                        if verbose {
                            println!(
                                "{}: {} quads, {} boundary, {:.2}s",
                                file.display(),
                                stats.quads,
                                stats.boundary_edges,
                                stats.seconds
                            );
                        }
                    }
                    Err(err) => {
                        summary.failed += 1;
                        append_record(
                            log_path,
                            &file,
                            &output,
                            "write-failed",
                            None,
                            &params,
                            Some(&err),
                        );
                        eprintln!("{err}");
                    }
                }
            }
            Err(err) => {
                summary.failed += 1;
                append_record(
                    log_path,
                    &file,
                    &output,
                    "remesh-failed",
                    None,
                    &params,
                    Some(&err),
                );
                eprintln!("{}: {err}", file.display());
            }
        }
    }

    summary.seconds = started.elapsed().as_secs_f32();
    Ok(summary)
}

/// Append one record. Failures to log must never fail the remesh itself.
pub fn append_record(
    log_path: &Path,
    input: &Path,
    output: &Path,
    status: &str,
    stats: Option<&Stats>,
    params: &Params,
    error: Option<&str>,
) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let record = json!({
        "timestamp": timestamp,
        "input": input.display().to_string(),
        "output": output.display().to_string(),
        "status": status,
        "error": error,
        "params": {
            "target_quads": params.target_quads,
            "resolution": params.resolution,
            "smooth_iterations": params.smooth_iterations,
        },
        "stats": stats,
    });

    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "{record}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn collects_only_supported_meshes() {
        let dir = scratch("obj_listing");
        let _ = fs::write(dir.join("a.obj"), "v 0 0 0\n");
        let _ = fs::write(dir.join("b.glb"), "not really");
        let _ = fs::write(dir.join("c.txt"), "nope");
        let files = collect_mesh_files(&dir).expect("files");
        assert!(files.iter().any(|p| p.ends_with("a.obj")));
        assert!(files.iter().any(|p| p.ends_with("b.glb")));
        assert!(!files.iter().any(|p| p.ends_with("c.txt")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appends_jsonl_records() {
        let dir = scratch("jsonl");
        let log = dir.join("runs.jsonl");
        append_record(
            &log,
            Path::new("in.obj"),
            Path::new("out.obj"),
            "ok",
            None,
            &Params::default(),
            None,
        );
        append_record(
            &log,
            Path::new("in2.obj"),
            Path::new("out2.obj"),
            "remesh-failed",
            None,
            &Params::default(),
            Some("boom"),
        );
        let text = fs::read_to_string(&log).expect("log");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        for line in lines {
            let value: serde_json::Value = serde_json::from_str(line).expect("valid json");
            assert!(value["timestamp"].as_u64().unwrap_or(0) > 0);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
