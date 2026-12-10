# Human retopology guide

This guide distils the research in [RESEARCH.md](RESEARCH.md) into a workflow
for using Remesh Studio's Retopo tab. It follows Blender Poly Build, ZBrush
Retopo and TopoGun conventions: draw on a locked high-poly, snap every point,
and build quads along the features that must deform.

## Workflow in the app

1. Open a high-poly mesh (OBJ / GLB / GLTF / USDA / USDZ).
2. Switch to the **Retopo** tab. The source mesh is locked; it is only a
   reference for snapping and later baking.
3. Set the surface offset (small positive value, e.g. 0.001 world units).
4. Click on the surface to place vertices. Every fourth vertex closes a quad;
   pending corners are circled in the viewport.
5. Use **Extrude last edge** to continue a strip from the last two corners, and
   **Trace edge loop** to inspect ring continuity.
6. Enable **Draw guide curves** and drag on the surface to lay a flow guide;
   turn on **Mirror guides** and pick X/Y/Z to mirror strokes across the
   symmetry plane.
7. Toggle **Quality heatmap** to spot irregular interior vertices: orange/red
   dots are valence poles (3/5+), which should sit off silhouettes and away
   from bending zones.
8. **Mirror cage** duplicates the current quads across the chosen plane.
9. **Save cage OBJ** writes the editable low-poly cage.
10. In **Export**, use **Unwrap LSCM** and **Bake maps from source** to produce
    UVs and albedo/normal/AO textures from the high-poly.

## Which part gets which curve-around

| Region | Loop pattern | Why |
|---|---|---|
| Eyes | Concentric rings around the lid aperture; outer ring brow→temple→cheek; spokes merge into forehead/cheek grid at poles | Blink and squint need circumferential loops; radial loops collapse the lid |
| Mouth | Two nested lip loops along the vermilion border; corners feed cheek loops toward ears; vertical chin centre line | Speech and smile deform around the aperture |
| Nose | Rings over the bridge and around each nostril; merge into cheek/eye grid; avoid a ring through the tip crease | Local protrusion with two holes |
| Ears | Concentric helix ring plus inner concha ring; transition poles behind the ear | Fold without pinching |
| Shoulders / armpit | Latitude lines over the deltoid cap narrowing into a tube at the arm root; pole hidden under the armpit | Shoulder rotates through a large range |
| Elbow / knee | 3–5 rings perpendicular to the bend axis, centred on the joint crease; continue as longitudinal bands | Loops perpendicular to bending axes deform smoothly |
| Fingers / toes | Uniform tubes per digit, ring at each knuckle, 3/4-way pole at palm/foot | Small radii need even ring spacing |
| Pelvis | Waist band splitting into two leg tubes; poles in the crotch/gluteal fold | Mirrors the shoulder split |
| General | Loops follow muscle/bone direction and terminate only at poles | Keep poles off silhouettes and high-deformation zones |

Sources: [ZBrush best practices](https://help.maxon.net/zbr/en-us/Content/html/user-guide/3d-modeling/topology/Retopo/06-tips-best-practices/06-tips-best-practices.html),
[ZRemesher guide curves](https://help.maxon.net/zbr/en-us/Content/html/user-guide/3d-modeling/topology/zremesher/using-curves/using-curves.html),
[Blender mesh structure](https://docs.blender.org/manual/en/latest/modeling/meshes/structure.html),
[Blender retopology](https://docs.blender.org/manual/en/latest/modeling/meshes/retopology.html),
[TopoGun docs](http://docs.topogun.com/introduction/getting-started).

## Free models for practice

No clean CC0 high/low *pairs* are common; pair a CC0 high-poly with your own
retopo cage, or subdivide a CC0 low-poly to synthesize a high-poly reference.

| Source | Use | URL / licence |
|---|---|---|
| Poly Haven | CC0 hard-surface props for panel loops, bevels, curvature | [models](https://polyhaven.com/models), [CC0](https://polyhaven.com/license) |
| Sketchfab CC0 + downloadable | Character scans, high/low showcases | [filtered search](https://sketchfab.com/search?features=downloadable&licenses=cc0&q=retopology), [licences](https://sketchfab.com/licenses) |
| Smithsonian 3D / Open Access | Sculptures and cultural objects | [3d.si.edu](https://3d.si.edu/), [open access](https://www.si.edu/openaccess) |
| NASA 3D Resources | Hard-surface spacecraft, rover parts, tools | [science.nasa.gov/3d-resources](https://science.nasa.gov/3d-resources/) |
| Stanford Scanning Repository | Benchmark high-poly scans: bunny ~69k, dragon ~1.13M, Lucy ~28M tris | [repository](https://graphics.stanford.edu/data/3Dscanrep/) — research use *with credit*, not CC0 |
| Blender demo files | Production characters and assets | [download.blender.org/demo](https://download.blender.org/demo/) |
| Quaternius | Low-poly humans/creatures to subdivide into synthetic high-poly | [assets](https://quaternius.com/), [QAL licence](https://quaternius.com/license) |
| Kenney | CC0 low-poly characters and props | [kenney.nl/assets](https://kenney.nl/assets) |

Always record the exact licence of each downloaded asset before shipping it;
do not commit non-CC0 assets into this GPL repository.

## Quality checklist

- ≥95% quads for a subdivision cage; interior valence 4 wherever possible.
- Poles (valence 3/5+) off silhouettes, eyes, knees and elbows.
- Edge loops aligned with principal curvature / deformation axes.
- Edge-length coefficient of variation low (isotropic quads).
- Surface deviation checked after projection; normals coherent.
- Watertight, no non-manifold edges, no self-intersections.
- UV seams placed along quad edge loops in hidden/symmetric areas.
