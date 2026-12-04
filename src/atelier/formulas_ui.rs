//! The Formulas window (Pattern › Formulas and measurements): named measurements, variables
//! and the rules that set a point, a boundary's length or a dart of the selected piece from a
//! formula. Every change is one authoring command, so one undo step. See `docs/formulas.md`.
use super::*;
use fashioncraft::authoring::Command;
use fashioncraft::garment::formulas::{FormulaTarget, Moving};

/// What a new rule sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RuleKind {
    #[default]
    PointX,
    PointY,
    Length,
    DartWidth,
    DartHeight,
}

impl RuleKind {
    const ALL: [Self; 5] = [
        Self::PointX,
        Self::PointY,
        Self::Length,
        Self::DartWidth,
        Self::DartHeight,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::PointX => "Point: across (X)",
            Self::PointY => "Point: down (Y)",
            Self::Length => "Boundary length",
            Self::DartWidth => "Dart intake",
            Self::DartHeight => "Dart height",
        }
    }
}

/// The window's fields, kept while it is open.
#[derive(Default)]
pub(super) struct FormulasPanel {
    pub(super) open: bool,
    measurement_name: String,
    measurement_mm: f64,
    variable_name: String,
    variable_formula: String,
    kind: RuleKind,
    point: String,
    from: String,
    edge: String,
    moving: Moving,
    dart: String,
    formula: String,
    /// Formula text being typed, by row: committed on Enter or when the field is left.
    typing: std::collections::BTreeMap<String, String>,
}

/// A text field for a stored formula: shows `stored`, and gives the new text once it is
/// committed (Enter, or the field loses focus) and differs.
fn formula_field(
    ui: &mut egui::Ui,
    typing: &mut std::collections::BTreeMap<String, String>,
    key: &str,
    stored: &str,
) -> Option<String> {
    let text = typing
        .entry(key.to_string())
        .or_insert_with(|| stored.to_string());
    let response = ui.add(egui::TextEdit::singleline(text).desired_width(150.));
    if response.lost_focus() {
        let text = typing.remove(key).unwrap_or_default();
        return (text.trim() != stored).then(|| text.trim().to_string());
    }
    if !response.has_focus() {
        typing.remove(key);
    }
    None
}

impl Atelier {
    pub(super) fn open_formulas(&mut self) {
        self.authoring.media3d.formulas.open = true;
    }

    pub(super) fn formulas_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.formulas.open {
            return;
        }
        let formulas = self.project.template.formulas.clone().unwrap_or_default();
        let selected = self.authoring.selected.clone();
        // The selected piece's boundary names and darts, for the pickers.
        let (mut edges, mut darts) = (vec![], vec![]);
        if let Some(polygon) = selected
            .as_ref()
            .and_then(|id| self.project.template.panels.iter().find(|p| &p.id == id))
            .and_then(|p| p.polygon.as_ref())
        {
            edges = polygon.edges.clone();
            darts = polygon
                .holes
                .iter()
                .filter(|h| h.points.len() == 4)
                .filter_map(|h| h.edges.first().cloned())
                .collect();
        }
        let residuals = fashioncraft::authoring::formula_residuals(&self.project.template);
        let mut commands: Vec<Command> = vec![];
        let mut open = true;
        let panel = &mut self.authoring.media3d.formulas;
        egui::Window::new(i18n::tr(ui_lang, "Formulas and measurements"))
            .open(&mut open)
            .default_width(460.)
            .show(ctx, |ui| {
                ui.small(i18n::tr_ui(
                    "Formulas are in millimetres. Changing a measurement re-evaluates every formula as one step you can undo.",
                ));
                ui.strong(i18n::tr(ui_lang, "Measurements"));
                egui::Grid::new("formulas.measurements").num_columns(4).show(ui, |ui| {
                    for (name, value) in &formulas.measurements {
                        ui.monospace(name);
                        // Typed, then committed once: dragging would be an edit per frame.
                        if let Some(mm) = formula_field(
                            ui,
                            &mut panel.typing,
                            &format!("m:{name}"),
                            &format!("{value}"),
                        )
                        .and_then(|text| text.parse::<f64>().ok())
                        {
                            commands.push(Command::SetMeasurement {
                                name: name.clone(),
                                value_mm: Some(mm),
                            });
                        }
                        ui.label("mm");
                        if ui.small_button("×").on_hover_text(i18n::tr(ui_lang, "Remove")).clicked() {
                            commands.push(Command::SetMeasurement {
                                name: name.clone(),
                                value_mm: None,
                            });
                        }
                        ui.end_row();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.measurement_name)
                            .hint_text(i18n::tr(ui_lang, "Name"))
                            .desired_width(110.),
                    );
                    ui.add(egui::DragValue::new(&mut panel.measurement_mm).speed(1.).suffix(" mm"));
                    if ui.button(i18n::tr(ui_lang, "Add")).clicked() {
                        commands.push(Command::SetMeasurement {
                            name: panel.measurement_name.trim().to_string(),
                            value_mm: Some(panel.measurement_mm),
                        });
                    }
                    ui.end_row();
                });
                ui.separator();
                ui.strong(i18n::tr(ui_lang, "Variables"));
                egui::Grid::new("formulas.variables").num_columns(4).show(ui, |ui| {
                    for (name, source) in &formulas.variables {
                        ui.monospace(name);
                        if let Some(text) =
                            formula_field(ui, &mut panel.typing, &format!("v:{name}"), source)
                        {
                            commands.push(Command::SetVariable {
                                name: name.clone(),
                                formula: Some(text),
                            });
                        }
                        match formulas.value(name) {
                            Ok(mm) => ui.label(format!("{mm:.1} mm")),
                            Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
                        };
                        if ui.small_button("×").on_hover_text(i18n::tr(ui_lang, "Remove")).clicked() {
                            commands.push(Command::SetVariable {
                                name: name.clone(),
                                formula: None,
                            });
                        }
                        ui.end_row();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.variable_name)
                            .hint_text(i18n::tr(ui_lang, "Name"))
                            .desired_width(110.),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.variable_formula)
                            .hint_text("chest / 4 + ease")
                            .desired_width(150.),
                    );
                    if ui.button(i18n::tr(ui_lang, "Add")).clicked() {
                        commands.push(Command::SetVariable {
                            name: panel.variable_name.trim().to_string(),
                            formula: Some(panel.variable_formula.trim().to_string()),
                        });
                    }
                    ui.end_row();
                });
                ui.separator();
                ui.strong(i18n::tr(ui_lang, "Formulas on the pattern"));
                egui::Grid::new("formulas.rules").num_columns(5).show(ui, |ui| {
                    for (k, rule) in formulas.rules.iter().enumerate() {
                        ui.label(&rule.panel);
                        ui.label(rule.target.describe());
                        if let Some(text) =
                            formula_field(ui, &mut panel.typing, &format!("r:{k}"), &rule.formula)
                        {
                            commands.push(Command::SetFormula {
                                panel: rule.panel.clone(),
                                target: rule.target.clone(),
                                formula: Some(text),
                            });
                        }
                        match (&formulas.evaluate(&rule.formula), residuals.get(k)) {
                            (Ok(mm), Some(Ok(off))) if *off <= 1e-6 => {
                                ui.label(format!("{mm:.1} mm"));
                            }
                            (Ok(mm), Some(Ok(off))) => {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    i18n::trf!("{:.1} mm (the pattern is {:.1} mm off)", mm, off * 1000.),
                                );
                            }
                            (Err(e), _) | (_, Some(Err(e))) => {
                                ui.colored_label(ui.visuals().error_fg_color, e);
                            }
                            (Ok(mm), None) => {
                                ui.label(format!("{mm:.1} mm"));
                            }
                        }
                        if ui.small_button("×").on_hover_text(i18n::tr(ui_lang, "Remove")).clicked() {
                            commands.push(Command::SetFormula {
                                panel: rule.panel.clone(),
                                target: rule.target.clone(),
                                formula: None,
                            });
                        }
                        ui.end_row();
                    }
                });
                if residuals.iter().any(|r| !matches!(r, Ok(off) if *off <= 1e-6))
                    && ui
                        .button(i18n::tr(ui_lang, "Apply formulas"))
                        .on_hover_text(i18n::tr_ui(
                            "The pattern was edited by hand since the formulas were last applied: bring it back to what they say",
                        ))
                        .clicked()
                {
                    commands.push(Command::ApplyFormulas {});
                }
                ui.separator();
                let Some(piece) = &selected else {
                    ui.label(i18n::tr_ui("Select a piece to add a formula to it."));
                    return;
                };
                if edges.is_empty() {
                    ui.label(i18n::tr_ui("This piece has no editable outline."));
                    return;
                }
                let pick = |ui: &mut egui::Ui, id: &str, value: &mut String, names: &[String]| {
                    if !names.contains(value) {
                        *value = names.first().cloned().unwrap_or_default();
                    }
                    egui::ComboBox::from_id_salt(id)
                        .selected_text(value.clone())
                        .show_ui(ui, |ui| {
                            for name in names {
                                ui.selectable_value(value, name.clone(), name);
                            }
                        });
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(i18n::trf!("New formula on {}", piece));
                    egui::ComboBox::from_id_salt("formulas.kind")
                        .selected_text(i18n::tr(ui_lang, panel.kind.label()))
                        .show_ui(ui, |ui| {
                            for kind in RuleKind::ALL {
                                ui.selectable_value(
                                    &mut panel.kind,
                                    kind,
                                    i18n::tr(ui_lang, kind.label()),
                                );
                            }
                        });
                });
                ui.horizontal_wrapped(|ui| match panel.kind {
                    RuleKind::PointX | RuleKind::PointY => {
                        ui.label(i18n::tr(ui_lang, "Point at the start of"));
                        pick(ui, "formulas.point", &mut panel.point, &edges);
                        ui.label(i18n::tr(ui_lang, "measured from the start of"));
                        pick(ui, "formulas.from", &mut panel.from, &edges);
                    }
                    RuleKind::Length => {
                        ui.label(i18n::tr(ui_lang, "Boundary"));
                        pick(ui, "formulas.edge", &mut panel.edge, &edges);
                        ui.label(i18n::tr(ui_lang, "moving its"));
                        egui::ComboBox::from_id_salt("formulas.moving")
                            .selected_text(i18n::tr(ui_lang, moving_label(panel.moving)))
                            .show_ui(ui, |ui| {
                                for m in [Moving::Start, Moving::Center, Moving::End] {
                                    ui.selectable_value(
                                        &mut panel.moving,
                                        m,
                                        i18n::tr(ui_lang, moving_label(m)),
                                    );
                                }
                            });
                    }
                    RuleKind::DartWidth | RuleKind::DartHeight => {
                        if darts.is_empty() {
                            ui.label(i18n::tr_ui("This piece has no diamond dart."));
                        } else {
                            ui.label(i18n::tr(ui_lang, "Dart"));
                            pick(ui, "formulas.dart", &mut panel.dart, &darts);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.formula)
                            .hint_text("chest / 4 + ease")
                            .desired_width(220.),
                    );
                    match formulas.evaluate(&panel.formula) {
                        Ok(mm) => ui.weak(format!("= {mm:.1} mm")),
                        Err(_) if panel.formula.trim().is_empty() => ui.weak(""),
                        Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
                    };
                    if ui.button(i18n::tr(ui_lang, "Add")).clicked() {
                        let target = match panel.kind {
                            RuleKind::PointX => FormulaTarget::PointX {
                                point: panel.point.clone(),
                                from: panel.from.clone(),
                            },
                            RuleKind::PointY => FormulaTarget::PointY {
                                point: panel.point.clone(),
                                from: panel.from.clone(),
                            },
                            RuleKind::Length => FormulaTarget::EdgeLength {
                                edge: panel.edge.clone(),
                                moving: panel.moving,
                            },
                            RuleKind::DartWidth => FormulaTarget::DartWidth {
                                dart: panel.dart.clone(),
                            },
                            RuleKind::DartHeight => FormulaTarget::DartHeight {
                                dart: panel.dart.clone(),
                            },
                        };
                        commands.push(Command::SetFormula {
                            panel: piece.clone(),
                            target,
                            formula: Some(panel.formula.trim().to_string()),
                        });
                    }
                });
            });
        self.authoring.media3d.formulas.open &= open;
        for command in commands {
            // A refused command leaves its reason in the status line.
            self.edit(command);
        }
    }
}

fn moving_label(moving: Moving) -> &'static str {
    match moving {
        Moving::Start => "start",
        Moving::Center => "both ends",
        Moving::End => "end",
    }
}
