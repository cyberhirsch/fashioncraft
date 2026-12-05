# Decision: a fast GPU preview solver? — 4 December 2026

**Question.** Is the hybrid GPU VBD + OGC backend (`src/gpu_vbd.rs`) enough for interactive
preview, or does FashionCraft need a second, faster solver beside it (for example XPBD in
compute shaders, as another garment tool runs)?

**Decision.** Do not add a second solver. Keep one solver and make the *preview* a setting of
it: a coarser mesh and the existing Fast preset while drafting, the fine mesh for the final
drape. The one missing piece that evidence points to is not a solver: changing the mesh
resolution throws the drape away, so a coarse preview cannot hand over to a fine drape. That,
and the CPU share of each step on fine meshes, are the next things to work on. Nothing was
implemented in this pass.

The existing backend is **not** enough for interactive work at fine resolution: measured here,
a T-shirt at 8 mm (23,044 vertices) takes 260–290 ms a step and had not closed its seams after
600 steps. But 81 % of that step is contact detection, most of it exact f64 geometry on the
CPU, and the GPU's compute timestamp is 5 %. A second GPU solver would replace the small part.

This rests on the repository's recorded measurements, its code, and one GPU sweep taken in
this pass: see [what was and was not measured](#what-was-and-was-not-measured-in-this-pass).

## Evidence

### 1. At the default resolution the existing backend already runs in real time

All on an RTX 3090 with two CPU threads, complete accepted steps, 1/60 s:

| Scene (source) | Vertices | Iterations | Complete step | Native window |
|---|---:|---:|---:|---:|
| T-shirt, 25 mm ([turbo-perf](turbo-perf.md), 14 Oct, historical) | 2,454 | 8 | 12.35 ms mean while assembling | 59.82 steps/s |
| Dress, 25 mm (same) | 4,094 | 8 | 11.97 ms mean while assembling | 60.01 steps/s |
| Private draped garment ([gpu-contact-search](gpu-contact-search.md), 16 Oct) | 6,731 | 16 | 17.93 ms mean, 22.53 ms P95 | 45.45–54.03 steps/s |
| Same garment after the draped pass ([draped-realtime](draped-realtime.md), 16 Oct) | 6,731 | 16 | 14.76 ms mean, 17.60 ms P95 | 60.59–60.85 steps/s |

So "interactive" is met, with a thin margin, up to about 7,000 vertices. The documents say so
themselves: the last row "establishes realtime throughput on these measured states, not a hard
deadline for every step", and its P95 is above 16.67 ms.

### 2. The gap is fine meshes, and the cost there is not the part a second GPU solver replaces

`ROADMAP.md` records the owner's report: "residual wiggles and slow physical progress on finer
meshes, including an 8 mm editing trial", with the caveat that it is feedback, not a benchmark.
The editor's own range agrees with where the trouble is: the mesh slider goes from 60 mm down
to 8 mm, **High resolution** is 10 mm and **Low resolution** 30 mm (`atelier/menus.rs`). Halving
the particle distance quadruples the vertices: a garment of 6,700 vertices at about 20–25 mm
has on the order of 40,000–60,000 at 8 mm, far outside every row above.

Where a step's time goes on the 6,731-vertex drape ([draped-realtime](draped-realtime.md),
final build): 14.76 ms in all, of which the VBD compute timestamp is 4.07 ms, the exact f64
contact processing on the CPU 3.57 ms, the GPU contact search 1.59 ms, and the rest packing,
uploads, readback, precision refinement and diagnostics. Under a third of the step is the
solver's GPU kernel. A different local solve (XPBD constraint projection instead of VBD vertex
blocks) replaces that third and leaves the rest, unless it also drops the exact contact
geometry and movement bounds, which is the part that makes the cloth not pass through itself.

The sweep taken in this pass (tables [below](#what-was-and-was-not-measured-in-this-pass))
says the same, more strongly, as the mesh gets finer. On the T-shirt the settled step is
10.6 ms at 20 mm (3,786 vertices), 48.4 ms at 12 mm (10,294) and 287 ms at 8 mm (23,044):
six times the vertices, twenty-seven times the step. The GPU compute timestamp grows from
2.8 to 14.5 ms, about with the vertex count; contact detection grows from 5.1 to 233 ms and is
81 % of the 8 mm step, 187 ms of it the exact narrow phase and contact geometry on the CPU.
At 8 mm the largest seam gap was still 107 mm after 600 steps (10 s of cloth time), where 20
and 12 mm had closed to 2–3 mm: the owner's "slow physical progress" is reproduced, as one
run.

### 3. The fast alternative was tried here, and failed on quality

The solver laboratory ([solver-lab](solver-lab.md), 19–20 October) ran XPBD on the same
compiled garment with the same OGC contact. On the saved dress, at four sweeps a step:

| CPU adapter | Steps completed | Final maximum seam gap | Stretch P95 | Separation audit |
|---|---:|---:|---:|---|
| VBD (control) | 350 | 10.7 mm | 14.1 % | pass at every step |
| XPBD / OGC hybrid | 289 | 988.7 mm | 981.2 % | fails on the 289th state |
| Finite AVBD | 350 | 194.6 mm | 83.2 % | pass |
| Full-residual primal | 350 | 11.8 mm | 17.8 % | pass |

The lab's conclusion: "The two new CPU adapters fail the material-quality gate at the tested
budget … None is promoted to the editor." Its XPBD cost per step was also higher than VBD's
(587 ms against 252 ms on the CPU, uncontrolled load), so on matched physics it was neither
faster nor better. `tests/command_registry.rs` still asserts that no `simulation.gpu_xpbd`
command exists; that guard is there on purpose.

An XPBD preview that *is* fast gets there by giving things up: per-constraint compliance in
place of the anisotropic membrane energy, a few constraint sweeps, and contact by simple
projection without movement bounds. That is a different model, not a faster path to the same
drape. `docs/solver-challenge.md` already says how such a thing must be judged: "If any
[setting] change, report a quality/cost comparison instead" of a speed claim, and a new backend
needs "two working adapters" behind a common interface before a selector appears.

### 4. What a second solver would cost here

- **Two answers.** Sewing belongs "to the same implicit objective" (`AGENTS.md`); a preview
  with other seam and contact laws drapes differently, and the user has to learn which view to
  trust. Fit decisions made in the preview would not hold in the final.
- **Hand-over.** Going from preview to final needs a state transfer between solvers with
  different contact assumptions. OGC requires a state without intersections; a projection-based
  preview does not promise one.
- **Maintenance.** `gpu_vbd.rs`, `vbd.wgsl` and the contact shaders are about 1,900 lines with
  opt-in gradient, contact and motion oracles against f64. A second backend needs the same
  care again, on a shared GPU the default test suite cannot use.

### 5. What already serves as a preview, and what is missing

Already there, in the same solver:

- **Fast** preset: 8 iterations at 1/60 s ("Quick previews; may need a final Accurate pass",
  `atelier/environment_ui.rs`), beside Normal (16) and Accurate (32 at 1/120 s).
- **Low resolution** (30 mm) and **High resolution** (10 mm) commands, and the particle
  distance slider.
- Adaptive substeps and a worker clock independent of rendering, so the view stays at the
  display rate when physics falls behind.

Missing, found by reading `atelier.rs`: after **High resolution** or **Low resolution** the
status reads "the drape starts again from the arrangement". A coarse drape is thrown away when
the mesh is refined, so the coarse mesh is not yet a *preview of* the fine one; it is a
separate simulation. That is the gap between what exists and a preview workflow.

## What to do instead, in order

1. **Carry the drape across a change of resolution.** Sample the coarse drape at the fine
   mesh's pattern coordinates (each new vertex is a point of an old triangle in the 2D
   pattern, the same construction `src/retopology.rs` and `src/export_mesh.rs` use for
   export), lift vertices that land inside the body or through other cloth, and continue.
   Rest geometry still comes from the 2D pattern alone; only the starting positions are
   carried. The risk to test is OGC's requirement of a start without intersections: the
   carried state must pass the existing initial-intersection diagnostics or fall back to the
   arrangement.
2. **Repeat the fine-mesh measurement properly.** The sweep below is one run of one garment.
   A matched sweep (30, 20, 12 and 8 mm on the T-shirt and the dress, repeated, with the
   window's cadence) under `docs/solver-challenge.md`'s contract should confirm it before
   work is planned on it.
3. **Then reduce the CPU share**, which the 6,731-vertex profile and this pass's 8 mm run
   (233 of 287 ms in contact detection) say is the larger part:
   exact contact geometry, packing and transfers. This was already priority 1 in the handoff
   ("Reduce exact f64 contact processing and synchronization costs while preserving movement
   restrictions").
4. **Residual wiggles are a convergence and contact-activation matter**, studied in
   [jitter](jitter.md), [settled-jitter](settled-jitter.md) and
   [cpu-contacts-and-jitter](cpu-contacts-and-jitter.md); a second solver with looser contact
   would hide them in the preview and leave them in the final.

Why the 8 mm T-shirt had not closed its seams after 600 steps was not investigated; it may
be step count, convergence at 16 iterations or the movement bounds, and it is the first thing
to look at in item 2.

Revisit this decision if a matched sweep shows the VBD kernel itself, not contact and
transfers, dominating at fine resolution, or if drape carry-over proves unworkable because
carried states cannot be made free of intersections.

## What was and was not measured in this pass

- **Measured in this pass: the hybrid GPU backend at three mesh sizes.** Early on 4 December
  the RTX 3090 was busy (58–67 % utilisation, 8.4–9.3 GB in use by other programs) and no GPU
  run was made. Later the same day it was free (1.9 GB in use, 1–9 % utilisation before each
  run) and this sweep was taken: release build with the desktop feature
  (`cargo build --locked --release -j 2 --bin cloth-fit`), `--gpu-sim`, T-shirt preset from its
  arrangement, 600 steps of 1/60 s (10 s of cloth time), two CPU threads, once each, from
  `metrics.jsonl`:

  | `--mesh-mm` | Vertices | Step, all 600 (mean / median / P95) | Step, last 100 (mean / P95) | Largest seam gap after 600 steps |
  |---:|---:|---:|---:|---:|
  | 20 | 3,786 | 16.1 / 11.5 / 30.3 ms | 10.6 / 11.8 ms | 2 mm |
  | 12 | 10,294 | 46.3 / 48.8 / 54.4 ms | 48.4 / 52.5 ms | 3 mm |
  | 8 | 23,044 | 259.6 / 262.0 / 333.3 ms | 287.1 / 354.0 ms | 107 mm (not closed) |

  Where the last 100 steps' time went (means, ms):

  | `--mesh-mm` | Complete step | Contact detection (`detection_ms`) | of which exact narrow phase / geometry on the CPU | Solve (`solve_ms`) | GPU compute timestamp |
  |---:|---:|---:|---:|---:|---:|
  | 20 | 10.6 | 5.1 | 3.0 / 2.4 | 5.5 | 2.78 |
  | 12 | 48.4 | 28.0 | 8.2 / 6.8 | 20.4 | 5.12 |
  | 8 | 287.1 | 233.3 | 95.4 / 91.1 | 53.9 | 14.54 |

  ```powershell
  cloth-fit --gpu-sim --steps 600 --threads 2 --mesh-mm 8 --output <folder>
  ```

  One run each, one garment, two CPU threads, no window: these are computation times of
  complete steps, not a window cadence, and not a benchmark under
  [solver-challenge](solver-challenge.md)'s contract.
- **Still not measured:** the dress, a window's actual cadence at these sizes (`-UiPerf`),
  more CPU threads, and any run-to-run spread.
- **Measured in this pass: the CPU backend's first steps at three mesh sizes.** Release build
  (`cargo build --release --no-default-features --bin cloth-fit`), default solver (VBD + OGC in
  f64, 16 iterations, 1/60 s), T-shirt preset from its arrangement, 12 steps, two threads, on a
  machine other jobs were using (a compile ran beside it):

  | `--mesh-mm` | Vertices | Triangles | Mean complete step | Per vertex |
  |---:|---:|---:|---:|---:|
  | 20 | 3,786 | 7,138 | 3.61 s | 0.95 ms |
  | 12 | 10,294 | 19,892 | 11.00 s | 1.07 ms |
  | 8 | 23,044 | 45,038 | 25.42 s | 1.10 ms |

  ```powershell
  cloth-fit --steps 12 --threads 2 --mesh-mm 8 --output <folder>
  ```

  These are the hardest steps a drape has (the pieces close their seams from the arrangement,
  so steps are split into parts), on two threads, once each: they are not the settled-drape
  figures of the tables above and are not comparable with them. What they do show is the
  shape: the cost per vertex is nearly flat from 20 mm to 8 mm (0.95 to 1.10 ms), so the step
  grows with the vertex count, about six times from 20 mm to 8 mm. Nothing in that points at
  the local solve as the part that breaks down on fine meshes; it is the amount of work. The
  8 mm T-shirt has 23,044 vertices, 3.4 times the largest garment in the GPU tables.
- **Not run:** the other tool's XPBD solver. Its public description ("Real-time XPBD cloth
  simulation on the GPU") was read as a statement of behaviour only; no code of it was read
  for this decision or copied.

## Sources in this repository

[turbo-perf](turbo-perf.md) · [gpu-contact-search](gpu-contact-search.md) ·
[draped-realtime](draped-realtime.md) · [ogc](ogc.md) · [solver-challenge](solver-challenge.md) ·
[solver-lab](solver-lab.md) · [solver-landscape](solver-landscape-2026-10.md) ·
`ROADMAP.md` · `src/atelier/menus.rs`, `environment_ui.rs`, `atelier.rs` (resolution commands).
