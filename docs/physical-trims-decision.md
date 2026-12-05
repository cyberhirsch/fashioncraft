# Decision 12: physical trims

4 December 2026. This page answers one question: should buttons, buttonholes, zippers and
attached objects take part in the simulation, and if so, how? Four sibling garment
applications were read for evidence. They sit beside this repository and are not part of it.
Each one is described by its behaviour only. No code from rustle3d or opendesign was copied.
All paths are given relative to each project's root.

## What the siblings do

### formfabric (Apache-2.0)

- **Fastened buttons.** A fastened button and its buttonhole become a zero-length link. That
  link is an energy term inside the implicit and VBD solves. It is not a correction applied
  after the solve.
  - `trim_bindings` produces a `Fastening` for each fastened pair
    (`native/crates/ffb-pattern/src/trim/bindings.rs:68-73`).
  - The adapter snaps each end to the cloth vertex of greatest barycentric weight. It then
    emits `Binding::Pair { seam: 0, …, stiffness: 0.0 }`
    (`native/crates/ffb-commands/src/sim_cmds/adapter.rs:141-147`).
  - The solver turns the pair into a link element with rest length 0
    (`native/crates/ffb-sim/src/model.rs:208-214`). Stiffness 0 falls back to the default
    link stiffness, so the style's own stiffness parameter is computed but never used.
- **Zippers.** A zipper closes like a seam. Both sides are cut to the closed fraction, and the
  closed part is bound with the ordinary seam binder. The open part has no binding
  (`native/crates/ffb-pattern/src/trim/zipper.rs:7-55`).
- **Topstitch, tape, bond and press.** These stiffen the triangles near their line, and skive
  softens them (`native/crates/ffb-pattern/src/trim/bands.rs:40-119`). This is how formfabric
  approximates fusing.
- **Buttons and hardware as objects are drawn only.** `HardwareBinding` carries a `weight`
  (default 1.5) and a `collide` flag (`native/crates/ffb-pattern/src/trim/bindings.rs:16-20`).
  No solver reads either field. Hardware positions are interpolated from the cloth for display
  only.

### rustle3d (GPL-3.0; behaviour read, nothing copied)

- **Fastened buttons and zippers.** Both become XPBD closure constraints. A zipper closes from
  the bottom stop up to the slider, and its first pair always holds
  (`crates/r3d-commands/src/drape.rs:2680-2716`).
- **How a closure works.** It is a distance constraint whose target shrinks to zero at 0.5 m/s,
  with compliance 1e-9 m/N (`crates/r3d-sim/src/solver.rs:33-44`). It is solved as a position
  step each substep (`crates/r3d-sim/src/cpu.rs:542-555`). This is a position-based method,
  not an energy term in an implicit objective.
- **Interfacing.** Interfacing really changes the cloth: it adds density, thickness, stretch
  and bending stiffness to the triangles under its outline (`crates/r3d-commands/src/fabric.rs:64-102`).
- **Buttons and zippers carry no mass and are not rigid bodies.** They are drawn as discs and
  bands (`crates/r3d-render/src/trims.rs`).

### opendesign (no licence; behaviour read, nothing copied)

- **Zipper, binding and piping tapes add mass.** The tape lowers the inverse mass of its
  particles, at 0.02 kg/m (`crates/od_sim/src/details.rs:182-188`). It also adds stiff XPBD
  distance constraints that span 1 to 4 particles. The two sides of a zipper are stitched
  only while it is closed, and a zipper is either fully open or fully closed.
- **Buttons.** A fastened button is a single zero-length surface stitch, solved in XPBD.
- **Buttons, snaps and buttonholes as objects are drawn only.**

### patternForge (BSD-3)

- `Closure { Button, Buttonhole, Zipper, Buckle, Snap }` is drafting metadata: a position and
  a size for the cutting list (`src/geometry/Piece.h:60-80`).
- The cloth simulation never reads it. Every particle has the same inverse mass
  (`src/sim/ClothSim.cpp:939`).

### Summary

None of the four couples a rigid body to the cloth. None gives a button or a sewn-on object a
mass of its own. Three of them close garments with constraints:

| Project | How closures are solved | Partial zipper | Mass added by a trim |
| --- | --- | --- | --- |
| formfabric | links inside the implicit solve | yes | none |
| rustle3d | XPBD constraints | yes | none |
| opendesign | XPBD constraints | no, open or closed | tapes only |
| patternForge | no closures in the solver | — | none |

## What FashionCraft already has

- **Zippers on seams are physical.** `seam_zippers` in `src/garment/template.rs` sew the closed
  share of a seam like any other seam, inside the same objective. The open share is left
  free. This already matches what formfabric and rustle3d do.
- **Button, buttonhole and zipper trims are drawn only** (`src/garment/trims.rs`). Buttoning
  two pieces together is done with a tack or a seam, both of which are physical.
- **Strengthen** multiplies a piece's five fabric stiffnesses by `STRENGTHEN_FACTOR` (10).
  The piece stays cloth, only much stiffer.
- **Solidify** is real physics in the VBD solver. It adds a quadratic term inside the objective
  (`inertia_target` and `prepare_solid` in `src/vbd.rs`) that draws each vertex toward a
  shape-matching fit of a captured shape. The pull is a 10 Hz spring,
  `SOLIDIFY_STIFFNESS = (2π·10)²` per unit mass, and the rigid motion of the piece is left
  free. Tests: `tests/strengthen_solidify.rs`.
- **The `Object` trim** is a rigid mesh (a buckle, a badge) fixed at a material point. Before
  this decision it was drawn only: it had no mass, and the cloth under it stayed soft.

## Decision

FashionCraft takes two small steps, which together are enough for the legionary use case:

1. **The trim's mass.** An `Object` trim gets an optional `mass_kg`. It is added to the lumped
   masses of the cloth vertices under the object's outline, shared in proportion to the
   vertices' own mass, so the total added is exact. An object smaller than one mesh cell puts
   its mass on the triangle under its centre, by barycentric weight. Inertia and gravity both
   read `mesh.masses`, so the weight acts in every solver, inside the same implicit objective,
   with nothing projected after the step.
2. **A rigid plate.** An `Object` trim gets an optional `rigid` flag. When set, the patch of
   cloth under the object becomes a solidified group, using the existing Solidify term. Its
   reference shape is the patch's flat rest geometry (material u and v, z = 0), taken from the
   2D rest coordinates and never from the drape. The patch then moves only as a rigid plate.

Both fields default to off and are left out of the file when off, so existing files read and
write exactly as before. A trim with either field set counts as physics: placing, moving or
changing it resets the drape (`authoring::same_physics`).

### Not done, and why

- **No rigid body coupled to the cloth.** The object has no inertia tensor and does not
  collide. Its mass and stiffness are carried by the cloth patch under it, so the plate turns
  with that patch, and its turning inertia is the patch's lumped approximation. A true coupled
  rigid body would mean a new kind of unknown in the solver. Nothing in the siblings shows it
  is worth that cost.
- **No button or snap closures.** A tack already fastens two points inside the objective. A
  closing speed, which is rustle3d's approach, is a position-based scheme and does not belong
  in an implicit objective.
- **No mass on zipper tapes.** opendesign does this. It can be added later with the same
  mass-sharing rule along the tape's path, once someone needs it.
- **No rigid plates in the reference solver.** The CPU reference (Newton) solver, used by
  `cloth-template simulate` and the Python SDK, has no Solidify term: there a rigid trim acts
  through its mass only. The VBD solver, on the CPU and in the GPU path (which takes each
  vertex's target from the same `inertia_target`), applies both.

## For the Roman legionary

- **Cingulum plates.** Each plate is an `Object` trim on the belt piece, with its mass (for
  example 40 g) and `rigid` set. The belt hangs heavier, and the cloth under each plate stays
  flat instead of creasing through the metal.
- **Sword on a baldric.** The scabbard is an `Object` trim near the baldric's lower end, with
  about 1.2 kg and `rigid`. The baldric then pulls down and drapes under real load. The sword
  swings with the strap it is fixed to. It does not hang freely on a pivot, because there is
  no coupled rigid body.
- **Armour over a tunic.** Model segmented plates (lorica segmentata) as pieces, set
  Solidify, and use layers so they rest over the tunic. A Strengthened piece stays cloth and
  will still sag. Small fittings such as buckles and hinges are rigid, weighted `Object`
  trims.
- **Not available yet.** Plate-to-plate hinges and chain mail as a material.

## Where it is

- **Code:** `src/garment/trims.rs` (`object_patch`, `add_object_physics`, `Trim::is_physical`),
  called from `GarmentTemplate::compile`.
- **Inspector UI:** "Trim mass" and "Rigid plate" in `src/atelier/trims_ui.rs`.
- **Agent tool:** `mass_g` and `rigid` on the `attach_prop_3d` agent tool.
- **Tests:** `tests/object_trim_physics.rs`.
