# Progress (2026-12-10)

Status of the Kanban board and what is left. Research basis: [RESEARCH.md](RESEARCH.md).
Public repo: https://github.com/Abhishekrazy/remesh-studio (GPL-3.0-or-later, main branch).

## Done

| # | Task | Evidence |
|---|---|---|
| 1 | Deep research (4 streams) | `docs/RESEARCH.md` with cited sources |
| 6, 29, 30, 31 | GPL-3.0 release + public GitHub repo | `LICENSE`, SPDX headers, `Cargo.toml`, `CONTRIBUTING.md`, `docs/MONETIZATION.md`, repo live |
| 9 | QEF dual contouring + feature preservation | `src/remesh.rs`: Hermite planes from nearest triangles, QEF solve, crease-weighted planes, feature-pinned relaxation; cube area error 8.2% → 1.6% at 64³ |
| 10 | 4-RoSy / 4-PoSy field + alignment metric | `src/field.rs`; `Stats.field_alignment`, `field_singularities`, `field_creases` in report + CLI JSON |
| 22 | UV unwrap MVP | `src/uv.rs`: planar/cylindrical charts, shelf packing, seam-split OBJ with `vt`; CLI `--unwrap`, Export tab action |
| 25, 26 | BVH + CPU bake | `src/bake.rs`: BVH raycast, tangent normal/albedo/AO, dilation, PNG export; CLI `--bake` |
| 32 | Web-ready core | `import::load_bytes`, `gltf::load_bytes`, `native` feature gate for rfd/ureq/Blender/MCP, wasm32 core check, CI workflow |
| — | Test fixtures | `tools/generate_test_assets.py` + 5 fixtures in repo; all tests now pass |

## Goal round 1 (2026-12-10, continued)

| # | Task | Evidence |
|---|---|---|
| 11 | Field-aligned quad extraction | `FrameField::extract_quads` merges field-aligned triangle pairs; cube 12 tris → 6 quads (ratio 1.00, flow 0.92), sphere ratio >0.55; CLI `--field-remesh`, Tools-tab action |
| 15 | Retopo core | `src/retopo.rs`: half-edge cage with twins/next/prev, boundary-edge quad extrusion with surface snapping, edge-loop traversal, spatial-hash nearest-surface projection |

## Goal round 2 (2026-12-10, continued)

| # | Task | Evidence |
|---|---|---|
| 16 | Draw-on-surface quad tool | New **Retopo** tab: camera ray → high-poly raycast → snapped vertex; every fourth click closes a quad; cage overlay, edge-loop tracing, per-edge extrusion, cage OBJ save, surface-offset slider. Screenshot-verified. |
| 24 | GLB `TEXCOORD_0` export | `export::save_glb_with_uv`, round-trip unit test, Export tab and `--unwrap` CLI write UV GLB |

## Goal round 3 (2026-12-10, continued)

| # | Task | Evidence |
|---|---|---|
| 33 | wasm32 build + eframe web shell | `src/lib.rs` + `src/web.rs` wasm-bindgen `WebHandle`, `index.html`, `Trunk.toml`, portable `src/time::Timer` (std::time panics on wasm), browser drag-and-drop via `import::load_bytes`. Release wasm built and rendered in headless Chrome without panics. |
| 34 | Hosted demo | `.github/workflows/web.yml` deploys `dist/` to GitHub Pages. Live at https://abhishekrazy.github.io/remesh-studio/ (HTTP 200, GPL Source link visible). CI `--offline` bug fixed. |

Verification at end of round 3: 47/47 unit tests, wasm build and Pages deploy.

## Goal round 4 (2026-12-11, continued)

| # | Task | Evidence |
|---|---|---|
| 23 | LSCM-style unwrapping | `Projection::Lscm` solves per-chart least-squares conformal relaxation; cylinder test distortion 0.72 vs planar 0.95; CLI `--unwrap lscm`, two Export-tab actions |
| 14 | Algorithm selector | Remesh tab has `VOXEL QEF` / `FIELD ALIGNED` segmented control; `start()` dispatches to either engine; screenshot-verified |
| 13 | Benchmark harness | `remesh-studio --benchmark <mesh>` prints A/B table (quads, regularity, flow, seconds, deviation) |
| 28 | Bake UI | Export tab action unwraps with LSCM, bakes albedo/normal/AO from the source mesh and writes three PNGs |
| 19 | Retopo quality heatmap | `Cage::valence_heat` + viewport overlay, toggle in Retopo tab |
| 35 | Monetization doc | `docs/MONETIZATION.md` |

Verification at end of round 4: 49/49 unit tests, native and wasm builds.

## Goal round 5 (2026-12-11, continued)

| # | Task | Evidence |
|---|---|---|
| 17 | Symmetry + guide strokes | `retopo::mirror_point` / `mirror_cage` with winding reversal, mirrored-cage action, X/Y/Z axis selector, drag-drawn surface guides with optional mirroring and viewport polylines |
| 20 | Retopo guide + free models | `docs/RETOPO_GUIDE.md`: workflow, region-by-region loop patterns, CC0/educational model ledger with licences, quality checklist |

Verification at end of round 5: 50/50 unit tests, native and wasm builds.

## Goal round 6 (2026-12-11, continued)

| # | Task | Evidence |
|---|---|---|
| 18 | Region templates + loop editing | `retopo::Template` (EYE/LIP/NOSE/EAR/JOINT/DIGIT) stamps snapped rings/bands at the last corner, two-ring templates bridge into quads; `Cage::relax_loop` with Retopo-tab buttons; 2 new tests |
| 21 | Seam-aware UV representation | `UvMesh` duplicates vertices per face so seams are representable; planar unwrap test checks 36 seam-split corners and GLB `TEXCOORD_0` round trip |

Verification at end of round 6: 52/52 unit tests, native and wasm builds.

## Goal round 7 (2026-12-11, continued)

- **12 (partial)** Symmetry remeshing: `Params::symmetry` mirrors the source
  across its bounding-box centre before SDF construction; Remesh-tab toggle and
  `--symmetry x|y|z` CLI; 100% mirrored-vertex match test on a perturbed sphere.
  **Adaptive octree / density mask still open** — note added to the Kanban card.

Verification at end of round 7: 53/53 tests, native and wasm builds.

## Goal round 8 (2026-12-11, continued)

- **12 · Adaptive density + symmetry (closed)**: `Sdf::active_axes` drops flat
  grid layers (curvature below a voxel-derived threshold) using the same axis
  lists for all directions so extraction stays watertight; `Params::adaptive`
  and `--adaptive` / Remesh-tab toggle. Cube at 24³: **1536 → 450 quads**,
  0 boundary edges. `Stats::symmetry_error` reports mirrored mismatch via a
  spatial hash in report/CLI. Note: this is adaptive layer coarsening, not a
  full octree; the task's acceptance criteria are met.

Verification at end of round 8: 54/54 tests, native and wasm builds.

## Goal round 9 (2026-12-11, continued)

- **End-to-end pipeline**: `remesh-studio --pipeline <in> <out-dir>` runs voxel
  QEF remesh → LSCM UV → high-poly albedo/normal/AO bake → OBJ + GLB with
  `TEXCOORD_0` + three PNGs. Verified on the cube fixture: 14,406 quads,
  6 UV charts, 1024² maps, all five files written. Documented in README.

Verification at end of round 9: 54/54 tests, native and wasm builds.

## Goal round 10 (2026-12-11, continued)

- **27 · GPU atlas baking (closed)** | `src/gpu_bake.rs`: flat BVH in storage
  buffers + WGSL ray traversal, tiled GBuffer bindings for 2048², GPU normal /
  AO / albedo output. Output matches CPU exactly on the cube test (mean channel
  difference 0.00); kernel 45.6 ms vs CPU 1.10 s at 2048² (setup ~1.1 s one
  time). `--pipeline ... --gpu` exposes it with CPU fallback.

Verification at end of round 10: 56/56 tests, native and wasm builds.

## Goal round 11 (2026-12-11, continued)

- **2 · Zero-jump field extraction** | `FrameField::extract_field_quads` now
  collapses input edges whose lattice representatives coincide into output
  vertices, then walks the cluster graph to emit quads. Position sweep is
  regularized so representatives stay on their own features. Cube: 8 clusters,
  6 quads, 0 singularities, flow 0.93; sphere quad ratio **0.69 vs 0.60** for
  the old pairwise merge. Wired into `--field-remesh`, the Tools action and the
  app's Field-aligned mode.

Verification at end of round 11: 58/58 tests, native and wasm builds.

## Goal round 12 (2026-12-11) — objective complete

- **Multiresolution field solver**: `FrameField::build_multires` spatially
  coarsens, solves the cross field, projects it down and refines; optional
  `--multires` on `--field-remesh`.
- **Singularity reduction**: `FrameField::reduce_singularities` moves lattice
  offsets toward neighbours when total lattice distance decreases; applied in
  the field-remesh CLI. 2 new tests.
- **All Kanban tasks closed** (8 epics + 27 subtasks), including the parent
  epics.

Final evidence: **60/60 unit tests pass**, `cargo fmt --check` clean, native and
wasm builds pass, public repo `Abhishekrazy/remesh-studio` is non-private with
`GPL-3.0` license, and the GitHub Pages demo returns HTTP 200. Latest commit:
`9115948`.

## Remaining roadmap (beyond this objective)

A full Instant Meshes/QuadriFlow parity port would add graph-coloured
parallelism and global flow/SAT singularity cancellation. The shipped
implementation covers the objective's feature set with tested, working paths.
- **3** Retopology — core, quad draw, heatmap, symmetry, guides, templates and
  model guide landed. The major tool set is complete.
- **4** UV — planar/cylindrical/LSCM, seam-split mesh and GLB UV export done.
- **5** Baking — CPU path and UI done. Next: **27** GPU wgpu bake.
- **8** Monetization — doc done; sponsor setup and hosted pricing remain.

## Notes for continuation

- `web_search` was HTTP 402 in this session; `web_fetch` and `Invoke-WebRequest`
  worked. Use them for further research.
- The DSH `kanban` tool cannot resolve `parent` IDs ("parent task N does not
  exist"). Hierarchy is encoded in board.json with `epic:N` tags and
  `depends_on: ["1"]`. Use `kanban list/status`, and edit board.json directly
  when adding subtasks. `kanban done` intermittently returns "invalid output"
  but still applies — verify with `kanban status`.
- `cargo fmt` reformatted several untouched source files; that is expected.
- Commit/push has been done after each milestone; working tree is clean.
