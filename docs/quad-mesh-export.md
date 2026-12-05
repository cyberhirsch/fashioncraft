# Quad mesh export

The draped garment can leave FashionCraft as a quad mesh: every piece remeshed as quads of a
chosen size along its grain, with triangles only in the strip where the grid meets the outline.
The remesh is `src/retopology.rs` (it already served the OBJ export); `src/export_mesh.rs`
carries it to the other mesh formats and measures the result.

| Format | Faces written | Entry point |
|---|---|---|
| FBX `.fbx` | quads and triangles as polygons | `fbx_export::write_with` |
| USD `.usda` / `.usdz` | quads and triangles (`faceVertexCounts` 4 and 3) | `usd_export::write_with` |
| OBJ `.obj` | quads and triangles | `obj_export::write` with `ObjOptions::retopology` |
| glTF `.glb` / `.gltf` | each quad as two triangles (glTF has no quads) | `gltf_export::write_with` |

`export_mesh::write` picks the format by the file's extension and returns the quality of the
surface it wrote. Alembic, PC2 and MDD still write the simulation triangles.

## How the mesh is made

`export_mesh::Surface` describes an exported mesh by where its vertices lie on the garment:
each vertex is a point of one simulation triangle, as that triangle's three corners and their
weights. Positions of the drape, of every frame of a take, texture coordinates and the UV
layout are then sampled at those points (`Surface::sample`, `Surface::positions`). The pattern's
2D coordinates stay the source of the remesh; the drape is only sampled, never used to rebuild
rest geometry.

- `Surface::plain` is the simulation mesh itself: what every export wrote before, and still
  writes without options.
- `Surface::retopologized` lays a grid of the chosen size along each piece's grain in the
  pattern, keeps the cells the outline does not cross, samples the outline about every quad
  size (keeping its corners), triangulates the strip between the two and pairs those triangles
  into quads where two make a convex, nearly rectangular one.

Pieces stay apart, as in every other export: a seam's two sides are sampled independently, so
their vertices do not coincide along the seam. A take is carried as it was: USD time samples,
glTF morph targets and FBX blend shapes move the quad mesh's vertices.

## Quality

`Surface::quality` (and `export_mesh::quality` for any list of faces) reports what a mesh made
for subdivision, sculpting or hand editing is judged by:

| Measure | Meaning |
|---|---|
| `quad_share` | quads among the faces, 0 to 1 |
| `regular_share` | inside vertices where exactly four edges meet, among the inside vertices |
| `edge_spread` | standard deviation of the edge lengths over their mean; 0 when all are equal |
| `edge_min`, `edge_mean`, `edge_max` | edge lengths on the drape, metres |

Measured on the T-shirt preset (`FittingProject::basic(GarmentKind::Tshirt, 1, …)`, as arranged
before simulation) by `tests/quad_mesh_export.rs`:

| Surface | Vertices | Quads | Triangles | `quad_share` | `regular_share` | `edge_spread` |
|---|---:|---:|---:|---:|---:|---:|
| Quads of 20 mm | 2,168 | 1,920 | 164 | 0.921 | 0.961 | 0.081 |

The test asserts more than 85 % quads, more than 85 % regular inside vertices and an edge
spread under 0.35 at 20 mm, and that the simulation triangles have no quads and under 20 %
regular vertices. These are properties of this remesh on this garment, not a guarantee for every
outline: a piece narrower than about three quad sizes is mostly strip, and its share of quads
falls.

## Where to find it

- **Menu:** File › Export › Quad mesh… (`export.quad_mesh`). The window takes the format, the
  quad size and whether the avatar is included, and shows the measures above for the garment as
  it is draped before anything is written.
- **Command palette:** "Export a quad mesh…" (also found by `quads`, `retopology`, `remesh`).
- **Agents:** `export_garment` takes `quad_mm` and the formats `obj`, `glb`, `fbx`, `usda`.
- **Command line:** `cloth-template export-mesh <input> <output> [--project] [--quad-mm N]
  [--avatar]` writes a template as it is laid out, or a fitting project as it is draped, in the
  format the output's extension names, and prints the measures as JSON.

```powershell
cargo run --locked --no-default-features --bin cloth-template -- export-mesh examples/templates/curved-panels.json output/panels.usda --quad-mm 15
```

## Limits

- Pieces are not joined along seams. OBJ's welded export (`ObjOptions::weld`) still applies only
  to the simulation triangles.
- The quads follow the grain of each piece, not the garment's curvature or its seams: there is
  no cross-field, no singularity placement and no smoothing of the strip.
- Thickness, baked textures and per-piece objects remain options of the OBJ window only.
- Not checked in another application here: the files are read back by this repository's own
  FBX and USD importers and by byte-level checks in the test, not by Blender, Maya or Unreal.

The measure set (share of quads, valence of inside vertices, edge lengths) follows the report of
FormFabric's `ffb-remesh` crate (Apache-2.0); no code of it is included.
