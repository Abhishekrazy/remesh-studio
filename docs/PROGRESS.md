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

Verification: 47/47 unit tests pass; `cargo fmt --check` clean; native and wasm
builds pass; Web demo workflow succeeded. Latest commit: `9be9962`, pushed to main.

## In progress / next

- **2** Field-aligned remeshing epic — QEF, field metrics and quad-dominant
  extraction landed. Next: **12** adaptive octree / density mask / symmetry,
  **13** benchmark harness, **14** UI algorithm selector. The extraction is a
  triangle-pair merge approximation, not full Instant Meshes zero-jump tracing;
  that upgrade remains on the roadmap.
- **3** Retopology tools — core + interactive quad draw landed. Next: **17**
  symmetry + guide strokes, **18** region templates + loop editing, **19**
  quality heatmap, **20** free model dataset.
- **4** UV unwrapping — planar MVP + GLB UV export done. Next: **21** per-corner
  seam representation, **23** LSCM/xatlas-class unwrapping.
- **5** Baking — CPU path done; **27** GPU wgpu bake, **28** bake UI.
- **7** Web — shell and hosted demo done; optional next: file-input button for
  browsers that do not support drag-and-drop, and GPU feature detection UI.
- **4** UV unwrapping — MVP done; **21** seam-aware per-corner representation and
  **23** LSCM/xatlas-class unwrapping remain. **24** GLB `TEXCOORD_0` export.
- **5** Baking — CPU path done; **27** GPU wgpu bake, **28** bake UI.
- **7** Web — core compiled; **33** wasm-bindgen/eframe shell + trunk scaffolding
  and **34** hosted demo with GPL Corresponding Source link remain.
- **8** Monetization doc drafted; sponsors/pro setup remains.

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
