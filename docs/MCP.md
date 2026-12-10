# MCP / agent integration

Remesh Studio is an MCP server. Any agent that speaks the Model Context
Protocol can drive it — Claude Code, Claude Desktop, Cursor, or a custom
client — and every action is also a terminal command.

Two transports, identical tools:

| Transport | Command | Use for |
|---|---|---|
| stdio (JSON-RPC lines) | `remesh-studio --mcp` | Claude Code / Desktop, Cursor, any MCP client that spawns a process |
| HTTP (JSON-RPC POST) | `remesh-studio --serve 127.0.0.1:8766` | browser agents, remote workers, `curl`, services |

All tools are synchronous and file-based: pass absolute paths, get JSON
metrics back. Inputs may be `.obj`, `.glb`, `.gltf`, `.usda`, `.usdz` natively;
`.usd`, `.usdc`, `.fbx`, `.stl`, `.ply`, `.dae`, `.abc` go through the Blender
bridge (auto-detected, or set `REMESH_BLENDER`). Nothing is written to stdout
outside the protocol.

## Tools

| Tool | Arguments | Returns |
|---|---|---|
| `list_presets` | — | engine description, parameter ranges, presets, acceptance rules, caveats |
| `list_meshes` | `directory` | `.obj` files in a folder |
| `inspect_mesh` | `input` | triangles, vertices, quads, surface area, diagonal, boundary/non-manifold edges, bounds |
| `remesh` | `input`, `output`, `target_quads?`, `resolution?`, `smooth?` | quads, watertightness, degenerate count, edges, volume, deviation |
| `ai_remesh` | `input`, `output`, `prompt`, `llm_base?`, `llm_model?`, `llm_key?`, `iterations?` | decision log (plan → verdict per iteration) + final metrics |
| `batch_remesh` | `input_dir`, `output_dir?`, `target_quads?`, `smooth?`, `prompt?`, `llm_base?`, `llm_model?` | processed/failed counts, output dir, JSONL log path |

Typical agent flow:

1. `list_presets` — learn the ranges and the caveats.
2. `list_meshes` / `inspect_mesh` — see what it is dealing with.
3. `ai_remesh` — let the planner pick parameters and iterate, or `remesh` with
   explicit numbers when the agent already knows what it wants.
4. Read the returned metrics; retry with different parameters if
   `boundary_edges > 0` or the quad count is far from the budget.

## Claude Code

```sh
claude mcp add remesh-studio -- "C:\path\to\remesh-studio.exe" --mcp
```

## Claude Desktop / Cursor

Add to the client's MCP config (`claude_desktop_config.json`, `mcp.json`):

```json
{
  "mcpServers": {
    "remesh-studio": {
      "command": "C:\\path\\to\\remesh-studio.exe",
      "args": ["--mcp"]
    }
  }
}
```

## HTTP

```sh
remesh-studio --serve 127.0.0.1:8766
```

```sh
curl -s http://127.0.0.1:8766/mcp \
  -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"inspect_mesh",
        "arguments":{"input":"C:\\assets\\scan.obj"}}}'
```

The endpoint accepts a single JSON-RPC message or an array (batch), answers
CORS preflight, and binds loopback by default. It has no authentication — do
not expose it beyond `127.0.0.1`.

## Raw protocol example

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"remesh","arguments":{"input":"C:\\in.obj","output":"C:\\out.obj","target_quads":8000}}}
```

Tool results come back as MCP content blocks: `result.content[0].text` holds a
JSON string, and `result.isError` flags failures (missing file, bad arguments,
engine error).

## Tests

```sh
python tools/mcp-smoke.py remesh-studio.exe     # stdio, all six tools
node tools/mcp-http-smoke.js remesh-studio.exe  # HTTP, batch JSON-RPC, CORS
```
