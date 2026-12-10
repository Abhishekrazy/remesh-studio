bl_info = {
    "name": "Remesh Studio",
    "author": "Remesh Studio",
    "version": (0, 3, 0),
    "blender": (4, 0, 0),
    "location": "View3D > Sidebar > Remesh",
    "description": "Quad remeshing with the Remesh Studio engine (manual or AI-planned)",
    "category": "Mesh",
}

import os
import shutil
import subprocess
import tempfile

import bpy


def _default_exe():
    here = os.path.dirname(os.path.abspath(__file__))
    root = os.path.abspath(os.path.join(here, ".."))
    for rel in (
        "target/debug/remesh-studio.exe",
        "target/release/remesh-studio.exe",
        "remesh-studio.exe",
    ):
        candidate = os.path.join(root, *rel.split("/"))
        if os.path.isfile(candidate):
            return candidate
    return ""


def _temp_dir():
    """Respect REMESH_STUDIO_TMPDIR for locked-down machines, else system temp."""
    override = os.environ.get("REMESH_STUDIO_TMPDIR", "").strip()
    if override:
        os.makedirs(override, exist_ok=True)
        return tempfile.mkdtemp(prefix="remesh_studio_", dir=override)
    return tempfile.mkdtemp(prefix="remesh_studio_")


def _write_obj(obj, path):
    """Write the evaluated mesh in world space. Pure Python: no io.obj module."""
    depsgraph = bpy.context.evaluated_depsgraph_get()
    evaluated = obj.evaluated_get(depsgraph)
    mesh = evaluated.to_mesh()
    try:
        matrix = obj.matrix_world
        with open(path, "w", encoding="utf-8") as handle:
            handle.write("# Remesh Studio\n")
            for vertex in mesh.vertices:
                co = matrix @ vertex.co
                handle.write(f"v {co.x:.6f} {co.y:.6f} {co.z:.6f}\n")
            for poly in mesh.polygons:
                indices = " ".join(str(i + 1) for i in poly.vertices)
                handle.write(f"f {indices}\n")
    finally:
        evaluated.to_mesh_clear()


def _read_obj(path):
    """Read positions and faces from an OBJ written by the engine."""
    positions = []
    faces = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            if line.startswith("v "):
                parts = line.split()
                positions.append((float(parts[1]), float(parts[2]), float(parts[3])))
            elif line.startswith("f "):
                faces.append([int(token.split("/")[0]) - 1 for token in line.split()[1:]])
    return positions, faces


class REMESH_OT_run(bpy.types.Operator):
    bl_idname = "remesh_studio.run"
    bl_label = "Remesh with Remesh Studio"
    bl_description = "Send the active mesh to the Remesh Studio engine and import the quad result"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        scene = context.scene
        obj = context.active_object
        if obj is None or obj.type != "MESH":
            self.report({"ERROR"}, "Select a mesh object first")
            return {"CANCELLED"}

        exe = bpy.path.abspath(scene.remesh_studio_exe).strip()
        if not exe or not os.path.isfile(exe):
            self.report({"ERROR"}, "Set the Remesh Studio executable in the sidebar panel")
            return {"CANCELLED"}

        tmpdir = _temp_dir()
        src = os.path.join(tmpdir, "input.obj")
        dst = os.path.join(tmpdir, "output.obj")

        try:
            _write_obj(obj, src)
        except Exception as exc:  # noqa: BLE001 - surface any exporter failure to the artist
            self.report({"ERROR"}, f"Could not write the input mesh: {exc}")
            shutil.rmtree(tmpdir, ignore_errors=True)
            return {"CANCELLED"}

        cmd = [
            exe,
            "--headless",
            src,
            dst,
            "--quads",
            str(scene.remesh_studio_quads),
            "--smooth",
            str(scene.remesh_studio_smooth),
        ]
        if scene.remesh_studio_resolution > 0:
            cmd += ["--resolution", str(scene.remesh_studio_resolution)]

        prompt = scene.remesh_studio_prompt.strip()
        if scene.remesh_studio_use_ai and prompt:
            cmd += ["--ai", prompt]
            base = scene.remesh_studio_llm_base.strip()
            if base:
                cmd += [
                    "--llm-base",
                    base,
                    "--llm-model",
                    scene.remesh_studio_llm_model.strip(),
                ]

        try:
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
        except Exception as exc:  # noqa: BLE001
            self.report({"ERROR"}, f"Engine could not run: {exc}")
            shutil.rmtree(tmpdir, ignore_errors=True)
            return {"CANCELLED"}

        if proc.returncode != 0 or not os.path.isfile(dst):
            detail = (proc.stderr or proc.stdout or "").strip()[:400]
            self.report({"ERROR"}, f"Engine error: {detail}")
            shutil.rmtree(tmpdir, ignore_errors=True)
            return {"CANCELLED"}

        try:
            positions, faces = _read_obj(dst)
        except Exception as exc:  # noqa: BLE001
            self.report({"ERROR"}, f"Could not read the engine output: {exc}")
            shutil.rmtree(tmpdir, ignore_errors=True)
            return {"CANCELLED"}
        finally:
            shutil.rmtree(tmpdir, ignore_errors=True)

        if not positions or not faces:
            self.report({"ERROR"}, "Engine produced an empty mesh")
            return {"CANCELLED"}

        mesh = bpy.data.meshes.new(obj.name + "_remesh")
        mesh.from_pydata(positions, [], faces)
        mesh.update(calc_edges=True)
        mesh.validate()

        new = bpy.data.objects.new(obj.name + "_remesh", mesh)
        target_collection = context.collection or context.scene.collection
        target_collection.objects.link(new)

        if scene.remesh_studio_hide_original:
            obj.hide_set(True)

        for selected in context.selected_objects:
            selected.select_set(False)
        new.select_set(True)
        context.view_layer.objects.active = new

        quads = sum(1 for poly in mesh.polygons if len(poly.vertices) == 4)
        self.report(
            {"INFO"},
            f"Remeshed {obj.name}: {len(mesh.polygons)} faces ({quads} quads)",
        )
        return {"FINISHED"}


class REMESH_PT_panel(bpy.types.Panel):
    bl_label = "Remesh Studio"
    bl_idname = "REMESH_PT_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Remesh"

    def draw(self, context):
        layout = self.layout
        scene = context.scene

        layout.operator("remesh_studio.run", icon="MOD_REMESH")
        layout.prop(scene, "remesh_studio_exe")
        layout.separator()

        column = layout.column(align=True)
        column.label(text="Manual")
        column.prop(scene, "remesh_studio_quads")
        column.prop(scene, "remesh_studio_resolution")
        column.prop(scene, "remesh_studio_smooth")
        layout.separator()

        layout.label(text="AI planner")
        layout.prop(scene, "remesh_studio_use_ai")
        if scene.remesh_studio_use_ai:
            layout.prop(scene, "remesh_studio_prompt")
            layout.prop(scene, "remesh_studio_llm_base")
            layout.prop(scene, "remesh_studio_llm_model")

        layout.separator()
        layout.prop(scene, "remesh_studio_hide_original")


CLASSES = (REMESH_OT_run, REMESH_PT_panel)


def register():
    for cls in CLASSES:
        bpy.utils.register_class(cls)

    Scene = bpy.types.Scene
    Scene.remesh_studio_exe = bpy.props.StringProperty(
        name="Engine",
        description="Path to remesh-studio.exe",
        subtype="FILE_PATH",
        default=_default_exe(),
    )
    Scene.remesh_studio_quads = bpy.props.IntProperty(
        name="Target quads", default=8000, min=200, max=400000
    )
    Scene.remesh_studio_resolution = bpy.props.IntProperty(
        name="Resolution", default=0, min=0, max=320, description="0 = auto from the quad target"
    )
    Scene.remesh_studio_smooth = bpy.props.IntProperty(name="Relax", default=2, min=0, max=8)
    Scene.remesh_studio_use_ai = bpy.props.BoolProperty(name="Use AI planner", default=False)
    Scene.remesh_studio_prompt = bpy.props.StringProperty(
        name="Prompt", default="game-ready prop, about 8k quads, crisp edges"
    )
    Scene.remesh_studio_llm_base = bpy.props.StringProperty(
        name="LLM base URL", default="", description="e.g. http://127.0.0.1:11434/v1"
    )
    Scene.remesh_studio_llm_model = bpy.props.StringProperty(
        name="LLM model", default="qwen2.5:7b"
    )
    Scene.remesh_studio_hide_original = bpy.props.BoolProperty(
        name="Hide original", default=True
    )


def unregister():
    for cls in reversed(CLASSES):
        bpy.utils.unregister_class(cls)

    for prop in (
        "remesh_studio_exe",
        "remesh_studio_quads",
        "remesh_studio_resolution",
        "remesh_studio_smooth",
        "remesh_studio_use_ai",
        "remesh_studio_prompt",
        "remesh_studio_llm_base",
        "remesh_studio_llm_model",
        "remesh_studio_hide_original",
    ):
        if hasattr(bpy.types.Scene, prop):
            delattr(bpy.types.Scene, prop)


if __name__ == "__main__":
    register()
