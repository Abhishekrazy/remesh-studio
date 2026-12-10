// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Format dispatch: pick the native parser, or fall back to the Blender bridge.

use std::path::Path;

use crate::blender;
use crate::gltf;
use crate::mesh::Mesh;
use crate::usd;
use crate::zipread;

/// Extensions accepted by `--batch`, `--list` and the MCP tools.
pub const SUPPORTED: &[&str] = &[
    "obj", "glb", "gltf", "usd", "usda", "usdc", "usdz", "fbx", "stl", "ply", "dae", "abc",
];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            let extension = extension.to_ascii_lowercase();
            SUPPORTED.iter().any(|supported| *supported == extension)
        })
        .unwrap_or(false)
}

pub fn load(path: &Path) -> Result<Mesh, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "obj" => Mesh::load_obj(path),
        "glb" | "gltf" => gltf::load(path),
        "usda" => match usd::load(path) {
            Ok(mesh) => Ok(mesh),
            Err(native_error) => bridge(path)
                .map_err(|bridge_error| format!("{native_error} (Blender bridge: {bridge_error})")),
        },
        "usdz" => load_usdz(path),
        "usd" | "usdc" | "fbx" | "stl" | "ply" | "dae" | "abc" => bridge(path),
        other => Err(format!(
            "Unsupported format '.{other}'. Supported: {}",
            SUPPORTED.join(", ")
        )),
    }
}

fn load_usdz(path: &Path) -> Result<Mesh, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;

    match zipread::extract(&bytes, |name| name.to_ascii_lowercase().ends_with(".usda")) {
        Ok(Some((name, data))) => {
            let text = String::from_utf8_lossy(&data).to_string();
            match usd::parse(&text, &name) {
                Ok(mesh) => Ok(mesh),
                Err(native_error) => bridge(path).map_err(|bridge_error| {
                    format!("USDZ contains {name} but parsing failed: {native_error}; Blender bridge: {bridge_error}")
                }),
            }
        }
        Ok(None) => bridge(path),
        Err(zip_error) => bridge(path).map_err(|bridge_error| {
            format!("USDZ zip: {zip_error}; Blender bridge: {bridge_error}")
        }),
    }
}

fn bridge(path: &Path) -> Result<Mesh, String> {
    if blender::available().is_none() {
        return Err(format!(
            "{} needs Blender to convert. Install Blender or set REMESH_BLENDER.",
            path.display()
        ));
    }
    blender::import_via_blender(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn assets() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tools")
            .join("test-assets")
    }

    #[test]
    fn loads_every_native_format() {
        for name in [
            "cube.obj",
            "cube.glb",
            "cube.gltf",
            "cube.usda",
            "cube.usdz",
        ] {
            let mesh = load(&assets().join(name)).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(!mesh.positions.is_empty(), "{name} has no vertices");
            assert!(!mesh.tris.is_empty(), "{name} has no triangles");
        }
    }

    #[test]
    fn rejects_unknown_extensions() {
        let error = load(Path::new("model.xyz")).expect_err("should reject");
        assert!(error.contains("Unsupported format"), "{error}");
    }

    #[test]
    fn recognises_supported_extensions() {
        assert!(is_supported(Path::new("a.GLB")));
        assert!(is_supported(Path::new("a.usdz")));
        assert!(!is_supported(Path::new("a.txt")));
    }
}
