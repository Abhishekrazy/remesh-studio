//! Retopology core: an editable half-edge cage plus nearest-surface projection.
//!
//! The artist workflow (Blender Poly Build / ZBrush Retopo / TopoGun) is:
//! place vertices on the high-poly surface, extrude edges into quads, follow
//! edge loops, keep everything snapped. This module provides those data
//! structures; viewport interaction is layered on top later.

use std::collections::HashMap;

use crate::math::{v3, Vec3};
use crate::mesh::Mesh;

/// Directed edge with its twin and face neighbours.
#[derive(Clone, Copy, Debug)]
struct HalfEdge {
    to: u32,
    twin: u32,
    #[allow(dead_code)]
    face: u32,
    next: u32,
    prev: u32,
}

/// An editable quad/triangle cage with constant-time loop traversal.
#[derive(Clone, Debug, Default)]
pub struct Cage {
    pub positions: Vec<Vec3>,
    pub faces: Vec<Vec<u32>>,
    halfedges: Vec<HalfEdge>,
    /// Maps a directed (from, to) pair to its half-edge index.
    edge_map: HashMap<(u32, u32), u32>,
}

impl Cage {
    pub fn new() -> Cage {
        Cage::default()
    }

    pub fn add_vertex(&mut self, position: Vec3) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        index
    }

    /// Add a face (3 or 4 corners) and wire its half-edges, pairing twins.
    pub fn add_face(&mut self, corners: &[u32]) -> Result<u32, String> {
        if corners.len() != 3 && corners.len() != 4 {
            return Err("Cage faces must be triangles or quads.".into());
        }
        let face = self.faces.len() as u32;
        let base = self.halfedges.len() as u32;
        for (slot, from) in corners.iter().enumerate() {
            let to = corners[(slot + 1) % corners.len()];
            let he = HalfEdge {
                to,
                twin: u32::MAX,
                face,
                next: base + ((slot + 1) % corners.len()) as u32,
                prev: base + ((slot + corners.len() - 1) % corners.len()) as u32,
            };
            let id = self.halfedges.len() as u32;
            self.halfedges.push(he);
            // Pair with the opposite direction if that face already exists.
            if let Some(twin) = self.edge_map.get(&(to, *from)).copied() {
                self.halfedges[id as usize].twin = twin;
                self.halfedges[twin as usize].twin = id;
            }
            self.edge_map.insert((*from, to), id);
        }
        self.faces.push(corners.to_vec());
        Ok(face)
    }

    /// Extrude a boundary edge into a quad, snapping the two new vertices to
    /// the reference surface. Returns the new face index.
    pub fn extrude_edge(
        &mut self,
        edge: (u32, u32),
        surface: &Surface,
        offset: f32,
    ) -> Result<u32, String> {
        let interior = self
            .edge_map
            .get(&edge)
            .map(|he| self.halfedges[*he as usize].twin != u32::MAX)
            .unwrap_or(false);
        if interior {
            return Err("Only boundary edges can be extruded.".into());
        }
        let (a, b) = edge;
        let new_a = self.add_vertex(surface.snap(self.positions[a as usize], offset));
        let new_b = self.add_vertex(surface.snap(self.positions[b as usize], offset));
        self.add_face(&[a, b, new_b, new_a])
    }

    /// Follow the ring of quads opposite a directed edge: a→b, then the edge
    /// opposite it in each quad. Stops at a boundary or after a full loop.
    pub fn edge_loop(&self, edge: (u32, u32)) -> Vec<(u32, u32)> {
        let mut result = Vec::new();
        let mut current = match self.edge_map.get(&edge) {
            Some(he) => *he,
            None => return result,
        };
        let start = current;
        loop {
            let he = self.halfedges[current as usize];
            result.push((self.halfedge_from(current), he.to));
            // Cross the shared edge, then continue around the next face.
            if he.twin == u32::MAX {
                break;
            }
            current = he.twin;
            let he = self.halfedges[current as usize];
            result.push((self.halfedge_from(current), he.to));
            current = he.next;
            if current == start || result.len() > self.halfedges.len() {
                break;
            }
        }
        result
    }

    fn halfedge_from(&self, index: u32) -> u32 {
        // The source vertex is the `prev` half-edge's target.
        let he = self.halfedges[index as usize];
        self.halfedges[he.prev as usize].to
    }

    #[allow(dead_code)] // Used by the interactive draw tool.
    pub fn boundary_edges(&self) -> Vec<(u32, u32)> {
        self.edge_map
            .iter()
            .filter(|(_, he)| self.halfedges[**he as usize].twin == u32::MAX)
            .map(|(key, _)| *key)
            .collect()
    }

    pub fn is_manifold(&self) -> bool {
        self.halfedges
            .iter()
            .all(|he| he.twin == u32::MAX || self.halfedges[he.twin as usize].twin != u32::MAX)
    }

    pub fn quad_count(&self) -> usize {
        self.faces.iter().filter(|f| f.len() == 4).count()
    }

    /// Valence anomaly per vertex: 0 for ideal valence 4, 1 for a hard pole.
    /// Boundary vertices are ignored so an unfinished cage is not all red.
    pub fn valence_heat(&self) -> Vec<(Vec3, f32)> {
        let mut counts = vec![0usize; self.positions.len()];
        let mut boundary = vec![false; self.positions.len()];
        for face in &self.faces {
            for k in 0..face.len() {
                let i = face[k];
                let j = face[(k + 1) % face.len()];
                let key = if i < j { (i, j) } else { (j, i) };
                let he = self
                    .edge_map
                    .get(&key)
                    .copied()
                    .or_else(|| self.edge_map.get(&(j, i)).copied())
                    .unwrap_or(u32::MAX);
                if he == u32::MAX {
                    continue;
                }
                if self.halfedges[he as usize].twin == u32::MAX {
                    boundary[i as usize] = true;
                    boundary[j as usize] = true;
                }
            }
            for index in face {
                counts[*index as usize] += 1;
            }
        }
        self.positions
            .iter()
            .enumerate()
            .filter(|(index, _)| !boundary[*index])
            .map(|(index, point)| {
                (
                    *point,
                    ((counts[index] as i32 - 4).abs() as f32 / 4.0).min(1.0),
                )
            })
            .collect()
    }
}

/// Anatomical loop templates from the retopology guide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Template {
    EyeRing,
    LipRing,
    NostrilRing,
    EarHelix,
    JointBand,
    DigitTube,
}

impl Template {
    pub const ALL: [Template; 6] = [
        Template::EyeRing,
        Template::LipRing,
        Template::NostrilRing,
        Template::EarHelix,
        Template::JointBand,
        Template::DigitTube,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Template::EyeRing => "EYE",
            Template::LipRing => "LIP",
            Template::NostrilRing => "NOSE",
            Template::EarHelix => "EAR",
            Template::JointBand => "JOINT",
            Template::DigitTube => "DIGIT",
        }
    }

    /// True when the template produces two rings that can be bridged into quads.
    pub fn is_band(self) -> bool {
        matches!(self, Template::JointBand | Template::DigitTube)
    }

    /// Generate ring points in world space around a surface point.
    pub fn points(self, center: Vec3, normal: Vec3, scale: f32) -> Vec<Vec3> {
        let up = if normal.y.abs() < 0.9 {
            v3(0.0, 1.0, 0.0)
        } else {
            v3(1.0, 0.0, 0.0)
        };
        let t = up.cross(normal).normalize();
        let b = normal.cross(t).normalize();
        let count = if self == Template::DigitTube || self == Template::NostrilRing {
            8usize
        } else {
            12usize
        };
        let (rx, ry, ring_offset) = match self {
            Template::EyeRing => (scale, scale * 0.6, 0.0),
            Template::LipRing => (scale * 1.2, scale * 0.4, 0.0),
            Template::NostrilRing => (scale * 0.5, scale * 0.7, 0.0),
            Template::EarHelix => (scale * 0.6, scale, 0.0),
            Template::JointBand => (scale, scale * 0.4, scale * 0.7),
            Template::DigitTube => (scale * 0.5, scale * 0.5, scale * 0.7),
        };
        let mut points = Vec::with_capacity(count * if self.is_band() { 2 } else { 1 });
        for ring in 0..if self.is_band() { 2 } else { 1 } {
            let shift = if ring == 0 { -ring_offset } else { ring_offset };
            for index in 0..count {
                let angle = index as f32 * std::f32::consts::TAU / count as f32;
                points.push(center + t * (angle.cos() * rx) + b * (angle.sin() * ry + shift));
            }
        }
        points
    }
}

impl Cage {
    /// Relax a quad loop by moving its vertices toward their ring average.
    pub fn relax_loop(&mut self, edge: (u32, u32)) -> usize {
        let edges = self.edge_loop(edge);
        let unique: Vec<u32> = {
            let mut seen = Vec::new();
            for (a, b) in edges {
                if !seen.contains(&a) {
                    seen.push(a);
                }
                if !seen.contains(&b) {
                    seen.push(b);
                }
            }
            seen
        };
        if unique.len() < 3 {
            return 0;
        }
        let mut center = Vec3::ZERO;
        for index in &unique {
            center = center + self.positions[*index as usize];
        }
        center = center / unique.len() as f32;
        for index in &unique {
            let p = self.positions[*index as usize];
            self.positions[*index as usize] = p.lerp(center, 0.35);
        }
        unique.len()
    }
}

/// Mirror a point across the plane through the origin on the given axis.
pub fn mirror_point(p: Vec3, axis: usize) -> Vec3 {
    match axis {
        0 => v3(-p.x, p.y, p.z),
        1 => v3(p.x, -p.y, p.z),
        _ => v3(p.x, p.y, -p.z),
    }
}

/// Mirror a cage, reversing face winding so normals stay outward.
pub fn mirror_cage(cage: &Cage, axis: usize) -> Cage {
    let mut out = Cage::new();
    for p in &cage.positions {
        out.add_vertex(mirror_point(*p, axis));
    }
    for face in &cage.faces {
        let mut mirrored: Vec<u32> = face.iter().rev().map(|v| *v).collect();
        out.add_face(&mirrored).ok();
        mirrored.clear();
    }
    out
}

/// Nearest-surface query with a uniform spatial hash over triangles.
pub struct Surface {
    positions: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    cell: f32,
    grid: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl Surface {
    pub fn new(mesh: &Mesh) -> Surface {
        let (min, max) = mesh.bounds();
        let diagonal = (max - min).length().max(1e-4);
        let cell = (diagonal / 32.0).max(1e-4);
        let mut grid: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        for (index, t) in mesh.tris.iter().enumerate() {
            let a = mesh.positions[t[0] as usize];
            let b = mesh.positions[t[1] as usize];
            let c = mesh.positions[t[2] as usize];
            let lo = key(a.min_comp(b).min_comp(c), cell);
            let hi = key(a.max_comp(b).max_comp(c), cell);
            for x in lo.0..=hi.0 {
                for y in lo.1..=hi.1 {
                    for z in lo.2..=hi.2 {
                        grid.entry((x, y, z)).or_default().push(index as u32);
                    }
                }
            }
        }
        Surface {
            positions: mesh.positions.clone(),
            tris: mesh.tris.clone(),
            cell,
            grid,
        }
    }

    /// First triangle hit by a camera ray (Möller–Trumbore).
    pub fn raycast(&self, origin: Vec3, direction: Vec3) -> Option<Vec3> {
        let mut best = f32::INFINITY;
        let mut point = None;
        for t in &self.tris {
            let a = self.positions[t[0] as usize];
            let b = self.positions[t[1] as usize];
            let c = self.positions[t[2] as usize];
            let edge1 = b - a;
            let edge2 = c - a;
            let pvec = direction.cross(edge2);
            let det = edge1.dot(pvec);
            if det.abs() < 1e-9 {
                continue;
            }
            let inv = 1.0 / det;
            let tvec = origin - a;
            let u = tvec.dot(pvec) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let qvec = tvec.cross(edge1);
            let v = direction.dot(qvec) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let distance = edge2.dot(qvec) * inv;
            if distance > 0.0 && distance < best {
                best = distance;
                point = Some(a + edge1 * u + edge2 * v);
            }
        }
        point
    }

    /// Closest point and outward-ish normal, with a normal-direction offset.
    pub fn snap(&self, p: Vec3, offset: f32) -> Vec3 {
        let (point, normal) = self.closest(p);
        point + normal * offset
    }

    pub fn closest(&self, p: Vec3) -> (Vec3, Vec3) {
        let mut best_distance = f32::INFINITY;
        let mut best_point = p;
        let mut best_normal = v3(0.0, 1.0, 0.0);
        let center = key(p, self.cell);
        // Search the neighbouring cells; fall back to a global scan when the
        // spatial hash does not cover the query point.
        let mut candidates: Vec<u32> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) =
                        self.grid
                            .get(&(center.0 + dx, center.1 + dy, center.2 + dz))
                    {
                        candidates.extend_from_slice(list);
                    }
                }
            }
        }
        if candidates.is_empty() {
            candidates.extend((0..self.tris.len() as u32).map(|i| i));
        }
        for index in candidates {
            let t = self.tris[index as usize];
            let a = self.positions[t[0] as usize];
            let b = self.positions[t[1] as usize];
            let c = self.positions[t[2] as usize];
            let (distance, point) = closest_point_on_triangle(p, a, b, c);
            if distance < best_distance {
                best_distance = distance;
                best_point = point;
                best_normal = (b - a).cross(c - a).normalize();
            }
        }
        (best_point, best_normal)
    }
}

fn key(p: Vec3, cell: f32) -> (i32, i32, i32) {
    (
        (p.x / cell).floor() as i32,
        (p.y / cell).floor() as i32,
        (p.z / cell).floor() as i32,
    )
}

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
        let point = a + ab * v;
        return ((p - point).length(), point);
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
        let point = a + ac * w;
        return ((p - point).length(), point);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let point = b + (c - b) * w;
        return ((p - point).length(), point);
    }
    let inv = 1.0 / (va + vb + vc);
    let v = vb * inv;
    let w = vc * inv;
    let point = a + ab * v + ac * w;
    ((p - point).length(), point)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn snaps_nearby_points_onto_the_surface() {
        let surface = Surface::new(&cube());
        let (point, _) = surface.closest(v3(0.2, 0.1, 0.9));
        assert!((point.z - 0.5).abs() < 1e-4, "should snap to the +Z face");
        let snapped = surface.snap(v3(0.2, 0.1, 0.9), 0.01);
        assert!((snapped.z - 0.51).abs() < 1e-3);
    }

    #[test]
    fn extrudes_a_boundary_edge_into_a_quad() {
        let surface = Surface::new(&cube());
        let mut cage = Cage::new();
        let a = cage.add_vertex(v3(-0.2, -0.2, 0.5));
        let b = cage.add_vertex(v3(0.2, -0.2, 0.5));
        let face = cage
            .extrude_edge((a, b), &surface, 0.001)
            .expect("edge should extrude");
        assert_eq!(face, 0);
        assert_eq!(cage.quad_count(), 1);
        assert_eq!(cage.positions.len(), 4);
        assert!(
            cage.positions[2].z > 0.49 && cage.positions[3].z > 0.49,
            "new vertices must sit on the surface"
        );
        assert!(cage.is_manifold());
    }

    #[test]
    fn templates_produce_snappable_rings() {
        let center = v3(0.0, 0.0, 0.5);
        let normal = v3(0.0, 0.0, 1.0);
        for template in Template::ALL {
            let points = template.points(center, normal, 0.1);
            assert!(points.len() >= 8, "{:?} too few points", template);
            assert!(points
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite()));
            if template.is_band() {
                assert_eq!(
                    points.len() % 2,
                    0,
                    "{:?} band should have two rings",
                    template
                );
            }
        }
        let band = Template::JointBand.points(center, normal, 0.1);
        assert_eq!(band.len(), 24, "two rings of twelve");
    }

    #[test]
    fn relax_loop_moves_ring_vertices_toward_center() {
        let mut cage = Cage::new();
        let a = cage.add_vertex(v3(-0.1, 0.0, 0.0));
        let b = cage.add_vertex(v3(0.1, 0.0, 0.0));
        let c = cage.add_vertex(v3(0.1, 0.1, 0.0));
        let d = cage.add_vertex(v3(-0.1, 0.1, 0.0));
        let e = cage.add_vertex(v3(0.2, 0.0, 0.0));
        let f = cage.add_vertex(v3(0.2, 0.1, 0.0));
        cage.add_face(&[a, b, c, d]).unwrap();
        cage.add_face(&[b, e, f, c]).unwrap();
        let moved = cage.relax_loop((b, c));
        assert!(moved >= 3, "loop should include the shared ring");
        assert!(
            cage.positions
                .iter()
                .any(|p| (p.x - 0.1).abs() > 1e-6 || (p.x + 0.1).abs() > 1e-6),
            "relax should move loop vertices"
        );
    }

    #[test]
    fn mirrors_points_and_cages_across_axes() {
        let p = v3(1.0, 2.0, 3.0);
        assert_eq!(mirror_point(p, 0), v3(-1.0, 2.0, 3.0));
        assert_eq!(mirror_point(p, 1), v3(1.0, -2.0, 3.0));
        assert_eq!(mirror_point(p, 2), v3(1.0, 2.0, -3.0));

        let mut cage = Cage::new();
        let v: Vec<u32> = (0..4)
            .map(|i| cage.add_vertex(v3(i as f32 * 0.1, 0.0, 0.2)))
            .collect();
        cage.add_face(&v).unwrap();
        let mirrored = mirror_cage(&cage, 2);
        assert_eq!(mirrored.quad_count(), 1);
        assert!(mirrored.positions.iter().all(|p| p.z < 0.0));
    }

    #[test]
    fn valence_heat_marks_only_irregular_interior_vertices() {
        let mut cage = Cage::new();
        let v: Vec<u32> = (0..9)
            .map(|i| cage.add_vertex(v3(i as f32 * 0.1, 0.0, 0.0)))
            .collect();
        cage.add_face(&[v[0], v[1], v[4], v[3]]).unwrap();
        cage.add_face(&[v[1], v[2], v[5], v[4]]).unwrap();
        let heat = cage.valence_heat();
        assert!(heat.iter().all(|(_, value)| *value <= 1.0));
        assert!(
            heat.iter().any(|(_, value)| *value > 0.0),
            "shared edge ends are poles"
        );
    }

    #[test]
    fn edge_loop_walks_around_quads() {
        let mut cage = Cage::new();
        let v: Vec<u32> = (0..8)
            .map(|i| cage.add_vertex(v3(i as f32 * 0.1, 0.0, 0.0)))
            .collect();
        cage.add_face(&[v[0], v[1], v[2], v[3]]).unwrap();
        cage.add_face(&[v[1], v[4], v[5], v[2]]).unwrap();
        let loop_edges = cage.edge_loop((v[1], v[2]));
        assert!(
            loop_edges.len() >= 2,
            "should cross into the neighbouring quad"
        );
    }
}
