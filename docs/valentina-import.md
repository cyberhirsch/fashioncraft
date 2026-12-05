# Valentina / Seamly2D pattern import

`garment::valentina_import` reads a draft (`.val`) and its individual measurements (`.vit`)
and returns each piece's main path as a closed outline in metres, +Y down. The desktop
adapter is **File → Import → Valentina / Seamly2D patterns…** (`file.import_valentina`); it
reuses the SVG importer's review dialog and the same prepared edit
(`svg_import::prepare_outlines`). New panels are named after their piece and get the IDs
`val_1`, `val_2`…

A draft is a list of construction tools whose lengths and angles are formulas. The reader
replays them once with the measurements it is given. **The result is not parametric**:
changing a measurement afterwards means importing again. Formulas are evaluated by
`garment::formula` (arithmetic, comparisons, `a ? b : c`, calls with `;` or `,` between
arguments).

Written from the public file schema of both programs and the published behaviour of their
tools. No code from Valentina, Seamly2D or any other reader is used, and the fixtures in
`tests/fixtures/valentina` were written by hand for this repository.

## What is read

| Part | Support |
|---|---|
| Units | `mm`, `cm`, `inch`, in the draft and in the measurements; values are restated in the draft's unit |
| Measurements | `.vit`: every `m` with a number or a formula over the measurements before it. Found from the path the draft names: as written, relative to the draft, or by file name beside it. `.vst` (multisize) is refused |
| Variables | `increments` / `variables`, evaluated when first used; `Line_A_B`, `AngleLine_A_B`, `Spl_A_B`, `SplPath_A_B` |
| Points | `single`, `endLine`, `alongLine`, `shoulder`, `normal`, `bisector`, `lineIntersect`, `height`, `pointOfIntersection`, `pointOfContact`, `triangle`, `lineIntersectAxis`, `curveIntersectAxis`, `cutSpline`, `cutSplinePath`, `cutArc` |
| Curves | `simple`, `simpleInteractive`, `cubicBezier`, `path`, `pathInteractive`, `cubicBezierPath`; arcs `simple` and `arcWithLength` |
| Operations | `rotation`, `flippingByLine`, `flippingByAxis`, `moving` without a rotation |
| Pieces | `details/detail` and `pieces/piece`: point, curve and arc nodes, `reverse` and `excluded` |

Angles are degrees, counter-clockwise on screen with +Y down: direction `a` is
`(cos a, -sin a)`.

## What is not

Listed in the dialog as conversion losses, never guessed:

- Seam allowances, notches (passmarks), internal paths, grainlines, labels and pins. The
  outline is the sewing line.
- Curves stay curves only up to the chord tolerance: they become polygon edges.
- Elliptical arcs, true darts, intersections of two curves, arcs or circles, tangents,
  united pieces, `moving` with a rotation, and any tool not in the table. A piece that
  needs one is left out and named; the other pieces are still read.
- A formula that uses a measurement when no measurements file is loaded: the tool is
  skipped, with the name of the missing variable.
- No seam is inferred between pieces.

Pieces of one draft lie over each other in the draft. Unlike SVG outlines, they may be
selected together: each becomes its own panel, laid out side by side.

Where a tool has two solutions the reader takes: for `pointOfContact`, the crossing on the
segment, else the one nearer the first point; for `triangle`, the one further along the
axis; for `bisector`, the half of the smaller angle. These follow the published behaviour
and have not been compared with either program's output on a shared file.

## Limits

8 MiB per file, 200,000 elements, depth 64, 128 pieces, 3 to 4,096 points per outline, 48
loss lines. A DOCTYPE is refused.

## Without a window

```powershell
cargo run --locked --no-default-features -j 2 --bin cloth-template -- val-import tests/fixtures/valentina/skirt.val
cargo run --locked --no-default-features -j 2 --bin cloth-template -- val-import skirt.val --measurements body.vit --output skirt-template.json
```

The first prints the pieces, their sizes and the losses as JSON; `--output` also writes an
unsewn garment template (it refuses to overwrite). An agent opens an attached `.val` in the
dialog with `open_attachment`; the person reviews and confirms.

## Tests

```powershell
cargo test --locked --no-default-features -j 2 --test valentina_import -- --test-threads=2
cargo test --locked --no-default-features -j 2 --lib formula -- --test-threads=2
```

`tests/valentina_import.rs` reads the fixture files: the skirt with measurements in two
units (area checked against the exact integral of its hip curve), one of every supported
tool against coordinates worked out by hand, Seamly2D's element names in inches, refusals,
and the prepared edit.
