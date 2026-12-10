// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Our own quad remesher, v0.1.
//!
//! Pipeline: signed distance field on a regular voxel grid -> surface nets
//! (the dual of the grid; every crossed grid edge becomes one quad) ->
//! Laplacian relaxation.
//!
//! This shares no code with Autoremesher. It is the "voxel remesh" tier of
//! quality: uniform quads that follow the grid, watertight, very robust to bad
//! input (open, inverted or inconsistently wound meshes included). Feature
//! preservation and flow alignment come later.

use std::collections::HashMap;

use serde::Serialize;

use crate::math::{v3, Vec3};
use crate::time::Timer;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Approximate number of quads. Used to pick the voxel size when
    /// `resolution` is 0.
    pub target_quads: u32,
    /// Explicit grid resolution along the longest axis. 0 = auto.
    pub resolution: u32,
    pub smooth_iterations: u32,
    /// Mirror the input across this axis (0=X, 1=Y, 2=Z) before remeshing.
    pub symmetry: Option<usize>,
    /// Coarsen flat SDF layers so quads concentrate around detail.
    pub adaptive: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            target_quads: 20_000,
            resolution: 0,
            smooth_iterations: 2,
            symmetry: None,
            adaptive: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Stats {
    pub quads: usize,
    pub verts: usize,
    pub resolution: u32,
    pub voxel_size: f32,
    pub seconds: f32,
    pub boundary_edges: usize,
    pub nonmanifold_edges: usize,
    pub volume: f32,
    /// Edge length statistics over all quad edges, in world units.
    pub mean_edge: f32,
    pub max_edge: f32,
    /// Quads whose four corners are all between 60 and 120 degrees.
    pub regular_quads: usize,
    /// Collapsed slivers: tiny area or a corner under 1 degree.
    pub degenerate_quads: usize,
    /// |SDF| sampled at each output vertex: how far the quad surface sits from
    /// the input surface. Band-limited to 2 voxels.
    pub deviation_mean: f32,
    pub deviation_max: f32,
    /// Mean cross-field alignment across output edges (1.0 = perfectly smooth
    /// flow; sharp features lower it by design).
    pub field_alignment: f32,
    /// Number of edges where the lattice offset jumps too far (singularities).
    pub field_singularities: usize,
    /// Vertices adjacent to a detected sharp feature.
    pub field_creases: usize,
    /// Max mirrored-vertex mismatch in world units (0 when symmetry is off).
    pub symmetry_error: f32,
}

pub struct QuadMesh {
    pub positions: Vec<Vec3>,
    pub quads: Vec<[u32; 4]>,
    pub stats: Stats,
}

const PAD: u32 = 4;
/// Distance splat width, in voxels. Must stay below the padding margin so the
/// band never touches the grid border (which would fake a surface there).
const BAND_VOXELS: f32 = 2.0;
/// Per-axis sub-voxel offsets: axis-aligned surfaces must never land exactly on
/// grid points, and rays must not run exactly along shared triangle edges.
const JITTER: [f32; 3] = [0.317, 0.611, 0.887];
const MAX_RES: u32 = 320;

pub fn remesh(positions: &[Vec3], tris: &[[u32; 3]], params: &Params) -> Result<QuadMesh, String> {
    if positions.is_empty() || tris.is_empty() {
        return Err("Input mesh has no triangles.".into());
    }
    let started = Timer::now();

    // Mirror the source across its bounding-box centre so the extracted SDF is
    // symmetric. This is cheaper and more robust than symmetrising afterwards:
    // the dual contour and crease planes are solved on the combined surface.
    let (work_positions, work_tris) = match params.symmetry {
        Some(axis) => symmetrize_input(positions, tris, axis),
        None => (positions.to_vec(), tris.to_vec()),
    };
    let positions = &work_positions;
    let tris = &work_tris;

    let (min, max) = bounds(positions);
    let extent = max - min;
    let longest = extent.x.max(extent.y).max(extent.z);
    if !longest.is_finite() || longest <= 0.0 {
        return Err("Input mesh has a degenerate bounding box.".into());
    }

    let area = surface_area(positions, tris);
    if area <= 1e-9 {
        return Err("Input mesh has no area.".into());
    }

    // Voxel size from the quad target: quads ~ area / h^2, with slack because a
    // quad mesh counts crossings on all three grid axes.
    let n = if params.resolution > 0 {
        params.resolution.clamp(16, MAX_RES)
    } else {
        let h = (area / params.target_quads.max(50) as f32).sqrt() * 1.2;
        ((longest / h).ceil() as u32 + 2 * PAD).clamp(24, MAX_RES)
    };
    let voxel = longest / (n.saturating_sub(2 * PAD)).max(1) as f32;
    let origin = min
        - v3(
            voxel * (PAD as f32 + JITTER[0]),
            voxel * (PAD as f32 + JITTER[1]),
            voxel * (PAD as f32 + JITTER[2]),
        );

    let field = Sdf::build(positions, tris, origin, voxel, n);

    let (mut vertices, quads, locked) = field.surface_nets(positions, tris, params.adaptive);
    if quads.is_empty() {
        return Err("No surface was extracted. Try a higher resolution.".into());
    }

    if params.smooth_iterations > 0 {
        relax(&mut vertices, &quads, params.smooth_iterations, &locked);
    }

    let topo = topology(&vertices, &quads);
    let (deviation_mean, deviation_max) = field.deviation(&vertices);

    // Cross-field alignment on the result is a cheap, meaningful quality
    // signal: it tells the artist how coherent the quad flow is.
    let field_tris = quad_triangles(&quads);
    let spacing = topo.mean_edge.max(1e-4);
    let field = crate::field::FrameField::build(&vertices, &field_tris, spacing, 0.5, 8, 2);
    let aligned = field.alignment();
    let singularities = field.singularities();
    let creases = field.crease_count();

    let stats = Stats {
        quads: quads.len(),
        verts: vertices.len(),
        resolution: n,
        voxel_size: voxel,
        seconds: started.seconds(),
        boundary_edges: topo.boundary,
        nonmanifold_edges: topo.nonmanifold,
        volume: topo.volume,
        mean_edge: topo.mean_edge,
        max_edge: topo.max_edge,
        regular_quads: topo.regular,
        degenerate_quads: topo.degenerate,
        deviation_mean,
        deviation_max,
        field_alignment: aligned,
        field_singularities: singularities,
        field_creases: creases,
        symmetry_error: params
            .symmetry
            .map(|axis| symmetry_error(&vertices, axis, voxel))
            .unwrap_or(0.0),
    };

    Ok(QuadMesh {
        positions: vertices,
        quads,
        stats,
    })
}

fn quad_triangles(quads: &[[u32; 4]]) -> Vec<[u32; 3]> {
    let mut tris = Vec::with_capacity(quads.len() * 2);
    for q in quads {
        tris.push([q[0], q[1], q[2]]);
        tris.push([q[0], q[2], q[3]]);
    }
    tris
}

fn bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    let mut min = v3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in points {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }
    (min, max)
}

/// Duplicate a mesh with its mirror across the bounding-box centre plane.
fn symmetrize_input(
    positions: &[Vec3],
    tris: &[[u32; 3]],
    axis: usize,
) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let (min, max) = bounds(positions);
    let center = (min + max) * 0.5;
    let mut out = positions.to_vec();
    let offset = positions.len() as u32;
    for p in positions {
        let mut mirrored = *p;
        match axis {
            0 => mirrored.x = 2.0 * center.x - p.x,
            1 => mirrored.y = 2.0 * center.y - p.y,
            _ => mirrored.z = 2.0 * center.z - p.z,
        }
        out.push(mirrored);
    }
    let mut faces = tris.to_vec();
    for t in tris {
        faces.push([t[0] + offset, t[2] + offset, t[1] + offset]);
    }
    (out, faces)
}

/// Maximum mirrored-vertex mismatch, measured with a spatial hash on the two
/// axes perpendicular to the mirror plane.
fn symmetry_error(vertices: &[Vec3], axis: usize, voxel: f32) -> f32 {
    if vertices.is_empty() {
        return 0.0;
    }
    let mut lo = vertices[0];
    let mut hi = vertices[0];
    for p in vertices {
        lo = lo.min_comp(*p);
        hi = hi.max_comp(*p);
    }
    let center = (lo + hi) * 0.5;
    let cell = voxel.max(1e-4);
    let mut buckets: HashMap<(i32, i32), Vec<f32>> = HashMap::new();
    for p in vertices {
        let key = match axis {
            0 => ((p.y / cell).floor() as i32, (p.z / cell).floor() as i32),
            1 => ((p.x / cell).floor() as i32, (p.z / cell).floor() as i32),
            _ => ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32),
        };
        let value = match axis {
            0 => p.x,
            1 => p.y,
            _ => p.z,
        };
        buckets.entry(key).or_default().push(value);
    }
    let mut worst = 0.0f32;
    for p in vertices {
        let key = match axis {
            0 => ((p.y / cell).floor() as i32, (p.z / cell).floor() as i32),
            1 => ((p.x / cell).floor() as i32, (p.z / cell).floor() as i32),
            _ => ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32),
        };
        let value = match axis {
            0 => p.x,
            1 => p.y,
            _ => p.z,
        };
        let mirror = match axis {
            0 => 2.0 * center.x - value,
            1 => 2.0 * center.y - value,
            _ => 2.0 * center.z - value,
        };
        if let Some(list) = buckets.get(&key) {
            let nearest = list
                .iter()
                .map(|v| (v - mirror).abs())
                .fold(f32::INFINITY, f32::min);
            worst = worst.max(nearest.min(cell * 2.0));
        }
    }
    worst
}

fn surface_area(points: &[Vec3], tris: &[[u32; 3]]) -> f32 {
    let mut area = 0.0;
    for t in tris {
        let a = points[t[0] as usize];
        let b = points[t[1] as usize];
        let c = points[t[2] as usize];
        area += 0.5 * (b - a).cross(c - a).length();
    }
    area
}

// ---------------------------------------------------------------------------
// Signed distance field
// ---------------------------------------------------------------------------

struct Sdf {
    values: Vec<f32>,
    /// Closest input triangle per grid point, used for Hermite (QEF) data.
    closest_tri: Vec<u32>,
    /// Unit normals of the input triangles.
    tri_normals: Vec<Vec3>,
    n: u32,
    origin: Vec3,
    voxel: f32,
}

impl Sdf {
    fn build(points: &[Vec3], tris: &[[u32; 3]], origin: Vec3, voxel: f32, n: u32) -> Sdf {
        let total = (n * n * n) as usize;
        let band = BAND_VOXELS * voxel;

        // Inside/outside from ray parity along X. Winding-independent, so
        // inverted and inconsistently wound meshes still work.
        let inside = parity_inside(points, tris, origin, voxel, n);

        let mut values = vec![0.0f32; total];
        for (idx, flag) in inside.iter().enumerate() {
            values[idx] = if *flag { -band } else { band };
        }

        let tri_normals: Vec<Vec3> = tris
            .iter()
            .map(|t| {
                let a = points[t[0] as usize];
                let b = points[t[1] as usize];
                let c = points[t[2] as usize];
                (b - a).cross(c - a).normalize()
            })
            .collect();

        // Splat exact distances from every triangle into the narrow band.
        let mut sdf = Sdf {
            values,
            closest_tri: vec![u32::MAX; total],
            tri_normals,
            n,
            origin,
            voxel,
        };

        for (ti, t) in tris.iter().enumerate() {
            let a = points[t[0] as usize];
            let b = points[t[1] as usize];
            let c = points[t[2] as usize];
            if (b - a).cross(c - a).length() < 1e-12 {
                continue;
            }

            let lo = sdf.cell_index(a.min_comp(b).min_comp(c) - Vec3::ONE * band);
            let hi = sdf.cell_index(a.max_comp(b).max_comp(c) + Vec3::ONE * band);
            for k in lo.2..=hi.2 {
                for j in lo.1..=hi.1 {
                    for i in lo.0..=hi.0 {
                        let p = sdf.point(i, j, k);
                        let (dist, _) = closest_point_on_triangle(p, a, b, c);
                        if dist > band {
                            continue;
                        }
                        let idx = sdf.index(i, j, k) as usize;
                        if dist < sdf.values[idx].abs() {
                            sdf.values[idx] = if inside[idx] { -dist } else { dist };
                            sdf.closest_tri[idx] = ti as u32;
                        }
                    }
                }
            }
        }

        sdf
    }

    fn index(&self, i: u32, j: u32, k: u32) -> u32 {
        i + self.n * (j + self.n * k)
    }

    fn point(&self, i: u32, j: u32, k: u32) -> Vec3 {
        self.origin + v3(i as f32, j as f32, k as f32) * self.voxel
    }

    /// Clamp a world position to the nearest grid coordinates.
    fn cell_index(&self, p: Vec3) -> (u32, u32, u32) {
        let f = (p - self.origin) / self.voxel;
        let max = self.n - 1;
        (
            f.x.round().clamp(0.0, max as f32) as u32,
            f.y.round().clamp(0.0, max as f32) as u32,
            f.z.round().clamp(0.0, max as f32) as u32,
        )
    }

    fn value(&self, i: u32, j: u32, k: u32) -> f32 {
        self.values[self.index(i, j, k) as usize]
    }

    /// Trilinear lookup, clamped at the grid border.
    fn sample(&self, p: Vec3) -> f32 {
        let max = (self.n - 1) as f32;
        let f = (p - self.origin) / self.voxel;
        let x = f.x.clamp(0.0, max);
        let y = f.y.clamp(0.0, max);
        let z = f.z.clamp(0.0, max);

        let i = (x.floor() as u32).min(self.n - 1);
        let j = (y.floor() as u32).min(self.n - 1);
        let k = (z.floor() as u32).min(self.n - 1);
        let i1 = (i + 1).min(self.n - 1);
        let j1 = (j + 1).min(self.n - 1);
        let k1 = (k + 1).min(self.n - 1);
        let tx = x - i as f32;
        let ty = y - j as f32;
        let tz = z - k as f32;

        let c00 = lerp(self.value(i, j, k), self.value(i1, j, k), tx);
        let c10 = lerp(self.value(i, j1, k), self.value(i1, j1, k), tx);
        let c01 = lerp(self.value(i, j, k1), self.value(i1, j, k1), tx);
        let c11 = lerp(self.value(i, j1, k1), self.value(i1, j1, k1), tx);

        lerp(lerp(c00, c10, ty), lerp(c01, c11, ty), tz)
    }

    /// How far the extracted surface sits from the input surface, per vertex.
    fn deviation(&self, vertices: &[Vec3]) -> (f32, f32) {
        if vertices.is_empty() {
            return (0.0, 0.0);
        }
        let mut sum = 0.0;
        let mut max = 0.0f32;
        for v in vertices {
            let d = self.sample(*v).abs();
            sum += d;
            max = max.max(d);
        }
        (sum / vertices.len() as f32, max)
    }

    /// Hermite planes for a crossing point: exact triangle points + normals.
    /// The search covers one grid point beyond the cell: an edge cell's eight
    /// corners can all be closest to the same face, missing the other crease
    /// plane. Two crossing planes make the QEF land on their intersection.
    fn collect_planes(
        &self,
        cell: (u32, u32, u32),
        axes: &[Vec<u32>; 3],
        p: Vec3,
        points: &[Vec3],
        tris: &[[u32; 3]],
        out: &mut Vec<(Vec3, Vec3, f32)>,
    ) {
        let (i, j, k) = cell;
        let mut seen: Vec<u32> = Vec::with_capacity(32);
        let limit = (axes[0].len() - 1) as u32;
        for dj in j.saturating_sub(1)..=(j + 2).min(limit) {
            for di in i.saturating_sub(1)..=(i + 2).min(limit) {
                for dk in k.saturating_sub(1)..=(k + 2).min(limit) {
                    let tri = self.closest_tri[self.index(
                        axes[0][di as usize],
                        axes[1][dj as usize],
                        axes[2][dk as usize],
                    ) as usize];
                    if tri == u32::MAX || seen.contains(&tri) {
                        continue;
                    }
                    seen.push(tri);
                    let t = tris[tri as usize];
                    let (a, b, c) = (
                        points[t[0] as usize],
                        points[t[1] as usize],
                        points[t[2] as usize],
                    );
                    let (dist, closest) = closest_point_on_triangle(p, a, b, c);
                    if dist > self.voxel * 1.5 {
                        continue;
                    }
                    let normal = self.tri_normals[tri as usize];
                    if normal.length() < 0.5 {
                        continue;
                    }
                    out.push((normal, closest, 1.0));
                }
            }
        }

        // A wide spread of normals means a crease/corner cell. Weighting the
        // planes up makes the QEF prefer their intersection.
        let feature = out
            .iter()
            .any(|(n1, _, _)| out.iter().any(|(n2, _, _)| n1.dot(*n2) < FEATURE_COS));
        if feature {
            for plane in out.iter_mut() {
                plane.2 = 3.0;
            }
        }
    }

    /// Keep grid layers where the SDF bends; skip flat layers so voxels are
    /// larger there. The same axis lists are used for every direction, so the
    /// resulting non-uniform grid stays watertight.
    fn active_axes(&self) -> [Vec<u32>; 3] {
        let n = self.n;
        let mut axes = [Vec::new(), Vec::new(), Vec::new()];
        for axis in 0..3 {
            for index in 0..n {
                let keep = if index == 0 || index == n - 1 || index % 4 == 0 {
                    true
                } else {
                    let before = index - 1;
                    let after = index + 1;
                    let mut curvature = 0.0f32;
                    let mut samples = 0usize;
                    for b in 0..n {
                        for c in 0..n {
                            let (v0, v1, v2) = match axis {
                                0 => (
                                    self.value(before, b, c),
                                    self.value(index, b, c),
                                    self.value(after, b, c),
                                ),
                                1 => (
                                    self.value(b, before, c),
                                    self.value(b, index, c),
                                    self.value(b, after, c),
                                ),
                                _ => (
                                    self.value(b, c, before),
                                    self.value(b, c, index),
                                    self.value(b, c, after),
                                ),
                            };
                            curvature += (v0 - 2.0 * v1 + v2).abs();
                            samples += 1;
                        }
                    }
                    let average = curvature / samples.max(1) as f32;
                    average > self.voxel * 0.04
                };
                if keep {
                    axes[axis].push(index);
                }
            }
        }
        axes
    }

    /// One QEF vertex per sign-changing cell; one quad per sign-changing edge.
    /// `adaptive` coarsens flat layers of the grid (density mask).
    fn surface_nets(
        &self,
        points: &[Vec3],
        tris: &[[u32; 3]],
        adaptive: bool,
    ) -> (Vec<Vec3>, Vec<[u32; 4]>, Vec<bool>) {
        let identity: [Vec<u32>; 3] = [
            (0..self.n).collect(),
            (0..self.n).collect(),
            (0..self.n).collect(),
        ];
        let axes = if adaptive {
            self.active_axes()
        } else {
            identity
        };
        let cx = axes[0].len() as u32 - 1;
        let cy = axes[1].len() as u32 - 1;
        let cz = axes[2].len() as u32 - 1;
        let cell_count = (cx * cy * cz) as usize;
        let mut cell_vertex: Vec<u32> = vec![u32::MAX; cell_count];
        let mut vertices: Vec<Vec3> = Vec::new();
        let mut locked: Vec<bool> = Vec::new();

        let value = |i: u32, j: u32, k: u32| {
            self.value(
                axes[0][i as usize],
                axes[1][j as usize],
                axes[2][k as usize],
            )
        };
        let point = |i: u32, j: u32, k: u32| {
            self.point(
                axes[0][i as usize],
                axes[1][j as usize],
                axes[2][k as usize],
            )
        };

        const CORNERS: [[u32; 3]; 8] = [
            [0, 0, 0],
            [1, 0, 0],
            [1, 1, 0],
            [0, 1, 0],
            [0, 0, 1],
            [1, 0, 1],
            [1, 1, 1],
            [0, 1, 1],
        ];
        const EDGES: [[usize; 2]; 12] = [
            [0, 1],
            [1, 2],
            [2, 3],
            [3, 0],
            [4, 5],
            [5, 6],
            [6, 7],
            [7, 4],
            [0, 4],
            [1, 5],
            [2, 6],
            [3, 7],
        ];

        for k in 0..cz {
            for j in 0..cy {
                for i in 0..cx {
                    let mut values = [0.0f32; 8];
                    let mut inside = 0u32;
                    for (c, off) in CORNERS.iter().enumerate() {
                        values[c] = value(i + off[0], j + off[1], k + off[2]);
                        if values[c] < 0.0 {
                            inside += 1;
                        }
                    }
                    if inside == 0 || inside == 8 {
                        continue;
                    }

                    let mut sum = Vec3::ZERO;
                    let mut crossings = 0.0f32;
                    let mut planes: Vec<(Vec3, Vec3, f32)> = Vec::new();
                    for [a, b] in EDGES {
                        let (va, vb) = (values[a], values[b]);
                        if (va < 0.0) == (vb < 0.0) {
                            continue;
                        }
                        let t = va / (va - vb);
                        let pa = point(i + CORNERS[a][0], j + CORNERS[a][1], k + CORNERS[a][2]);
                        let pb = point(i + CORNERS[b][0], j + CORNERS[b][1], k + CORNERS[b][2]);
                        let crossing = pa.lerp(pb, t);
                        sum = sum + crossing;
                        crossings += 1.0;
                        self.collect_planes((i, j, k), &axes, crossing, points, tris, &mut planes);
                    }
                    if crossings == 0.0 {
                        continue;
                    }
                    let centroid = sum / crossings;
                    let feature = planes.iter().any(|(_, _, w)| *w > 1.0);
                    let position = match qef_solve(&planes, centroid) {
                        Some(p) => clamp_to_cell(p, point(i, j, k), self.voxel),
                        None => centroid,
                    };
                    let idx = (i + cx * (j + cy * k)) as usize;
                    cell_vertex[idx] = vertices.len() as u32;
                    vertices.push(position);
                    locked.push(feature);
                }
            }
        }

        let mut quads: Vec<[u32; 4]> = Vec::new();
        for k in 1..cz {
            for j in 1..cy {
                for i in 0..cx {
                    let d0 = value(i, j, k);
                    let d1 = value(i + 1, j, k);
                    if (d0 < 0.0) == (d1 < 0.0) {
                        continue;
                    }
                    let cells4 = [(i, j - 1, k - 1), (i, j, k - 1), (i, j, k), (i, j - 1, k)];
                    if let Some(quad) = make_quad(
                        &cells4,
                        &cell_vertex,
                        (cx, cy),
                        v3(1.0, 0.0, 0.0),
                        d0,
                        &vertices,
                    ) {
                        quads.push(quad);
                    }
                }
            }
        }
        for k in 1..cz {
            for j in 0..cy {
                for i in 1..cx {
                    let d0 = value(i, j, k);
                    let d1 = value(i, j + 1, k);
                    if (d0 < 0.0) == (d1 < 0.0) {
                        continue;
                    }
                    let cells4 = [(i, j, k - 1), (i - 1, j, k - 1), (i - 1, j, k), (i, j, k)];
                    if let Some(quad) = make_quad(
                        &cells4,
                        &cell_vertex,
                        (cx, cy),
                        v3(0.0, 1.0, 0.0),
                        d0,
                        &vertices,
                    ) {
                        quads.push(quad);
                    }
                }
            }
        }
        for k in 0..cz {
            for j in 1..cy {
                for i in 1..cx {
                    let d0 = value(i, j, k);
                    let d1 = value(i, j, k + 1);
                    if (d0 < 0.0) == (d1 < 0.0) {
                        continue;
                    }
                    let cells4 = [(i, j - 1, k), (i, j, k), (i - 1, j, k), (i - 1, j - 1, k)];
                    if let Some(quad) = make_quad(
                        &cells4,
                        &cell_vertex,
                        (cx, cy),
                        v3(0.0, 0.0, 1.0),
                        d0,
                        &vertices,
                    ) {
                        quads.push(quad);
                    }
                }
            }
        }

        (vertices, quads, locked)
    }
}

/// Cosine of the dihedral angle above which a cell is treated as a feature.
const FEATURE_COS: f32 = 0.5; // 60 degrees

/// Solve Σ w·(nᵢ·(x−pᵢ))² = 0 with a regularized 3×3 normal system.
/// Returns `None` for ill-conditioned cells so the caller can use the centroid.
fn qef_solve(planes: &[(Vec3, Vec3, f32)], fallback: Vec3) -> Option<Vec3> {
    if planes.len() < 3 {
        return None;
    }
    let mut ata = [[0.0f32; 3]; 3];
    let mut atb = [0.0f32; 3];
    let mut btb = 0.0f32;
    for (normal, point, weight) in planes {
        let w = *weight;
        let d = normal.dot(*point);
        btb += w * d * d;
        for r in 0..3 {
            let a = [normal.x, normal.y, normal.z][r];
            atb[r] += w * a * d;
            for c in 0..3 {
                let b = [normal.x, normal.y, normal.z][c];
                ata[r][c] += w * a * b;
            }
        }
    }
    // Levenberg-style damping keeps flat cells (three coplanar planes) finite
    // and pulls the answer toward the surface-nets centroid.
    let scale = (btb / planes.len() as f32).max(1.0);
    let lambda = 1e-4 * scale;
    let f = [fallback.x, fallback.y, fallback.z];
    for r in 0..3 {
        ata[r][r] += lambda;
        atb[r] += lambda * f[r];
    }

    solve_symmetric_3x3(ata, atb)
}

/// Gaussian elimination with partial pivoting for a symmetric 3×3 system.
fn solve_symmetric_3x3(mut a: [[f32; 3]; 3], mut b: [f32; 3]) -> Option<Vec3> {
    let scale = a[0][0].abs().max(a[1][1].abs()).max(a[2][2].abs());
    if scale < 1e-12 {
        return None;
    }
    for col in 0..3 {
        let mut pivot = col;
        for row in col + 1..3 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < scale * 1e-5 {
            return None;
        }
        if pivot != col {
            a.swap(col, pivot);
            b.swap(col, pivot);
        }
        for row in col + 1..3 {
            let factor = a[row][col] / a[col][col];
            for c in col..3 {
                a[row][c] -= factor * a[col][c];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0f32; 3];
    for row in (0..3).rev() {
        let mut value = b[row];
        for c in row + 1..3 {
            value -= a[row][c] * x[c];
        }
        x[row] = value / a[row][row];
    }
    if x.iter().all(|v| v.is_finite()) {
        Some(v3(x[0], x[1], x[2]))
    } else {
        None
    }
}

/// Keep the minimizer within its cell (plus a small margin) so crease vertices
/// cannot escape and invert neighbouring quads.
fn clamp_to_cell(p: Vec3, base: Vec3, voxel: f32) -> Vec3 {
    // Adaptive layers can be several voxels wide, so use a generous margin.
    let lo = base - Vec3::ONE * voxel * 0.25;
    let hi = base + Vec3::ONE * voxel * 4.0;
    v3(
        p.x.clamp(lo.x, hi.x),
        p.y.clamp(lo.y, hi.y),
        p.z.clamp(lo.z, hi.z),
    )
}

/// Even-odd ray classification along X, one ray per grid line.
fn parity_inside(
    points: &[Vec3],
    tris: &[[u32; 3]],
    origin: Vec3,
    voxel: f32,
    n: u32,
) -> Vec<bool> {
    let lines = (n * n) as usize;
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); lines];

    // Bucket each triangle by the (y, z) grid points its projection covers.
    for (ti, t) in tris.iter().enumerate() {
        let a = points[t[0] as usize];
        let b = points[t[1] as usize];
        let c = points[t[2] as usize];
        let det = (b.y - a.y) * (c.z - a.z) - (b.z - a.z) * (c.y - a.y);
        if det.abs() < 1e-14 {
            continue; // parallel to the ray: no crossing
        }
        let ymin = a.y.min(b.y).min(c.y);
        let ymax = a.y.max(b.y).max(c.y);
        let zmin = a.z.min(b.z).min(c.z);
        let zmax = a.z.max(b.z).max(c.z);

        let j0 = cell_coord(ymin, origin.y, voxel, n);
        let j1 = cell_coord(ymax, origin.y, voxel, n);
        let k0 = cell_coord(zmin, origin.z, voxel, n);
        let k1 = cell_coord(zmax, origin.z, voxel, n);
        for k in k0..=k1 {
            for j in j0..=j1 {
                buckets[(j + n * k) as usize].push(ti as u32);
            }
        }
    }

    let mut inside = vec![false; (n * n * n) as usize];
    let mut hits: Vec<f32> = Vec::new();

    for k in 0..n {
        let z = origin.z + k as f32 * voxel;
        for j in 0..n {
            let y = origin.y + j as f32 * voxel;
            hits.clear();
            for &ti in &buckets[(j + n * k) as usize] {
                let t = tris[ti as usize];
                let a = points[t[0] as usize];
                let b = points[t[1] as usize];
                let c = points[t[2] as usize];

                let det = (b.y - a.y) * (c.z - a.z) - (b.z - a.z) * (c.y - a.y);
                if det.abs() < 1e-14 {
                    continue;
                }
                let u = ((y - a.y) * (c.z - a.z) - (z - a.z) * (c.y - a.y)) / det;
                let v = ((b.y - a.y) * (z - a.z) - (b.z - a.z) * (y - a.y)) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    hits.push(a.x + u * (b.x - a.x) + v * (c.x - a.x));
                }
            }
            if hits.is_empty() {
                continue;
            }
            hits.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));

            // A ray grazing a shared triangle edge can report the same crossing
            // twice; merge those so parity stays correct.
            let eps = voxel * 1e-3;
            let mut deduped: Vec<f32> = Vec::with_capacity(hits.len());
            for &hit in &hits {
                if deduped
                    .last()
                    .map_or(true, |&last| (hit - last).abs() > eps)
                {
                    deduped.push(hit);
                }
            }

            let mut cursor = 0usize;
            let mut crossings = 0usize;
            for i in 0..n {
                let x = origin.x + i as f32 * voxel;
                while cursor < deduped.len() && deduped[cursor] < x {
                    cursor += 1;
                    crossings += 1;
                }
                let idx = (i + n * (j + n * k)) as usize;
                inside[idx] = crossings % 2 == 1;
            }
        }
    }

    inside
}

fn cell_coord(world: f32, origin: f32, voxel: f32, n: u32) -> u32 {
    let f = ((world - origin) / voxel).floor();
    f.clamp(0.0, (n - 1) as f32) as u32
}

fn make_quad(
    cells4: &[(u32, u32, u32); 4],
    cell_vertex: &[u32],
    dims: (u32, u32),
    axis: Vec3,
    d0: f32,
    vertices: &[Vec3],
) -> Option<[u32; 4]> {
    let mut quad = [0u32; 4];
    for (slot, (i, j, k)) in cells4.iter().enumerate() {
        let idx = (i + dims.0 * (j + dims.1 * k)) as usize;
        let v = cell_vertex[idx];
        if v == u32::MAX {
            return None;
        }
        quad[slot] = v;
    }

    // Orient the quad along the edge's inside -> outside direction.
    let outward = if d0 < 0.0 { axis } else { axis * -1.0 };
    let p1 = vertices[quad[0] as usize];
    let p2 = vertices[quad[1] as usize];
    let p3 = vertices[quad[2] as usize];
    if (p2 - p1).cross(p3 - p1).dot(outward) < 0.0 {
        quad.reverse();
    }
    Some(quad)
}

// ---------------------------------------------------------------------------
// Relaxation and topology checks
// ---------------------------------------------------------------------------

fn relax(vertices: &mut [Vec3], quads: &[[u32; 4]], iterations: u32, locked: &[bool]) {
    if vertices.is_empty() {
        return;
    }
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); vertices.len()];
    for q in quads {
        for i in 0..4 {
            adjacency[q[i] as usize].push(q[(i + 1) % 4]);
            adjacency[q[(i + 1) % 4] as usize].push(q[i]);
        }
    }
    let mut scratch = vertices.to_vec();
    for _ in 0..iterations {
        for (idx, neighbours) in adjacency.iter().enumerate() {
            // Feature vertices are pinned so Laplacian passes cannot round off
            // corners and creases recovered by the QEF step.
            if locked.get(idx).copied().unwrap_or(false) || neighbours.is_empty() {
                scratch[idx] = vertices[idx];
                continue;
            }
            let mut sum = Vec3::ZERO;
            for nb in neighbours {
                sum = sum + vertices[*nb as usize];
            }
            let avg = sum / neighbours.len() as f32;
            scratch[idx] = vertices[idx].lerp(avg, 0.5);
        }
        vertices.copy_from_slice(&scratch);
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

struct Topology {
    boundary: usize,
    nonmanifold: usize,
    volume: f32,
    mean_edge: f32,
    max_edge: f32,
    regular: usize,
    degenerate: usize,
}

fn topology(vertices: &[Vec3], quads: &[[u32; 4]]) -> Topology {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::with_capacity(quads.len() * 4);
    for q in quads {
        for i in 0..4 {
            let a = q[i];
            let b = q[(i + 1) % 4];
            let key = if a < b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    let boundary = edges.values().filter(|c| **c == 1).count();
    let nonmanifold = edges.values().filter(|c| **c > 2).count();

    let mut edge_sum = 0.0f64;
    let mut edge_count = 0usize;
    let mut max_edge = 0.0f32;
    let mut per_quad: Vec<(f32, f32, bool)> = Vec::with_capacity(quads.len());

    for q in quads {
        let p = [
            vertices[q[0] as usize],
            vertices[q[1] as usize],
            vertices[q[2] as usize],
            vertices[q[3] as usize],
        ];

        for i in 0..4 {
            let len = (p[(i + 1) % 4] - p[i]).length();
            edge_sum += len as f64;
            edge_count += 1;
            max_edge = max_edge.max(len);
        }

        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5
            + (p[2] - p[0]).cross(p[3] - p[0]).length() * 0.5;

        let mut min_angle = f32::MAX;
        let mut regular = true;
        for i in 0..4 {
            let prev = p[(i + 3) % 4] - p[i];
            let next = p[(i + 1) % 4] - p[i];
            let a = prev.normalize();
            let b = next.normalize();
            let angle = a.dot(b).clamp(-1.0, 1.0).acos().to_degrees();
            min_angle = min_angle.min(angle);
            if !(60.0..=120.0).contains(&angle) {
                regular = false;
            }
        }
        per_quad.push((min_angle, area, regular));
    }

    let mean_edge = if edge_count > 0 {
        (edge_sum / edge_count as f64) as f32
    } else {
        0.0
    };

    let mut regular_count = 0;
    let mut degenerate = 0;
    let min_area = (mean_edge * mean_edge) * 1e-4;
    for (min_angle, area, regular) in per_quad {
        if regular {
            regular_count += 1;
        }
        if min_angle < 1.0 || area < min_area {
            degenerate += 1;
        }
    }

    let mut volume = 0.0;
    for q in quads {
        let a = vertices[q[0] as usize];
        let b = vertices[q[1] as usize];
        let c = vertices[q[2] as usize];
        let d = vertices[q[3] as usize];
        volume += a.dot(b.cross(c)) / 6.0;
        volume += a.dot(c.cross(d)) / 6.0;
    }

    Topology {
        boundary,
        nonmanifold,
        volume,
        mean_edge,
        max_edge,
        regular: regular_count,
        degenerate,
    }
}

// ---------------------------------------------------------------------------
// Geometry kernel
// ---------------------------------------------------------------------------

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f32, Vec3) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ((p - a).length(), a);
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return ((p - b).length(), b);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = a + ab * v;
        return ((p - q).length(), q);
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return ((p - c).length(), c);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = a + ac * w;
        return ((p - q).length(), q);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = b + (c - b) * w;
        return ((p - q).length(), q);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = a + ab * v + ac * w;
    ((p - q).length(), q)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(segments: u32, rings: u32, radius: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        for r in 0..=rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..segments {
                let theta = s as f32 / segments as f32 * std::f32::consts::TAU;
                positions.push(v3(
                    phi.sin() * theta.cos() * radius,
                    phi.cos() * radius,
                    phi.sin() * theta.sin() * radius,
                ));
            }
        }
        let mut tris = Vec::new();
        for r in 0..rings {
            for s in 0..segments {
                let a = r * segments + s;
                let b = r * segments + (s + 1) % segments;
                let c = (r + 1) * segments + (s + 1) % segments;
                let d = (r + 1) * segments + s;
                tris.push([a, b, c]);
                tris.push([a, c, d]);
            }
        }
        (positions, tris)
    }

    #[test]
    fn remeshes_a_sphere_into_manifold_quads() {
        let (positions, tris) = sphere(64, 32, 0.5);
        let out = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 2_000,
                resolution: 0,
                smooth_iterations: 2,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("remesh should succeed");

        assert!(
            out.quads.len() > 900 && out.quads.len() < 4_500,
            "auto resolution should land near the 2000 target, got {}",
            out.quads.len()
        );
        assert_eq!(out.stats.nonmanifold_edges, 0, "quads must stay manifold");
        assert_eq!(
            out.stats.boundary_edges, 0,
            "closed input must give closed output"
        );
        assert!(out.stats.volume > 0.0, "winding must point outwards");
        assert!(
            (out.stats.volume - 0.523).abs() < 0.15,
            "volume {} should stay near a unit sphere's 0.523",
            out.stats.volume
        );
        for p in &out.positions {
            assert!(p.x.is_finite() && p.y.is_finite() && p.z.is_finite());
        }
    }

    #[test]
    fn inverted_input_still_gives_outward_quads() {
        let (positions, mut tris) = sphere(48, 24, 0.5);
        for t in &mut tris {
            t.swap(1, 2);
        }
        let out = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 1_500,
                resolution: 0,
                smooth_iterations: 1,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("inverted input should still remesh");
        assert!(out.stats.volume > 0.0, "output must stay outward-facing");
        assert_eq!(out.stats.boundary_edges, 0);
    }

    #[test]
    fn sharp_cube_stays_closed() {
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
        // Deliberately inconsistent winding: robust classification must not care.
        let tris: Vec<[u32; 3]> = vec![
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
        let out = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 1_500,
                resolution: 24,
                smooth_iterations: 1,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("cube should remesh");
        assert!(out.quads.len() > 100);
        assert_eq!(out.stats.boundary_edges, 0, "cube must stay watertight");
        assert_eq!(out.stats.nonmanifold_edges, 0);
        assert!(
            (out.stats.volume - 1.0).abs() < 0.15,
            "cube volume {}, expected about 1.0",
            out.stats.volume
        );
    }

    #[test]
    fn qef_keeps_cube_corners_and_area() {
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
        let tris: Vec<[u32; 3]> = vec![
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
        let out = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 1_500,
                resolution: 64,
                smooth_iterations: 0,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("cube should remesh");
        let mut area = 0.0f32;
        for q in &out.quads {
            let (a, b, c, d) = (
                out.positions[q[0] as usize],
                out.positions[q[1] as usize],
                out.positions[q[2] as usize],
                out.positions[q[3] as usize],
            );
            area += 0.5 * (c - a).cross(d - b).length();
        }
        let error = (area - 6.0).abs() / 6.0;
        // Voxel extraction still chamfers corners; QEF keeps the error small
        // and makes it converge quickly with resolution (4.7% at 24³).
        assert!(
            error < 0.02,
            "QEF should keep cube area within 2%, got {:.3}%",
            error * 100.0
        );
        assert!(
            out.stats.deviation_mean < 0.001,
            "QEF vertices should sit on the input surface"
        );
    }

    #[test]
    fn adaptive_grid_reduces_quads_on_a_flat_cube() {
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
        let tris: Vec<[u32; 3]> = vec![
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
        let uniform = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 2_000,
                resolution: 24,
                smooth_iterations: 1,
                symmetry: None,
                adaptive: false,
            },
        )
        .expect("uniform remesh");
        let adaptive = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 2_000,
                resolution: 24,
                smooth_iterations: 1,
                symmetry: None,
                adaptive: true,
            },
        )
        .expect("adaptive remesh");
        eprintln!(
            "quads: uniform {}, adaptive {}",
            uniform.quads.len(),
            adaptive.quads.len()
        );
        assert!(adaptive.quads.len() < uniform.quads.len());
        assert_eq!(
            adaptive.stats.boundary_edges, 0,
            "adaptive grid must stay watertight"
        );
    }

    #[test]
    fn symmetry_option_produces_a_mirrored_mesh() {
        let (mut positions, tris) = sphere(32, 16, 0.5);
        // Break the symmetry of the source.
        positions[0] = positions[0] + v3(0.12, 0.05, -0.07);
        let out = remesh(
            &positions,
            &tris,
            &Params {
                target_quads: 3_000,
                resolution: 0,
                smooth_iterations: 1,
                symmetry: Some(0),
                adaptive: false,
            },
        )
        .expect("symmetric remesh");
        // Bounding box centre of the output is the mirror plane.
        let mut lo = out.positions[0];
        let mut hi = out.positions[0];
        for p in &out.positions {
            lo = lo.min_comp(*p);
            hi = hi.max_comp(*p);
        }
        let center_x = (lo.x + hi.x) * 0.5;
        let mut matched = 0usize;
        for p in &out.positions {
            let mirror = 2.0 * center_x - p.x;
            if out.positions.iter().any(|q| {
                (q.x - mirror).abs() < 0.05 && (q.y - p.y).abs() < 0.05 && (q.z - p.z).abs() < 0.05
            }) {
                matched += 1;
            }
        }
        let ratio = matched as f32 / out.positions.len() as f32;
        eprintln!("symmetry match ratio: {:.3}", ratio);
        assert!(ratio > 0.9, "remesh should be symmetric, got {ratio:.3}");
    }

    #[test]
    fn rejects_empty_input() {
        assert!(remesh(&[], &[], &Params::default()).is_err());
    }
}
