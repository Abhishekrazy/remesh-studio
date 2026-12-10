// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! OBJ loading/saving and mesh bookkeeping.

use std::path::Path;

use crate::math::{v3, Vec3};

#[derive(Default, Debug, Clone)]
pub struct Mesh {
    pub label: String,
    pub positions: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    /// Faces with exactly four corners (kept for export and statistics).
    pub quad_faces: Vec<[u32; 4]>,
    /// Per-vertex texture coordinates, aligned with `positions` (empty if none).
    pub uv: Vec<[f32; 2]>,
    /// Base colour texture decoded from the source file, if any.
    pub texture: Option<TextureData>,
    /// Base colour factor from the source material, if any.
    pub base_color: Option<[f32; 4]>,
}

#[derive(Clone, Debug)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major.
    pub pixels: Vec<u8>,
}

impl Mesh {
    pub fn tri_count(&self) -> usize {
        self.tris.len()
    }

    pub fn vert_count(&self) -> usize {
        self.positions.len()
    }

    pub fn quad_count(&self) -> usize {
        self.quad_faces.len()
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut min = v3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for p in &self.positions {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            min.z = min.z.min(p.z);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
            max.z = max.z.max(p.z);
        }
        if !min.x.is_finite() {
            (Vec3::ZERO, Vec3::ZERO)
        } else {
            (min, max)
        }
    }

    pub fn load_obj(path: &Path) -> Result<Mesh, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("mesh");
        Mesh::parse_obj(&text, label)
    }

    /// Web-friendly OBJ parsing from bytes + a logical filename.
    #[allow(dead_code)] // Web entry point (the wasm shell is still pending).
    pub fn from_obj_bytes(bytes: &[u8], name: &str) -> Result<Mesh, String> {
        let text = std::str::from_utf8(bytes).map_err(|e| format!("OBJ is not UTF-8: {e}"))?;
        Mesh::parse_obj(text, name)
    }

    pub fn parse_obj(text: &str, label: &str) -> Result<Mesh, String> {
        let mut mesh = Mesh {
            label: label.to_string(),
            ..Default::default()
        };

        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut tokens = line.split_whitespace();
            match tokens.next() {
                Some("v") => {
                    let x = parse_f32(tokens.next(), lineno)?;
                    let y = parse_f32(tokens.next(), lineno)?;
                    let z = parse_f32(tokens.next(), lineno)?;
                    mesh.positions.push(v3(x, y, z));
                }
                Some("f") => {
                    let mut idx: Vec<u32> = Vec::new();
                    for tok in tokens {
                        // v, v/vt, v//vn, v/vt/vn
                        let head = tok.split('/').next().unwrap_or("");
                        let i: i64 = head
                            .parse()
                            .map_err(|_| format!("line {}: bad face index '{tok}'", lineno + 1))?;
                        let n = mesh.positions.len() as i64;
                        let resolved = if i < 0 { n + i } else { i - 1 };
                        if resolved < 0 || resolved >= n {
                            return Err(format!(
                                "line {}: face index {i} out of range (0..{n})",
                                lineno + 1
                            ));
                        }
                        idx.push(resolved as u32);
                    }
                    if idx.len() < 3 {
                        continue;
                    }
                    if idx.len() == 4 {
                        mesh.quad_faces.push([idx[0], idx[1], idx[2], idx[3]]);
                    }
                    for k in 1..idx.len() - 1 {
                        mesh.tris.push([idx[0], idx[k], idx[k + 1]]);
                    }
                }
                _ => {}
            }
        }

        if mesh.positions.is_empty() || mesh.tris.is_empty() {
            return Err(format!("{label} contains no usable geometry"));
        }
        Ok(mesh)
    }

    /// Write quads when present, otherwise the triangulation.
    pub fn save_obj(&self, path: &Path) -> Result<(), String> {
        let mut out = String::with_capacity(self.positions.len() * 32);
        out.push_str("# Remesh Studio\n");
        for p in &self.positions {
            out.push_str(&format!("v {:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
        }
        if self.quad_faces.is_empty() {
            for t in &self.tris {
                out.push_str(&format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1));
            }
        } else {
            for q in &self.quad_faces {
                out.push_str(&format!(
                    "f {} {} {} {}\n",
                    q[0] + 1,
                    q[1] + 1,
                    q[2] + 1,
                    q[3] + 1
                ));
            }
        }
        std::fs::write(path, out).map_err(|e| format!("Cannot write {}: {e}", path.display()))
    }
}

/// Write a quad mesh as OBJ (one `f` line per quad).
pub fn save_quad_obj(positions: &[Vec3], quads: &[[u32; 4]], path: &Path) -> Result<(), String> {
    let mut out = String::with_capacity(positions.len() * 32 + quads.len() * 16);
    out.push_str("# Remesh Studio\n");
    for p in positions {
        out.push_str(&format!("v {:.6} {:.6} {:.6}\n", p.x, p.y, p.z));
    }
    for q in quads {
        out.push_str(&format!(
            "f {} {} {} {}\n",
            q[0] + 1,
            q[1] + 1,
            q[2] + 1,
            q[3] + 1
        ));
    }
    std::fs::write(path, out).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

fn parse_f32(tok: Option<&str>, lineno: usize) -> Result<f32, String> {
    tok.and_then(|s| s.parse::<f32>().ok())
        .ok_or_else(|| format!("line {}: expected a number", lineno + 1))
}
