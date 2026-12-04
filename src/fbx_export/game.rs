//! FBX for game engines: the garment as one mesh per level of detail, welded along its seams,
//! and skinned to the avatar's rig.
//!
//! Each level is one mesh whose control points are shared along welded seams, while texture
//! coordinates stay per piece (indexed per polygon corner), and whose polygons name their
//! fabric's material. Several levels hang under a `LodGroup` node as `garment_LOD0`,
//! `garment_LOD1`, …, the arrangement engines import as levels of detail. With a skeleton, the
//! avatar's bones are `LimbNode` models placed at rest, every mesh is stored in the rest pose
//! with a `Skin` deformer whose clusters carry each bone's control points, weights and bind
//! matrices, and a `BindPose` lists them. Cluster matrices are written as Blender's exporter
//! and importer read them: `TransformLink` is the bone at bind, `Transform` the mesh in the
//! bone's frame.
use super::*;
use crate::export_mesh::{
    self,
    skin::{self, INFLUENCES, Skeleton},
};

/// A translation as FBX stores a matrix: sixteen numbers, the offset in the last four.
fn translation(t: DVec3) -> Vec<f64> {
    vec![
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t.x, t.y, t.z, 1.,
    ]
}

/// A model node of `kind` (`Mesh`, `LimbNode`, `LodGroup`) at `at` (centimetres) from its
/// parent.
fn placed_model(id: i64, name: &str, kind: &str, at: DVec3) -> Node {
    with(
        "Model",
        vec![Prop::I64(id), object_name(name, "Model"), s(kind)],
        vec![
            node("Version", vec![Prop::I32(232)]),
            properties(vec![
                p(
                    "Lcl Translation",
                    "Lcl Translation",
                    "",
                    "A",
                    vec![Prop::F64(at.x), Prop::F64(at.y), Prop::F64(at.z)],
                ),
                p(
                    "Lcl Rotation",
                    "Lcl Rotation",
                    "",
                    "A",
                    vec![Prop::F64(0.), Prop::F64(0.), Prop::F64(0.)],
                ),
                p(
                    "Lcl Scaling",
                    "Lcl Scaling",
                    "",
                    "A",
                    vec![Prop::F64(1.), Prop::F64(1.), Prop::F64(1.)],
                ),
            ]),
            node("Shading", vec![Prop::Bool(true)]),
            node("Culling", vec![s("CullingOff")]),
        ],
    )
}

/// One set of texture coordinates: its name, the coordinates, and each polygon corner's index
/// into them.
struct UvSet<'a> {
    name: &'a str,
    values: Vec<[f64; 2]>,
    index: Vec<i32>,
}

/// A mesh's geometry with shared control points: centimetre positions, polygons, per-corner
/// normals, indexed texture coordinates and a material per polygon.
fn merged_geometry(
    id: i64,
    name: &str,
    points: &[DVec3],
    polygons: &[Vec<usize>],
    uv: &[UvSet],
    material: &[i32],
) -> Node {
    let mut normal = vec![DVec3::ZERO; points.len()];
    for f in polygons {
        for k in 1..f.len() - 1 {
            let t = [f[0], f[k], f[k + 1]];
            let face = (points[t[1]] - points[t[0]]).cross(points[t[2]] - points[t[0]]);
            for i in t {
                normal[i] += face;
            }
        }
    }
    let normal: Vec<DVec3> = normal.iter().map(|n| n.normalize_or(DVec3::Y)).collect();
    let corners: Vec<i32> = polygons
        .iter()
        .flat_map(|f| {
            f.iter().enumerate().map(|(k, i)| {
                if k + 1 == f.len() {
                    -(*i as i32) - 1
                } else {
                    *i as i32
                }
            })
        })
        .collect();
    let mut children = vec![
        node("GeometryVersion", vec![Prop::I32(124)]),
        node(
            "Vertices",
            vec![Prop::F64s(
                points.iter().flat_map(|q| (*q * 100.).to_array()).collect(),
            )],
        ),
        node("PolygonVertexIndex", vec![Prop::I32s(corners)]),
        with(
            "LayerElementNormal",
            vec![Prop::I32(0)],
            vec![
                node("Version", vec![Prop::I32(101)]),
                node("Name", vec![s("")]),
                node("MappingInformationType", vec![s("ByPolygonVertex")]),
                node("ReferenceInformationType", vec![s("Direct")]),
                node(
                    "Normals",
                    vec![Prop::F64s(
                        polygons
                            .iter()
                            .flatten()
                            .flat_map(|i| normal[*i].to_array())
                            .collect(),
                    )],
                ),
            ],
        ),
    ];
    let element = |kind: &str, index: i32| {
        with(
            "LayerElement",
            vec![],
            vec![
                node("Type", vec![s(kind)]),
                node("TypedIndex", vec![Prop::I32(index)]),
            ],
        )
    };
    let mut layer = vec![
        node("Version", vec![Prop::I32(100)]),
        element("LayerElementNormal", 0),
    ];
    let mut extra_layers = vec![];
    for (k, set) in uv.iter().enumerate() {
        children.push(with(
            "LayerElementUV",
            vec![Prop::I32(k as i32)],
            vec![
                node("Version", vec![Prop::I32(101)]),
                node("Name", vec![s(set.name)]),
                node("MappingInformationType", vec![s("ByPolygonVertex")]),
                node("ReferenceInformationType", vec![s("IndexToDirect")]),
                node(
                    "UV",
                    vec![Prop::F64s(set.values.iter().flatten().copied().collect())],
                ),
                node("UVIndex", vec![Prop::I32s(set.index.clone())]),
            ],
        ));
        if k == 0 {
            layer.push(element("LayerElementUV", 0));
        } else {
            extra_layers.push(with(
                "Layer",
                vec![Prop::I32(k as i32)],
                vec![
                    node("Version", vec![Prop::I32(100)]),
                    element("LayerElementUV", k as i32),
                ],
            ));
        }
    }
    children.push(with(
        "LayerElementMaterial",
        vec![Prop::I32(0)],
        vec![
            node("Version", vec![Prop::I32(101)]),
            node("Name", vec![s("")]),
            node("MappingInformationType", vec![s("ByPolygon")]),
            node("ReferenceInformationType", vec![s("IndexToDirect")]),
            node("Materials", vec![Prop::I32s(material.to_vec())]),
        ],
    ));
    layer.push(element("LayerElementMaterial", 0));
    children.push(with("Layer", vec![Prop::I32(0)], layer));
    children.extend(extra_layers);
    with(
        "Geometry",
        vec![Prop::I64(id), object_name(name, "Geometry"), s("Mesh")],
        children,
    )
}

/// What a skinned file adds to its objects, to be counted in its definitions.
#[derive(Default)]
struct Rigging {
    deformers: usize,
    attributes: usize,
    poses: usize,
    limbs: usize,
}

/// The skin of mesh geometry `geometry`: a `Skin` deformer and a cluster per bone that any of
/// its control points follows. `weights` are the control points'.
#[allow(clippy::too_many_arguments)]
fn skin_deformer(
    objects: &mut Vec<Node>,
    connections: &mut Vec<Node>,
    id: &mut impl FnMut() -> i64,
    geometry: i64,
    name: &str,
    skeleton: &Skeleton,
    bone_models: &[i64],
    weights: &[[(usize, f64); INFLUENCES]],
) -> usize {
    let deformer = id();
    objects.push(with(
        "Deformer",
        vec![
            Prop::I64(deformer),
            object_name(name, "Deformer"),
            s("Skin"),
        ],
        vec![
            node("Version", vec![Prop::I32(101)]),
            node("Link_DeformAcuracy", vec![Prop::F64(50.)]),
        ],
    ));
    connections.push(connection(deformer, geometry));
    let bones = skeleton.rig.bones.len();
    let mut indexes: Vec<Vec<i32>> = vec![vec![]; bones];
    let mut shares: Vec<Vec<f64>> = vec![vec![]; bones];
    for (point, list) in weights.iter().enumerate() {
        for (bone, share) in list {
            if *share > 0. {
                indexes[*bone].push(point as i32);
                shares[*bone].push(*share);
            }
        }
    }
    let mut made = 1;
    for (bone, (indexes, shares)) in indexes.into_iter().zip(shares).enumerate() {
        if indexes.is_empty() {
            continue;
        }
        let cluster = id();
        let head = skeleton.rig.bones[bone].head * 100.;
        objects.push(with(
            "Deformer",
            vec![
                Prop::I64(cluster),
                object_name(
                    &format!("{name}_{}", skeleton.rig.bones[bone].name),
                    "SubDeformer",
                ),
                s("Cluster"),
            ],
            vec![
                node("Version", vec![Prop::I32(100)]),
                node("UserData", vec![s(""), s("")]),
                node("Indexes", vec![Prop::I32s(indexes)]),
                node("Weights", vec![Prop::F64s(shares)]),
                // The mesh in the bone's frame, and the bone in the world, both at bind.
                node("Transform", vec![Prop::F64s(translation(-head))]),
                node("TransformLink", vec![Prop::F64s(translation(head))]),
            ],
        ));
        connections.push(connection(cluster, deformer));
        connections.push(connection(bone_models[bone], cluster));
        made += 1;
    }
    made
}

/// See the module's text. `options` ask for welding, levels of detail or a skin.
pub(super) fn fbx_game(
    scene: &FbxScene,
    options: &MeshOptions,
    stem: &str,
) -> Result<(Vec<u8>, Textures), String> {
    let garment = scene.garment;
    if scene.state.x.len() != garment.mesh.uv.len() {
        return Err("The cloth does not match the garment".into());
    }
    if scene.take.is_some() {
        return Err(
            "A welded, skinned or multi-level export holds the drape as it is shown, not a take"
                .into(),
        );
    }
    let appearances = crate::garment::appearance::bind(scene.template, garment);
    let front = front_triangles(scene.template, garment);
    let levels = export_mesh::levels(garment, &front, options, &scene.state.x)?;
    let surface = &levels[0];
    let skinned = match options.skin {
        Some(skeleton) => Some((
            skeleton,
            skin::bind(skeleton, garment, surface, &scene.state.x)?,
        )),
        None => None,
    };
    let drape = surface.positions(&scene.state.x);
    let position = skinned.as_ref().map_or(&drape, |(_, skin)| &skin.rest);
    let uv = surface.sample(&texture_coordinates(scene.template, garment));
    let layout = surface.sample(&crate::garment::uv_layout::coordinates(
        scene.template,
        garment,
    ));
    let mut next_id = 1_000_000_i64;
    let mut id = || {
        next_id += 1;
        next_id
    };
    let mut objects = Vec::new();
    let mut connections = Vec::new();
    let mut materials: BTreeMap<String, i64> = BTreeMap::new();
    let mut textures: Textures = Vec::new();
    let (mut models, mut geometries, mut videos) = (0, 0, 0);
    let mut rigging = Rigging::default();
    // Bind pose entries: each bone and mesh with its matrix at bind.
    let mut bind_pose: Vec<(i64, Vec<f64>)> = vec![];
    // The skeleton: a limb per bone, at rest.
    let mut bone_models: Vec<i64> = vec![];
    if let Some((skeleton, _)) = &skinned {
        for bone in &skeleton.rig.bones {
            let (model, attribute) = (id(), id());
            let from = bone
                .parent
                .map_or(DVec3::ZERO, |p| skeleton.rig.bones[p].head);
            objects.push(with(
                "NodeAttribute",
                vec![
                    Prop::I64(attribute),
                    object_name(&bone.name, "NodeAttribute"),
                    s("LimbNode"),
                ],
                vec![node("TypeFlags", vec![s("Skeleton")])],
            ));
            objects.push(placed_model(
                model,
                &bone.name,
                "LimbNode",
                (bone.head - from) * 100.,
            ));
            connections.push(connection(attribute, model));
            connections.push(connection(model, bone.parent.map_or(0, |p| bone_models[p])));
            bind_pose.push((model, translation(bone.head * 100.)));
            bone_models.push(model);
            rigging.attributes += 1;
            rigging.limbs += 1;
        }
    }
    // Each fabric's material once, in the order the pieces first use them: a polygon names
    // its material by that place.
    let mut material_order: Vec<i64> = vec![];
    let mut piece_material: Vec<i32> = vec![];
    for panel in &garment.panels {
        let fabric = scene
            .template
            .panels
            .iter()
            .find(|q| q.id == panel.id)
            .map_or_else(
                || format!("fabric_{}", panel.material),
                |q| q.fabric.clone(),
            );
        let material = fabric_material(
            scene,
            stem,
            &appearances,
            panel.material,
            &fabric,
            &mut id,
            &mut objects,
            &mut connections,
            &mut materials,
            &mut textures,
            &mut videos,
        )?;
        let place = match material_order.iter().position(|m| *m == material) {
            Some(place) => place,
            None => {
                material_order.push(material);
                material_order.len() - 1
            }
        };
        piece_material.push(place as i32);
    }
    // Several levels hang under a level-of-detail group.
    let parent = if levels.len() > 1 {
        let (group, attribute) = (id(), id());
        objects.push(with(
            "NodeAttribute",
            vec![
                Prop::I64(attribute),
                object_name("garment", "NodeAttribute"),
                s("LodGroup"),
            ],
            vec![],
        ));
        objects.push(placed_model(group, "garment", "LodGroup", DVec3::ZERO));
        connections.push(connection(attribute, group));
        connections.push(connection(group, 0));
        models += 1;
        rigging.attributes += 1;
        group
    } else {
        0
    };
    for (k, level) in levels.iter().enumerate() {
        let name = if levels.len() > 1 {
            format!("garment_LOD{k}")
        } else {
            "garment".to_string()
        };
        // Control points are position groups; texture coordinates stay per vertex.
        let mut point_of: HashMap<usize, usize> = HashMap::new();
        let mut points: Vec<DVec3> = vec![];
        let mut point_vertex: Vec<usize> = vec![];
        let mut corner_of: HashMap<usize, i32> = HashMap::new();
        let mut st: Vec<[f64; 2]> = vec![];
        let mut island: Vec<[f64; 2]> = vec![];
        let mut polygons: Vec<Vec<usize>> = vec![];
        let mut corners: Vec<i32> = vec![];
        let mut polygon_material: Vec<i32> = vec![];
        for (piece, place) in level.pieces.iter().zip(&piece_material) {
            for v in &piece.vertices {
                let g = surface.group[*v];
                point_of.entry(g).or_insert_with(|| {
                    points.push(position[*v]);
                    point_vertex.push(*v);
                    points.len() - 1
                });
                corner_of.insert(*v, st.len() as i32);
                st.push([uv[*v].x, uv[*v].y]);
                island.push([layout[*v].x, 1. - layout[*v].y]);
            }
            for face in &piece.faces {
                polygons.push(face.iter().map(|v| point_of[&surface.group[*v]]).collect());
                corners.extend(face.iter().map(|v| corner_of[v]));
                polygon_material.push(*place);
            }
        }
        let (model, geometry) = (id(), id());
        objects.push(merged_geometry(
            geometry,
            &name,
            &points,
            &polygons,
            &[
                UvSet {
                    name: "UVMap",
                    values: st,
                    index: corners.clone(),
                },
                UvSet {
                    name: "UVLayout",
                    values: island,
                    index: corners,
                },
            ],
            &polygon_material,
        ));
        objects.push(placed_model(model, &name, "Mesh", DVec3::ZERO));
        connections.push(connection(model, parent));
        connections.push(connection(geometry, model));
        for material in &material_order {
            connections.push(connection(*material, model));
        }
        models += 1;
        geometries += 1;
        if let Some((skeleton, skin)) = &skinned {
            let weights: Vec<_> = point_vertex.iter().map(|v| skin.weights[*v]).collect();
            rigging.deformers += skin_deformer(
                &mut objects,
                &mut connections,
                &mut id,
                geometry,
                &name,
                skeleton,
                &bone_models,
                &weights,
            );
            bind_pose.push((model, translation(DVec3::ZERO)));
        }
    }
    let mut avatar_material = 0;
    if let Some(avatar) = scene.avatar {
        let (model, geometry, material_id) = (id(), id(), id());
        // Skinned, the avatar is its rest shape on the same skeleton; otherwise as given.
        let body = skinned.as_ref().map_or(avatar, |(s, _)| &s.rest);
        let faces: Vec<Vec<usize>> = body.triangles.iter().map(|t| t.to_vec()).collect();
        objects.push(super::geometry(
            geometry,
            "avatar",
            &body.vertices,
            &faces,
            &[],
        ));
        objects.push(placed_model(model, "avatar", "Mesh", DVec3::ZERO));
        objects.push(material(material_id, "avatar", [0.45, 0.45, 0.47]));
        connections.push(connection(model, 0));
        connections.push(connection(geometry, model));
        connections.push(connection(material_id, model));
        models += 1;
        geometries += 1;
        avatar_material = 1;
        if let Some((skeleton, _)) = &skinned {
            rigging.deformers += skin_deformer(
                &mut objects,
                &mut connections,
                &mut id,
                geometry,
                "avatar",
                skeleton,
                &bone_models,
                &skeleton.avatar_weights(),
            );
            bind_pose.push((model, translation(DVec3::ZERO)));
        }
    }
    if skinned.is_some() {
        let mut entries = vec![
            node("Type", vec![s("BindPose")]),
            node("Version", vec![Prop::I32(100)]),
            node("NbPoseNodes", vec![Prop::I32(bind_pose.len() as i32)]),
        ];
        for (model, matrix) in bind_pose {
            entries.push(with(
                "PoseNode",
                vec![],
                vec![
                    node("Node", vec![Prop::I64(model)]),
                    node("Matrix", vec![Prop::F64s(matrix)]),
                ],
            ));
        }
        objects.push(with(
            "Pose",
            vec![
                Prop::I64(id()),
                object_name("BindPose", "Pose"),
                s("BindPose"),
            ],
            entries,
        ));
        rigging.poses = 1;
    }
    let counts = [
        ("Model", models + rigging.limbs),
        ("Geometry", geometries),
        ("Material", materials.len() + avatar_material),
        ("Texture", videos),
        ("Video", videos),
        ("Deformer", rigging.deformers),
        ("NodeAttribute", rigging.attributes),
        ("Pose", rigging.poses),
    ];
    Ok((document(objects, connections, &counts, vec![]), textures))
}
