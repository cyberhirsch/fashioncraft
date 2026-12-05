# Live Link

While Live Link is on, FashionCraft publishes the draped garment as a USD layer every time the
drape changes: to a folder, and to any program on the same computer that connects to a local
port. It is meant for Unreal Engine's USD Stage, and works with anything that reads USD.

It is one-way. Nothing is read from a receiver, nothing changes the document, and publishing is
not an undo step.

## Turning it on

- **Menu:** File › Export › Unreal Live Link (`link.unreal_live_link`). The entry is checked
  while the link is on. The window shows the folder, the port, the frame count, the layer's size
  and how many receivers are connected.
- **Command palette:** "Unreal Live Link" (also found by `usd`, `stream`, `live`, `unreal`).
- **Agents:** the command runs without a person (`command_run` with the key `link.unreal_live_link`); it
  toggles the link with the window's settings and reports where it publishes.
- **Command line**, for one frame of a saved file, without the window:

```powershell
cargo run --locked --no-default-features --bin cloth-template -- live-link shirt.json C:\link --project --port 47800 --wait-receivers 1
```

  It prints one line `{"port": N, …}` as soon as it listens, publishes the frame once the
  receivers asked for have connected (or after `--timeout-s`, 30 by default), prints the frame's
  manifest and quits.

The folder is `Documents/FashionCraft/LiveLink` unless another is chosen; the layer is
`garment.usda`. The port is 47800 unless changed; "Send to a local port" off publishes to the
folder alone.

## When a frame is published

| Reason | When |
|---|---|
| `start` | the link was turned on: the drape as it is |
| `edit` | the garment was recompiled (pieces, sewing, fabric, mesh): at once |
| `simulation` | the simulation moved the cloth: at most one frame every 100 ms |
| `settled` | the cloth has been still for 100 ms after steps that were not published |

An unchanged drape publishes nothing. The last state of a simulation is never lost: if it fell
between two frames it is published as `settled`.

## Protocol, version 1

### The folder

| File | Content |
|---|---|
| `<name>.usda` | the whole stage: `metersPerUnit = 1`, `upAxis = "Y"`, a mesh per piece with its fabric's material, as File › Export › USD writes it |
| `textures/…` | the fabric images the layer refers to, written once |
| `<name>.link.json` | the manifest of the frame the layer holds |

Each file is replaced atomically: written beside itself as `.<file>.link.tmp` and renamed over
the old one, so a reader sees the old file or the new one and never part of one. The layer is
replaced first and the manifest after it. A reader that polls the manifest and finds a new
`sequence` should check the layer's size and checksum against it and look again a moment later
if they differ (it caught the instant between the two renames, or the next frame).

### The manifest

One JSON object, on one line:

```json
{"protocol":"fashioncraft-live-link","version":1,"sequence":12,"layer":"garment.usda","bytes":482113,"fnv1a64":"9f3c2a1be07d4411","time":1.25,"pieces":4,"points":2816,"reason":"simulation","meters_per_unit":1.0,"up_axis":"Y"}
```

| Field | Meaning |
|---|---|
| `protocol` | always `fashioncraft-live-link` |
| `version` | 1; a receiver refuses a larger one |
| `sequence` | counts frames from 1 since the link was turned on; never repeats or falls |
| `layer` | the layer's file name in the folder |
| `bytes` | the layer's size in bytes |
| `fnv1a64` | FNV-1a, 64 bits, of the layer's bytes, sixteen hexadecimal digits |
| `time` | the simulation's time, seconds |
| `pieces`, `points` | garment meshes in the layer, and their points in all |
| `reason` | `start`, `simulation`, `settled` or `edit` |
| `meters_per_unit`, `up_axis` | what the layer's own header says |

### The port

The sender listens on `127.0.0.1:<port>` only. It never reads. To every connection it writes
frames, each one:

1. the manifest as one line of JSON, ended by `\n`;
2. exactly `bytes` bytes: the layer.

A receiver that connects is sent the latest frame at once. A receiver that reads slower than
frames arrive is sent the latest only, so `sequence` can skip; it never goes back. A receiver
that accepts nothing for two seconds is dropped. When the link is turned off, receivers are
still sent the last frame, then the connection closes.

`live_link::read_frame` is a complete receiver in Rust; in Python it is:

```python
import json, socket
with socket.create_connection(("127.0.0.1", 47800)) as s, s.makefile("rb") as f:
    while line := f.readline():
        manifest = json.loads(line)
        layer = f.read(manifest["bytes"])   # the .usda text of this frame
```

## Unreal Engine

Unreal reads the folder; nothing is installed in the engine and nothing connects to
FashionCraft.

What the Unreal side needs:

1. the **USD Importer** plugin (`USDImporter`) and the **Python Editor Script Plugin**, both
   shipped with the engine, enabled in the project;
2. Live Link turned on in FashionCraft (File > Export > Unreal Live Link), so the folder holds
   `garment.usda`;
3. [`scripts/unreal/fashioncraft_live_link.py`](../scripts/unreal/fashioncraft_live_link.py)
   run in the editor's Python: `py fashioncraft_live_link.py "<folder>"`. It opens the layer on
   a USD Stage actor labelled `FashionCraftLiveLink`, looks at the manifest ten times a second
   and reloads the stage when `sequence` changes and the layer matches its checksum.
   `py fashioncraft_live_link.py stop` ends it.

Without the script, Window > Virtual Production > USD Stage > File > Open on `garment.usda`
shows the drape, and File > Reload fetches the next frame by hand.

The layer is Y-up in metres; Unreal's importer converts to its own Z-up centimetres.

### What was checked against Unreal, and what was not

Checked once, on 4 December 2026, in Unreal Engine 5.8.4 started headless
(`UnrealEditor-Cmd -nullrhi -ExecutePythonScript`) on an empty project with the two plugins,
against a folder the command line had published (T-shirt preset draped, 20 mm mesh, then a
second frame at 12 mm):

- the engine's own USD library opens the layer: 2 meshes, 3,786 points, `upAxis` Y,
  `metersPerUnit` 1, both meshes bound to a material;
- after the next frame replaced the layer and the manifest in the folder, `Stage.Reload()` on
  the open stage gives the new points;
- the receiver script's `read_manifest` and `layer_matches` accept both frames (FNV-1a
  checksum in Python equal to FashionCraft's);
- Unreal's importer turns the layer into a static mesh (10,294 vertices, 19,892 triangles for
  the 12 mm frame) and material instances, upright and in centimetres (bounds centred 1.16 m
  above the ground);
- the script's `stage_actor` spawns a `UsdStageActor` on the layer and `reload_stage` finds
  that actor's stage in the stage cache and reloads it.

Not checked:

- **nothing was seen on screen**: the run had no renderer, and the stage actor reported no
  mesh components there, so whether the garment appears and updates in a viewport is not
  verified;
- the script's tick callback in an interactive editor, and so the whole loop of FashionCraft
  simulating while Unreal follows, at any frame rate;
- materials and textures as Unreal shows them, a garment with fabric images, and any engine
  version other than 5.8.4;
- the TCP port with Unreal: the script uses the folder only.

This is not Epic's Live Link plugin and registers no Live Link source or subject; the name
describes what it does. A native Unreal plugin is not written.

## Limits

- The layer is the whole stage on every frame, as text. On the T-shirt preset that is about
  0.54 MB per frame at a 20 mm mesh (3,786 points) and 1.49 MB at 12 mm (10,294 points); a dense garment at ten frames a second is megabytes a second of disk
  writes. There are no deltas and no binary `.usdc`.
- Only the drape as it stands is published: no take, no time samples, no animation of the
  avatar.
- Mesh topology changes on an edit. A receiver must reload the stage, not only move points.
- One layer, one garment, one link at a time. The settings are not saved with the project or
  the preferences.
- The port is local only by design; there is no authentication and no encryption because
  nothing leaves the computer.

The folder transport, its atomic replacement and the on-change triggers follow FormFabric's Live
Link (`ffb-commands/src/link_cmds.rs`, Apache-2.0, Copyright 2026 NodeAgentc, Inc.; see
`THIRD_PARTY_NOTICES.md`). The manifest and the port are FashionCraft's own.
