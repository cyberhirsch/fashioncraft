//! The workspace tour: it dims the window except the area a step is about, and shows a card
//! with Back, Next and Skip. Finishing or skipping it is remembered in the preferences.
use super::tour_steps::{Area, STEPS, Tour};
use super::*;

/// A tour under way, with the layout to give back after it.
pub(super) struct Running {
    tour: Tour,
    mode: layout::ViewMode,
    tools_visible: bool,
}

/// Where the authoring toolbar reports its Sew button.
pub(super) const SEW_BUTTON: &str = "tour.sew-button";

const CARD: Vec2 = Vec2::new(300., 150.);
const GAP: f32 = 12.;

/// The card's top left corner beside `target`: below, above, right or left of it, wherever
/// there is room, else inside it.
pub(super) fn place_card(screen: egui::Rect, target: egui::Rect, card: Vec2) -> egui::Pos2 {
    let inner = screen.shrink(8.);
    let x = |x: f32| x.min(inner.right() - card.x).max(inner.left());
    let y = |y: f32| y.min(inner.bottom() - card.y).max(inner.top());
    let mid_x = x(target.center().x - card.x * 0.5);
    let mid_y = y(target.center().y - card.y * 0.5);
    if target.bottom() + GAP + card.y <= inner.bottom() {
        egui::pos2(mid_x, target.bottom() + GAP)
    } else if target.top() - GAP - card.y >= inner.top() {
        egui::pos2(mid_x, target.top() - GAP - card.y)
    } else if target.right() + GAP + card.x <= inner.right() {
        egui::pos2(target.right() + GAP, mid_y)
    } else if target.left() - GAP - card.x >= inner.left() {
        egui::pos2(target.left() - GAP - card.x, mid_y)
    } else {
        egui::pos2(mid_x, mid_y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Back,
    Next,
    Skip,
}

impl Atelier {
    /// Starts the tour from its first step, with both views and the tools showing.
    pub(super) fn start_tour(&mut self) {
        if self.tour.is_none() {
            self.tour = Some(Running {
                tour: Tour::default(),
                mode: self.prefs.workspace.mode,
                tools_visible: self.tools_visible,
            });
        }
        self.home.open = false;
        self.prefs.workspace.mode = layout::ViewMode::Split;
        self.tools_visible = true;
    }

    fn end_tour(&mut self) {
        if let Some(running) = self.tour.take() {
            self.prefs.workspace.mode = running.mode;
            self.tools_visible = running.tools_visible;
            self.prefs.tour_seen = true;
        }
    }

    /// Draws the step's dimming, ring and card, last in the frame. `play` and `export` are
    /// the toolbar's buttons.
    pub(super) fn tour_overlay(
        &mut self,
        ctx: &egui::Context,
        play: egui::Rect,
        export: egui::Rect,
    ) {
        let Some(running) = &self.tour else {
            return;
        };
        let tour = running.tour;
        let step = tour.step();
        let screen = ctx.content_rect();
        let target = match step.area {
            Area::Board => self.authoring.selection.board_rect,
            Area::View3d => self.authoring.selection.garment_rect,
            Area::Sewing => ctx.data(|d| d.get_temp(egui::Id::new(SEW_BUTTON))),
            Area::Simulate => Some(play),
            Area::Export => Some(export),
        }
        .map(|r| r.expand(4.).intersect(screen))
        .unwrap_or_else(|| egui::Rect::from_center_size(screen.center(), Vec2::ZERO));

        // Nothing under the tour takes the pointer.
        egui::Area::new(egui::Id::new("tour.shade"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_response(screen.size(), egui::Sense::click_and_drag());
                let shade = Color32::from_black_alpha(140);
                let around = [
                    egui::Rect::from_min_max(screen.min, egui::pos2(screen.right(), target.top())),
                    egui::Rect::from_min_max(
                        egui::pos2(screen.left(), target.bottom()),
                        screen.max,
                    ),
                    egui::Rect::from_min_max(
                        egui::pos2(screen.left(), target.top()),
                        egui::pos2(target.left(), target.bottom()),
                    ),
                    egui::Rect::from_min_max(
                        egui::pos2(target.right(), target.top()),
                        egui::pos2(screen.right(), target.bottom()),
                    ),
                ];
                for rect in around {
                    ui.painter().rect_filled(rect, 0., shade);
                }
                ui.painter().rect_stroke(
                    target,
                    4.,
                    Stroke::new(2., workspace::accent(ui.visuals())),
                    egui::StrokeKind::Outside,
                );
            });

        let lang = self.prefs.language;
        let t = |text| i18n::tr(lang, text);
        let mut choice = None;
        egui::Area::new(egui::Id::new("tour.card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(place_card(screen, target, CARD))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(CARD.x - 20.);
                    ui.weak(format!("{} / {}", tour.index() + 1, STEPS.len()));
                    ui.strong(t(step.title));
                    ui.add(egui::Label::new(t(step.body)).wrap());
                    ui.add_space(6.);
                    ui.horizontal(|ui| {
                        if ui.button(t("Skip")).clicked() {
                            choice = Some(Choice::Skip);
                        }
                        if ui
                            .add_enabled(!tour.is_first(), egui::Button::new(t("Previous")))
                            .clicked()
                        {
                            choice = Some(Choice::Back);
                        }
                        let next = if tour.is_last() { "Done" } else { "Next" };
                        if ui.button(t(next)).clicked() {
                            choice = Some(Choice::Next);
                        }
                    });
                });
            });
        // Layers of one order stack by when they were last raised.
        ctx.move_to_top(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("tour.shade"),
        ));
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                choice = Some(Choice::Skip);
            } else if i.key_pressed(egui::Key::ArrowRight) {
                choice = Some(Choice::Next);
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                choice = Some(Choice::Back);
            }
        });
        if let Some(choice) = choice {
            let running = self.tour.as_mut().expect("a tour is under way");
            let over = match choice {
                Choice::Skip => true,
                Choice::Back => {
                    running.tour.back();
                    false
                }
                Choice::Next => !running.tour.forward(),
            };
            if over {
                self.end_tour();
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stays_on_screen_and_off_its_target() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280., 720.));
        for (min, size) in [
            ((60., 80.), (500., 600.)),
            ((600., 80.), (600., 600.)),
            ((10., 300.), (36., 36.)),
            ((1200., 10.), (60., 28.)),
            ((10., 690.), (36., 28.)),
        ] {
            let target =
                egui::Rect::from_min_size(egui::pos2(min.0, min.1), Vec2::new(size.0, size.1));
            let card = egui::Rect::from_min_size(place_card(screen, target, CARD), CARD);
            assert!(screen.contains_rect(card), "{target:?}: {card:?}");
            assert!(!card.intersects(target), "{target:?}: {card:?}");
        }
    }

    #[test]
    fn the_tour_speaks_spanish_and_chinese() {
        let words = STEPS.iter().flat_map(|s| [s.title, s.body]).chain([
            "Skip",
            "Previous",
            "Next",
            "Done",
            "Take the tour",
        ]);
        for text in words {
            for language in [i18n::Language::Spanish, i18n::Language::Chinese] {
                assert_ne!(i18n::tr(language, text), text, "{language:?} {text}");
            }
        }
    }

    #[test]
    fn having_seen_the_tour_is_saved_with_the_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(settings::FILE_NAME);
        let mut prefs = settings::Preferences::default();
        assert!(!prefs.tour_seen);
        prefs.tour_seen = true;
        settings::save(&path, &prefs).unwrap();
        assert!(settings::load(&path).tour_seen);
        // Preferences written before the tour existed still open.
        std::fs::write(&path, "{}").unwrap();
        assert!(!settings::load(&path).tour_seen);
    }
}
