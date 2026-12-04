//! Export windows for meshes made for other 3D tools: the draped garment remeshed as quads
//! (File › Export › Quad mesh), written as FBX, USD, OBJ or glTF, and the garment for game
//! engines (File › Export › Game asset): welded, with levels of detail and skinned to the
//! avatar's rig, as FBX or glTF.
use super::*;
use fashioncraft::{
    avatar_animation,
    export_mesh::{self, MeshOptions, Quality, Surface, skin::Skeleton},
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

/// The game asset export options, kept between exports.
pub(super) struct GameDialog {
    pub(super) open: bool,
    /// FBX or glTF.
    format: MeshFormat,
    skin: bool,
    /// Levels after the full mesh: each keeps half the triangles of the one before.
    lods: usize,
    avatar: bool,
}

impl Default for GameDialog {
    fn default() -> Self {
        Self {
            open: false,
            format: MeshFormat::Fbx,
            skin: true,
            lods: 2,
            avatar: false,
        }
    }
}

/// The shares of the full mesh's triangles `count` levels keep: a half, a quarter, an eighth.
pub(super) fn lod_shares(count: usize) -> Vec<f64> {
    (1..=count.min(export_mesh::MAX_LODS))
        .map(|k| 0.5f64.powi(k as i32))
        .collect()
}

impl Atelier {
    pub(super) fn open_game_export(&mut self) {
        self.authoring.media3d.game.open = true;
    }

    /// The garment for a game engine at `path` (`.fbx`, `.glb` or `.gltf`): welded, with
    /// `lods` levels of detail and, when asked, skinned to the avatar's rig (agents use it
    /// too). Returns the triangles of each level.
    pub(super) fn export_game_asset_to(
        &mut self,
        path: &Path,
        skin: bool,
        lods: usize,
        avatar: bool,
    ) -> Result<Vec<usize>, String> {
        let skeleton = if skin {
            Some(Skeleton::of_project(&self.project)?)
        } else {
            None
        };
        let options = MeshOptions {
            weld: true,
            lods: lod_shares(lods),
            skin: skeleton.as_ref(),
            ..Default::default()
        };
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        // The body alone: a skinned avatar is written at rest on its skeleton, without props.
        let body = if avatar {
            self.project.body_surface()?
        } else {
            None
        };
        let scene = export_mesh::Scene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            images: &images,
            avatar: body.as_ref(),
            // The drape as it is shown: a take is not skinned.
            take: None,
        };
        export_mesh::write(&scene, &options, path)?;
        let triangles = export_mesh::level_triangles(&scene, &options)?;
        self.status = format!(
            "Exported {}: {} triangles{}{}",
            path.display(),
            triangles
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" / "),
            if triangles.len() > 1 {
                " by level of detail"
            } else {
                ""
            },
            if skin {
                ", skinned to the avatar's rig"
            } else {
                ""
            }
        );
        Ok(triangles)
    }

    pub(super) fn game_export_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.game.open {
            return;
        }
        let no_avatar = self.project.avatar_removed;
        let mut open = true;
        let mut export = false;
        let dialog = &mut self.authoring.media3d.game;
        egui::Window::new(i18n::tr(ui_lang, "Export a game asset"))
            .open(&mut open)
            .resizable(false)
            .default_width(320.)
            .show(ctx, |ui| {
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Format"), |ui| {
                    egui::ComboBox::from_id_salt("game.format")
                        .selected_text(dialog.format.label())
                        .show_ui(ui, |ui| {
                            for f in [MeshFormat::Fbx, MeshFormat::Glb] {
                                ui.selectable_value(&mut dialog.format, f, f.label());
                            }
                        });
                });
                ui.add_enabled(false, egui::Checkbox::new(&mut true, i18n::tr(ui_lang, "Weld seams")))
                    .on_disabled_hover_text(i18n::tr_ui(
                        "A game asset is always welded: each seam's two edges share their positions, so seams stay closed when the mesh is posed or thinned",
                    ));
                if no_avatar {
                    dialog.skin = false;
                }
                ui.add_enabled(
                    !no_avatar,
                    egui::Checkbox::new(&mut dialog.skin, i18n::tr(ui_lang, "Skin to the avatar's rig")),
                )
                .on_hover_text(i18n::tr_ui(
                    "Each vertex follows the bones of the nearest point of the body (four at most). The mesh is stored in the avatar's rest pose; posing the skeleton as it stands here gives the drape back",
                ))
                .on_disabled_hover_text(i18n::tr_ui("There is no avatar to take a rig from"));
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Levels of detail"), |ui| {
                    ui.add(egui::DragValue::new(&mut dialog.lods).range(0..=3))
                        .on_hover_text(i18n::tr_ui(
                            "Meshes after the full one, each with half the triangles of the one before. Seams, outlines, texture coordinates and skin weights are kept",
                        ));
                });
                ui.add_enabled(
                    !no_avatar,
                    egui::Checkbox::new(&mut dialog.avatar, i18n::tr(ui_lang, "Include the avatar")),
                );
                ui.small(i18n::tr_ui(
                    if dialog.skin {
                        "The garment is written in the avatar's rest pose, bound to its bones."
                    } else {
                        "The garment is written as it is draped, without bones."
                    },
                ));
                if ui.button(i18n::tr(ui_lang, "Export…")).clicked() {
                    export = true;
                }
            });
        self.authoring.media3d.game.open &= open;
        if export {
            let dialog = &self.authoring.media3d.game;
            let (format, skin, lods, avatar) =
                (dialog.format, dialog.skin, dialog.lods, dialog.avatar);
            let extensions = format.extensions();
            let Some(path) = FileDialog::new()
                .add_filter(format.label(), extensions)
                .set_file_name(format!("garment-game.{}", extensions[0]))
                .save_file()
            else {
                return;
            };
            match self.export_game_asset_to(&path, skin, lods, avatar) {
                Ok(_) => self.authoring.media3d.game.open = false,
                Err(e) => self.status = e,
            }
        }
    }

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
                ..Default::default()
            };
            match self.export_mesh_to(&path, &options, avatar) {
                Ok(_) => self.authoring.media3d.quad.open = false,
                Err(e) => self.status = e,
            }
        }
    }
}
