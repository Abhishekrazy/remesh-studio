//! 4-RoSy orientation + 4-PoSy position fields for field-aligned quad remeshing.
//!
//! Based on the local solvers of "Instant Field-Aligned Meshes" (Jakob et al.,
//! SIGGRAPH Asia 2015, BSD-style license). We deliberately implement only the
//! local Gauss-Seidel stages here; hierarchy, singularity cancellation and quad
//! tracing live in later stages. See docs/RESEARCH.md for citations.
//!
//! The orientation field is a cross field: four equivalent directions per
//! vertex, encoded as one representative tangent vector. Comparing rotated
//! neighbours in ambient 3D (the "extrinsic" energy) makes sharp features
//! attract the field without any curvature threshold.

use std::collections::{HashMap, HashSet};

use crate::math::{v3, Vec3};

/// A cross field on a triangle mesh.
pub struct FrameField {
    pub normals: Vec<Vec3>,
    /// Representative tangent direction per vertex (unit, ⟂ normal).
    pub orientation: Vec<Vec3>,
    /// Lattice offsets per vertex in its local tangent frame.
    pub offset: Vec<[i16; 2]>,
    /// Target lattice spacing.
    pub spacing: f32,
    /// Vertices adjacent to a sharp dihedral edge.
    pub crease: Vec<bool>,
    neighbors: Vec<Vec<u32>>,
    edges: Vec<(u32, u32)>,
}

impl FrameField {
    /// Build the field on a triangle mesh. `feature_cos` is cos(dihedral angle):
    /// edges sharper than that are treated as creases.
    pub fn build(
        positions: &[Vec3],
        tris: &[[u32; 3]],
        spacing: f32,
        feature_cos: f32,
        orientation_iters: u32,
        position_iters: u32,
    ) -> FrameField {
        Self::build_multires(
            positions,
            tris,
            spacing,
            feature_cos,
            orientation_iters,
            position_iters,
            0,
        )
    }

    /// Solve the cross field on a spatially coarsened mesh first, then project
    /// it down and refine. This gives the local solver a consistent global
    /// direction choice, like Instant Meshes' multiresolution hierarchy.
    pub fn build_multires(
        positions: &[Vec3],
        tris: &[[u32; 3]],
        spacing: f32,
        feature_cos: f32,
        orientation_iters: u32,
        position_iters: u32,
        levels: u32,
    ) -> FrameField {
        if levels == 0 || positions.is_empty() || tris.is_empty() {
            return Self::build_single(
                positions,
                tris,
                spacing,
                feature_cos,
                orientation_iters,
                position_iters,
            );
        }
        let coarse_spacing = spacing * 2f32.powi(levels as i32);
        let (coarse_positions, coarse_tris, parent) = coarse_mesh(positions, tris, coarse_spacing);
        if coarse_positions.is_empty() {
            return Self::build_single(
                positions,
                tris,
                spacing,
                feature_cos,
                orientation_iters,
                position_iters,
            );
        }
        let coarse = Self::build_single(
            &coarse_positions,
            &coarse_tris,
            coarse_spacing,
            feature_cos,
            orientation_iters,
            position_iters,
        );
        let seeds: Vec<Vec3> = parent
            .iter()
            .map(|index| coarse.orientation[*index])
            .collect();
        let mut fine = Self::build_single(
            positions,
            tris,
            spacing,
            feature_cos,
            orientation_iters,
            position_iters,
        );
        fine.reseed(&seeds);
        for _ in 0..orientation_iters.max(1) {
            fine.orientation_sweep();
        }
        for _ in 0..position_iters.max(1) {
            fine.position_sweep(positions);
        }
        fine
    }

    fn reseed(&mut self, seeds: &[Vec3]) {
        for index in 0..self.orientation.len() {
            let tangent = project(seeds[index.min(seeds.len() - 1)], self.normals[index]);
            if tangent.length() > 1e-6 {
                self.orientation[index] = tangent.normalize();
            }
        }
    }

    fn build_single(
        positions: &[Vec3],
        tris: &[[u32; 3]],
        spacing: f32,
        feature_cos: f32,
        orientation_iters: u32,
        position_iters: u32,
    ) -> FrameField {
        let vertex_count = positions.len();
        let mut neighbors = vec![Vec::new(); vertex_count];
        let mut edges = Vec::new();
        let mut edge_seen: HashSet<(u32, u32)> = HashSet::new();
        let mut face_normals = Vec::with_capacity(tris.len());

        for t in tris {
            let a = positions[t[0] as usize];
            let b = positions[t[1] as usize];
            let c = positions[t[2] as usize];
            let normal = (b - a).cross(c - a);
            face_normals.push(normal.normalize());
            for k in 0..3 {
                let i = t[k];
                let j = t[(k + 1) % 3];
                neighbors[i as usize].push(j);
                neighbors[j as usize].push(i);
                let key = if i < j { (i, j) } else { (j, i) };
                if edge_seen.insert(key) {
                    edges.push(key);
                }
            }
        }

        // Angle-weighted vertex normals, then override crease vertices with the
        // normal of one adjacent face so the extrinsic field snaps to the edge.
        let mut normals = vec![Vec3::ZERO; vertex_count];
        for (t, face_normal) in tris.iter().zip(face_normals.iter()) {
            let area = face_normal.length();
            for index in t {
                normals[*index as usize] = normals[*index as usize] + *face_normal * area;
            }
        }
        for n in &mut normals {
            *n = n.normalize();
        }

        // Crease edge = two adjacent faces whose dihedral angle is sharp.
        // Crease vertices take one face normal instead of the averaged normal,
        // as in Instant Meshes §3.5.
        let edge_index: HashMap<(u32, u32), usize> = edges
            .iter()
            .enumerate()
            .map(|(index, key)| (*key, index))
            .collect();
        let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
        for (face, t) in tris.iter().enumerate() {
            for k in 0..3 {
                let i = t[k];
                let j = t[(k + 1) % 3];
                let key = if i < j { (i, j) } else { (j, i) };
                if let Some(index) = edge_index.get(&key) {
                    edge_faces[*index].push(face);
                }
            }
        }
        let mut crease = vec![false; vertex_count];
        for (index, (i, j)) in edges.iter().enumerate() {
            let faces = &edge_faces[index];
            if faces.len() != 2
                || face_normals[faces[0]].length() < 1e-8
                || face_normals[faces[1]].length() < 1e-8
            {
                continue;
            }
            let dihedral = face_normals[faces[0]].dot(face_normals[faces[1]]);
            if dihedral < feature_cos {
                crease[*i as usize] = true;
                crease[*j as usize] = true;
                let ni = face_normals[faces[0]];
                let nj = face_normals[faces[1]];
                if normals[*i as usize].dot(ni) > 0.0 {
                    normals[*i as usize] = ni;
                }
                if normals[*j as usize].dot(nj) > 0.0 {
                    normals[*j as usize] = nj;
                }
            }
        }

        // Deterministic initial tangent: a fixed reference projected onto the
        // tangent plane, so a rebuild gives the same field.
        let mut orientation = Vec::with_capacity(vertex_count);
        for normal in &normals {
            // Pick the coordinate axis least aligned with the normal: on a
            // cube this already points along the face edges.
            let seed = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
                v3(1.0, 0.0, 0.0)
            } else if normal.y.abs() <= normal.z.abs() {
                v3(0.0, 1.0, 0.0)
            } else {
                v3(0.0, 0.0, 1.0)
            };
            let tangent = project(seed, *normal);
            orientation.push(if tangent.length() > 1e-6 {
                tangent.normalize()
            } else {
                // Seed was parallel to the normal; pick any perpendicular.
                let fallback = if normal.y.abs() < 0.9 {
                    v3(0.0, 1.0, 0.0)
                } else {
                    v3(1.0, 0.0, 0.0)
                };
                project(fallback, *normal).normalize()
            });
        }

        let mut field = FrameField {
            normals,
            orientation,
            offset: vec![[0, 0]; vertex_count],
            spacing: spacing.max(1e-6),
            crease,
            neighbors,
            edges,
        };

        for _ in 0..orientation_iters {
            field.orientation_sweep();
        }
        for _ in 0..position_iters {
            field.position_sweep(positions);
        }
        field
    }

    /// Rotate a cross-field representative by k·90° around the normal.
    fn rotate(&self, index: usize, k: i32) -> Vec3 {
        let o = self.orientation[index];
        let n = self.normals[index];
        match k.rem_euclid(4) {
            0 => o,
            1 => n.cross(o),
            2 => o * -1.0,
            _ => n.cross(o) * -1.0,
        }
    }

    fn orientation_sweep(&mut self) {
        for i in 0..self.orientation.len() {
            let neighbours = self.neighbors[i].clone();
            if neighbours.is_empty() {
                continue;
            }
            let mut best = self.orientation[i];
            let mut best_dot = -1.0f32;
            for j in neighbours {
                for k in 0..4 {
                    let rotated = self.rotate(j as usize, k);
                    let dot = rotated.dot(self.orientation[i]).abs();
                    if dot > best_dot {
                        best_dot = dot;
                        best = rotated;
                    }
                }
            }
            let projected = project(best, self.normals[i]);
            if projected.length() > 1e-6 {
                self.orientation[i] = projected.normalize();
            }
        }
    }

    fn position_sweep(&mut self, positions: &[Vec3]) {
        let spacing = self.spacing;
        for i in 0..self.offset.len() {
            let neighbours = self.neighbors[i].clone();
            if neighbours.is_empty() {
                continue;
            }
            let base = positions[i];
            let o = self.orientation[i];
            let b = self.normals[i].cross(o).normalize();
            let mut best = self.offset[i];
            let mut best_cost = f32::INFINITY;
            for j in neighbours {
                let j = j as usize;
                let oj = self.orientation[j];
                let bj = self.normals[j].cross(oj).normalize();
                let tj = self.offset[j];
                let lattice =
                    positions[j] + oj * (tj[0] as f32 * spacing) + bj * (tj[1] as f32 * spacing);
                // Choose an offset that puts this vertex's lattice point near
                // the neighbour's, but keep the offset small: large offsets
                // would move the representative onto a different feature.
                let delta = lattice - base;
                let a = (delta.dot(o) / spacing).round() as i16;
                let c = (delta.dot(b) / spacing).round() as i16;
                if a.abs() > 2 || c.abs() > 2 {
                    continue;
                }
                let candidate = base + o * (a as f32 * spacing) + b * (c as f32 * spacing);
                let cost =
                    (candidate - lattice).length() + spacing * 0.1 * (a.abs() + c.abs()) as f32;
                if cost < best_cost {
                    best_cost = cost;
                    best = [a, c];
                }
            }
            self.offset[i] = best;
        }
    }

    /// World-space position of a field lattice point.
    #[allow(dead_code)] // Used by the quad-tracing stage.
    pub fn lattice_point(&self, positions: &[Vec3], index: usize) -> Vec3 {
        let o = self.orientation[index];
        let b = self.normals[index].cross(o).normalize();
        let t = self.offset[index];
        positions[index] + o * (t[0] as f32 * self.spacing) + b * (t[1] as f32 * self.spacing)
    }

    /// Mean cosine of the best cross-field alignment across all mesh edges.
    /// 1.0 means perfectly smooth, aligned flow.
    pub fn alignment(&self) -> f32 {
        if self.edges.is_empty() {
            return 1.0;
        }
        let mut sum = 0.0f32;
        for (i, j) in &self.edges {
            let mut best = 0.0f32;
            for k in 0..4 {
                let a = self.rotate(*i as usize, k);
                let b = self.rotate(*j as usize, 0);
                best = best.max(a.dot(b).abs());
            }
            sum += best;
        }
        sum / self.edges.len() as f32
    }

    /// Count edges whose lattice offsets jump by more than one cell; these are
    /// the position singularities that later stages must cancel or trace around.
    pub fn singularities(&self) -> usize {
        self.edges
            .iter()
            .filter(|(i, j)| {
                let a = self.offset[*i as usize];
                let b = self.offset[*j as usize];
                (a[0] - b[0]).abs() > 1 || (a[1] - b[1]).abs() > 1
            })
            .count()
    }

    pub fn crease_count(&self) -> usize {
        self.crease.iter().filter(|v| **v).count()
    }

    /// Local singularity reduction: move a lattice offset toward a neighbour's
    /// when that shortens the total distance between adjacent lattice points.
    pub fn reduce_singularities(&mut self, positions: &[Vec3], rounds: u32) -> usize {
        let before = self.singularities();
        for _ in 0..rounds {
            let edges = self.edges.clone();
            for (i, j) in &edges {
                let (i, j) = (*i as usize, *j as usize);
                let a = self.offset[i];
                let b = self.offset[j];
                if (a[0] - b[0]).abs() <= 1 && (a[1] - b[1]).abs() <= 1 {
                    continue;
                }
                let candidate = [b[0].clamp(-2, 2), b[1].clamp(-2, 2)];
                let old_cost = self.lattice_cost(positions, i, a);
                let new_cost = self.lattice_cost(positions, i, candidate);
                if new_cost < old_cost {
                    self.offset[i] = candidate;
                }
            }
        }
        before.saturating_sub(self.singularities())
    }

    fn lattice_cost(&self, positions: &[Vec3], index: usize, offset: [i16; 2]) -> f32 {
        let o = self.orientation[index];
        let b = self.normals[index].cross(o).normalize();
        let p = positions[index]
            + o * (offset[0] as f32 * self.spacing)
            + b * (offset[1] as f32 * self.spacing);
        self.neighbors[index]
            .iter()
            .map(|nb| {
                let nb = *nb as usize;
                (p - self.lattice_point(positions, nb)).length()
            })
            .sum::<f32>()
    }
}

fn project(v: Vec3, normal: Vec3) -> Vec3 {
    v - normal * v.dot(normal)
}

/// Quad-dominant mesh extracted by merging field-aligned triangle pairs.
#[derive(Clone, Debug)]
pub struct QuadDominant {
    /// Same positions as the input (no new vertices are introduced here).
    pub positions: Vec<Vec3>,
    pub quads: Vec<[u32; 4]>,
    /// Triangles that could not be merged into a good quad.
    pub tris: Vec<[u32; 3]>,
    pub quad_ratio: f32,
    /// How well the quad edges follow the cross field (1.0 = perfect).
    pub edge_alignment: f32,
}

/// Spatial clustering used by the multiresolution field solver.
fn coarse_mesh(
    positions: &[Vec3],
    tris: &[[u32; 3]],
    cell: f32,
) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>) {
    let cell = cell.max(1e-6);
    let mut ids: HashMap<(i32, i32, i32), usize> = HashMap::new();
    let mut parent = vec![0usize; positions.len()];
    let mut sums: Vec<Vec3> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for (index, p) in positions.iter().enumerate() {
        let key = (
            (p.x / cell).floor() as i32,
            (p.y / cell).floor() as i32,
            (p.z / cell).floor() as i32,
        );
        let id = *ids.entry(key).or_insert_with(|| {
            sums.push(Vec3::ZERO);
            counts.push(0);
            sums.len() - 1
        });
        parent[index] = id;
        sums[id] = sums[id] + *p;
        counts[id] += 1;
    }
    let coarse_positions: Vec<Vec3> = sums
        .iter()
        .zip(counts.iter())
        .map(|(sum, count)| *sum / (*count).max(1) as f32)
        .collect();
    let mut faces = Vec::new();
    for t in tris {
        let a = parent[t[0] as usize];
        let b = parent[t[1] as usize];
        let c = parent[t[2] as usize];
        if a != b && b != c && a != c {
            faces.push([a as u32, b as u32, c as u32]);
        }
    }
    (coarse_positions, faces, parent)
}

/// Merge adjacent triangle pairs using geometric quality only; used after
/// lattice clusters have replaced the original vertices.
fn merge_triangles(positions: &[Vec3], tris: &[[u32; 3]]) -> (Vec<[u32; 4]>, Vec<[u32; 3]>) {
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (face, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let i = t[k];
            let j = t[(k + 1) % 3];
            let key = if i < j { (i, j) } else { (j, i) };
            edge_faces.entry(key).or_default().push(face);
        }
    }
    let mut candidates: Vec<(f32, (u32, u32), usize, usize)> = Vec::new();
    for ((i, j), faces) in &edge_faces {
        if faces.len() != 2 {
            continue;
        }
        if let Some((_, quality)) = make_quad(positions, tris[faces[0]], tris[faces[1]], *i, *j) {
            candidates.push((quality, (*i, *j), faces[0], faces[1]));
        }
    }
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut used = vec![false; tris.len()];
    let mut quads = Vec::new();
    for (_quality, (i, j), fa, fb) in candidates {
        if used[fa] || used[fb] {
            continue;
        }
        if let Some((quad, quality)) = make_quad(positions, tris[fa], tris[fb], i, j) {
            if quality < 0.25 {
                continue;
            }
            used[fa] = true;
            used[fb] = true;
            quads.push(quad);
        }
    }
    let mut rest = Vec::new();
    for (index, t) in tris.iter().enumerate() {
        if !used[index] {
            rest.push(*t);
        }
    }
    (quads, rest)
}

impl FrameField {
    /// Greedily merge adjacent triangle pairs into quads whose shared diagonal
    /// cuts across the cross field. The resulting quad edges therefore follow
    /// the field lines, which is the visible quality jump over voxel quads.
    pub fn extract_quads(&self, positions: &[Vec3], tris: &[[u32; 3]]) -> QuadDominant {
        let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (face, t) in tris.iter().enumerate() {
            for k in 0..3 {
                let i = t[k];
                let j = t[(k + 1) % 3];
                let key = if i < j { (i, j) } else { (j, i) };
                edge_faces.entry(key).or_default().push(face);
            }
        }

        let mut candidates: Vec<(f32, (u32, u32), usize, usize)> = Vec::new();
        for ((i, j), faces) in &edge_faces {
            if faces.len() != 2 {
                continue;
            }
            let (fa, fb) = (faces[0], faces[1]);
            let Some((quad, quality)) = make_quad(positions, tris[fa], tris[fb], *i, *j) else {
                continue;
            };
            // A good quad diagonal runs across the field, not along it.
            let alignment = self.edge_field_alignment(positions, *i, *j);
            let score = 0.55 * (1.0 - alignment) + 0.45 * quality;
            candidates.push((score, (*i, *j), fa, fb));
            let _ = quad;
        }
        candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut used = vec![false; tris.len()];
        let mut quads = Vec::new();
        for (_score, (i, j), fa, fb) in candidates {
            if used[fa] || used[fb] {
                continue;
            }
            let Some((quad, quality)) = make_quad(positions, tris[fa], tris[fb], i, j) else {
                continue;
            };
            if quality < 0.25 {
                continue;
            }
            used[fa] = true;
            used[fb] = true;
            quads.push(quad);
        }
        let mut remaining = Vec::new();
        for (index, t) in tris.iter().enumerate() {
            if !used[index] {
                remaining.push(*t);
            }
        }

        let total = quads.len() + remaining.len();
        let quad_ratio = if total == 0 {
            0.0
        } else {
            quads.len() as f32 / total as f32
        };
        let edge_alignment = self.mesh_edge_alignment(positions, &quads, &remaining);

        QuadDominant {
            positions: positions.to_vec(),
            quads,
            tris: remaining,
            quad_ratio,
            edge_alignment,
        }
    }

    /// Instant-Meshes-style extraction: collapse input edges whose lattice
    /// representatives land on the same point (a zero-jump edge) into output
    /// vertices, then walk the resulting cluster graph to form quads. This
    /// goes beyond pairwise triangle merging: vertices from different parts
    /// of the mesh can meet at one quad corner.
    pub fn extract_field_quads(&self, positions: &[Vec3], tris: &[[u32; 3]]) -> QuadDominant {
        let count = positions.len();
        if count == 0 || tris.is_empty() {
            return QuadDominant {
                positions: positions.to_vec(),
                quads: Vec::new(),
                tris: tris.to_vec(),
                quad_ratio: 0.0,
                edge_alignment: 1.0,
            };
        }

        // Representative lattice positions.
        let points: Vec<Vec3> = (0..count)
            .map(|index| self.lattice_point(positions, index))
            .collect();

        // Union-find over zero-jump edges.
        let mut parent: Vec<usize> = (0..count).collect();
        fn find(parent: &mut [usize], mut index: usize) -> usize {
            while parent[index] != index {
                let next = parent[index];
                parent[index] = parent[next];
                index = parent[index];
            }
            index
        }
        fn union(parent: &mut [usize], a: usize, b: usize) {
            let (ra, rb) = (find(parent, a), find(parent, b));
            if ra != rb {
                parent[rb] = ra;
            }
        }
        let threshold = self.spacing * 0.6;
        for (i, j) in &self.edges {
            if (points[*i as usize] - points[*j as usize]).length() < threshold {
                union(&mut parent, *i as usize, *j as usize);
            }
        }

        // One output vertex per cluster, placed at the average representative.
        let mut cluster_id = vec![0usize; count];
        let mut cluster_points: Vec<Vec3> = Vec::new();
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let mut sums: HashMap<usize, (Vec3, usize)> = HashMap::new();
        for index in 0..count {
            let root = find(&mut parent, index);
            let id = *seen.entry(root).or_insert_with(|| {
                cluster_points.push(Vec3::ZERO);
                cluster_points.len() - 1
            });
            cluster_id[index] = id;
            let entry = sums.entry(root).or_insert((Vec3::ZERO, 0));
            entry.0 = entry.0 + points[index];
            entry.1 += 1;
        }
        for (root, (sum, n)) in sums {
            if let Some(id) = seen.get(&root) {
                cluster_points[*id] = sum / n.max(1) as f32;
            }
        }

        // Map input triangles into cluster space.
        let mut cluster_tris: Vec<[u32; 3]> = Vec::new();
        for t in tris {
            let a = cluster_id[t[0] as usize] as u32;
            let b = cluster_id[t[1] as usize] as u32;
            let c = cluster_id[t[2] as usize] as u32;
            if a != b && b != c && a != c {
                cluster_tris.push([a, b, c]);
            }
        }
        let (quads, rest) = merge_triangles(&cluster_points, &cluster_tris);
        let total = quads.len() + rest.len();
        let quad_ratio = if total == 0 {
            0.0
        } else {
            quads.len() as f32 / total as f32
        };
        // Flow is measured on the original surface edges, where the field is
        // defined; cluster indices no longer map to field vertices.
        let edge_alignment = self
            .edges
            .iter()
            .map(|(i, j)| self.edge_field_alignment(positions, *i, *j))
            .sum::<f32>()
            / self.edges.len().max(1) as f32;
        QuadDominant {
            positions: cluster_points,
            quads,
            tris: rest,
            quad_ratio,
            edge_alignment,
        }
    }

    /// Best cross-field match for an input edge direction in the tangent plane.
    fn edge_field_alignment(&self, positions: &[Vec3], i: u32, j: u32) -> f32 {
        let direction = positions[j as usize] - positions[i as usize];
        if direction.length() < 1e-8 {
            return 1.0;
        }
        let direction = direction.normalize();
        let mut best = 0.0f32;
        for index in [i as usize, j as usize] {
            let tangent = project(direction, self.normals[index]);
            if tangent.length() < 1e-8 {
                continue;
            }
            let tangent = tangent.normalize();
            for k in 0..4 {
                best = best.max(tangent.dot(self.rotate(index, k)).abs());
            }
        }
        best.clamp(0.0, 1.0)
    }

    fn mesh_edge_alignment(
        &self,
        positions: &[Vec3],
        quads: &[[u32; 4]],
        tris: &[[u32; 3]],
    ) -> f32 {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        let visit = |i: u32, j: u32, sum: &mut f32, count: &mut usize| {
            *sum += self.edge_field_alignment(positions, i, j);
            *count += 1;
        };
        for q in quads {
            for k in 0..4 {
                visit(q[k], q[(k + 1) % 4], &mut sum, &mut count);
            }
        }
        for t in tris {
            for k in 0..3 {
                visit(t[k], t[(k + 1) % 3], &mut sum, &mut count);
            }
        }
        if count == 0 {
            1.0
        } else {
            sum / count as f32
        }
    }
}

/// Build the quad around a shared triangle edge and rate its regularity.
/// Returns the four corners in cyclic order plus a quality in [0, 1].
fn make_quad(
    positions: &[Vec3],
    a: [u32; 3],
    b: [u32; 3],
    i: u32,
    j: u32,
) -> Option<([u32; 4], f32)> {
    let other = |t: [u32; 3]| -> Option<u32> { t.iter().copied().find(|v| *v != i && *v != j) };
    let (x, y) = (other(a)?, other(b)?);
    let quad = [i, y, j, x];

    let p: Vec<Vec3> = quad.iter().map(|v| positions[*v as usize]).collect();
    let normal = (p[1] - p[0]).cross(p[2] - p[0]);
    if normal.length() < 1e-10 {
        return None;
    }
    let normal = normal.normalize();
    // Convexity: every turn must go the same way around the average normal.
    let mut turns = Vec::with_capacity(4);
    for k in 0..4 {
        let e1 = p[(k + 1) % 4] - p[k];
        let e2 = p[(k + 2) % 4] - p[(k + 1) % 4];
        turns.push(e1.cross(e2).dot(normal));
    }
    if turns.iter().any(|t| *t <= 1e-10) {
        return None;
    }

    let mut angles = Vec::with_capacity(4);
    for k in 0..4 {
        let prev = p[(k + 3) % 4] - p[k];
        let next = p[(k + 1) % 4] - p[k];
        let cosine = prev.dot(next) / (prev.length() * next.length()).max(1e-10);
        angles.push(cosine.clamp(-1.0, 1.0).acos());
    }
    let deviation = angles
        .iter()
        .map(|a| ((*a - std::f32::consts::FRAC_PI_2).abs() / std::f32::consts::FRAC_PI_2).min(1.0))
        .sum::<f32>()
        / 4.0;
    let quality = 1.0 - deviation;
    if quality < 0.1 {
        return None;
    }
    Some((quad, quality))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let tris = vec![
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
        (positions, tris)
    }

    #[test]
    fn field_aligns_and_detects_cube_creases() {
        let (positions, tris) = cube();
        let field = FrameField::build(&positions, &tris, 0.1, 0.5, 12, 4);
        assert_eq!(field.crease_count(), 8, "all cube corners are creases");
        // Across a 90° cube crease the best cross-field match is cos(45°),
        // so a fully creased cube cannot exceed ~0.7.
        assert!(
            field.alignment() > 0.55,
            "cross field should align across cube faces: {}",
            field.alignment()
        );
        for (index, direction) in field.orientation.iter().enumerate() {
            assert!(
                direction.x.is_finite() && direction.y.is_finite() && direction.z.is_finite(),
                "orientation {index} must be finite"
            );
            assert!(
                (direction.dot(field.normals[index])).abs() < 1e-3,
                "orientation {index} not tangent: dot={}",
                direction.dot(field.normals[index])
            );
        }
    }

    #[test]
    fn singularity_reduction_does_not_increase_count() {
        let (positions, tris) = cube();
        let mut field = FrameField::build(&positions, &tris, 0.15, 0.5, 8, 4);
        let before = field.singularities();
        let removed = field.reduce_singularities(&positions, 2);
        assert!(field.singularities() <= before);
        assert_eq!(removed, before - field.singularities());
    }

    #[test]
    fn multiresolution_field_is_at_least_as_smooth() {
        let segments = 24u32;
        let rings = 12u32;
        let mut positions = Vec::new();
        for r in 0..=rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..segments {
                let theta = s as f32 / segments as f32 * std::f32::consts::TAU;
                positions.push(v3(
                    phi.sin() * theta.cos() * 0.5,
                    phi.cos() * 0.5,
                    phi.sin() * theta.sin() * 0.5,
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
        let single = FrameField::build(&positions, &tris, 0.08, 0.5, 12, 4);
        let multi = FrameField::build_multires(&positions, &tris, 0.08, 0.5, 12, 4, 2);
        eprintln!(
            "alignment: single {:.4}, multires {:.4}",
            single.alignment(),
            multi.alignment()
        );
        assert!(multi.alignment() >= single.alignment() - 0.02);
        assert_eq!(multi.orientation.len(), positions.len());
    }

    #[test]
    fn field_is_smooth_on_a_sphere() {
        let radius = 0.5;
        let segments = 24u32;
        let rings = 12u32;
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
        let field = FrameField::build(&positions, &tris, 0.08, 0.5, 16, 4);
        assert_eq!(field.crease_count(), 0, "smooth sphere has no creases");
        assert!(
            field.alignment() > 0.9,
            "smooth surface should give a smooth field: {}",
            field.alignment()
        );
    }

    #[test]
    fn extracts_quads_from_a_cube() {
        let (positions, tris) = cube();
        let field = FrameField::build(&positions, &tris, 0.2, 0.5, 12, 4);
        let out = field.extract_quads(&positions, &tris);
        assert!(
            out.quad_ratio > 0.7,
            "cube should become quad-dominant: {:.2}",
            out.quad_ratio
        );
        assert!(
            out.edge_alignment > 0.6,
            "cube edges should follow the field"
        );
        assert_eq!(out.positions.len(), positions.len());
    }

    #[test]
    fn zero_jump_tracing_keeps_cube_fully_quad() {
        let (positions, tris) = cube();
        let field = FrameField::build(&positions, &tris, 0.2, 0.5, 12, 4);
        let out = field.extract_field_quads(&positions, &tris);
        assert_eq!(out.quads.len(), 6, "cube should be six quads");
        assert_eq!(out.tris.len(), 0);
        assert!(out.quad_ratio > 0.99);
    }

    #[test]
    fn zero_jump_tracing_matches_or_beats_pair_merging_on_sphere() {
        let segments = 16u32;
        let rings = 8u32;
        let mut positions = Vec::new();
        for r in 0..=rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..segments {
                let theta = s as f32 / segments as f32 * std::f32::consts::TAU;
                positions.push(v3(
                    phi.sin() * theta.cos() * 0.5,
                    phi.cos() * 0.5,
                    phi.sin() * theta.sin() * 0.5,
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
        let field = FrameField::build(&positions, &tris, 0.1, 0.5, 12, 4);
        let pairs = field.extract_quads(&positions, &tris);
        let traced = field.extract_field_quads(&positions, &tris);
        assert!(traced.quad_ratio >= pairs.quad_ratio - 0.01);
        assert!(
            traced.positions.len() <= positions.len(),
            "clusters should consolidate vertices"
        );
    }

    #[test]
    fn extracts_quads_from_a_smooth_sphere() {
        let radius = 0.5;
        let segments = 16u32;
        let rings = 8u32;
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
        let field = FrameField::build(&positions, &tris, 0.1, 0.5, 12, 4);
        let out = field.extract_quads(&positions, &tris);
        assert!(
            out.quad_ratio > 0.55,
            "sphere should become quad-dominant: {:.2}",
            out.quad_ratio
        );
        assert!(out.edge_alignment > 0.8);
    }

    #[test]
    fn lattice_points_stay_near_the_surface() {
        let (positions, tris) = cube();
        let field = FrameField::build(&positions, &tris, 0.08, 0.5, 8, 6);
        for index in 0..positions.len() {
            let p = field.lattice_point(&positions, index);
            let distance = p - positions[index];
            assert!(
                distance.length() < field.spacing * 2.5,
                "lattice offsets must stay bounded: {:?}",
                distance
            );
        }
        assert!(field.singularities() < positions.len());
    }
}
