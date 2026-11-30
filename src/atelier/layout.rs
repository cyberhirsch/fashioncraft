//! Resizable workspace geometry. Presentation state never enters a garment file.
use eframe::egui::{self, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ViewMode {
    #[default]
    Split,
    Garment,
    Patterns,
}
pub(super) const DEFAULT_SPLIT: f32 = 0.48;
pub(super) const DEFAULT_INSPECTOR_WIDTH: f32 = 280.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct WorkspaceLayout {
    pub split: f32,
    pub inspector_width: f32,
    pub inspector_open: bool,
    pub mode: ViewMode,
    /// The right-hand dock: which panels are pinned, floating or in the rail.
    pub dock: super::dock::DockLayout,
}
impl Default for WorkspaceLayout {
    fn default() -> Self {
        Self {
            split: DEFAULT_SPLIT,
            inspector_width: DEFAULT_INSPECTOR_WIDTH,
            inspector_open: true,
            mode: ViewMode::Split,
            dock: Default::default(),
        }
    }
}
impl WorkspaceLayout {
    pub fn sanitize(&mut self) {
        self.split = if self.split.is_finite() {
            self.split.clamp(0.2, 0.8)
        } else {
            DEFAULT_SPLIT
        };
        self.inspector_width = if self.inspector_width.is_finite() {
            self.inspector_width.clamp(240., 440.)
        } else {
            DEFAULT_INSPECTOR_WIDTH
        };
        self.dock.sanitize(None);
    }
    /// Shows the inspector's drawer, unfolding it from the rail.
    pub fn show_inspector(&mut self) {
        self.inspector_open = true;
        self.dock.rail_only = false;
    }
    pub fn toggle_focus(&mut self, view: ViewMode) {
        self.mode = if self.mode == view {
            ViewMode::Split
        } else {
            view
        };
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Panes {
    pub garment: Option<Rect>,
    pub patterns: Option<Rect>,
    /// The dock's drawer; None when folded to the rail.
    pub inspector: Option<Rect>,
    /// The 36 px icon rail at the right edge.
    pub rail: Option<Rect>,
    /// Whether the drawer folded itself because the 2D view would be too narrow.
    pub auto_folded: bool,
    split_handle: Option<Rect>,
    inspector_handle: Option<Rect>,
}
const HANDLE: f32 = 5.;

#[cfg(test)]
pub(super) fn rectangles(area: Rect, layout: &WorkspaceLayout) -> Panes {
    rectangles_with(area, layout, true)
}

/// [`rectangles`], `may_fold` false keeping the drawer open whatever the width (demos and
/// smoke runs aim at its controls).
pub(super) fn rectangles_with(area: Rect, layout: &WorkspaceLayout, may_fold: bool) -> Panes {
    use super::dock::RAIL_WIDTH;
    let mut work = area;
    let rail_w = RAIL_WIDTH.min(area.width() * 0.1);
    let rail = Rect::from_min_max(egui::pos2(area.right() - rail_w, area.top()), area.max);
    work.max.x = rail.left();
    let mut inspector = None;
    let mut inspector_handle = None;
    let width = layout.inspector_width.min((work.width() - 540.).max(160.));
    let width = width.min(work.width() * 0.42);
    let auto_folded = may_fold
        && layout.mode != ViewMode::Garment
        && layout.dock.auto_folds(work.width(), width + HANDLE);
    if layout.inspector_open && layout.dock.drawer_shown() && !auto_folded {
        let x = work.right() - width;
        inspector = Some(Rect::from_min_max(
            egui::pos2(x, area.top()),
            egui::pos2(work.right(), area.bottom()),
        ));
        inspector_handle = Some(Rect::from_min_max(
            egui::pos2(x - HANDLE, area.top()),
            egui::pos2(x, area.bottom()),
        ));
        work.max.x = x - HANDLE;
    }
    let (garment, patterns, split_handle) = match layout.mode {
        ViewMode::Garment => (Some(work), None, None),
        ViewMode::Patterns => (None, Some(work), None),
        ViewMode::Split => {
            let width = (work.width() - HANDLE).max(1.);
            let min = 240_f32.min(width * 0.4);
            let x = work.left() + (width * layout.split).clamp(min, width - min);
            (
                Some(Rect::from_min_max(work.min, egui::pos2(x, work.bottom()))),
                Some(Rect::from_min_max(
                    egui::pos2(x + HANDLE, work.top()),
                    work.max,
                )),
                Some(Rect::from_min_max(
                    egui::pos2(x, work.top()),
                    egui::pos2(x + HANDLE, work.bottom()),
                )),
            )
        }
    };
    Panes {
        garment,
        patterns,
        inspector,
        rail: Some(rail),
        auto_folded,
        split_handle,
        inspector_handle,
    }
}

#[cfg(test)]
pub(super) fn arrange(ui: &mut egui::Ui, area: Rect, layout: &mut WorkspaceLayout) -> Panes {
    arrange_with(ui, area, layout, true)
}

/// [`arrange`], `may_fold` as in [`rectangles_with`].
pub(super) fn arrange_with(
    ui: &mut egui::Ui,
    area: Rect,
    layout: &mut WorkspaceLayout,
    may_fold: bool,
) -> Panes {
    layout.sanitize();
    let panes = rectangles_with(area, layout, may_fold);
    for (name, rect) in [
        ("workspace-split", panes.split_handle),
        ("inspector-split", panes.inspector_handle),
    ] {
        let Some(rect) = rect else { continue };
        let response = ui
            .interact(rect, ui.id().with(name), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(super::i18n::tr(
                super::i18n::ui_language(ui.ctx()),
                "Drag to resize · double-click to reset",
            ));
        if response.double_clicked() {
            if name == "workspace-split" {
                layout.split = DEFAULT_SPLIT;
            } else {
                layout.inspector_width = DEFAULT_INSPECTOR_WIDTH;
            }
        } else if response.dragged()
            && let Some(p) = response.interact_pointer_pos()
        {
            if name == "workspace-split" {
                let right = panes.patterns.unwrap().right();
                layout.split = ((p.x - area.left() - HANDLE * 0.5)
                    / (right - area.left() - HANDLE))
                    .clamp(0.2, 0.8);
            } else {
                let right = panes.inspector.map_or(area.right(), |r| r.right());
                layout.inspector_width = (right - p.x - HANDLE * 0.5).clamp(240., 440.);
            }
        }
        let color = if response.hovered() || response.dragged() {
            super::workspace::ACCENT
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        ui.painter().line_segment(
            [
                rect.center() - Vec2::new(0., 18.),
                rect.center() + Vec2::new(0., 18.),
            ],
            egui::Stroke::new(2., color),
        );
    }
    rectangles_with(area, layout, may_fold)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_split_gives_generous_room_to_3d_2d_and_inspector() {
        let layout = WorkspaceLayout::default();
        assert!((layout.split - 0.48).abs() < 1e-6);
        assert!(layout.inspector_open);
        for width in [1280., 1360., 1440., 1500.] {
            // Left authoring rail is 52 px wide.
            let area = Rect::from_min_size(egui::pos2(52., 0.), Vec2::new(width - 52., 760.));
            let panes = rectangles(area, &layout);
            let garment = panes.garment.unwrap();
            let patterns = panes.patterns.unwrap();
            let inspector = panes.inspector.unwrap();
            assert!(garment.width() >= 420., "{width}: 3d={}", garment.width());
            assert!(patterns.width() >= 455., "{width}: 2d={}", patterns.width());
            let rail = panes.rail.unwrap();
            assert_eq!(rail.width(), super::super::dock::RAIL_WIDTH);
            assert!(inspector.right() <= rail.left() && !panes.auto_folded);
            assert!(
                inspector.width() >= 270.,
                "{width}: inspector={}",
                inspector.width()
            );
        }
    }

    #[test]
    fn panes_fit_small_and_large_windows_and_focus_preserves_split() {
        for width in [900., 1040., 1540., 2500.] {
            for split in [0.2, 0.58, 0.8] {
                let area = Rect::from_min_size(egui::pos2(50., 40.), Vec2::new(width, 650.));
                let mut layout = WorkspaceLayout {
                    split,
                    ..Default::default()
                };
                let p = rectangles_with(area, &layout, false);
                let a = p.garment.unwrap();
                let b = p.patterns.unwrap();
                let c = p.inspector.unwrap();
                for r in [a, b, c] {
                    assert!(area.contains_rect(r));
                    assert!(r.width() >= 160.);
                }
                assert!(a.right() < b.left() && b.right() < c.left());
                layout.toggle_focus(ViewMode::Garment);
                assert!(rectangles(area, &layout).patterns.is_none());
                layout.toggle_focus(ViewMode::Garment);
                assert_eq!(layout.split, split);
                assert_eq!(rectangles_with(area, &layout, false).patterns, Some(b));
            }
        }
    }

    /// With the drawer folded the 2D view gets at least 600 px at laptop widths and nothing
    /// overlaps the rail; a narrow window folds the drawer by itself unless told not to.
    #[test]
    fn folded_drawer_gives_2d_room_and_never_overlaps_the_rail() {
        for width in [1280., 1440.] {
            let area = Rect::from_min_size(egui::pos2(52., 0.), Vec2::new(width - 52., 760.));
            let mut layout = WorkspaceLayout::default();
            layout.dock.rail_only = true;
            let panes = rectangles(area, &layout);
            let rail = panes.rail.unwrap();
            assert!(panes.inspector.is_none());
            let patterns = panes.patterns.unwrap();
            assert!(patterns.width() >= 600., "{width}: 2d={}", patterns.width());
            for pane in [panes.garment.unwrap(), patterns] {
                assert!(
                    pane.right() <= rail.left() + 0.01,
                    "{width}: {pane:?} {rail:?}"
                );
            }
        }
        let narrow = Rect::from_min_size(egui::pos2(52., 0.), Vec2::new(1040. - 52., 600.));
        let layout = WorkspaceLayout::default();
        let folded = rectangles(narrow, &layout);
        assert!(folded.auto_folded && folded.inspector.is_none());
        let kept = rectangles_with(narrow, &layout, false);
        assert!(!kept.auto_folded && kept.inspector.is_some());
        let mut manual = layout.clone();
        manual.dock.auto_collapse = false;
        assert!(rectangles(narrow, &manual).inspector.is_some());
    }
}
