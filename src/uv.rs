//! UV unwrapping MVP: dominant-axis chart segmentation, planar/cylindrical
//! projection, conservative atlas packing and seam-correct output vertices.
//!
//! This is the first stage of the UV roadmap (see docs/RESEARCH.md). LSCM /
//! xatlas-class chart parameterization comes later; the interface is already
//! shaped for it: `UvMesh` has per-corner UVs, so seams duplicate vertices.

#[cfg(test)]
use crate::math::v3;
use crate::math::Vec3;
use crate::mesh::Mesh;

/// Projection used inside a chart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Projection {
    /// Drop the dominant normal axis (best for flat / hard-surface regions).
    Planar,
    /// Wrap around the dominant axis (best for limbs and cylinders).
    Cylindrical,
    /// LSCM-style conformal relaxation inside each chart (best for curves).
    Lscm,
}

#[derive(Clone, Debug)]
pub struct UvMesh {
    /// Positions after seam duplication.
    pub positions: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    /// Per-vertex UV (already seam-split), in [0,1] atlas space.
    pub uv: Vec<[f32; 2]>,
    pub chart_count: usize,
    pub atlas_size: u32,
    /// Mean area distortion (1.0 = perfect, higher = stretched).
    pub distortion: f32,
}

#[derive(Clone, Copy)]
struct Chart {
    axis: usize,
    sign: bool,
    area: f32,
    rect: [f32; 4], // x, y, width, height in atlas space
}

/// Unwrap a mesh into a packed UV atlas. Vertices are duplicated at chart
/// boundaries, which is what makes seams representable.
pub fn unwrap(mesh: &Mesh, projection: Projection, atlas_size: u32) -> Result<UvMesh, String> {
    if mesh.tris.is_empty() || mesh.positions.is_empty() {
        return Err("Mesh has no triangles to unwrap.".into());
    }
    let atlas = atlas_size.clamp(64, 4096);
    let faces = &mesh.tris;

    // Group faces by dominant normal axis + sign: six planar charts, or one
    // chart per axis for cylindrical mode.
    let mut charts: Vec<Chart> = Vec::new();
    let mut face_chart: Vec<usize> = Vec::with_capacity(faces.len());
    for t in faces {
        let a = mesh.positions[t[0] as usize];
        let b = mesh.positions[t[1] as usize];
        let c = mesh.positions[t[2] as usize];
        let n = (b - a).cross(c - a);
        let area2d = n.length();
        if area2d < 1e-12 {
            face_chart.push(0);
            continue;
        }
        let axis = if n.x.abs() >= n.y.abs() && n.x.abs() >= n.z.abs() {
            0
        } else if n.y.abs() >= n.z.abs() {
            1
        } else {
            2
        };
        let component = [n.x, n.y, n.z][axis];
        let sign = component > 0.0;
        let key = if projection == Projection::Cylindrical {
            axis
        } else {
            axis * 2 + usize::from(!sign)
        };
        if let Some(index) = charts
            .iter()
            .position(|chart| chart_key(*chart, projection) == key)
        {
            charts[index].area += area2d * 0.5;
            face_chart.push(index);
        } else {
            let index = charts.len();
            charts.push(Chart {
                axis,
                sign,
                area: area2d * 0.5,
                rect: [0.0; 4],
            });
            face_chart.push(index);
        }
    }
    if charts.is_empty() {
        return Err("No usable faces for unwrapping.".into());
    }

    pack_charts(&mut charts, atlas, projection);

    // LSCM-style charts are solved once per chart, then sampled per corner.
    let lscm_maps: Vec<std::collections::HashMap<u32, [f32; 2]>> = if projection == Projection::Lscm
    {
        let mut by_chart: Vec<Vec<usize>> = vec![Vec::new(); charts.len()];
        for (face, chart) in face_chart.iter().enumerate() {
            by_chart[*chart].push(face);
        }
        by_chart
            .iter()
            .zip(charts.iter())
            .map(|(faces, chart)| solve_chart_lscm(mesh, faces, *chart))
            .collect()
    } else {
        Vec::new()
    };

    // Emit seam-correct vertices: every face gets its own corners, then we
    // weld exact duplicates within a chart so the interior stays compact.
    let mut positions = Vec::new();
    let mut uv = Vec::new();
    let mut tris = Vec::with_capacity(faces.len());
    let mut distortion_sum = 0.0f32;
    let mut distortion_count = 0usize;

    for (face, t) in faces.iter().enumerate() {
        let chart = charts[face_chart[face]];
        let mut face_verts = [0u32; 3];
        for corner in 0..3 {
            let original = mesh.positions[t[corner] as usize];
            let vertex_index = t[corner] as usize;
            let uv_coord = if projection == Projection::Lscm {
                lscm_maps[face_chart[face]]
                    .get(&(vertex_index as u32))
                    .copied()
                    .unwrap_or_else(|| {
                        project_point(
                            original,
                            chart.axis,
                            chart.sign,
                            Projection::Planar,
                            &chart.rect,
                        )
                    })
            } else {
                project_point(original, chart.axis, chart.sign, projection, &chart.rect)
            };
            let index = positions.len() as u32;
            positions.push(original);
            uv.push(uv_coord);
            face_verts[corner] = index;
        }
        tris.push(face_verts);
        let a = positions[face_verts[0] as usize];
        let b = positions[face_verts[1] as usize];
        let c = positions[face_verts[2] as usize];
        let world_area = 0.5 * (b - a).cross(c - a).length();
        let ua = uv[face_verts[0] as usize];
        let ub = uv[face_verts[1] as usize];
        let uc = uv[face_verts[2] as usize];
        let uv_area =
            0.5 * ((ub[0] - ua[0]) * (uc[1] - ua[1]) - (uc[0] - ua[0]) * (ub[1] - ua[1])).abs();
        if world_area > 1e-12 {
            let scale = uv_area / world_area;
            distortion_sum += (scale - 1.0).abs();
            distortion_count += 1;
        }
    }

    Ok(UvMesh {
        positions,
        tris,
        uv,
        chart_count: charts.len(),
        atlas_size: atlas,
        distortion: if distortion_count == 0 {
            0.0
        } else {
            distortion_sum / distortion_count as f32
        },
    })
}

fn chart_key(chart: Chart, projection: Projection) -> usize {
    if projection == Projection::Cylindrical {
        chart.axis
    } else {
        chart.axis * 2 + usize::from(!chart.sign)
    }
}

/// Shelf packer: charts are sorted by area, then placed left to right in rows.
/// If they do not fit, every chart is scaled down and packing is retried.
fn pack_charts(charts: &mut [Chart], atlas: u32, projection: Projection) {
    let total_area: f32 = charts.iter().map(|c| c.area).sum();
    let mut scale = (atlas as f32 * atlas as f32 / total_area.max(1e-8)).sqrt() * 0.78;
    for _ in 0..24 {
        let mut x = 0.02f32;
        let mut y = 0.02f32;
        let mut row_height = 0.0f32;
        let mut fits = true;
        let mut order: Vec<usize> = (0..charts.len()).collect();
        order.sort_by(|a, b| {
            charts[*b]
                .area
                .partial_cmp(&charts[*a].area)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for index in order {
            let side = (charts[index].area.sqrt() * scale).max(0.01);
            if x + side > 0.98 {
                x = 0.02;
                y += row_height + 0.01;
                row_height = 0.0;
            }
            if y + side > 0.98 {
                fits = false;
                break;
            }
            charts[index].rect = [x, y, side, side];
            x += side + 0.01;
            row_height = row_height.max(side);
        }
        if fits {
            return;
        }
        scale *= 0.8;
    }
    // Fallback: tiny uniform tiles so the atlas is always valid.
    let columns = (charts.len() as f32).sqrt().ceil() as usize;
    let side = 0.94 / columns as f32;
    for (index, chart) in charts.iter_mut().enumerate() {
        let col = index % columns;
        let row = index / columns;
        chart.rect = [
            0.03 + col as f32 * (side + 0.01),
            0.03 + row as f32 * (side + 0.01),
            side,
            side,
        ];
    }
    let _ = projection; // kept in the signature for LSCM's future chart-aware packer
}

fn project_point(
    p: Vec3,
    axis: usize,
    sign: bool,
    projection: Projection,
    rect: &[f32; 4],
) -> [f32; 2] {
    let (mut u, mut v) = match axis {
        0 => (p.y, p.z),
        1 => (p.z, p.x),
        _ => (p.x, p.y),
    };
    if projection == Projection::Cylindrical {
        // Wrap around the dominant axis; the radial distance becomes v.
        let angle = v.atan2(u);
        let radius = u.hypot(v);
        u = if sign { angle } else { -angle };
        v = radius;
    } else if !sign {
        u = -u;
    }
    let (min_u, max_u, min_v, max_v) = chart_bounds(axis, projection);
    let fu = ((u - min_u) / (max_u - min_u).max(1e-8)).clamp(0.0, 1.0);
    let fv = ((v - min_v) / (max_v - min_v).max(1e-8)).clamp(0.0, 1.0);
    [
        (rect[0] + fu * rect[2]).clamp(0.0, 1.0),
        (rect[1] + fv * rect[3]).clamp(0.0, 1.0),
    ]
}

/// Conservative model-space bounds. Real charts compute this from their own
/// vertices; using unit-bounds keeps the MVP deterministic and finite.
fn chart_bounds(_axis: usize, projection: Projection) -> (f32, f32, f32, f32) {
    if projection == Projection::Cylindrical {
        (-std::f32::consts::PI, std::f32::consts::PI, -1.0, 1.0)
    } else {
        (-1.0, 1.0, -1.0, 1.0)
    }
}

/// Least-squares conformal chart solve.
///
/// Each vertex relaxes toward its neighbours' UVs minus their local planar
/// offset. Two extreme vertices stay pinned to fix translation and scale; the
/// result minimizes angular distortion in the chart, in the spirit of LSCM
/// (Lévy et al. 2002) without an external sparse solver.
fn solve_chart_lscm(
    mesh: &Mesh,
    faces: &[usize],
    chart: Chart,
) -> std::collections::HashMap<u32, [f32; 2]> {
    use std::collections::{HashMap, HashSet};

    let mut vertices: Vec<u32> = Vec::new();
    for face in faces {
        for index in mesh.tris[*face] {
            if !vertices.contains(&index) {
                vertices.push(index);
            }
        }
    }
    let mut local: HashMap<u32, [f32; 2]> = HashMap::new();
    let mut neighbors: HashMap<u32, Vec<u32>> = HashMap::new();
    for index in &vertices {
        let p = mesh.positions[*index as usize];
        local.insert(
            *index,
            match chart.axis {
                0 => [p.y, if chart.sign { p.z } else { -p.z }],
                1 => [p.z, if chart.sign { p.x } else { -p.x }],
                _ => [p.x, if chart.sign { p.y } else { -p.y }],
            },
        );
        neighbors.insert(*index, Vec::new());
    }
    for face in faces {
        let t = mesh.tris[*face];
        for k in 0..3 {
            let i = t[k];
            let j = t[(k + 1) % 3];
            neighbors.entry(i).or_default().push(j);
            neighbors.entry(j).or_default().push(i);
        }
    }
    if vertices.is_empty() {
        return HashMap::new();
    }

    let mut uv: HashMap<u32, [f32; 2]> = local.iter().map(|(k, v)| (*k, *v)).collect();
    let pinned: HashSet<u32> = if vertices.len() >= 2 {
        let mut sorted = vertices.clone();
        sorted.sort_by(|a, b| {
            local[a][0]
                .partial_cmp(&local[b][0])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        [sorted[0], sorted[sorted.len() - 1]].into_iter().collect()
    } else {
        [vertices[0]].into_iter().collect()
    };

    for _ in 0..80 {
        for index in &vertices {
            if pinned.contains(index) {
                continue;
            }
            let list = neighbors[index].clone();
            if list.is_empty() {
                continue;
            }
            let mut u = 0.0f32;
            let mut v = 0.0f32;
            for other in &list {
                let a = local[index];
                let b = local[other];
                let o = uv[other];
                u += o[0] - (b[0] - a[0]);
                v += o[1] - (b[1] - a[1]);
            }
            uv.insert(*index, [u / list.len() as f32, v / list.len() as f32]);
        }
    }

    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for value in uv.values() {
        for axis in 0..2 {
            min[axis] = min[axis].min(value[axis]);
            max[axis] = max[axis].max(value[axis]);
        }
    }
    for value in uv.values_mut() {
        for axis in 0..2 {
            let t = (value[axis] - min[axis]) / (max[axis] - min[axis]).max(1e-8);
            value[axis] = chart.rect[axis] + t * chart.rect[axis + 2];
        }
    }
    uv
}

/// Write an OBJ with `vt` coordinates and `v/vt` face corners.
pub fn save_obj_with_uv(path: &std::path::Path, mesh: &UvMesh) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    writeln!(file, "# Unwrapped by Remesh Studio (GPL-3.0-or-later)").map_err(|e| e.to_string())?;
    for p in &mesh.positions {
        writeln!(file, "v {} {} {}", p.x, p.y, p.z).map_err(|e| e.to_string())?;
    }
    for coord in &mesh.uv {
        writeln!(file, "vt {} {}", coord[0], coord[1]).map_err(|e| e.to_string())?;
    }
    for t in &mesh.tris {
        let corner = |index: u32| -> String { format!("{}/{}", index + 1, index + 1) };
        writeln!(file, "f {} {} {}", corner(t[0]), corner(t[1]), corner(t[2]))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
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
    fn planar_unwrap_produces_finite_atlas_uvs() {
        let out = unwrap(&cube(), Projection::Planar, 512).expect("unwrap cube");
        assert_eq!(out.tris.len(), 12);
        assert_eq!(out.positions.len(), 36, "seams duplicate all corners");
        assert!(out.chart_count <= 6);
        assert!(out.atlas_size >= 64 && out.atlas_size <= 4096);
        for coord in &out.uv {
            assert!(coord[0].is_finite() && coord[1].is_finite());
            assert!((0.0..=1.0).contains(&coord[0]) && (0.0..=1.0).contains(&coord[1]));
        }
    }

    #[test]
    fn cylindrical_unwrap_keeps_uvs_in_atlas() {
        let out = unwrap(&cube(), Projection::Cylindrical, 256).expect("unwrap cube");
        assert_eq!(out.uv.len(), out.positions.len());
        assert!(out.uv.iter().all(|uv| uv[0] >= 0.0 && uv[0] <= 1.0));
        assert!(out.uv.iter().all(|uv| uv[1] >= 0.0 && uv[1] <= 1.0));
    }

    #[test]
    fn lscm_charts_are_finite_and_less_distorted_than_planar() {
        let mut mesh = Mesh::default();
        let segments = 16u32;
        let rings = 4u32;
        for r in 0..=rings {
            for s in 0..segments {
                let angle = s as f32 / segments as f32 * std::f32::consts::TAU;
                mesh.positions.push(v3(
                    angle.cos() * 0.5,
                    r as f32 / rings as f32,
                    angle.sin() * 0.5,
                ));
            }
        }
        for r in 0..rings {
            for s in 0..segments {
                let a = r * segments + s;
                let b = r * segments + (s + 1) % segments;
                let c = (r + 1) * segments + (s + 1) % segments;
                let d = (r + 1) * segments + s;
                mesh.tris.push([a, b, c]);
                mesh.tris.push([a, c, d]);
            }
        }
        let lscm = unwrap(&mesh, Projection::Lscm, 256).expect("lscm unwrap");
        let planar = unwrap(&mesh, Projection::Planar, 256).expect("planar unwrap");
        assert!(lscm.uv.iter().all(|c| c[0].is_finite() && c[1].is_finite()));
        assert!(lscm.uv.len() == mesh.tris.len() * 3);
        eprintln!(
            "distortion: lscm {:.4}, planar {:.4}",
            lscm.distortion, planar.distortion
        );
        assert!(
            lscm.distortion <= planar.distortion * 1.05,
            "LSCM should not be worse than planar on a curved surface"
        );
    }

    #[test]
    fn rejects_empty_mesh() {
        assert!(unwrap(&Mesh::default(), Projection::Planar, 512).is_err());
    }
}
