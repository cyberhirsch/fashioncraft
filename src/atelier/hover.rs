//! The boundary under the pointer, shared by the 2D and 3D views. The 3D view is drawn before
//! the 2D one, so a single field cleared at the start of each frame let 3D light up 2D but
//! never the reverse. Here either view writes `next` during a frame, both read the latest
//! value, and [`HoverState::promote`] carries it into the next frame, asking for a repaint
//! when it changed, so a hover in 2D shows in 3D one frame later.
use super::*;
use fashioncraft::garment::seam::BoundaryRef;

#[derive(Default)]
pub(super) struct HoverState {
    /// What was hovered last frame: what both views read until one writes this frame.
    prev: Option<BoundaryRef>,
    /// What a view found under the pointer this frame.
    next: Option<BoundaryRef>,
    /// Whether a view wrote this frame (a write of None means "nothing under the pointer").
    written: bool,
}

impl HoverState {
    /// Frame start: this frame's findings become the shared value.
    pub(super) fn promote(&mut self, ctx: &egui::Context) {
        let next = if self.written { self.next.take() } else { None };
        if self.prev.as_ref().map(edge_key) != next.as_ref().map(edge_key) {
            ctx.request_repaint();
        }
        self.prev = next;
        self.written = false;
    }

    /// The hovered boundary: this frame's when a view already found one, else last frame's.
    pub(super) fn edge(&self) -> Option<&BoundaryRef> {
        if self.written {
            self.next.as_ref()
        } else {
            self.prev.as_ref()
        }
    }

    /// A view reports what is under the pointer.
    pub(super) fn set(&mut self, edge: Option<BoundaryRef>) {
        // The first view to find an edge keeps it; a later "nothing" from the other view
        // (whose pointer is elsewhere) does not erase it.
        if self.written && self.next.is_some() && edge.is_none() {
            return;
        }
        self.next = edge;
        self.written = true;
    }
}

fn edge_key(e: &BoundaryRef) -> (&str, Option<&str>) {
    (e.panel.as_str(), e.edge.as_deref())
}

impl Atelier {
    /// Whether `edge` is the hovered boundary or is sewn to it, so hovering one side of a
    /// seam in either view lights up both sides in both.
    pub(super) fn hover_touches(&self, edge: &BoundaryRef) -> bool {
        let Some(hovered) = self.authoring.hover.edge() else {
            return false;
        };
        let same = |a: &BoundaryRef, b: &BoundaryRef| {
            a.panel == b.panel && a.edge.is_some() && a.edge == b.edge
        };
        same(hovered, edge)
            || self.project.template.seams.iter().any(|s| {
                s.references().any(|r| same(r, hovered)) && s.references().any(|r| same(r, edge))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fashioncraft::garment::seam::Side;

    fn edge(panel: &str, name: &str) -> BoundaryRef {
        BoundaryRef {
            reversed: false,
            panel: panel.into(),
            side: Side::Top,
            edge: Some(name.into()),
            range: [0., 1.],
        }
    }

    /// A hover found by the 2D view, drawn after the 3D one, reaches the 3D view on the next
    /// frame, and a repaint is asked for so that frame comes.
    #[test]
    fn hover_2d_visible_in_3d_next_frame() {
        let ctx = egui::Context::default();
        let mut hover = HoverState::default();
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        // Frame 1: 3D reads (nothing), then 2D finds the shoulder.
        hover.promote(&ctx);
        assert!(hover.edge().is_none());
        hover.set(Some(edge("front", "shoulder-left")));
        // Frame 2: 3D reads it before 2D writes again.
        let mut repainted = false;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            hover.promote(ui.ctx());
            repainted = ui.ctx().has_requested_repaint();
            assert_eq!(
                hover.edge().map(|e| e.edge.as_deref()),
                Some(Some("shoulder-left"))
            );
        });
        output.textures_delta.clear();
        assert!(repainted, "a changed hover asks for the next frame");
        // 3D writes nothing (pointer elsewhere), 2D keeps it: still shown.
        hover.set(None);
        assert!(hover.edge().is_none());
        hover.set(Some(edge("front", "shoulder-left")));
        hover.promote(&ctx);
        assert!(hover.edge().is_some());
        // The pointer leaves both views: gone on the next frame.
        hover.promote(&ctx);
        assert!(hover.edge().is_none());
    }

    /// A 3D hover found first in a frame survives the 2D view's "nothing here".
    #[test]
    fn a_later_empty_hover_does_not_erase_an_earlier_one() {
        let ctx = egui::Context::default();
        let mut hover = HoverState::default();
        hover.promote(&ctx);
        hover.set(Some(edge("back", "hem")));
        hover.set(None);
        assert_eq!(hover.edge().map(|e| e.panel.as_str()), Some("back"));
    }
}
