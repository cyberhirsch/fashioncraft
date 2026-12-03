# Photo bench (pilot)

Twelve pictures of garments with the `garment_spec` reading a correct answer should give. They
measure what `evals/assistant/photo_spec_cases.json` does not: those cases describe the photo in
words, so reading the picture is never tested.

## What is here

- `photos/`: 12 pictures, 1024 × 1536 px, JPEG.
- `cases.json`: for each picture, the request the person types, the garment to make when the
  picture shows more than one (`target`), and `expected`, which lists every accepted value for
  each `garment_spec` field. `soft` holds fabric and colour, which a photo shows only roughly, so
  they are scored apart. `must_mention` marks the two cases outside `garment_spec` (a polo shirt
  and a trench coat): the Assistant should build the closest garment and name what it could not
  make.

## How the pictures were made

They were generated with ChatGPT's image generation (OpenAI) on 30 November 2026. The text after
each case's `image_prompt` was the same for all of them and is kept in `cases.json`
(`style_suffix`). Each picture was then looked at and its labels set to what the picture shows,
not to what was asked. For example, the navy party dress came out with a box-pleated skirt, so
`plain` and `gathered` are both accepted. `image_prompt` is provenance only. Never send it to the
model under test.

## Limits

- **Synthetic.** These are AI-generated pictures, not real photos. They are cleaner than what
  people attach: a straight front view, a plain background, even light, one garment clearly
  shown. A good score here is necessary but not sufficient.
- **Little variety.** The people are similar (young, slim, light-skinned), every view is from the
  front, and there are no flat lays, hangers, back views, crops, busy backgrounds or phone
  photos. The next batch should add these, and real photos with a known pattern.
- **Small.** One or two pictures per garment kind. Treat a difference of one case as noise.

## How to use it (until there is a runner)

For each case, attach the photo in the Assistant, type `request`, and compare the
`garment_spec` arguments in the conversation log (`assistant-logs/*.jsonl`) with `expected`.
For a cheaper test of reading alone, ask the model only for the `garment_spec` JSON for the
photo, without running it, and score that.

Scoring proposal (per field, as in the NGL paper's per-parameter evaluation): a field is correct
when the value given is in its list; a field not given counts as wrong unless `garment_spec`'s
default is in the list. Report the share of correct fields per case and per field, the soft
fields apart, and for `must_mention` cases whether the reply names each missing feature.
`evals/assistant` does not yet support attachments; a runner needs that first.
