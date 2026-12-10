// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Minimal USD ASCII (.usda) importer: static polygon meshes only.
//!
//! Finds every `def Mesh` block and reads `points`, `faceVertexCounts` and
//! `faceVertexIndices`. Ignores hierarchy, transforms, materials and
//! subdivision. Binary .usdc and full USD composition are handled by the
//! Blender bridge instead.

use std::path::Path;

use crate::math::v3;
use crate::mesh::Mesh;

pub fn load(path: &Path) -> Result<Mesh, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let label = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("usd");
    parse(&text, label)
}

pub fn parse(text: &str, label: &str) -> Result<Mesh, String> {
    let cleaned = strip_comments(text);
    let mut mesh = Mesh {
        label: label.to_string(),
        positions: Vec::new(),
        tris: Vec::new(),
        quad_faces: Vec::new(),
        ..Default::default()
    };
    let mut blocks = 0;

    for chunk in mesh_blocks(&cleaned) {
        let Some(points_body) = array_body(chunk, "points") else {
            continue;
        };
        let values = numbers(points_body);
        if values.len() < 9 {
            continue;
        }

        let base = mesh.positions.len() as u32;
        for triple in values.chunks_exact(3) {
            mesh.positions
                .push(v3(triple[0] as f32, triple[1] as f32, triple[2] as f32));
        }

        let counts = array_body(chunk, "faceVertexCounts").map(numbers);
        let indices = array_body(chunk, "faceVertexIndices").map(numbers);

        if let (Some(counts), Some(indices)) = (counts, indices) {
            let mut cursor = 0usize;
            for count in counts.iter().map(|value| *value as usize) {
                if count < 3 || cursor + count > indices.len() {
                    break;
                }
                let face: Vec<u32> = indices[cursor..cursor + count]
                    .iter()
                    .map(|value| *value as u32)
                    .collect();
                if count == 4 {
                    mesh.quad_faces.push([
                        face[0] + base,
                        face[1] + base,
                        face[2] + base,
                        face[3] + base,
                    ]);
                }
                for k in 1..count - 1 {
                    mesh.tris
                        .push([face[0] + base, face[k] + base, face[k + 1] + base]);
                }
                cursor += count;
            }
        }

        blocks += 1;
    }

    if blocks == 0 {
        return Err("No `def Mesh` primitives found in the USD file".to_string());
    }
    if mesh.tris.is_empty() {
        return Err(
            "USD meshes were found but none had polygon topology (points/faceVertexIndices)"
                .to_string(),
        );
    }
    Ok(mesh)
}

fn strip_comments(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for line in text.lines() {
        let cut = line.find('#').unwrap_or(line.len());
        output.push_str(&line[..cut]);
        output.push('\n');
    }
    output
}

/// Every `def Mesh` block, up to the next top-level `def`.
fn mesh_blocks(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut search_from = 0;
    while let Some(found) = text[search_from..].find("def Mesh") {
        let start = search_from + found;
        let after = start + "def Mesh".len();
        let end = text[after..]
            .find("\ndef ")
            .map(|offset| after + offset)
            .unwrap_or(text.len());
        blocks.push(&text[start..end]);
        search_from = end.max(after);
    }
    blocks
}

fn array_body<'a>(chunk: &'a str, key: &str) -> Option<&'a str> {
    let start = chunk.find(key)?;
    let open = chunk[start..].find('[')? + start;
    let close = chunk[open..].find(']')? + open;
    Some(&chunk[open + 1..close])
}

fn numbers(text: &str) -> Vec<f64> {
    let bytes = text.as_bytes();
    let mut values = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let starts_number = byte.is_ascii_digit()
            || (byte == b'-' || byte == b'+' || byte == b'.')
                && bytes
                    .get(index + 1)
                    .map(|next| next.is_ascii_digit() || *next == b'.')
                    .unwrap_or(false);
        if !starts_number {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < bytes.len() {
            let current = bytes[index];
            let allowed = current.is_ascii_digit()
                || current == b'.'
                || current == b'e'
                || current == b'E'
                || current == b'-'
                || current == b'+';
            if allowed {
                index += 1;
            } else {
                break;
            }
        }
        if let Ok(value) = text[start..index].parse::<f64>() {
            values.push(value);
        }
    }
    values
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
    fn loads_usda_cube() {
        let mesh = load(&assets().join("cube.usda")).expect("cube.usda");
        assert_eq!(mesh.positions.len(), 8);
        assert_eq!(mesh.quad_faces.len(), 6);
        assert_eq!(mesh.tris.len(), 12);
    }

    #[test]
    fn parses_inline_usda() {
        let text = r#"
#usda 1.0
def Mesh "Tri"
{
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
}
"#;
        let mesh = parse(text, "inline").expect("inline usda");
        assert_eq!(mesh.positions.len(), 3);
        assert_eq!(mesh.tris.len(), 1);
    }

    #[test]
    fn rejects_files_without_meshes() {
        assert!(parse("#usda 1.0\ndef Xform \"Empty\"\n{\n}\n", "empty").is_err());
    }
}
