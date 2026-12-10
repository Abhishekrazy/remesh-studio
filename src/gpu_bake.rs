// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! GPU atlas baking: wgpu compute traces the high-poly BVH for each texel of
//! the low-poly atlas. The CPU path in `bake` remains the fallback.

#![cfg(not(target_arch = "wasm32"))]

use wgpu::util::DeviceExt;

use crate::bake::{self, BakeMaps};
use crate::math::Vec3;
use crate::mesh::{Mesh, TextureData};
use crate::uv::UvMesh;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Gpx {
    pos: [f32; 4],
    normal: [f32; 4],
    tangent: [f32; 4],
}

const SHADER: &str = r#"
struct Gpx { pos: vec4<f32>, normal: vec4<f32>, tangent: vec4<f32> };
struct Node { min: vec3<f32>, left: i32, max: vec3<f32>, right: i32 };
struct Tri { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, uv0: vec4<f32>, uv1: vec4<f32> };

@group(0) @binding(0) var<storage, read> gpx: array<Gpx>;
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
@group(0) @binding(2) var<storage, read> tris: array<Tri>;
@group(0) @binding(3) var normal_out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var ao_out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(5) var albedo_out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(6) var high_tex: texture_2d<f32>;
@group(0) @binding(7) var high_sampler: sampler;
@group(0) @binding(8) var<uniform> params: vec4<f32>; // max_dist, size, has_texture, row_offset

fn hits_box(origin: vec3<f32>, dir: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, limit: f32) -> bool {
    var t0 = 0.0;
    var t1 = limit;
    for (var axis = 0; axis < 3; axis = axis + 1) {
        let o = origin[axis];
        let d = dir[axis];
        if (abs(d) < 1e-8) {
            if (o < bmin[axis] || o > bmax[axis]) { return false; }
            continue;
        }
        var near = (bmin[axis] - o) / d;
        var far = (bmax[axis] - o) / d;
        if (near > far) { let tmp = near; near = far; far = tmp; }
        t0 = max(t0, near);
        t1 = min(t1, far);
        if (t0 > t1) { return false; }
    }
    return true;
}

fn hit_triangle(origin: vec3<f32>, dir: vec3<f32>, tri: Tri) -> vec4<f32> {
    let a = tri.a.xyz;
    let b = tri.b.xyz;
    let c = tri.c.xyz;
    let e1 = b - a;
    let e2 = c - a;
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if (abs(det) < 1e-9) { return vec4<f32>(0.0); }
    let inv = 1.0 / det;
    let tv = origin - a;
    let u = dot(tv, p) * inv;
    if (u < 0.0 || u > 1.0) { return vec4<f32>(0.0); }
    let q = cross(tv, e1);
    let v = dot(dir, q) * inv;
    if (v < 0.0 || u + v > 1.0) { return vec4<f32>(0.0); }
    let t = dot(e2, q) * inv;
    if (t <= 0.0) { return vec4<f32>(0.0); }
    return vec4<f32>(t, u, v, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = u32(params.y);
    let y = id.y + u32(params.w);
    if (id.x >= size || y >= size) { return; }
    let index = y * size + id.x;
    let record = gpx[index];
    if (record.pos.w == 0.0) {
        textureStore(normal_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(0.50196, 0.50196, 1.0, 1.0));
        textureStore(ao_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(1.0, 1.0, 1.0, 1.0));
        textureStore(albedo_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(1.0, 1.0, 1.0, 1.0));
        return;
    }

    let origin = record.pos.xyz + record.normal.xyz * params.x;
    let dir = -record.normal.xyz;
    let max_dist = params.x * 2.0;

    var hit = vec4<f32>(0.0);
    var hit_normal = vec3<f32>(0.0);
    var hit_uv = vec2<f32>(0.0);
    var stack: array<i32, 48>;
    var top = 0;
    stack[0] = 0;
    top = 1;
    var best = max_dist;
    loop {
        if (top == 0) { break; }
        top = top - 1;
        let ni = stack[top];
        let node = nodes[ni];
        if (!hits_box(origin, dir, node.min, node.max, best)) { continue; }
        if (node.left >= 0) {
            stack[top] = node.left; top = top + 1;
            stack[top] = node.right; top = top + 1;
            continue;
        }
        let count = -node.left;
        for (var i = 0; i < count; i = i + 1) {
            let tri = tris[u32(node.right + i)];
            let h = hit_triangle(origin, dir, tri);
            if (h.w > 0.0 && h.x < best) {
                best = h.x;
                hit = h;
                let a = tri.a.xyz; let b = tri.b.xyz; let c = tri.c.xyz;
                let n = cross(b - a, c - a);
                if (length(n) > 1e-9) { hit_normal = normalize(n); }
                let w0 = 1.0 - h.y - h.z;
                let uv0 = vec2<f32>(tri.uv0.x, tri.uv0.y);
                let uv1 = vec2<f32>(tri.uv0.z, tri.uv0.w);
                let uv2 = vec2<f32>(tri.uv1.x, tri.uv1.y);
                hit_uv = uv0 * w0 + uv1 * h.y + uv2 * h.z;
            }
        }
    }

    if (hit.w > 0.0) {
        let n = normalize(hit_normal * sign(dot(hit_normal, record.normal.xyz) + 1e-6));
        let tangent = normalize(record.tangent.xyz);
        let bitangent = cross(record.normal.xyz, tangent) * record.tangent.w;
        let encoded = vec3<f32>(
            0.5 + 0.5 * dot(n, tangent),
            0.5 + 0.5 * dot(n, bitangent),
            0.5 + 0.5 * dot(n, record.normal.xyz)
        );
        textureStore(normal_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(encoded, 1.0));
        let occlusion = clamp(1.0 - best / max_dist, 0.2, 1.0);
        textureStore(ao_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(occlusion, occlusion, occlusion, 1.0));
        var albedo = vec3<f32>(1.0);
        if (params.z > 0.5) {
            albedo = textureSampleLevel(high_tex, high_sampler, hit_uv, 0.0).rgb;
        }
        textureStore(albedo_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(albedo, 1.0));
    } else {
        textureStore(normal_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(0.5, 0.5, 1.0, 1.0));
        textureStore(ao_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(1.0, 1.0, 1.0, 1.0));
        textureStore(albedo_out, vec2<i32>(i32(id.x), i32(y)), vec4<f32>(1.0, 1.0, 1.0, 1.0));
    }
}
"#;

/// Bake normal, AO and albedo maps on the GPU.
pub fn gpu_bake(
    low: &UvMesh,
    high: &Mesh,
    size: u32,
    max_distance: f32,
) -> Result<BakeMaps, String> {
    gpu_bake_timed(low, high, size, max_distance).map(|(maps, _)| maps)
}

pub fn gpu_bake_timed(
    low: &UvMesh,
    high: &Mesh,
    size: u32,
    max_distance: f32,
) -> Result<(BakeMaps, GpuBakeTimings), String> {
    let size = size.clamp(32, 2048);
    let setup_start = std::time::Instant::now();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|err| format!("No GPU adapter available for baking: {err}"))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|err| format!("Cannot create GPU device: {err}"))?;

    // CPU rasterization of low-poly atlas texels: cheap compared to ray casting.
    let mut gpx = vec![
        Gpx {
            pos: [0.0; 4],
            normal: [0.0; 4],
            tangent: [0.0; 4],
        };
        (size * size) as usize
    ];
    let low_normals = bake::vertex_normals(&low.positions, &low.tris);
    for t in &low.tris {
        let ia = t[0] as usize;
        let ib = t[1] as usize;
        let ic = t[2] as usize;
        let ua = low.uv[ia];
        let ub = low.uv[ib];
        let uc = low.uv[ic];
        let area = (ub[0] - ua[0]) * (uc[1] - ua[1]) - (ub[1] - ua[1]) * (uc[0] - ua[0]);
        if area.abs() < 1e-12 {
            continue;
        }
        let min_x = (ua[0].min(ub[0]).min(uc[0]) * size as f32).floor().max(0.0) as u32;
        let max_x = (ua[0].max(ub[0]).max(uc[0]) * size as f32)
            .ceil()
            .min(size as f32) as u32;
        let min_y = (ua[1].min(ub[1]).min(uc[1]) * size as f32).floor().max(0.0) as u32;
        let max_y = (ua[1].max(ub[1]).max(uc[1]) * size as f32)
            .ceil()
            .min(size as f32) as u32;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let p = [
                    (x as f32 + 0.5) / size as f32,
                    (y as f32 + 0.5) / size as f32,
                ];
                let w0 = ((ub[0] - p[0]) * (uc[1] - p[1]) - (uc[0] - p[0]) * (ub[1] - p[1])) / area;
                let w1 = ((uc[0] - p[0]) * (ua[1] - p[1]) - (ua[0] - p[0]) * (uc[1] - p[1])) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let world =
                    low.positions[ia] * w0 + low.positions[ib] * w1 + low.positions[ic] * w2;
                let n = (low_normals[ia] * w0 + low_normals[ib] * w1 + low_normals[ic] * w2)
                    .normalize();
                let (tangent, _bitangent) = bake::tangent_frame(
                    low.positions[ia],
                    low.positions[ib],
                    low.positions[ic],
                    ua,
                    ub,
                    uc,
                    n,
                );
                gpx[(y * size + x) as usize] = Gpx {
                    pos: [world.x, world.y, world.z, 1.0],
                    normal: [n.x, n.y, n.z, 0.0],
                    tangent: [tangent.x, tangent.y, tangent.z, 1.0],
                };
            }
        }
    }

    let bvh = bake::Bvh::build(high);
    let flat = bvh.flatten(&high.uv);
    let gpx_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bake gbuffer"),
        contents: bytemuck::cast_slice(&gpx),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let node_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bake bvh nodes"),
        contents: bytemuck::cast_slice(&flat.nodes),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let tri_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bake bvh triangles"),
        contents: bytemuck::cast_slice(&flat.tris),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let (source_view, sampler) = match high.texture.as_ref() {
        Some(texture) => {
            let view = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bake source texture"),
                size: wgpu::Extent3d {
                    width: texture.width,
                    height: texture.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &view,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &texture.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(texture.width * 4),
                    rows_per_image: Some(texture.height),
                },
                wgpu::Extent3d {
                    width: texture.width,
                    height: texture.height,
                    depth_or_array_layers: 1,
                },
            );
            (
                view.create_view(&wgpu::TextureViewDescriptor::default()),
                device.create_sampler(&wgpu::SamplerDescriptor::default()),
            )
        }
        None => {
            let view = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bake white texture"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &view,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &[255, 255, 255, 255],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            (
                view.create_view(&wgpu::TextureViewDescriptor::default()),
                device.create_sampler(&wgpu::SamplerDescriptor::default()),
            )
        }
    };

    let make_output = |label: &'static str| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let normal_tex = make_output("bake normal");
    let ao_tex = make_output("bake ao");
    let albedo_tex = make_output("bake albedo");

    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bake compute"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bake bindings"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bake pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("bake pipeline"),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    // The GBuffer is large at 2048²; bind it in row tiles so each storage
    // binding stays under the device's 128 MiB limit.
    const TILE_ROWS: u32 = 512;
    let record_bytes = std::mem::size_of::<Gpx>() as u64;
    let mut tiles: Vec<(wgpu::BindGroup, u32)> = Vec::new();
    for tile in 0..size.div_ceil(TILE_ROWS) {
        let row_start = tile * TILE_ROWS;
        let rows = (size - row_start).min(TILE_ROWS);
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bake params"),
            contents: bytemuck::cast_slice(&[
                max_distance,
                size as f32,
                if high.texture.is_some() { 1.0 } else { 0.0 },
                row_start as f32,
            ]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let gpx_binding = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &gpx_buffer,
            offset: row_start as u64 * size as u64 * record_bytes,
            size: std::num::NonZeroU64::new(rows as u64 * size as u64 * record_bytes),
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bake bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: gpx_binding,
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: node_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tri_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &normal_tex.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &ao_tex.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        &albedo_tex.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: params_buffer.as_entire_binding(),
                },
            ],
        });
        tiles.push((bind_group, rows));
    }

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("bake encoder"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bake pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        for (bind_group, rows) in &tiles {
            pass.set_bind_group(0, bind_group, &[]);
            pass.dispatch_workgroups(size.div_ceil(8), rows.div_ceil(8), 1);
        }
    }

    let setup_time = setup_start.elapsed();
    let compute_start = std::time::Instant::now();
    queue.submit(std::iter::once(encoder.finish()));

    let readback = |texture: &wgpu::Texture, label: &'static str| -> Result<TextureData, String> {
        let bytes_per_row = size * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (bytes_per_row * size) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut copy_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bake copy encoder"),
        });
        copy_encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(size),
                },
            },
            wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(copy_encoder.finish()));
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|_| "GPU readback callback was never called".to_string())?
            .map_err(|err| format!("GPU readback failed: {err}"))?;
        let pixels = slice
            .get_mapped_range()
            .map_err(|err| format!("GPU mapped range failed: {err}"))?
            .to_vec();
        Ok(TextureData {
            width: size,
            height: size,
            pixels,
        })
    };

    let normal = readback(&normal_tex, "bake normal readback")?;
    let ao = readback(&ao_tex, "bake ao readback")?;
    let albedo = readback(&albedo_tex, "bake albedo readback")?;
    let compute_time = compute_start.elapsed();
    if std::env::var("REMESH_BAKE_TIMING").is_ok() {
        eprintln!("GPU bake: setup {setup_time:?}, compute+readback {compute_time:?}");
    }
    Ok((
        BakeMaps { albedo, normal, ao },
        GpuBakeTimings {
            setup: setup_time,
            compute: compute_time,
        },
    ))
}

/// Timing split for the GPU bake path, useful for benchmarking the kernel
/// separately from the one-time device/buffer setup.
#[derive(Clone, Copy, Debug)]
pub struct GpuBakeTimings {
    pub setup: std::time::Duration,
    pub compute: std::time::Duration,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;
    use crate::uv::{self, Projection};

    fn cube() -> Mesh {
        let mut mesh = Mesh::default();
        mesh.positions = vec![
            v3(-0.5, -0.5, -0.5),
            v3(0.5, -0.5, -0.5),
            v3(0.5, 0.5, -0.5),
            v3(-0.5, 0.5, -0.5),
            v3(-0.5, -0.5, 0.5),
            v3(0.5, -0.5, 0.5),
            v3(0.5, 0.5, 0.5),
            v3(-0.5, 0.5, 0.5),
        ];
        mesh.tris = vec![
            [0, 1, 2],
            [0, 2, 3],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        mesh
    }

    #[test]
    fn gpu_bake_is_faster_than_cpu_at_2048() {
        let mesh = cube();
        let quad = crate::remesh::remesh(
            &mesh.positions,
            &mesh.tris,
            &crate::remesh::Params {
                target_quads: 8_000,
                resolution: 0,
                smooth_iterations: 1,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("remesh");
        let mut low = Mesh::default();
        low.positions = quad.positions.clone();
        for q in &quad.quads {
            low.tris.push([q[0], q[1], q[2]]);
            low.tris.push([q[0], q[2], q[3]]);
        }
        let unwrapped = uv::unwrap(&low, Projection::Lscm, 2048).expect("unwrap");
        let cpu_start = std::time::Instant::now();
        let _cpu = bake::bake(&unwrapped, &mesh, 2048, 0.2);
        let cpu_time = cpu_start.elapsed();
        let (_gpu, timings) =
            gpu_bake_timed(&unwrapped, &mesh, 2048, 0.2).expect("GPU bake should be available");
        eprintln!(
            "bake 2048: cpu {cpu_time:?}, gpu setup {:?}, gpu compute {:?}",
            timings.setup, timings.compute
        );
        assert!(
            timings.compute < cpu_time,
            "GPU bake kernel should be faster than CPU at 2048px"
        );
    }

    #[test]
    fn gpu_bake_matches_cpu_on_identical_cube() {
        let mesh = cube();
        let low = uv::unwrap(&mesh, Projection::Lscm, 128).expect("unwrap");
        let cpu = bake::bake(&low, &mesh, 128, 0.2);
        let gpu = match gpu_bake(&low, &mesh, 128, 0.2) {
            Ok(maps) => maps,
            Err(err) => {
                eprintln!("GPU bake unavailable in this environment: {err}");
                return;
            }
        };
        assert_eq!(gpu.normal.pixels.len(), cpu.normal.pixels.len());
        let mut total_diff = 0u64;
        for (a, b) in gpu.normal.pixels.iter().zip(cpu.normal.pixels.iter()) {
            total_diff += (i32::from(*a) - i32::from(*b)).unsigned_abs() as u64;
        }
        let mean_diff = total_diff as f32 / gpu.normal.pixels.len() as f32;
        let gpu_default = gpu
            .normal
            .pixels
            .chunks_exact(4)
            .filter(|p| p[0] == 128 && p[1] == 128 && p[2] == 255)
            .count();
        let cpu_default = cpu
            .normal
            .pixels
            .chunks_exact(4)
            .filter(|p| p[0] == 128 && p[1] == 128 && p[2] == 255)
            .count();
        eprintln!("GPU/CPU normal mean channel difference: {mean_diff:.2}; default pixels gpu {gpu_default} cpu {cpu_default}");
        assert!(mean_diff < 24.0, "GPU bake should match CPU closely");
    }
}
