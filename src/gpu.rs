// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Hardware viewport: wgpu renders the scene (gradient background, grid, mesh,
//! wireframe) into an offscreen depth-tested target that egui composites.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eframe::egui;
use eframe::egui_wgpu;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;

use crate::camera::OrbitCamera;
use crate::math::{v3, Mat4, Vec3};
use crate::mesh::Mesh;

type SharedRenderer = Arc<eframe::epaint::mutex::RwLock<egui_wgpu::Renderer>>;

static NEXT_MESH_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderMode {
    Solid,
    Clay,
    Xray,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewSettings {
    pub mode: RenderMode,
    pub wireframe: bool,
    pub grid: bool,
    pub exposure: f32,
    pub ambient: f32,
    pub directional: f32,
    pub light_angle: f32,
    pub light_height: f32,
    pub background_top: [f32; 3],
    pub background_bottom: [f32; 3],
    pub base_color: [f32; 3],
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            mode: RenderMode::Solid,
            wireframe: false,
            grid: true,
            exposure: 0.3,
            ambient: 0.45,
            directional: 0.85,
            light_angle: 45.0,
            light_height: 62.0,
            background_top: [0.93, 0.94, 0.96],
            background_bottom: [0.79, 0.81, 0.85],
            base_color: [0.18, 0.19, 0.20],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    light_dir: [f32; 4],
    base_color: [f32; 4],
    params: [f32; 4],
    bg_top: [f32; 4],
    bg_bottom: [f32; 4],
    flags: [f32; 4],
}

pub struct GpuTexture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct GpuMesh {
    pub id: u64,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub bounds: (Vec3, Vec3),
    pub texture: Option<GpuTexture>,
    pub textured: bool,
}

impl GpuMesh {
    pub fn from_mesh(mesh: &Mesh) -> GpuMesh {
        let mut normals = vec![Vec3::ZERO; mesh.positions.len()];
        for triangle in &mesh.tris {
            let a = mesh.positions[triangle[0] as usize];
            let b = mesh.positions[triangle[1] as usize];
            let c = mesh.positions[triangle[2] as usize];
            let normal = (b - a).cross(c - a);
            for index in triangle {
                normals[*index as usize] = normals[*index as usize] + normal;
            }
        }

        let has_uv = mesh.uv.len() == mesh.positions.len();
        let vertices: Vec<Vertex> = mesh
            .positions
            .iter()
            .enumerate()
            .map(|(index, position)| {
                let n = normals[index].normalize();
                let uv = if has_uv { mesh.uv[index] } else { [0.0, 0.0] };
                Vertex {
                    position: [position.x, position.y, position.z],
                    normal: [n.x, n.y, n.z],
                    uv,
                }
            })
            .collect();

        let indices: Vec<u32> = mesh.tris.iter().flat_map(|t| t.iter().copied()).collect();
        let textured = mesh.texture.is_some() && has_uv;

        GpuMesh {
            id: NEXT_MESH_ID.fetch_add(1, Ordering::Relaxed),
            vertices,
            indices,
            bounds: mesh.bounds(),
            texture: mesh.texture.as_ref().map(|texture| GpuTexture {
                width: texture.width,
                height: texture.height,
                pixels: texture.pixels.clone(),
            }),
            textured,
        }
    }
}

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    light_dir: vec4<f32>,
    base_color: vec4<f32>,
    params: vec4<f32>,
    bg_top: vec4<f32>,
    bg_bottom: vec4<f32>,
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(1) var base_sampler: sampler;

struct BgOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_background(@builtin(vertex_index) index: u32) -> BgOut {
    var points = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: BgOut;
    out.position = vec4<f32>(points[index], 0.0, 1.0);
    out.uv = points[index];
    return out;
}

@fragment
fn fs_background(in: BgOut) -> @location(0) vec4<f32> {
    let t = clamp(in.uv.y * 0.5 + 0.5, 0.0, 1.0);
    let color = mix(uniforms.bg_bottom.rgb, uniforms.bg_top.rgb, smoothstep(0.0, 1.0, t));
    let d = length(in.uv * vec2<f32>(1.0, 0.9));
    let vignette = 1.0 - 0.22 * smoothstep(0.55, 1.5, d);
    return vec4<f32>(color * vignette, 1.0);
}

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.world_position = in.position;
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);
    let light_dir = normalize(uniforms.light_dir.xyz);
    let view_dir = normalize(uniforms.camera.xyz - in.world_position);
    let ambient = uniforms.params.x;
    let directional = uniforms.params.y;
    let exposure = uniforms.params.z;
    let mode = uniforms.params.w;

    var base = uniforms.base_color.rgb;
    if (uniforms.flags.x > 0.5) {
        base = textureSample(base_texture, base_sampler, in.uv).rgb;
    }

    let front = max(dot(normal, light_dir), 0.0);
    let back = max(dot(-normal, light_dir), 0.0) * 0.4;
    let hemisphere = 0.5 + 0.5 * normal.y;
    let diffuse = max(front, back);

    var color = base * (ambient * (0.55 + 0.45 * hemisphere) + directional * diffuse);

    if (mode > 0.5 && mode < 1.5) {
        // clay: soft matte, no specular
        color = base * (ambient + directional * 0.85 * max(diffuse, 0.15));
    } else if (mode > 1.5) {
        // x-ray: fresnel blue shell
        let fresnel = pow(1.0 - max(dot(normal, view_dir), 0.0), 2.0);
        color = mix(vec3<f32>(0.28, 0.46, 0.72), vec3<f32>(0.72, 0.86, 1.0), fresnel);
    } else {
        let half_dir = normalize(light_dir + view_dir);
        let specular = pow(max(dot(normal, half_dir), 0.0), 40.0) * 0.22 * directional;
        let rim = pow(1.0 - max(dot(normal, view_dir), 0.0), 3.0) * 0.16;
        color = color + vec3<f32>(specular + rim);
    }

    color = color * pow(2.0, exposure);
    var alpha = 1.0;
    if (mode > 1.5) {
        alpha = 0.30 + 0.35 * pow(1.0 - max(dot(normal, view_dir), 0.0), 2.0);
    }
    return vec4<f32>(color, alpha);
}

struct LineIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

pub const MAX_WIREFRAME_TRIANGLES: usize = 300_000;

pub struct GpuView {
    device: wgpu::Device,
    queue: wgpu::Queue,
    background_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    xray_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    white_bind_group: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    color: Option<wgpu::Texture>,
    color_view: Option<wgpu::TextureView>,
    depth: Option<wgpu::Texture>,
    depth_view: Option<wgpu::TextureView>,
    size: (u32, u32),
    texture_id: Option<egui::TextureId>,
    vertex_buffer: Option<wgpu::Buffer>,
    vertex_capacity: u64,
    index_buffer: Option<wgpu::Buffer>,
    index_capacity: u64,
    index_count: u32,
    mesh_id: u64,
    mesh_texture: Option<wgpu::Texture>,
    mesh_bind_group: wgpu::BindGroup,
    has_mesh_texture: bool,
    line_buffer: Option<wgpu::Buffer>,
    line_capacity: u64,
    line_count: u32,
    line_key: (u64, u64),
    renderer: SharedRenderer,
    target_format: wgpu::TextureFormat,
}

impl GpuView {
    pub fn new(render_state: &RenderState) -> GpuView {
        let device = render_state.device.clone();
        let queue = render_state.queue.clone();
        let target_format = render_state.target_format;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport uniform layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniform_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("viewport uniform pipeline layout"),
                bind_group_layouts: &[Some(&uniform_layout)],
                immediate_size: 0,
            });

        let mesh_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport mesh pipeline layout"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport uniform bind group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // 1x1 white fallback texture so the mesh pipeline always has a binding.
        let white_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport white texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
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
                texture: &white_texture,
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
        let white_view = white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let white_bind_group = make_texture_bind_group(
            &device,
            &texture_layout,
            &white_view,
            "viewport white bind group",
        );

        let background_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport background pipeline"),
            layout: Some(&uniform_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_background"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_background"),
                compilation_options: Default::default(),
                targets: &[Some(color_target(target_format))],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport mesh pipeline"),
            layout: Some(&mesh_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_target(target_format))],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(true)),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let xray_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport xray pipeline"),
            layout: Some(&mesh_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(depth_state(false)),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport line pipeline"),
            layout: Some(&uniform_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(depth_state(false)),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        GpuView {
            device,
            queue,
            background_pipeline,
            mesh_pipeline,
            xray_pipeline,
            line_pipeline,
            uniform_buffer,
            uniform_bind_group,
            white_bind_group: white_bind_group.clone(),
            texture_layout,
            color: None,
            color_view: None,
            depth: None,
            depth_view: None,
            size: (0, 0),
            texture_id: None,
            vertex_buffer: None,
            vertex_capacity: 0,
            index_buffer: None,
            index_capacity: 0,
            index_count: 0,
            mesh_id: 0,
            mesh_texture: None,
            mesh_bind_group: white_bind_group,
            has_mesh_texture: false,
            line_buffer: None,
            line_capacity: 0,
            line_count: 0,
            line_key: (0, 0),
            renderer: render_state.renderer.clone(),
            target_format,
        }
    }

    pub fn render(
        &mut self,
        mesh: Option<&GpuMesh>,
        camera: &OrbitCamera,
        size_px: (u32, u32),
        settings: &ViewSettings,
    ) -> egui::TextureId {
        let width = size_px.0.max(1);
        let height = size_px.1.max(1);
        self.ensure_targets(width, height);

        let aspect = width as f32 / height as f32;
        let eye = camera.eye();
        let view = Mat4::look_at(eye, camera.target, v3(0.0, 1.0, 0.0));
        let projection = Mat4::perspective(
            camera.fov_y,
            aspect,
            camera.distance * 0.001,
            camera.distance * 100.0,
        );
        let view_proj = projection.mul(view);
        let m = view_proj.m;

        let angle = settings.light_angle.to_radians();
        let elevation = settings.light_height.to_radians();
        let light = v3(
            elevation.cos() * angle.cos(),
            elevation.sin(),
            elevation.cos() * angle.sin(),
        )
        .normalize();

        let mode = match settings.mode {
            RenderMode::Solid => 0.0,
            RenderMode::Clay => 1.0,
            RenderMode::Xray => 2.0,
        };

        let uniforms = Uniforms {
            view_proj: [
                [m[0], m[1], m[2], m[3]],
                [m[4], m[5], m[6], m[7]],
                [m[8], m[9], m[10], m[11]],
                [m[12], m[13], m[14], m[15]],
            ],
            camera: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [light.x, light.y, light.z, 0.0],
            base_color: [
                settings.base_color[0],
                settings.base_color[1],
                settings.base_color[2],
                1.0,
            ],
            params: [
                settings.ambient,
                settings.directional,
                settings.exposure,
                mode,
            ],
            bg_top: [
                settings.background_top[0],
                settings.background_top[1],
                settings.background_top[2],
                1.0,
            ],
            bg_bottom: [
                settings.background_bottom[0],
                settings.background_bottom[1],
                settings.background_bottom[2],
                1.0,
            ],
            flags: [if self.has_mesh_texture { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        if let Some(mesh) = mesh {
            self.upload_mesh(mesh, settings);
        }

        let view = self.color_view.as_ref().expect("color view");
        let depth = self.depth_view.as_ref().expect("depth view");
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("viewport encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewport pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.background_pipeline);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.draw(0..3, 0..1);

            if settings.grid && self.line_count > 0 {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                if let Some(buffer) = self.line_buffer.as_ref() {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..self.line_count, 0..1);
                }
            }

            if let (Some(vertex_buffer), Some(index_buffer)) =
                (self.vertex_buffer.as_ref(), self.index_buffer.as_ref())
            {
                if self.index_count > 0 {
                    let pipeline = match settings.mode {
                        RenderMode::Xray => &self.xray_pipeline,
                        _ => &self.mesh_pipeline,
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    pass.set_bind_group(1, &self.mesh_bind_group, &[]);
                    pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                    pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..self.index_count, 0, 0..1);
                }
            }

            if settings.wireframe && self.line_count > 0 {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                if let Some(buffer) = self.line_buffer.as_ref() {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..self.line_count, 0..1);
                }
            }
        }
        self.queue.submit(Some(encoder.finish()));

        let mut renderer = self.renderer.write();
        let view = self.color_view.as_ref().expect("color view");
        match self.texture_id {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(
                    &self.device,
                    view,
                    wgpu::FilterMode::Linear,
                    id,
                );
                id
            }
            None => {
                let id =
                    renderer.register_native_texture(&self.device, view, wgpu::FilterMode::Linear);
                self.texture_id = Some(id);
                id
            }
        }
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        if self.size == (width, height) {
            return;
        }
        if let Some(id) = self.texture_id.take() {
            self.renderer.write().free_texture(&id);
        }

        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());

        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24Plus,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        self.color = Some(color);
        self.color_view = Some(color_view);
        self.depth = Some(depth);
        self.depth_view = Some(depth_view);
        self.size = (width, height);
    }

    fn upload_mesh(&mut self, mesh: &GpuMesh, settings: &ViewSettings) {
        if self.mesh_id != mesh.id {
            let vertex_bytes = (mesh.vertices.len() * std::mem::size_of::<Vertex>()) as u64;
            if vertex_bytes > self.vertex_capacity {
                self.vertex_buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viewport vertices"),
                    size: vertex_bytes.max(4),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.vertex_capacity = vertex_bytes;
            }
            if let Some(buffer) = self.vertex_buffer.as_ref() {
                self.queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&mesh.vertices));
            }

            let index_bytes = (mesh.indices.len() * std::mem::size_of::<u32>()) as u64;
            if index_bytes > self.index_capacity {
                self.index_buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("viewport indices"),
                    size: index_bytes.max(4),
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.index_capacity = index_bytes;
            }
            if let Some(buffer) = self.index_buffer.as_ref() {
                self.queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&mesh.indices));
            }
            self.index_count = mesh.indices.len() as u32;
            self.mesh_id = mesh.id;

            self.apply_mesh_texture(mesh);
        }

        let key = self.line_key_for(mesh, settings);
        if self.line_key != key {
            self.rebuild_lines(mesh, settings);
            self.line_key = key;
        }
    }

    fn line_key_for(&self, mesh: &GpuMesh, settings: &ViewSettings) -> (u64, u64) {
        let wire = settings.wireframe && mesh.indices.len() / 3 <= MAX_WIREFRAME_TRIANGLES;
        let grid = settings.grid;
        let mut key = mesh.id;
        key = key.wrapping_mul(31).wrapping_add(u64::from(wire));
        key = key.wrapping_mul(31).wrapping_add(u64::from(grid));
        (key, mesh.id)
    }

    fn apply_mesh_texture(&mut self, mesh: &GpuMesh) {
        let Some(texture) = mesh.texture.as_ref() else {
            self.has_mesh_texture = false;
            self.mesh_bind_group = self.white_bind_group.clone();
            return;
        };

        let gpu_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport base colour"),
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
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texture.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * texture.width),
                rows_per_image: Some(texture.height),
            },
            wgpu::Extent3d {
                width: texture.width,
                height: texture.height,
                depth_or_array_layers: 1,
            },
        );
        let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.mesh_bind_group =
            make_texture_bind_group(&self.device, &self.texture_layout, &view, "mesh texture");
        self.mesh_texture = Some(gpu_texture);
        self.has_mesh_texture = true;
    }

    fn rebuild_lines(&mut self, mesh: &GpuMesh, settings: &ViewSettings) {
        let mut lines: Vec<LineVertex> = Vec::new();

        if settings.grid {
            let (min, max) = mesh.bounds;
            let size = (max - min)
                .x
                .max((max - min).y)
                .max((max - min).z)
                .max(1e-4);
            let half = size * 1.6;
            let step = size / 8.0;
            let y = min.y;
            let color = [0.30, 0.28, 0.24, 0.20];
            let count = (half / step).ceil() as i32;
            for i in -count..=count {
                let offset = i as f32 * step;
                lines.push(LineVertex {
                    position: [offset, y, -half],
                    color,
                });
                lines.push(LineVertex {
                    position: [offset, y, half],
                    color,
                });
                lines.push(LineVertex {
                    position: [-half, y, offset],
                    color,
                });
                lines.push(LineVertex {
                    position: [half, y, offset],
                    color,
                });
            }
        }

        if settings.wireframe && mesh.indices.len() / 3 <= MAX_WIREFRAME_TRIANGLES {
            let color = [0.05, 0.06, 0.08, 0.85];
            for triangle in mesh.indices.chunks_exact(3) {
                let points = [
                    mesh.vertices[triangle[0] as usize].position,
                    mesh.vertices[triangle[1] as usize].position,
                    mesh.vertices[triangle[2] as usize].position,
                ];
                for k in 0..3 {
                    lines.push(LineVertex {
                        position: points[k],
                        color,
                    });
                    lines.push(LineVertex {
                        position: points[(k + 1) % 3],
                        color,
                    });
                }
            }
        }

        let bytes = lines.len() * std::mem::size_of::<LineVertex>();
        if bytes as u64 > self.line_capacity {
            self.line_buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("viewport lines"),
                size: (bytes as u64).max(4),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.line_capacity = bytes as u64;
        }
        if let Some(buffer) = self.line_buffer.as_ref() {
            self.queue
                .write_buffer(buffer, 0, bytemuck::cast_slice(&lines));
        }
        self.line_count = lines.len() as u32;
    }
}

fn color_target(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::REPLACE),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

fn depth_state(write: bool) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24Plus,
        depth_write_enabled: Some(write),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

fn make_texture_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    label: &str,
) -> wgpu::BindGroup {
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("viewport sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}
