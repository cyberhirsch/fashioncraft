"""Extract the CC0 MakeHuman body, discard helpers, normalize to 1.75 m, in MakeHuman's own
source pose (forearms bent about 47 degrees forward at the elbow).

The bundled assets/makehuman/mannequin.obj and measurements.json are not written by this script
any more: `cargo run --locked --no-default-features --example prepare_mannequin` repeats this
extraction exactly and straightens the rest forearms first (the straight-arm draping A-pose that
every made body rests in). This script keeps the source-pose extraction for comparison and writes
its mannequin.obj and measurements.json into the directory given:

    python3 scripts/prepare-avatar.py OUT_DIR

No MakeHuman program code is used. Standard-library only; deterministic export.
"""
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "assets/makehuman/base.obj"
if len(sys.argv) != 2:
    sys.exit(__doc__)
OUT = Path(sys.argv[1])
OUT.mkdir(parents=True, exist_ok=True)
vertices, groups = [], {}
group = "default"
for line in SOURCE.read_text(encoding="utf-8").splitlines():
    parts = line.split()
    if not parts:
        continue
    if parts[0] == "v":
        vertices.append(tuple(map(float, parts[1:4])))
    elif parts[0] == "g":
        group = parts[1]
    elif parts[0] == "f":
        face = [int(p.split("/")[0]) - 1 for p in parts[1:]]
        groups.setdefault(group, []).append(face)
faces = groups["body"]
used = sorted({i for face in faces for i in face})
minimum = [min(vertices[i][k] for i in used) for k in range(3)]
maximum = [max(vertices[i][k] for i in used) for k in range(3)]
scale = 1.75 / (maximum[1] - minimum[1])
offset = [(minimum[0] + maximum[0]) / 2, minimum[1], 0]
def transform(p):
    return [(p[k] - offset[k]) * scale for k in range(3)]
mapped = {old: new + 1 for new, old in enumerate(used)}
out = ["# MakeHuman CC0 body; normalized to 1.75 metres; helpers removed", "o mannequin"]
out += ["v " + " ".join(f"{v:.10f}" for v in transform(vertices[i])) for i in used]
triangles = 0
for face in faces:
    for k in range(1, len(face) - 1):
        out.append(f"f {mapped[face[0]]} {mapped[face[k]]} {mapped[face[k+1]]}")
        triangles += 1
(OUT / "mannequin.obj").write_text("\n".join(out) + "\n", encoding="utf-8")
landmarks = {}
for name, faces in groups.items():
    if name.startswith("joint-"):
        ids = {i for face in faces for i in face}
        landmarks[name] = transform([sum(vertices[i][k] for i in ids) / len(ids) for k in range(3)])
report = dict(height_m=1.75, scale=scale, offset_source=offset,
              bounds_m=[transform(minimum), transform(maximum)], vertices=len(used), triangles=triangles,
              source_sha256=hashlib.sha256(SOURCE.read_bytes()).hexdigest(), landmarks=landmarks)
(OUT / "measurements.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
print(json.dumps({k: v for k, v in report.items() if k != "landmarks"}, indent=2))
print(json.dumps({k: v for k, v in landmarks.items() if any(s in k for s in ["shoulder", "elbow", "neck", "pelvis", "spine"])}, indent=2))
