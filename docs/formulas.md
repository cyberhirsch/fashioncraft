# Formulas on the pattern

A pattern can carry named measurements and formulas over them. A formula gives the coordinate
of an outline point, the length of a boundary or the size of a dart; when a measurement changes,
every formula is evaluated again and the pattern follows, as one edit that undo takes back.

```
chest = 960        ease = 40          (measurements, millimetres)
half  = (chest + ease) / 2            (a variable)
front: X of point hem from side-left  = half
front: length of side-right           = drop
front: intake of dart diamond_1_1     = chest / 40
```

## What is stored

`GarmentTemplate::formulas` (`src/garment/formulas.rs`), absent in a document without formulas:

```json
"formulas": {
  "measurements": {"chest": 960.0, "ease": 40.0},
  "variables": {"half": "(chest + ease) / 2"},
  "rules": [
    {"panel": "front", "target": {"kind": "point_x", "point": "hem", "from": "side-left"}, "formula": "half"},
    {"panel": "front", "target": {"kind": "edge_length", "edge": "side-right", "moving": "end"}, "formula": "drop"},
    {"panel": "front", "target": {"kind": "dart_width", "dart": "diamond_1_1"}, "formula": "chest / 40"}
  ]
}
```

- **Measurements** are numbers in millimetres, by name.
- **Variables** are formulas over the measurements and the other variables. A variable that is
  defined through itself is refused.
- **Rules** name what they set by the pattern's stable identifiers, never by an index: a
  contour point by the boundary that starts at it (as grading does), a boundary by its name, a
  diamond dart by its first boundary.

| `kind` | Sets |
|---|---|
| `point_x`, `point_y` | how far the point at the start of `point` lies from the point at the start of `from`, along the piece's material X (to the right on the board) or Y (downwards) |
| `edge_length` | the length of boundary `edge` along its curve; `moving` is the end that moves (`start`, `center`, `end`) |
| `dart_width`, `dart_height` | the intake (extent along X) and the height (along Y) of a diamond dart, about its middle |

A point's coordinate is measured from another point of the same piece, not from the piece's
origin: every edit re-originates a piece's material coordinates at the corner of its bounding
box, so an absolute coordinate would not stay put.

Formulas are in millimetres; the pattern stays in metres. The grammar is that of
`src/garment/formula.rs`: `+ - * / ^`, parentheses, comparisons, `a ? b : c`, and functions
called with `;` or `,` between arguments. Names start with a letter or `_`.

## How the pattern follows

`authoring::apply` takes four commands. Each returns one `Edit`, so each is one undo step:

| Command | Does |
|---|---|
| `SetMeasurement { name, value_mm }` | sets a measurement, or removes it when `value_mm` is absent |
| `SetVariable { name, formula }` | sets or removes a variable |
| `SetFormula { panel, target, formula }` | sets, replaces or removes the formula on one quantity |
| `ApplyFormulas` | brings the pattern back to what the formulas say after edits by hand |

After each, every rule is evaluated and applied in the order listed (`src/authoring/formulas.rs`),
with the same code the hand edits use: a point is moved (`MovePoints`), a boundary scaled about
the end that stays (`SetLength`), a dart resized. Neighbouring curves follow, seams keep their
boundaries, mirrored pieces follow their partner. A seam on a piece whose outline the formulas
changed is marked `allow_ease`, as the hand edits that resize a boundary do: a formula that
lengthens one side of a seam leaves the two sides unequal, and without the mark the template
would no longer compile. The mark is not taken back when the lengths agree again. The rules are applied again until none moves
anything (within 10⁻⁹ m); rules that undo each other never get there and the command is refused
with "The formulas cannot all hold at once". A refused command changes nothing.

The panels always hold the geometry the formulas last gave. **Loading a document never
re-evaluates:** rest geometry is what the file's 2D coordinates say. A hand edit that moves a
point with a formula on it is allowed; the Formulas window then shows how far the pattern is off
and offers "Apply formulas".

Removing a formula leaves the geometry where it is. Removing a piece removes its formulas. A
measurement or a variable a formula still reads cannot be removed.

Changing a measurement that moves a point changes rest geometry: dependent caches are rebuilt and
the simulation starts over, as after any outline edit. A measurement no formula reads changes
neither.

## Grading

Grade rules are growths from the base size, by the same point names. A formula moves the base
pattern; every other size is the new base plus its growth. `tests/formulas.rs` checks it:
with a 10 mm step on a hem point and the hem at `chest / 2`, size L is 10 mm wider than the base
before and after `chest` changes, and the grading itself is untouched.

The formulas are evaluated once, for the base size. There are no per-size measurements: a size
does not get its own `chest`.

## Where to find it

- **Menu:** Pattern › Formulas and measurements… (`pattern.formulas`). The window lists
  measurements, variables and formulas with their values, and adds a formula to the selected
  piece.
- **Command palette:** "Formulas and measurements…" (also found by `parametric`, `variable`,
  `measurement`, `constraint`).
- **Agents:** the `edit` tool takes the four commands, for example
  `{"SetMeasurement": {"name": "chest", "value_mm": 1040}}`.
- **Command line:**

```powershell
cargo run --locked --no-default-features --bin cloth-template -- formulas pattern.json --set chest=1040 --set ease=60 --output wide.json
```

  Without `--set` it reports the measurements, each variable's value and, for every formula, its
  value and how far the pattern is off, as JSON. The input file is never changed.

## Files and versions

`formulas` is an optional field of template v2 (and so of a fitting project's template). The
version number is unchanged:

- a file without formulas is read and written exactly as before, with no `formulas` key;
- a file with formulas is refused by a build older than this one, like any file that uses a
  field the build does not know (`deny_unknown_fields`).

## Limits

- A formula can leave a seam's two sides unequal, eased rather than refused (see above). Nothing
  keeps a seam's sides equal for you: give both boundaries the same variable.

- Three kinds of quantity only. No formula on an internal line, a notch position, a curve
  handle, a seam allowance, a placement or a fabric value; no distance between two points along
  an arbitrary direction, no angle, no "equal to that other boundary" other than through a shared
  variable.
- A point formula fixes one coordinate relative to one other point. It is not a general
  constraint solver: rules are applied in order and repeated, which settles chains and
  independent rules and refuses conflicts, but can refuse a set that a real solver would satisfy.
- A rule goes stale when its boundary is renamed, split, merged or removed (only removing the
  whole piece is cleaned up). The next evaluation then stops with a message naming the rule;
  remove or re-create it.
- Dart formulas apply to diamond darts (`Shapes › Diamond dart`), within the limits that tool
  has (2–200 mm intake, height at least twice the intake, up to 1 m).
- Measurements are the document's own names. They are not linked to the avatar's measurements,
  to points of measure or to a size chart.
- No import of formulas from other drafting programs here; the evaluator is the one the
  Valentina/Seamly import uses, but that import is separate work.
