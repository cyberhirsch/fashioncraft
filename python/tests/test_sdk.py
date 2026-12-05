"""The Python SDK on a real template file: open, edit, simulate, export, read back.

Run after building the native module (docs/python-sdk.md):

    python -m unittest discover -s python/tests -v
"""
import json
import os
import sys
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, "python"))

import fashioncraft_sdk as fc  # noqa: E402

TEMPLATE = os.path.join(ROOT, "examples", "templates", "two-panel.json")


def obj_vertices(path):
    with open(path, encoding="utf-8") as f:
        return [
            tuple(float(v) for v in line.split()[1:4])
            for line in f
            if line.startswith("v ")
        ]


class SdkTest(unittest.TestCase):
    def test_open_edit_simulate_export_and_read_back(self):
        garment = fc.open(TEMPLATE)
        self.assertEqual(garment.revision, 0)
        names = [p["id"] for p in garment.panels()]
        self.assertEqual(names, ["left", "right"])

        snapshot = garment.layout("left", (0.5, 0.25))
        self.assertEqual(snapshot["revision"], 1)
        self.assertTrue(snapshot["canUndo"])
        self.assertEqual(garment.panels()[0]["layout_2d"], [0.5, 0.25])

        initial = garment.positions()
        report = garment.simulate(steps=3, threads=2)
        self.assertEqual(report["steps"], 3)
        self.assertEqual(report["convergedSteps"], 3, report)
        drape = garment.positions()
        self.assertEqual(len(drape), len(initial))
        # The solver acted: the sewing closes the seam gap, and the cloth moved.
        self.assertLess(report["seamGapAfter"], report["seamGapBefore"])
        moved = max(abs(a[k] - b[k]) for a, b in zip(initial, drape) for k in range(3))
        self.assertGreater(moved, 1e-4)

        with tempfile.TemporaryDirectory() as tmp:
            obj = os.path.join(tmp, "drape.obj")
            garment.export_obj(obj)
            read = obj_vertices(obj)
            self.assertEqual(len(read), len(drape))
            for a, b in zip(read, drape):
                for k in range(3):
                    self.assertAlmostEqual(a[k], b[k], places=9)

            saved = os.path.join(tmp, "edited.json")
            garment.save(saved)
            with open(saved, encoding="utf-8") as f:
                self.assertEqual(json.load(f), garment.template)
            again = fc.open(saved)
            self.assertEqual(again.template, garment.template)

            folder = os.path.join(tmp, "artifacts")
            garment.export(folder)
            for name in ("cloth.obj", "patterns.svg", "template.json"):
                self.assertTrue(os.path.isfile(os.path.join(folder, name)), name)

        garment.undo()
        self.assertEqual(garment.simulated_steps, 0)
        with open(TEMPLATE, encoding="utf-8") as f:
            original = fc.Garment.from_template(json.load(f))
        self.assertEqual(garment.template, original.template)

    def test_prepare_commit_and_errors(self):
        garment = fc.open(TEMPLATE)
        change = garment.prepare("layout", panel="right", origin=[1.0, 0.0])
        self.assertEqual(change.template["panels"][1]["layout_2d"], [1.0, 0.0])
        self.assertEqual(garment.revision, 0)  # nothing applied yet
        garment.commit(change)
        self.assertEqual(garment.revision, 1)

        with self.assertRaises(fc.FashionCraftError) as caught:
            garment.layout("no-such-panel", (0, 0))
        self.assertTrue(str(caught.exception).startswith("invalid_geometry"), caught.exception)
        with self.assertRaises(fc.FashionCraftError):
            garment.edit("teleport")
        with self.assertRaises(fc.FashionCraftError):
            garment.simulate(steps=0)
        self.assertEqual(garment.revision, 1)  # rejected requests change nothing


        garment.remove_seam("centre-seam")
        self.assertEqual(garment.seams(), [])
        garment.sew(
            {"panel": "left", "side": "right", "range": [0, 1]},
            {"panel": "right", "side": "left", "range": [0, 1]},
            reverse=True,
        )
        self.assertEqual(len(garment.seams()), 1)
        self.assertEqual(garment.simulate(steps=1)["convergedSteps"], 1)

        raw = garment.request({"op": "snapshot"})
        self.assertTrue(raw["ok"])
        self.assertIn("documentSession", raw["data"])


if __name__ == "__main__":
    unittest.main()
