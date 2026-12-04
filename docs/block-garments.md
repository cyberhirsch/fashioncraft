# Block garments

patternForge's fourteen garments, sewn, in five sizes (US4, US8, US12, US16, US20)
(`src/block_garments.rs`; see `THIRD_PARTY_NOTICES.md`): `overcoat`, `peacoat`,
`trench-coat`, `suit-jacket`, `suit`, `waistcoat` (patternForge's Vest), `dress`, `skirt`,
`shirt`, `pants`, `jumpsuit`, `bodysuit`, `cape`, `coat`.

`garment_spec` also has archetypes for several of these (`dress`, `skirt`, `trousers`,
`jumpsuit`, `bodysuit`, `cape`, `jacket`); they are unchanged and independent.

Only patternForge's default style of each is ported (no style sliders): A-line dress, skirt
and coat, classic button-front shirt, straight pants, sleeveless jumpsuit and bodysuit,
half-circle cape.

Differences from the original:

- Pieces patternForge cuts on the fold are two sewn halves with a centre seam.
- **Cape:** the neck radius is changed so the two halves' neck edges measure the neck
  opening. In patternForge they measure half of it, and its collar is twice that edge.
- Zippers, slits, marked fold lines and the cape's arm slits are not carried over.

## Use

- **UI:** File › Block garments…, or the command palette (`drafting.block_garments`): choose
  garment and size, then Create, Add or Replace.
- **Headless:** `cloth-template block-garment trench-coat OUT.json --size US12`
  (any name listed above).

## Grade

Bust, waist and hip grow 0, 5.1, 10.2, 17.8 and 25.4 cm from US4; thigh, neck, bicep,
wrist, rise, inseam, back length and hip depth follow as in patternForge. Shoulder width and
garment, sleeve and leg-hem measures do not grade, as in the original defaults; the pants
and jumpsuit also keep one rise and inseam. A cape grows only at the neck.

## Limits

- Fixed body measurements, not the project's avatar. Dart-free development blocks.
- **Draping has not been run or judged.** Pieces compile, seams assemble and the project
  opens on the mannequin; the starting arrangement is flat panels around the body and may
  intersect it or itself.
- Facings, storm flap, belt, epaulettes, waistbands, cuffs, placket strips and gussets are
  unsewn, deactivated pieces (so the bodysuit is open at the crotch). Their buttons are
  omitted. Linings, interfacing, cut counts and roll lines are not recorded.
- Buttonholes, zippers and buckles of the original are not carried over; buttons are.
- No agent tool.
