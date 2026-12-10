// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Export writers: OBJ lives in `mesh`, STL and GLB live here.

use std::path::Path;

use serde_json::json;

use crate::math::{v3, Vec3};

/// Binary STL: 80-byte header, triangle count, then normal + 3 vertices + attr.
pub fn save_stl(path: &Path, positions: &[Vec3], tris: &[[u32; 3]]) -> Result<(), String> {
    let mut out = Vec::with_capacity(84 + tris.len() * 50);
    out.extend_from_slice(&[0u8; 80]);
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());

    for triangle in tris {
        let a = positions[triangle[0] as usize];
        let b = positions[triangle[1] as usize];
        let c = positions[triangle[2] as usize];
        let normal = (b - a).cross(c - a).normalize();
        for value in [normal.x, normal.y, normal.z] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for point in [a, b, c] {
            for value in [point.x, point.y, point.z] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }

    std::fs::write(path, out).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

/// Minimal GLB 2.0: one mesh, POSITION + NORMAL + indices, triangle list.
pub fn save_glb(path: &Path, positions: &[Vec3], tris: &[[u32; 3]]) -> Result<(), String> {
    write_glb(path, positions, tris, None)
}

/// GLB with TEXCOORD_0 so unwrapped UVs survive a round trip.
pub fn save_glb_with_uv(
    path: &Path,
    positions: &[Vec3],
    tris: &[[u32; 3]],
    uv: &[[f32; 2]],
) -> Result<(), String> {
    if uv.len() != positions.len() {
        return Err("UV count must match vertex count.".into());
    }
    write_glb(path, positions, tris, Some(uv))
}

fn write_glb(
    path: &Path,
    positions: &[Vec3],
    tris: &[[u32; 3]],
    uv: Option<&[[f32; 2]]>,
) -> Result<(), String> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for triangle in tris {
        let a = positions[triangle[0] as usize];
        let b = positions[triangle[1] as usize];
        let c = positions[triangle[2] as usize];
        let normal = (b - a).cross(c - a);
        for index in triangle {
            normals[*index as usize] = normals[*index as usize] + normal;
        }
    }

    let mut position_bytes = Vec::with_capacity(positions.len() * 12);
    let mut min = v3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for position in positions {
        min.x = min.x.min(position.x);
        min.y = min.y.min(position.y);
        min.z = min.z.min(position.z);
        max.x = max.x.max(position.x);
        max.y = max.y.max(position.y);
        max.z = max.z.max(position.z);
        for value in [position.x, position.y, position.z] {
            position_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }

    let mut normal_bytes = Vec::with_capacity(normals.len() * 12);
    for normal in &normals {
        let normal = normal.normalize();
        for value in [normal.x, normal.y, normal.z] {
            normal_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }

    let mut index_bytes = Vec::with_capacity(tris.len() * 12);
    for triangle in tris {
        for index in triangle {
            index_bytes.extend_from_slice(&index.to_le_bytes());
        }
    }

    let mut uv_bytes = Vec::new();
    if let Some(uv) = uv {
        for coord in uv {
            uv_bytes.extend_from_slice(&coord[0].to_le_bytes());
            uv_bytes.extend_from_slice(&coord[1].to_le_bytes());
        }
    }

    let position_offset = 0usize;
    let normal_offset = position_bytes.len();
    let index_offset = normal_offset + normal_bytes.len();
    let uv_offset = index_offset + index_bytes.len();
    let mut binary = Vec::with_capacity(uv_offset + uv_bytes.len() + 4);
    binary.extend_from_slice(&position_bytes);
    binary.extend_from_slice(&normal_bytes);
    binary.extend_from_slice(&index_bytes);
    binary.extend_from_slice(&uv_bytes);
    while binary.len() % 4 != 0 {
        binary.push(0);
    }

    let mut document = json!({
        "asset": { "version": "2.0", "generator": "Remesh Studio" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0, "name": "Remeshed" }],
        "meshes": [{
            "name": "Remeshed",
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1 },
                "indices": 2,
                "mode": 4
            }]
        }],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": positions.len(),
                "type": "VEC3",
                "min": [min.x, min.y, min.z],
                "max": [max.x, max.y, max.z]
            },
            {
                "bufferView": 1,
                "componentType": 5126,
                "count": normals.len(),
                "type": "VEC3"
            },
            {
                "bufferView": 2,
                "componentType": 5125,
                "count": tris.len() * 3,
                "type": "SCALAR"
            }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": position_offset, "byteLength": position_bytes.len() },
            { "buffer": 0, "byteOffset": normal_offset, "byteLength": normal_bytes.len() },
            { "buffer": 0, "byteOffset": index_offset, "byteLength": index_bytes.len() }
        ],
        "buffers": [{ "byteLength": binary.len() }]
    });
    if uv.is_some() {
        document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(3);
        document["accessors"].as_array_mut().unwrap().push(json!({
            "bufferView": 3,
            "componentType": 5126,
            "count": positions.len(),
            "type": "VEC2"
        }));
        document["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer": 0,
            "byteOffset": uv_offset,
            "byteLength": uv_bytes.len()
        }));
    }

    let mut json_bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total = 12 + 8 + json_bytes.len() + 8 + binary.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(binary.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&binary);

    std::fs::write(path, out).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn cube() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions = vec![
            v3(-0.5, -0.5, -0.5),
            v3(0.5, -0.5, -0.5),
            v3(0.5, 0.5, -0.5),
            v3(-0.5, 0.5, -0.5),
            v3(-0.5, -0.5, 0.5),
            v3(0.5, -0.5, 0.5),
            v3(0.5, 0.5, 0.5),
            v3(-0.5, 0.5, 0.5),
        ];
        let quads = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [3, 7, 6, 2],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
        ];
        let mut tris = Vec::new();
        for q in quads {
            tris.push([q[0], q[1], q[2]]);
            tris.push([q[0], q[2], q[3]]);
        }
        (positions, tris)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp");
        let _ = std::fs::create_dir_all(&dir);
        dir.join(name)
    }

    #[test]
    fn stl_header_and_size_are_correct() {
        let (positions, tris) = cube();
        let path = scratch("cube.stl");
        save_stl(&path, &positions, &tris).expect("stl");
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(bytes.len(), 84 + tris.len() * 50);
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        assert_eq!(count as usize, tris.len());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn glb_round_trips_through_our_loader() {
        let (positions, tris) = cube();
        let path = scratch("cube_export.glb");
        save_glb(&path, &positions, &tris).expect("glb");
        let loaded = crate::gltf::load(&path).expect("loader");
        assert_eq!(loaded.positions.len(), positions.len());
        assert_eq!(loaded.tris.len(), tris.len());
        let (min, max) = loaded.bounds();
        assert!((min.x + 0.5).abs() < 1e-5, "{min:?}");
        assert!((max.y - 0.5).abs() < 1e-5, "{max:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn glb_round_trips_uv_coordinates() {
        let (positions, tris) = cube();
        let uv: Vec<[f32; 2]> = positions
            .iter()
            .map(|p| [(p.x + 0.5) as f32, (p.y + 0.5) as f32])
            .collect();
        let path = scratch("cube_uv.glb");
        save_glb_with_uv(&path, &positions, &tris, &uv).expect("glb with uv");
        let loaded = crate::gltf::load(&path).expect("loader");
        assert_eq!(loaded.uv.len(), positions.len());
        assert!((loaded.uv[0][0] - 0.0).abs() < 1e-5, "{:?}", loaded.uv[0]);
        assert!((loaded.uv[6][0] - 1.0).abs() < 1e-5, "{:?}", loaded.uv[6]);
        let _ = std::fs::remove_file(&path);
    }
}
