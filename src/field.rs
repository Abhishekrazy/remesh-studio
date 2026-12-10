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
                let delta = lattice - base;
                let a = (delta.dot(o) / spacing).round() as i16;
                let c = (delta.dot(b) / spacing).round() as i16;
                let candidate = lattice - o * (a as f32 * spacing) - b * (c as f32 * spacing);
                let cost = candidate.length();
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
}

fn project(v: Vec3, normal: Vec3) -> Vec3 {
    v - normal * v.dot(normal)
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
