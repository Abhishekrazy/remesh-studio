"""Headless test for the Remesh Studio Blender add-on.

Run:
  blender --background --factory-startup --python-exit-code 1 --python test_addon.py

Set REMESH_STUDIO_EXE to the engine binary, or leave it unset to use the
add-on's default discovery (../target/debug/remesh-studio.exe).
"""

import os
import sys

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

# Keep intermediate OBJ files inside the repo: some sandboxed machines cannot
# write to the redirected system temp directory.
os.environ.setdefault("REMESH_STUDIO_TMPDIR", os.path.abspath(os.path.join(HERE, "..", ".tmp")))

import remesh_studio_addon as addon  # noqa: E402


def main():
    addon.register()

    exe = os.environ.get("REMESH_STUDIO_EXE", "")
    if not exe:
        exe = addon._default_exe()
    if not exe or not os.path.isfile(exe):
        raise SystemExit(f"engine binary not found: {exe!r}")
    print(f"engine: {exe}")

    bpy.ops.mesh.primitive_cube_add(size=1)
    obj = bpy.context.active_object
    assert obj is not None and obj.type == "MESH"

    scene = bpy.context.scene
    scene.remesh_studio_exe = exe
    scene.remesh_studio_quads = 1500
    scene.remesh_studio_resolution = 24
    scene.remesh_studio_smooth = 1
    scene.remesh_studio_use_ai = False

    result = bpy.ops.remesh_studio.run()
    print("operator result:", result)

    names = [o.name for o in bpy.data.objects]
    print("objects:", names)

    new = bpy.data.objects.get(obj.name + "_remesh")
    if new is None:
        raise SystemExit(f"no remeshed object created, objects={names}")

    faces = len(new.data.polygons)
    quads = sum(1 for p in new.data.polygons if len(p.vertices) == 4)
    print(f"remeshed object: {new.name}, faces={faces}, quads={quads}")

    if faces < 100:
        raise SystemExit(f"too few faces: {faces}")
    if quads != faces:
        raise SystemExit(f"expected pure quads, got {quads}/{faces}")

    # Second pass: the AI-planner path (heuristic backend, no model required).
    scene.remesh_studio_use_ai = True
    scene.remesh_studio_prompt = "about 1k quads, game asset"
    scene.remesh_studio_resolution = 0
    bpy.context.view_layer.objects.active = new
    result = bpy.ops.remesh_studio.run()
    print("ai operator result:", result)
    ai_obj = bpy.data.objects.get(new.name + "_remesh")
    if ai_obj is None:
        raise SystemExit("AI pass produced no object")
    ai_faces = len(ai_obj.data.polygons)
    print(f"ai remeshed object: {ai_obj.name}, faces={ai_faces}")
    if ai_faces < 100:
        raise SystemExit(f"AI pass produced too few faces: {ai_faces}")

    print("BLENDER ADDON TEST OK")


main()
