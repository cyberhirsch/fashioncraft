# PDF pattern import

`garment::pdf_import` reads the vector drawing of a PDF and returns every closed path as an
outline in metres, +Y down from each page's top left. The desktop adapter is
**File → Import → PDF patterns…** (`file.import_pdf_pattern`); it reuses the SVG importer's
review dialog and the same prepared edit (`svg_import::prepare_outlines`). New panels get the
IDs `pdf_1`, `pdf_2`… and are named `Page N · outline M`.

The scale is the file's own: one PDF point is 1/72 inch, times the page's `UserUnit`. A
pattern printed at 1:1, FashionCraft's own print included, comes back at its size. A PDF
drawn at another scale has to be rescaled after import.

Written from the public PDF 1.7 specification (ISO 32000-1). No code from another PDF
reader is used; streams are inflated with `miniz_oxide`. The fixtures in `tests/fixtures/pdf`
are made by `make_fixtures.py` there, written for this repository.

## What is read

| Part | Support |
|---|---|
| File structure | Objects found by scanning the file, so a damaged or missing cross-reference table does not matter; object streams (`/ObjStm`); a truncated file gives the pages that are whole |
| Filters | `FlateDecode` (without predictor), `ASCII85Decode`, `ASCIIHexDecode` |
| Pages | The page tree with inherited `MediaBox`, `Resources` and `UserUnit`; content split over several streams |
| Paths | `m l c v y h re`, painted by `S s f F f* B B* b b*`; `n` (clip only) is not a drawing |
| State | `q Q cm`, and form XObjects through `Do`, nested up to 8 deep |
| Skipped quietly | Text, images (also inline `BI … EI`), colours, line styles, shadings |

## What is not

Listed in the dialog as conversion losses, never guessed:

- Curves become polygon edges within the chord tolerance.
- Open paths: a sewing line drawn as separate strokes is not a piece.
- Closed paths smaller than 20 mm (adjustable: `--min-size-mm`), with more than 4,096
  points, or drawn twice (filled, then stroked: offered once).
- Each page is read on its own: a pattern tiled over several pages is not joined.
- Page rotation (`/Rotate`) is not applied.
- Encrypted files are refused; streams with a predictor or another filter
  (`LZW`, `DCT`, `JBIG2`…) are skipped and named.
- Scanned or image-only patterns have no vector path and are refused.
- Seam allowances, notches, grainlines and labels are not told apart from the sewing line;
  no seam is inferred between pieces.

Outlines from one PDF are drawn apart, so nested or overlapping outlines cannot be selected
together (an allowance drawn around its sewing line, for instance): choose one of them.

## Limits

64 MiB per file, 128 MiB per stream, 512 MiB inflated in all, 2,000,000 objects, 64 pages,
8,000,000 drawing operators, 4,000,000 path points, 512 outlines (the largest are kept).

## Without a window

```powershell
cargo run --locked --no-default-features -j 2 --bin cloth-template -- pdf-import tests/fixtures/pdf/compressed.pdf
cargo run --locked --no-default-features -j 2 --bin cloth-template -- pdf-import pattern.pdf --min-size-mm 5 --output pattern-template.json
```

The first prints the outlines, their sizes and the losses as JSON; `--output` also writes an
unsewn garment template (it refuses to overwrite). An agent opens an attached `.pdf` in the
dialog with `open_attachment`; the person reviews and confirms.

## Tests

```powershell
cargo test --locked --no-default-features -j 2 --test pdf_import -- --test-threads=2
```

`tests/pdf_import.rs` reads the fixture files (object streams, transforms, nested forms,
ASCII85, `UserUnit`, the `v` and `y` shorthands, refusals, a truncated file), checks that
FashionCraft's own 1:1 print comes back at the size of every piece, and builds the prepared
edit.
