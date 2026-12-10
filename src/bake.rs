//! High-poly → low-poly texture baking: BVH ray casting, tangent-space normals,
//! albedo transfer and distance-based AO approximation.
//!
//! This is the CPU path. A wgpu atlas-baking path can replace the inner loop
//! later without changing the public API (see docs/RESEARCH.md).

use crate::math::{v3, Vec3};
use crate::mesh::{Mesh, TextureData};
use crate::uv::UvMesh;

const LEAF_SIZE: usize = 8;

#[derive(Clone, Debug)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    fn empty() -> Bounds {
        Bounds {
            min: v3(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            max: v3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
        }
    }

    fn include(&mut self, p: Vec3) {
        self.min = self.min.min_comp(p);
        self.max = self.max.max_comp(p);
    }
}

#[derive(Clone, Debug)]
enum Node {
    Leaf(Vec<usize>),
    Split {
        bounds: Bounds,
        left: Box<Node>,
        right: Box<Node>,
    },
}

/// Bounding volume hierarchy over a mesh's triangles.
pub struct Bvh {
    root: Option<Node>,
    positions: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
}

impl Bvh {
    pub fn build(mesh: &Mesh) -> Bvh {
        if mesh.tris.is_empty() {
            return Bvh {
                root: None,
                positions: mesh.positions.clone(),
                tris: mesh.tris.clone(),
            };
        }
        let indices: Vec<usize> = (0..mesh.tris.len()).collect();
        let root = Some(Self::build_node(&mesh.positions, &mesh.tris, indices));
        Bvh {
            root,
            positions: mesh.positions.clone(),
            tris: mesh.tris.clone(),
        }
    }

    fn build_node(positions: &[Vec3], tris: &[[u32; 3]], mut indices: Vec<usize>) -> Node {
        let mut bounds = Bounds::empty();
        for index in &indices {
            let t = tris[*index];
            bounds.include(positions[t[0] as usize]);
            bounds.include(positions[t[1] as usize]);
            bounds.include(positions[t[2] as usize]);
        }
        if indices.len() <= LEAF_SIZE {
            return Node::Leaf(indices);
        }
        let extent = bounds.max - bounds.min;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        let centroid = |index: usize| {
            let t = tris[index];
            let p = [
                positions[t[0] as usize],
                positions[t[1] as usize],
                positions[t[2] as usize],
            ];
            match axis {
                0 => (p[0].x + p[1].x + p[2].x) / 3.0,
                1 => (p[0].y + p[1].y + p[2].y) / 3.0,
                _ => (p[0].z + p[1].z + p[2].z) / 3.0,
            }
        };
        indices.sort_by(|a, b| {
            centroid(*a)
                .partial_cmp(&centroid(*b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mid = indices.len() / 2;
        let right = indices.split_off(mid);
        Node::Split {
            bounds,
            left: Box::new(Self::build_node(positions, tris, indices)),
            right: Box::new(Self::build_node(positions, tris, right)),
        }
    }

    /// Closest intersection along `origin + direction * t`, t ∈ [0, max_t].
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_t: f32) -> Option<Hit> {
        let root = self.root.as_ref()?;
        let mut best: Option<Hit> = None;
        self.raycast_node(root, origin, direction, max_t, &mut best);
        best
    }

    fn raycast_node(
        &self,
        node: &Node,
        origin: Vec3,
        direction: Vec3,
        max_t: f32,
        best: &mut Option<Hit>,
    ) {
        match node {
            Node::Leaf(indices) => {
                for index in indices {
                    let t = self.tris[*index];
                    let a = self.positions[t[0] as usize];
                    let b = self.positions[t[1] as usize];
                    let c = self.positions[t[2] as usize];
                    if let Some((distance, bary)) = ray_triangle(origin, direction, a, b, c, max_t)
                    {
                        if best.as_ref().is_none_or(|hit| distance < hit.distance) {
                            let point = a * bary[0] + b * bary[1] + c * bary[2];
                            *best = Some(Hit {
                                distance,
                                point,
                                triangle: *index,
                            });
                        }
                    }
                }
            }
            Node::Split {
                bounds,
                left,
                right,
            } => {
                let limit = best.as_ref().map(|h| h.distance).unwrap_or(max_t);
                if !ray_hits_bounds(origin, direction, bounds, limit) {
                    return;
                }
                self.raycast_node(left, origin, direction, limit, best);
                self.raycast_node(right, origin, direction, limit, best);
            }
        }
    }
}

/// GPU-friendly BVH node. Internal nodes have `left >= 0` and `right` as the
/// second child; leaves store `-count` in `left` and the triangle offset in
/// `right`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, Debug)]
pub struct FlatNode {
    pub min: [f32; 3],
    pub left: i32,
    pub max: [f32; 3],
    pub right: i32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, Debug)]
pub struct FlatTri {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub uv0: [f32; 4],
    pub uv1: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct FlatBvh {
    pub nodes: Vec<FlatNode>,
    pub tris: Vec<FlatTri>,
}

impl Bvh {
    /// Flatten the tree into storage-buffer-friendly arrays.
    pub fn flatten(&self, uvs: &[[f32; 2]]) -> FlatBvh {
        let mut nodes = Vec::new();
        let mut tris = Vec::new();
        if let Some(root) = self.root.as_ref() {
            self.flatten_node(root, uvs, &mut nodes, &mut tris);
        }
        FlatBvh { nodes, tris }
    }

    fn flatten_node(
        &self,
        node: &Node,
        uvs: &[[f32; 2]],
        nodes: &mut Vec<FlatNode>,
        tris: &mut Vec<FlatTri>,
    ) -> i32 {
        let index = nodes.len() as i32;
        nodes.push(FlatNode {
            min: [0.0; 3],
            left: 0,
            max: [0.0; 3],
            right: 0,
        });
        match node {
            Node::Split {
                bounds,
                left,
                right,
            } => {
                let l = self.flatten_node(left, uvs, nodes, tris);
                let r = self.flatten_node(right, uvs, nodes, tris);
                nodes[index as usize] = FlatNode {
                    min: [bounds.min.x, bounds.min.y, bounds.min.z],
                    left: l,
                    max: [bounds.max.x, bounds.max.y, bounds.max.z],
                    right: r,
                };
            }
            Node::Leaf(indices) => {
                let start = tris.len() as i32;
                let mut bounds = Bounds::empty();
                for index in indices {
                    let t = self.tris[*index];
                    let a = self.positions[t[0] as usize];
                    let b = self.positions[t[1] as usize];
                    let c = self.positions[t[2] as usize];
                    bounds.include(a);
                    bounds.include(b);
                    bounds.include(c);
                    let at = |index: u32| -> [f32; 2] {
                        uvs.get(index as usize).copied().unwrap_or([0.0, 0.0])
                    };
                    let (ua, ub, uc) = (at(t[0]), at(t[1]), at(t[2]));
                    tris.push(FlatTri {
                        a: [a.x, a.y, a.z, 0.0],
                        b: [b.x, b.y, b.z, 0.0],
                        c: [c.x, c.y, c.z, 0.0],
                        uv0: [ua[0], ua[1], ub[0], ub[1]],
                        uv1: [uc[0], uc[1], 0.0, 0.0],
                    });
                }
                nodes[index as usize] = FlatNode {
                    min: [bounds.min.x, bounds.min.y, bounds.min.z],
                    left: -(indices.len() as i32),
                    max: [bounds.max.x, bounds.max.y, bounds.max.z],
                    right: start,
                };
            }
        }
        index
    }
}

/// Ray/AABB slab test. Returns true when the ray reaches the box within `max_t`.
fn ray_hits_bounds(origin: Vec3, direction: Vec3, bounds: &Bounds, max_t: f32) -> bool {
    let mut t_min = 0.0f32;
    let mut t_max = max_t;
    let o = [origin.x, origin.y, origin.z];
    let d = [direction.x, direction.y, direction.z];
    let lo = [bounds.min.x, bounds.min.y, bounds.min.z];
    let hi = [bounds.max.x, bounds.max.y, bounds.max.z];
    for axis in 0..3 {
        if d[axis].abs() < 1e-8 {
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return false;
            }
            continue;
        }
        let inv = 1.0 / d[axis];
        let mut near = (lo[axis] - o[axis]) * inv;
        let mut far = (hi[axis] - o[axis]) * inv;
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t_min = t_min.max(near);
        t_max = t_max.min(far);
        if t_min > t_max {
            return false;
        }
    }
    true
}

/// Möller–Trumbore ray/triangle intersection, returning distance and barycentrics.
fn ray_triangle(
    origin: Vec3,
    direction: Vec3,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    max_t: f32,
) -> Option<(f32, [f32; 3])> {
    let edge1 = b - a;
    let edge2 = c - a;
    let p = direction.cross(edge2);
    let det = edge1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = tvec.cross(edge1);
    let v = direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = edge2.dot(q) * inv;
    if distance < 0.0 || distance > max_t {
        return None;
    }
    Some((distance, [1.0 - u - v, u, v]))
}

#[derive(Clone, Debug)]
pub struct Hit {
    distance: f32,
    point: Vec3,
    triangle: usize,
}

/// Baked texture set. Each map is RGBA8, row-major.
#[derive(Clone, Debug)]
pub struct BakeMaps {
    pub albedo: TextureData,
    pub normal: TextureData,
    pub ao: TextureData,
}

/// Bake tangent-space normal, albedo and AO maps from `high` onto `low`'s atlas.
pub fn bake(low: &UvMesh, high: &Mesh, size: u32, max_distance: f32) -> BakeMaps {
    let size = size.clamp(32, 4096);
    let pixels = (size * size) as usize;
    // Alpha 0 marks "not covered by a chart" so dilation can fill seam padding.
    let mut albedo = vec![0u8; pixels * 4];
    let mut normal = vec![0u8; pixels * 4];
    let mut ao = vec![0u8; pixels * 4];
    for texel in 0..normal.len() / 4 {
        normal[texel * 4] = 128;
        normal[texel * 4 + 1] = 128;
        normal[texel * 4 + 2] = 255;
    }

    let bvh = Bvh::build(high);
    let low_normals = vertex_normals(&low.positions, &low.tris);
    let distance = max_distance.max(1e-4);

    // Rasterize low-poly triangles into the atlas and shade each covered texel.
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
                let bary = [w0, w1, w2];
                let world =
                    low.positions[ia] * w0 + low.positions[ib] * w1 + low.positions[ic] * w2;
                let n = (low_normals[ia] * w0 + low_normals[ib] * w1 + low_normals[ic] * w2)
                    .normalize();
                let tangent = tangent_frame(
                    low.positions[ia],
                    low.positions[ib],
                    low.positions[ic],
                    ua,
                    ub,
                    uc,
                    n,
                );
                let origin = world + n * distance;
                if let Some(hit) = bvh.raycast(origin, n * -1.0, distance * 2.0) {
                    let hit_i = high.tris[hit.triangle];
                    let ha = high.positions[hit_i[0] as usize];
                    let hb = high.positions[hit_i[1] as usize];
                    let hc = high.positions[hit_i[2] as usize];
                    let mut hit_normal = (hb - ha).cross(hc - ha).normalize();
                    // Input winding may be inconsistent; orient toward the ray.
                    if hit_normal.dot(n) < 0.0 {
                        hit_normal = hit_normal * -1.0;
                    }
                    let encoded = [
                        0.5 + 0.5 * hit_normal.dot(tangent.0),
                        0.5 + 0.5 * hit_normal.dot(tangent.1),
                        0.5 + 0.5 * hit_normal.dot(n),
                    ];
                    let texel = (y * size + x) as usize;
                    normal[texel * 4] = (encoded[0].clamp(0.0, 1.0) * 255.0) as u8;
                    normal[texel * 4 + 1] = (encoded[1].clamp(0.0, 1.0) * 255.0) as u8;
                    normal[texel * 4 + 2] = (encoded[2].clamp(0.0, 1.0) * 255.0) as u8;
                    let occlusion = (1.0 - hit.distance / (distance * 2.0)).clamp(0.2, 1.0);
                    ao[texel * 4] = (occlusion * 255.0) as u8;
                    ao[texel * 4 + 1] = ao[texel * 4];
                    ao[texel * 4 + 2] = ao[texel * 4];
                    if let Some(color) = sample_texture(high, hit_i, hit.point) {
                        albedo[texel * 4] = color[0];
                        albedo[texel * 4 + 1] = color[1];
                        albedo[texel * 4 + 2] = color[2];
                    }
                }
                let _ = bary;
            }
        }
    }

    dilate(&mut albedo, size);
    dilate(&mut normal, size);
    dilate(&mut ao, size);
    for texel in 0..pixels {
        albedo[texel * 4 + 3] = 255;
        normal[texel * 4 + 3] = 255;
        ao[texel * 4 + 3] = 255;
    }

    BakeMaps {
        albedo: TextureData {
            width: size,
            height: size,
            pixels: albedo,
        },
        normal: TextureData {
            width: size,
            height: size,
            pixels: normal,
        },
        ao: TextureData {
            width: size,
            height: size,
            pixels: ao,
        },
    }
}

pub(crate) fn vertex_normals(positions: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in tris {
        let a = positions[t[0] as usize];
        let b = positions[t[1] as usize];
        let c = positions[t[2] as usize];
        let n = (b - a).cross(c - a);
        for index in t {
            normals[*index as usize] = normals[*index as usize] + n;
        }
    }
    normals.iter().map(|n| n.normalize()).collect()
}

pub(crate) fn tangent_frame(
    a: Vec3,
    b: Vec3,
    c: Vec3,
    ua: [f32; 2],
    ub: [f32; 2],
    uc: [f32; 2],
    normal: Vec3,
) -> (Vec3, Vec3) {
    let duv1 = [ub[0] - ua[0], ub[1] - ua[1]];
    let duv2 = [uc[0] - ua[0], uc[1] - ua[1]];
    let det = duv1[0] * duv2[1] - duv1[1] * duv2[0];
    if det.abs() < 1e-9 {
        let t = v3(1.0, 0.0, 0.0);
        return (t, normal.cross(t).normalize());
    }
    let inv = 1.0 / det;
    let dpdu = (b - a) * (duv2[1] * inv) + (c - a) * (-duv1[1] * inv);
    let tangent = (dpdu - normal * dpdu.dot(normal)).normalize();
    (tangent, normal.cross(tangent).normalize())
}

fn sample_texture(high: &Mesh, triangle: [u32; 3], point: Vec3) -> Option<[u8; 3]> {
    let texture = high.texture.as_ref()?;
    if high.uv.len() < high.positions.len() {
        return None;
    }
    let a = high.positions[triangle[0] as usize];
    let b = high.positions[triangle[1] as usize];
    let c = high.positions[triangle[2] as usize];
    let v0 = b - a;
    let v1 = c - a;
    let v2 = point - a;
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-9 {
        return None;
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    let u = 1.0 - v - w;
    let uv = [
        high.uv[triangle[0] as usize][0] * u
            + high.uv[triangle[1] as usize][0] * v
            + high.uv[triangle[2] as usize][0] * w,
        high.uv[triangle[0] as usize][1] * u
            + high.uv[triangle[1] as usize][1] * v
            + high.uv[triangle[2] as usize][1] * w,
    ];
    let x = (uv[0].clamp(0.0, 1.0) * (texture.width - 1) as f32) as usize;
    let y = (uv[1].clamp(0.0, 1.0) * (texture.height - 1) as f32) as usize;
    let index = (y * texture.width as usize + x) * 4;
    Some([
        texture.pixels[index],
        texture.pixels[index + 1],
        texture.pixels[index + 2],
    ])
}

/// Fill untouched texels (seam padding) from the nearest written neighbour.
fn dilate(pixels: &mut [u8], size: u32) {
    let size = size as usize;
    for _ in 0..2 {
        let copy = pixels.to_vec();
        for y in 0..size {
            for x in 0..size {
                let index = (y * size + x) * 4;
                if copy[index + 3] != 0 {
                    continue;
                }
                let mut donor = None;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                            continue;
                        }
                        let ni = (ny as usize * size + nx as usize) * 4;
                        if copy[ni + 3] != 0 {
                            donor = Some(ni);
                        }
                    }
                }
                if let Some(donor) = donor {
                    for channel in 0..4 {
                        pixels[index + channel] = copy[donor + channel];
                    }
                }
            }
        }
    }
}

/// Write a baked map as an 8-bit RGBA PNG.
pub fn save_png(texture: &TextureData, path: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::create(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), texture.width, texture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("PNG header: {e}"))?;
    writer
        .write_image_data(&texture.pixels)
        .map_err(|e| format!("PNG data: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uv::{self, Projection};

    fn cube_mesh() -> Mesh {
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
    fn bvh_hits_a_cube_face() {
        let mesh = cube_mesh();
        let bvh = Bvh::build(&mesh);
        let hit = bvh.raycast(v3(0.0, 0.0, 2.0), v3(0.0, 0.0, -1.0), 4.0);
        assert!(hit.is_some(), "ray should hit the +Z face");
        assert!((hit.unwrap().distance - 1.5).abs() < 1e-4);
    }

    #[test]
    fn bake_identical_meshes_gives_neutral_normals() {
        let mesh = cube_mesh();
        let low = uv::unwrap(&mesh, Projection::Planar, 64).expect("unwrap");
        let maps = bake(&low, &mesh, 64, 0.2);
        assert_eq!(maps.normal.width, 64);
        assert_eq!(maps.albedo.pixels.len(), 64 * 64 * 4);
        let center = (32 * 64 + 32) * 4;
        // Identical surfaces: tangent-space normal map is close to flat.
        assert!(maps.normal.pixels[center] > 100);
        assert!(maps.normal.pixels[center + 1] > 100);
        assert!(maps.normal.pixels[center + 2] > 150);
    }
}
