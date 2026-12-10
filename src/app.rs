// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Application state and UI.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2};

use crate::agent::{self, Planner, Step};
use crate::bake;
use crate::batch;
use crate::camera::OrbitCamera;
use crate::export;
use crate::field::FrameField;
use crate::gpu::{GpuMesh, GpuView, RenderMode, ViewSettings};
#[cfg(target_arch = "wasm32")]
use crate::import;
use crate::llm::LlmConfig;
use crate::mesh::{self, Mesh};
use crate::remesh::{self, Params, Stats};
use crate::retopo;
use crate::style;
use crate::uv;

const STUDIO_LIGHT: ([f32; 3], [f32; 3]) = ([0.93, 0.94, 0.96], [0.79, 0.81, 0.85]);
const STUDIO_DARK: ([f32; 3], [f32; 3]) = ([0.13, 0.14, 0.16], [0.05, 0.05, 0.06]);
const MODEL_LIGHT_DEFAULT: [f32; 3] = [0.18, 0.19, 0.20];
const MODEL_DARK_DEFAULT: [f32; 3] = [0.73, 0.74, 0.77];

const MODEL_COLORS: [(Color32, [f32; 3]); 8] = [
    (Color32::from_rgb(255, 106, 0), [1.00, 0.42, 0.00]),
    (Color32::from_rgb(46, 48, 51), MODEL_LIGHT_DEFAULT),
    (Color32::from_rgb(92, 98, 107), [0.36, 0.38, 0.42]),
    (Color32::from_rgb(185, 189, 196), MODEL_DARK_DEFAULT),
    (Color32::from_rgb(228, 230, 233), [0.89, 0.90, 0.91]),
    (Color32::from_rgb(251, 251, 251), [0.98, 0.98, 0.98]),
    (Color32::from_rgb(76, 127, 184), [0.30, 0.50, 0.72]),
    (Color32::from_rgb(110, 158, 90), [0.43, 0.62, 0.35]),
];

const BACKGROUNDS: [(&str, [f32; 3], [f32; 3]); 5] = [
    ("Studio", STUDIO_LIGHT.0, STUDIO_LIGHT.1),
    ("Paper", [0.98, 0.97, 0.94], [0.90, 0.89, 0.85]),
    ("Graphite", STUDIO_DARK.0, STUDIO_DARK.1),
    ("Ember", [0.36, 0.17, 0.08], [0.09, 0.05, 0.04]),
    ("Slate", [0.30, 0.33, 0.38], [0.13, 0.15, 0.18]),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Original,
    Result,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Remesh,
    View,
    Background,
    Animate,
    Tools,
    Retopo,
    Export,
}

impl Tab {
    const ALL: [(Tab, &'static str); 7] = [
        (Tab::Remesh, "REMESH"),
        (Tab::View, "VIEW"),
        (Tab::Background, "BACKGROUND"),
        (Tab::Animate, "ANIMATE"),
        (Tab::Tools, "TOOLS"),
        (Tab::Retopo, "RETOPO"),
        (Tab::Export, "EXPORT"),
    ];

    fn index(self) -> usize {
        match self {
            Tab::Remesh => 0,
            Tab::View => 1,
            Tab::Background => 2,
            Tab::Animate => 3,
            Tab::Tools => 4,
            Tab::Retopo => 5,
            Tab::Export => 6,
        }
    }

    fn from_index(index: usize) -> Tab {
        match index {
            1 => Tab::View,
            2 => Tab::Background,
            3 => Tab::Animate,
            4 => Tab::Tools,
            5 => Tab::Retopo,
            6 => Tab::Export,
            _ => Tab::Remesh,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Tab::Remesh => "Remesh",
            Tab::View => "Viewport",
            Tab::Background => "Background",
            Tab::Animate => "Animation",
            Tab::Tools => "Tools",
            Tab::Retopo => "Retopology",
            Tab::Export => "Export",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Tab::Remesh => "Source mesh, AI plan and manual parameters.",
            Tab::View => "Display mode, overlays and camera.",
            Tab::Background => "Studio backdrop, colours and lighting.",
            Tab::Animate => "Spin the model for a turntable pass.",
            Tab::Tools => "Inspection helpers and agent hand-off.",
            Tab::Retopo => "Draw quad loops directly on the high-poly surface.",
            Tab::Export => "Write the result as STL, GLB or OBJ.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Voxel,
    FieldAligned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportKind {
    Stl,
    Glb,
    Obj,
}

type JobResult = Result<(Mesh, Arc<GpuMesh>, String, Stats, Vec<Step>), String>;
type LoadResult = Result<(Mesh, Arc<GpuMesh>, PathBuf), String>;

pub struct RemeshApp {
    original: Option<Mesh>,
    original_gpu: Option<Arc<GpuMesh>>,
    result: Option<Mesh>,
    result_gpu: Option<Arc<GpuMesh>>,
    view: ViewMode,
    tab: Tab,
    dark: bool,
    camera: OrbitCamera,
    gpu: GpuView,
    settings: ViewSettings,
    params: Params,
    algorithm: Algorithm,
    source_path: Option<PathBuf>,
    status: String,
    report: String,
    stats: Option<Stats>,
    running: bool,
    rx: Option<Receiver<JobResult>>,
    ai_rx: Option<Receiver<JobResult>>,
    load_rx: Option<Receiver<LoadResult>>,
    batch_rx: Option<Receiver<Result<batch::Summary, String>>>,
    loading: Option<String>,
    auto_rotate: bool,
    auto_rotate_speed: f32,
    ai_prompt: String,
    ai_steps: Vec<Step>,
    use_llm: bool,
    llm_base: String,
    llm_model: String,
    llm_key: String,
    smoke_frames: Option<u32>,
    screenshot_path: Option<PathBuf>,
    screenshot_delay: u32,
    autorun: Option<String>,
    autorun_done: bool,
    frames: u32,
    screenshot_requested: bool,
    started: crate::time::Timer,
    fps: f32,
    cage: retopo::Cage,
    surface: Option<retopo::Surface>,
    retopo_pending: Vec<u32>,
    snap_offset: f32,
    retopo_heatmap: bool,
    retopo_guides: Vec<Vec<crate::math::Vec3>>,
    retopo_current_guide: Vec<crate::math::Vec3>,
    guide_mode: bool,
    symmetry: bool,
    symmetry_axis: usize,
    retopo_template: usize,
    template_scale: f32,
    #[cfg(target_arch = "wasm32")]
    web_load_rx: Option<Receiver<Result<(String, Vec<u8>), String>>>,
}

impl RemeshApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let dark = initial_dark(&cc.egui_ctx);
        style::apply(&cc.egui_ctx, dark);
        let render_state = cc
            .wgpu_render_state
            .clone()
            .expect("wgpu render state is required for the hardware viewport");
        let gpu = GpuView::new(&render_state);
        let smoke_frames = std::env::var("REMESH_SMOKE_FRAMES")
            .ok()
            .and_then(|value| value.parse().ok());
        let llm = LlmConfig::default();

        let mut settings = ViewSettings::default();
        if dark {
            settings.background_top = STUDIO_DARK.0;
            settings.background_bottom = STUDIO_DARK.1;
            settings.base_color = MODEL_DARK_DEFAULT;
        } else {
            settings.background_top = STUDIO_LIGHT.0;
            settings.background_bottom = STUDIO_LIGHT.1;
            settings.base_color = MODEL_LIGHT_DEFAULT;
        }

        let mut app = Self {
            original: None,
            original_gpu: None,
            result: None,
            result_gpu: None,
            view: ViewMode::Original,
            tab: Tab::Remesh,
            dark,
            camera: OrbitCamera::default(),
            gpu,
            settings,
            params: Params::default(),
            algorithm: Algorithm::Voxel,
            source_path: None,
            status: "Ready".to_string(),
            report: String::from("Open a mesh, then remesh it.\n"),
            stats: None,
            running: false,
            rx: None,
            ai_rx: None,
            load_rx: None,
            batch_rx: None,
            loading: None,
            auto_rotate: false,
            auto_rotate_speed: 18.0,
            ai_prompt: "game-ready prop, about 8k quads, crisp edges".to_string(),
            ai_steps: Vec::new(),
            use_llm: false,
            llm_base: llm.base_url,
            llm_model: llm.model,
            llm_key: String::new(),
            smoke_frames,
            screenshot_path: std::env::var("REMESH_SCREENSHOT").ok().map(PathBuf::from),
            screenshot_delay: std::env::var("REMESH_SCREENSHOT_DELAY")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(40),
            autorun: std::env::var("REMESH_AUTORUN")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            autorun_done: false,
            frames: 0,
            screenshot_requested: false,
            started: crate::time::Timer::now(),
            fps: 0.0,
            cage: retopo::Cage::new(),
            surface: None,
            retopo_pending: Vec::new(),
            snap_offset: 0.001,
            retopo_heatmap: true,
            retopo_guides: Vec::new(),
            retopo_current_guide: Vec::new(),
            guide_mode: false,
            symmetry: false,
            symmetry_axis: 0,
            retopo_template: 0,
            template_scale: 0.08,
            #[cfg(target_arch = "wasm32")]
            web_load_rx: None,
        };

        if let Ok(path) = std::env::var("REMESH_OPEN") {
            if !path.trim().is_empty() {
                app.load_path(PathBuf::from(path));
            }
        }
        if std::env::var("REMESH_WIRE").is_ok() {
            app.settings.wireframe = true;
        }
        if let Ok(tab) = std::env::var("REMESH_TAB") {
            app.tab = match tab.to_ascii_lowercase().as_str() {
                "view" => Tab::View,
                "background" => Tab::Background,
                "animate" => Tab::Animate,
                "tools" => Tab::Tools,
                "retopo" => Tab::Retopo,
                "export" => Tab::Export,
                _ => Tab::Remesh,
            };
        }
        app
    }

    fn busy(&self) -> bool {
        self.running || self.ai_rx.is_some() || self.batch_rx.is_some() || self.load_rx.is_some()
    }

    fn load_path(&mut self, path: PathBuf) {
        let label = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mesh")
            .to_string();
        let (tx, rx) = mpsc::channel();
        let source = path.clone();
        std::thread::spawn(move || {
            let started = crate::time::Timer::now();
            let result = crate::import::load(&source).map(|mut mesh| {
                let gpu = Arc::new(GpuMesh::from_mesh(&mesh));
                // The GPU owns the texture now; drop the CPU copy.
                mesh.texture = None;
                mesh.uv.clear();
                if std::env::var("REMESH_SMOKE_LOG").is_ok() {
                    eprintln!(
                        "loaded {} tris in {:.2}s (textured: {})",
                        mesh.tri_count(),
                        started.seconds(),
                        gpu.textured
                    );
                }
                (mesh, gpu, source)
            });
            let _ = tx.send(result);
        });
        self.load_rx = Some(rx);
        self.loading = Some(label.clone());
        self.status = format!("Loading {label}...");
    }

    fn pick_input(&mut self) {
        if let Some(path) = dialogs::pick_mesh() {
            self.load_path(path);
        }
    }

    fn start(&mut self) {
        let Some(mesh) = self.original.as_ref() else {
            self.status = "Open a mesh first.".into();
            return;
        };
        let positions = mesh.positions.clone();
        let tris = mesh.tris.clone();
        let params = self.params;
        let label = self
            .source_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
            .unwrap_or("mesh")
            .to_string();

        let algorithm = self.algorithm;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = if algorithm == Algorithm::FieldAligned {
                let started = crate::time::Timer::now();
                let diagonal = {
                    let mut min = positions[0];
                    let mut max = positions[0];
                    for p in &positions {
                        min = min.min_comp(*p);
                        max = max.max_comp(*p);
                    }
                    (max - min).length().max(1e-4)
                };
                let spacing = diagonal / params.target_quads.max(100) as f32 * 2.0;
                let frame = FrameField::build(&positions, &tris, spacing, 0.5, 16, 6);
                let out = frame.extract_field_quads(&positions, &tris);
                let mut mesh = Mesh {
                    label: label.clone(),
                    positions: out.positions,
                    tris: Vec::new(),
                    quad_faces: out.quads.clone(),
                    ..Default::default()
                };
                for q in &out.quads {
                    mesh.tris.push([q[0], q[1], q[2]]);
                    mesh.tris.push([q[0], q[2], q[3]]);
                }
                let stats = Stats {
                    quads: out.quads.len(),
                    verts: mesh.positions.len(),
                    resolution: 0,
                    voxel_size: spacing,
                    seconds: started.seconds(),
                    boundary_edges: 0,
                    nonmanifold_edges: 0,
                    volume: 0.0,
                    mean_edge: 0.0,
                    max_edge: 0.0,
                    regular_quads: out.quads.len(),
                    degenerate_quads: 0,
                    deviation_mean: 0.0,
                    deviation_max: 0.0,
                    field_alignment: out.edge_alignment,
                    field_singularities: frame.singularities(),
                    field_creases: frame.crease_count(),
                    symmetry_error: 0.0,
                };
                let report = format!(
                    "Field-aligned quad remesh\n==========================\nquads: {}\ntriangles left: {}\nquad ratio: {:.3}\nedge alignment: {:.3}\ncross-field alignment: {:.3}\nsingularities: {}\ncrease vertices: {}\n",
                    out.quads.len(),
                    out.tris.len(),
                    out.quad_ratio,
                    out.edge_alignment,
                    frame.alignment(),
                    frame.singularities(),
                    frame.crease_count()
                );
                let gpu = Arc::new(GpuMesh::from_mesh(&mesh));
                Ok((mesh, gpu, report, stats, Vec::new()))
            } else {
                remesh::remesh(&positions, &tris, &params).map(|qm| {
                    let stats = qm.stats.clone();
                    let mesh = quad_to_mesh(&label, qm);
                    let gpu = Arc::new(GpuMesh::from_mesh(&mesh));
                    (mesh, gpu, format_report(&stats), stats, Vec::new())
                })
            };
            let _ = tx.send(result);
        });

        self.rx = Some(rx);
        self.running = true;
        self.status = "Remeshing...".into();
    }

    fn start_ai(&mut self) {
        let Some(mesh) = self.original.as_ref() else {
            self.status = "Open a mesh first.".into();
            return;
        };
        let source = Mesh {
            label: mesh.label.clone(),
            positions: mesh.positions.clone(),
            tris: mesh.tris.clone(),
            quad_faces: Vec::new(),
            ..Default::default()
        };
        let prompt = self.ai_prompt.clone();
        let planner = if self.use_llm {
            Planner::Llm(LlmConfig {
                base_url: self.llm_base.clone(),
                model: self.llm_model.clone(),
                api_key: if self.llm_key.trim().is_empty() {
                    None
                } else {
                    Some(self.llm_key.clone())
                },
            })
        } else {
            Planner::Heuristic
        };

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = agent::run(&source, &prompt, &planner, 3, |_| {}).map(|(qm, steps)| {
                let stats = qm.stats.clone();
                let report = format_ai_report(&steps, &stats);
                let mesh = quad_to_mesh("ai_remesh", qm);
                let gpu = Arc::new(GpuMesh::from_mesh(&mesh));
                (mesh, gpu, report, stats, steps)
            });
            let _ = tx.send(result);
        });

        self.ai_rx = Some(rx);
        self.ai_steps.clear();
        self.status = "AI planner running...".into();
    }

    fn start_batch(&mut self) {
        let Some(dir) = dialogs::pick_folder() else {
            return;
        };
        let out_dir = dir.join("remesh_out");
        let log = out_dir.join("runs.jsonl");
        let params = self.params;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(batch::run(&dir, &out_dir, params, None, None, &log, true));
        });
        self.batch_rx = Some(rx);
        self.status = "Batch running...".into();
    }

    fn current_mesh(&self) -> Option<&Mesh> {
        match self.view {
            ViewMode::Original => self.original.as_ref(),
            ViewMode::Result => self.result.as_ref(),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        if let Some(rx) = self.web_load_rx.take() {
            match rx.try_recv() {
                Ok(Ok((name, bytes))) => self.load_web_bytes(name, bytes),
                Ok(Err(err)) => {
                    self.status = "Dropped file could not be read".into();
                    self.report = err;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.web_load_rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Web file reader ended unexpectedly.".into();
                }
            }
        }
        if let Some(rx) = self.load_rx.take() {
            match rx.try_recv() {
                Ok(Ok((mesh, gpu, path))) => {
                    self.camera.fit(mesh.bounds().0, mesh.bounds().1);
                    self.status = format!(
                        "{}  -  {} tris  -  {} verts",
                        mesh.label,
                        fmt_int(mesh.tri_count()),
                        fmt_int(mesh.vert_count())
                    );
                    self.surface = Some(retopo::Surface::new(&mesh));
                    self.cage = retopo::Cage::new();
                    self.retopo_pending.clear();
                    self.retopo_guides.clear();
                    self.retopo_current_guide.clear();
                    self.original = Some(mesh);
                    self.original_gpu = Some(gpu);
                    self.result = None;
                    self.result_gpu = None;
                    self.stats = None;
                    self.ai_steps.clear();
                    self.source_path = Some(path);
                    self.view = ViewMode::Original;
                    self.loading = None;
                    if !self.autorun_done {
                        if let Some(mode) = self.autorun.clone() {
                            self.autorun_done = true;
                            match mode.as_str() {
                                "ai" => self.start_ai(),
                                "manual" => self.start(),
                                _ => {}
                            }
                        }
                    }
                }
                Ok(Err(err)) => {
                    self.status = "Load failed".into();
                    self.report = err;
                    self.loading = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.load_rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Loader ended unexpectedly.".into();
                    self.loading = None;
                }
            }
        }

        if let Some(rx) = self.rx.take() {
            match rx.try_recv() {
                Ok(Ok((mesh, gpu, report, stats, _))) => {
                    self.apply_result(mesh, gpu, report, stats);
                    self.running = false;
                }
                Ok(Err(err)) => {
                    self.status = "Remesh failed.".into();
                    self.report = err;
                    self.running = false;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Worker ended unexpectedly.".into();
                    self.running = false;
                }
            }
        }

        if let Some(rx) = self.ai_rx.take() {
            match rx.try_recv() {
                Ok(Ok((mesh, gpu, report, stats, steps))) => {
                    self.apply_result(mesh, gpu, report, stats);
                    let accepted = steps.last().map(|step| step.accepted).unwrap_or(false);
                    self.status = format!(
                        "AI done  -  {} quads{}",
                        fmt_int(self.stats.as_ref().map(|s| s.quads).unwrap_or(0)),
                        if accepted {
                            ", accepted"
                        } else {
                            ", needs review"
                        }
                    );
                    self.ai_steps = steps;
                }
                Ok(Err(err)) => {
                    self.status = "AI run failed.".into();
                    self.report = err;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.ai_rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "AI worker ended unexpectedly.".into();
                }
            }
        }

        if let Some(rx) = self.batch_rx.take() {
            match rx.try_recv() {
                Ok(Ok(summary)) => {
                    self.status = format!(
                        "Batch  -  {} ok, {} failed",
                        summary.processed, summary.failed
                    );
                    self.report = format!(
                        "Batch run\n=========\nprocessed: {}\nfailed:    {}\nquads:     {}\nseconds:   {:.2}\nlog:       {}\n",
                        summary.processed,
                        summary.failed,
                        summary.quads,
                        summary.seconds,
                        summary.log_path.display()
                    );
                }
                Ok(Err(err)) => {
                    self.status = "Batch failed.".into();
                    self.report = err;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.batch_rx = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Batch worker ended unexpectedly.".into();
                }
            }
        }
    }

    fn apply_result(&mut self, mesh: Mesh, gpu: Arc<GpuMesh>, report: String, stats: Stats) {
        self.camera.fit(mesh.bounds().0, mesh.bounds().1);
        self.status = format!(
            "{} quads  -  {} verts  -  {} ms",
            fmt_int(mesh.quad_count()),
            fmt_int(mesh.vert_count()),
            (stats.seconds * 1000.0) as u32
        );
        self.result = Some(mesh);
        self.result_gpu = Some(gpu);
        self.report = report;
        self.stats = Some(stats);
        self.view = ViewMode::Result;
    }

    fn fit_view(&mut self) {
        if let Some((min, max)) = self.current_mesh().map(Mesh::bounds) {
            self.camera.fit(min, max);
        }
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.dark = !self.dark;
        if self.dark {
            if (
                self.settings.background_top,
                self.settings.background_bottom,
            ) == (STUDIO_LIGHT.0, STUDIO_LIGHT.1)
            {
                self.settings.background_top = STUDIO_DARK.0;
                self.settings.background_bottom = STUDIO_DARK.1;
            }
            if self.settings.base_color == MODEL_LIGHT_DEFAULT {
                self.settings.base_color = MODEL_DARK_DEFAULT;
            }
        } else {
            if (
                self.settings.background_top,
                self.settings.background_bottom,
            ) == (STUDIO_DARK.0, STUDIO_DARK.1)
            {
                self.settings.background_top = STUDIO_LIGHT.0;
                self.settings.background_bottom = STUDIO_LIGHT.1;
            }
            if self.settings.base_color == MODEL_DARK_DEFAULT {
                self.settings.base_color = MODEL_LIGHT_DEFAULT;
            }
        }
        style::apply(ctx, self.dark);
        ctx.request_repaint();
    }

    fn export_mesh(&mut self, kind: ExportKind) {
        let Some(mesh) = self.result.as_ref().or(self.original.as_ref()) else {
            self.status = "Nothing to export yet.".into();
            return;
        };
        let (name, extension) = match kind {
            ExportKind::Stl => ("remeshed.stl", "stl"),
            ExportKind::Glb => ("remeshed.glb", "glb"),
            ExportKind::Obj => ("remeshed.obj", "obj"),
        };
        let Some(target) = dialogs::save_file(name, &[extension]) else {
            return;
        };

        let result = match kind {
            ExportKind::Stl => export::save_stl(&target, &mesh.positions, &mesh.tris),
            ExportKind::Glb => {
                if mesh.uv.len() == mesh.positions.len() && !mesh.uv.is_empty() {
                    export::save_glb_with_uv(&target, &mesh.positions, &mesh.tris, &mesh.uv)
                } else {
                    export::save_glb(&target, &mesh.positions, &mesh.tris)
                }
            }
            ExportKind::Obj => mesh.save_obj(&target),
        };
        match result {
            Ok(()) => self.status = format!("Exported {}", target.display()),
            Err(err) => self.report = err,
        }
    }

    fn handle_dropped(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect()
            });
            if let Some(path) = dropped.into_iter().next() {
                self.load_path(path);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            if self.web_load_rx.is_some() {
                return;
            }
            let dropped = ctx.input(|i| i.raw.dropped_files.first().cloned());
            if let Some(file) = dropped {
                let name = file
                    .path()
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "dropped mesh".into());
                let (tx, rx) = mpsc::channel();
                self.web_load_rx = Some(rx);
                wasm_bindgen_futures::spawn_local(async move {
                    let result = file.bytes_async().await.map(|bytes| (name, bytes));
                    let _ = tx.send(result);
                });
                ctx.request_repaint();
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn load_web_bytes(&mut self, name: String, bytes: Vec<u8>) {
        match import::load_bytes(&name, &bytes, None) {
            Ok(mut mesh) => {
                let gpu = Arc::new(GpuMesh::from_mesh(&mesh));
                mesh.texture = None;
                mesh.uv.clear();
                self.camera.fit(mesh.bounds().0, mesh.bounds().1);
                self.surface = Some(retopo::Surface::new(&mesh));
                self.cage = retopo::Cage::new();
                self.retopo_pending.clear();
                self.status = format!(
                    "{}  -  {} tris  -  {} verts",
                    name,
                    fmt_int(mesh.tri_count()),
                    fmt_int(mesh.vert_count())
                );
                self.original = Some(mesh);
                self.original_gpu = Some(gpu);
                self.result = None;
                self.result_gpu = None;
                self.stats = None;
                self.source_path = None;
                self.view = ViewMode::Original;
            }
            Err(err) => {
                self.status = "Load failed".into();
                self.report = err;
            }
        }
    }

    fn status_color(&self) -> Color32 {
        let lower = self.status.to_ascii_lowercase();
        if lower.contains("fail") || lower.contains("error") || lower.contains("unexpected") {
            style::red()
        } else if lower.contains("needs review") {
            style::accent_text()
        } else if self.busy() {
            style::accent_text()
        } else {
            style::green()
        }
    }

    // -----------------------------------------------------------------------
    // Chrome

    fn topbar(&mut self, ui: &mut egui::Ui) {
        let mut toggle_theme = false;
        ui.horizontal_centered(|ui| {
            let (logo, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            ui.painter()
                .rect_filled(logo, CornerRadius::same(9), style::accent());
            let mark =
                ui.painter()
                    .layout_no_wrap("R".to_owned(), style::bold(16.0), style::on_accent());
            ui.painter()
                .galley(logo.center() - mark.size() * 0.5, mark, style::on_accent());

            ui.add_space(3.0);
            ui.add(egui::Label::new(style::tracked_job(
                "REMESH STUDIO",
                11.5,
                style::ink(),
                1.6,
            )));

            ui.add_space(12.0);
            let (rule, _) = ui.allocate_exact_size(Vec2::new(1.0, 20.0), Sense::hover());
            ui.painter()
                .rect_filled(rule, CornerRadius::ZERO, style::line());
            ui.add_space(6.0);

            let labels: Vec<&str> = Tab::ALL.iter().map(|(_, label)| *label).collect();
            if let Some(index) = style::segment(ui, &labels, self.tab.index(), false) {
                self.tab = Tab::from_index(index);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::button(ui, "Open mesh", style::Kind::Primary).clicked() {
                    self.pick_input();
                }
                ui.add_space(2.0);
                if style::theme_button(ui, self.dark)
                    .on_hover_text(if self.dark {
                        "Switch to light theme"
                    } else {
                        "Switch to dark theme"
                    })
                    .clicked()
                {
                    toggle_theme = true;
                }
                ui.add_space(2.0);
                let remaining = ui.available_width();
                let max_width = (remaining - 4.0).min(250.0);
                if max_width > 80.0 {
                    let status = self.status.to_uppercase();
                    style::status_chip(ui, &status, self.status_color(), max_width)
                        .on_hover_text(self.status.clone());
                }
                ui.add_space(2.0);
            });
        });
        if toggle_theme {
            self.toggle_theme(ui.ctx());
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(self.tab.heading())
                        .font(style::semibold(20.0))
                        .color(style::ink()),
                )
                .selectable(false),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                style::tracked(
                    ui,
                    format!("{:02} / {:02}", self.tab.index() + 1, Tab::ALL.len()),
                    9.0,
                    style::ink_faint(),
                    1.2,
                );
            });
        });
        ui.add_space(3.0);
        style::hint(ui, self.tab.blurb());

        let mut do_plan = false;
        let mut do_remesh = false;
        if self.tab == Tab::Remesh {
            let enabled = self.original.is_some() && !self.busy();
            egui::Panel::bottom("sidebar_actions")
                .resizable(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 2)))
                .show(ui, |ui| {
                    ui.add_space(3.0);
                    let (line, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(line, CornerRadius::ZERO, style::line());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let gap = ui.spacing().item_spacing.x;
                        let width = ((ui.available_width() - gap) * 0.5).max(80.0);
                        if style::button_sized(
                            ui,
                            "Remesh",
                            style::Kind::Dark,
                            enabled,
                            width,
                            36.0,
                        )
                        .clicked()
                        {
                            do_remesh = true;
                        }
                        if style::button_sized(
                            ui,
                            "Plan & remesh",
                            style::Kind::Primary,
                            enabled,
                            width,
                            36.0,
                        )
                        .clicked()
                        {
                            do_plan = true;
                        }
                    });
                });
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Remesh => self.remesh_tab(ui),
                Tab::View => self.view_tab(ui),
                Tab::Background => self.background_tab(ui),
                Tab::Animate => self.animate_tab(ui),
                Tab::Tools => self.tools_tab(ui),
                Tab::Retopo => self.retopo_tab(ui),
                Tab::Export => self.export_tab(ui),
            });

        if do_plan {
            self.start_ai();
        }
        if do_remesh {
            self.start();
        }
    }

    fn source_block(&self, ui: &mut egui::Ui) {
        style::card_frame(style::field_bg(), 12, 10).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(
                    dot.center(),
                    3.2,
                    if self.original.is_some() {
                        style::accent_text()
                    } else {
                        style::line_strong()
                    },
                );
                match self
                    .source_path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .and_then(|name| name.to_str())
                {
                    Some(name) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(name)
                                    .font(style::semibold(13.0))
                                    .color(style::ink()),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    }
                    None => {
                        ui.add(egui::Label::new(
                            RichText::new("No mesh loaded")
                                .font(style::medium(12.5))
                                .color(style::ink_faint()),
                        ));
                    }
                }
            });
            ui.add_space(3.0);
            let meta = match self.original.as_ref() {
                Some(mesh) => format!(
                    "{} tris  ·  {} verts",
                    fmt_int(mesh.tri_count()),
                    fmt_int(mesh.vert_count())
                ),
                None => "OBJ  ·  GLB  ·  GLTF  ·  USDZ  ·  STL".to_string(),
            };
            ui.add(
                egui::Label::new(RichText::new(meta).size(10.5).color(style::ink_soft()))
                    .selectable(false),
            );
        });
    }

    fn remesh_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Source");
        self.source_block(ui);

        style::section(ui, "AI workflow");
        style::hint(ui, "The planner tunes quads, resolution and relax passes.");
        ui.add_space(5.0);
        style::field(
            ui,
            &mut self.ai_prompt,
            "game-ready prop, about 8k quads, crisp edges",
            true,
        );
        ui.add_space(8.0);
        style::toggle_row(ui, "Use a local model", &mut self.use_llm);
        if self.use_llm {
            ui.add_space(6.0);
            style::micro(ui, "Base URL");
            ui.add_space(4.0);
            style::field(ui, &mut self.llm_base, "http://127.0.0.1:11434/v1", false);
            ui.add_space(8.0);
            style::micro(ui, "Model");
            ui.add_space(4.0);
            style::field(ui, &mut self.llm_model, "qwen2.5:7b", false);
            ui.add_space(8.0);
            style::micro(ui, "API key");
            ui.add_space(4.0);
            style::field(ui, &mut self.llm_key, "optional", false);
        }

        if !self.ai_steps.is_empty() {
            style::section(ui, "Decision log");
            for step in &self.ai_steps {
                style::card_frame(style::field_bg(), 10, 8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        style::tracked(
                            ui,
                            format!("#{:02}", step.iteration),
                            8.5,
                            style::ink_faint(),
                            0.8,
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&step.note).size(11.0).color(style::ink()),
                            )
                            .wrap()
                            .selectable(false),
                        );
                    });
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}  ·  {}", step.planner, step.verdict))
                                .size(10.0)
                                .color(if step.accepted {
                                    style::green()
                                } else {
                                    style::accent_text()
                                }),
                        )
                        .selectable(false),
                    );
                });
                ui.add_space(6.0);
            }
        }

        style::section(ui, "Algorithm");
        let selected = if self.algorithm == Algorithm::Voxel {
            0
        } else {
            1
        };
        if let Some(index) = style::segment(ui, &["VOXEL QEF", "FIELD ALIGNED"], selected, true) {
            self.algorithm = if index == 0 {
                Algorithm::Voxel
            } else {
                Algorithm::FieldAligned
            };
        }
        ui.add_space(6.0);
        style::hint(
            ui,
            if self.algorithm == Algorithm::Voxel {
                "Grid-aligned watertight quads with crease preservation."
            } else {
                "Cross-field flow: quads follow curvature and deform better."
            },
        );

        style::toggle_row(ui, "Adaptive density", &mut self.params.adaptive);
        ui.add_space(8.0);

        style::section(ui, "Symmetry");
        let mut mirrored = self.params.symmetry.is_some();
        if style::toggle_row(ui, "Mirror source", &mut mirrored) {
            self.params.symmetry = if mirrored {
                Some(self.symmetry_axis)
            } else {
                None
            };
        }
        if mirrored {
            if let Some(index) = style::segment(ui, &["X", "Y", "Z"], self.symmetry_axis, true) {
                self.symmetry_axis = index;
                self.params.symmetry = Some(index);
            }
        }

        style::section(ui, "Manual");
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [("8K", 8_000u32), ("25K", 25_000), ("60K", 60_000)] {
                if style::chip_button(ui, label, self.params.target_quads == value).clicked() {
                    self.params.target_quads = value;
                }
            }
        });
        ui.add_space(10.0);
        let gap = ui.spacing().item_spacing.x;
        let column = (ui.available_width() - gap) * 0.5;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(column);
                style::micro(ui, "Target quads");
                ui.add_space(4.0);
                style::number_sized(
                    ui,
                    &mut self.params.target_quads,
                    200..=400_000,
                    100.0,
                    column,
                );
            });
            ui.vertical(|ui| {
                ui.set_width(column);
                style::micro(ui, "Resolution");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let field_width = (column - 72.0).max(56.0);
                    style::number_sized(ui, &mut self.params.resolution, 0..=320, 1.0, field_width);
                    ui.add_space(4.0);
                    if style::chip_button(ui, "AUTO", self.params.resolution == 0).clicked() {
                        self.params.resolution = 0;
                    }
                });
            });
        });
        ui.add_space(8.0);
        let mut relax = self.params.smooth_iterations as f32;
        if style::slider_row(ui, "Relax passes", &mut relax, 0.0..=8.0, "", 0) {
            self.params.smooth_iterations = relax.round() as u32;
        }

        ui.add_space(12.0);
        style::micro(ui, "Batch");
        ui.add_space(4.0);
        let width = ui.available_width();
        if style::button_sized(
            ui,
            "Remesh a folder",
            style::Kind::Ghost,
            !self.busy(),
            width,
            34.0,
        )
        .on_hover_text("Writes remesh_out/ plus one runs.jsonl record per file.")
        .clicked()
        {
            self.start_batch();
        }

        if let Some(stats) = self.stats.as_ref() {
            style::section(ui, "Last run");
            let regular = if stats.quads > 0 {
                stats.regular_quads as f32 * 100.0 / stats.quads as f32
            } else {
                0.0
            };
            let metrics = [
                ("Quads", fmt_int(stats.quads)),
                ("Regular", format!("{regular:.0}%")),
                ("Degenerate", fmt_int(stats.degenerate_quads)),
                ("Boundary", fmt_int(stats.boundary_edges)),
                ("Non-manifold", fmt_int(stats.nonmanifold_edges)),
                ("Time", format!("{:.0} ms", stats.seconds * 1000.0)),
            ];
            for pair in metrics.chunks(2) {
                style::stat_pair(
                    ui,
                    (pair[0].0, pair[0].1.as_str()),
                    (pair[1].0, pair[1].1.as_str()),
                );
                ui.add_space(7.0);
            }
        }
    }

    fn view_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Display");
        ui.horizontal(|ui| {
            let selected = if self.view == ViewMode::Original {
                0
            } else {
                1
            };
            if let Some(index) = style::segment(ui, &["SOURCE", "RESULT"], selected, false) {
                self.view = if index == 0 {
                    ViewMode::Original
                } else {
                    ViewMode::Result
                };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::button_sized(ui, "Fit", style::Kind::Ghost, true, 56.0, 32.0).clicked() {
                    self.fit_view();
                }
            });
        });

        style::section(ui, "Render mode");
        let mode = match self.settings.mode {
            RenderMode::Solid => 0,
            RenderMode::Clay => 1,
            RenderMode::Xray => 2,
        };
        if let Some(index) = style::segment(ui, &["SOLID", "CLAY", "X-RAY"], mode, true) {
            self.settings.mode = match index {
                1 => RenderMode::Clay,
                2 => RenderMode::Xray,
                _ => RenderMode::Solid,
            };
        }

        style::section(ui, "Overlays");
        style::checkbox(ui, &mut self.settings.wireframe, "Wireframe overlay");
        ui.add_space(3.0);
        style::checkbox(ui, &mut self.settings.grid, "Ground grid");
        if self.settings.wireframe {
            let tris = self.current_mesh().map(Mesh::tri_count).unwrap_or(0);
            if tris > crate::gpu::MAX_WIREFRAME_TRIANGLES {
                ui.add_space(5.0);
                ui.add(
                    egui::Label::new(
                        RichText::new("Too dense for wireframe: remesh first (300k tri limit).")
                            .size(10.5)
                            .color(style::accent_text()),
                    )
                    .wrap()
                    .selectable(false),
                );
            }
        }

        style::section(ui, "Brightness");
        let mut exposure = self.settings.exposure;
        if style::slider_row(ui, "Exposure", &mut exposure, -3.0..=3.0, " EV", 1) {
            self.settings.exposure = exposure;
        }

        style::section(ui, "Camera");
        ui.horizontal_wrapped(|ui| {
            for (label, yaw, pitch) in [
                ("TOP", 0.0, 1.45),
                ("FRONT", 0.0, 0.0),
                ("SIDE", std::f32::consts::FRAC_PI_2, 0.0),
                ("ISO", 0.6, 0.35),
            ] {
                let selected = (self.camera.yaw - yaw).abs() < 0.02
                    && (self.camera.pitch - pitch).abs() < 0.02;
                if style::chip_button(ui, label, selected).clicked() {
                    self.camera.yaw = yaw;
                    self.camera.pitch = pitch;
                }
            }
        });

        style::section(ui, "Model colour");
        ui.horizontal_wrapped(|ui| {
            for (color, rgb) in MODEL_COLORS {
                if style::swatch(ui, color, self.settings.base_color == rgb) {
                    self.settings.base_color = rgb;
                }
            }
        });
        ui.add_space(4.0);
        style::hint(ui, "Tints untextured meshes and remesh results.");
    }

    fn background_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Preset");
        for chunk in BACKGROUNDS.chunks(3) {
            ui.horizontal(|ui| {
                for (name, top, bottom) in chunk {
                    let selected = self.settings.background_top == *top
                        && self.settings.background_bottom == *bottom;
                    if gradient_card(ui, *top, *bottom, name, selected) {
                        self.settings.background_top = *top;
                        self.settings.background_bottom = *bottom;
                    }
                }
            });
            ui.add_space(6.0);
        }

        style::section(ui, "Solid colour");
        ui.horizontal_wrapped(|ui| {
            for (color, rgb) in MODEL_COLORS {
                if style::swatch(ui, color, self.settings.background_top == rgb) {
                    self.settings.background_top = rgb;
                    self.settings.background_bottom = [rgb[0] * 0.55, rgb[1] * 0.55, rgb[2] * 0.55];
                }
            }
        });
        ui.add_space(4.0);
        style::hint(ui, "The backdrop sits behind the grid and the mesh.");

        style::section(ui, "Lighting");
        let mut ambient = self.settings.ambient;
        if style::slider_row(ui, "Ambient", &mut ambient, 0.0..=1.0, "", 2) {
            self.settings.ambient = ambient;
        }
        ui.add_space(4.0);
        let mut directional = self.settings.directional;
        if style::slider_row(ui, "Directional", &mut directional, 0.0..=1.0, "", 2) {
            self.settings.directional = directional;
        }
        ui.add_space(4.0);
        let mut angle = self.settings.light_angle;
        if style::slider_row(ui, "Light angle", &mut angle, 0.0..=360.0, "°", 0) {
            self.settings.light_angle = angle;
        }
        ui.add_space(4.0);
        let mut height = self.settings.light_height;
        if style::slider_row(ui, "Light height", &mut height, 0.0..=90.0, "°", 0) {
            self.settings.light_height = height;
        }
        ui.add_space(10.0);
        let width = ui.available_width();
        if style::button_sized(ui, "Reset lighting", style::Kind::Ghost, true, width, 34.0)
            .clicked()
        {
            let defaults = ViewSettings::default();
            self.settings.ambient = defaults.ambient;
            self.settings.directional = defaults.directional;
            self.settings.light_angle = defaults.light_angle;
            self.settings.light_height = defaults.light_height;
            self.settings.exposure = defaults.exposure;
        }
    }

    fn animate_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Auto-rotate");
        style::toggle_row(ui, "Spin the model", &mut self.auto_rotate);
        ui.add_space(10.0);
        let mut speed = self.auto_rotate_speed;
        if style::slider_row(ui, "Speed", &mut speed, 2.0..=90.0, " °/s", 0) {
            self.auto_rotate_speed = speed;
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [("SLOW", 8.0f32), ("TURNTABLE", 18.0), ("FAST", 45.0)] {
                if style::chip_button(ui, label, (self.auto_rotate_speed - value).abs() < 0.5)
                    .clicked()
                {
                    self.auto_rotate_speed = value;
                }
            }
        });
        ui.add_space(8.0);
        style::hint(
            ui,
            "Turntable rotation is owned by the viewport, so the mesh keeps turning while a remesh runs.",
        );
    }

    fn tools_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Inspect");
        if style::action_row(ui, "Mesh metadata", "Counts, bounds and topology", true).clicked() {
            self.tool_metadata();
        }
        ui.add_space(8.0);
        if style::action_row(ui, "Print check", "Watertight and manifold test", true).clicked() {
            self.tool_print_check();
        }

        style::section(ui, "Field-aligned");
        let has_source = self.original.is_some();
        if style::action_row(
            ui,
            "Field-aligned quads",
            "Cross-field flow  ·  write quad-dominant OBJ",
            has_source,
        )
        .clicked()
        {
            self.field_remesh_and_save();
        }
        ui.add_space(6.0);
        style::hint(
            ui,
            "Merges triangle pairs along the 4-RoSy field into quads.",
        );

        style::section(ui, "For AI");
        if style::action_row(
            ui,
            "Copy CLI command",
            "Straight into a terminal or agent",
            true,
        )
        .clicked()
        {
            self.tool_copy_command(ui.ctx());
        }
        ui.add_space(8.0);
        style::hint(
            ui,
            "Agents also get the MCP tools: remesh_inspect, remesh_run and remesh_batch.",
        );
    }

    fn field_remesh_and_save(&mut self) {
        use crate::field::FrameField;
        let Some(mesh) = self.original.as_ref() else {
            self.status = "Open a mesh first.".into();
            return;
        };
        let Some(target) = dialogs::save_file("field_remesh.obj", &["obj"]) else {
            return;
        };
        let (min, max) = mesh.bounds();
        let spacing = (max - min).length().max(1e-4) / 40.0;
        let frame = FrameField::build(&mesh.positions, &mesh.tris, spacing, 0.5, 16, 6);
        let out = frame.extract_field_quads(&mesh.positions, &mesh.tris);
        match mesh::save_quad_obj(&out.positions, &out.quads, &target) {
            Ok(()) => {
                self.status = format!(
                    "Field remesh  ·  {} quads, ratio {:.2}, flow {:.2}",
                    out.quads.len(),
                    out.quad_ratio,
                    out.edge_alignment
                );
                self.report = format!(
                    "Field-aligned quad extraction\n=============================\nquads: {}\ntriangles left: {}\nquad ratio: {:.3}\nedge alignment: {:.3}\ncross-field alignment: {:.3}\nsingularities: {}\ncrease vertices: {}\n",
                    out.quads.len(),
                    out.tris.len(),
                    out.quad_ratio,
                    out.edge_alignment,
                    frame.alignment(),
                    frame.singularities(),
                    frame.crease_count()
                );
            }
            Err(err) => {
                self.status = "Field remesh failed.".into();
                self.report = err;
            }
        }
    }

    fn retopo_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Reference");
        if self.surface.is_some() {
            style::hint(
                ui,
                "High-poly is locked. Click in the viewport to place snapped vertices.",
            );
        } else {
            style::hint(ui, "Open a mesh first to start a retopology cage.");
        }

        style::section(ui, "Draw");
        let mut offset = self.snap_offset;
        if style::slider_row(ui, "Surface offset", &mut offset, 0.0..=0.02, "", 3) {
            self.snap_offset = offset;
        }
        ui.add_space(6.0);
        style::toggle_row(ui, "Quality heatmap", &mut self.retopo_heatmap);
        ui.add_space(6.0);
        style::toggle_row(ui, "Draw guide curves", &mut self.guide_mode);
        ui.add_space(4.0);
        style::hint(
            ui,
            "Drag on the mesh in the viewport to lay a guide stroke.",
        );

        style::section(ui, "Symmetry");
        style::toggle_row(ui, "Mirror guides", &mut self.symmetry);
        if let Some(index) = style::segment(ui, &["X", "Y", "Z"], self.symmetry_axis, true) {
            self.symmetry_axis = index;
        }
        ui.add_space(8.0);
        if style::button_sized(
            ui,
            "Mirror cage",
            style::Kind::Ghost,
            self.cage.quad_count() > 0,
            ui.available_width(),
            34.0,
        )
        .clicked()
        {
            let mirrored = retopo::mirror_cage(&self.cage, self.symmetry_axis);
            let offset = self.cage.positions.len() as u32;
            for point in &mirrored.positions {
                self.cage.add_vertex(*point);
            }
            for face in mirrored.faces {
                let shifted: Vec<u32> = face.iter().map(|index| index + offset).collect();
                self.cage.add_face(&shifted).ok();
            }
            self.status = format!(
                "Mirrored cage across {} axis",
                ["X", "Y", "Z"][self.symmetry_axis]
            );
        }
        style::section(ui, "Region templates");
        ui.horizontal_wrapped(|ui| {
            for (index, template) in retopo::Template::ALL.iter().enumerate() {
                if style::chip_button(ui, template.name(), self.retopo_template == index).clicked()
                {
                    self.retopo_template = index;
                }
            }
        });
        ui.add_space(6.0);
        let mut scale = self.template_scale;
        if style::slider_row(ui, "Size", &mut scale, 0.01..=0.4, "", 2) {
            self.template_scale = scale;
        }
        ui.add_space(8.0);
        if style::button_sized(
            ui,
            "Stamp at last corner",
            style::Kind::Primary,
            self.surface.is_some() && !self.cage.positions.is_empty(),
            ui.available_width(),
            34.0,
        )
        .clicked()
        {
            self.stamp_template();
        }
        ui.add_space(6.0);
        if style::button_sized(
            ui,
            "Relax last loop",
            style::Kind::Ghost,
            self.retopo_pending.len() >= 2,
            ui.available_width(),
            32.0,
        )
        .clicked()
        {
            let len = self.retopo_pending.len();
            let edge = (self.retopo_pending[len - 2], self.retopo_pending[len - 1]);
            let moved = self.cage.relax_loop(edge);
            self.status = format!("Relaxed {moved} loop vertices");
        }

        ui.add_space(8.0);
        style::hint(
            ui,
            "Every fourth click closes a quad. Pending corners are circled in the viewport.",
        );
        ui.add_space(6.0);
        style::micro(
            ui,
            format!(
                "{} quads  ·  {} verts  ·  {} pending",
                self.cage.quad_count(),
                self.cage.positions.len(),
                self.retopo_pending.len()
            ),
        );

        ui.add_space(8.0);
        if style::button_sized(
            ui,
            "Extrude last edge",
            style::Kind::Ghost,
            self.retopo_pending.len() >= 2 && self.surface.is_some(),
            ui.available_width(),
            34.0,
        )
        .clicked()
        {
            self.extrude_pending();
        }
        ui.add_space(6.0);
        if style::button_sized(
            ui,
            "Trace edge loop",
            style::Kind::Ghost,
            self.retopo_pending.len() >= 2,
            ui.available_width(),
            34.0,
        )
        .clicked()
        {
            let len = self.retopo_pending.len();
            let edge = (self.retopo_pending[len - 2], self.retopo_pending[len - 1]);
            let loop_edges = self.cage.edge_loop(edge);
            self.status = format!("Edge loop: {} edges", loop_edges.len());
        }

        ui.add_space(12.0);
        if style::button_sized(
            ui,
            "Clear cage",
            style::Kind::Ghost,
            true,
            ui.available_width(),
            34.0,
        )
        .clicked()
        {
            self.cage = retopo::Cage::new();
            self.retopo_pending.clear();
            self.status = "Retopo cage cleared".into();
        }
        ui.add_space(6.0);
        if style::button_sized(
            ui,
            "Save cage OBJ",
            style::Kind::Primary,
            self.cage.quad_count() > 0,
            ui.available_width(),
            36.0,
        )
        .clicked()
        {
            self.save_cage();
        }
    }

    fn add_retopo_vertex(&mut self, point: crate::math::Vec3) {
        let Some(surface) = self.surface.as_ref() else {
            self.status = "Open a mesh first.".into();
            return;
        };
        let index = self.cage.add_vertex(surface.snap(point, self.snap_offset));
        self.retopo_pending.push(index);
        if self.retopo_pending.len() >= 4 {
            let p = self.retopo_pending.clone();
            if let Err(err) = self.cage.add_face(&[p[0], p[1], p[3], p[2]]) {
                self.status = format!("Retopo face rejected: {err}");
            } else {
                self.status = format!("Retopo quad {} created", self.cage.quad_count());
            }
            self.retopo_pending = vec![p[2], p[3]];
        } else {
            self.status = format!("Retopo vertex {} placed", self.retopo_pending.len());
        }
        self.report = format!("Retopology cage\n===============\n{}\n", self.status);
    }

    fn stamp_template(&mut self) {
        let Some(surface) = self.surface.as_ref() else {
            self.status = "Open a mesh first.".into();
            return;
        };
        let center = self
            .retopo_pending
            .last()
            .and_then(|index| self.cage.positions.get(*index as usize).copied())
            .or_else(|| self.cage.positions.last().copied());
        let Some(center) = center else {
            self.status = "Place a corner first.".into();
            return;
        };
        let (_, normal) = surface.closest(center);
        let template = retopo::Template::ALL[self.retopo_template];
        let points = template.points(center, normal, self.template_scale);
        let ids: Vec<u32> = points
            .iter()
            .map(|p| {
                let snapped = surface.snap(*p, self.snap_offset);
                self.cage.add_vertex(snapped)
            })
            .collect();
        let count = if template.is_band() { ids.len() / 2 } else { 0 };
        if count > 0 {
            for i in 0..count {
                let next = (i + 1) % count;
                self.cage
                    .add_face(&[ids[i], ids[next], ids[count + next], ids[count + i]])
                    .ok();
            }
            self.retopo_pending = vec![ids[count - 1], ids[ids.len() - 1]];
        } else {
            self.retopo_pending = ids;
        }
        self.status = format!(
            "Stamped {} {} ring",
            points.len(),
            template.name().to_ascii_lowercase()
        );
        self.report = format!(
            "Retopology template\n===================\n{}\nscale: {:.3}\nvalence heatmap to check pole placement\n",
            self.status, self.template_scale
        );
    }

    fn extrude_pending(&mut self) {
        let len = self.retopo_pending.len();
        if len < 2 {
            return;
        }
        let edge = (self.retopo_pending[len - 2], self.retopo_pending[len - 1]);
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        match self.cage.extrude_edge(edge, surface, self.snap_offset) {
            Ok(_face) => {
                let total = self.cage.positions.len() as u32;
                self.retopo_pending = vec![total.saturating_sub(2), total.saturating_sub(1)];
                self.status = format!(
                    "Extruded quad {}  ·  loop continues",
                    self.cage.quad_count()
                );
            }
            Err(err) => self.status = format!("Extrude failed: {err}"),
        }
        self.report = format!("Retopology cage\n===============\n{}\n", self.status);
    }

    fn save_cage(&mut self) {
        let Some(path) = dialogs::save_file("retopo_cage.obj", &["obj"]) else {
            return;
        };
        match mesh::save_quad_obj(&self.cage.positions, &self.cage_quads(), &path) {
            Ok(()) => {
                self.status = format!(
                    "Saved {} cage quads  ·  {}",
                    self.cage.quad_count(),
                    if self.cage.is_manifold() {
                        "manifold"
                    } else {
                        "check topology"
                    }
                )
            }
            Err(err) => self.status = format!("Cage save failed: {err}"),
        }
    }

    fn cage_quads(&self) -> Vec<[u32; 4]> {
        self.cage
            .faces
            .iter()
            .filter(|face| face.len() == 4)
            .map(|face| [face[0], face[1], face[2], face[3]])
            .collect()
    }

    fn draw_cage(&self, painter: &egui::Painter, rect: egui::Rect) {
        let guide_stroke = egui::Stroke::new(2.2, style::accent());
        let mut guides: Vec<&Vec<crate::math::Vec3>> = self.retopo_guides.iter().collect();
        if !self.retopo_current_guide.is_empty() {
            guides.push(&self.retopo_current_guide);
        }
        for guide in guides {
            for pair in guide.windows(2) {
                if let (Some((a, _)), Some((b, _))) = (
                    self.camera.project(pair[0], rect),
                    self.camera.project(pair[1], rect),
                ) {
                    painter.line_segment([a, b], guide_stroke);
                }
            }
        }
        let stroke = egui::Stroke::new(1.6, style::ink());
        for face in &self.cage.faces {
            for k in 0..face.len() {
                let a = self.cage.positions[face[k] as usize];
                let b = self.cage.positions[face[(k + 1) % face.len()] as usize];
                if let (Some((pa, _)), Some((pb, _))) =
                    (self.camera.project(a, rect), self.camera.project(b, rect))
                {
                    painter.line_segment([pa, pb], stroke);
                }
            }
        }
        if self.retopo_heatmap {
            for (point, severity) in self.cage.valence_heat() {
                if severity <= 0.01 {
                    continue;
                }
                if let Some((screen, _)) = self.camera.project(point, rect) {
                    let radius = 3.0 + severity * 7.0;
                    let color = if severity > 0.6 {
                        style::red()
                    } else {
                        style::accent()
                    };
                    painter.circle_filled(screen, radius, color);
                }
            }
        }
        for index in &self.retopo_pending {
            let p = self.cage.positions[*index as usize];
            if let Some((screen, _)) = self.camera.project(p, rect) {
                painter.circle_filled(screen, 5.0, style::accent());
                painter.circle_stroke(screen, 5.0, egui::Stroke::new(1.2, style::ink()));
            }
        }
    }

    fn export_tab(&mut self, ui: &mut egui::Ui) {
        style::section(ui, "Output");
        let has_mesh = self.result.is_some() || self.original.is_some();
        style::hint(
            ui,
            if self.result.is_some() {
                "Exports the remesh result. The source stays untouched."
            } else {
                "Exports the loaded mesh. Remesh first to write quads."
            },
        );
        ui.add_space(10.0);

        for (kind, title, subtitle) in [
            (ExportKind::Stl, "Export STL", "Triangulated  ·  binary"),
            (ExportKind::Glb, "Export GLB", "Mesh  ·  normals and UVs"),
            (ExportKind::Obj, "Export OBJ", "Quad or triangle faces"),
        ] {
            if style::action_row(ui, title, subtitle, has_mesh).clicked() {
                self.export_mesh(kind);
            }
            ui.add_space(8.0);
        }

        style::section(ui, "UV unwrap");
        if style::action_row(
            ui,
            "Unwrap planar",
            "Fast dominant-axis charts  ·  OBJ with vt",
            has_mesh,
        )
        .clicked()
        {
            self.unwrap_and_save(uv::Projection::Planar);
        }
        ui.add_space(8.0);
        if style::action_row(
            ui,
            "Unwrap LSCM",
            "Conformal relaxation  ·  lower distortion",
            has_mesh,
        )
        .clicked()
        {
            self.unwrap_and_save(uv::Projection::Lscm);
        }
        ui.add_space(6.0);
        style::hint(ui, "Both write seam-split OBJ and GLB with TEXCOORD_0.");

        style::section(ui, "Texture bake");
        if style::action_row(
            ui,
            "Bake maps from source",
            "High-poly → low-poly  ·  albedo, normal, AO PNGs",
            has_mesh && self.original.is_some(),
        )
        .clicked()
        {
            self.bake_and_save();
        }
        ui.add_space(6.0);
        style::hint(
            ui,
            "Uses the loaded source as high-poly and unwraps the current mesh with LSCM.",
        );
    }

    fn bake_and_save(&mut self) {
        let Some(high) = self.original.as_ref().cloned() else {
            self.status = "Load a high-poly source first.".into();
            return;
        };
        let Some(low) = self
            .result
            .as_ref()
            .cloned()
            .or_else(|| self.original.as_ref().cloned())
        else {
            self.status = "Nothing to bake onto.".into();
            return;
        };
        let Some(path) = dialogs::save_file("baked_normal.png", &["png"]) else {
            return;
        };
        let unwrapped = match uv::unwrap(&low, uv::Projection::Lscm, 1024) {
            Ok(mesh) => mesh,
            Err(err) => {
                self.status = "UV unwrap for bake failed.".into();
                self.report = err;
                return;
            }
        };
        let (min, max) = low.bounds();
        let ray_distance = (max - min).length().max(1e-4) * 0.02;
        let maps = bake::bake(&unwrapped, &high, 1024, ray_distance);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("baked");
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        for (name, texture) in [
            ("albedo", &maps.albedo),
            ("normal", &maps.normal),
            ("ao", &maps.ao),
        ] {
            let target = dir.join(format!("{stem}_{name}.png"));
            if let Err(err) = bake::save_png(texture, &target) {
                self.status = "Bake PNG failed.".into();
                self.report = err;
                return;
            }
        }
        self.status = format!(
            "Baked albedo + normal + AO at {}x{}",
            maps.normal.width, maps.normal.height
        );
        self.report = format!(
            "Texture bake\n============\nsource: high-poly mesh\ntarget: {} tris, LSCM atlas\nnormal: tangent space\nsize: {}x{}\nmargin: dilated 2 px\n",
            low.tri_count(),
            maps.normal.width,
            maps.normal.height
        );
    }

    fn unwrap_and_save(&mut self, projection: uv::Projection) {
        use crate::uv;
        let Some(mesh) = self.result.as_ref().or(self.original.as_ref()) else {
            self.status = "Nothing to unwrap yet.".into();
            return;
        };
        let Some(target) = dialogs::save_file("unwrapped.obj", &["obj"]) else {
            return;
        };
        match uv::unwrap(mesh, projection, 1024) {
            Ok(unwrapped) => match uv::save_obj_with_uv(&target, &unwrapped) {
                Ok(()) => {
                    self.status = format!(
                        "Unwrapped {} charts into {}px  ·  distortion {:.2}",
                        unwrapped.chart_count, unwrapped.atlas_size, unwrapped.distortion
                    )
                }
                Err(err) => self.report = err,
            },
            Err(err) => {
                self.status = "UV unwrap failed.".into();
                self.report = err;
            }
        }
    }

    fn tool_metadata(&mut self) {
        let Some(mesh) = self.current_mesh() else {
            self.status = "No mesh loaded.".into();
            return;
        };
        let (min, max) = mesh.bounds();
        let (boundary, nonmanifold) = mesh_topology(mesh);
        let diagonal = (max - min).length();
        self.report = format!(
            "Metadata\n========\nfile:       {}\ntriangles:  {}\nvertices:   {}\nquads:      {}\nbounds:     [{:.3}, {:.3}, {:.3}] .. [{:.3}, {:.3}, {:.3}]\ndiagonal:   {:.4}\nboundary:   {}\nnon-manifold: {}\n",
            self.source_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
            mesh.tri_count(),
            mesh.vert_count(),
            mesh.quad_count(),
            min.x,
            min.y,
            min.z,
            max.x,
            max.y,
            max.z,
            diagonal,
            boundary,
            nonmanifold
        );
    }

    fn tool_print_check(&mut self) {
        let Some(mesh) = self.current_mesh() else {
            self.status = "No mesh loaded.".into();
            return;
        };
        let (boundary, nonmanifold) = mesh_topology(mesh);
        let watertight = boundary == 0 && nonmanifold == 0;
        self.report = format!(
            "Print check\n===========\n{}\nboundary edges:    {}\nnon-manifold edges: {}\ntriangles:         {}\n",
            if watertight {
                "PASS  -  watertight, manifold"
            } else {
                "FAIL  -  the mesh has open or non-manifold edges"
            },
            boundary,
            nonmanifold,
            mesh.tri_count()
        );
        self.status = if watertight {
            "Print check passed".into()
        } else {
            "Print check failed".into()
        };
    }

    fn tool_copy_command(&mut self, ctx: &egui::Context) {
        let Some(path) = self.source_path.as_ref() else {
            self.status = "Load a mesh first.".into();
            return;
        };
        let command = format!(
            "remesh-studio --headless \"{}\" out.obj --quads {}",
            path.display(),
            self.params.target_quads
        );
        ctx.copy_text(command.clone());
        self.status = "Copied CLI command".into();
        self.report = format!("Copied to clipboard:\n\n{command}\n");
    }

    // -----------------------------------------------------------------------
    // Viewport

    fn viewport(&mut self, ui: &mut egui::Ui) {
        let size = ui.available_size();
        let (response, painter) = ui.allocate_painter(size, egui::Sense::click_and_drag());
        let rect = response.rect;

        if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            let delta = response.drag_delta();
            if delta != egui::Vec2::ZERO {
                self.camera.pan(delta.x, delta.y, rect.height());
            }
        } else if response.dragged() && self.tab != Tab::Retopo {
            let delta = response.drag_delta();
            self.camera.yaw -= delta.x * 0.008;
            self.camera.pitch = (self.camera.pitch + delta.y * 0.008).clamp(-1.45, 1.45);
        }
        if self.tab == Tab::Retopo && self.guide_mode && response.dragged() {
            if let (Some(pointer), Some(surface)) =
                (response.interact_pointer_pos(), self.surface.as_ref())
            {
                let (origin, direction) = self.camera.ray(pointer, rect);
                if let Some(point) = surface.raycast(origin, direction) {
                    self.retopo_current_guide.push(point);
                }
            }
        }
        if self.tab == Tab::Retopo && self.guide_mode && response.drag_stopped() {
            if self.retopo_current_guide.len() >= 2 {
                self.retopo_guides.push(self.retopo_current_guide.clone());
                if self.symmetry {
                    let mirrored: Vec<_> = self
                        .retopo_current_guide
                        .iter()
                        .map(|p| retopo::mirror_point(*p, self.symmetry_axis))
                        .collect();
                    self.retopo_guides.push(mirrored);
                }
                self.status = format!("Guide {} stored", self.retopo_guides.len());
            }
            self.retopo_current_guide.clear();
        }
        if self.tab == Tab::Retopo && !self.guide_mode && response.clicked() {
            if let (Some(pointer), Some(surface)) =
                (response.interact_pointer_pos(), self.surface.as_ref())
            {
                let (origin, direction) = self.camera.ray(pointer, rect);
                if let Some(point) = surface.raycast(origin, direction) {
                    self.add_retopo_vertex(point);
                }
            }
        }
        if response.hovered() {
            let scroll = ui.ctx().input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.0 {
                self.camera.distance =
                    (self.camera.distance * (1.0 - scroll * 0.0015)).clamp(0.02, 5_000.0);
            }
        }

        let pixels_per_point = ui.ctx().pixels_per_point();
        let width = ((rect.width() * pixels_per_point).round() as u32).max(1);
        let height = ((rect.height() * pixels_per_point).round() as u32).max(1);

        let mesh = match self.view {
            ViewMode::Original => self.original_gpu.clone(),
            ViewMode::Result => self.result_gpu.clone(),
        };
        let texture = self.gpu.render(
            mesh.as_deref(),
            &self.camera,
            (width, height),
            &self.settings,
        );
        painter.image(
            texture,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        mask_round_corners(&painter, rect, 10.0, style::canvas());
        painter.rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(10),
            Stroke::new(1.0, style::line_strong()),
            egui::StrokeKind::Inside,
        );

        self.viewport_tools(ui, &painter, rect);

        if let Some(label) = &self.loading {
            style::overlay_chip(
                &painter,
                rect.left_top() + egui::vec2(14.0, 14.0),
                &format!("LOADING {label}"),
            );
        } else if self.original.is_none() {
            self.empty_state(ui, &painter, rect);
        } else {
            self.overlay(&painter, rect);
        }
        if self.tab == Tab::Retopo {
            self.draw_cage(&painter, rect);
        }
    }

    fn viewport_tools(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: egui::Rect) {
        let mut y = rect.top() + 14.0;
        let x = rect.right() - 14.0 - 34.0;
        let tools = [
            (style::Icon::Fit, false, "Fit view"),
            (style::Icon::Play, self.auto_rotate, "Auto-rotate"),
            (style::Icon::Wireframe, self.settings.wireframe, "Wireframe"),
        ];
        for (index, (icon, active, tip)) in tools.into_iter().enumerate() {
            let button = egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(34.0));
            let response = ui
                .interact(
                    button,
                    ui.scope_id().with(("viewport_tool", index)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip);
            style::paint_icon_button(painter, button, icon, response.hovered(), active);
            if response.clicked() {
                match index {
                    0 => self.fit_view(),
                    1 => self.auto_rotate = !self.auto_rotate,
                    _ => self.settings.wireframe = !self.settings.wireframe,
                }
            }
            y += 42.0;
        }
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: egui::Rect) {
        let card = egui::Rect::from_center_size(rect.center(), egui::vec2(390.0, 240.0));
        painter.rect_filled(
            card,
            CornerRadius::same(16),
            if style::is_dark() {
                style::surface()
            } else {
                Color32::from_white_alpha(246)
            },
        );
        painter.rect_stroke(
            card,
            CornerRadius::same(16),
            Stroke::new(1.0, style::line()),
            egui::StrokeKind::Inside,
        );

        let icon_center = egui::pos2(card.center().x, card.top() + 52.0);
        painter.circle_filled(icon_center, 23.0, style::accent_wash());
        painter.circle_stroke(icon_center, 23.0, Stroke::new(1.2, style::accent_text()));
        let tri = [
            icon_center + egui::vec2(0.0, -8.0),
            icon_center + egui::vec2(-8.0, 7.0),
            icon_center + egui::vec2(8.0, 7.0),
        ];
        for i in 0..3 {
            painter.line_segment(
                [tri[i], tri[(i + 1) % 3]],
                Stroke::new(1.6, style::accent_text()),
            );
        }

        let title = painter.layout_job(style::tracked_job(
            "NO MESH LOADED",
            10.5,
            style::ink(),
            1.4,
        ));
        painter.galley(
            egui::pos2(card.center().x - title.size().x * 0.5, card.top() + 88.0),
            title,
            style::ink(),
        );
        let subtitle = painter.layout_no_wrap(
            if cfg!(target_arch = "wasm32") {
                "Drop an OBJ, GLB, GLTF, USDA or USDZ file here"
            } else {
                "Drop an OBJ, GLB, GLTF, USDZ or STL file here"
            }
            .to_owned(),
            style::font(11.5),
            style::ink_soft(),
        );
        painter.galley(
            egui::pos2(
                card.center().x - subtitle.size().x * 0.5,
                card.top() + 110.0,
            ),
            subtitle,
            style::ink_soft(),
        );

        let button = egui::Rect::from_center_size(
            egui::pos2(card.center().x, card.bottom() - 42.0),
            egui::vec2(150.0, 38.0),
        );
        let response = ui
            .interact(
                button,
                ui.scope_id().with("empty_open_mesh"),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        style::paint_button(
            painter,
            button,
            "OPEN MESH",
            style::Kind::Primary,
            true,
            response.hovered(),
            response.is_pointer_button_down_on(),
        );
        if response.clicked() {
            self.pick_input();
        }
    }

    fn overlay(&self, painter: &egui::Painter, rect: egui::Rect) {
        let margin = 14.0;
        let (name, tris, quads) = match self.view {
            ViewMode::Original => self
                .original
                .as_ref()
                .map(|mesh| (mesh.label.clone(), mesh.tri_count(), mesh.quad_count()))
                .unwrap_or_default(),
            ViewMode::Result => self
                .result
                .as_ref()
                .map(|mesh| (mesh.label.clone(), mesh.tri_count(), mesh.quad_count()))
                .unwrap_or_default(),
        };
        if name.is_empty() {
            return;
        }

        let name = elide(&name, 34);
        let first =
            style::overlay_chip(painter, rect.left_top() + egui::vec2(margin, margin), &name);
        let mode = if self.view == ViewMode::Original {
            "SOURCE"
        } else {
            "RESULT"
        };
        style::overlay_chip(
            painter,
            egui::pos2(first.left(), first.bottom() + 6.0),
            &format!(
                "{mode}  ·  {} TRIS  ·  {} QUADS",
                fmt_int(tris),
                fmt_int(quads)
            ),
        );

        if self.fps > 0.0 {
            let text = format!("{:.0} FPS", self.fps);
            let galley = painter.layout_job(style::tracked_job(text, 8.5, style::ink_soft(), 0.8));
            let pad = egui::vec2(10.0, 6.0);
            let chip = egui::Rect::from_min_size(
                egui::pos2(
                    rect.right() - margin - galley.size().x - pad.x * 2.0,
                    rect.bottom() - margin - galley.size().y - pad.y * 2.0,
                ),
                galley.size() + pad * 2.0,
            );
            painter.rect_filled(chip, CornerRadius::same(7), style::glass_fill());
            painter.rect_stroke(
                chip,
                CornerRadius::same(7),
                Stroke::new(1.0, style::glass_border()),
                egui::StrokeKind::Inside,
            );
            painter.galley(chip.left_top() + pad, galley, style::ink_soft());
        }

        let hint = painter.layout_job(style::tracked_job(
            "LMB ORBIT   ·   RMB PAN   ·   WHEEL ZOOM",
            8.5,
            Color32::WHITE,
            0.8,
        ));
        let pad = egui::vec2(10.0, 6.0);
        let chip = egui::Rect::from_min_size(
            egui::pos2(
                rect.left() + margin,
                rect.bottom() - margin - hint.size().y - pad.y * 2.0,
            ),
            hint.size() + pad * 2.0,
        );
        painter.rect_filled(chip, CornerRadius::same(7), Color32::from_black_alpha(120));
        painter.galley(chip.left_top() + pad, hint, Color32::WHITE);
    }

    fn report_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let mut copy = false;
        ui.horizontal(|ui| {
            style::tracked(ui, "Engine report", 9.5, style::ink_faint(), 1.35);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::button_sized(ui, "Copy", style::Kind::Ghost, true, 62.0, 26.0).clicked() {
                    copy = true;
                }
            });
        });
        ui.add_space(8.0);
        egui::Frame::NONE
            .fill(style::field_bg())
            .stroke(Stroke::new(1.0, style::line()))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt("report_scroll")
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.report)
                                    .monospace()
                                    .size(11.0)
                                    .color(style::ink_soft()),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend)
                            .selectable(false),
                        );
                    });
            });
        copy
    }
}

impl eframe::App for RemeshApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(remaining) = self.smoke_frames.as_mut() {
            if *remaining == 0 {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                *remaining -= 1;
                ui.ctx().request_repaint();
            }
        }

        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.handle_dropped(&ctx);
        self.frames = self.frames.saturating_add(1);

        let dt = ctx.input(|i| i.stable_dt).max(1e-4);
        self.fps = if self.fps <= 0.0 {
            1.0 / dt
        } else {
            self.fps * 0.9 + (1.0 / dt) * 0.1
        };
        if self.auto_rotate {
            self.camera.yaw += self.auto_rotate_speed.to_radians() * dt;
            ctx.request_repaint();
        }

        if self.screenshot_path.is_some() && !self.screenshot_requested {
            ctx.request_repaint();
        }
        if let Some(path) = self.screenshot_path.clone() {
            if !self.screenshot_requested && self.frames > self.screenshot_delay && !self.busy() {
                self.screenshot_requested = true;
                let started = self.started;
                ctx.request_screenshot(move |image| {
                    save_png(&path, &image);
                    eprintln!("screenshot written after {:.2}s", started.seconds());
                    std::process::exit(0);
                });
            }
        }

        egui::Panel::top("topbar")
            .frame(
                egui::Frame::NONE
                    .fill(style::surface())
                    .inner_margin(egui::Margin::symmetric(16, 9)),
            )
            .show(ui, |ui| self.topbar(ui));

        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(336.0)
            .size_range(320.0..=380.0)
            .frame(
                egui::Frame::NONE
                    .fill(style::surface())
                    .inner_margin(egui::Margin::symmetric(16, 14)),
            )
            .show(ui, |ui| self.sidebar(ui));

        let report = self.report.clone();
        let report_panel = egui::Panel::bottom("report")
            .resizable(true)
            .default_size(150.0)
            .size_range(100.0..=320.0)
            .frame(
                egui::Frame::NONE
                    .fill(style::surface())
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| self.report_panel(ui));
        if report_panel.inner {
            ctx.copy_text(report);
            self.status = "Report copied".into();
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(style::canvas())
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ui, |ui| self.viewport(ui));
    }
}

fn initial_dark(ctx: &egui::Context) -> bool {
    match std::env::var("REMESH_THEME")
        .ok()
        .map(|value| value.to_ascii_lowercase())
        .as_deref()
    {
        Some("dark") => true,
        Some("light") => false,
        _ => ctx.system_theme() == Some(egui::Theme::Dark),
    }
}

fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn fmt_int(value: usize) -> String {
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

fn mesh_topology(mesh: &Mesh) -> (usize, usize) {
    use std::collections::HashMap;
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for triangle in &mesh.tris {
        for i in 0..3 {
            let a = triangle[i];
            let b = triangle[(i + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    let boundary = edges.values().filter(|count| **count == 1).count();
    let nonmanifold = edges.values().filter(|count| **count > 2).count();
    (boundary, nonmanifold)
}

fn gradient_card(
    ui: &mut egui::Ui,
    top: [f32; 3],
    bottom: [f32; 3],
    label: &str,
    selected: bool,
) -> bool {
    let mut clicked = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(90.0, 54.0), Sense::click());
        let painter = ui.painter();
        let bands = 48;
        for index in 0..bands {
            let t = index as f32 / (bands - 1) as f32;
            let color = Color32::from_rgb(
                (bottom[0] + (top[0] - bottom[0]) * t)
                    .clamp(0.0, 1.0)
                    .mul_add(255.0, 0.0) as u8,
                (bottom[1] + (top[1] - bottom[1]) * t)
                    .clamp(0.0, 1.0)
                    .mul_add(255.0, 0.0) as u8,
                (bottom[2] + (top[2] - bottom[2]) * t)
                    .clamp(0.0, 1.0)
                    .mul_add(255.0, 0.0) as u8,
            );
            let band = egui::Rect::from_min_size(
                egui::pos2(
                    rect.left(),
                    rect.top() + rect.height() * index as f32 / bands as f32,
                ),
                egui::vec2(rect.width(), rect.height() / bands as f32 + 1.0),
            );
            painter.rect_filled(band, CornerRadius::ZERO, color);
        }
        mask_round_corners(painter, rect, 8.0, style::surface());
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    style::accent_text()
                } else {
                    style::line_strong()
                },
            ),
            egui::StrokeKind::Inside,
        );
        if selected {
            painter.circle_filled(
                egui::pos2(rect.right() - 10.0, rect.top() + 10.0),
                4.0,
                style::accent_text(),
            );
        }
        if response.clicked() {
            clicked = true;
        }
        ui.add(
            egui::Label::new(style::tracked_job(
                label.to_uppercase(),
                8.0,
                if selected {
                    style::accent_text()
                } else {
                    style::ink_faint()
                },
                0.9,
            ))
            .selectable(false),
        );
    });
    clicked
}

fn mask_round_corners(painter: &egui::Painter, rect: egui::Rect, radius: f32, fill: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (
            rect.left_top(),
            egui::pos2(rect.left() + radius, rect.top() + radius),
            PI,
            PI + FRAC_PI_2,
        ),
        (
            rect.right_top(),
            egui::pos2(rect.right() - radius, rect.top() + radius),
            PI + FRAC_PI_2,
            PI * 2.0,
        ),
        (
            rect.right_bottom(),
            egui::pos2(rect.right() - radius, rect.bottom() - radius),
            0.0,
            FRAC_PI_2,
        ),
        (
            rect.left_bottom(),
            egui::pos2(rect.left() + radius, rect.bottom() - radius),
            FRAC_PI_2,
            PI,
        ),
    ];
    for (corner, center, start, end) in corners {
        let steps = 6;
        let mut previous = center + egui::vec2(radius * start.cos(), radius * start.sin());
        for step in 1..=steps {
            let angle = start + (end - start) * step as f32 / steps as f32;
            let point = center + egui::vec2(radius * angle.cos(), radius * angle.sin());
            painter.add(egui::Shape::convex_polygon(
                vec![corner, previous, point],
                fill,
                Stroke::NONE,
            ));
            previous = point;
        }
    }
}

fn save_png(path: &std::path::Path, image: &egui::ColorImage) {
    let width = image.size[0] as u32;
    let height = image.size[1] as u32;
    let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
    for pixel in &image.pixels {
        rgba.extend_from_slice(&pixel.to_array());
    }
    let file = match std::fs::File::create(path) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("screenshot: {err}");
            return;
        }
    };
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    match encoder.write_header() {
        Ok(mut writer) => {
            let _ = writer.write_image_data(&rgba);
        }
        Err(err) => eprintln!("screenshot header: {err}"),
    }
}

fn quad_to_mesh(label: &str, qm: remesh::QuadMesh) -> Mesh {
    let mut mesh = Mesh {
        label: label.to_string(),
        positions: qm.positions,
        tris: Vec::new(),
        quad_faces: qm.quads,
        ..Default::default()
    };
    for q in &mesh.quad_faces {
        mesh.tris.push([q[0], q[1], q[2]]);
        mesh.tris.push([q[0], q[2], q[3]]);
    }
    mesh
}

fn format_report(stats: &Stats) -> String {
    let manifold = if stats.boundary_edges == 0 && stats.nonmanifold_edges == 0 {
        "watertight, manifold".to_string()
    } else {
        format!(
            "{} boundary edges, {} non-manifold edges",
            stats.boundary_edges, stats.nonmanifold_edges
        )
    };
    let regular_pct = if stats.quads > 0 {
        stats.regular_quads as f32 * 100.0 / stats.quads as f32
    } else {
        0.0
    };
    format!(
        "Voxel dual-quad remesh\n\
         ======================\n\
         quads:      {}\n\
         vertices:   {}\n\
         grid:       {}^3\n\
         voxel:      {:.5}\n\
         time:       {:.3} s\n\
         topology:   {}\n\
         volume:     {:.5}\n\
         edges:      mean {:.5}, max {:.5}\n\
         regularity: {:.0}% ({} of {})\n\
         degenerate: {}\n\
         deviation:  mean {:.5}, max {:.5} (band-limited)\n\
         field:      alignment {:.3}, {} singularities, {} crease verts\n\
         symmetry:   error {:.5}\n",
        stats.quads,
        stats.verts,
        stats.resolution,
        stats.voxel_size,
        stats.seconds,
        manifold,
        stats.volume,
        stats.mean_edge,
        stats.max_edge,
        regular_pct,
        stats.regular_quads,
        stats.quads,
        stats.degenerate_quads,
        stats.deviation_mean,
        stats.deviation_max,
        stats.field_alignment,
        stats.field_singularities,
        stats.field_creases,
        stats.symmetry_error
    )
}

fn format_ai_report(steps: &[Step], stats: &Stats) -> String {
    let mut out = String::from("AI remesh\n=========\n");
    for step in steps {
        out.push_str(&format!(
            "[{}] {}  -  {}\n    plan: {} quads, resolution {}, relax {}\n",
            step.iteration,
            step.planner,
            step.note,
            step.plan.target_quads,
            if step.plan.resolution == 0 {
                "auto".to_string()
            } else {
                step.plan.resolution.to_string()
            },
            step.plan.smooth_iterations
        ));
        if let Some(s) = &step.stats {
            out.push_str(&format!(
                "    result: {} quads, {} boundary, {} degenerate, deviation {:.5}\n",
                s.quads, s.boundary_edges, s.degenerate_quads, s.deviation_mean
            ));
        }
        out.push_str(&format!("    verdict: {}\n", step.verdict));
    }
    out.push_str("\nFinal metrics\n-------------\n");
    out.push_str(&format_report(stats));
    out
}

// Native file dialogs are unavailable on wasm; the web shell supplies files
// through drag-and-drop and downloads through blob URLs.
mod dialogs {
    use std::path::PathBuf;

    #[cfg(feature = "native")]
    pub fn pick_mesh() -> Option<PathBuf> {
        rfd::FileDialog::new()
            .add_filter(
                "3D meshes",
                &[
                    "obj", "glb", "gltf", "usd", "usda", "usdc", "usdz", "fbx", "stl", "ply",
                    "dae", "abc",
                ],
            )
            .add_filter("Wavefront OBJ", &["obj"])
            .pick_file()
    }

    #[cfg(feature = "native")]
    pub fn pick_folder() -> Option<PathBuf> {
        rfd::FileDialog::new().pick_folder()
    }

    #[cfg(feature = "native")]
    pub fn save_file(name: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_file_name(name)
            .add_filter(
                extensions.first().unwrap_or(&"obj").to_uppercase(),
                extensions,
            )
            .save_file()
    }

    #[cfg(not(feature = "native"))]
    pub fn pick_mesh() -> Option<PathBuf> {
        None
    }

    #[cfg(not(feature = "native"))]
    pub fn pick_folder() -> Option<PathBuf> {
        None
    }

    #[cfg(not(feature = "native"))]
    pub fn save_file(_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        None
    }
}
