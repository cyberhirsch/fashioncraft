# Python SDK

`fashioncraft_sdk` is a Python package that opens a native garment template, edits it with the
operations of the local authoring protocol, drapes it on the CPU and exports it, all inside the
Python process. It is built from `python/` with PyO3.

## What was already there

Before the SDK, FashionCraft had three script-facing pieces, and they remain unchanged in role:

| Piece | What it does | What it does not do |
| --- | --- | --- |
| File › Import › Python script (`RunPythonScript`, `src/scripting.rs`) | Runs a `.py` file in a separate Python 3 process on the garment open in the window. The script imports a small pure-Python `fashioncraft` helper that reads the garment as JSON and saves it back; the window applies the result as one undoable edit. | No simulation, no export, no protocol validation while the script runs; only from the window. |
| `cloth-session` (`src/session_protocol.rs`) | JSON lines on stdin/stdout: `hello`, `snapshot`, `open`, `edit`, `prepare_edit`, `commit`, `cancel`, `undo`, `redo`, with guards and ten edit commands. | No simulation, no file access, by design. |
| `fashioncraft-cli mcp` (`src/agent.rs`) | MCP tools that act on an open window. | Needs a running window. |

The SDK is the missing piece: an importable, headless library. It reuses the protocol rather
than inventing a second command set (`src/sdk.rs` sends every edit through
`Session::handle_line`) and adds file open/save, a CPU simulation and export.

## Build

Requirements: Rust (the repository's toolchain) and Python 3.10 or newer. The module uses the
stable ABI (`abi3-py310`), so one build serves Python 3.10 to 3.13.

```powershell
.\scripts\build-python-sdk.ps1            # writes python\fashioncraft_sdk\_native.pyd
.\scripts\build-python-sdk.ps1 -Release
```

The script runs `cargo build --locked -j 2 --manifest-path python/Cargo.toml` and copies the
library into the package (`_native.pyd` on Windows, `_native.so` elsewhere). Set
`CARGO_TARGET_DIR` to build elsewhere and `PYO3_PYTHON` to choose the interpreter. Then either
add `python/` to `PYTHONPATH` or copy `python/fashioncraft_sdk` next to your script.

`python/` is a Cargo package of its own, with its own `[workspace]` table and its own
`python/Cargo.lock` (started from the main lock, so every shared crate keeps its version; PyO3
0.27.2 with the eight crates it brings, `indoc`, `memoffset`, `pyo3-build-config`,
`pyo3-ffi`, `pyo3-macros`, `pyo3-macros-backend`, `target-lexicon` and `unindent`, are the only
additions; packages only the desktop build needs drop out). The main build, its `Cargo.lock`
and CI never compile PyO3.

## Test

```powershell
python -m unittest discover -s python/tests -v
```

`python/tests/test_sdk.py` opens `examples/templates/two-panel.json`, edits it, simulates three
steps, exports an OBJ and an artifact folder, reads them back, saves and reopens the template,
and checks undo, prepare/commit and the error codes. The Rust side of the same path is tested in
the default CPU suite by `tests/sdk.rs`, without Python.

## Use

```python
import fashioncraft_sdk as fc

g = fc.open("examples/templates/two-panel.json")
g.layout("left", (0.5, 0.25))           # one undoable edit
g.remove_seam("centre-seam")             # and sew it again:
g.sew({"panel": "left", "side": "right", "range": [0, 1]},
      {"panel": "right", "side": "left", "range": [0, 1]}, reverse=True)
report = g.simulate(steps=30, dt=1/60, threads=2)
print(report["convergedSteps"], report["seamGapAfter"])
g.export_obj("drape.obj")
g.export("out")                          # cloth.obj, pattern SVGs, guides, template.json
g.save("edited.json")
```

| SDK | Protocol |
| --- | --- |
| `fc.open(path)`, `Garment.from_template(dict)` | `open` (the file is read and validated first) |
| `g.snapshot()`, `g.template`, `g.revision` | `snapshot` |
| `g.edit(kind, **fields)` and the helpers `layout`, `board_transform`, `polygon`, `duplicate`, `remove_panel`, `sew`, `remove_seam`, `place`, `mirror`, `fabric` | `edit` with that command |
| `g.prepare(kind, **fields)` → `Change`; `g.commit(change)`, `g.cancel(change)` | `prepare_edit`, `commit`, `cancel` |
| `g.undo()`, `g.redo()` | `undo`, `redo` |
| `g.request(payload)` | any raw payload, response envelope returned as is |
| `g.save(path)` | — (writes a native template file) |
| `g.simulate(steps, dt, threads)`, `g.positions()`, `g.simulated_steps` | — |
| `g.export_obj(path)`, `g.export(folder)` | — |

Fields and units are the protocol's: metres, degrees where a field says so; `sew` takes native
boundary references, `place` a native placement, `fabric` native fabric properties. Guards are
filled in by the SDK. A rejected request raises `fc.FashionCraftError` whose message starts with
the protocol's error code (`invalid_geometry`, `unsupported_operation`, `stale_revision`, …) and
leaves the document as it was.

## Simulation: what it is and is not

`simulate` runs the template-only CPU reference solver, the same one `cloth-template simulate`
runs (`ReferenceSolver::step_garment`, f64, implicit Euler with sewing inside the objective). It
has no avatar, no OGC contact and no GPU: it is the drape of the garment under gravity and its
seams, which is what a template alone defines. Fitting on an avatar (`cloth-fit`, VBD + OGC)
is not exposed yet. The drape belongs to one revision: any edit, undo, redo or reopen discards
it, and the next call starts from the compiled template's initial state. `threads` defaults to
two. A step that does not converge is counted in the report (`convergedSteps < steps`); a step
that fails raises, and the state it left is kept for export.

## Limits

- No avatar fitting, no fitting projects (`FittingProject`), no GPU path.
- No wheel or `pyproject.toml`: the build script places the module inside the source package.
- Only Windows has been built and run; the Linux and macOS branches of the build script are
  untested.
