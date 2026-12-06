//! Materials › Generate weave…: the weave generator's window. It weaves a fabric (endless,
//! repeating both ways) into the selected piece's fabric texture, or a band of a set width
//! along the selected outline segment, with a live preview. Also the bands' faces for the 3D
//! view, recomputed from the rest geometry whenever the bands or the mesh change.
use super::*;
use fashioncraft::authoring::Command;
use fashioncraft::garment::woven::{
    self, Card, Draft, FaceBand, Fibre, MapAssets, Thread, WeaveMode, WeaveSpec, WovenBand,
};
use std::sync::Arc;

/// The woven colour map as a texture with a line about its size, or why it cannot be woven.
type Preview = Result<(egui::TextureHandle, String), String>;

pub(super) struct WeaveUi {
    pub open: bool,
    spec: WeaveSpec,
    band: bool,
    width_mm: f64,
    /// Tablet cards as text, one per line: four hole threads and an optional `z`.
    cards_text: String,
    /// The supplementary weft's pattern as text, `#` on top and `.` ground.
    pattern_text: String,
    /// A draft grid as text, `#` warp on top and `.` weft on top.
    lift_text: String,
    error: Option<String>,
    preview: Option<(u64, Preview)>,
    /// The faces' bands, and the key of the bands and mesh they were worked out for.
    faces: Option<(u64, Arc<Vec<Option<FaceBand>>>)>,
}

impl Default for WeaveUi {
    fn default() -> Self {
        let spec = woven::example("supplementary_weft").expect("a built-in example");
        let mut ui = Self {
            open: false,
            spec,
            band: true,
            width_mm: 30.,
            cards_text: String::new(),
            pattern_text: String::new(),
            lift_text: String::new(),
            error: None,
            preview: None,
            faces: None,
        };
        ui.sync_text();
        ui
    }
}

fn hash_of(bytes: &[u8]) -> u64 {
    // FNV-1a: a change key, not a security hash.
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl WeaveUi {
    fn mode(&self) -> WeaveMode {
        if self.band {
            WeaveMode::Band {
                width_mm: self.width_mm,
            }
        } else {
            WeaveMode::Endless
        }
    }
    fn key(&self) -> u64 {
        let json = serde_json::to_vec(&(&self.spec, self.mode())).unwrap_or_default();
        hash_of(&json)
    }
    /// The text boxes from the spec.
    fn sync_text(&mut self) {
        match &self.spec.draft {
            Draft::Tablet { cards, .. } => {
                self.cards_text = cards
                    .iter()
                    .map(|c| {
                        let holes: Vec<String> =
                            c.holes.iter().map(|h| (h + 1).to_string()).collect();
                        format!("{}{}", holes.join(" "), if c.z { " z" } else { "" })
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            Draft::SupplementaryWeft { pattern, .. } => self.pattern_text = pattern.join("\n"),
            Draft::Grid { lift } => self.lift_text = lift.join("\n"),
            _ => {}
        }
    }
    /// Load a spec to edit: an example, or what a fabric was woven from.
    fn load(&mut self, spec: WeaveSpec) {
        self.spec = spec;
        self.sync_text();
        self.error = None;
    }
}

/// Cards from text: one per line, four thread numbers (1 is the warp's first thread) and an
/// optional `z`.
fn parse_cards(text: &str) -> Result<Vec<Card>, String> {
    let mut cards = vec![];
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let z = words.last().is_some_and(|w| w.eq_ignore_ascii_case("z"));
        let numbers: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| !w.eq_ignore_ascii_case("z") && !w.eq_ignore_ascii_case("s"))
            .collect();
        if numbers.len() != 4 {
            return Err(format!("A card needs four hole threads: {line}"));
        }
        let mut holes = [0; 4];
        for (k, n) in numbers.iter().enumerate() {
            let n: usize = n.parse().map_err(|_| format!("Not a thread number: {n}"))?;
            holes[k] = n.checked_sub(1).ok_or("Thread numbers start at 1")?;
        }
        cards.push(Card { holes, z });
    }
    Ok(cards)
}

impl Atelier {
    pub(super) fn open_weave_generator(&mut self) {
        let weave = &mut self.authoring.weave;
        weave.open = true;
        // Start from what the selected piece's fabric was woven from, when it was.
        if let Some(spec) = self
            .selected_fabric()
            .and_then(|f| self.project.template.woven_fabrics.get(&f).cloned())
        {
            self.authoring.weave.load(spec);
            self.authoring.weave.band = false;
        }
    }

    /// The fabric of the selected piece.
    fn selected_fabric(&self) -> Option<String> {
        let id = self.authoring.selected.as_ref()?;
        self.project
            .template
            .panels
            .iter()
            .find(|p| &p.id == id)
            .map(|p| p.fabric.clone())
    }

    /// Where generated maps are written: a `woven` folder beside the project.
    fn weave_folder(&self) -> std::path::PathBuf {
        self.output
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("woven")
    }

    /// Weave the dialog's spec and register its maps as image assets.
    fn weave_maps(
        &mut self,
        mode: WeaveMode,
        name: &str,
    ) -> Result<(woven::WovenMaps, MapAssets), String> {
        let spec = self.authoring.weave.spec.clone();
        let maps = woven::generate(&spec, mode)?;
        let key = hash_of(&serde_json::to_vec(&(&spec, mode)).unwrap_or_default());
        let stem = format!("{}_{key:016x}", woven::file_stem(name));
        let written = woven::write_maps(&maps, &self.weave_folder(), &stem)?;
        let assets = MapAssets::register(&written, |path| self.asset_for(path));
        Ok((maps, assets))
    }

    /// `generate_weave`: weave a piece's fabric, or a band along one of its segments.
    pub(super) fn agent_generate_weave(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<fashioncraft::agent::ToolResult, String> {
        let text = |key: &str| args.get(key).and_then(serde_json::Value::as_str);
        let spec: WeaveSpec = match (args.get("spec"), text("example")) {
            (Some(spec), _) => serde_json::from_value(spec.clone())
                .map_err(|e| format!("spec is not a weave: {e}"))?,
            (None, Some(kind)) => woven::example(kind).ok_or_else(|| {
                format!(
                    "No example '{kind}'. They are: {}",
                    woven::EXAMPLES.join(", ")
                )
            })?,
            (None, None) => return Err("Give spec or example".into()),
        };
        spec.validate()?;
        let piece = fashioncraft::agent_ops::find_piece(
            &self.project.template,
            text("piece").ok_or("piece is missing")?,
        )?;
        let (panel, fabric) = (piece.id.clone(), piece.fabric.clone());
        self.authoring.weave.load(spec);
        let band_cm = args.get("band_cm").and_then(serde_json::Value::as_f64);
        let done = match (band_cm, text("segment")) {
            (Some(cm), Some(edge)) => {
                self.authoring.weave.band = true;
                self.authoring.weave.width_mm = cm * 10.;
                self.add_woven_band_on(panel.clone(), edge.to_string())?;
                format!("Laid a {cm} cm woven band along {edge} of {panel}.")
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err("A band needs both band_cm and segment".into());
            }
            (None, None) => {
                self.authoring.weave.band = false;
                self.apply_woven_fabric_to(fabric.clone())?;
                format!("Wove fabric {fabric}: every piece cut from it shows the weave.")
            }
        };
        Ok(fashioncraft::agent::ToolResult::text(done))
    }

    /// Weave an endless fabric into the selected piece's fabric texture.
    fn apply_woven_fabric(&mut self) -> Result<(), String> {
        let fabric = self
            .selected_fabric()
            .ok_or("Select a piece: its fabric gets the weave")?;
        self.apply_woven_fabric_to(fabric)
    }

    fn apply_woven_fabric_to(&mut self, fabric: String) -> Result<(), String> {
        let (maps, assets) = self.weave_maps(WeaveMode::Endless, &fabric)?;
        let spec = self.authoring.weave.spec.clone();
        let appearance = woven::fabric_appearance(
            self.project.template.fabric_appearance.get(&fabric),
            &spec,
            &maps,
            &assets,
        );
        self.authoring.fabric_draft = None;
        if !self.edit(Command::WovenFabric {
            fabric,
            appearance,
            spec,
        }) {
            return Err(self.status.clone());
        }
        self.status = i18n::tr(self.prefs.language, "Weave applied to the fabric").into();
        Ok(())
    }

    /// Weave a band and lay it along the selected outline segment.
    fn add_woven_band(&mut self) -> Result<(), String> {
        let (panel, edge) = self
            .selected_segment()
            .ok_or("Select an outline segment: the band runs along it")?;
        self.add_woven_band_on(panel, edge)
    }

    fn add_woven_band_on(&mut self, panel: String, edge: String) -> Result<(), String> {
        let width_mm = self.authoring.weave.width_mm;
        let id = format!("band_{}", woven::file_stem(&format!("{panel}_{edge}")));
        let (maps, assets) = self.weave_maps(WeaveMode::Band { width_mm }, &id)?;
        let band = WovenBand::new(
            id,
            panel,
            edge,
            self.authoring.weave.spec.clone(),
            &maps,
            assets,
        );
        if !self.edit(Command::WovenBand { band }) {
            return Err(self.status.clone());
        }
        self.status = i18n::tr(self.prefs.language, "Woven band laid along the edge").into();
        Ok(())
    }

    /// The bands each face of the garment shows, worked out again when the bands or the
    /// mesh change; `None` without bands.
    pub(super) fn woven_band_faces(&mut self) -> Option<Arc<Vec<Option<FaceBand>>>> {
        let template = &self.project.template;
        if template.woven_bands.is_empty() {
            return None;
        }
        let garment = &self.scene.garment;
        let mut bytes = serde_json::to_vec(&template.woven_bands).unwrap_or_default();
        for p in &garment.mesh.uv {
            bytes.extend_from_slice(&p.x.to_le_bytes());
            bytes.extend_from_slice(&p.y.to_le_bytes());
        }
        bytes.extend_from_slice(&(garment.mesh.triangles.len() as u64).to_le_bytes());
        let key = hash_of(&bytes);
        let weave = &mut self.authoring.weave;
        if weave.faces.as_ref().is_none_or(|(k, _)| *k != key) {
            let faces = woven::band_field(template, garment);
            weave.faces = Some((key, Arc::new(faces)));
        }
        weave.faces.as_ref().map(|(_, f)| f.clone())
    }

    /// The images of each woven band, by band index, laid out as a fabric texture's are.
    pub(super) fn woven_band_images(
        &mut self,
        ctx: &egui::Context,
    ) -> Vec<[Option<Arc<fashioncraft::render::GraphicImage>>; 7]> {
        use fashioncraft::garment::appearance::MapSlot;
        use fashioncraft::render::image_index;
        let bands: Vec<MapAssets> = self
            .project
            .template
            .woven_bands
            .iter()
            .map(|b| b.maps.clone())
            .collect();
        bands
            .iter()
            .map(|maps| {
                let mut images: [Option<Arc<fashioncraft::render::GraphicImage>>; 7] =
                    Default::default();
                images[0] = self.image_of(ctx, &maps.color);
                images[image_index(MapSlot::Normal)] = self.image_of(ctx, &maps.normal);
                images[image_index(MapSlot::Roughness)] = self.image_of(ctx, &maps.roughness);
                images[image_index(MapSlot::Metalness)] = self.image_of(ctx, &maps.metalness);
                images[image_index(MapSlot::Occlusion)] = self.image_of(ctx, &maps.occlusion);
                images[image_index(MapSlot::Opacity)] = self.image_of(ctx, &maps.opacity);
                images
            })
            .collect()
    }

    pub(super) fn weave_window(&mut self, ctx: &egui::Context) {
        if !self.authoring.weave.open {
            return;
        }
        let lang = self.prefs.language;
        let t = |text: &'static str| i18n::tr(lang, text);
        let fabric = self.selected_fabric();
        let fabric_name = fabric.as_ref().and_then(|id| {
            self.project
                .template
                .fabrics
                .iter()
                .find(|f| &f.id == id)
                .map(|f| f.name.clone())
        });
        let segment = self.selected_segment();
        let piece_bands: Vec<(String, String, f64)> = self
            .project
            .template
            .woven_bands
            .iter()
            .filter(|b| self.authoring.selected.as_ref() == Some(&b.panel))
            .map(|b| (b.id.clone(), b.edge.clone(), b.width_mm))
            .collect();
        let mut open = true;
        let (mut apply, mut add_band, mut remove, mut load_image) = (false, false, None, false);
        // The preview, woven again when the spec or the mode changed.
        let key = self.authoring.weave.key();
        if self
            .authoring
            .weave
            .preview
            .as_ref()
            .is_none_or(|(k, _)| *k != key)
        {
            let w = &self.authoring.weave;
            let result = woven::generate(&w.spec, w.mode()).map(|maps| {
                let [width, height] = maps.size();
                let image = egui::ColorImage::from_rgb(
                    [width as usize, height as usize],
                    maps.color.as_raw(),
                );
                let texture =
                    ctx.load_texture("weave-preview", image, egui::TextureOptions::LINEAR);
                let info = format!(
                    "{:.1} × {:.1} mm · {} × {} px · {:.3} mm/px · {} × {} {}",
                    maps.repeat_mm[0],
                    maps.repeat_mm[1],
                    width,
                    height,
                    maps.mm_per_px,
                    maps.threads[0],
                    maps.threads[1],
                    i18n::tr(lang, "threads"),
                );
                (texture, info)
            });
            self.authoring.weave.preview = Some((key, result));
        }
        let w = &mut self.authoring.weave;
        egui::Window::new(t("Weave generator"))
            .open(&mut open)
            .default_width(380.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.small(t("Woven from threads: each float drawn in its thread's colour, with its relief, roughness and metal. Looks only; the drape is unchanged."));
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Start from"));
                    for kind in woven::EXAMPLES {
                        if ui.small_button(t(woven::example_label(kind))).clicked()
                            && let Some(spec) = woven::example(kind)
                        {
                            w.load(spec);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut w.band, false, t("Endless fabric"));
                    ui.radio_value(&mut w.band, true, t("Band"));
                    if w.band {
                        ui.add(
                            egui::DragValue::new(&mut w.width_mm)
                                .range(woven::BAND_WIDTH_MM)
                                .speed(0.5)
                                .suffix(" mm"),
                        )
                        .on_hover_text(t("Width of the band, selvedge to selvedge"));
                    }
                });
                super::workspace::prop_row(ui, t("Density"), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut w.spec.threads_per_cm)
                            .range(woven::THREADS_PER_CM)
                            .speed(0.2)
                            .fixed_decimals(1)
                            .suffix(" /cm"),
                    )
                    .on_hover_text(t("Threads per centimetre, warp and weft"));
                });
                super::workspace::prop_row(ui, t("Thread cover"), |ui| {
                    super::workspace::slim(ui, egui::Slider::new(&mut w.spec.cover, 0.5..=1.0))
                        .on_hover_text(t("How much of its spacing a thread fills: low for gauze with holes between the threads, 1 for packed cloth"));
                });
                super::workspace::prop_row(ui, t("Irregularity"), |ui| {
                    super::workspace::slim(ui, egui::Slider::new(&mut w.spec.irregularity, 0.0..=1.0))
                        .on_hover_text(t("Thick and thin places, a wandering thread line and colour that varies along each thread; 0 is machine-even"));
                });
                super::workspace::prop_row(ui, t("Weave draft"), |ui| {
                    egui::ComboBox::from_id_salt("weave_draft")
                        .selected_text(t(w.spec.draft.label()))
                        .show_ui(ui, |ui| {
                            let choices: [(&str, Draft); 6] = [
                                (
                                    "Draft grid",
                                    woven::example("basket").map(|s| s.draft).unwrap_or(Draft::Plain),
                                ),
                                ("Plain", Draft::Plain),
                                ("Twill", Draft::Twill { over: 2, under: 1, s: false }),
                                ("Satin", Draft::Satin { shafts: 5, step: 2 }),
                                (
                                    "Tablet weaving",
                                    woven::example("tablet").map(|s| s.draft).unwrap_or(Draft::Plain),
                                ),
                                (
                                    "Supplementary weft",
                                    woven::example("supplementary_weft")
                                        .map(|s| s.draft)
                                        .unwrap_or(Draft::Plain),
                                ),
                            ];
                            for (label, draft) in choices {
                                let on = w.spec.draft.label() == label;
                                if ui.selectable_label(on, t(label)).clicked() && !on {
                                    w.spec.draft = draft;
                                    if matches!(w.spec.draft, Draft::Tablet { .. })
                                        && w.spec.warp.len() < 4
                                        && let Some(e) = woven::example("tablet")
                                    {
                                        w.spec.warp = e.warp;
                                    }
                                    w.sync_text();
                                }
                            }
                        });
                });
                match &mut w.spec.draft {
                    Draft::Plain => {}
                    Draft::Twill { over, under, s } => {
                        ui.horizontal(|ui| {
                            ui.label(t("Over"));
                            ui.add(egui::DragValue::new(over).range(1..=15));
                            ui.label(t("Under"));
                            ui.add(egui::DragValue::new(under).range(1..=15));
                            ui.checkbox(s, t("S twill"));
                        });
                    }
                    Draft::Satin { shafts, step } => {
                        ui.horizontal(|ui| {
                            ui.label(t("Shafts"));
                            ui.add(egui::DragValue::new(shafts).range(5..=16));
                            ui.label(t("Satin move"));
                            ui.add(egui::DragValue::new(step).range(2..=14));
                        });
                    }
                    Draft::Tablet { cards, turns } => {
                        ui.small(t("Cards, one per line: the warp threads in its four holes (1 is the warp's first colour), and z for Z threading"));
                        if ui
                            .add(egui::TextEdit::multiline(&mut w.cards_text).code_editor().desired_rows(4))
                            .changed()
                        {
                            match parse_cards(&w.cards_text) {
                                Ok(parsed) if !parsed.is_empty() => *cards = parsed,
                                Ok(_) => {}
                                Err(e) => w.error = Some(e),
                            }
                        }
                        super::workspace::prop_row(ui, t("Turning"), |ui| {
                            ui.text_edit_singleline(turns)
                                .on_hover_text(t("One letter per pick: F forward, B backward"));
                        });
                    }
                                        Draft::Grid { lift } => {
                        ui.small(t("Draft grid, one repeat: rows are warp threads, columns picks; # lifts the warp over the weft, . leaves the weft on top"));
                        if ui
                            .add(egui::TextEdit::multiline(&mut w.lift_text).code_editor().desired_rows(6))
                            .changed()
                        {
                            let rows: Vec<String> = w
                                .lift_text
                                .lines()
                                .map(|l| l.trim_end().to_string())
                                .filter(|l| !l.is_empty())
                                .collect();
                            if !rows.is_empty() {
                                *lift = rows;
                            }
                        }
                    }
                    Draft::SupplementaryWeft { pattern, thread } => {
                        ui.small(t("Pattern: # puts the pattern thread on top, . leaves the ground; rows run across the warp"));
                        if ui
                            .add(egui::TextEdit::multiline(&mut w.pattern_text).code_editor().desired_rows(6))
                            .changed()
                        {
                            let rows: Vec<String> = w
                                .pattern_text
                                .lines()
                                .map(|l| l.trim_end().to_string())
                                .filter(|l| !l.is_empty())
                                .collect();
                            if !rows.is_empty() {
                                *pattern = rows;
                            }
                        }
                        ui.horizontal(|ui| {
                            load_image = ui
                                .small_button(t("Pattern image…"))
                                .on_hover_text(t("A small black-and-white image: one pixel per crossing, black puts the pattern thread on top"))
                                .clicked();
                            ui.label(t("Pattern thread"));
                            thread_row(ui, thread, lang, None);
                        });
                    }
                }
                for (title, threads) in [("Warp colours", &mut w.spec.warp), ("Weft colours", &mut w.spec.weft)] {
                    super::workspace::group_title(ui, t(title));
                    let mut drop = None;
                    ui.horizontal_wrapped(|ui| {
                        let can_drop = threads.len() > 1;
                        for (k, thread) in threads.iter_mut().enumerate() {
                            thread_row(ui, thread, lang, can_drop.then_some((&mut drop, k)));
                        }
                        if threads.len() < 256 && ui.small_button("+").on_hover_text(t("Add a thread to the sequence")).clicked() {
                            let last = threads.last().cloned().unwrap_or(Thread::new([200; 3], Fibre::Wool));
                            threads.push(last);
                        }
                    });
                    if let Some(k) = drop {
                        threads.remove(k);
                    }
                }
                ui.separator();
                match w.preview.as_ref().map(|(_, r)| r) {
                    Some(Ok((texture, info))) => {
                        let size = texture.size_vec2();
                        let scale = (360. / size.x.max(1.)).min(220. / size.y.max(1.)).min(4.);
                        ui.image((texture.id(), size * scale));
                        ui.small(info.as_str());
                    }
                    Some(Err(e)) => {
                        ui.colored_label(egui::Color32::LIGHT_RED, e.as_str());
                    }
                    None => {}
                }
                ui.separator();
                if w.band {
                    let enabled = segment.is_some();
                    add_band = ui
                        .add_enabled(enabled, egui::Button::new(t("Add band to selected edge")))
                        .on_disabled_hover_text(t("Select an outline segment first"))
                        .clicked();
                    if let Some((_, edge)) = &segment {
                        ui.small(format!("{}: {edge}", t("Edge")));
                    }
                } else {
                    apply = ui
                        .add_enabled(fabric.is_some(), egui::Button::new(t("Apply to fabric")))
                        .on_disabled_hover_text(t("Select a piece: its fabric gets the weave"))
                        .clicked();
                    if let Some(name) = &fabric_name {
                        ui.small(format!("{}: {name}", t("Fabric")));
                    }
                }
                if !piece_bands.is_empty() {
                    super::workspace::group_title(ui, t("Woven bands on this piece"));
                    for (id, edge, width) in &piece_bands {
                        ui.horizontal(|ui| {
                            ui.label(format!("{edge} · {width:.0} mm"));
                            if ui.small_button(t("Remove")).clicked() {
                                remove = Some(id.clone());
                            }
                        });
                    }
                }
                if let Some(e) = &w.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, e.as_str());
                }
            });
        self.authoring.weave.open &= open;
        if load_image
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "bmp", "gif", "jpg", "jpeg"])
                .pick_file()
        {
            match woven::pattern_from_image(&path) {
                Ok(rows) => {
                    let w = &mut self.authoring.weave;
                    if let Draft::SupplementaryWeft { pattern, .. } = &mut w.spec.draft {
                        *pattern = rows;
                    }
                    w.sync_text();
                    w.error = None;
                }
                Err(e) => self.authoring.weave.error = Some(e),
            }
        }
        let result = if apply {
            Some(self.apply_woven_fabric())
        } else if add_band {
            Some(self.add_woven_band())
        } else if let Some(id) = remove {
            Some(if self.edit(Command::RemoveWovenBand { id }) {
                Ok(())
            } else {
                Err(self.status.clone())
            })
        } else {
            None
        };
        if let Some(result) = result {
            self.authoring.weave.error = result.err();
        }
    }
}

/// A thread's colour and fibre, and a button to drop it from its sequence.
fn thread_row(
    ui: &mut egui::Ui,
    thread: &mut Thread,
    lang: i18n::Language,
    drop: Option<(&mut Option<usize>, usize)>,
) {
    ui.color_edit_button_srgb(&mut thread.color_srgb);
    egui::ComboBox::from_id_salt(ui.next_auto_id())
        .width(72.)
        .selected_text(i18n::tr(lang, thread.fibre.label()))
        .show_ui(ui, |ui| {
            for fibre in Fibre::ALL {
                ui.selectable_value(&mut thread.fibre, fibre, i18n::tr(lang, fibre.label()));
            }
        });
    // Plies of other colours and a space-dye along the thread.
    ui.menu_button("…", |ui| {
        ui.set_min_width(220.);
        for (title, hover, colors) in [
            (
                "Ply colours",
                "Other plies twisted into the thread: the twist shows the colours in turn",
                &mut thread.plies,
            ),
            (
                "Dyed colours",
                "Space-dyed thread: these colours follow the thread's own along its length",
                &mut thread.dyed,
            ),
        ] {
            ui.label(i18n::tr(lang, title))
                .on_hover_text(i18n::tr(lang, hover));
            ui.horizontal_wrapped(|ui| {
                let mut gone = None;
                for (k, color) in colors.iter_mut().enumerate() {
                    ui.color_edit_button_srgb(color);
                    if ui.small_button("×").clicked() {
                        gone = Some(k);
                    }
                }
                if let Some(k) = gone {
                    colors.remove(k);
                }
                if colors.len() < 7 && ui.small_button("+").clicked() {
                    colors.push(thread.color_srgb);
                }
            });
        }
        if !thread.dyed.is_empty() {
            ui.add(
                egui::DragValue::new(&mut thread.dye_length_mm)
                    .range(2.0..=1000.0)
                    .speed(0.5)
                    .prefix(format!("{} ", i18n::tr(lang, "Colour length")))
                    .suffix(" mm"),
            );
        }
        ui.separator();
        ui.add(
            egui::Slider::new(&mut thread.thickness, woven::THREAD_THICKNESS)
                .text(i18n::tr(lang, "Thickness")),
        )
        .on_hover_text(i18n::tr(
            lang,
            "Thickness relative to the other threads; a thread is never wider than its spacing",
        ));
        ui.add(
            egui::Slider::new(&mut thread.twist, woven::THREAD_TWIST)
                .logarithmic(true)
                .text(i18n::tr(lang, "Thread twist")),
        )
        .on_hover_text(i18n::tr(
            lang,
            "How tightly the thread is twisted, relative to its fibre's own twist",
        ));
        ui.checkbox(&mut thread.s_twist, i18n::tr(lang, "S twist"))
            .on_hover_text(i18n::tr(
                lang,
                "Spun the other way round: the ridges lean like the middle of an S, not of a Z",
            ));
        ui.label(i18n::tr(lang, "In place of the fibre's own"));
        let fibre = thread.fibre;
        for (title, value, own) in [
            ("Groove depth", &mut thread.groove, fibre.twist().1),
            ("Roughness", &mut thread.roughness, fibre.roughness()),
            ("Metalness", &mut thread.metalness, fibre.metalness()),
            ("Hairiness", &mut thread.hairiness, fibre.hairiness()),
        ] {
            ui.horizontal(|ui| {
                let mut set = value.is_some();
                ui.checkbox(&mut set, "");
                let mut v = value.unwrap_or(own);
                ui.add_enabled(
                    set,
                    egui::Slider::new(&mut v, 0.0..=1.0).text(i18n::tr(lang, title)),
                );
                *value = set.then_some(v);
            });
        }
    })
    .response
    .on_hover_text(i18n::tr(
        lang,
        "Plies, dyed colours, thickness, twist, sheen and hairiness of this thread",
    ));
    if let Some((drop, k)) = drop
        && ui.small_button("×").clicked()
    {
        *drop = Some(k);
    }
}
