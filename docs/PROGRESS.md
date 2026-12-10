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

Verification: 41/41 unit tests pass; `cargo fmt --check` clean;
`cargo check --no-default-features --target wasm32-unknown-unknown` passes.

## In progress / next

- **2** Field-aligned remeshing engine epic — QEF and field metrics landed, but the
  field is not yet used to *extract* quads. Next: **11** singularity handling and
  quad tracing (Instant Meshes extraction: collapse zero-jump edges, union-find,
  weighted vertex placement, greedy face walk), then **12** adaptive octree /
  density mask / symmetry, **13** benchmark harness, **14** UI mode selector.
- **3** Retopology tools — all subtasks open. Start with **15** half-edge mesh +
  BVH surface projection, then **16** draw-on-surface quads.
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
