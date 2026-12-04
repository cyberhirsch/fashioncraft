//! glTF 2.0 export of the garment, optionally with the avatar and a recorded take.
//!
//! Independently implemented from the Khronos glTF 2.0.1 specification:
//! https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html
//!
//! The garment is one mesh with a primitive per fabric. Each fabric becomes a metallic-
//! roughness material with its colour, roughness and metalness, double-sided like cloth, and its
//! image texture (embedded) when it has one, with its maps where glTF has a place for them:
//! the normal map (made OpenGL-handed), roughness and metalness packed into one image, ambient
//! occlusion, and opacity in the colour image's alpha (cut out at one half). glTF has no
//! displacement, so a displacement map is left out. Texture coordinates then count image
//! repeats along the grain, otherwise they are the pattern's warp and weft in metres. A second
//! set of texture coordinates (`TEXCOORD_1`) holds the garment's UV layout, every piece's island
//! in the unit square (see [`crate::garment::uv_layout`]), for baking and texture painting
//! elsewhere. Triangles are wound so
//! the fabric's front face (opposite the solver's winding normal, or along it on a flipped
//! piece) is glTF's front face, as the editor draws it. Vertices stay split along seams, each
//! piece keeping its own texture coordinates. Units are metres, Y up. With
//! [`MeshOptions::retopology`] each piece is remeshed as quads along its grain first (see
//! [`crate::retopology`]) and every quad is written as two triangles, glTF having none.
//!
//! For game engines ([`MeshOptions::weld`], [`MeshOptions::lods`], [`MeshOptions::skin`]): a
//! welded mesh keeps a vertex per piece along a seam (texture coordinates differ) at one shared
//! position; each level of detail is a mesh and node of its own (`garment_LOD1`, …), named by
//! the full mesh's node through the `MSFT_lod` extension; a skinned mesh is stored in the
//! avatar's rest pose with `JOINTS_0` and `WEIGHTS_0` (four bones a vertex), the rig's bones as
//! joint nodes at rest with their inverse bind matrices, and the pose the garment was draped in
//! as a one-key animation named `pose` (see [`crate::export_mesh::skin`]).
//!
//! A take becomes morph targets, one per frame after the first, and an animation of the
//! mesh's weights with one key per frame: blending linearly between neighbouring targets is
//! exactly the linear interpolation of the cloth between frames. The avatar, when included,
//! moves the same way.
use crate::{
    avatar::SurfaceMesh,
    avatar_animation::Take,
    export_mesh::MeshOptions,
    garment::appearance::MapSlot,
    garment::{CompiledGarment, GarmentTemplate},
    model::State,
};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const UNSIGNED_SHORT: u32 = 5123;

/// What to write.
pub struct GltfScene<'a> {
    pub template: &'a GarmentTemplate,
    pub garment: &'a CompiledGarment,
    /// The cloth as it is shown; with a take, its first frame is used instead.
    pub state: &'a State,
    /// Image files of fabric textures, by asset ID.
    pub images: &'a [(String, PathBuf)],
    /// The avatar (and scene objects) as one surface.
    pub avatar: Option<&'a SurfaceMesh>,
    /// A recorded take of the cloth, and the avatar's vertices at each of its frames.
    pub take: Option<(&'a Take, Option<Vec<Vec<DVec3>>>)>,
}

/// Binary payload and the JSON that indexes it.
struct Builder {
    json: Value,
    bin: Vec<u8>,
}

impl Builder {
    fn new() -> Self {
        Self {
            json: json!({
                "asset": {"version": "2.0", "generator": "FashionCraft"},
                "scene": 0,
                "scenes": [{"nodes": []}],
                "nodes": [],
                "meshes": [],
                "materials": [],
                "accessors": [],
                "bufferViews": [],
                "buffers": [],
            }),
            bin: Vec::new(),
        }
    }

    fn push(&mut self, key: &str, value: Value) -> usize {
        let list = self.json[key].as_array_mut().unwrap();
        list.push(value);
        list.len() - 1
    }

    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut view = json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.push("bufferViews", view)
    }

    /// Float vectors of `width` components; positions get the bounds the format requires.
    fn floats(&mut self, data: &[f32], width: usize, bounds: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        let kind = ["SCALAR", "VEC2", "VEC3", "VEC4"][width - 1];
        let mut accessor = json!({
            "bufferView": view, "componentType": FLOAT, "count": data.len() / width, "type": kind,
        });
        if bounds {
            let mut lo = vec![f32::INFINITY; width];
            let mut hi = vec![f32::NEG_INFINITY; width];
            for chunk in data.chunks(width) {
                for (k, v) in chunk.iter().enumerate() {
                    lo[k] = lo[k].min(*v);
                    hi[k] = hi[k].max(*v);
                }
            }
            accessor["min"] = json!(lo);
            accessor["max"] = json!(hi);
        }
        self.push("accessors", accessor)
    }

    /// Animation inputs and outputs: scalars, not vertex data.
    fn scalars(&mut self, data: &[f32], bounds: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, None);
        let mut accessor = json!({
            "bufferView": view, "componentType": FLOAT, "count": data.len(), "type": "SCALAR",
        });
        if bounds {
            let lo = data.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = data.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            accessor["min"] = json!([lo]);
            accessor["max"] = json!([hi]);
        }
        self.push("accessors", accessor)
    }

    fn indices(&mut self, data: &[u32]) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": UNSIGNED_INT, "count": data.len(), "type": "SCALAR"}),
        )
    }

    /// Each vertex's joints (unsigned shorts) and weights (floats), four of each: the
    /// `JOINTS_0` and `WEIGHTS_0` accessors.
    fn influences(
        &mut self,
        weights: &[[(usize, f64); crate::export_mesh::skin::INFLUENCES]],
    ) -> (usize, usize) {
        let joints: Vec<u8> = weights
            .iter()
            .flatten()
            .flat_map(|(bone, share)| {
                // A place without weight names joint 0, as the format asks.
                let joint = if *share > 0. { *bone as u16 } else { 0 };
                joint.to_le_bytes()
            })
            .collect();
        let view = self.view(&joints, Some(ARRAY_BUFFER));
        let joints = self.push(
            "accessors",
            json!({"bufferView": view, "componentType": UNSIGNED_SHORT, "count": weights.len(), "type": "VEC4"}),
        );
        let shares: Vec<f32> = weights
            .iter()
            .flat_map(|w| {
                // Rounded to f32, the four must still sum to one: the largest takes the rest.
                let mut shares = w.map(|(_, share)| share as f32);
                shares[0] = 1. - shares[1..].iter().sum::<f32>();
                shares
            })
            .collect();
        (joints, self.floats(&shares, 4, false))
    }

    /// Morph targets, one per frame after the first, displacing the base positions.
    fn targets(&mut self, base: &[DVec3], frames: &[Vec<DVec3>]) -> Vec<Value> {
        frames
            .iter()
            .skip(1)
            .map(|frame| {
                let delta: Vec<f32> = frame
                    .iter()
                    .zip(base)
                    .flat_map(|(p, b)| (*p - *b).as_vec3().to_array())
                    .collect();
                json!({"POSITION": self.floats(&delta, 3, true)})
            })
            .collect()
    }
}

/// Each vertex's texture coordinates: image repeats along the grain on a textured fabric,
/// otherwise the pattern's warp and weft in metres.
pub fn texture_coordinates(template: &GarmentTemplate, garment: &CompiledGarment) -> Vec<DVec2> {
    let appearances = crate::garment::appearance::bind(template, garment);
    let mut uv = vec![DVec2::ZERO; garment.mesh.uv.len()];
    for panel in &garment.panels {
        let material = &garment.materials[panel.material];
        let (sin, cos) = material.grain_degrees.to_radians().sin_cos();
        let texture = appearances[panel.material]
            .as_ref()
            .and_then(|a| a.texture.as_ref());
        // The image sits where the piece's texture position puts it.
        let offset = template
            .texture_offsets
            .get(&panel.id)
            .copied()
            .unwrap_or_default();
        for i in panel.vertices.clone() {
            let p = garment.mesh.uv[i];
            let warp_weft = DVec2::new(p.x * cos + p.y * sin, -p.x * sin + p.y * cos);
            uv[i] = texture.map_or(warp_weft, |t| {
                let q = p - offset;
                t.image_uv(DVec2::new(q.x * cos + q.y * sin, -q.x * sin + q.y * cos))
            });
        }
    }
    uv
}

/// The garment's triangles wound counter-clockwise seen from the fabric's front face, which
/// is opposite the solver's winding normal except on flipped pieces.
pub fn front_triangles(template: &GarmentTemplate, garment: &CompiledGarment) -> Vec<[usize; 3]> {
    let mut flipped = vec![false; garment.mesh.triangles.len()];
    for panel in &garment.panels {
        if template.flipped_panels.contains(&panel.id) {
            flipped[panel.triangles.clone()].fill(true);
        }
    }
    garment
        .mesh
        .triangles
        .iter()
        .zip(&flipped)
        .map(|(t, &flip)| {
            let [a, b, c] = t.vertices;
            if flip { [a, b, c] } else { [a, c, b] }
        })
        .collect()
}

/// Outward vertex normals: area weighted, from triangles wound outwards.
fn normals(points: &[DVec3], triangles: &[[u32; 3]]) -> Vec<f32> {
    let mut n = vec![DVec3::ZERO; points.len()];
    for t in triangles {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let face = (b - a).cross(c - a);
        for i in t {
            n[*i as usize] += face;
        }
    }
    n.iter()
        .flat_map(|v| v.normalize_or(DVec3::Y).as_vec3().to_array())
        .collect()
}

/// The texture index of `file` (an asset's image, as it is or converted), embedding it the
/// first time it is asked for.
fn embed(
    b: &mut Builder,
    index: &mut Vec<(String, usize)>,
    asset: &str,
    file: crate::texture_maps::TextureFile,
) -> Result<usize, String> {
    let key = file.name("", asset);
    if let Some((_, k)) = index.iter().find(|(id, _)| *id == key) {
        return Ok(*k);
    }
    let bytes = file.bytes()?;
    let view = b.view(&bytes, None);
    if b.json.get("samplers").is_none() {
        b.json["samplers"] = json!([{"wrapS": 10497, "wrapT": 10497}]);
        b.json["textures"] = json!([]);
        b.json["images"] = json!([]);
    }
    let mime = if file.extension() == "png" {
        "image/png"
    } else {
        "image/jpeg"
    };
    let image = b.push(
        "images",
        json!({"bufferView": view, "mimeType": mime, "name": key.trim_start_matches('_')}),
    );
    let k = b.push("textures", json!({"sampler": 0, "source": image}));
    index.push((key, k));
    Ok(k)
}

/// A fabric's metallic-roughness material, with its texture images embedded.
fn fabric_material(
    b: &mut Builder,
    image_index: &mut Vec<(String, usize)>,
    scene: &GltfScene,
    appearance: Option<&crate::garment::appearance::FabricAppearance>,
    name: String,
) -> Result<usize, String> {
    let color = appearance.map_or([0.91, 0.92, 0.94], |a| a.linear_color());
    let metalness = appearance.map_or(0., |a| a.metalness);
    let mut pbr = json!({
        "baseColorFactor": [color[0], color[1], color[2], 1.0],
        "metallicFactor": metalness,
        "roughnessFactor": appearance.map_or(0.8, |a| a.roughness),
    });
    let mut material = json!({
        "name": name,
        "doubleSided": true,
    });
    if let Some((appearance, texture)) = appearance.and_then(|a| Some((a, a.texture.as_ref()?))) {
        use crate::texture_maps as maps;
        // The colour image, with the opacity map in its alpha when there is one: glTF
        // cuts the cloth away where that alpha is under one half.
        let (color, key) = match maps::color_with_opacity(texture, scene.images)? {
            Some(file) => {
                material["alphaMode"] = json!("MASK");
                material["alphaCutoff"] = json!(0.5);
                let opacity = texture.opacity_asset_id.as_deref().unwrap_or_default();
                (file, format!("{}+{opacity}", texture.asset_id))
            }
            None => (
                maps::plain(maps::source(scene.images, &texture.asset_id)?, true)?,
                texture.asset_id.clone(),
            ),
        };
        pbr["baseColorTexture"] = json!({"index": embed(b, image_index, &key, color)?});
        if let Some(file) = maps::gltf_metallic_roughness(appearance, scene.images)? {
            // Packed from both maps, or a map and the fabric's single value.
            let key = format!(
                "{}+{}",
                texture
                    .roughness_asset_id
                    .clone()
                    .unwrap_or_else(|| format!("{:.3}", appearance.roughness)),
                texture
                    .metalness_asset_id
                    .clone()
                    .unwrap_or_else(|| format!("{:.3}", appearance.metalness)),
            );
            pbr["metallicRoughnessTexture"] = json!({"index": embed(b, image_index, &key, file)?});
            pbr["metallicFactor"] = json!(1.0);
            pbr["roughnessFactor"] = json!(1.0);
        }
        if let Some(file) = maps::opengl_normal(texture, scene.images, true)? {
            let asset = texture.normal_asset_id.as_deref().unwrap_or_default();
            material["normalTexture"] = json!({"index": embed(b, image_index, asset, file)?});
        }
        if let Some(file) = maps::grey(texture, MapSlot::Occlusion, scene.images, true)? {
            let asset = texture.occlusion_asset_id.as_deref().unwrap_or_default();
            material["occlusionTexture"] = json!({"index": embed(b, image_index, asset, file)?});
        }
    }
    material["pbrMetallicRoughness"] = pbr;
    Ok(b.push("materials", material))
}

/// The skeleton as joint nodes at rest, a skin with their inverse bind matrices, and a
/// one-key animation `pose` that turns the joints into the pose the garment was draped in.
/// Returns the skin's index.
fn skeleton_skin(b: &mut Builder, skeleton: &crate::export_mesh::skin::Skeleton) -> usize {
    let bones = &skeleton.rig.bones;
    let first = b.json["nodes"].as_array().unwrap().len();
    for bone in bones {
        let from = bone.parent.map_or(DVec3::ZERO, |p| bones[p].head);
        b.push(
            "nodes",
            json!({"name": bone.name, "translation": (bone.head - from).as_vec3().to_array()}),
        );
    }
    for (k, bone) in bones.iter().enumerate() {
        match bone.parent {
            Some(p) => {
                let parent = &mut b.json["nodes"][first + p];
                if parent.get("children").is_none() {
                    parent["children"] = json!([]);
                }
                parent["children"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(first + k));
            }
            None => b.json["scenes"][0]["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!(first + k)),
        }
    }
    // A joint's bind frame is a translation to its head: its inverse, column by column.
    let inverse: Vec<f32> = bones
        .iter()
        .flat_map(|bone| {
            let h = bone.head.as_vec3();
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -h.x, -h.y, -h.z, 1.,
            ]
        })
        .collect();
    let bytes: Vec<u8> = inverse.iter().flat_map(|v| v.to_le_bytes()).collect();
    let view = b.view(&bytes, None);
    let matrices = b.push(
        "accessors",
        json!({"bufferView": view, "componentType": FLOAT, "count": bones.len(), "type": "MAT4"}),
    );
    let joints: Vec<usize> = (0..bones.len()).map(|k| first + k).collect();
    if b.json.get("skins").is_none() {
        b.json["skins"] = json!([]);
    }
    let skin = b.push(
        "skins",
        json!({"name": "avatar rig", "joints": joints, "inverseBindMatrices": matrices}),
    );
    let rotations = skeleton.local_rotations();
    let input = b.scalars(&[0.], true);
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for (k, q) in rotations.iter().enumerate() {
        if q.angle_between(glam::DQuat::IDENTITY) < 1e-9 {
            continue;
        }
        let q = q.as_quat();
        let bytes: Vec<u8> = [q.x, q.y, q.z, q.w]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = b.view(&bytes, None);
        let output = b.push(
            "accessors",
            json!({"bufferView": view, "componentType": FLOAT, "count": 1, "type": "VEC4"}),
        );
        samplers.push(json!({"input": input, "output": output, "interpolation": "STEP"}));
        channels.push(
            json!({"sampler": samplers.len() - 1, "target": {"node": first + k, "path": "rotation"}}),
        );
    }
    if !channels.is_empty() {
        b.json["animations"] =
            json!([{"name": "pose", "samplers": samplers, "channels": channels}]);
    }
    skin
}

fn build(scene: &GltfScene, options: &MeshOptions) -> Result<Builder, String> {
    let garment = scene.garment;
    let n = garment.mesh.uv.len();
    if scene.state.x.len() != n {
        return Err("The cloth does not match the garment".into());
    }
    let take = scene
        .take
        .as_ref()
        .map(|(take, bodies)| (*take, bodies.as_ref()));
    if let Some((take, bodies)) = take {
        if take.frames.is_empty() || take.frames[0].len() != n {
            return Err("The take was recorded on another mesh".into());
        }
        if let (Some(bodies), Some(avatar)) = (bodies, scene.avatar)
            && (bodies.len() != take.frames.len()
                || bodies.iter().any(|b| b.len() != avatar.vertices.len()))
        {
            return Err("The avatar's frames do not match the take".into());
        }
    }
    let cloth_frames: Option<Vec<Vec<DVec3>>> =
        take.map(|(t, _)| (0..t.frames.len()).map(|k| t.positions(k)).collect());
    let base: Vec<DVec3> = cloth_frames
        .as_ref()
        .map_or_else(|| scene.state.x.clone(), |f| f[0].clone());
    let appearances = crate::garment::appearance::bind(scene.template, garment);
    // Fabric of each material slot, from the pieces that use it.
    let mut fabric_of = vec![None; garment.materials.len()];
    for panel in &garment.panels {
        if let Some(source) = scene.template.panels.iter().find(|p| p.id == panel.id) {
            fabric_of[panel.material] = Some(source.fabric.clone());
        }
    }
    let mut b = Builder::new();
    // The exported surfaces: the simulation mesh, each piece remeshed as quads (written as two
    // triangles each, glTF having no quads) or the welded mesh, and its levels of detail.
    let front = front_triangles(scene.template, garment);
    let levels = crate::export_mesh::levels(garment, &front, options, &base)?;
    let surface = &levels[0];
    let skinned = match options.skin {
        Some(_) if take.is_some() => {
            return Err("A skinned export holds the drape as it is shown, not a take".into());
        }
        Some(skeleton) => Some((
            skeleton,
            crate::export_mesh::skin::bind(skeleton, garment, surface, &base)?,
        )),
        None => None,
    };
    let drape = surface.positions(&base);
    // A skinned mesh is stored in the skeleton's rest pose.
    let written = skinned.as_ref().map_or(&drape, |(_, skin)| &skin.rest);
    let uv = surface.sample(&texture_coordinates(scene.template, garment));
    let layout_uv = surface.sample(&crate::garment::uv_layout::coordinates(
        scene.template,
        garment,
    ));
    let cloth_frames: Option<Vec<Vec<DVec3>>> =
        cloth_frames.map(|frames| frames.iter().map(|f| surface.positions(f)).collect());
    // Embedded images and their textures, by asset and conversion.
    let mut image_index: Vec<(String, usize)> = Vec::new();
    // Each fabric's material, made by the first level that uses it and shared by the others.
    let mut material_of: Vec<Option<usize>> = vec![None; fabric_of.len()];
    let mut level_nodes: Vec<(usize, usize)> = vec![];
    for (k, level) in levels.iter().enumerate() {
        // The vertices this level uses, in order, and their place among them.
        let used: Vec<usize> = level
            .pieces
            .iter()
            .flat_map(|p| p.vertices.iter().copied())
            .collect();
        let mut place = vec![u32::MAX; surface.points.len()];
        for (at, v) in used.iter().enumerate() {
            place[*v] = at as u32;
        }
        let piece_triangles: Vec<Vec<[u32; 3]>> = level
            .pieces
            .iter()
            .map(|p| {
                p.triangles()
                    .into_iter()
                    .map(|t| t.map(|i| place[i]))
                    .collect()
            })
            .collect();
        let triangles: Vec<[u32; 3]> = piece_triangles.concat();
        let points: Vec<DVec3> = used.iter().map(|v| written[*v]).collect();
        let positions: Vec<f32> = points.iter().flat_map(|p| p.as_vec3().to_array()).collect();
        let position = b.floats(&positions, 3, true);
        let normal = b.floats(&normals(&points, &triangles), 3, false);
        let texcoords: Vec<f32> = used
            .iter()
            .flat_map(|v| uv[*v].as_vec2().to_array())
            .collect();
        let texcoord = b.floats(&texcoords, 2, false);
        let layouts: Vec<f32> = used
            .iter()
            .flat_map(|v| layout_uv[*v].as_vec2().to_array())
            .collect();
        let layout = b.floats(&layouts, 2, false);
        let targets = cloth_frames
            .as_ref()
            .map(|frames| {
                let frames: Vec<Vec<DVec3>> = frames
                    .iter()
                    .map(|f| used.iter().map(|v| f[*v]).collect())
                    .collect();
                b.targets(&points, &frames)
            })
            .unwrap_or_default();
        let mut attributes = json!({
            "POSITION": position, "NORMAL": normal, "TEXCOORD_0": texcoord,
            "TEXCOORD_1": layout,
        });
        if let Some((_, skin)) = &skinned {
            let weights: Vec<_> = used.iter().map(|v| skin.weights[*v]).collect();
            let (joints, shares) = b.influences(&weights);
            attributes["JOINTS_0"] = json!(joints);
            attributes["WEIGHTS_0"] = json!(shares);
        }
        let mut primitives = Vec::new();
        for (slot, fabric) in fabric_of.iter().enumerate() {
            let indices: Vec<u32> = garment
                .panels
                .iter()
                .zip(&piece_triangles)
                .filter(|(p, _)| p.material == slot)
                .flat_map(|(_, t)| t.concat())
                .collect();
            if indices.is_empty() {
                continue;
            }
            let material = match material_of[slot] {
                Some(material) => material,
                None => {
                    let material = fabric_material(
                        &mut b,
                        &mut image_index,
                        scene,
                        appearances[slot].as_ref(),
                        fabric.clone().unwrap_or_else(|| format!("fabric {slot}")),
                    )?;
                    material_of[slot] = Some(material);
                    material
                }
            };
            let indices = b.indices(&indices);
            let mut primitive = json!({
                "attributes": attributes.clone(),
                "indices": indices,
                "material": material,
                "mode": 4,
            });
            if !targets.is_empty() {
                primitive["targets"] = json!(targets);
            }
            primitives.push(primitive);
        }
        let name = if k == 0 {
            "garment".to_string()
        } else {
            format!("garment_LOD{k}")
        };
        let mut garment_mesh = json!({"name": name, "primitives": primitives});
        if !targets.is_empty() {
            garment_mesh["weights"] = json!(vec![0.0; targets.len()]);
        }
        let mesh = b.push("meshes", garment_mesh);
        let node = b.push("nodes", json!({"name": name, "mesh": mesh}));
        level_nodes.push((node, targets.len()));
    }
    let node = level_nodes[0].0;
    b.json["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(node));
    if level_nodes.len() > 1 {
        // Lower levels hang off the full one through MSFT_lod; a reader that does not know
        // the extension shows the full mesh alone.
        let ids: Vec<usize> = level_nodes[1..].iter().map(|(n, _)| *n).collect();
        b.json["nodes"][node]["extensions"] = json!({"MSFT_lod": {"ids": ids}});
        b.json["extensionsUsed"] = json!(["MSFT_lod"]);
    }
    let mut animated = level_nodes.clone();
    let mut skinned_nodes: Vec<usize> = if skinned.is_some() {
        level_nodes.iter().map(|(n, _)| *n).collect()
    } else {
        vec![]
    };
    if let Some(avatar) = scene.avatar {
        let frames = take.and_then(|(_, bodies)| bodies);
        // Skinned, the avatar is its rest shape on the same skeleton; otherwise as given.
        let body = skinned
            .as_ref()
            .map_or(avatar, |(skeleton, _)| &skeleton.rest);
        let base: Vec<DVec3> = frames.map_or_else(|| body.vertices.clone(), |f| f[0].clone());
        let triangles: Vec<[u32; 3]> = body.triangles.iter().map(|t| t.map(|i| i as u32)).collect();
        let positions: Vec<f32> = base.iter().flat_map(|p| p.as_vec3().to_array()).collect();
        let position = b.floats(&positions, 3, true);
        let normal = b.floats(&normals(&base, &triangles), 3, false);
        let targets = frames.map(|f| b.targets(&base, f)).unwrap_or_default();
        let material = b.push(
            "materials",
            json!({
                "name": "avatar",
                "pbrMetallicRoughness": {"baseColorFactor": [0.45, 0.45, 0.47, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.7},
            }),
        );
        let indices = b.indices(&triangles.concat());
        let mut primitive = json!({
            "attributes": {"POSITION": position, "NORMAL": normal},
            "indices": indices, "material": material, "mode": 4,
        });
        if let Some((skeleton, _)) = &skinned {
            let (joints, shares) = b.influences(&skeleton.avatar_weights());
            primitive["attributes"]["JOINTS_0"] = json!(joints);
            primitive["attributes"]["WEIGHTS_0"] = json!(shares);
        }
        let mut mesh = json!({"name": "avatar"});
        if !targets.is_empty() {
            primitive["targets"] = json!(targets);
            mesh["weights"] = json!(vec![0.0; targets.len()]);
        }
        mesh["primitives"] = json!([primitive]);
        let mesh = b.push("meshes", mesh);
        let node = b.push("nodes", json!({"name": "avatar", "mesh": mesh}));
        b.json["scenes"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!(node));
        if frames.is_some() {
            animated.push((node, targets.len()));
        }
        if skinned.is_some() {
            skinned_nodes.push(node);
        }
    }
    if let Some((skeleton, _)) = &skinned {
        let skin = skeleton_skin(&mut b, skeleton);
        for node in skinned_nodes {
            b.json["nodes"][node]["skin"] = json!(skin);
        }
    }
    if let Some((take, _)) = take
        && take.frames.len() > 1
    {
        let frames = take.frames.len();
        let times: Vec<f32> = (0..frames).map(|k| (k as f64 / take.fps) as f32).collect();
        let input = b.scalars(&times, true);
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (node, count) in animated {
            if count == 0 {
                continue;
            }
            // Frame k shows target k - 1 fully; frame 0 shows none.
            let mut weights = vec![0f32; frames * count];
            for k in 1..frames {
                weights[k * count + k - 1] = 1.;
            }
            let output = b.scalars(&weights, false);
            samplers.push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
            channels.push(
                json!({"sampler": samplers.len() - 1, "target": {"node": node, "path": "weights"}}),
            );
        }
        b.json["animations"] =
            json!([{"name": "take", "samplers": samplers, "channels": channels}]);
    }
    Ok(b)
}

/// The scene as a single binary GLB file.
pub fn glb(scene: &GltfScene) -> Result<Vec<u8>, String> {
    glb_with(scene, &MeshOptions::default())
}

/// [`glb`] with the mesh made as `options` ask.
pub fn glb_with(scene: &GltfScene, options: &MeshOptions) -> Result<Vec<u8>, String> {
    let mut b = build(scene, options)?;
    while !b.bin.len().is_multiple_of(4) {
        b.bin.push(0);
    }
    b.json["buffers"] = json!([{"byteLength": b.bin.len()}]);
    let mut text = serde_json::to_vec(&b.json).map_err(|e| e.to_string())?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + b.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&b.bin);
    Ok(out)
}

/// The scene as glTF JSON referring to a binary buffer file named `bin_name`, and that
/// buffer's bytes.
pub fn gltf(scene: &GltfScene, bin_name: &str) -> Result<(String, Vec<u8>), String> {
    gltf_with(scene, &MeshOptions::default(), bin_name)
}

/// [`gltf`] with the mesh made as `options` ask.
pub fn gltf_with(
    scene: &GltfScene,
    options: &MeshOptions,
    bin_name: &str,
) -> Result<(String, Vec<u8>), String> {
    let mut b = build(scene, options)?;
    b.json["buffers"] = json!([{"byteLength": b.bin.len(), "uri": bin_name}]);
    let text = serde_json::to_string_pretty(&b.json).map_err(|e| e.to_string())?;
    Ok((text, b.bin))
}

/// Write the scene to `path`: GLB unless the extension is `.gltf`, in which case the buffer
/// goes next to it with the same name and `.bin`.
pub fn write(scene: &GltfScene, path: &Path) -> Result<(), String> {
    write_with(scene, &MeshOptions::default(), path)
}

/// [`write`] with the mesh made as `options` ask.
pub fn write_with(scene: &GltfScene, options: &MeshOptions, path: &Path) -> Result<(), String> {
    let gltf_json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gltf"));
    if gltf_json {
        let bin = path.with_extension("bin");
        let name = bin
            .file_name()
            .ok_or("The file needs a name")?
            .to_string_lossy()
            .into_owned();
        let (text, bytes) = gltf_with(scene, options, &name)?;
        std::fs::write(&bin, bytes).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    } else {
        std::fs::write(path, glb_with(scene, options)?).map_err(|e| e.to_string())
    }
}
