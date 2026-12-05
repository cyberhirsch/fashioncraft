//! Export windows for meshes made for other 3D tools: the draped garment remeshed as quads
//! (File › Export › Quad mesh), written as FBX, USD, OBJ or glTF.
use super::*;
use fashioncraft::{
    avatar_animation,
    export_mesh::{self, MeshOptions, Quality, Surface},
};
use rfd::FileDialog;
use std::path::{Path, PathBuf};

/// A file format a mesh window writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MeshFormat {
    #[default]
    Fbx,
    Usd,
    Obj,
    Glb,
}

impl MeshFormat {
    const ALL: [Self; 4] = [Self::Fbx, Self::Usd, Self::Obj, Self::Glb];

    fn label(self) -> &'static str {
        match self {
            Self::Fbx => "FBX",
            Self::Usd => "USD",
            Self::Obj => "OBJ",
            Self::Glb => "glTF / GLB",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Fbx => &["fbx"],
            Self::Usd => &["usda", "usdz"],
            Self::Obj => &["obj"],
            Self::Glb => &["glb", "gltf"],
        }
    }
}

/// The quad mesh export options, kept between exports.
pub(super) struct QuadDialog {
    pub(super) open: bool,
    format: MeshFormat,
    size_mm: f64,
    avatar: bool,
    /// The quad size and garment vertex count last measured, and what was found.
    measured: Option<(f64, usize, Result<Quality, String>)>,
}

impl Default for QuadDialog {
    fn default() -> Self {
        Self {
            open: false,
            format: MeshFormat::default(),
            size_mm: 20.,
            avatar: false,
            measured: None,
        }
    }
}

impl Atelier {
    pub(super) fn open_quad_export(&mut self) {
        self.authoring.media3d.quad.open = true;
    }

    /// The garment as it is shown, written to `path` in the format its extension names with
    /// the mesh made as `options` ask (agents use it too).
    pub(super) fn export_mesh_to(
        &mut self,
        path: &Path,
        options: &MeshOptions,
        avatar: bool,
    ) -> Result<Quality, String> {
        let take = self.current_take();
        let bodies: Option<Vec<Vec<glam::DVec3>>> = match (take, &self.project.avatar_animation) {
            (Some(take), Some(animation)) => Some(
                avatar_animation::body_frames(&self.project, animation, take.frames.len())?
                    .into_iter()
                    .map(|b| b.vertices)
                    .collect(),
            ),
            _ => None,
        };
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        let scene = export_mesh::Scene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            images: &images,
            avatar: avatar.then_some(self.scene.collider.surface.as_ref()),
            take: take.map(|t| (t, bodies.as_deref())),
        };
        let quality = export_mesh::write(&scene, options, path)?;
        self.status = format!(
            "Exported {}: {} quads, {} triangles",
            path.display(),
            quality.quads,
            quality.triangles
        );
        Ok(quality)
    }

    /// What quads of `size_mm` would make of the garment as it is draped.
    fn measure_quads(&self, size_mm: f64) -> Result<Quality, String> {
        let garment = &self.scene.garment;
        let triangles = fashioncraft::gltf_export::front_triangles(&self.project.template, garment);
        let surface = Surface::retopologized(garment, &triangles, size_mm / 1000.)?;
        Ok(surface.quality(&surface.positions(&self.scene.state.x)))
    }

    pub(super) fn quad_export_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.quad.open {
            return;
        }
        // Measured again when the size or the mesh changes, not every frame.
        let (size_mm, vertices) = (
            self.authoring.media3d.quad.size_mm,
            self.scene.garment.mesh.uv.len(),
        );
        let stale = self
            .authoring
            .media3d
            .quad
            .measured
            .as_ref()
            .is_none_or(|(s, n, _)| *s != size_mm || *n != vertices);
        if stale {
            let found = self.measure_quads(size_mm);
            self.authoring.media3d.quad.measured = Some((size_mm, vertices, found));
        }
        let mut open = true;
        let mut export = false;
        let dialog = &mut self.authoring.media3d.quad;
        egui::Window::new(i18n::tr(ui_lang, "Export a quad mesh"))
            .open(&mut open)
            .resizable(false)
            .default_width(300.)
            .show(ctx, |ui| {
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Format"), |ui| {
                    egui::ComboBox::from_id_salt("quad.format")
                        .selected_text(dialog.format.label())
                        .show_ui(ui, |ui| {
                            for f in MeshFormat::ALL {
                                ui.selectable_value(&mut dialog.format, f, f.label());
                            }
                        });
                });
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Quad size"), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut dialog.size_mm)
                            .range(2.0..=500.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    )
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Each piece remeshed as quads of this size along its grain, lying on the drape; pieces stay apart",
                    ));
                });
                ui.checkbox(
                    &mut dialog.avatar,
                    i18n::tr(ui_lang, "Include the avatar and scene objects"),
                );
                match dialog.measured.as_ref().map(|(_, _, found)| found) {
                    Some(Ok(q)) => {
                        ui.small(i18n::trf!(
                            "{} quads and {} triangles: {}% quads",
                            q.quads,
                            q.triangles,
                            (q.quad_share * 100.).round()
                        ));
                        ui.small(i18n::trf!(
                            "{}% of the inside vertices join four edges · edge lengths spread {}%",
                            (q.regular_share * 100.).round(),
                            (q.edge_spread * 100.).round()
                        ));
                    }
                    Some(Err(e)) => {
                        ui.small(i18n::tr_any(ui_lang, e).to_owned());
                    }
                    None => {}
                }
                ui.small(i18n::tr(
                    ui_lang,
                    if dialog.format == MeshFormat::Glb {
                        "glTF has no quads: each is written as two triangles."
                    } else {
                        "Quads are written as quads, with triangles only along the outline."
                    },
                ));
                if ui.button(i18n::tr(ui_lang, "Export…")).clicked() {
                    export = true;
                }
            });
        self.authoring.media3d.quad.open &= open;
        if export {
            let dialog = &self.authoring.media3d.quad;
            let (format, size, avatar) = (dialog.format, dialog.size_mm / 1000., dialog.avatar);
            let extensions = format.extensions();
            let Some(path) = FileDialog::new()
                .add_filter(format.label(), extensions)
                .set_file_name(format!("garment-quads.{}", extensions[0]))
                .save_file()
            else {
                return;
            };
            let options = MeshOptions {
                retopology: Some(size),
            };
            match self.export_mesh_to(&path, &options, avatar) {
                Ok(_) => self.authoring.media3d.quad.open = false,
                Err(e) => self.status = e,
            }
        }
    }
}
