//! Create avatar (MakeHuman · Anny): a new body from MakeHuman's shapes with Anny's settings
//! (gender, age in years, muscle, weight, height, proportions, bust and ancestry) and local
//! measurements, measured as the sliders move, or reshaped to exact target measurements in cm.
//! "Typical" and "Random realistic" follow Anny's WHO-calibrated distributions for the age and
//! gender. Its look (skin, eyes, eyebrows, eyelashes and hair, MakeHuman's CC0 assets) is fitted
//! to it. The body is written next to the session's other files with its joints, anchors and
//! look, then goes through the usual avatar import confirmation, as the avatar editor's does.
use super::*;
use fashioncraft::{
    avatar_look::{self, LookChoice},
    avatar_maker::{MEASURES, MacroBody, MacroTargets},
    avatar_shape::{self, BodyMeasurements},
};

/// Which workflow tab is active in the Create avatar window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MakerTab {
    #[default]
    Quick,
    Measurements,
}

/// Target measurements editable in centimetres, in the same order as `AvatarShapeUi`:
/// `[Height, Bust, Waist, Hip, Arm length, Inseam]`.
const TARGET_FIELDS: [(&str, f64, f64); 6] = [
    ("Height", 50.0, 250.0),
    ("Bust", 40.0, 200.0),
    ("Waist", 30.0, 200.0),
    ("Hip", 40.0, 220.0),
    ("Arm length", 15.0, 120.0),
    ("Inseam", 20.0, 140.0),
];

/// Difference threshold (cm) above which a target measurement triggers reshaping (0.0005 m).
const RESHAPE_THRESHOLD_CM: f64 = 0.05;

pub(super) struct AvatarMakerUi {
    pub open: bool,
    body: MacroBody,
    look: LookChoice,
    tab: MakerTab,
    /// Target `[Height, Bust, Waist, Hip, Arm length, Inseam]` in cm, rounded to 0.1 cm.
    target_cm: Option<[f64; 6]>,
    /// Whether the user has manually edited `target_cm`.
    custom_cm: bool,
    /// The settings last measured, and what they measured.
    measured: Option<(MacroBody, Result<BodyMeasurements, String>)>,
    error: Option<String>,
}

impl Default for AvatarMakerUi {
    fn default() -> Self {
        Self {
            open: false,
            body: MacroBody::typical(0.0, 25.),
            look: LookChoice::of(
                "young_caucasian_female",
                "brown",
                "eyebrow001",
                "eyelashes01",
                Some("short02"),
            ),
            tab: MakerTab::default(),
            target_cm: None,
            custom_cm: false,
            measured: None,
            error: None,
        }
    }
}

/// Swap a matching female/male bundled skin when switching sex; plain colour stays.
pub(super) fn swap_skin_for_sex(skin: Option<&'static str>, male: bool) -> Option<&'static str> {
    const PAIRS: [(&str, &str); 4] = [
        ("young_caucasian_female", "young_caucasian_male"),
        ("young_african_female", "young_african_male"),
        ("young_asian_female", "young_asian_male"),
        ("middleage_caucasian_female", "middleage_caucasian_male"),
    ];
    let current = skin?;
    for (female_skin, male_skin) in PAIRS {
        if male && current == female_skin {
            return Some(male_skin);
        }
        if !male && current == male_skin {
            return Some(female_skin);
        }
    }
    match (current, male) {
        ("middleage_african_male", false) => Some("young_african_female"),
        ("middleage_asian_female", true) => Some("young_asian_male"),
        _ => Some(current),
    }
}

fn apply_sex_change(body: &mut MacroBody, look: &mut LookChoice, male: bool) {
    body.gender = if male { 1.0 } else { 0.0 };
    body.bulge_cm = MacroBody::default_bulge_cm(body.gender, body.age_years);
    body.cupsize = 0.5;
    body.firmness = 0.5;
    look.skin = swap_skin_for_sex(look.skin, male);
}

fn apply_age_change(body: &mut MacroBody, prev_age: f64) {
    if body.age_years < 14.0 {
        body.bulge_cm = 0.0;
    } else if prev_age < 14.0 && body.gender >= 0.5 && body.bulge_cm <= 1e-4 {
        body.bulge_cm = MacroBody::default_bulge_cm(body.gender, body.age_years);
    }
}

fn centimetres(m: &BodyMeasurements) -> [f64; 6] {
    [
        m.height_m, m.bust_m, m.waist_m, m.hip_m, m.arm_m, m.inseam_m,
    ]
    .map(|v| (v * 1000.).round() / 10.)
}

fn max_inseam_cm(height_cm: f64) -> f64 {
    ((height_cm * 0.6 * 10.).floor() / 10.).clamp(TARGET_FIELDS[5].1, TARGET_FIELDS[5].2)
}

impl AvatarMakerUi {
    /// The settings and look the maker holds now.
    pub(super) fn current(&self) -> (MacroBody, LookChoice) {
        (self.body, self.look)
    }

    /// Start from `body` and `look` (a preset of the library).
    pub(super) fn set(&mut self, body: MacroBody, look: LookChoice) {
        self.body = body;
        self.look = look;
        self.custom_cm = false;
        self.target_cm = None;
        self.error = None;
    }

    /// Re-measure `body` if it changed and seed `target_cm` from it while `!custom_cm`.
    fn refresh_measurements(&mut self) {
        if self.measured.as_ref().map(|(b, _)| b) != Some(&self.body) {
            self.measured = Some((self.body, measure(&self.body)));
        }
        self.sync_target_from_measured();
    }

    fn sync_target_from_measured(&mut self) {
        if !self.custom_cm
            && let Some((_, Ok(m))) = &self.measured
        {
            self.target_cm = Some(centimetres(m));
        }
    }

    /// Snap `target_cm` back to the measured `MacroBody` baseline.
    fn match_base(&mut self) {
        self.custom_cm = false;
        self.error = None;
        self.sync_target_from_measured();
    }

    /// Apply Anny's typical build for the current age and gender, preserving ancestry.
    fn apply_typical(&mut self) {
        let gender = if self.body.gender >= 0.5 { 1.0 } else { 0.0 };
        let typical = MacroBody::typical(gender, self.body.age_years);
        self.body = MacroBody {
            african: self.body.african,
            asian: self.body.asian,
            european: self.body.european,
            ..typical
        };
        self.custom_cm = false;
        self.target_cm = None;
        self.error = None;
    }

    /// Draw a realistic body for the current age and gender from Anny's distributions.
    fn apply_realistic(&mut self, seed: u64) {
        match self.body.realistic(seed) {
            Ok(mut drawn) => {
                if drawn.gender >= 0.5 {
                    drawn.cupsize = 0.5;
                    drawn.firmness = 0.5;
                }
                self.body = drawn;
                self.custom_cm = false;
                self.target_cm = None;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Reset body settings and custom cm overrides to defaults.
    fn reset(&mut self) {
        self.body = MacroBody::typical(0.0, 25.);
        self.look.skin = swap_skin_for_sex(self.look.skin, false);
        self.custom_cm = false;
        self.target_cm = None;
        self.error = None;
    }

    /// Target measurements in metres when exact reshaping should run: only when the
    /// Measurements tab is active or custom cm values were entered, and at least one of the 6
    /// measurements differs from the measured base body by more than 0.05 cm (0.0005 m).
    fn target_measurements(&self) -> Option<BodyMeasurements> {
        if !(self.tab == MakerTab::Measurements || self.custom_cm) {
            return None;
        }
        let target = self.target_cm?;
        let base = match &self.measured {
            Some((_, Ok(m))) => Some(centimetres(m)),
            _ => None,
        };
        let differs = match base {
            Some(b) => target
                .iter()
                .zip(b)
                .any(|(t, base)| (t - base).abs() > RESHAPE_THRESHOLD_CM),
            None => self.custom_cm,
        };
        differs.then_some(BodyMeasurements {
            height_m: target[0] / 100.,
            bust_m: target[1] / 100.,
            waist_m: target[2] / 100.,
            hip_m: target[3] / 100.,
            arm_m: target[4] / 100.,
            inseam_m: target[5] / 100.,
        })
    }
}

/// A choice among `options` (name, English label), or none.
fn pick(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<&'static str>,
    options: &[(&'static str, &'static str)],
    none: Option<&str>,
    language: i18n::Language,
) {
    let label = |v: Option<&'static str>| match v {
        Some(name) => options
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(name, |(_, l)| i18n::tr(language, l)),
        None => none.unwrap_or("—"),
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*value))
        .show_ui(ui, |ui| {
            if none.is_some() {
                ui.selectable_value(value, None, label(None));
            }
            for (name, _) in options {
                ui.selectable_value(value, Some(*name), label(Some(*name)));
            }
        });
}

fn measure(body: &MacroBody) -> Result<BodyMeasurements, String> {
    let made = MacroTargets::bundled()?.make(body)?;
    avatar_shape::measure(&made.surface, &made.joints)
}

/// A slider between two words, the value not shown.
fn between(ui: &mut egui::Ui, value: &mut f64, low: &str, high: &str) {
    ui.horizontal(|ui| {
        ui.small(low);
        super::workspace::slim(ui, egui::Slider::new(value, 0.0..=1.0).show_value(false));
        ui.small(high);
    });
}

fn percent_formatter(v: f64, _: std::ops::RangeInclusive<usize>) -> String {
    format!("{:.0} %", v * 100.)
}

fn show_gender_age_rows(
    ui: &mut egui::Ui,
    body: &mut MacroBody,
    look: &mut LookChoice,
    ui_lang: i18n::Language,
) {
    let tr = |text: &'static str| i18n::tr(ui_lang, text);
    let was_male = body.gender >= 0.5;
    let mut is_male = was_male;
    ui.label(tr("Gender"));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut is_male, false, tr("Female"));
        ui.selectable_value(&mut is_male, true, tr("Male"));
    });
    if is_male != was_male {
        apply_sex_change(body, look, is_male);
    }
    ui.end_row();
    let prev_age = body.age_years;
    ui.label(tr("Age"));
    let age_response = super::workspace::slim(
        ui,
        egui::Slider::new(&mut body.age_years, 1.0..=90.0)
            .step_by(1.)
            .suffix(tr(" years")),
    );
    if age_response.changed() {
        apply_age_change(body, prev_age);
    }
    ui.end_row();
}

fn show_front_contour_row(ui: &mut egui::Ui, body: &mut MacroBody, ui_lang: i18n::Language) {
    let tr = |text: &'static str| i18n::tr(ui_lang, text);
    ui.label(tr("Front contour"));
    super::workspace::slim(
        ui,
        egui::Slider::new(&mut body.bulge_cm, 0.0..=3.5)
            .step_by(0.1)
            .suffix(" cm"),
    )
    .on_hover_text(tr(
        "Anatomical front projection for fitting men's underwear and trousers",
    ));
    ui.end_row();
}

fn show_ancestry_grid(ui: &mut egui::Ui, id: &str, body: &mut MacroBody, ui_lang: i18n::Language) {
    let tr = |text: &'static str| i18n::tr(ui_lang, text);
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        for (name, value) in [
            ("African", &mut body.african),
            ("Asian", &mut body.asian),
            ("European", &mut body.european),
        ] {
            ui.label(tr(name));
            super::workspace::slim(
                ui,
                egui::Slider::new(value, 0.0..=1.0).custom_formatter(percent_formatter),
            );
            ui.end_row();
        }
    });
}

fn show_look_grid(
    ui: &mut egui::Ui,
    id_prefix: &str,
    body: &MacroBody,
    look: &mut LookChoice,
    ui_lang: i18n::Language,
) {
    let tr = |text: &'static str| i18n::tr(ui_lang, text);
    egui::Grid::new(format!("{id_prefix}.grid"))
        .num_columns(2)
        .show(ui, |ui| {
            let none = Some(tr("None"));
            ui.label(tr("Skin"));
            pick(
                ui,
                &format!("{id_prefix}.skin"),
                &mut look.skin,
                &avatar_look::SKINS,
                Some(tr("Plain colour")),
                ui_lang,
            );
            ui.end_row();
            ui.label(tr("Eyes"));
            pick(
                ui,
                &format!("{id_prefix}.eyes"),
                &mut look.eyes,
                &avatar_look::EYE_COLOURS,
                none,
                ui_lang,
            );
            ui.end_row();
            ui.label(tr("Eyebrows"));
            pick(
                ui,
                &format!("{id_prefix}.eyebrows"),
                &mut look.eyebrows,
                &avatar_look::EYEBROWS,
                none,
                ui_lang,
            );
            ui.end_row();
            ui.label(tr("Eyelashes"));
            pick(
                ui,
                &format!("{id_prefix}.eyelashes"),
                &mut look.eyelashes,
                &avatar_look::EYELASHES,
                none,
                ui_lang,
            );
            ui.end_row();
            ui.label(tr("Hair"));
            pick(
                ui,
                &format!("{id_prefix}.hair"),
                &mut look.hair,
                &avatar_look::HAIR,
                none,
                ui_lang,
            );
            ui.end_row();
            ui.label(tr("Hair colour"));
            let colours: Vec<(&'static str, &'static str)> = avatar_look::HAIR_COLOURS
                .iter()
                .map(|(n, l, _)| (*n, *l))
                .collect();
            pick(
                ui,
                &format!("{id_prefix}.hair.colour"),
                &mut look.hair_colour,
                &colours,
                Some(tr("Natural")),
                ui_lang,
            );
            ui.end_row();
            // Children always wear it; adults may go without.
            let adult = body.age_years >= avatar_look::ADULT_AGE;
            let mut on = !look.without_underwear || !adult;
            ui.label(tr("Underwear"));
            let response = ui
                .add_enabled(
                    adult && look.skin.is_some(),
                    egui::Checkbox::without_text(&mut on),
                )
                .on_hover_text(tr("Painted on the skin; it does not change the simulation"))
                .on_disabled_hover_text(tr("Always on for avatars under 18 and with a skin"));
            if response.changed() {
                look.without_underwear = !on;
            }
            ui.end_row();
        });
}

fn show_body_proportions_grid(
    ui: &mut egui::Ui,
    id: &str,
    body: &mut MacroBody,
    ui_lang: i18n::Language,
) {
    let tr = |text: &'static str| i18n::tr(ui_lang, text);
    ui.small(tr(
        "Each from −100 % smaller to +100 % larger than the settings make it.",
    ));
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        for (k, (_, label)) in MEASURES.iter().enumerate() {
            ui.label(tr(label));
            super::workspace::slim(
                ui,
                egui::Slider::new(&mut body.measures[k], -1.0..=1.0)
                    .custom_formatter(|v, _| format!("{:+.0} %", v * 100.)),
            );
            ui.end_row();
        }
    });
}

impl Atelier {
    pub(super) fn avatar_maker_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.avatar_maker.open {
            return;
        }
        let mut open = true;
        let mut make = false;
        let state = &mut self.authoring.avatar_maker;
        state.refresh_measurements();
        let tr = |text: &'static str| i18n::tr(ui_lang, text);
        let max_scroll_height = (ctx.content_rect().height() - 230.).clamp(240., 560.);
        egui::Window::new(tr("Create avatar (MakeHuman)"))
            .open(&mut open)
            .resizable(true)
            .default_width(420.)
            .min_width(380.)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut state.tab, MakerTab::Quick, tr("Quick"));
                    ui.selectable_value(&mut state.tab, MakerTab::Measurements, tr("Measurements"));
                });
                ui.separator();

                let mut match_base = false;
                egui::ScrollArea::vertical()
                    .id_salt("avatar.maker.scroll")
                    .auto_shrink([false, true])
                    .max_height(max_scroll_height)
                    .show(ui, |ui| match state.tab {
                        MakerTab::Quick => {
                            let body = &mut state.body;
                            let look = &mut state.look;
                            ui.small(tr(
                                "A body from MakeHuman's CC0 shapes, with Anny's settings. The measurements follow the sliders.",
                            ));
                            egui::Grid::new("avatar.maker")
                                .num_columns(2)
                                .show(ui, |ui| {
                                    show_gender_age_rows(ui, body, look, ui_lang);
                                    for (name, value) in [
                                        ("Muscle", &mut body.muscle),
                                        ("Weight", &mut body.weight),
                                        ("Height", &mut body.height),
                                    ] {
                                        ui.label(tr(name));
                                        super::workspace::slim(
                                            ui,
                                            egui::Slider::new(value, 0.0..=1.0)
                                                .custom_formatter(percent_formatter),
                                        );
                                        ui.end_row();
                                    }
                                    ui.label(tr("Proportions"));
                                    between(
                                        ui,
                                        &mut body.proportions,
                                        tr("Ideal"),
                                        tr("Uncommon"),
                                    );
                                    ui.end_row();
                                    if body.gender < 0.5 {
                                        ui.label(tr("Bust size"));
                                        super::workspace::slim(
                                            ui,
                                            egui::Slider::new(&mut body.cupsize, 0.0..=1.0)
                                                .custom_formatter(percent_formatter),
                                        );
                                        ui.end_row();
                                        ui.label(tr("Bust firmness"));
                                        super::workspace::slim(
                                            ui,
                                            egui::Slider::new(&mut body.firmness, 0.0..=1.0)
                                                .custom_formatter(percent_formatter),
                                        );
                                        ui.end_row();
                                    } else if body.age_years >= 14.0 {
                                        show_front_contour_row(ui, body, ui_lang);
                                    }
                                });
                            ui.add_space(4.);
                            ui.label(tr("Ancestry"));
                            show_ancestry_grid(ui, "avatar.maker.ancestry", body, ui_lang);
                            ui.add_space(4.);
                            ui.label(tr("Look"));
                            show_look_grid(
                                ui,
                                "avatar.maker.look",
                                body,
                                look,
                                ui_lang,
                            );
                            egui::CollapsingHeader::new(tr("Body proportions"))
                                .id_salt("avatar.maker.measures")
                                .show(ui, |ui| {
                                    show_body_proportions_grid(
                                        ui,
                                        "avatar.maker.measures.grid",
                                        body,
                                        ui_lang,
                                    );
                                });
                        }
                        MakerTab::Measurements => {
                            let base_cm = state
                                .measured
                                .as_ref()
                                .and_then(|(_, r)| r.as_ref().ok())
                                .map(centimetres);
                            let body = &mut state.body;
                            let look = &mut state.look;
                            ui.small(tr(
                                "Set exact measurements in cm; the generated body is reshaped to match them.",
                            ));
                            egui::Grid::new("avatar.maker.measurements.base")
                                .num_columns(2)
                                .show(ui, |ui| {
                                    show_gender_age_rows(ui, body, look, ui_lang);
                                    if body.gender >= 0.5 && body.age_years >= 14.0 {
                                        show_front_contour_row(ui, body, ui_lang);
                                    }
                                });
                            egui::CollapsingHeader::new(tr("Look"))
                                .id_salt("avatar.maker.measurements.look")
                                .show(ui, |ui| {
                                    show_look_grid(
                                        ui,
                                        "avatar.maker.measurements.look",
                                        body,
                                        look,
                                        ui_lang,
                                    );
                                });
                            egui::CollapsingHeader::new(tr("Ancestry"))
                                .id_salt("avatar.maker.measurements.ancestry")
                                .show(ui, |ui| {
                                    show_ancestry_grid(
                                        ui,
                                        "avatar.maker.measurements.ancestry.grid",
                                        body,
                                        ui_lang,
                                    );
                                });
                            ui.add_space(4.);
                            ui.horizontal(|ui| {
                                ui.strong(tr("Target measurements (cm)"));
                                if state.custom_cm
                                    && ui
                                        .small_button(tr("Match base"))
                                        .on_hover_text(tr(
                                            "Reset target measurements to match the base body",
                                        ))
                                        .clicked()
                                {
                                    match_base = true;
                                }
                            });
                            if state.target_cm.is_none() {
                                state.target_cm = base_cm;
                            }
                            if let Some(target) = &mut state.target_cm {
                                egui::Grid::new("avatar.maker.target_cm")
                                    .num_columns(3)
                                    .show(ui, |ui| {
                                        ui.strong(tr("Measurement"));
                                        ui.strong(tr("Base"));
                                        ui.strong(tr("Target"));
                                        ui.end_row();
                                        let inseam_hi = max_inseam_cm(target[0]);
                                        for (k, &(name, lo, hi)) in TARGET_FIELDS.iter().enumerate()
                                        {
                                            ui.label(tr(name));
                                            if let Some(base) = base_cm {
                                                ui.label(format!("{:.1} cm", base[k]));
                                            } else {
                                                ui.label("—");
                                            }
                                            let range = if k == 5 {
                                                lo..=inseam_hi
                                            } else {
                                                lo..=hi
                                            };
                                            let changed = ui
                                                .add(
                                                    egui::DragValue::new(&mut target[k])
                                                        .range(range)
                                                        .speed(0.5)
                                                        .suffix(" cm"),
                                                )
                                                .changed();
                                            if changed {
                                                if k == 0 {
                                                    let cap = max_inseam_cm(target[0]);
                                                    if target[5] > cap {
                                                        target[5] = cap;
                                                    }
                                                }
                                                state.custom_cm = true;
                                                state.error = None;
                                            }
                                            ui.end_row();
                                        }
                                    });
                            }
                            ui.add_space(6.);
                            ui.strong(tr("Body proportions"));
                            show_body_proportions_grid(
                                ui,
                                "avatar.maker.measurements.proportions",
                                body,
                                ui_lang,
                            );
                        }
                    });
                if match_base {
                    state.match_base();
                }

                ui.separator();
                match &state.measured {
                    Some((_, Ok(m))) => {
                        ui.label(format!(
                            "{} {:.0} cm · {} {:.0} · {} {:.0} · {} {:.0} cm",
                            tr("Height"),
                            m.height_m * 100.,
                            tr("Bust"),
                            m.bust_m * 100.,
                            tr("Waist"),
                            m.waist_m * 100.,
                            tr("Hip"),
                            m.hip_m * 100.,
                        ));
                    }
                    Some((_, Err(e))) => {
                        ui.colored_label(Color32::LIGHT_RED, e);
                    }
                    None => {}
                }
                if let Some(target) = state.target_measurements() {
                    ui.small(format!(
                        "{}: {:.1} / {:.1} / {:.1} / {:.1} / {:.1} / {:.1} cm",
                        tr("Target"),
                        target.height_m * 100.,
                        target.bust_m * 100.,
                        target.waist_m * 100.,
                        target.hip_m * 100.,
                        target.arm_m * 100.,
                        target.inseam_m * 100.,
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(tr("Typical"))
                        .on_hover_text(tr("The typical build for this age and gender"))
                        .clicked()
                    {
                        state.apply_typical();
                    }
                    if ui
                        .button(tr("Random realistic"))
                        .on_hover_text(tr(
                            "A build drawn as a real person of this age and gender might have",
                        ))
                        .clicked()
                    {
                        let seed = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_nanos() as u64);
                        state.apply_realistic(seed);
                    }
                    if ui.button(tr("Reset")).clicked() {
                        state.reset();
                    }
                    if ui
                        .button(tr("Make avatar…"))
                        .on_hover_text(tr("Make this body, then confirm it like an imported avatar"))
                        .clicked()
                    {
                        make = true;
                    }
                });
                if let Some(e) = &state.error {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
                ui.small(tr(
                    "Shapes, skins, eyes and hair: MakeHuman (CC0). Settings and calibration by age: Anny, NAVER LABS Europe (Apache 2.0).",
                ));
            });
        self.authoring.avatar_maker.open &= open;
        if make && let Err(e) = self.make_macro_avatar() {
            self.authoring.avatar_maker.error = Some(e);
        }
    }

    /// Make the body, write it with its joints, anchors and look, and offer it for import.
    fn make_macro_avatar(&mut self) -> Result<(), String> {
        self.authoring.avatar_maker.refresh_measurements();
        let state = &self.authoring.avatar_maker;
        let target = state.target_measurements();
        let obj = super::avatar_library_ui::write_made_avatar_to_cm(
            &self.output,
            &state.body,
            &state.look,
            target.as_ref(),
        )?;
        self.authoring.avatar_maker.error = None;
        self.offer_avatar(&obj);
        self.status = match target {
            Some(t) => format!(
                "Avatar made to {:.1} / {:.1} / {:.1} / {:.1} / {:.1} / {:.1} cm · confirm to replace the current one",
                t.height_m * 100.,
                t.bust_m * 100.,
                t.waist_m * 100.,
                t.hip_m * 100.,
                t.arm_m * 100.,
                t.inseam_m * 100.,
            ),
            None => i18n::tr(
                self.prefs.language,
                "Avatar made from MakeHuman's shapes · confirm to replace the current one",
            )
            .into(),
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fashioncraft::{avatar::SurfaceMesh, garment::arrangement};
    use std::collections::BTreeMap;

    #[test]
    fn avatar_maker_tabs_seeding_resets_and_target_conversion() {
        let mut ui = AvatarMakerUi::default();
        assert_eq!(ui.tab, MakerTab::Quick);
        assert!(!ui.custom_cm);
        assert!(ui.target_cm.is_none());
        assert!(ui.target_measurements().is_none());

        // Refresh seeds target_cm from the measured base body.
        ui.refresh_measurements();
        let seeded = ui.target_cm.expect("target_cm seeded after measure");
        assert!(seeded[0] > 100.0 && seeded[0] < 220.0);
        assert!(ui.target_measurements().is_none());

        // Switching to Measurements without modifying values still does not reshape.
        ui.tab = MakerTab::Measurements;
        assert!(ui.target_measurements().is_none());

        // Changing within <= 0.05 cm still stays below threshold.
        ui.target_cm.as_mut().unwrap()[1] += 0.04;
        ui.custom_cm = true;
        assert!(ui.target_measurements().is_none());

        // Editing Bust by +4.0 cm activates target_measurements even if switching back to Quick.
        ui.target_cm.as_mut().unwrap()[1] = seeded[1] + 4.0;
        let target = ui
            .target_measurements()
            .expect("custom cm differing by >0.05 cm returns target");
        assert!((target.bust_m * 100. - (seeded[1] + 4.0)).abs() < 1e-6);

        ui.tab = MakerTab::Quick;
        assert!(
            ui.target_measurements().is_some(),
            "custom_cm stays active across tab switch"
        );

        // Changing base body while custom_cm is true preserves the user's target_cm.
        let edited = ui.target_cm.unwrap();
        ui.body.weight = 0.8;
        ui.refresh_measurements();
        assert_eq!(ui.target_cm, Some(edited));

        // Match base clears custom_cm and snaps target_cm back to the updated base body.
        ui.match_base();
        assert!(!ui.custom_cm);
        assert_ne!(ui.target_cm, Some(edited));
        assert!(ui.target_measurements().is_none());

        // Typical, Random realistic, Reset, and set() all clear custom_cm cleanly.
        ui.custom_cm = true;
        ui.apply_typical();
        assert!(!ui.custom_cm);
        assert!(ui.target_cm.is_none());
        ui.refresh_measurements();
        assert!(ui.target_cm.is_some());

        ui.custom_cm = true;
        ui.apply_realistic(42);
        assert!(!ui.custom_cm);
        assert!(ui.target_cm.is_none());

        ui.custom_cm = true;
        ui.reset();
        assert!(!ui.custom_cm);
        assert!(ui.target_cm.is_none());
        assert_eq!(ui.body, MacroBody::typical(0.0, 25.));
        assert_eq!(ui.look.skin, Some("young_caucasian_female"));

        ui.custom_cm = true;
        let custom_body = MacroBody::typical(0.0, 28.0);
        let custom_look = LookChoice::of(
            "young_caucasian_female",
            "blue",
            "eyebrow001",
            "eyelashes01",
            Some("ponytail01"),
        );
        ui.set(custom_body, custom_look);
        assert!(!ui.custom_cm);
        assert!(ui.target_cm.is_none());
        assert_eq!(ui.current(), (custom_body, custom_look));
        ui.refresh_measurements();
        assert!(ui.target_cm.is_some());
    }

    #[test]
    fn avatar_maker_write_made_avatar_to_cm_reshapes_and_fits_look() {
        let dir = tempfile::tempdir().expect("tempdir");
        let body = MacroBody::typical(0.0, 28.0);
        let choice = LookChoice::of(
            "young_caucasian_female",
            "brown",
            "eyebrow001",
            "eyelashes01",
            Some("short02"),
        );
        let target = BodyMeasurements {
            height_m: 1.68,
            bust_m: 0.92,
            waist_m: 0.72,
            hip_m: 0.98,
            arm_m: 0.56,
            inseam_m: 0.76,
        };

        let unreshaped_obj =
            super::super::avatar_library_ui::write_made_avatar(dir.path(), &body, &choice)
                .expect("write unreshaped avatar");
        let obj = super::super::avatar_library_ui::write_made_avatar_to_cm(
            dir.path(),
            &body,
            &choice,
            Some(&target),
        )
        .expect("write reshaped avatar");

        // Custom targets must hash to a distinct folder so caches never collide.
        assert_ne!(obj.parent(), unreshaped_obj.parent());

        let out_dir = obj.parent().expect("avatar dir");
        assert!(out_dir.join("avatar.obj").exists());
        assert!(out_dir.join("measurements.json").exists());
        assert!(out_dir.join("arrangement.json").exists());
        assert!(out_dir.join("look.json").exists());

        // Reload OBJ + joints sidecar and verify every measurement matches target within 1.0 cm.
        let reloaded = SurfaceMesh::load_obj(&obj).expect("reload avatar.obj");
        let sidecar = arrangement::load_sidecar(&obj)
            .expect("load sidecar")
            .expect("sidecar present");
        let joints: BTreeMap<String, glam::DVec3> = sidecar
            .landmarks
            .into_iter()
            .map(|l| (l.id, l.position_m))
            .collect();
        let measured = avatar_shape::measure(&reloaded, &joints).expect("measure reshaped avatar");

        let pairs = [
            ("height", measured.height_m, target.height_m),
            ("bust", measured.bust_m, target.bust_m),
            ("waist", measured.waist_m, target.waist_m),
            ("hip", measured.hip_m, target.hip_m),
            ("arm", measured.arm_m, target.arm_m),
            ("inseam", measured.inseam_m, target.inseam_m),
        ];
        for (label, actual_m, expected_m) in pairs {
            let err_cm = (actual_m - expected_m).abs() * 100.0;
            println!(
                "{label}: measured {:.2} cm vs target {:.2} cm (err {:.2} cm)",
                actual_m * 100.0,
                expected_m * 100.0,
                err_cm
            );
            assert!(
                err_cm <= 1.0,
                "{label}: measured {:.2} cm vs target {:.2} cm (err {:.2} cm > 1.0 cm)",
                actual_m * 100.0,
                expected_m * 100.0,
                err_cm
            );
        }

        // Reload look.json and verify skin + parts are present and sit on the reshaped head.
        let look = avatar_look::load(&obj)
            .expect("load look.json")
            .expect("look present");
        assert!(look.skin.is_some());
        assert_eq!(look.parts.len(), 4);
        assert!(look.underwear.is_some());

        let head_max_y = reloaded
            .vertices
            .iter()
            .map(|v| v.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let hair = look
            .parts
            .iter()
            .find(|p| p.name.starts_with("hair/"))
            .expect("hair part");
        let hair_max_y = hair
            .vertices
            .iter()
            .map(|v| f64::from(v[1]))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (hair_max_y - head_max_y).abs() < 0.05,
            "hair top ({:.3} m) should sit on reshaped head ({:.3} m)",
            hair_max_y,
            head_max_y
        );
    }

    #[test]
    fn avatar_maker_i18n_translations_present() {
        for key in [
            "Quick",
            "Measurements",
            "Body proportions",
            "Target measurements (cm)",
            "Measurement",
            "Base",
            "Target",
            "Match base",
            "Set exact measurements in cm; the generated body is reshaped to match them.",
            "Reset target measurements to match the base body",
            "Front contour",
            "Anatomical front projection for fitting men's underwear and trousers",
            "Show avatar underwear",
            "Show or hide painted underwear on adult avatars; avatars under 18 always wear it",
            "Avatar underwear shown",
            "Avatar underwear hidden (adult avatars)",
        ] {
            let es = i18n::tr(i18n::Language::Spanish, key);
            if key != "Base" {
                assert_ne!(es, key, "missing Spanish translation for {key:?}");
            }
        }
        assert_eq!(i18n::tr(i18n::Language::Spanish, "Female"), "Femenino");
        assert_eq!(i18n::tr(i18n::Language::Spanish, "Male"), "Masculino");
        let status = i18n::status(
            i18n::Language::Spanish,
            "Avatar made to 168.0 / 92.0 / 72.0 / 98.0 / 56.0 / 76.0 cm · confirm to replace the current one",
        );
        assert_eq!(
            status,
            "Avatar hecho a 168.0 / 92.0 / 72.0 / 98.0 / 56.0 / 76.0 cm · confirma para sustituir el actual"
        );
    }

    #[test]
    fn avatar_maker_boolean_sex_bulge_and_skin_swap() {
        let mut ui = AvatarMakerUi::default();
        assert_eq!(ui.body, MacroBody::typical(0.0, 25.));
        assert_eq!(ui.body.gender, 0.0);
        assert_eq!(ui.body.bulge_cm, 0.0);
        assert_eq!(ui.look.skin, Some("young_caucasian_female"));

        // Switch Female -> Male: gender = 1, bulge = 2.4 cm, skin swaps to male counterpart.
        apply_sex_change(&mut ui.body, &mut ui.look, true);
        assert_eq!(ui.body.gender, 1.0);
        assert!((ui.body.bulge_cm - 2.4).abs() < 1e-12);
        assert_eq!(ui.look.skin, Some("young_caucasian_male"));

        // Age under 14 zeros bulge; raising age back to >= 14 restores default male bulge.
        let prev = ui.body.age_years;
        ui.body.age_years = 10.0;
        apply_age_change(&mut ui.body, prev);
        assert_eq!(ui.body.bulge_cm, 0.0);
        ui.body.age_years = 16.0;
        apply_age_change(&mut ui.body, 10.0);
        assert!((ui.body.bulge_cm - 2.4).abs() < 1e-12);

        // Typical & realistic preserve male bulge and neutral bust values.
        ui.apply_typical();
        assert_eq!(ui.body.gender, 1.0);
        assert!((ui.body.bulge_cm - 2.4).abs() < 1e-12);
        ui.apply_realistic(7);
        assert_eq!(ui.body.gender, 1.0);
        assert!((ui.body.bulge_cm - 2.4).abs() < 1e-12);
        assert_eq!((ui.body.cupsize, ui.body.firmness), (0.5, 0.5));

        // Reset returns to female default and female skin.
        ui.reset();
        assert_eq!(ui.body, MacroBody::typical(0.0, 25.));
        assert_eq!(ui.look.skin, Some("young_caucasian_female"));

        // All bundled skins swap cleanly; plain colour stays None.
        assert_eq!(
            swap_skin_for_sex(Some("middleage_african_male"), false),
            Some("young_african_female")
        );
        assert_eq!(
            swap_skin_for_sex(Some("middleage_asian_female"), true),
            Some("young_asian_male")
        );
        assert_eq!(swap_skin_for_sex(None, true), None);
    }
}
