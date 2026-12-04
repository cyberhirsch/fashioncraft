# Game asset export

The draped garment can leave FashionCraft as a game engine expects clothing: one mesh welded
along its seams, bound to the avatar's bones, with levels of detail. glTF (`.glb`, `.gltf`) and
FBX hold it; OBJ and USD refuse these options with a message that names the formats that do.

| Part | Code | What it does |
|---|---|---|
| Weld | `export_mesh::Surface::welded` (over `weld::weld`) | each seam's two edges share their positions; a seam vertex stays one vertex per piece, with that piece's texture coordinates |
| Levels of detail | `export_mesh::lod::decimate`, `export_mesh::levels` | thins the welded mesh by edge collapses |
| Skin | `export_mesh::skin` | takes the avatar's bone weights and finds the garment's rest pose |
| glTF | `gltf_export::write_with` | `skins`, `JOINTS_0`, `WEIGHTS_0`, `MSFT_lod` |
| FBX | `fbx_export::write_with` (`fbx_export/game.rs`) | `LimbNode` bones, `Skin` and `Cluster` deformers, `BindPose`, `LodGroup` |

Nothing here existed before: the exports wrote separate pieces without bones, and only OBJ could
weld.

## Skin weights

The avatar is posed by linear blend skinning (`src/avatar_rig.rs`): a posed vertex is the
weighted sum of its rest position moved by each of its bones. The garment has no weights of its
own, so:

1. Each garment vertex takes the weights of the nearest point of the **posed** body (the
   weights of that body triangle's corners, blended by the point's place in it).
2. The weights are smoothed a little over the cloth, so that neighbouring vertices do not
   follow different limbs.
3. The four largest are kept and made to sum to one (`skin::INFLUENCES`).
4. The garment's **rest** position is found by undoing the skinning: with weights `w` and bone
   transforms `T` from rest to pose, the draped point is `(Σ w T) rest`, and `Σ w T` is
   inverted.

The file stores the mesh in the skeleton's rest pose. Skinning it by the pose the avatar stands
in gives the drape back; the tests measure that. In any other pose the garment follows the body
by blended rigid motion, as game clothing does. It is not simulated there, and cloth far from
the body (a wide skirt's hem) follows the nearest limb, which is rarely what a skirt should do.

Both sides of a welded seam get the same weights and the same rest position, so the seam stays
closed in every pose.

## Levels of detail

A level is made by collapsing edges of the level before it, cheapest first by the quadric error
of Garland and Heckbert (1997), written here from the paper. A collapse moves one end of an edge
onto the other, so every vertex of a level is a vertex of the full mesh: its position, texture
coordinates and skin weights are the original's and nothing is interpolated.

- A vertex on a piece's outline (sewn or open) only moves along that outline, and both sides of
  a seam move together: seams stay closed and stay in place.
- Corners of a piece, ends of seams and points where more than two outlines meet do not move.
- No triangle may turn over in its piece's pattern coordinates, so UV islands keep their
  outline.
- No triangle's normal may turn by more than about 78°, and a collapse that would pinch the
  surface is refused.

These locks mean a level can stop above its target when only locked edges remain; the count
actually reached is reported, not the count asked for. Each level asks for half the triangles of
the one before; at most four levels (`export_mesh::MAX_LODS`), three from the window and the
agent tool.

## What the files hold

**glTF.** The garment is the node `garment`, further levels `garment_LOD1`, `garment_LOD2`, …,
listed in the first node's `MSFT_lod` extension (declared in `extensionsUsed`, not required, so
a reader without it sees every level as a mesh). With a skin: one `skin` whose joints are the
avatar's bones, inverse bind matrices that move each bone's head to the origin, `JOINTS_0`
(unsigned short) and `WEIGHTS_0` (float) on every primitive, bone nodes placed at rest, and one
animation named `pose` with a single key that turns the bones into the pose the avatar stands
in.

**FBX.** One mesh per level, `garment_LOD0`, `garment_LOD1`, … under a `LodGroup` node when there
is more than one. With a skin: the bones as `LimbNode` models at rest, a `Skin` deformer per
mesh with one `Cluster` per bone that has vertices (indices, weights, `Transform` and
`TransformLink`), and a `BindPose`. Lengths are centimetres, as in the plain FBX export.

A take (an animated drape) cannot be skinned: its frames are vertex motion, written as morph
targets or blend shapes, and the two would be applied on top of each other. The export refuses
the combination. Levels of a take are written, each with its own targets.

## Where to find it

- **Menu:** File › Export › Game asset (skin, LODs)… (`export.game_asset`): format, skin, number
  of levels, whether the avatar is included.
- **Command palette:** "Export a game asset…" (also found by `unreal`, `unity`, `godot`, `lod`,
  `skin`, `rig`).
- **Agents:** `export_garment` with `skin: true` and/or `lods: 0..3`, formats `glb` and `fbx`.
- **Command line:**

```powershell
cargo run --locked --no-default-features --bin cloth-template -- export-mesh shirt.json shirt.glb --project --skin --lods 2
```

  `--weld` alone writes one connected mesh without levels. The command prints the triangle count
  of every level and the number of bones as JSON.

## Measured

On the T-shirt preset (`examples/templates/tshirt.json`, as laid out), `--lods 3`:

| Level | Triangles asked for | Triangles written |
|---|---:|---:|
| full | | 3,212 |
| 1 | 1,606 | 1,606 |
| 2 | 803 | 802 |
| 3 | 401.5 | 402 |

On the same preset fitted to the mannequin in its `Relaxed` pose (1,156 triangles, 658 vertices
welded into 605 positions, 104 bones), `tests/game_export.rs` reads back the GLB and the binary
FBX it wrote and checks: every bone present under its parent, at most four bones a vertex,
weights summing to one, both sides of each seam with the same weights, and the stored rest shape
skinned by the file's own matrices equal to the drape. The pose moves the rest shape by up to
20.7 cm, so the check is not trivial.

The same two files were opened once in Blender 5.2 (`blender -b`, its glTF and FBX importers):
104 bones, an armature modifier on every level, at most four bones a vertex, weights summing to
one within 6·10⁻⁸. Posed by the GLB's own `pose` animation, the garment lies within 0.3 µm of the
drape; the FBX's rest shape lies within 0.4 µm of the GLB's. Blender does not know `MSFT_lod`:
it imports the lower levels of the GLB into a hidden "Orphan Nodes" collection.

## Limits

- The weights come from the nearest body point, with no regard for layers, pockets or parts
  meant to hang free. There is no weight painting and no per-piece override.
- The rest pose is found per vertex; where the body's weights change fast under loose cloth
  (armpit, crotch), the rest-pose garment can crease or pass through the rest-pose body. The
  posed result is exact; the stored rest shape is not checked for self-intersection.
- Levels are thinned from the simulation triangles. The quad remesh (`docs/quad-mesh-export.md`)
  cannot be combined with welding, levels or skin.
- `MSFT_lod` carries no switching distances; FBX `LodGroup` thresholds are left to the engine.
- The avatar, when included with a skin, is written in its rest shape on the same skeleton
  with its own weights; without a skin it is written as it stands.
- Not opened in Unreal, Unity or Godot. Blender 5.2 read both files once (see Measured); that
  check is not part of the test suite. FBX stores no pose (bones at rest, a `BindPose`); only
  glTF carries the pose, as its `pose` animation.
- On a garment that is arranged but not yet simulated, the two sides of a seam stand apart and
  still share one set of weights (their mean), taken at two places.
- rustle3d's game export was read for what such an export should contain. No code, names or
  comments of it are used.
