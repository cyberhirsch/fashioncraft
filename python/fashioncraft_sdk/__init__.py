"""FashionCraft's Python SDK: open a garment template, edit it, drape it on the CPU, export it.

    import fashioncraft_sdk as fc

    garment = fc.open("examples/templates/two-panel.json")
    first = garment.panels()[0]["id"]
    garment.layout(first, (0.5, 0.25))      # one undoable edit, like the app's
    report = garment.simulate(steps=30)     # template-only CPU reference solver
    garment.export_obj("drape.obj")
    garment.save("edited.json")

Edits are the operations of FashionCraft's local authoring protocol (``cloth-session``, see
docs/python-sdk.md): ``layout``, ``board_transform``, ``polygon``, ``duplicate``,
``remove_panel``, ``sew``, ``remove_seam``, ``place``, ``mirror`` and ``fabric``, plus
``prepare``/``commit``/``cancel``, ``undo`` and ``redo``. The SDK fills in each request's guard
(the document session and revision) itself. Lengths are metres, angles degrees where a field's
name says so, times seconds.

This package is not the ``fashioncraft`` helper module that File > Import > Python script gives
a script run from the app; that one edits the garment open in the window.
"""
from __future__ import annotations

import json
import os
from typing import Any, Iterable, Sequence

try:
    from . import _native
except ImportError as exc:  # pragma: no cover - only without a build
    raise ImportError(
        "fashioncraft_sdk._native is not built; run scripts/build-python-sdk.ps1 "
        "(see docs/python-sdk.md)"
    ) from exc

FashionCraftError = _native.FashionCraftError

__all__ = ["Garment", "Change", "FashionCraftError", "open", "version"]

#: Commands the authoring protocol accepts, in its own spelling.
COMMANDS = (
    "layout",
    "board_transform",
    "polygon",
    "duplicate",
    "remove_panel",
    "sew",
    "remove_seam",
    "place",
    "mirror",
    "fabric",
)


def version() -> str:
    """The native module's version."""
    return _native.version()


def _path(path: str | os.PathLike) -> str:
    return os.fspath(path)


def _xy(point: Sequence[float]) -> list[float]:
    x, y = point
    return [float(x), float(y)]


class Change:
    """A prepared edit: the template it would make, not yet applied."""

    def __init__(self, data: dict) -> None:
        self.token: str = data["change"]
        self.template: dict = data["template"]
        self.resets_physical_caches: bool = data["resetsPhysicalCaches"]

    def __repr__(self) -> str:
        return f"Change({self.token!r})"


class Garment:
    """One editable garment template and its simulated drape."""

    def __init__(self) -> None:
        self._engine = _native.Engine()

    # -- documents --------------------------------------------------------------------------

    @classmethod
    def open(cls, path: str | os.PathLike) -> "Garment":
        """Open a native garment template file (version 1 or 2)."""
        garment = cls()
        garment._engine.open_file(_path(path))
        return garment

    @classmethod
    def from_template(cls, template: dict) -> "Garment":
        """Open a template given as a dict (the JSON of a native template file)."""
        garment = cls()
        garment._guarded("open", template=template)
        return garment

    def save(self, path: str | os.PathLike) -> None:
        """Write the template as a native template file (it is validated first)."""
        self._engine.save(_path(path))

    def snapshot(self) -> dict:
        """The protocol's snapshot: documentSession, revision, template, canUndo, canRedo."""
        return json.loads(self._engine.snapshot())

    @property
    def template(self) -> dict:
        return self.snapshot()["template"]

    @property
    def revision(self) -> int:
        return self.snapshot()["revision"]

    def panels(self) -> list[dict]:
        return self.template.get("panels", [])

    def seams(self) -> list[dict]:
        return self.template.get("seams", [])

    def request(self, payload: dict) -> dict:
        """Send one raw protocol payload (``{"op": ...}``, guard included) and return the whole
        response envelope. Protocol errors come back in it rather than as exceptions."""
        return json.loads(self._engine.request(json.dumps(payload)))

    def _guarded(self, op: str, **fields: Any) -> dict:
        return json.loads(self._engine.guarded(op, json.dumps(fields)))

    # -- edits ------------------------------------------------------------------------------

    def edit(self, kind: str, **fields: Any) -> dict:
        """Apply one protocol command as an undoable edit; returns the new snapshot."""
        return self._guarded("edit", command={"kind": kind, **fields})

    def prepare(self, kind: str, **fields: Any) -> Change:
        """Compute an edit without applying it; ``commit`` or ``cancel`` it next."""
        return Change(self._guarded("prepare_edit", command={"kind": kind, **fields}))

    def commit(self, change: Change) -> dict:
        return self._guarded("commit", change=change.token)

    def cancel(self, change: Change) -> dict:
        return self._guarded("cancel", change=change.token)

    def undo(self) -> dict:
        return self._guarded("undo")

    def redo(self) -> dict:
        return self._guarded("redo")

    def layout(self, panel: str, origin: Sequence[float]) -> dict:
        """Move a panel on the 2D board (metres); not physics."""
        return self.edit("layout", panel=panel, origin=_xy(origin))

    def board_transform(
        self, panel: str, origin: Sequence[float], rotation_degrees: float
    ) -> dict:
        return self.edit(
            "board_transform",
            panel=panel,
            origin=_xy(origin),
            rotation_degrees=float(rotation_degrees),
        )

    def polygon(
        self,
        points: Iterable[Sequence[float]],
        fabric: str,
        meshing: dict,
        tangents: Iterable[Sequence[float]] = (),
    ) -> dict:
        """Add a drafted panel. ``meshing`` is the native MeshingSettings object."""
        return self.edit(
            "polygon",
            points=[_xy(p) for p in points],
            tangents=[_xy(t) for t in tangents],
            meshing=meshing,
            fabric=fabric,
        )

    def duplicate(self, panel: str) -> dict:
        return self.edit("duplicate", panel=panel)

    def remove_panel(self, panel: str) -> dict:
        return self.edit("remove_panel", panel=panel)

    def sew(self, a: dict, b: dict, reverse: bool = False, ease: bool = False) -> dict:
        """Sew two native boundary references, e.g. ``{"panel": "left", "side": "right",
        "range": [0, 1]}`` (``edge`` names a drafted piece's edge)."""
        return self.edit("sew", a=a, b=b, reverse=bool(reverse), ease=bool(ease))

    def remove_seam(self, seam: str) -> dict:
        return self.edit("remove_seam", seam=seam)

    def place(self, panel: str, placement: dict) -> dict:
        """Set a panel's 3D placement (the native Placement object)."""
        return self.edit("place", panel=panel, placement=placement)

    def mirror(self, panel: str, axis: str, copy_side: int | None = None) -> dict:
        return self.edit("mirror", panel=panel, axis=axis, copy_side=copy_side)

    def fabric(
        self, panel: str, name: str, properties: dict, all_panels: bool = False
    ) -> dict:
        """Set a panel's mechanical fabric (the native FabricProperties object)."""
        return self.edit(
            "fabric",
            panel=panel,
            name=name,
            properties=properties,
            all_panels=bool(all_panels),
        )

    # -- simulation and export ----------------------------------------------------------------

    def simulate(self, steps: int = 30, dt: float = 1.0 / 60.0, threads: int = 2) -> dict:
        """Drape the template on the CPU reference solver for ``steps`` steps of ``dt``
        seconds, continuing an earlier run of the same revision (any edit starts over).
        Returns a report: steps, convergedSteps, seam gaps before and after, lastStep."""
        return json.loads(self._engine.simulate(int(steps), float(dt), int(threads)))

    @property
    def simulated_steps(self) -> int:
        """Steps simulated on the current revision; 0 when the drape is the initial state."""
        return self._engine.simulated_steps()

    def positions(self) -> list[tuple[float, float, float]]:
        """Vertex positions in metres: the drape, or the initial state if not simulated."""
        return [tuple(p) for p in self._engine.positions()]

    def export_obj(self, path: str | os.PathLike) -> None:
        """Write the drape as OBJ: metres, one group per panel, the rest pattern as UVs."""
        self._engine.export_obj(_path(path))

    def export(self, folder: str | os.PathLike) -> None:
        """Write cloth.obj, the pattern SVGs, grain guides, fibre frames and template.json."""
        self._engine.export_artifacts(_path(folder))


def open(path: str | os.PathLike) -> Garment:  # noqa: A001 - mirrors the protocol's verb
    """Open a native garment template file."""
    return Garment.open(path)
