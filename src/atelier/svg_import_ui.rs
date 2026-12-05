//! Review imported outlines (SVG, or a Valentina / Seamly2D draft) before preparing one
//! atomic authoring edit.
use eframe::egui;
use fashioncraft::{
    authoring::Edit,
    garment::{
        GarmentTemplate,
        meshing::MeshingSettings,
        pdf_import,
        svg_import::{self, Drawing, Options},
        valentina_import,
    },
};
use std::{
    collections::BTreeSet,
    io::Read,
    path::{Path, PathBuf},
};

/// Which reader fills the dialog. Each yields closed outlines in metres, +Y down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Format {
    #[default]
    Svg,
    Valentina,
    Pdf,
}
impl Format {
    fn max_bytes(self) -> u64 {
        match self {
            Self::Svg => 3 * 1024 * 1024,
            Self::Valentina => 8 * 1024 * 1024,
            Self::Pdf => pdf_import::MAX_BYTES as u64,
        }
    }
    fn too_large(self) -> &'static str {
        match self {
            Self::Svg => "SVG exceeds the 3 MiB input limit",
            Self::Valentina => "Pattern exceeds the 8 MiB input limit",
            Self::Pdf => "PDF exceeds the 64 MiB input limit",
        }
    }
    fn kind(self) -> svg_import::OutlineKind {
        match self {
            Self::Svg => svg_import::SVG,
            Self::Valentina => valentina_import::KIND,
            Self::Pdf => pdf_import::KIND,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Svg => "Import SVG patterns",
            Self::Valentina => "Import Valentina / Seamly2D patterns",
            Self::Pdf => "Import PDF patterns",
        }
    }
    fn choose(self) -> &'static str {
        match self {
            Self::Svg => "Choose SVG…",
            Self::Valentina => "Choose pattern (.val)…",
            Self::Pdf => "Choose PDF…",
        }
    }
    fn note(self) -> &'static str {
        match self {
            Self::Svg => "Physical units required · +Y down · no automatic holes or sewing",
            Self::Valentina => {
                "Formulas are evaluated once with the measurements below · no automatic sewing"
            }
            Self::Pdf => {
                "Vector paths only, at the file's own scale · each page on its own · no automatic sewing"
            }
        }
    }
    /// The file dialog's filter: its name and extensions.
    pub fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Svg => ("SVG", &["svg"]),
            Self::Valentina => ("Valentina / Seamly2D", &["val"]),
            Self::Pdf => ("PDF", &["pdf"]),
        }
    }
    /// The status line once the panels are in the garment.
    pub fn added(self) -> &'static str {
        match self {
            Self::Svg => {
                "SVG panels added · move and sew them in the workspace · Undo is available"
            }
            Self::Valentina => {
                "Valentina panels added · move and sew them in the workspace · Undo is available"
            }
            Self::Pdf => {
                "PDF panels added · move and sew them in the workspace · Undo is available"
            }
        }
    }
}
fn read_bytes(path: &Path, max: u64, too_large: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(too_large.into());
    }
    Ok(bytes)
}
/// The chosen file: its text for the XML formats, its bytes for a PDF.
struct Source {
    path: PathBuf,
    text: String,
    bytes: Vec<u8>,
}
impl Source {
    fn load(path: &Path, format: Format) -> Result<Self, String> {
        let bytes = read_bytes(path, format.max_bytes(), format.too_large())?;
        let (text, bytes) = match format {
            Format::Pdf => (String::new(), bytes),
            _ => (
                String::from_utf8(bytes)
                    .map_err(|_| "stream did not contain valid UTF-8".to_string())?,
                Vec::new(),
            ),
        };
        Ok(Self {
            path: path.to_owned(),
            text,
            bytes,
        })
    }
}
pub(super) struct ImportUi {
    pub open: bool,
    pub format: Format,
    /// A Valentina draft's measurements: the file and what it holds.
    measurements: Option<(PathBuf, valentina_import::Measurements)>,
    /// Why there are no measurements, or which file was looked for.
    measurements_note: Option<String>,
    source: Option<Source>,
    drawing: Option<Drawing>,
    selected: BTreeSet<usize>,
    tolerance_mm: String,
    reviewed: Option<String>,
    mesh_mm: String,
    fabric: String,
    acknowledged: bool,
    pub error: Option<String>,
}
impl Default for ImportUi {
    fn default() -> Self {
        Self {
            open: false,
            format: Format::Svg,
            measurements: None,
            measurements_note: None,
            source: None,
            drawing: None,
            selected: BTreeSet::new(),
            tolerance_mm: "0.1".into(),
            reviewed: None,
            mesh_mm: "25".into(),
            fabric: String::new(),
            acknowledged: false,
            error: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Choose,
    ChooseMeasurements,
    Confirm,
    Cancel,
}
fn named(_ui: &egui::Ui, _r: &egui::Response, _name: &str) {
    super::super::authoring_smoke::svg_widget(_ui, _r, _name);
    #[cfg(test)]
    super::super::authoring_smoke::widget_harness::named(_ui, _r, _name);
}
fn button(ui: &mut egui::Ui, name: &str, label: &str, enabled: bool) -> bool {
    let r = ui
        .push_id(name, |ui| ui.add_enabled(enabled, egui::Button::new(label)))
        .inner;
    if name == "svg.cancel" && !ui.ctx().egui_wants_keyboard_input() {
        r.request_focus();
    }
    named(ui, &r, name);
    r.clicked()
}
fn field(ui: &mut egui::Ui, name: &str, label: &str, value: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let r = ui.add(
            egui::TextEdit::singleline(value)
                .id(egui::Id::new(name))
                .desired_width(80.),
        );
        named(ui, &r, name);
        r.changed()
    })
    .inner
}
fn metres(value: &str) -> Result<f64, String> {
    let n = value
        .trim()
        .parse::<f64>()
        .map_err(|_| "Enter a numeric value")?
        * 0.001;
    if !n.is_finite() || n <= 0. {
        return Err("Value must be positive and finite".into());
    }
    Ok(n)
}
impl ImportUi {
    pub fn smoke_status(&self) -> (bool, bool, usize, bool) {
        (
            self.open,
            self.current(),
            self.selected.len(),
            self.acknowledged,
        )
    }
    pub fn begin(&mut self, template: &GarmentTemplate) {
        self.begin_as(template, Format::Svg);
    }
    pub fn begin_as(&mut self, template: &GarmentTemplate, format: Format) {
        *self = Self {
            open: true,
            format,
            fabric: template
                .fabrics
                .first()
                .map(|f| f.id.clone())
                .unwrap_or_default(),
            ..Default::default()
        };
    }
    fn invalidate(&mut self) {
        self.drawing = None;
        self.reviewed = None;
        self.selected.clear();
        self.acknowledged = false;
    }
    pub fn choose(&mut self, path: &Path) {
        self.invalidate();
        self.source = None;
        self.measurements = None;
        self.measurements_note = None;
        match Source::load(path, self.format) {
            Ok(s) => {
                self.source = Some(s);
                if self.format == Format::Valentina {
                    self.find_measurements();
                }
                self.refresh();
            }
            Err(e) => self.error = Some(e),
        }
    }
    /// Load the measurements file the draft names, when it can be found.
    fn find_measurements(&mut self) {
        let Some(source) = &self.source else {
            return;
        };
        match valentina_import::locate_measurements(&source.path, &source.text) {
            Ok(Some(path)) => self.load_measurements(&path),
            Ok(None) => {
                self.measurements_note = Some("The pattern names no measurements file".into());
            }
            Err(e) => self.measurements_note = Some(e),
        }
    }
    fn load_measurements(&mut self, path: &Path) {
        let read = valentina_import::load(path).and_then(|text| valentina_import::read_vit(&text));
        match read {
            Ok(m) => {
                self.measurements = Some((path.to_owned(), m));
                self.measurements_note = None;
            }
            Err(e) => {
                self.measurements = None;
                self.measurements_note = Some(e);
            }
        }
    }
    pub fn choose_measurements(&mut self, path: &Path) {
        self.load_measurements(path);
        if self.source.is_some() {
            self.refresh();
        }
    }
    fn refresh(&mut self) {
        self.invalidate();
        let result = (|| match self.format {
            Format::Svg => svg_import::read_svg(
                &self.source.as_ref().ok_or("Choose an SVG file first")?.text,
                Options {
                    chord_error_m: metres(&self.tolerance_mm)?,
                },
            ),
            Format::Valentina => valentina_import::read_val(
                &self.source.as_ref().ok_or("Choose a pattern first")?.text,
                self.measurements.as_ref().map(|(_, m)| m),
                valentina_import::Options {
                    chord_error_m: metres(&self.tolerance_mm)?,
                },
            ),
            Format::Pdf => pdf_import::read_pdf(
                &self.source.as_ref().ok_or("Choose a PDF first")?.bytes,
                pdf_import::Options {
                    chord_error_m: metres(&self.tolerance_mm)?,
                    ..Default::default()
                },
            ),
        })();
        match result {
            Ok(d) => {
                self.drawing = Some(d);
                self.reviewed = Some(self.tolerance_mm.clone());
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn current(&self) -> bool {
        self.drawing.is_some() && self.reviewed.as_ref() == Some(&self.tolerance_mm)
    }
    pub fn prepare(&self, template: &GarmentTemplate, origin: glam::DVec3) -> Result<Edit, String> {
        if !self.current() || !self.acknowledged {
            return Err("Review the current outlines and losses before importing".into());
        }
        svg_import::prepare_outlines(
            template,
            self.drawing.as_ref().ok_or("No reviewed SVG")?,
            &self.selected.iter().copied().collect::<Vec<_>>(),
            &self.fabric,
            MeshingSettings {
                target_edge_m: metres(&self.mesh_mm)?,
                ..Default::default()
            },
            origin,
            self.format.kind(),
        )
    }
    pub fn show(&mut self, ctx: &egui::Context, template: &GarmentTemplate) -> Option<Action> {
        if !self.open {
            return None;
        }
        let action = egui::Modal::new(egui::Id::new("svg-import"))
            .show(ctx, |ui| self.controls(ui, template))
            .inner;
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            Some(Action::Cancel)
        } else {
            action
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui, template: &GarmentTemplate) -> Option<Action> {
        ui.set_width((ui.ctx().content_rect().width() - 64.).clamp(180., 620.));
        ui.heading(crate::fitting_editor::i18n::tr_ui(self.format.title()));
        let mut action = None;
        let height = (ui.ctx().content_rect().height() - 150.).clamp(100., 650.);
        egui::ScrollArea::vertical().id_salt("svg-details").auto_shrink([false,false]).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            if button(ui, "svg.choose", crate::fitting_editor::i18n::tr_ui(self.format.choose()), true) { action = Some(Action::Choose); }
            if let Some(s) = &self.source { ui.label(s.path.display().to_string()); }
            ui.small(crate::fitting_editor::i18n::tr_ui(self.format.note()));
            if self.format == Format::Valentina {
                if button(ui, "svg.measurements", crate::fitting_editor::i18n::tr_ui("Choose measurements (.vit)…"), self.source.is_some()) { action = Some(Action::ChooseMeasurements); }
                if let Some((path, m)) = &self.measurements {
                    ui.label(format!("{} · {}", path.display(), crate::fitting_editor::i18n::trf!("{} measurements", m.values.len())));
                }
                if let Some(note) = &self.measurements_note { ui.colored_label(egui::Color32::YELLOW, note); }
            }
            if field(ui, "svg.tolerance", crate::fitting_editor::i18n::tr_ui("Curve chord error (mm)"), &mut self.tolerance_mm) { self.invalidate(); }
            if button(ui, "svg.refresh", crate::fitting_editor::i18n::tr_ui("Update preview"), self.source.is_some()) { self.refresh(); }
            if self.source.is_some() && !self.current() { ui.colored_label(egui::Color32::YELLOW, crate::fitting_editor::i18n::tr_ui("Update preview and review the outlines again")); }
            if let Some(e) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED, e); }
            if let Some(d) = &self.drawing {
                ui.label(crate::fitting_editor::i18n::trf!(
                    "{} closed outlines · dimensions in millimetres",
                    d.outlines.len()
                ));
                preview(ui, d, &self.selected);
                ui.small(crate::fitting_editor::i18n::tr_ui(
                    "Display-only sampling; full geometry is used on Apply.",
                ));
                egui::ScrollArea::vertical().id_salt("svg-outlines").max_height(140.).show_rows(ui,22.,d.outlines.len(), |ui, rows| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    for i in rows {
                        let p = &d.outlines[i]; let (lo,hi) = bounds(p.points.iter().copied()); let size = (hi-lo)*1000.;
                        let text = format!("{} · {} · {:.2} × {:.2} mm", i+1, p.name, size.x,size.y);
                        let mut selected = self.selected.contains(&i);
                        let r = ui.push_id(i, |ui| ui.checkbox(&mut selected, &text)).inner.on_hover_text(text);
                        named(ui,&r,&format!("svg.outline.{i}"));
                        if r.changed() { if selected { self.selected.insert(i); } else { self.selected.remove(&i); } self.acknowledged = false; }
                    }
                });
                ui.label(crate::fitting_editor::i18n::tr_ui("Conversion losses"));
                for loss in &d.losses { ui.label(loss); }
            }
            field(ui,"svg.mesh",crate::fitting_editor::i18n::tr_ui("Mesh spacing (mm, 3–500)"),&mut self.mesh_mm);
            egui::ComboBox::from_id_salt("svg-fabric").selected_text(template.fabrics.iter().find(|f|f.id==self.fabric).map(|f|f.name.as_str()).unwrap_or(crate::fitting_editor::i18n::tr_ui("Choose fabric"))).show_ui(ui,|ui| {
                for f in &template.fabrics { let r=ui.selectable_value(&mut self.fabric,f.id.clone(),&f.name); named(ui,&r,&format!("svg.fabric.{}",f.id)); }
            });
            ui.small(crate::fitting_editor::i18n::tr_ui(
                "New pieces are arranged to the right of the avatar and cloth. Existing panels keep their drape; caches rebuild. No seams are inferred.",
            ));
            let r=ui.checkbox(&mut self.acknowledged,crate::fitting_editor::i18n::tr_ui("Accept these losses and import only the selected outlines")); named(ui,&r,"svg.acknowledge");
        });
        ui.separator();
        ui.horizontal(|ui| {
            if button(
                ui,
                "svg.cancel",
                crate::fitting_editor::i18n::tr_ui("Cancel"),
                true,
            ) {
                action = Some(Action::Cancel);
            }
            let mesh_ok = metres(&self.mesh_mm).is_ok_and(|n| (0.003..=0.5).contains(&n));
            let fabric_ok = template.fabrics.iter().any(|f| f.id == self.fabric);
            if button(
                ui,
                "svg.confirm",
                &crate::fitting_editor::i18n::trf!("Add {} panel(s)", self.selected.len()),
                self.current()
                    && self.acknowledged
                    && !self.selected.is_empty()
                    && mesh_ok
                    && fabric_ok,
            ) {
                action = Some(Action::Confirm);
            }
        });
        action
    }
}
fn bounds(points: impl Iterator<Item = glam::DVec2>) -> (glam::DVec2, glam::DVec2) {
    points.fold(
        (
            glam::DVec2::splat(f64::INFINITY),
            glam::DVec2::splat(f64::NEG_INFINITY),
        ),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    )
}
fn preview(ui: &mut egui::Ui, d: &Drawing, selected: &BTreeSet<usize>) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 130.), egui::Sense::hover());
    let (lo, hi) = bounds(d.outlines.iter().flat_map(|p| p.points.iter().copied()));
    if !lo.is_finite() || !hi.is_finite() {
        return;
    }
    let extent = hi - lo;
    let scale = ((rect.width() - 16.) as f64 / extent.x.max(1e-6))
        .min((rect.height() - 16.) as f64 / extent.y.max(1e-6));
    if !scale.is_finite() || scale <= 0. {
        return;
    }
    let pos = |p: glam::DVec2| {
        let q = (p - lo) * scale;
        rect.left_top() + egui::vec2(8. + q.x as f32, 8. + q.y as f32)
    };
    let painter = ui.painter_at(rect);
    for (i, p) in d.outlines.iter().enumerate() {
        let color = if selected.contains(&i) {
            egui::Color32::LIGHT_GREEN
        } else {
            egui::Color32::GRAY
        };
        let stride = p.points.len().div_ceil(128).max(1);
        let points: Vec<_> = p.points.iter().step_by(stride).copied().map(pos).collect();
        if points.len() >= 2 {
            painter.add(egui::Shape::closed_line(
                points,
                egui::Stroke::new(1., color),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::authoring_smoke::widget_harness::Harness;
    use super::super::{DocumentUi, prepare_svg_edit};
    use super::*;
    use fashioncraft::{
        fitting::{FittingProject, FittingScene},
        garment::presets::GarmentKind,
    };
    struct Case {
        document: DocumentUi,
        project: FittingProject,
        scene: FittingScene,
        path: PathBuf,
        prepared: Option<Edit>,
        confirms: usize,
    }
    fn fixture(dir: &Path) -> Case {
        let avatar = dir.join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        let scene = project.compile().unwrap();
        let path = dir.join("pattern.svg");
        std::fs::write(&path,r#"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="300mm" viewBox="0 0 300 300"><polygon id="front" points="0,0 100,0 0,200"/><rect id="back" x="150" y="0" width="100" height="200"/></svg>"#).unwrap();
        let mut document = DocumentUi::new(dir, Some(dir.join("garment.json")), false);
        document.svg_import.begin(&project.template);
        Case {
            document,
            project,
            scene,
            path,
            prepared: None,
            confirms: 0,
        }
    }
    fn draw(ui: &mut egui::Ui, c: &mut Case) {
        match c.document.svg_import.show(ui.ctx(), &c.project.template) {
            Some(Action::Choose) => c.document.svg_import.choose(&c.path),
            // The SVG cases have no measurements to choose.
            Some(Action::ChooseMeasurements) => {}
            Some(Action::Cancel) => c.document.svg_import = Default::default(),
            Some(Action::Confirm) => {
                match prepare_svg_edit(&c.document.svg_import, &c.project, &c.scene) {
                    Ok(edit) => {
                        c.prepared = Some(edit);
                        c.confirms += 1;
                        c.document.svg_import = Default::default();
                    }
                    Err(e) => c.document.svg_import.error = Some(e),
                }
            }
            None => {}
        }
    }
    fn frames(h: &mut Harness, c: &mut Case) {
        for _ in 0..4 {
            h.frame(c, &mut draw);
        }
    }
    #[test]
    fn named_review_invalidates_on_tolerance_then_prepares_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let before = serde_json::to_vec(&c.project).unwrap();
        let mut h = Harness::new(egui::vec2(1000., 1100.));
        frames(&mut h, &mut c);
        h.click("svg.choose", &mut c, &mut draw).unwrap();
        frames(&mut h, &mut c);
        assert!(h.click("svg.confirm", &mut c, &mut draw).is_err());
        h.click("svg.outline.0", &mut c, &mut draw).unwrap();
        h.click("svg.acknowledge", &mut c, &mut draw).unwrap();
        h.replace_text("svg.tolerance", "0.2", &mut c, &mut draw)
            .unwrap();
        assert!(c.document.svg_import.selected.is_empty());
        assert!(!c.document.svg_import.acknowledged);
        assert!(h.click("svg.confirm", &mut c, &mut draw).is_err());
        h.click("svg.refresh", &mut c, &mut draw).unwrap();
        frames(&mut h, &mut c);
        h.click("svg.outline.0", &mut c, &mut draw).unwrap();
        h.click("svg.acknowledge", &mut c, &mut draw).unwrap();
        h.click("svg.confirm", &mut c, &mut draw).unwrap();
        frames(&mut h, &mut c);
        assert_eq!(c.confirms, 1);
        let edit = c.prepared.as_ref().unwrap();
        let p = edit.template.panels.last().unwrap();
        assert!((p.pattern.width - 0.1).abs() < 1e-12);
        assert!((p.pattern.height - 0.2).abs() < 1e-12);
        assert!(p.placement.translation.x > 11.);
        let mut state = c.scene.state.clone();
        state.time = 3.;
        state.v.fill(glam::DVec3::new(0.1, 0.2, 0.3));
        let next = edit.state_after(&c.scene.garment, &state);
        assert_eq!(&next.x[..state.x.len()], &state.x);
        assert_eq!(&next.v[..state.v.len()], &state.v);
        assert_eq!(next.time, state.time);
        assert_eq!(serde_json::to_vec(&c.project).unwrap(), before);
        assert!(!c.document.dirty);
        let mut history = fashioncraft::authoring::History::default();
        history.record(c.project.template.clone());
        let undo = history.restore(&edit.template, false).unwrap();
        assert_eq!(
            serde_json::to_value(&undo.template).unwrap(),
            serde_json::to_value(&c.project.template).unwrap()
        );
        let redo = history.restore(&undo.template, true).unwrap();
        assert_eq!(redo.garment.mesh.uv, edit.garment.mesh.uv);
        let mut saved = c.project.clone();
        saved.template = edit.template.clone();
        saved.state = Some(next);
        let path = dir.path().join("imported.clothcraft");
        saved.save(&path).unwrap();
        let reopened = FittingProject::load(&path).unwrap();
        let compiled = reopened.compile().unwrap();
        assert_eq!(compiled.garment.mesh.uv, edit.garment.mesh.uv);
        assert_eq!(compiled.state.x, saved.state.as_ref().unwrap().x);
        assert_eq!(compiled.state.v, saved.state.as_ref().unwrap().v);
        assert!(reopened.avatar_path.is_file());
    }
    #[test]
    fn cancel_invalid_source_and_input_bound_preserve_document() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let before = serde_json::to_vec(&c.project).unwrap();
        let mut h = Harness::new(egui::vec2(1000., 1100.));
        frames(&mut h, &mut c);
        h.click("svg.choose", &mut c, &mut draw).unwrap();
        frames(&mut h, &mut c);
        h.click("svg.outline.0", &mut c, &mut draw).unwrap();
        h.click("svg.acknowledge", &mut c, &mut draw).unwrap();
        h.replace_text("svg.mesh", "NaN", &mut c, &mut draw)
            .unwrap();
        assert!(h.click("svg.confirm", &mut c, &mut draw).is_err());
        h.key(
            "svg.mesh",
            egui::Key::Escape,
            egui::Modifiers::NONE,
            &mut c,
            &mut draw,
        )
        .unwrap();
        assert!(!c.document.svg_import.open);
        c.document.svg_import.begin(&c.project.template);
        std::fs::write(&c.path, "not SVG").unwrap();
        c.document.svg_import.choose(&c.path);
        assert!(c.document.svg_import.error.is_some());
        assert!(!c.document.svg_import.current());
        std::fs::write(&c.path, vec![b' '; Format::Svg.max_bytes() as usize + 1]).unwrap();
        c.document.svg_import.choose(&c.path);
        assert!(
            c.document
                .svg_import
                .error
                .as_ref()
                .unwrap()
                .contains("3 MiB")
        );
        assert_eq!(serde_json::to_vec(&c.project).unwrap(), before);
        assert_eq!(c.confirms, 0);
    }

    #[test]
    fn crossing_outline_apply_fails_without_mutating_document() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        std::fs::write(&c.path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="200mm" viewBox="0 0 100 200"><polygon points="0,0 100,200 0,200 100,0"/></svg>"#).unwrap();
        let before = serde_json::to_vec(&c.project).unwrap();
        let mut h = Harness::new(egui::vec2(1000., 1100.));
        frames(&mut h, &mut c);
        h.click("svg.choose", &mut c, &mut draw).unwrap();
        frames(&mut h, &mut c);
        h.click("svg.outline.0", &mut c, &mut draw).unwrap();
        h.click("svg.acknowledge", &mut c, &mut draw).unwrap();
        h.click("svg.confirm", &mut c, &mut draw).unwrap();
        assert!(c.document.svg_import.error.is_some());
        assert_eq!(c.confirms, 0);
        assert!(c.prepared.is_none());
        assert_eq!(serde_json::to_vec(&c.project).unwrap(), before);
        assert!(!c.document.dirty);
        h.click("svg.cancel", &mut c, &mut draw).unwrap();
        assert!(!c.document.svg_import.open);
    }

    #[test]
    fn close_dismisses_svg_and_preserves_unsaved_flag() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        c.document.dirty = true;
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(input, |ui| c.document.dismiss_modals_for_close(ui.ctx()));
        output.textures_delta.clear();
        assert!(!c.document.svg_import.open);
        assert!(c.document.dirty);
        assert_eq!(c.confirms, 0);
    }
    /// A Valentina draft in the same dialog: its measurements are found beside it, both
    /// pieces (which overlap in the draft) are added, and other measurements can be chosen.
    #[test]
    fn a_valentina_draft_is_reviewed_with_its_measurements() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/valentina");
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let ui = &mut c.document.svg_import;
        ui.begin_as(&c.project.template, Format::Valentina);
        assert_eq!(ui.format, Format::Valentina);
        ui.choose(&fixtures.join("skirt.val"));
        assert_eq!(ui.error, None);
        assert!(ui.current());
        assert_eq!(ui.measurements_note, None);
        let (path, measurements) = ui.measurements.as_ref().unwrap();
        assert_eq!(path, &fixtures.join("skirt.vit"));
        assert_eq!(measurements.values.len(), 4);
        assert_eq!(ui.drawing.as_ref().unwrap().outlines.len(), 2);
        // Nothing is imported before the losses are accepted.
        ui.selected = [0, 1].into();
        assert!(prepare_svg_edit(ui, &c.project, &c.scene).is_err());
        ui.acknowledged = true;
        let edit = prepare_svg_edit(ui, &c.project, &c.scene).unwrap();
        let panels = &edit.template.panels;
        assert_eq!(panels.len(), c.project.template.panels.len() + 2);
        assert_eq!(panels[panels.len() - 2].id, "val_1");
        assert!(panels[panels.len() - 2].name.starts_with("Front"));
        // The same body in millimetres gives the same review; a file that is no
        // measurements file leaves the draft without any, and says so.
        let ui = &mut c.document.svg_import;
        ui.choose_measurements(&fixtures.join("skirt-mm.vit"));
        assert!(ui.current() && ui.error.is_none());
        assert!(ui.selected.is_empty() && !ui.acknowledged);
        ui.choose_measurements(&fixtures.join("skirt.val"));
        assert!(ui.measurements.is_none());
        assert!(ui.measurements_note.as_ref().unwrap().contains("<vit>"));
        assert!(ui.error.as_ref().unwrap().contains("waist_circ"));
        assert!(!ui.current());
    }
    /// A PDF in the same dialog: its closed paths are offered and selected ones added.
    #[test]
    fn a_pdf_is_reviewed_and_its_outlines_added() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdf");
        let dir = tempfile::tempdir().unwrap();
        let mut c = fixture(dir.path());
        let ui = &mut c.document.svg_import;
        ui.begin_as(&c.project.template, Format::Pdf);
        ui.choose(&fixtures.join("compressed.pdf"));
        assert_eq!(ui.error, None);
        assert!(ui.current());
        assert_eq!(ui.drawing.as_ref().unwrap().outlines.len(), 4);
        ui.selected = [0, 3].into();
        ui.acknowledged = true;
        let edit = prepare_svg_edit(ui, &c.project, &c.scene).unwrap();
        let panels = &edit.template.panels;
        assert_eq!(panels.len(), c.project.template.panels.len() + 2);
        assert_eq!(panels[panels.len() - 2].id, "pdf_1");
        // An encrypted file is refused in the dialog, and nothing is offered.
        let ui = &mut c.document.svg_import;
        ui.choose(&fixtures.join("encrypted.pdf"));
        assert!(ui.error.as_ref().unwrap().contains("Encrypted"));
        assert!(!ui.current());
    }
}
