# Weave generator and woven bands

A fabric's look woven from threads, and narrow woven bands laid along garment edges. Both are
looks only: nothing here changes mass, stiffness or the drape. Independent design; no loom
software or weaving file format was read, and the result is a drawing of a weave, not a
measured textile appearance.

Code: `src/garment/woven.rs` (generator, band geometry), `src/cloth.wgsl` and `src/render.rs`
(band overlay), `src/atelier/weave_ui.rs` (window, band cache), `tests/weave_generator.rs`.

## What goes in

`WeaveSpec`, the same JSON in the window, the CLI and the MCP tool:

```json
{
  "threads_per_cm": 15,
  "warp": [{"color_srgb": [150, 32, 28]}],
  "weft": [{"color_srgb": [196, 138, 46]}],
  "draft": {
    "kind": "supplementary_weft",
    "pattern": ["..##..", ".#..#.", "..##.."],
    "thread": {"color_srgb": [212, 168, 62], "fibre": "gold"}
  }
}
```

- `threads_per_cm` (2 to 60): one density for warp and weft.
- `warp`, `weft`: colour sequences, repeated across and along the cloth. A thread has a colour
  and a `fibre`: `wool` (default), `cotton`, `linen`, `hemp`, `silk`, `synthetic`, `gold` or
  `silver`. It may also have
  - `thickness` (0.3 to 2, default 1): its width relative to the other threads. A thread is
    never drawn wider than its spacing;
  - `twist` (0.25 to 4, default 1): how tightly it is twisted, relative to its fibre's own
    twist, and `s_twist`: spun S, so the ridges lean the other way from the usual Z;
  - `groove`, `roughness`, `metalness`, `hairiness` (0 to 1): each in place of the fibre's
    own value;
  - `plies`: colours of other plies twisted into it (a marl); the twist shows them in turn;
  - `dyed` and `dye_length_mm` (default 40): a space-dyed thread, whose colours follow
    `color_srgb` along its length, each over that length, running into each other. With
    several plies each ply is dyed out of step with the others, as in variegated knitting
    yarn (`--example variegated`).
- `irregularity` (0 to 1, default 0.5): slubs (thick and thin places), a wandering thread
  line, colour that varies along each thread, the streaks of its fibres and a fine grain.
  0 is machine-even (a hairy fibre still has its hairs).
- `cover` (0.5 to 1, default 0.84): how much of its pitch a thread fills. Under 0.78
  (`OPEN_WEAVE_COVER`) the holes between threads show through.
- `draft`, one of:
  - `{"kind": "plain"}`
  - `{"kind": "twill", "over": 2, "under": 1, "s": false}`: the warp floats over `over` picks,
    stepping one pick per warp; Z unless `s`.
  - `{"kind": "satin", "shafts": 5, "step": 2}`: warp-faced; `step` shares no factor with
    `shafts`.
    - `{"kind": "grid", "lift": ["##..", "##..", "..##", "..##"]}`: any weave of warp over weft,
    drawn as one repeat: rows are warp threads, columns picks, `#` lifts the warp over the
    weft. The examples `basket`, `rib`, `herringbone` and `diamond_twill` are such grids.
  - `{"kind": "tablet", "cards": [{"holes": [0, 0, 1, 1], "z": false}], "turns": "FFFFBBBB"}`:
    one card per warp cord, its four holes naming threads of `warp` (from 0); `turns` has one
    letter per pick, F forward and B backward. The repeat is the turning sequence, taken as
    often as needed to bring the cards back round.
  - `{"kind": "supplementary_weft", "pattern": [...], "thread": {...}}`: a plain ground with a
    pattern weft. `pattern` rows run across the warp, columns along it; `#` puts the pattern
    thread on top at that crossing. `pattern_from_image` (and **Pattern image…**) reads a
    small black-and-white image, one pixel per crossing.

Two modes share the generator (`WeaveMode`):

- **Endless fabric**: one repeat in both directions, the least common multiple of the draft's
  repeat and the colour sequences. An uneven or hairy weave takes that repeat as often as it
  takes to span 32 threads each way (`UNEVEN_TILE_THREADS`), so that its flaws do not come
  round with every repeat of a small draft.
- **Band** of a width in mm: `round(width_cm × threads_per_cm)` warp threads across, repeating
  only along its length. Each long side is a selvedge: its outermost warp is always plain
  ground (a pattern weft never reaches it) and the relief falls away where the weft turns. A
  pattern narrower than the band is centred across it.

## What comes out

`generate` returns `WovenMaps`; `write_maps` writes `<stem>_basecolor.png`, `_normal`,
`_roughness`, `_metallic`, `_ao`, `_height` and `_opacity` (the names texture sets recognise). Image x runs
along the warp (a band's length), y across it.

| Map | From |
| --- | --- |
| base colour | every thread as a continuous cord in its own colour, darker in the grooves of its twist and where it dives under the thread it crosses |
| height | the thread's rounding, the grooves between its plies, its rise over and dive under the crossing threads; black in the holes |
| normal | the height's slope, OpenGL convention, for a relief of 0.45 × the thread pitch |
| roughness | per fibre (see below), or the thread's own |
| metalness | 1 where a gold or silver thread shows, 0 elsewhere, or the thread's own |
| occlusion | lower in the twist's grooves and where a thread dives under another |
| opacity | white where a thread covers, black in the holes between threads, grey in the fringe of fibres at a thread's edge and on stray hairs |

**Threads.** Each warp and weft thread runs all the way through the cloth at a width of
`cover` × its pitch. Where two cross, the draft says which lies on top; between crossings the
thread shows, easing from over to under, and where neither passes the cloth is open. A loose
plain weave (`cover` 0.6) therefore reads as separate cords going over and under each other.

**Twist.** Every thread is drawn plied: ridges wind round it at a slant, one ply after the
other, so a float shows which way its thread runs. The turn length and groove depth are per
fibre (wool loose and deep, silk fine and shallow, gold a strip wound round a core), and a
whole number of turns fits the tile. The twist is in the height, so the normal and occlusion
maps carry it too.

**Fibres.** A fibre is a preset of four values, each of which a thread may replace:

| fibre | roughness | twist turn (pitches) | groove | hairiness | metal |
|---|---|---|---|---|---|
| wool | 0.86 | 0.62 | 0.55 | 1 | |
| cotton | 0.8 | 0.55 | 0.4 | 0.5 | |
| linen | 0.72 | 0.8 | 0.45 | 0.3 | |
| hemp | 0.78 | 0.9 | 0.5 | 0.6 | |
| silk | 0.42 | 0.45 | 0.22 | 0.06 | |
| synthetic | 0.5 | 0.5 | 0.15 | 0 | |
| gold, silver | 0.26, 0.3 | 0.4 | 0.5 | 0 | yes |

These are looks chosen by eye, not measured values. Silver is gold's metal with the colour
the thread is given.

**Fibre streaks.** Five fibres lie side by side on each ply and follow its twist; each is a
little lighter or darker and a little proud of or sunk into the thread, so base colour, height,
normal and occlusion all show them. They are stronger on a hairy fibre and with
`irregularity`.

**Soft edges.** A thread is a bundle of fibres, so its edge is a fringe, not a line. The
edge of a bare filament is one pixel soft. On a hairy thread the fibres at the edge stand
out of it and leave gaps in it, slanting with the twist: up to half of the thread's half
width (times its hairiness, more on an irregular weave), as far as there is room beside the
thread. The fringe is partly opaque; through it the thread underneath shows, or the hole.
Colour, height, roughness, metalness and occlusion are blended with what lies under the
fringe. A packed weave (cover 1) keeps closed edges. The fringe is a few pixels wide at
0.1 mm per pixel: single fibres are not resolved.

**Stray hairs.** Up to 2.5 hairs per thread pitch (times the thread's hairiness) stand off
each thread: short, slightly bent lines a pixel wide, a little lighter than the thread,
lying over the neighbouring threads and across the holes. They raise the height a little
and are partly opaque in the opacity map. They wrap with the tile.

**Space-dyed threads.** A tile is lengthened (the repeat taken several times) until it holds
one whole dye cycle of its longest dyed thread, up to 160 mm; each thread starts somewhere
else in the cycle.

Resolution: a whole number of pixels per thread, nearest to 0.1 mm per pixel but never fewer
than 12, which the twist needs (15 threads/cm gives 12 px per thread, 0.056 mm; 5 threads/cm
gives 20 px, 0.1 mm). A repeat that would pass 4096 px is drawn coarser (down to 2 px per
thread) and refused beyond that.

For an endless fabric, `fabric_appearance` puts the maps in the fabric's `FabricTexture` slots
with one repeat the size of the tile and a white colour, so every piece cut from the fabric
shows it along its grain; `Command::WovenFabric` stores it with the spec
(`GarmentTemplate::woven_fabrics`) in one undo step. The opacity map is assigned only for an
open weave (`cover` under 0.78), which is then cut away at its holes. The height map is
written but not assigned (parallax costs 24 samples a pixel; assign it by hand in the
Displacement row).

## Bands on garments

`GarmentTemplate::woven_bands` holds `WovenBand { id, panel, edge, width_mm, repeat_mm, maps,
spec }`: a panel ID and a boundary edge's stable name, never vertex indices. Nothing is painted
on the piece. Each time the bands or the mesh change, `band_field` works out from the rest
geometry (`mesh.uv`, metres) which band each face shows:

- a point lies in the band when its distance in the 2D pattern to the edge is under the band's
  width; across the band is that distance over the width (0 at the edge);
- along the band is the arc length of the nearest point of the edge, over `repeat_mm`, so
  motifs follow curves;
- a face takes the band of its piece whose edge is nearest; the shader cuts the band off
  exactly at its width inside the face.

Because of this, editing an outline needs no band to be removed first.

**Seams.** `band_paths` chains phases: where a band's edge ends at a corner where another
band's edge starts (the next edge of the same piece, or the corner a seam sews it to), that
band takes up the coordinate there and carries it on in the same sense. A hem band on a front and a back sewn at the sides runs on across the side
seam without a break. Limits:

- Round a closed loop (a hem all the way round) the last seam shows a jump unless the loop's
  length is a whole number of repeats. The repeat is not stretched to fit.
- Only corners sewn point to point are chained (the seam must reach the edge's end).
- Bands need polygon pieces with named edges.
- At a piece's corner where two banded edges meet, each face shows one band; the join follows
  the mesh, not a mitre.
- Inside a tight concave curve (radius under the band's width) the arc length jumps at the
  curve's medial axis.

**Drawing.** The cloth vertex gains 8 floats (45 in all): the band coordinates and the band's
colour, normal, roughness, metalness, occlusion and opacity layers plus one (0 for none). Band
images are layers of the fabric texture array. Inside the band the shader replaces the fabric's
colour, normal (in the band's own frame), roughness, metalness and occlusion, except in the
holes of the band's opacity map, where the fabric under it shows; on a fabric with
no look of its own the band is drawn over the default one. Bands show on both faces of the
cloth.

**Not yet:** the photoreal render and the glTF, USD, OBJ and FBX exports draw the fabric
without its bands; diagnostic views (strain, pressure, technical) hide them.

## Where it is

- **Fabric inspector › Texture set › Generate weave…**, **Materials › Texture › Generate
  weave…** and the command palette (`materials.generate_weave`): the window, with examples to
  start from, the mode, density, thread cover, irregularity, draft, colour sequences (each thread's **…**
  holds its ply colours, dyed colours, thickness, twist, S twist and its own groove depth,
  roughness, metalness and hairiness) and a live preview. **Apply to
  fabric** weaves the selected piece's fabric; **Add band to selected edge** lays a band along
  the selected outline segment; the piece's bands are listed with **Remove**. Maps are written
  to a `woven` folder beside the project and become image assets (copied with the project when
  it is saved).
- **CLI**:

  ```powershell
  cloth-template weave out\maps --example supplementary_weft --band-mm 30
  cloth-template weave out\maps --spec weave.json --project dress.json --fabric jersey --save dress-woven.json
  cloth-template weave out\maps --spec weave.json --band-mm 30 --project dress.json --piece front --edge hem --save dress-band.json
  ```

  It prints the size, threads, repeat and files as JSON, and never overwrites `--save`.
- **MCP**: `generate_weave` (through `more_tools`): `piece`, `example` or `spec`, and for a
  band `segment` and `band_cm`. One undo step.
- **Edits**: `WovenFabric`, `WovenBand` (same id replaces) and `RemoveWovenBand`; all are
  appearance changes that keep the drape.

## Tests

`tests/weave_generator.rs` weaves, writes the PNG files, reads them back and checks:

- `an_endless_tile_is_one_period_of_the_draft_and_the_colour_sequences`: size, pixel size, no
  shorter period, seamless edges, normal map.
- `twill_and_satin_repeat_over_their_shafts`: repeats, warp share of a 2/1 twill, refused drafts.
- `a_band_is_its_width_times_the_density_in_threads_with_two_selvedges`: 3 cm × 15/cm = 45
  threads × 12 px, the selvedges, and no selvedge on endless cloth.
- `gold_floats_are_metal_and_glossy_and_wool_is_neither`: metalness, roughness and colour at
  every crossing of the pattern.
- `tablet_cards_show_their_holes_in_turn_and_come_back_round`: hole order, Z cards, the
  lengthened repeat.
- `a_black_and_white_image_becomes_the_pattern`.
- `a_draft_grid_weaves_any_lift_pattern_and_the_presets_are_grids`: the grid of plain weave
  equals the plain draft pixel for pixel; basket, rib, herringbone and diamond twill show the
  named thread at every crossing.
- `threads_show_their_twist_in_height_occlusion_and_colour`: grooves along a long float, their
  slant across it, gold.
- `irregular_threads_have_slubs_and_an_even_weave_has_none`: spread of the floats' size, and
  the tile still joining itself.
- `an_open_weave_has_holes_in_its_opacity_map_and_a_packed_one_has_none`: a quarter open at
  cover 0.5, none at 1, and which fabrics get the opacity map.
- `a_space_dyed_plied_thread_changes_colour_along_its_length_and_ply_by_ply`: the lengthened
  tile, every dye colour present, a marl's alternating plies.
- `a_thread_sets_its_own_thickness_twist_and_sheen`: a thick thread covers more than a thin
  one, an S twist mirrors a Z twist, a tighter twist has more grooves, and a thread's own
  roughness and metalness replace its fibre's; silver is metal, cotton is not.
- `hairy_threads_have_stray_fibres_and_bare_ones_have_none`: hairs cross the holes of an open
  wool weave and not of a synthetic one, hairiness 0 removes them, and an uneven tile spans
  32 threads and still joins itself.
- `a_band_continues_its_phase_across_a_sewn_seam`: the dress's two hems at a side seam, in the
  paths and in the faces the renderer gets.
- `a_band_follows_a_curved_edge_at_constant_distance`: a bowed hem; across is the distance to
  the pattern's curve, along is its arc length.
- `bands_and_woven_fabrics_are_looks_saved_with_the_garment`: same physics, round trip,
  replacing, refusing and removing bands, the fabric's texture slots.
