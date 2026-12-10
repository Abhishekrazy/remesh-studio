# Remesh Studio

A native Rust quad remesher with its own engine, an AI parameter workflow, a
Blender add-on and batch processing. Inspired by the *category* (Exoside Quad
Remesher, AutoRemesher) — no code, binaries or algorithms taken from them.

## Milestones

| # | Scope | State | Verified by |
|---|---|---|---|
| M0 | Own engine: parity SDF → surface nets → relaxation, headless CLI | done | 6 engine tests; watertight output on sphere/torus/cube |
| M1 | egui desktop app: orbit viewer, params, import/export, drag-drop | done | builds clean, GPU smoke run exits 0 |
| M2 | Quality metrics: regularity, edge stats, degenerate count, SDF deviation | done | shown in report panel and `--json` |
| M3 | AI agent loop: OpenAI-compatible client, planner, revise loop, offline fallback | done | mock server test: 2 iterations, auto-revision; heuristic test |
| M4 | In-app AI UX: prompt box, endpoint settings, decision log, Plan & Remesh | done | same thread/code path as CLI agent |
| M5 | Blender add-on: panel, operator, manual + AI modes | done | Blender 5.2 headless: 1536 quads, then 726 via AI pass |
| M6 | Batch mode + dataset logging (JSONL) | done | 3/3 meshes, 6 log records, both manual and prompt modes |
| M7 | MCP server: stdio + HTTP JSON-RPC, six tools, CORS, batch requests | done | `tools/mcp-smoke.py` (stdio, all tools) and `tools/mcp-http-smoke.js` (HTTP, array batch, preflight) |
| M8 | Formats: native glTF/GLB, USDA, USDZ; Blender bridge for binary USD, FBX, STL, PLY, DAE, ABC | done | 27 tests; CLI import + remesh verified on glb, gltf, usda, usdz, usdc, binary usdz |
| M9 | Hardware viewport (wgpu offscreen + depth), async loading, UI restyle | done | 1.5M-tri GLB at 185 fps, screenshot verified |
| M10 | Viewer UI: tabbed panels, textured glTF, render modes, lighting presets, STL/GLB export | done | 30 tests; textured 1.5M-tri GLB, View/Background/Export tabs screenshot-verified |
| M11 | Studio UI refresh: flat graphite/orange system, bundled Inter, pill controls, sticky actions, light/dark themes | done | all six tabs screenshot-verified in both themes; contrast unit test; AI run end-to-end |

## Quick start

```sh
cd remesh-studio
cargo run                                  # desktop app
cargo test                                 # 35 tests (in-repo tools/test-assets)
```

Headless:

```sh
# manual parameters
cargo run -- --headless in.obj out.obj --quads 8000 --smooth 2 --json

# AI-planned: heuristic (no model needed)
cargo run -- --headless in.obj out.obj --ai "game-ready prop, 8k quads, crisp edges"

# AI-planned with a real model
cargo run -- --headless in.obj out.obj --ai "auto retopo for a hero asset" \
  --llm-base http://127.0.0.1:11434/v1 --llm-model qwen2.5:7b

# batch a folder, one JSONL record per run
cargo run -- --headless --batch ./meshes --out ./out --quads 8000

# MCP server for external agents
cargo run -- --mcp                          # stdio (Claude Code / Desktop, Cursor)
cargo run -- --serve 127.0.0.1:8766         # HTTP JSON-RPC, CORS enabled
```

See [docs/MCP.md](docs/MCP.md) for client configs and the tool reference.

## Rendering

The viewport is hardware-rendered: wgpu draws the mesh into an offscreen
depth-tested target and egui composites that texture. There is no software
triangle path, so mesh size no longer affects the UI thread.

glTF/GLB meshes keep their **base-colour texture**: the importer reads
`TEXCOORD_0` and the first material's `baseColorTexture`, decodes the PNG and
samples it in the shader. That is why a character renders as skin, hair and
fabric instead of flat grey.

Controls: **LMB drag** orbits · **RMB or middle drag** pans · **wheel** zooms ·
**Fit** re-centers on the current mesh. Pan speed scales with camera distance,
so it feels the same whether you are inspecting a face or the whole body.

Measured on a 1,498,970-triangle character GLB (78 MB, 929k vertices, 3 PNG
textures):

| Step | Time |
|---|---|
| Import + texture decode + GPU upload | 0.26 s |
| Viewport | 140–190 fps |
| Remesh to 18k quads | 1.7 s |

## Viewer panels

The top bar switches between six panels:

| Panel | Contents |
|---|---|
| Remesh | source, AI prompt + planner settings, manual parameters, batch, last run |
| View | Source/Result toggle, Solid / Clay / X-ray, wireframe overlay, ground grid, brightness (EV), camera presets, model colour |
| Background | Studio / Sunset / Dark / White / Slate gradient presets, solid colours, ambient + directional + light angle/height, reset |
| Animate | auto-rotate with speed |
| Tools | metadata, watertight print check, copy a CLI command for an agent |
| Export | STL (binary), GLB (mesh + normals/UVs), OBJ (quads or triangles) |

Texture-aware rendering applies to imported meshes; the model-colour palette
tints untextured meshes and remesh results.

Wireframe is a GPU line pass capped at 300k triangles. The 1.5M-tri source is
rejected with an inline hint (the UI explains it); remesh first and the
quad result — tens of thousands of triangles — renders its wireframe normally.

## Studio UI

![Studio UI: light theme](docs/screenshots/remesh.png)

![Studio UI: dark theme](docs/screenshots/dark.png)

*Also: [Viewport](docs/screenshots/view.png) · [AI result](docs/screenshots/ai-result.png)*

The shell is a flat studio system built around graphite, white and one signal
orange (`#FF6A00`), with light and dark palettes from the same tokens:

- **Themes** — sun/moon toggle in the title bar (or `REMESH_THEME=dark|light`);
  the 3D viewport defaults switch with it, and custom mesh colours are kept.
- **Contrast** — every text/background pair is checked against WCAG AA
  (≥4.5:1): ink 17:1, soft text 7:1, faint labels 4.9:1, primary button label
  6.5:1 in light and 7.1:1 in dark. A unit test fails the build if a palette
  regresses. Primary buttons use near-black labels on orange rather than white.
- **Type** — Inter (bundled, SIL OFL) for body and UI, with SemiBold/Bold
  families for tracked uppercase labels; Hack stays as the report monospace.
- **Surfaces** — white/dark panels on a tinted canvas, tinted input fields and
  single-pixel hairlines instead of heavy borders.
- **Controls** — pill buttons (orange primary, graphite/light secondary,
  outlined ghost), segmented tabs, custom toggles, checkboxes and sliders, and
  compact tracked micro-labels for every section.
- **Actions** — Remesh and Plan & Remesh live in a sticky footer, so the primary
  action is always visible while the parameter list scrolls.
- **Viewport** — floating fit / auto-rotate / wireframe buttons, theme-matched
  glass info chips, and an empty-state card with a direct Open Mesh action.
- **Results** — quads/regularity/degenerate/topology/time as small stat tiles;
  presets render as gradient cards and model colours as ring-selected swatches.

The viewport defaults to a light studio gradient in light mode and a graphite
gradient in dark mode, so the model sits on the same sheet as the UI.

Useful environment variables:

| Variable | Effect |
|---|---|
| `REMESH_OPEN=<file>` | load a mesh on startup |
| `REMESH_THEME=dark\|light` | force a theme; otherwise the Windows theme is used |
| `REMESH_SCREENSHOT=<png>` | render, save a window screenshot, exit (UI tests) |
| `REMESH_SCREENSHOT_DELAY=<n>` | wait n frames before the screenshot; also waits for jobs to finish |
| `REMESH_AUTORUN=ai\|manual` | run one AI or manual remesh after the startup mesh loads |
| `REMESH_WINDOW=<w>x<h>` | initial window size (default 1400x880) |
| `REMESH_SMOKE_FRAMES=<n>` | render n frames then close |

Known artifact: sub-voxel-thin parts (hair cards, straps, cloth sheets) can
produce a few non-manifold edges where the dual surface pinches — an ambiguous
sign pattern on a grid face. It is reported in every run (`non-manifold edges`)
and the AI planner retries on it; the fix is a manifold dual-extraction pass
on the roadmap.

## One-command pipeline

```sh
cargo run -- --pipeline input.obj output_dir
cargo run -- --pipeline input.obj output_dir --gpu   # wgpu compute bake
```

Remeshes the source with voxel QEF, unwraps the cage with LSCM, bakes albedo /
tangent-space normal / AO from the high-poly, and writes `model.obj`,
`model.glb` (with `TEXCOORD_0`) and three 1024×1024 PNGs into `output_dir`.
`--gpu` runs the wgpu compute BVH baker instead of the CPU ray caster; the
kernel is ~24× faster at 2048² (46 ms vs ~1.1 s), with a one-time device/setup
cost of ~1.1 s, and falls back to CPU if no adapter is available.

## Retopology guide

See [docs/RETOPO_GUIDE.md](docs/RETOPO_GUIDE.md) for the artist workflow, the
region-by-region edge-loop patterns (eyes, mouth, nose, joints, digits), a free
high/low-poly model ledger with licences, and a quality checklist.

## Web build

The app runs in a browser through a wasm-bindgen/eframe shell
([`src/web.rs`](src/web.rs), [`index.html`](index.html)):

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --no-default-features --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir dist/pkg \
  target/wasm32-unknown-unknown/release/remesh_studio.wasm
cp index.html dist/
python -m http.server -d dist 8080      # open http://localhost:8080
```

`trunk serve`/`trunk build` also work with [`Trunk.toml`](Trunk.toml) once
trunk is installed. Native-only code (`rfd` dialogs, `ureq` model calls, Blender
bridge, MCP server, `std::time::Instant`) is behind the `native` feature or
guarded by target; `time::Timer` uses `js_sys::Date` on wasm. Drag-and-drop
loads files through `import::load_bytes` with no filesystem access.

The served page shows a visible **Source · GPL-3.0** link for GPLv3 §6(d).
Native CLI/tests: `cargo test`. Web check:
`cargo check --no-default-features --target wasm32-unknown-unknown` (CI runs both).

## Formats

| Format | How it loads |
|---|---|
| `.obj` | native |
| `.glb`, `.gltf` | native (embedded data-URI buffers, external `.bin`, node transforms, strips/fans). Draco/meshopt compression is rejected with a clear message |
| `.usda` | native subset: every `def Mesh` block with `points`, `faceVertexCounts`, `faceVertexIndices`. Hierarchy, transforms and subdivision are ignored |
| `.usdz` | native when the package contains a `.usda` layer; otherwise Blender |
| `.usd`, `.usdc` | Blender bridge |
| `.fbx`, `.stl`, `.ply`, `.dae`, `.abc` | Blender bridge |

The Blender bridge is optional and only used for formats without a native
parser. It auto-detects Blender from `REMESH_BLENDER`, then `PATH`, then
`C:\Program Files\Blender Foundation\Blender *`. It imports the file, bakes
object transforms, merges all mesh objects into one mesh and hands it to the
engine. If Blender is missing you get an actionable error instead of a silent
failure.

Batch mode, `--list` and the MCP tools all accept the same extension set.

## AI workflow

The model never touches geometry. It receives mesh facts (triangle count,
surface area, bounding box diagonal) and the artist's prompt, returns a small
JSON plan (`target_quads`, `resolution`, `smooth_iterations`, `rationale`), and
the engine runs. The result is then measured, and the loop either accepts it or
asks for an adjustment:

```
prompt → plan → remesh → metrics → accept | revise (≤3 iterations)
```

Acceptance rules: watertight and manifold, quad count within ±35% of budget,
under 1% degenerate quads. The same code path is used by the app, the CLI and
Blender.

Works with anything that speaks `POST {base}/chat/completions`:

| Runtime | Base URL | Model example |
|---|---|---|
| Ollama | `http://127.0.0.1:11434/v1` | `qwen2.5:7b` |
| llama.cpp server | `http://127.0.0.1:8080/v1` | `local` |
| LM Studio | `http://127.0.0.1:1234/v1` | whatever is loaded |
| OpenAI / OpenRouter | `https://api.openai.com/v1` | `gpt-4o-mini` |

No model configured? The heuristic planner parses the prompt ("8k", "60k",
"scan", "game", "low poly", "crisp") and still runs the loop. If a configured
endpoint fails, it falls back to the heuristic planner and says so in the
decision log.

## Blender add-on

`blender/remesh_studio_addon.py` — install as a normal Blender add-on, or run
it from the Text Editor. Panel: **3D Viewport → Sidebar → Remesh**.

- Exports the active mesh in world space (pure-Python OBJ, no `io.obj` dependency).
- Runs the engine headless, imports the quad result as `<object>_remesh`.
- Manual controls: target quads, resolution, relax passes.
- AI control: prompt + optional base URL/model; falls back to the heuristic
  planner when no endpoint is set.

Headless verification:

```sh
blender --background --factory-startup --python-exit-code 1 --python blender/test_addon.py
```

## Batch + dataset

`--batch <dir>` remeshes every `.obj` into `remesh_out/` (or `--out`) and
appends one JSON line per file to `remesh_out/runs.jsonl`:

```json
{"timestamp":1793000000,"input":".../cube.obj","output":".../cube_quad.obj",
 "status":"ok","error":null,
 "params":{"target_quads":3000,"resolution":0,"smooth_iterations":2},
 "stats":{"quads":2166,"resolution":27,"boundary_edges":0,...}}
```

That log is the point: input facts + chosen parameters + measured result is
exactly the training data for a parameter predictor and quality scorer later.
Failures are logged too, with the error.

## Engine

1. **Inside/outside** — even-odd ray parity along X, one ray per grid line,
   bucketed by triangle projection. Winding-independent, so inverted and
   inconsistently wound meshes still work. Per-axis sub-voxel jitter plus
   near-hit de-duplication keep rays off shared triangle edges.
2. **Narrow-band SDF** — exact point-triangle distances splatted within 2 voxels;
   ±band elsewhere. Padding (4 voxels) is wider than the band, so the band never
   touches the grid border.
3. **Surface nets** — one vertex per sign-changing cell (average of edge
   crossings), one quad per sign-changing grid edge, oriented inside → outside.
4. **Relaxation** — Laplacian passes remove staircase artifacts.
5. **Metrics** — boundary/non-manifold edges, signed volume, edge length stats,
   quad regularity (all corners 60–120°), degenerate slivers, and |SDF| deviation
   at each vertex (band-limited).

### Measured

| Input | Target | Quads | Watertight | Area error | Volume error | Time |
|---|---|---|---|---|---|---|
| Sphere, 12k tris | 2 000 | 2 278 | yes | −1.2% | −2.0% | 24 ms |
| Torus, 12k tris | 8 000 | 8 204 | yes | −0.7% | −1.7% | 31 ms |
| Cube, 12 tris hard-surface | 1 500 | 1 536 | yes | −8.2% | −2.6% | 2 ms |

## Known limitations

- **Uniform quads, no edge flow and no feature preservation** — sharp corners
  get rounded (that −8.2% cube area). This is the voxel tier, not Quad Remesher's
  tier. Fixing it is the next engine step, not a parameter tweak.
- No symmetry, no density mask/painting, no adaptive octree.
- The viewport is a software projection (painter's algorithm): comfortable to
  ~50k triangles; a wgpu pipeline is needed for hero assets.
- USD support is a static-mesh subset natively; anything with composition,
  instancing or binary crates goes through Blender.
- Deviation is SDF-sampled and band-limited (2 voxels), so it reports fidelity
  relative to resolution, not an exact Hausdorff distance.
- Memory scales with resolution³; 320³ is about 130 MB.
- The Blender add-on writes temporary OBJ files into the system temp directory;
  set `REMESH_STUDIO_TMPDIR` on locked-down machines.

## Roadmap

| Step | Goal |
|---|---|
| Engine 0.2 | QEF dual contouring: sharp features, crease preservation, symmetry |
| Engine 0.3 | Adaptive octree + density mask |
| Engine 0.4 | Field-aligned remeshing (tangent field + integer parametrization) |
| AI 0.5 | Replace the LLM-only planner with a learned parameter predictor trained on `runs.jsonl` |
| AI 0.6 | Vision critique: render four views, let a VLM flag collapsed regions |

## Licensing

Remesh Studio is free software licensed under the **GNU GPL v3 or later**
(`license = "GPL-3.0-or-later"`, full text in [LICENSE](LICENSE)). You may
redistribute and modify it under those terms; the web build must offer its
Corresponding Source from the same place it is served.

All code is original; no code, binaries or algorithms were taken from Exoside
Quad Remesher, QuadriFlow or AutoRemesher. We studied their published algorithms
and cite them in [docs/RESEARCH.md](docs/RESEARCH.md). Blender's `bpy` API is used
from the add-on, which is normal add-on practice and does not affect this
program's license. Dependencies (egui/eframe, rfd, ureq, serde, etc.) are
MIT/Apache/BSD-compatible with GPLv3. The bundled Inter fonts are under the SIL
Open Font License (`assets/fonts/LICENSE.txt`). See
[docs/MONETIZATION.md](docs/MONETIZATION.md) for how commercial use and support
fit within GPLv3.
