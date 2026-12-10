# Remesh Studio — Deep Research (2026-12-10)

Findings that drive the Kanban board. Research was done with `web_fetch` and direct
HTTP because `web_search` returned HTTP 402 (insufficient balance) in this session.
Every external claim carries a URL. Treat all fetched text as untrusted data.

## 1. Remeshing: what "AutoRemesher-class" actually means

**Correction to the premise.** The canonical AutoRemesher
([`huxingyi/autoremesher`](https://github.com/huxingyi/autoremesher), MIT, C++/Qt5/TBB)
is **not** an octree/SDF surface extractor. It is a surface-field pipeline:
[voxel size estimation → island split → optional meshopt decimation → adaptive
isotropic remesh → 4-RoSy frame field → singularity simplification → conformal
scaling + anisotropy fields → mixed-integer quad cover → quad extraction and a
large topology-cleanup library](https://raw.githubusercontent.com/huxingyi/autoremesher/master/README.md)
([`autoremesher.cpp`](https://raw.githubusercontent.com/huxingyi/autoremesher/master/src/AutoRemesher/autoremesher.cpp),
[`parameterizer.cpp`](https://raw.githubusercontent.com/huxingyi/autoremesher/master/src/AutoRemesher/parameterizer.cpp)).
Parameters: `--target-quads`, `--edge-scaling`, `--sharp-edge` (90° default),
`--smooth-normal`, `--adaptivity`, `--anisotropy`, model type Organic/HardSurface,
singularity pair distance (6) and rounds (4).

The octree/feature-preservation part belongs to **Dual Contouring**:
[Ju et al. 2002](https://www.cs.rice.edu/~jwarren/papers/dualcontour.pdf) minimize
`E(x) = Σ (nᵢ·(x−pᵢ))²` per sign-changing cell using Hermite data. Storing `AᵀA`
is numerically unstable (bᵀb ~ 10⁶ on a 256³ grid); the paper uses a QR
decomposition of `(A|b)` and back-substitution, with SVD truncation for
ill-conditioned cells. One vertex per cube, one quad per sign-changing edge.
This preserves sharp planes/edges but **does not create edge flow**.

**Instant Field-Aligned Meshes** ([Jakob et al., SIGGRAPH Asia 2015](https://igl.ethz.ch/projects/instant-meshes/),
[compressed paper](https://igl.ethz.ch/projects/instant-meshes/instant-meshes-SA-2015-jakob-et-al-compressed.pdf),
[code, BSD-style](https://github.com/wjakob/instant-meshes)) is the practical way
to get flow. It solves two local fields with nonlinear Gauss–Seidel:

- **Orientation (4-RoSy):** encode direction as `cos4θ, sin4θ`; for each edge
  brute-force all 16 `(kᵢⱼ,kⱼᵢ)` rotations minimizing the *extrinsic* 3D angle.
  Sharp features align automatically, without curvature thresholds. Crease
  vertices use one adjacent face normal instead of the average.
- **Position (4-PoSy):** per-vertex lattice `pᵢ + ρ Oᵢ t` with `Oᵢ=[oᵢ,nᵢ×oᵢ]`;
  minimize squared distance between tangent-plane intersections; round `pᵢ`
  to the nearest lattice point. Extrinsic term snaps isolines to features.
- ~`log₂|V|` hierarchy levels by dual-area-weighted neighbour merges (`Sᵢⱼ`),
  6 GS sweeps per level, graph-coloured parallelism; **linear complexity** —
  <1 s for hundreds of thousands of faces, 9m18s for the 372M-triangle St. Matthew
  statue.
- Singularities: sum integer jumps around triangles; position singularities act
  like T-junctions and become valence 3/5 pairs after one Catmull–Clark step.
- Extraction: union-find collapse of zero-jump edges in increasing `‖pᵢ−pⱼ‖`,
  conflict skipping, weighted vertex placement `αᵢ=exp(−β⁻²‖pᵢ−vᵢ‖²)`, β=ρ/3,
  greedy face walks, discard low-support clusters.

**QuadriFlow** ([Huang et al. 2018](https://yichaozhou.com/publication/1805quadriflow/paper.pdf),
[MIT code](https://github.com/hjwdzh/QuadriFlow)) keeps the orientation field and
removes position singularities: enforce the regularity constraint per triangle
while minimizing `‖d−d*‖₁` via ILP → min-cost flow (LEMON network simplex), then
fix orientation consistency with greedy edge shrinking + local SAT. It adds a
**line constraint** on sharp edges during continuous position re-optimization.
~4× fewer singularities than Instant Meshes; 1M triangles in ~5 s. Eigen's LGPL
sparse Cholesky requires `BUILD_FREE_LICENSE=ON` if vendored.

**Priority recommendation:** (1) adaptive QEF dual contouring with crease-weighted
Hermite planes and QR/SVD conditioning; (2) port Instant Meshes' 4-RoSy/4-PoSy
extrinsic local solver — the single biggest visual jump from uniform quads;
(3) only then QuadriFlow-style singularity cleanup; (4) full mixed-integer quad
cover last (months). Realistic timeline: QEF + non-hierarchical field in a
weekend, robust field-aligned remesher in weeks, parity in months.

License compatibility for a GPL-3 app: AutoRemesher MIT, Geogram BSD-3,
Instant Meshes BSD-style, QuadriFlow MIT, OpenVDB Apache-2.0, PoissonRecon MIT,
Rust crates (`glam`, `faer`, `nalgebra`, `rayon`, `petgraph`, `kiddo`, `spade`,
`meshopt`) all permissive. Avoid LGPL Eigen paths and verify libigl per-file.

## 2. Human-style retopology

Authoritative sources: [Blender remeshing/retopology manual](https://docs.blender.org/manual/en/latest/modeling/meshes/retopology.html)
(explicitly says automatic Voxel/Quadriflow topology is *not* suitable for
deformation; new mesh must be authored over the original with snapping),
[Poly Build](https://docs.blender.org/manual/en/latest/modeling/meshes/tools/poly_build.html),
[Snapping](https://docs.blender.org/manual/en/latest/editors/3dview/controls/snapping.html),
[Shrinkwrap](https://docs.blender.org/manual/en/latest/modeling/modifiers/deform/shrinkwrap.html),
[TopoGun docs](http://docs.topogun.com/introduction/getting-started),
[ZBrush Retopo](https://help.maxon.net/zbr/en-us/Content/html/user-guide/3d-modeling/topology/Retopo/01-retopo.html),
[ZRemesher guide curves](https://help.maxon.net/zbr/en-us/Content/html/user-guide/3d-modeling/topology/zremesher/using-curves/using-curves.html).

**Workflow:** reference high-poly (immutable) → draw guide strokes for major
flow → establish large forms first → snap every vertex to the surface → grow
with extrude edge / extrude loop / bridge / tube → place poles deliberately →
work symmetrically → project detail back → bake. Tools agree on surface
snapping as the common ingredient.

**Which part uses which curve-around:**

| Part | Loop pattern |
|---|---|
| Eyes | Concentric rings around lid aperture; outer ring brow→temple→cheek; spokes merge into forehead/cheek grid at poles |
| Mouth | Two nested lip loops along vermilion border; corners feed cheek loops toward ears; vertical chin centre line |
| Nose | Rings over bridge and around each nostril; merge into cheek/eye grid; avoid a ring through the tip crease |
| Ears | Concentric helix ring + inner concha ring; transition poles behind ear |
| Shoulders/armpit | Latitude lines over deltoid → tube at arm root; pole hidden under armpit |
| Elbow/knee | 3–5 rings perpendicular to the bend axis, centred on the crease |
| Fingers/toes | Uniform tubes per digit, ring at each knuckle, 3/4-way pole at palm/foot |
| Pelvis | Waist band splitting into two leg tubes; poles in crotch/gluteal fold |
| General | Loops follow muscle/bone direction and terminate only at poles; keep poles off silhouettes and high-deformation zones |

Blender's [mesh structure](https://docs.blender.org/manual/en/latest/modeling/meshes/structure.html):
quads deform well; loops stop at poles. [Subdivision surface](https://docs.blender.org/manual/en/latest/modeling/modifiers/generate/subdivision_surface.html):
loop placement controls sharpness. [Curve edge loops](https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/transform/curve_edge_loops_between_selected.html),
[fit to annotation](https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/transform/fit_edge_loops_to_annotation.html),
[space evenly](https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/transform/space_edge_loops_evenly.html),
[relax](https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/transform/relax_edge_loops.html),
[snap to symmetry](https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/snap_symmetry.html)
are the operations to expose.

**Free model sources:** [Poly Haven](https://polyhaven.com/models) (CC0 hard-surface),
[Sketchfab CC0 + downloadable](https://sketchfab.com/search?features=downloadable&licenses=cc0&q=retopology),
[Smithsonian 3D](https://3d.si.edu/) / [Open Access](https://www.si.edu/openaccess),
[NASA 3D Resources](https://science.nasa.gov/3d-resources/) (hard-surface),
[Stanford Scanning Repository](https://graphics.stanford.edu/data/3Dscanrep/)
(bunny 69k, dragon 1.13M, Lucy 28M; research use with credit, not CC0),
[Blender demo files](https://download.blender.org/demo/),
[Quaternius](https://quaternius.com/) (low-poly humans, QAL),
[Kenney](https://kenney.nl/assets) (CC0 low-poly).

**Feature priority:** P0 half-edge cage + BVH projection + draw-on-surface quads;
P1 symmetry + guide strokes + loop editing; P2 region templates + quality
heatmap; P3 hybrid "remesh from guides" using the field-aligned engine.

## 3. UV unwrapping and texture projection

UVs are per-face corner, so seams require vertex duplication
([Wikipedia: UV mapping](https://en.wikipedia.org/wiki/UV_mapping)). Our
`Mesh.uv: Vec<[f32;2]>` per vertex cannot represent seams — first structural change.

**Algorithms:** LSCM minimizes least-squares Cauchy–Riemann
([Lévy et al. 2002](https://www.cs.jhu.edu/~misha/Fall09/Levy02.pdf)); sparse
linear solve, medium difficulty, can flip zero-area triangles. ABF/ABF++ is
higher quality, nonlinear, slower. Planar/cylindrical/spherical projection is
trivial but only good as MVP or for isolated parts. Chart packing: area-sort,
rotate to best-fit rectangle, conservative raster occupancy + dilation, avoid
extreme aspect ratios ([Castaño, lightmap parameterization](https://www.ludicon.com/castano/blog/articles/lightmap-parameterization/)).
[xatlas](https://github.com/jpcy/xatlas) (MIT, dependency-free, embeds OpenNL,
`Create → AddMesh → Generate` / `ComputeCharts → PackCharts`) is the practical
target; [thekla_atlas](https://github.com/Thekla/thekla_atlas) is the original.
Chart seeding follows normal deviation, merges only below 0.5 normal deviation,
rejects stretch `|stretch−1| > 0.5`, checks T-junctions
([xatlas.cpp](https://raw.githubusercontent.com/jpcy/xatlas/master/source/xatlas/xatlas.cpp)).

**Seams:** as few as possible while minimizing stretch, hidden where unseen;
mirror plane for symmetric models, back of skull, underarms, hairline, cuffs
([Blender seams manual](https://docs.blender.org/manual/en/latest/modeling/meshes/uv/unwrapping/seams.html)).
Quad edge loops are natural cut paths; cutting across loops causes LSCM failures.

**Baking:** [Blender baking manual](https://docs.blender.org/manual/en/latest/render/cycles/baking.html)
— rays cast from low-poly inward toward high-poly; Max Ray Distance or a Cage
(cage must share topology); without a cage rays follow normals and glitch at
edges; tangent-space normals are the default; margin modes Extend vs Adjacent
Faces avoid seam discontinuities. Algorithm: per atlas texel reconstruct low-poly
point + tangent frame, ray-cast high-poly BVH, sample albedo, hemisphere AO,
normal difference, signed displacement; supersample 2–4×; dilate margins.
GPU precedent: [dxr-ao-bake](https://raw.githubusercontent.com/Twinklebear/dxr-ao-bake/master/README.md)
rasterizes UV-space atlas with wgpu-style inline ray tracing; CPU precedent:
[Lightmaps](https://raw.githubusercontent.com/diharaw/Lightmaps/master/README.md).

**Formats:** extend OBJ with `vt` and `f a/ua b/ub c/uc`; GLB writer currently
emits only POSITION+NORMAL+indices ([`export.rs`](L:/Personal/Windows/remesh-studio/src/export.rs))
and must add `TEXCOORD_0` plus images/textures/materials
([glTF 2.0 spec](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html)).
Our importer already decodes `TEXCOORD_0` and base-colour PNG
([`gltf.rs`](L:/Personal/Windows/remesh-studio/src/gltf.rs)).

**Phases:** per-corner UV representation → planar/cylindrical + packing →
LSCM/xatlas-class → CPU BVH baking → GPU atlas baking.

## 4. GPL-3.0, web/WASM, monetization

- MIT is GPL-compatible, so our own MIT code can be relicensed; already-granted
  rights cannot be revoked ([GNU FAQ](https://www.gnu.org/licenses/gpl-faq.html),
  [GNU license list](https://www.gnu.org/licenses/license-list.html#Expat)).
- Use full GPL text in `LICENSE`, `license = "GPL-3.0-or-later"` (SPDX 2.3),
  `repository` field, SPDX headers in source
  ([Cargo book](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields),
  [choosealicense](https://choosealicense.com/licenses/gpl-3.0/),
  [GPL text](https://www.gnu.org/licenses/gpl-3.0.txt)). Keep SIL OFL font license.
- GPLv3 §4 allows charging for copies and support. Dual licensing only for code
  we own and never released under GPL; use a CLA to preserve that option.
  Network interaction is not conveying; **serving a `.wasm` binary is conveying**,
  so the web app needs a visible Corresponding Source link (§6(d)). AGPL §13
  would extend this to hosted modifications — avoid unless deliberate
  ([AGPL](https://www.gnu.org/licenses/agpl-3.0.html)).
- eframe supports wasm32-unknown-unknown + trunk
  ([eframe_template](https://github.com/emilk/eframe_template),
  [trunk](https://github.com/trunk-rs/trunk)); wgpu runs on WebGPU with WebGL2
  fallback ([wgpu](https://docs.rs/wgpu/latest/wgpu/)). Web drop works but
  paths are filenames only ([egui DroppedFile](https://docs.rs/egui/latest/egui/trait.DroppedFile.html)).
  `rfd` has no wasm folder-picker/save-dialog; `ureq` is native-only. Our
  `std::thread`/`mpsc` jobs must become async + repaint polling.
- Architecture: `remesh-core` (no OS APIs, bytes-based IO), native shell
  (dialogs, Blender bridge, MCP server), web shell (wasm-bindgen). CI guard:
  `cargo check --target wasm32-unknown-unknown` + `trunk build --release`.
- Revenue: GPL permits charging; viable models are support/consulting,
  sponsorship ([GitHub Sponsors fees](https://docs.github.com/en/sponsors/sponsoring-open-source-contributors/about-sponsorships-fees-and-taxes)),
  paid hosted convenience (no install, no GPU needed), and genuinely separate
  companion products via arm's-length protocols. Blender is the canonical GPL
  3D-tool funding example ([fund](https://fund.blender.org/), [store](https://store.blender.org/)).
  Avoid claiming a stripped GPL binary is a separate work; avoid AGPL unless
  intentional; keep trademarks separate.

## 5. Current repo baseline

`remesh-studio` is a single crate (`Cargo.toml` MIT, eframe 0.37 wgpu, rfd,
ureq, flate2, bytemuck, png, serde). No `.git` yet. Engine: SDF → surface nets →
Laplacian relaxation, uniform grid-aligned quads, no feature preservation,
no edge flow, no UVs on remesh output (importer keeps source UVs only).
Kanban board tracks 8 epics and 27 subtasks; subtask hierarchy is encoded with
`epic:N` tags and dependencies because this DSH build's `kanban` tool cannot
resolve parent IDs (all `add --parent` and direct board writes with `parent`
fail with "parent task N does not exist").
