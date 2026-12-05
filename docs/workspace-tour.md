# Workspace tour

Five steps over the live window: 2D pattern board, 3D view, the Sew tool, Simulate and the
toolbar's export button. Each dims everything but its area and shows a card with Skip,
Previous and Next (also Escape, left and right arrow).

- **Start:** "Take the tour" on the welcome card of an empty project (outlined until the tour
  was seen), Help › Workspace tour, or "tour" in the command palette (`help.tour`). It never
  starts by itself.
- **While it runs:** the window under it takes no pointer input or tool keys. Both views and
  the tool rail are shown, and your layout comes back afterwards.
- **Remembered:** finishing or skipping sets `tour_seen` in `preferences.json`.
- **Headless:** `cloth-template tour` prints the steps in English. Agents cannot run the
  command; `guide` is their introduction.

Code: `atelier/tour_steps.rs` (dependency-free), `atelier/tour.rs` (overlay). Tests:
`tests/tour.rs` and the unit tests in `tour.rs` (desktop build). The idea of a step list
comes from formfabric's `frontend/src/dock/tour.ts`; no code was copied.
