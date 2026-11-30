//! Avatar looks in the atelier: the current avatar's skin and parts (eyes, eyebrows,
//! eyelashes, hair) for the 3D view, following its pose; and the avatar library, ready-made
//! MakeHuman bodies with their looks, each offered like an imported avatar.
use super::*;
use fashioncraft::{
    avatar::SurfaceMesh,
    avatar_look::{self, BoundPart, DecodedImage, LookChoice, PRESETS},
    avatar_maker::{self, MacroBody, MacroTargets},
    avatar_shape::{self, BodyMeasurements},
    render::{AvatarLookDraw, AvatarPartDraw, GraphicImage},
};
use glam::{DVec3, Vec3};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

/// Side of the library's thumbnails, in pixels (drawn at half that in points).
const THUMB: [u32; 2] = [180, 270];

/// The current avatar's look, read once per avatar file and look file.
#[derive(Default)]
pub(super) struct LookCache {
    /// The avatar file, when its look file was written, and when that was last checked.
    source: Option<(PathBuf, Option<SystemTime>, Instant)>,
    loaded: Option<LoadedLook>,
    /// Why the look could not be shown.
    pub error: Option<String>,
}

/// Texture coordinates of the avatar's triangles' corners: MakeHuman's, or its file's.
type BodyUvs = Cow<'static, [[[f32; 2]; 3]]>;

struct LoadedLook {
    /// The avatar at rest, as its file has it.
    rest: Vec<DVec3>,
    skin: Option<(GraphicImage, BodyUvs)>,
    parts: Vec<LoadedPart>,
    /// The parts where the avatar last drawn has them, and a key of that avatar.
    posed: Option<(u64, Vec<Vec<Vec3>>)>,
    generation: u64,
}

struct LoadedPart {
    image: GraphicImage,
    bound: BoundPart,
    triangles: Vec<[u32; 3]>,
    uvs: Vec<[[f32; 2]; 3]>,
    cutout: bool,
}

fn hash_of(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| {
        (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3)
    })
}

/// An image a look names, decoded.
fn decoded(reference: &str, look_dir: &Path) -> Result<DecodedImage, String> {
    let bytes = avatar_look::image_bytes(reference, look_dir)?;
    let image = image::load_from_memory(&bytes)
        .map_err(|e| format!("{reference}: {e}"))?
        .to_rgba8();
    Ok(DecodedImage {
        size: [image.width(), image.height()],
        rgba: image.into_raw(),
    })
}

/// Side the viewport keeps its textures at; larger images are reduced to it once here.
const TEXTURE_SIDE: u32 = 1024;

/// `image` for the viewport under `key`.
fn graphic(image: DecodedImage, key: u64) -> GraphicImage {
    let [w, h] = image.size;
    let reduced = (w > TEXTURE_SIDE || h > TEXTURE_SIDE)
        .then(|| image::RgbaImage::from_raw(w, h, image.rgba.clone()))
        .flatten()
        .map(|buffer| {
            image::imageops::resize(
                &buffer,
                TEXTURE_SIDE,
                TEXTURE_SIDE,
                image::imageops::FilterType::Triangle,
            )
            .into_raw()
        });
    match reduced {
        Some(rgba) => GraphicImage {
            key,
            size: [TEXTURE_SIDE; 2],
            rgba,
        },
        None => GraphicImage {
            key,
            size: image.size,
            rgba: image.rgba,
        },
    }
}

fn modified(path: Option<&Path>) -> Option<SystemTime> {
    std::fs::metadata(path?).and_then(|m| m.modified()).ok()
}

impl LookCache {
    /// Keep the look of the avatar at `avatar` current: read again when the avatar or its
    /// look file changed (checked once a second).
    fn refresh(&mut self, avatar: &Path) {
        let now = Instant::now();
        if let Some((path, _, checked)) = &self.source
            && path == avatar
            && now.duration_since(*checked) < Duration::from_secs(1)
        {
            return;
        }
        let file = avatar_look::look_file(avatar);
        let written = modified(file.as_deref());
        let same = self
            .source
            .as_ref()
            .is_some_and(|(path, w, _)| path == avatar && *w == written);
        self.source = Some((avatar.to_owned(), written, now));
        if same {
            return;
        }
        let generation = self.loaded.as_ref().map_or(1, |l| l.generation + 1);
        self.loaded = None;
        self.error = None;
        match load(avatar, generation) {
            Ok(loaded) => self.loaded = loaded,
            Err(e) => self.error = Some(e),
        }
    }

    /// Make the look of the avatar at `avatar` ready to draw on `body`, the avatar as shown
    /// (posed or not): its parts moved with it.
    pub(super) fn prepare(&mut self, avatar: &Path, body: &SurfaceMesh) {
        self.refresh(avatar);
        let Some(loaded) = self.loaded.as_mut() else {
            return;
        };
        if body.vertices.len() < loaded.rest.len() {
            loaded.posed = None;
            return;
        }
        // A key of the shown avatar: where the vertices the parts follow are.
        let mut key = 0xcbf2_9ce4_8422_2325u64 ^ body.vertices.len() as u64;
        for part in &loaded.parts {
            for i in &part.bound.anchors {
                for v in body.vertices[*i].to_array() {
                    key = (key ^ v.to_bits()).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        if loaded.posed.as_ref().is_none_or(|(k, _)| *k != key) {
            let posed = loaded
                .parts
                .iter()
                .map(|p| {
                    p.bound
                        .posed(&loaded.rest, &body.vertices)
                        .unwrap_or_else(|| p.bound.rest.clone())
                        .iter()
                        .map(|v| v.as_vec3())
                        .collect()
                })
                .collect();
            loaded.posed = Some((key, posed));
        }
    }

    /// The look as [`LookCache::prepare`] left it, its parts' draws gathered in `parts`.
    pub(super) fn view<'a>(
        &'a self,
        parts: &'a mut Vec<AvatarPartDraw<'a>>,
    ) -> Option<AvatarLookDraw<'a>> {
        let loaded = self.loaded.as_ref()?;
        let (key, posed) = loaded.posed.as_ref()?;
        parts.extend(
            loaded
                .parts
                .iter()
                .zip(posed)
                .map(|(p, vertices)| AvatarPartDraw {
                    image: &p.image,
                    vertices,
                    triangles: &p.triangles,
                    uvs: &p.uvs,
                    cutout: p.cutout,
                }),
        );
        Some(AvatarLookDraw {
            skin: loaded
                .skin
                .as_ref()
                .map(|(image, uvs)| (image, uvs.as_ref())),
            parts,
            key: key ^ loaded.generation.wrapping_mul(0x9e37_79b9_7f4a_7c15),
        })
    }
}

/// The look of the avatar at `avatar`, ready to draw; none when it has none.
fn load(avatar: &Path, generation: u64) -> Result<Option<LoadedLook>, String> {
    let Some(look) = avatar_look::load(avatar)? else {
        return Ok(None);
    };
    let dir = avatar_look::look_file(avatar)
        .and_then(|f| f.parent().map(Path::to_owned))
        .unwrap_or_default();
    let rest = SurfaceMesh::load_obj(avatar)?;
    // Images of this avatar's look are its own: keyed by the look file and the reference.
    let place = avatar_look::look_file(avatar)
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let key = |reference: &str| hash_of(&format!("{place}|{generation}|{reference}"));
    let skin = match &look.skin {
        Some(reference) => {
            let uvs: Option<BodyUvs> = if avatar_maker::is_makehuman_body(&rest) {
                Some(Cow::Borrowed(avatar_look::body_uvs()?))
            } else {
                avatar_look::avatar_uvs(avatar)?
                    .filter(|u| u.len() == rest.triangles.len())
                    .map(Cow::Owned)
            };
            match uvs {
                Some(uvs) => {
                    let mut image = decoded(reference, &dir)?;
                    if let Some(underwear) = &look.underwear
                        && !underwear.removable
                    {
                        avatar_look::paint_underwear(&mut image, &rest.triangles, &uvs, underwear);
                    }
                    Some((graphic(image, key(reference)), uvs))
                }
                None => None,
            }
        }
        None => None,
    };
    let parts = look
        .parts
        .iter()
        .map(|p| {
            let mut image = decoded(&p.image, &dir)?;
            if let Some(tint) = p.tint {
                image = avatar_look::tinted(&image, tint);
            }
            Ok(LoadedPart {
                image: graphic(image, key(&format!("{}|{:?}", p.image, p.tint))),
                bound: BoundPart::new(&rest.vertices, p),
                triangles: p.triangles.clone(),
                uvs: p.uvs.clone(),
                cutout: p.cutout,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Some(LoadedLook {
        rest: rest.vertices,
        skin,
        parts,
        posed: None,
        generation,
    }))
}

/// The avatar library window.
#[derive(Default)]
pub(super) struct AvatarLibraryUi {
    pub open: bool,
    /// Thumbnails drawn in the background, by preset, as they are ready.
    pictures: Option<Arc<Mutex<Vec<Option<egui::ColorImage>>>>>,
    textures: Vec<Option<egui::TextureHandle>>,
    error: Option<String>,
}

/// Draw every preset's thumbnail, one after another, into `out`.
fn draw_thumbnails(out: Arc<Mutex<Vec<Option<egui::ColorImage>>>>, ctx: egui::Context) {
    let Ok(targets) = MacroTargets::bundled() else {
        return;
    };
    let Ok(body_uvs) = avatar_look::body_uvs() else {
        return;
    };
    let mut images: BTreeMap<String, DecodedImage> = BTreeMap::new();
    for (k, preset) in PRESETS.iter().enumerate() {
        let Ok(made) = targets.make(&(preset.body)()) else {
            continue;
        };
        let Ok(look) = avatar_look::make_look(&made, &preset.look) else {
            continue;
        };
        for reference in look.skin.iter().chain(look.parts.iter().map(|p| &p.image)) {
            if images.contains_key(reference) {
                continue;
            }
            let Ok(bytes) = avatar_look::image_bytes(reference, Path::new(".")) else {
                continue;
            };
            if let Ok(image) = image::load_from_memory(&bytes) {
                let image = image.to_rgba8();
                images.insert(
                    reference.clone(),
                    DecodedImage {
                        size: [image.width(), image.height()],
                        rgba: image.into_raw(),
                    },
                );
            }
        }
        let rgba = avatar_look::thumbnail(&made.surface, Some(body_uvs), &look, &images, THUMB);
        let picture =
            egui::ColorImage::from_rgba_unmultiplied([THUMB[0] as usize, THUMB[1] as usize], &rgba);
        if let Ok(mut pictures) = out.lock() {
            pictures[k] = Some(picture);
        }
        ctx.request_repaint();
    }
}

/// Axis-aligned scale of the head vertices from `before` to `after`: `avatar_shape::reshape`
/// scales the body uniformly and stretches vertically above the crotch, leaving the head's
/// deformation purely diagonal so fitted parts follow `after[anchor] + scale * (p - before[anchor])`.
fn head_scale(before: &[DVec3], after: &[DVec3], neck_y: Option<f64>) -> DVec3 {
    let cutoff = neck_y.map(|y| y + 0.02);
    let indices: Vec<usize> = before
        .iter()
        .enumerate()
        .filter(|(_, p)| cutoff.is_none_or(|y| p.y > y))
        .map(|(i, _)| i)
        .collect();
    if indices.len() < 3 {
        return DVec3::ONE;
    }
    let n = indices.len() as f64;
    let mean_before = indices.iter().map(|&i| before[i]).sum::<DVec3>() / n;
    let mean_after = indices.iter().map(|&i| after[i]).sum::<DVec3>() / n;
    let mut scale = [1.0; 3];
    for (axis, out) in scale.iter_mut().enumerate() {
        let (mut num, mut den) = (0.0, 0.0);
        for &i in &indices {
            let db = before[i][axis] - mean_before[axis];
            let da = after[i][axis] - mean_after[axis];
            num += db * da;
            den += db * db;
        }
        if den > 1e-12 {
            let s = num / den;
            if s.is_finite() && s > 0.1 {
                *out = s;
            }
        }
    }
    DVec3::from_array(scale)
}

/// Carry look parts fitted on the unreshaped MakeHuman body (`before`) onto the reshaped body
/// (`after`), preserving head scale and local surface attachment for eyes, brows, lashes and hair.
fn remap_look_parts(
    before: &[DVec3],
    after: &[DVec3],
    neck_y: Option<f64>,
    look: &mut avatar_look::Look,
) {
    if before.len() != after.len() || look.parts.is_empty() {
        return;
    }
    let scale = head_scale(before, after, neck_y);
    for part in &mut look.parts {
        let points: Vec<DVec3> = part
            .vertices
            .iter()
            .map(|v| Vec3::from_array(*v).as_dvec3())
            .collect();
        let anchors = avatar_look::nearest_body_vertices(before, &points);
        for ((dst, p), a) in part.vertices.iter_mut().zip(&points).zip(anchors) {
            let moved = after[a] + (*p - before[a]) * scale;
            *dst = moved.as_vec3().to_array();
        }
    }
}

/// Write the body and look made from `body` and `choice` in a folder of `output` named after
/// them, optionally reshaped to exact `target` measurements, with the body's joints and anchors:
/// the avatar file to offer.
pub(super) fn write_made_avatar_to_cm(
    output: &Path,
    body: &MacroBody,
    choice: &LookChoice,
    target: Option<&BodyMeasurements>,
) -> Result<PathBuf, String> {
    let mut made = MacroTargets::bundled()?.make(body)?;
    let reshaped_from = if let Some(target_m) = target {
        let before = made.surface.vertices.clone();
        let neck_y = made.joints.get("joint-neck").map(|p| p.y);
        let (surface, joints) = avatar_shape::reshape(&made.surface, &made.joints, target_m)?;
        made.surface = surface;
        made.joints = joints;
        Some((before, neck_y))
    } else {
        None
    };
    let hash = match target {
        Some(t) => hash_of(&format!("{body:?}{choice:?}{t:?}")),
        None => hash_of(&format!("{body:?}{choice:?}")),
    };
    let dir = output.join(format!("avatar-makehuman-{hash:016x}"));
    let obj = super::avatar_shape_ui::write_avatar(&dir, &made.surface, &made.joints)?;
    let look_path = dir.join("look.json");
    if choice.is_empty() {
        if look_path.exists() {
            std::fs::remove_file(&look_path).map_err(|e| e.to_string())?;
        }
    } else {
        let mut look = avatar_look::make_look(&made, choice)?;
        if let Some((before, neck_y)) = reshaped_from {
            remap_look_parts(&before, &made.surface.vertices, neck_y, &mut look);
        }
        let text = serde_json::to_string(&look).map_err(|e| e.to_string())?;
        std::fs::write(&look_path, text).map_err(|e| e.to_string())?;
    }
    Ok(obj)
}

/// Write the body and look made from `body` and `choice` in a folder of `output` named after
/// them, with the body's joints and anchors: the avatar file to offer.
pub(super) fn write_made_avatar(
    output: &Path,
    body: &MacroBody,
    choice: &LookChoice,
) -> Result<PathBuf, String> {
    write_made_avatar_to_cm(output, body, choice, None)
}

impl Atelier {
    pub(super) fn avatar_library_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.avatar_library.open {
            return;
        }
        let tr = |text: &'static str| i18n::tr(ui_lang, text);
        let state = &mut self.authoring.avatar_library;
        let pictures = state
            .pictures
            .get_or_insert_with(|| {
                let out = Arc::new(Mutex::new(vec![None; PRESETS.len()]));
                let (into, ctx) = (out.clone(), ctx.clone());
                std::thread::spawn(move || draw_thumbnails(into, ctx));
                out
            })
            .clone();
        state.textures.resize(PRESETS.len(), None);
        if let Ok(mut pictures) = pictures.lock() {
            for (k, picture) in pictures.iter_mut().enumerate() {
                if let Some(picture) = picture.take() {
                    state.textures[k] = Some(ctx.load_texture(
                        format!("avatar.library.{k}"),
                        picture,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        let mut open = true;
        let mut chosen = None;
        let mut customise = None;
        egui::Window::new(tr("Avatar library"))
            .open(&mut open)
            .default_width(640.)
            .show(ctx, |ui| {
                ui.small(tr(
                    "Ready-made avatars with skin, eyes and hair. Use one as it is, or open it in Create avatar to change it.",
                ));
                egui::ScrollArea::vertical().max_height(560.).show(ui, |ui| {
                    egui::Grid::new("avatar.library")
                        .spacing([10., 10.])
                        .show(ui, |ui| {
                            for (k, preset) in PRESETS.iter().enumerate() {
                                ui.vertical(|ui| {
                                    let size = egui::vec2(THUMB[0] as f32, THUMB[1] as f32) / 2.;
                                    match &state.textures[k] {
                                        Some(texture) => {
                                            let image = egui::Image::new((texture.id(), size))
                                                .sense(egui::Sense::click());
                                            if ui
                                                .add(image)
                                                .on_hover_text(tr("Use this avatar"))
                                                .clicked()
                                            {
                                                chosen = Some(k);
                                            }
                                        }
                                        None => {
                                            ui.allocate_ui(size, |ui| {
                                                ui.centered_and_justified(|ui| ui.spinner());
                                            });
                                        }
                                    }
                                    ui.label(tr(preset.name));
                                    ui.horizontal(|ui| {
                                        let use_button = ui.small_button(tr("Use"));
                                        super::demo::mark(ctx, format_args!("library.use.{k}"), use_button.rect);
                                        if use_button.clicked() {
                                            chosen = Some(k);
                                        }
                                        if ui
                                            .small_button(tr("Customise…"))
                                            .on_hover_text(tr("Open it in Create avatar"))
                                            .clicked()
                                        {
                                            customise = Some(k);
                                        }
                                    });
                                });
                                if k % 4 == 3 {
                                    ui.end_row();
                                }
                            }
                        });
                });
                if let Some(e) = &state.error {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
                ui.small(tr(
                    "Bodies, skins, eyes and hair: MakeHuman (CC0). Settings by age: Anny, NAVER LABS Europe (Apache 2.0).",
                ));
            });
        self.authoring.avatar_library.open &= open;
        if let Some(k) = customise {
            let preset = &PRESETS[k];
            self.authoring
                .avatar_maker
                .set((preset.body)(), preset.look);
            self.authoring.avatar_maker.open = true;
        }
        if let Some(k) = chosen {
            let preset = &PRESETS[k];
            match write_made_avatar(&self.output, &(preset.body)(), &preset.look) {
                Ok(obj) => {
                    self.authoring.avatar_library.error = None;
                    // The choice is made: the library gives way to the confirmation.
                    self.authoring.avatar_library.open = false;
                    self.offer_avatar(&obj);
                    self.status = i18n::tr(
                        self.prefs.language,
                        "Avatar from the library · confirm to replace the current one",
                    )
                    .into();
                }
                Err(e) => self.authoring.avatar_library.error = Some(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_skin_rgba(skin_name: &str) -> Vec<u8> {
        let reference = format!("builtin:skins/{skin_name}.jpg");
        let image = decoded(&reference, Path::new(".")).expect("decode bundled skin");
        graphic(image, 0).rgba
    }

    #[test]
    fn look_cache_loads_clean_adult_skin_and_keeps_child_modesty_coverage() {
        let dir = tempfile::tempdir().expect("tempdir");

        // Adult female and male presets load clean un-painted natural skin.
        for preset in [&PRESETS[0], &PRESETS[5]] {
            let body = (preset.body)();
            assert!(body.age_years >= avatar_look::ADULT_AGE);
            let obj =
                write_made_avatar(dir.path(), &body, &preset.look).expect("write adult avatar");
            let mesh = SurfaceMesh::load_obj(&obj).expect("load adult mesh");

            let mut cache = LookCache::default();
            cache.prepare(&obj, &mesh);
            let loaded_rgba = {
                let mut parts = Vec::new();
                let view = cache.view(&mut parts).expect("adult look ready");
                view.skin.expect("adult skin").0.rgba.clone()
            };
            let skin_name = preset.look.skin.expect("adult preset skin");
            assert_eq!(
                loaded_rgba,
                raw_skin_rgba(skin_name),
                "adult preset {} must load clean un-painted skin",
                preset.name
            );
        }

        // Legacy saved adult `.look.json` with `removable: true` also renders clean bare skin.
        let legacy_dir = tempfile::tempdir().expect("legacy tempdir");
        let adult_body = (PRESETS[5].body)();
        let legacy_obj = write_made_avatar(legacy_dir.path(), &adult_body, &PRESETS[5].look)
            .expect("write legacy adult avatar");
        let legacy_mesh = SurfaceMesh::load_obj(&legacy_obj).expect("load legacy adult mesh");
        let look_path = avatar_look::look_file(&legacy_obj).expect("legacy look file");
        let mut legacy_look = avatar_look::load(&legacy_obj)
            .expect("read legacy look")
            .expect("legacy look present");
        legacy_look.underwear = Some(avatar_look::Underwear {
            colour: avatar_look::UNDERWEAR_COLOUR,
            coverage: avatar_look::underwear_coverage(&legacy_mesh, false),
            removable: true,
        });
        std::fs::write(
            &look_path,
            serde_json::to_string(&legacy_look).expect("serialize legacy look"),
        )
        .expect("write legacy look");
        let mut legacy_cache = LookCache::default();
        legacy_cache.prepare(&legacy_obj, &legacy_mesh);
        let legacy_rgba = {
            let mut parts = Vec::new();
            let view = legacy_cache.view(&mut parts).expect("legacy look ready");
            view.skin.expect("legacy adult skin").0.rgba.clone()
        };
        assert_eq!(
            legacy_rgba,
            raw_skin_rgba(PRESETS[5].look.skin.expect("male skin")),
            "legacy adult look with removable underwear must skip painting"
        );

        // Child age-8 presets (`Girl · 8` and `Boy · 8`) keep painted torso modesty coverage.
        for preset in [&PRESETS[10], &PRESETS[11]] {
            let body = (preset.body)();
            assert!(body.age_years < avatar_look::ADULT_AGE);
            let obj =
                write_made_avatar(dir.path(), &body, &preset.look).expect("write child avatar");
            let mesh = SurfaceMesh::load_obj(&obj).expect("load child mesh");
            let saved_look = avatar_look::load(&obj)
                .expect("read child look")
                .expect("child look present");
            let underwear = saved_look
                .underwear
                .as_ref()
                .expect("child preset must keep modesty underwear");
            assert!(!underwear.removable);

            let mut child_cache = LookCache::default();
            child_cache.prepare(&obj, &mesh);
            let child_rgba = {
                let mut parts = Vec::new();
                let view = child_cache.view(&mut parts).expect("child look ready");
                view.skin.expect("child skin").0.rgba.clone()
            };
            let skin_name = preset.look.skin.expect("child preset skin");
            assert_ne!(
                child_rgba,
                raw_skin_rgba(skin_name),
                "child preset {} must keep painted torso modesty coverage",
                preset.name
            );
        }
    }
}
