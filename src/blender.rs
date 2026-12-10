// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Blender bridge: converts formats we cannot parse natively (binary USD,
//! FBX, STL, PLY, DAE, Alembic) through a headless Blender install.
//!
//! Blender is optional. When it is missing the importer returns an actionable
//! error instead of pretending the format works.

use std::path::{Path, PathBuf};
#[cfg(feature = "native")]
use std::process::Command;

use crate::mesh::Mesh;

#[cfg(feature = "native")]
const BRIDGE_SCRIPT: &str = r##"
import sys, os
import bpy

argv = sys.argv[sys.argv.index("--") + 1:]
src, dst = argv[0], argv[1]
ext = os.path.splitext(src)[1].lower()

bpy.ops.wm.read_factory_settings(use_empty=True)

if ext in (".usd", ".usda", ".usdc", ".usdz"):
    bpy.ops.wm.usd_import(filepath=src)
elif ext in (".glb", ".gltf"):
    bpy.ops.import_scene.gltf(filepath=src)
elif ext == ".fbx":
    bpy.ops.import_scene.fbx(filepath=src)
elif ext == ".stl":
    bpy.ops.wm.stl_import(filepath=src)
elif ext == ".ply":
    bpy.ops.wm.ply_import(filepath=src)
elif ext == ".dae":
    bpy.ops.wm.collada_import(filepath=src)
elif ext == ".abc":
    bpy.ops.wm.alembic_import(filepath=src)
elif ext == ".blend":
    bpy.ops.wm.open_mainfile(filepath=src)
else:
    raise SystemExit("unsupported format: " + ext)

deps = bpy.context.evaluated_depsgraph_get()
offset = 0
with open(dst, "w", encoding="utf-8") as handle:
    handle.write("# remesh-studio blender bridge\n")
    for obj in bpy.context.scene.objects:
        if obj.type != "MESH":
            continue
        evaluated = obj.evaluated_get(deps)
        mesh = evaluated.to_mesh()
        matrix = obj.matrix_world
        for vertex in mesh.vertices:
            co = matrix @ vertex.co
            handle.write(f"v {co.x:.6f} {co.y:.6f} {co.z:.6f}\n")
        for polygon in mesh.polygons:
            indices = " ".join(str(index + 1 + offset) for index in polygon.vertices)
            handle.write(f"f {indices}\n")
        offset += len(mesh.vertices)
        evaluated.to_mesh_clear()
"##;

#[cfg(feature = "native")]
pub fn available() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("REMESH_BLENDER") {
        let candidate = PathBuf::from(path);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Ok(path) = std::env::var("PATH") {
        for directory in path.split(';') {
            let candidate = Path::new(directory).join("blender.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let root = Path::new("C:\\Program Files\\Blender Foundation");
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut installs: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.starts_with("Blender"))
                    .unwrap_or(false)
            })
            .collect();
        installs.sort();
        if let Some(latest) = installs.last() {
            let binary = latest.join("blender.exe");
            if binary.is_file() {
                return Some(binary);
            }
        }
    }

    None
}

/// Pick a directory we can actually write scratch files into.
#[cfg(feature = "native")]
fn bridge_workspace() -> PathBuf {
    let candidates = [
        std::env::temp_dir(),
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    ];
    for directory in candidates {
        let probe = directory.join(format!(
            "remesh_bridge_probe_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        if std::fs::write(&probe, b"probe").is_ok() {
            let _ = std::fs::remove_file(&probe);
            return directory;
        }
    }
    PathBuf::from(".")
}

#[cfg(feature = "native")]
pub fn import_via_blender(input: &Path) -> Result<Mesh, String> {
    let blender = available().ok_or_else(|| {
        "This format needs a converter. Install Blender or set REMESH_BLENDER to blender.exe."
            .to_string()
    })?;

    let unique = format!(
        "remesh_bridge_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0)
    );
    let temp = bridge_workspace();
    let script = temp.join(format!("{unique}.py"));
    let output = temp.join(format!("{unique}.obj"));

    std::fs::write(&script, BRIDGE_SCRIPT)
        .map_err(|e| format!("Cannot write bridge script: {e}"))?;

    let result = Command::new(&blender)
        .arg("--background")
        .arg("--factory-startup")
        .arg("--python-exit-code")
        .arg("1")
        .arg("--python")
        .arg(&script)
        .arg("--")
        .arg(input)
        .arg(&output)
        .output();

    let _ = std::fs::remove_file(&script);

    let run = result.map_err(|e| format!("Cannot run Blender: {e}"))?;
    if !run.status.success() || !output.is_file() {
        let _ = std::fs::remove_file(&output);
        let stderr = String::from_utf8_lossy(&run.stderr);
        let tail: String = stderr.lines().rev().take(6).collect::<Vec<_>>().join(" | ");
        return Err(format!(
            "Blender could not import {}: {}",
            input.display(),
            tail.trim()
        ));
    }

    let mesh = Mesh::load_obj(&output);
    let _ = std::fs::remove_file(&output);
    mesh.map(|mut mesh| {
        mesh.label = input
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mesh")
            .to_string();
        mesh
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_availability_without_panicking() {
        if let Some(blender) = available() {
            assert!(blender.is_file());
        }
    }
}

#[cfg(not(feature = "native"))]
pub fn available() -> Option<PathBuf> {
    None
}

#[cfg(not(feature = "native"))]
pub fn import_via_blender(_input: &Path) -> Result<Mesh, String> {
    Err(
        "The Blender bridge is native-only. Use OBJ, GLB, GLTF, USDA or USDZ in the web build."
            .into(),
    )
}
