// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! glTF 2.0 / GLB importer: triangle geometry, UVs and base-colour textures.
//!
//! Supported: .glb and .gltf, embedded data-URI buffers, external .bin buffers,
//! node transforms, triangle/strip/fan primitives, multiple meshes and nodes,
//! TEXCOORD_0 and the base-colour texture of the first material.
//! Not supported: Draco/meshopt compression, sparse accessors, animations,
//! normal/metallic-roughness maps, morph targets.

use std::path::Path;

use serde::Deserialize;

use crate::math::{v3, Mat4, Vec3};
use crate::mesh::{Mesh, TextureData};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    scene: Option<usize>,
    scenes: Option<Vec<Scene>>,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    meshes: Vec<MeshDef>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    buffer_views: Vec<BufferView>,
    #[serde(default)]
    buffers: Vec<Buffer>,
    #[serde(default)]
    materials: Vec<Material>,
    #[serde(default)]
    textures: Vec<TextureDef>,
    #[serde(default)]
    images: Vec<ImageDef>,
    extensions_required: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Scene {
    #[serde(default)]
    nodes: Vec<usize>,
}

#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    children: Vec<usize>,
    mesh: Option<usize>,
    matrix: Option<Vec<f32>>,
    translation: Option<Vec<f32>>,
    rotation: Option<Vec<f32>>,
    scale: Option<Vec<f32>>,
}

#[derive(Deserialize)]
struct MeshDef {
    #[serde(default)]
    primitives: Vec<Primitive>,
}

#[derive(Deserialize)]
struct Primitive {
    #[serde(default)]
    attributes: Attributes,
    indices: Option<usize>,
    material: Option<usize>,
    mode: Option<u32>,
}

#[derive(Deserialize, Default)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: Option<usize>,
    #[serde(rename = "TEXCOORD_0")]
    tex_coord: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: Option<usize>,
    byte_offset: Option<usize>,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BufferView {
    buffer: usize,
    byte_offset: Option<usize>,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    uri: Option<String>,
    byte_length: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Material {
    pbr_metallic_roughness: Option<Pbr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pbr {
    base_color_factor: Option<Vec<f32>>,
    base_color_texture: Option<TextureInfo>,
}

#[derive(Deserialize)]
struct TextureInfo {
    index: usize,
}

#[derive(Deserialize)]
struct TextureDef {
    source: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageDef {
    buffer_view: Option<usize>,
    #[allow(dead_code)]
    mime_type: Option<String>,
    #[allow(dead_code)]
    uri: Option<String>,
}

pub fn load(path: &Path) -> Result<Mesh, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    load_impl(&bytes, Some(path), None)
}

/// Web-friendly entry point: parse a .glb/.gltf from bytes with no filesystem.
/// `external` supplies the contents of a single external .bin buffer if needed.
#[allow(dead_code)] // Web entry point (the wasm shell is still pending).
pub fn load_bytes(bytes: &[u8], external: Option<&[u8]>) -> Result<Mesh, String> {
    load_impl(bytes, None, external)
}

fn load_impl(bytes: &[u8], path: Option<&Path>, external: Option<&[u8]>) -> Result<Mesh, String> {
    let (json_text, binary_chunk) = split_container(bytes)?;
    let document: Document =
        serde_json::from_str(&json_text).map_err(|e| format!("glTF JSON: {e}"))?;

    if let Some(required) = &document.extensions_required {
        if required.iter().any(|ext| {
            ext.eq_ignore_ascii_case("KHR_draco_mesh_compression")
                || ext.eq_ignore_ascii_case("EXT_meshopt_compression")
        }) {
            return Err(
                "Compressed glTF (Draco/meshopt) is not supported. Re-export without compression."
                    .to_string(),
            );
        }
    }

    let buffers = load_buffers(&document, path, external, binary_chunk.as_deref())?;

    let roots: Vec<usize> = match &document.scenes {
        Some(scenes) if !scenes.is_empty() => {
            let index = document.scene.unwrap_or(0).min(scenes.len() - 1);
            scenes[index].nodes.clone()
        }
        _ => {
            let mut referenced = vec![false; document.nodes.len()];
            for node in &document.nodes {
                for child in &node.children {
                    if let Some(flag) = referenced.get_mut(*child) {
                        *flag = true;
                    }
                }
            }
            referenced
                .iter()
                .enumerate()
                .filter(|(_, referenced)| !**referenced)
                .map(|(index, _)| index)
                .collect()
        }
    };

    let mut mesh = Mesh {
        label: path
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or("gltf")
            .to_string(),
        ..Default::default()
    };

    for root in roots {
        walk(&document, &buffers, root, Mat4::IDENTITY, &mut mesh, 0)?;
    }

    if mesh.tris.is_empty() {
        return Err("glTF contains no triangle geometry".to_string());
    }
    Ok(mesh)
}

fn split_container(bytes: &[u8]) -> Result<(String, Option<Vec<u8>>), String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
        let mut offset = 12usize;
        let mut json = None;
        let mut binary = None;
        while offset + 8 <= bytes.len() {
            let length = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
            let kind = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
            let start = offset + 8;
            let end = start
                .checked_add(length)
                .ok_or("GLB chunk length overflow")?;
            if end > bytes.len() {
                return Err("Truncated GLB chunk".to_string());
            }
            let chunk = &bytes[start..end];
            match kind {
                0x4E4F_534A => {
                    json = Some(String::from_utf8_lossy(chunk).trim_end().to_string());
                }
                0x004E_4942 => binary = Some(chunk.to_vec()),
                _ => {}
            }
            offset = end;
        }
        let json = json.ok_or("GLB has no JSON chunk")?;
        Ok((json, binary))
    } else {
        let text = String::from_utf8(bytes.to_vec())
            .map_err(|_| "File is neither GLB nor UTF-8 glTF JSON".to_string())?;
        Ok((text, None))
    }
}

fn load_buffers(
    document: &Document,
    path: Option<&Path>,
    external: Option<&[u8]>,
    binary_chunk: Option<&[u8]>,
) -> Result<Vec<Vec<u8>>, String> {
    let base = path
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."));
    let mut buffers = Vec::with_capacity(document.buffers.len());

    for (index, buffer) in document.buffers.iter().enumerate() {
        let data = match buffer.uri.as_deref() {
            None => {
                if index == 0 {
                    binary_chunk
                        .ok_or("glTF buffer 0 has no uri and there is no BIN chunk")?
                        .to_vec()
                } else {
                    return Err(format!("glTF buffer {index} has no uri"));
                }
            }
            Some(uri) if uri.starts_with("data:") => decode_data_uri(uri)?,
            Some(uri) => {
                if let Some(bytes) = external {
                    bytes.to_vec()
                } else {
                    let file = base.join(percent_decode(uri));
                    std::fs::read(&file)
                        .map_err(|e| format!("Cannot read glTF buffer {}: {e}", file.display()))?
                }
            }
        };
        if data.len() < buffer.byte_length {
            return Err(format!(
                "glTF buffer {index} is {} bytes but {} were declared",
                data.len(),
                buffer.byte_length
            ));
        }
        buffers.push(data);
    }
    Ok(buffers)
}

struct AccessorData<'a> {
    bytes: &'a [u8],
    offset: usize,
    stride: usize,
    count: usize,
    component: u32,
    components: usize,
}

fn accessor<'a>(
    document: &Document,
    buffers: &'a [Vec<u8>],
    index: usize,
) -> Result<AccessorData<'a>, String> {
    let accessor = document
        .accessors
        .get(index)
        .ok_or_else(|| format!("glTF accessor {index} missing"))?;
    let view_index = accessor
        .buffer_view
        .ok_or("Sparse accessors are not supported")?;
    let view = document
        .buffer_views
        .get(view_index)
        .ok_or_else(|| format!("glTF bufferView {view_index} missing"))?;
    let buffer = buffers
        .get(view.buffer)
        .ok_or_else(|| format!("glTF buffer {} missing", view.buffer))?;

    let components = match accessor.kind.as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => return Err(format!("Unsupported accessor type {other}")),
    };
    let component_size = match accessor.component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => return Err(format!("Unsupported component type {other}")),
    };
    let element = component_size * components;
    let stride = view.byte_stride.unwrap_or(element);
    let offset = view.byte_offset.unwrap_or(0) + accessor.byte_offset.unwrap_or(0);
    let view_end = view.byte_offset.unwrap_or(0) + view.byte_length;
    if view_end > buffer.len() {
        return Err("glTF bufferView exceeds its buffer".to_string());
    }
    let needed = offset
        .checked_add(stride.saturating_mul(accessor.count.saturating_sub(1)))
        .and_then(|value| value.checked_add(element))
        .ok_or("glTF accessor offset overflow")?;
    if needed > buffer.len() {
        return Err("glTF accessor exceeds its buffer".to_string());
    }

    Ok(AccessorData {
        bytes: buffer,
        offset,
        stride,
        count: accessor.count,
        component: accessor.component_type,
        components,
    })
}

fn read_positions(data: &AccessorData) -> Result<Vec<Vec3>, String> {
    if data.component != 5126 || data.components != 3 {
        return Err("POSITION accessor must be VEC3 float".to_string());
    }
    let mut positions = Vec::with_capacity(data.count);
    for index in 0..data.count {
        let base = data.offset + index * data.stride;
        let x = f32::from_le_bytes(data.bytes[base..base + 4].try_into().unwrap());
        let y = f32::from_le_bytes(data.bytes[base + 4..base + 8].try_into().unwrap());
        let z = f32::from_le_bytes(data.bytes[base + 8..base + 12].try_into().unwrap());
        positions.push(v3(x, y, z));
    }
    Ok(positions)
}

fn read_uvs(data: &AccessorData) -> Result<Vec<[f32; 2]>, String> {
    if data.component != 5126 || data.components != 2 {
        return Err("TEXCOORD_0 must be VEC2 float".to_string());
    }
    let mut uvs = Vec::with_capacity(data.count);
    for index in 0..data.count {
        let base = data.offset + index * data.stride;
        let u = f32::from_le_bytes(data.bytes[base..base + 4].try_into().unwrap());
        let v = f32::from_le_bytes(data.bytes[base + 4..base + 8].try_into().unwrap());
        uvs.push([u, v]);
    }
    Ok(uvs)
}

fn read_indices(data: &AccessorData) -> Result<Vec<u32>, String> {
    if data.components != 1 {
        return Err("Indices accessor must be SCALAR".to_string());
    }
    let mut indices = Vec::with_capacity(data.count);
    for index in 0..data.count {
        let base = data.offset + index * data.stride;
        let value = match data.component {
            5121 => data.bytes[base] as u32,
            5123 => u16::from_le_bytes(data.bytes[base..base + 2].try_into().unwrap()) as u32,
            5125 => u32::from_le_bytes(data.bytes[base..base + 4].try_into().unwrap()),
            other => return Err(format!("Unsupported index component type {other}")),
        };
        indices.push(value);
    }
    Ok(indices)
}

fn walk(
    document: &Document,
    buffers: &[Vec<u8>],
    node_index: usize,
    parent: Mat4,
    mesh: &mut Mesh,
    depth: u32,
) -> Result<(), String> {
    if depth > 64 {
        return Err("glTF node hierarchy is too deep".to_string());
    }
    let node = document
        .nodes
        .get(node_index)
        .ok_or_else(|| format!("glTF node {node_index} missing"))?;

    let local = match &node.matrix {
        Some(matrix) => Mat4::from_slice(matrix),
        None => {
            let translation = node
                .translation
                .as_ref()
                .map(|value| v3(value[0], value[1], value[2]))
                .unwrap_or(Vec3::ZERO);
            let rotation = node
                .rotation
                .as_ref()
                .map(|value| [value[0], value[1], value[2], value[3]])
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let scale = node
                .scale
                .as_ref()
                .map(|value| v3(value[0], value[1], value[2]))
                .unwrap_or(Vec3::ONE);
            Mat4::from_trs(translation, rotation, scale)
        }
    };
    let world = parent.mul(local);

    if let Some(mesh_index) = node.mesh {
        let definition = document
            .meshes
            .get(mesh_index)
            .ok_or_else(|| format!("glTF mesh {mesh_index} missing"))?;
        for primitive in &definition.primitives {
            add_primitive(document, buffers, primitive, world, mesh)?;
        }
    }

    for child in &node.children {
        walk(document, buffers, *child, world, mesh, depth + 1)?;
    }
    Ok(())
}

fn add_primitive(
    document: &Document,
    buffers: &[Vec<u8>],
    primitive: &Primitive,
    world: Mat4,
    mesh: &mut Mesh,
) -> Result<(), String> {
    let position_accessor = primitive
        .attributes
        .position
        .ok_or("glTF primitive has no POSITION attribute")?;
    let positions = read_positions(&accessor(document, buffers, position_accessor)?)?;

    let indices = match primitive.indices {
        Some(index) => read_indices(&accessor(document, buffers, index)?)?,
        None => (0..positions.len() as u32).collect(),
    };

    let triangles: Vec<[u32; 3]> = match primitive.mode.unwrap_or(4) {
        4 => indices
            .chunks_exact(3)
            .map(|chunk| [chunk[0], chunk[1], chunk[2]])
            .collect(),
        5 => strip_to_triangles(&indices),
        6 => fan_to_triangles(&indices),
        _ => Vec::new(),
    };

    if triangles.is_empty() {
        return Ok(());
    }

    let uvs = primitive
        .attributes
        .tex_coord
        .and_then(|index| accessor(document, buffers, index).ok())
        .and_then(|data| read_uvs(&data).ok());

    let base = mesh.positions.len() as u32;
    let count = positions.len();
    for position in positions {
        mesh.positions.push(world.transform_point(position));
        mesh.uv.push([0.0, 0.0]);
    }
    if let Some(uvs) = uvs {
        if uvs.len() == count {
            let start = mesh.uv.len() - count;
            for (offset, uv) in uvs.into_iter().enumerate() {
                mesh.uv[start + offset] = uv;
            }
        }
    }

    for triangle in triangles {
        mesh.tris
            .push([triangle[0] + base, triangle[1] + base, triangle[2] + base]);
    }

    if mesh.texture.is_none() {
        if let Some(material) = primitive
            .material
            .and_then(|index| document.materials.get(index))
        {
            if let Some(pbr) = &material.pbr_metallic_roughness {
                if let Some(factor) = &pbr.base_color_factor {
                    if factor.len() >= 4 && mesh.base_color.is_none() {
                        mesh.base_color = Some([factor[0], factor[1], factor[2], factor[3]]);
                    }
                }
                if let Some(info) = &pbr.base_color_texture {
                    if let Some(texture) = texture_image(document, buffers, info.index) {
                        mesh.texture = Some(texture);
                    }
                }
            }
        }
    }

    Ok(())
}

fn texture_image(
    document: &Document,
    buffers: &[Vec<u8>],
    texture_index: usize,
) -> Option<TextureData> {
    let texture = document.textures.get(texture_index)?;
    let image_index = texture.source?;
    let image = document.images.get(image_index)?;
    let view_index = image.buffer_view?;
    let view = document.buffer_views.get(view_index)?;
    let buffer = buffers.get(view.buffer)?;

    let offset = view.byte_offset.unwrap_or(0);
    let end = (offset + view.byte_length).min(buffer.len());
    if offset >= end {
        return None;
    }
    decode_png(&buffer[offset..end])
}

fn decode_png(bytes: &[u8]) -> Option<TextureData> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    let mut buffer = vec![0u8; size];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());

    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(buffer.len() / 3 * 4);
            for chunk in buffer.chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity(buffer.len() * 4);
            for value in buffer {
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity(buffer.len() / 2 * 4);
            for chunk in buffer.chunks_exact(2) {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            rgba
        }
        png::ColorType::Indexed => return None,
    };

    Some(TextureData {
        width: info.width,
        height: info.height,
        pixels,
    })
}

fn strip_to_triangles(indices: &[u32]) -> Vec<[u32; 3]> {
    indices.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

fn fan_to_triangles(indices: &[u32]) -> Vec<[u32; 3]> {
    indices[1..]
        .windows(2)
        .map(|w| [indices[0], w[0], w[1]])
        .collect()
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let payload = uri
        .split_once(',')
        .map(|(_, payload)| payload)
        .ok_or("Malformed data URI")?;
    if !uri.contains(";base64") {
        return Ok(payload.as_bytes().to_vec());
    }
    base64_decode(payload)
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("Invalid base64 in data URI".to_string()),
        };
        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
        }
    }
    Ok(output)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&input[index + 1..index + 3], 16) {
                output.push(value);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn assets() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tools")
            .join("test-assets")
    }

    #[test]
    fn loads_binary_glb() {
        let mesh = load(&assets().join("cube.glb")).expect("cube.glb");
        assert_eq!(mesh.positions.len(), 8);
        assert_eq!(mesh.tris.len(), 12);
        let (min, max) = mesh.bounds();
        assert!((min.x + 0.5).abs() < 1e-5, "{min:?}");
        assert!((max.z - 0.5).abs() < 1e-5, "{max:?}");
    }

    #[test]
    fn loads_gltf_with_data_uri_buffer() {
        let mesh = load(&assets().join("cube.gltf")).expect("cube.gltf");
        assert_eq!(mesh.positions.len(), 8);
        assert_eq!(mesh.tris.len(), 12);
    }

    #[test]
    fn rejects_missing_files() {
        assert!(load(Path::new("does-not-exist.glb")).is_err());
    }
}
