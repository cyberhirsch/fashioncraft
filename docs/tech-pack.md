# Tech pack and bill of materials

A4 PDF for a workshop, written by `src/garment/tech_pack.rs` on the vector and Helvetica
writer of the 1:1 print.

- **UI:** File › Export › Tech pack (PDF)…, or "tech pack" in the command palette
  (`export.tech_pack`). The print's language applies (English, or Spanish when the interface is
  Spanish; Chinese prints English).
- **Headless:** `cloth-template tech-pack GARMENT.json PACK.pdf [--spanish]`. It never
  overwrites a file. The input is a garment template, not a fitting project.

## Contents

1. Garment name, then all pieces side by side at one scale (not to scale on paper), numbered,
   with sewing outlines, holes and grain arrows.
2. Pieces: number and name, fabric, cut count (as drawn + mirrored, "fold" when laid on the
   fold), bounding size, net area, outer perimeter, grain angle.
3. Fabrics: density, piece count, net area, mass, and a total row.
4. Seams: pieces on each side and both sewing-line lengths; zipper seams are marked.
5. Trims (`GarmentTemplate::trims`): type, piece and dimensions.

Tables continue on further pages with their headings repeated.

## Limits

- Areas and masses count one of each authored piece. Cut counts and fold edges are listed but
  **not multiplied in**. No seam allowance, nesting loss, shrinkage or purchase length.
- Perimeter excludes holes. Size is the unrotated material-frame bounding box.
- Text is WinAnsi: other characters (Chinese names, for instance) print as `?`.
- Long cells are cut off with "…".
- No agent tool; no prices, supplier or trim colour fields (the model has none).
