//! Game export: the draped garment welded, thinned into levels of detail and skinned to the
//! avatar's rig, written as glTF and FBX. Each file is read back: joints, weights summing to
//! one, the drape recovered by skinning the stored rest shape, and the levels' triangle counts.
use fashioncraft::{
    avatar_rig,
    export_mesh::{
        self, MeshOptions, Scene, Surface, levels,
        skin::{self, INFLUENCES, Skeleton},
    },
    fitting::{AvatarPose, FittingProject, FittingScene},
    garment::presets::GarmentKind,
    gltf_export::front_triangles,
};
use glam::{DAffine3, DMat4, DQuat, DVec2, DVec3};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

fn mannequin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj")
}

/// A T-shirt on the mannequin standing with its arms lowered and elbows bent.
fn posed_shirt() -> (FittingProject, FittingScene, Skeleton) {
    let mut project = FittingProject::basic(GarmentKind::Tshirt, 1, mannequin());
    let mut pose = AvatarPose::from_sidecar(&mannequin()).unwrap();
    pose.pose = avatar_rig::preset("Relaxed").unwrap();
    project.avatar_pose = Some(pose);
    let scene = project.compile().unwrap();
    let skeleton = Skeleton::of_project(&project).unwrap();
    (project, scene, skeleton)
}

fn scene<'a>(project: &'a FittingProject, fitted: &'a FittingScene) -> Scene<'a> {
    Scene {
        template: &project.template,
        garment: &fitted.garment,
        state: &fitted.state,
        images: &[],
        avatar: None,
        take: None,
    }
}

/// Edges used by one triangle, by the position groups of their ends: the open outline.
fn open_edges(surface: &Surface) -> Vec<(usize, usize)> {
    let mut uses: HashMap<(usize, usize), usize> = HashMap::new();
    for piece in &surface.pieces {
        for t in piece.triangles() {
            for i in 0..3 {
                let (a, b) = (surface.group[t[i]], surface.group[t[(i + 1) % 3]]);
                *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    uses.into_iter()
        .filter(|(_, n)| *n == 1)
        .map(|(e, _)| e)
        .collect()
}

#[test]
fn levels_of_detail_keep_seams_outlines_and_texture_coordinates() {
    let (project, fitted, _) = posed_shirt();
    let garment = &fitted.garment;
    let triangles = front_triangles(&project.template, garment);
    let options = MeshOptions {
        lods: vec![0.5, 0.25, 0.125],
        ..Default::default()
    };
    let all = levels(garment, &triangles, &options, &fitted.state.x).unwrap();
    assert_eq!(all.len(), 4);
    let full = &all[0];
    let x = full.positions(&fitted.state.x);
    let pattern: Vec<DVec2> = full.sample(&garment.mesh.uv);
    let count = full.triangle_count();
    // Welding added vertices where the two sides of a seam did not match, and merged none
    // away: at least the simulation's triangles.
    assert!(count >= garment.mesh.triangles.len(), "{count}");
    let length = |edges: &[(usize, usize)], of: &Surface| -> f64 {
        let mut at = vec![DVec3::ZERO; x.len()];
        for (v, g) in of.group.iter().enumerate() {
            at[*g] = x[v];
        }
        edges.iter().map(|(a, b)| at[*a].distance(at[*b])).sum()
    };
    let full_open = open_edges(full);
    let full_outline = length(&full_open, full);
    // The welded shirt is closed along its seams: what stays open is the neck, the hem and
    // the cuffs, far shorter than all the pieces' outlines together.
    let piece_outlines: f64 = full
        .pieces
        .iter()
        .map(|piece| {
            let mut uses: HashMap<(usize, usize), usize> = HashMap::new();
            for t in piece.triangles() {
                for i in 0..3 {
                    let (a, b) = (t[i], t[(i + 1) % 3]);
                    *uses.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            uses.iter()
                .filter(|(_, n)| **n == 1)
                .map(|((a, b), _)| x[*a].distance(x[*b]))
                .sum::<f64>()
        })
        .sum();
    assert!(
        full_outline < 0.6 * piece_outlines,
        "{full_outline} {piece_outlines}"
    );
    let area = |t: [usize; 3]| {
        let [a, b, c] = t.map(|v| pattern[v]);
        (b - a).perp_dot(c - a)
    };
    let piece_area = |surface: &Surface, k: usize| -> f64 {
        surface.pieces[k].triangles().into_iter().map(area).sum()
    };
    for (level, share) in all[1..].iter().zip(&options.lods) {
        let kept = level.triangle_count();
        // The share asked for is reached, within what the kept outlines and corners allow.
        assert!(
            kept as f64 <= share * count as f64 * 1.15 + 8.,
            "{kept} of {count} at {share}"
        );
        assert!(
            kept as f64 >= share * count as f64 * 0.9,
            "{kept} of {count} at {share}"
        );
        // The same vertices: a level only uses fewer of them.
        assert_eq!(level.points.len(), full.points.len());
        assert_eq!(level.group, full.group);
        // Seams stay closed and the open outline stays where it was: no new open edge, and
        // the open outline as long as before (it is thinned along itself, so a little shorter).
        let open = open_edges(level);
        let outline = length(&open, level);
        assert!(outline <= full_outline * 1.0001, "{outline} {full_outline}");
        assert!(outline >= full_outline * 0.93, "{outline} {full_outline}");
        for (k, piece) in level.pieces.iter().enumerate() {
            // Texture coordinates: every triangle keeps its side in the pattern, and the
            // piece's island keeps its area (its outline is thinned, not moved).
            let sign = piece_area(full, k).signum();
            for t in piece.triangles() {
                assert!(area(t) * sign > 0., "a triangle turned over in piece {k}");
            }
            let (before, after) = (piece_area(full, k), piece_area(level, k));
            assert!(
                (before - after).abs() < 0.03 * before.abs(),
                "piece {k}: {before} {after}"
            );
            assert!(piece.faces.iter().all(|f| f.len() == 3));
            let used: HashSet<usize> = piece.faces.iter().flatten().copied().collect();
            assert_eq!(used.len(), piece.vertices.len());
        }
    }
    // Falling counts, each level a subset of the one before.
    for pair in all.windows(2) {
        assert!(pair[1].triangle_count() < pair[0].triangle_count());
        let before: HashSet<usize> = pair[0]
            .pieces
            .iter()
            .flat_map(|p| p.vertices.clone())
            .collect();
        assert!(
            pair[1]
                .pieces
                .iter()
                .flat_map(|p| &p.vertices)
                .all(|v| before.contains(v))
        );
    }
    // Shares that do not fall, too many levels and retopology with levels are refused.
    for bad in [
        vec![0.5, 0.5],
        vec![1.2],
        vec![0.],
        vec![0.9, 0.8, 0.7, 0.6, 0.5],
    ] {
        let options = MeshOptions {
            lods: bad,
            ..Default::default()
        };
        assert!(levels(garment, &triangles, &options, &fitted.state.x).is_err());
    }
    let both = MeshOptions {
        retopology: Some(0.02),
        lods: vec![0.5],
        ..Default::default()
    };
    assert!(levels(garment, &triangles, &both, &fitted.state.x).is_err());
}

#[test]
fn the_garment_takes_the_rig_s_weights_and_skinning_gives_the_drape_back() {
    let (project, fitted, skeleton) = posed_shirt();
    let garment = &fitted.garment;
    let triangles = front_triangles(&project.template, garment);
    let surface = Surface::welded(garment, &triangles);
    let bound = skin::bind(&skeleton, garment, &surface, &fitted.state.x).unwrap();
    let bones = skeleton.rig.bones.len();
    assert_eq!(bound.weights.len(), surface.points.len());
    for w in &bound.weights {
        let sum: f64 = w.iter().map(|(_, share)| share).sum();
        assert!((sum - 1.).abs() < 1e-12, "{sum}");
        assert!(w.iter().all(|(bone, share)| *bone < bones && *share >= 0.));
        assert!(w.windows(2).all(|p| p[0].1 >= p[1].1), "largest first");
    }
    // The pose moves the arms: bones do turn, and the rest shape differs from the drape there.
    assert!(
        skeleton
            .transforms
            .iter()
            .any(|t| !t.abs_diff_eq(DAffine3::IDENTITY, 1e-9))
    );
    let drape = surface.positions(&fitted.state.x);
    let moved = bound
        .rest
        .iter()
        .zip(&drape)
        .map(|(a, b)| a.distance(*b))
        .fold(0., f64::max);
    assert!(moved > 0.01, "{moved}");
    // Skinning the rest shape by the pose gives the drape back.
    let again = skin::skinned(&bound.rest, &bound.weights, &skeleton.transforms);
    let worst = again
        .iter()
        .zip(&drape)
        .map(|(a, b)| a.distance(*b))
        .fold(0., f64::max);
    assert!(worst < 1e-9, "{worst}");
    // The two sides of a welded seam move as one.
    let mut of_group: HashMap<usize, [(usize, f64); INFLUENCES]> = HashMap::new();
    for (v, g) in surface.group.iter().enumerate() {
        let seen = of_group.entry(*g).or_insert(bound.weights[v]);
        assert_eq!(*seen, bound.weights[v]);
    }
    // The weights are the body's near the cloth: the bone a garment vertex follows most is
    // followed by a body vertex no more than 10 cm farther from it than the nearest one
    // (found here by looking at every body vertex, not by the collider the transfer uses).
    // Seam vertices are left out: this garment is only arranged, not sewn shut, so the two
    // sides of a seam stand apart and share weights taken at two places.
    let rig = &skeleton.rig;
    let body = skeleton.posed();
    let mut members: HashMap<usize, usize> = HashMap::new();
    for g in &surface.group {
        *members.entry(*g).or_default() += 1;
    }
    let strangers = drape
        .iter()
        .zip(&bound.weights)
        .zip(&surface.group)
        .filter(|(_, g)| members[*g] == 1)
        .map(|(pair, _)| pair)
        .filter(|(p, w)| {
            let distances: Vec<f64> = body.vertices.iter().map(|b| b.distance(**p)).collect();
            let reach = distances.iter().copied().fold(f64::INFINITY, f64::min) + 0.1;
            !distances
                .iter()
                .zip(&rig.weights)
                .any(|(d, list)| *d <= reach && list.iter().any(|(bone, _)| *bone == w[0].0))
        })
        .count();
    assert!(
        strangers * 50 < drape.len(),
        "{strangers} of {}",
        drape.len()
    );
    // The avatar's own weights, cut to four bones, still sum to one.
    for w in skeleton.avatar_weights() {
        assert!((w.iter().map(|(_, s)| s).sum::<f64>() - 1.).abs() < 1e-12);
    }
    // Without an avatar there is no rig.
    let mut bare = project.clone();
    bare.avatar_removed = true;
    assert!(Skeleton::of_project(&bare).is_err());
}

// ---- glTF read back -------------------------------------------------------------------

struct Glb {
    json: Value,
    bin: Vec<u8>,
}

impl Glb {
    fn read(bytes: &[u8]) -> Self {
        assert_eq!(&bytes[..4], b"glTF");
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let json = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
        let at = 20 + length;
        let size = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[at + 4..at + 8], b"BIN\0");
        Self {
            json,
            bin: bytes[at + 8..at + 8 + size].to_vec(),
        }
    }

    /// The bytes of accessor `index`, its component count and its element count.
    fn accessor(&self, index: &Value) -> (&[u8], usize, usize) {
        let accessor = &self.json["accessors"][index.as_u64().unwrap() as usize];
        let view = &self.json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        let length = view["byteLength"].as_u64().unwrap() as usize;
        let width = match accessor["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => panic!("{other}"),
        };
        (
            &self.bin[offset..offset + length],
            width,
            accessor["count"].as_u64().unwrap() as usize,
        )
    }

    fn floats(&self, index: &Value) -> Vec<Vec<f64>> {
        let (bytes, width, count) = self.accessor(index);
        assert_eq!(bytes.len(), 4 * width * count);
        bytes
            .chunks(4 * width)
            .map(|row| {
                row.chunks(4)
                    .map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64)
                    .collect()
            })
            .collect()
    }

    fn shorts(&self, index: &Value) -> Vec<Vec<usize>> {
        let (bytes, width, count) = self.accessor(index);
        assert_eq!(bytes.len(), 2 * width * count);
        let accessor = &self.json["accessors"][index.as_u64().unwrap() as usize];
        assert_eq!(accessor["componentType"], 5123, "unsigned short");
        bytes
            .chunks(2 * width)
            .map(|row| {
                row.chunks(2)
                    .map(|c| u16::from_le_bytes(c.try_into().unwrap()) as usize)
                    .collect()
            })
            .collect()
    }

    fn indices(&self, index: &Value) -> Vec<usize> {
        let (bytes, _, _) = self.accessor(index);
        bytes
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()) as usize)
            .collect()
    }

    fn node(&self, name: &str) -> usize {
        self.json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("no node {name}"))
    }

    fn triangles(&self, node: usize) -> usize {
        let mesh = self.json["nodes"][node]["mesh"].as_u64().unwrap() as usize;
        self.json["meshes"][mesh]["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| self.indices(&p["indices"]).len() / 3)
            .sum()
    }
}

fn vec3(row: &[f64]) -> DVec3 {
    DVec3::new(row[0], row[1], row[2])
}

#[test]
fn a_skinned_glb_with_levels_reads_back_and_poses_into_the_drape() {
    let (project, fitted, skeleton) = posed_shirt();
    let garment = &fitted.garment;
    let options = MeshOptions {
        lods: vec![0.5, 0.25],
        skin: Some(&skeleton),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shirt.glb");
    let mut export = scene(&project, &fitted);
    let body = skeleton.posed();
    export.avatar = Some(&body);
    export_mesh::write(&export, &options, &path).unwrap();
    let glb = Glb::read(&std::fs::read(&path).unwrap());
    let json = &glb.json;
    let rig = &skeleton.rig;

    // Joints: a node per bone, named and parented as the rig's, at rest.
    let skin = &json["skins"][0];
    let joints: Vec<usize> = skin["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j.as_u64().unwrap() as usize)
        .collect();
    assert_eq!(joints.len(), rig.bones.len());
    let mut parent: HashMap<usize, usize> = HashMap::new();
    for (index, node) in json["nodes"].as_array().unwrap().iter().enumerate() {
        for child in node["children"].as_array().into_iter().flatten() {
            parent.insert(child.as_u64().unwrap() as usize, index);
        }
    }
    let roots: Vec<usize> = json["scenes"][0]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap() as usize)
        .collect();
    for (k, bone) in rig.bones.iter().enumerate() {
        let node = &json["nodes"][joints[k]];
        assert_eq!(node["name"], bone.name.as_str());
        match bone.parent {
            Some(p) => assert_eq!(parent[&joints[k]], joints[p]),
            None => assert!(roots.contains(&joints[k]) && !parent.contains_key(&joints[k])),
        }
    }
    // The pose is a one-key animation of joint rotations. With it, each joint's world
    // matrix times its inverse bind matrix is the bone's transform from rest to pose.
    let animation = &json["animations"][0];
    assert_eq!(animation["name"], "pose");
    let mut rotation: HashMap<usize, DQuat> = HashMap::new();
    for channel in animation["channels"].as_array().unwrap() {
        assert_eq!(channel["target"]["path"], "rotation");
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        let q = &glb.floats(&sampler["output"])[0];
        rotation.insert(
            channel["target"]["node"].as_u64().unwrap() as usize,
            DQuat::from_xyzw(q[0], q[1], q[2], q[3]),
        );
    }
    assert!(!rotation.is_empty());
    let inverse_bind = glb.floats(&skin["inverseBindMatrices"]);
    let mut world: Vec<DAffine3> = vec![];
    let mut transforms: Vec<DAffine3> = vec![];
    for (k, bone) in rig.bones.iter().enumerate() {
        let node = &json["nodes"][joints[k]];
        let t: Vec<f64> = node["translation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let local = DAffine3::from_translation(vec3(&t))
            * DAffine3::from_quat(rotation.get(&joints[k]).copied().unwrap_or(DQuat::IDENTITY));
        let global = match bone.parent {
            Some(p) => world[p] * local,
            None => local,
        };
        world.push(global);
        let ibm = DMat4::from_cols_slice(&inverse_bind[k]);
        let skinning = DMat4::from(global) * ibm;
        transforms.push(DAffine3::from_mat4(skinning));
        assert!(
            transforms[k].abs_diff_eq(skeleton.transforms[k], 2e-5),
            "{}: {:?} {:?}",
            bone.name,
            transforms[k],
            skeleton.transforms[k]
        );
    }

    // The garment: full mesh and two lower levels, named through MSFT_lod.
    let full = glb.node("garment");
    let lower = [glb.node("garment_LOD1"), glb.node("garment_LOD2")];
    assert_eq!(json["extensionsUsed"], serde_json::json!(["MSFT_lod"]));
    assert_eq!(
        json["nodes"][full]["extensions"]["MSFT_lod"]["ids"],
        serde_json::json!(lower)
    );
    assert!(roots.contains(&full) && lower.iter().all(|n| !roots.contains(n)));
    let expected = export_mesh::level_triangles(&export, &options).unwrap();
    let read: Vec<usize> = [full, lower[0], lower[1]]
        .iter()
        .map(|n| glb.triangles(*n))
        .collect();
    assert_eq!(read, expected);
    assert!(read[1] as f64 <= 0.6 * read[0] as f64 && read[2] as f64 <= 0.32 * read[0] as f64);
    assert!(read[2] > 0);

    // Every level: four joints and weights a vertex summing to one, and the stored rest shape
    // skinned by the pose read from the file lies on the drape.
    let triangles = front_triangles(&project.template, garment);
    let welded = Surface::welded(garment, &triangles);
    let drape = welded.positions(&fitted.state.x);
    let on_drape = |p: DVec3| {
        drape
            .iter()
            .map(|q| q.distance(p))
            .fold(f64::INFINITY, f64::min)
    };
    let mut full_vertices: HashSet<[i64; 3]> = HashSet::new();
    let key = |p: DVec3| (p * 1e5).round().to_array().map(|v| v as i64);
    for (level, node) in [full, lower[0], lower[1]].into_iter().enumerate() {
        assert_eq!(json["nodes"][node]["skin"], 0);
        let mesh = json["nodes"][node]["mesh"].as_u64().unwrap() as usize;
        let attributes = &json["meshes"][mesh]["primitives"][0]["attributes"];
        let rest = glb.floats(&attributes["POSITION"]);
        let joints = glb.shorts(&attributes["JOINTS_0"]);
        let weights = glb.floats(&attributes["WEIGHTS_0"]);
        assert_eq!(glb.floats(&attributes["TEXCOORD_0"]).len(), rest.len());
        assert_eq!((joints.len(), weights.len()), (rest.len(), rest.len()));
        for ((p, j), w) in rest.iter().zip(&joints).zip(&weights) {
            let sum: f64 = w.iter().sum();
            assert!((sum - 1.).abs() < 1e-6, "{sum}");
            assert!(w.iter().all(|s| *s >= 0.) && j.iter().all(|b| *b < rig.bones.len()));
            assert!(w.iter().zip(j).all(|(s, b)| *s > 0. || *b == 0));
            let posed: DVec3 = j
                .iter()
                .zip(w)
                .map(|(b, s)| transforms[*b].transform_point3(vec3(p)) * *s)
                .sum();
            assert!(on_drape(posed) < 2e-4, "{}", on_drape(posed));
            if level == 0 {
                full_vertices.insert(key(vec3(p)));
            } else {
                // A lower level's vertices are vertices of the full mesh.
                assert!(full_vertices.contains(&key(vec3(p))));
            }
        }
        // Indices stay inside the level's own vertices.
        for primitive in json["meshes"][mesh]["primitives"].as_array().unwrap() {
            assert!(
                glb.indices(&primitive["indices"])
                    .iter()
                    .all(|i| *i < rest.len())
            );
        }
    }

    // The avatar is written at rest on the same skeleton, and poses into the body.
    let avatar = glb.node("avatar");
    assert_eq!(json["nodes"][avatar]["skin"], 0);
    let mesh = json["nodes"][avatar]["mesh"].as_u64().unwrap() as usize;
    let attributes = &json["meshes"][mesh]["primitives"][0]["attributes"];
    let rest = glb.floats(&attributes["POSITION"]);
    let joints = glb.shorts(&attributes["JOINTS_0"]);
    let weights = glb.floats(&attributes["WEIGHTS_0"]);
    assert_eq!(rest.len(), skeleton.rest.vertices.len());
    let mut worst: f64 = 0.;
    for (((p, j), w), q) in rest.iter().zip(&joints).zip(&weights).zip(&body.vertices) {
        assert!((w.iter().sum::<f64>() - 1.).abs() < 1e-6);
        let posed: DVec3 = j
            .iter()
            .zip(w)
            .map(|(b, s)| transforms[*b].transform_point3(vec3(p)) * *s)
            .sum();
        worst = worst.max(posed.distance(*q));
    }
    // Four bones a vertex instead of the rig's eight: close to the posed body, not equal.
    assert!(worst < 0.01, "{worst}");
}

// ---- FBX read back --------------------------------------------------------------------

/// A property of an FBX node, as far as these files use them.
#[derive(Clone, Debug, PartialEq)]
enum Prop {
    Int(i64),
    Float(f64),
    Text(String),
    Ints(Vec<i64>),
    Floats(Vec<f64>),
}

struct Node {
    name: String,
    props: Vec<Prop>,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> &Node {
        self.children
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("{} has no {name}", self.name))
    }
    fn all(&self, name: &str) -> Vec<&Node> {
        self.children.iter().filter(|c| c.name == name).collect()
    }
    fn id(&self) -> i64 {
        match self.props[0] {
            Prop::Int(v) => v,
            _ => panic!("{} has no id", self.name),
        }
    }
    /// An object's name without its class, and its kind.
    fn object(&self) -> (String, String) {
        let (Prop::Text(name), Prop::Text(kind)) = (&self.props[1], &self.props[2]) else {
            panic!("{} is not an object", self.name)
        };
        (
            name.split('\u{0}').next().unwrap().to_string(),
            kind.clone(),
        )
    }
    fn floats(&self) -> &[f64] {
        match &self.props[0] {
            Prop::Floats(v) => v,
            _ => panic!("{} is not a float array", self.name),
        }
    }
    fn ints(&self) -> &[i64] {
        match &self.props[0] {
            Prop::Ints(v) => v,
            _ => panic!("{} is not an int array", self.name),
        }
    }
}

fn read_node(bytes: &[u8], at: &mut usize) -> Option<Node> {
    let u32_at = |p: usize| u32::from_le_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
    let end = u32_at(*at);
    if end == 0 {
        *at += 13;
        return None;
    }
    let count = u32_at(*at + 4);
    let props_len = u32_at(*at + 8);
    let name_len = bytes[*at + 12] as usize;
    let name = String::from_utf8(bytes[*at + 13..*at + 13 + name_len].to_vec()).unwrap();
    let mut p = *at + 13 + name_len;
    let props_end = p + props_len;
    let mut props = vec![];
    for _ in 0..count {
        let kind = bytes[p];
        p += 1;
        let array = |p: &mut usize, width: usize| -> Vec<&[u8]> {
            let n = u32_at(*p);
            assert_eq!(u32_at(*p + 4), 0, "not compressed");
            let data = &bytes[*p + 12..*p + 12 + n * width];
            *p += 12 + n * width;
            data.chunks(width).collect()
        };
        props.push(match kind {
            b'C' => {
                p += 1;
                Prop::Int(bytes[p - 1] as i64)
            }
            b'I' => {
                p += 4;
                Prop::Int(i32::from_le_bytes(bytes[p - 4..p].try_into().unwrap()) as i64)
            }
            b'L' => {
                p += 8;
                Prop::Int(i64::from_le_bytes(bytes[p - 8..p].try_into().unwrap()))
            }
            b'D' => {
                p += 8;
                Prop::Float(f64::from_le_bytes(bytes[p - 8..p].try_into().unwrap()))
            }
            b'S' => {
                let n = u32_at(p);
                p += 4 + n;
                Prop::Text(String::from_utf8_lossy(&bytes[p - n..p]).into_owned())
            }
            b'd' => Prop::Floats(
                array(&mut p, 8)
                    .into_iter()
                    .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
                    .collect(),
            ),
            b'f' => Prop::Floats(
                array(&mut p, 4)
                    .into_iter()
                    .map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64)
                    .collect(),
            ),
            b'i' => Prop::Ints(
                array(&mut p, 4)
                    .into_iter()
                    .map(|c| i32::from_le_bytes(c.try_into().unwrap()) as i64)
                    .collect(),
            ),
            b'l' => Prop::Ints(
                array(&mut p, 8)
                    .into_iter()
                    .map(|c| i64::from_le_bytes(c.try_into().unwrap()))
                    .collect(),
            ),
            other => panic!("property type {}", other as char),
        });
    }
    assert_eq!(p, props_end, "{name}: properties end where they say");
    let mut children = vec![];
    if p < end {
        while let Some(child) = read_node(bytes, &mut p) {
            children.push(child);
        }
    }
    assert_eq!(p, end, "{name} ends where it says");
    *at = end;
    Some(Node {
        name,
        props,
        children,
    })
}

fn read_fbx(bytes: &[u8]) -> Node {
    assert_eq!(&bytes[..20], b"Kaydara FBX Binary  ");
    let mut at = 27;
    let mut children = vec![];
    while let Some(node) = read_node(bytes, &mut at) {
        children.push(node);
    }
    Node {
        name: "root".into(),
        props: vec![],
        children,
    }
}

/// The number of triangles of FBX polygon corners (a negative index closes a polygon).
fn fbx_triangles(corners: &[i64]) -> usize {
    let polygons = corners.iter().filter(|c| **c < 0).count();
    corners.len() - 2 * polygons
}

#[test]
fn a_skinned_fbx_with_levels_reads_back_and_poses_into_the_drape() {
    let (project, fitted, skeleton) = posed_shirt();
    let garment = &fitted.garment;
    let options = MeshOptions {
        lods: vec![0.5, 0.25],
        skin: Some(&skeleton),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shirt.fbx");
    let export = scene(&project, &fitted);
    export_mesh::write(&export, &options, &path).unwrap();
    let file = read_fbx(&std::fs::read(&path).unwrap());
    let objects = file.child("Objects");
    let rig = &skeleton.rig;
    // Connections: child → parents.
    let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
    for c in file.child("Connections").all("C") {
        let (Prop::Int(child), Prop::Int(parent)) = (&c.props[1], &c.props[2]) else {
            panic!("a connection joins two ids")
        };
        parents.entry(*child).or_default().push(*parent);
    }
    let models = objects.all("Model");
    let model = |name: &str, kind: &str| -> i64 {
        models
            .iter()
            .find(|m| m.object() == (name.to_string(), kind.to_string()))
            .unwrap_or_else(|| panic!("no {kind} model {name}"))
            .id()
    };

    // The skeleton: a limb per bone under its parent's limb, placed at rest in centimetres.
    let limbs: Vec<i64> = rig
        .bones
        .iter()
        .map(|b| model(&b.name, "LimbNode"))
        .collect();
    assert_eq!(
        models.iter().filter(|m| m.object().1 == "LimbNode").count(),
        rig.bones.len()
    );
    for (k, bone) in rig.bones.iter().enumerate() {
        let expected = bone.parent.map_or(0, |p| limbs[p]);
        // A limb also hangs under the clusters that name it; among models it has one parent.
        let above: Vec<i64> = parents[&limbs[k]]
            .iter()
            .copied()
            .filter(|p| *p == 0 || limbs.contains(p))
            .collect();
        assert_eq!(above, vec![expected], "{}", bone.name);
        let limb = models.iter().find(|m| m.id() == limbs[k]).unwrap();
        let at = limb
            .child("Properties70")
            .all("P")
            .into_iter()
            .find(|p| p.props[0] == Prop::Text("Lcl Translation".into()))
            .unwrap();
        let read = DVec3::new(
            match at.props[4] {
                Prop::Float(v) => v,
                _ => panic!(),
            },
            match at.props[5] {
                Prop::Float(v) => v,
                _ => panic!(),
            },
            match at.props[6] {
                Prop::Float(v) => v,
                _ => panic!(),
            },
        );
        let from = bone.parent.map_or(DVec3::ZERO, |p| rig.bones[p].head);
        assert!(read.distance((bone.head - from) * 100.) < 1e-9);
    }

    // The levels hang under a level-of-detail group, in order, with falling triangle counts.
    let group = model("garment", "LodGroup");
    assert_eq!(parents[&group], vec![0]);
    let expected = export_mesh::level_triangles(&export, &options).unwrap();
    let geometries = objects.all("Geometry");
    let triangles = front_triangles(&project.template, garment);
    let welded = Surface::welded(garment, &triangles);
    let drape = welded.positions(&fitted.state.x);
    let on_drape = |p: DVec3| {
        drape
            .iter()
            .map(|q| q.distance(p))
            .fold(f64::INFINITY, f64::min)
    };
    let deformers = objects.all("Deformer");
    for (k, count) in expected.iter().enumerate() {
        let name = format!("garment_LOD{k}");
        let mesh = model(&name, "Mesh");
        assert!(parents[&mesh].contains(&group));
        let geometry = geometries
            .iter()
            .find(|g| g.object().0 == name)
            .unwrap_or_else(|| panic!("no geometry {name}"));
        assert!(parents[&geometry.id()].contains(&mesh));
        let corners = geometry.child("PolygonVertexIndex").ints();
        assert_eq!(fbx_triangles(corners), *count);
        let points: Vec<DVec3> = geometry
            .child("Vertices")
            .floats()
            .chunks(3)
            .map(|c| DVec3::new(c[0], c[1], c[2]) / 100.)
            .collect();
        assert!(
            corners
                .iter()
                .all(|c| (if *c < 0 { -c - 1 } else { *c } as usize) < points.len())
        );
        // Texture coordinates are indexed per corner, and a polygon names its material.
        let uv = geometry.child("LayerElementUV");
        assert_eq!(uv.child("UVIndex").ints().len(), corners.len());
        let polygons = corners.iter().filter(|c| **c < 0).count();
        assert_eq!(
            geometry
                .child("LayerElementMaterial")
                .child("Materials")
                .ints()
                .len(),
            polygons
        );
        // Control points are shared along welded seams: fewer of them than corners' vertices.
        assert!(points.len() < uv.child("UV").floats().len() / 2);
        // The skin: clusters under one Skin deformer of this geometry, one bone each.
        let skin = deformers
            .iter()
            .find(|d| d.object().1 == "Skin" && parents[&d.id()].contains(&geometry.id()))
            .unwrap_or_else(|| panic!("{name} has no skin"));
        let mut weights: Vec<Vec<(usize, f64)>> = vec![vec![]; points.len()];
        for cluster in deformers
            .iter()
            .filter(|d| d.object().1 == "Cluster" && parents[&d.id()].contains(&skin.id()))
        {
            // The bone is the limb connected to the cluster.
            let bone = limbs
                .iter()
                .position(|limb| parents[limb].contains(&cluster.id()))
                .expect("a cluster has its bone");
            let head = rig.bones[bone].head * 100.;
            let link = cluster.child("TransformLink").floats();
            assert!(DVec3::new(link[12], link[13], link[14]).distance(head) < 1e-9);
            let own = cluster.child("Transform").floats();
            assert!(DVec3::new(own[12], own[13], own[14]).distance(-head) < 1e-9);
            let indexes = cluster.child("Indexes").ints();
            let shares = cluster.child("Weights").floats();
            assert_eq!(indexes.len(), shares.len());
            for (i, share) in indexes.iter().zip(shares) {
                assert!(*share > 0.);
                weights[*i as usize].push((bone, *share));
            }
        }
        for (p, w) in points.iter().zip(&weights) {
            assert!((1..=INFLUENCES).contains(&w.len()));
            let sum: f64 = w.iter().map(|(_, s)| s).sum();
            assert!((sum - 1.).abs() < 1e-12, "{sum}");
            // The stored rest shape, skinned by the pose, lies on the drape.
            let posed: DVec3 = w
                .iter()
                .map(|(b, s)| skeleton.transforms[*b].transform_point3(*p) * *s)
                .sum();
            assert!(on_drape(posed) < 1e-6, "{}", on_drape(posed));
        }
    }
    assert!(expected[1] < expected[0] && expected[2] < expected[1] && expected[2] > 0);
    // A bind pose lists every bone and mesh.
    let pose = objects.child("Pose");
    assert_eq!(pose.object().1, "BindPose");
    assert_eq!(pose.all("PoseNode").len(), rig.bones.len() + expected.len());
    // The definitions count what the file holds.
    let counted: HashMap<String, i64> = file
        .child("Definitions")
        .all("ObjectType")
        .into_iter()
        .map(|t| {
            let Prop::Text(kind) = &t.props[0] else {
                panic!()
            };
            let Prop::Int(n) = t.child("Count").props[0] else {
                panic!()
            };
            (kind.clone(), n)
        })
        .collect();
    for kind in [
        "Model",
        "Geometry",
        "Material",
        "Deformer",
        "NodeAttribute",
        "Pose",
    ] {
        assert_eq!(counted[kind] as usize, objects.all(kind).len(), "{kind}");
    }

    // Welded without levels or a skin: one mesh named garment, no group, no deformer.
    let plain = dir.path().join("welded.fbx");
    let welded_only = MeshOptions {
        weld: true,
        ..Default::default()
    };
    export_mesh::write(&export, &welded_only, &plain).unwrap();
    let file = read_fbx(&std::fs::read(&plain).unwrap());
    let objects = file.child("Objects");
    assert_eq!(objects.all("Geometry").len(), 1);
    assert!(objects.all("Deformer").is_empty());
    assert_eq!(objects.all("Model").len(), 1);
    assert_eq!(
        fbx_triangles(objects.child("Geometry").child("PolygonVertexIndex").ints()),
        welded.triangle_count()
    );
    // This crate's own importer reads the game file's meshes.
    let read = fashioncraft::fbx_import::fbx(&std::fs::read(&path).unwrap())
        .unwrap()
        .mesh;
    assert!(read.triangles.len() >= expected[0]);
}

#[test]
fn what_a_format_cannot_hold_is_refused() {
    let (project, fitted, skeleton) = posed_shirt();
    let export = scene(&project, &fitted);
    let dir = tempfile::tempdir().unwrap();
    let skinned = MeshOptions {
        skin: Some(&skeleton),
        ..Default::default()
    };
    let with_levels = MeshOptions {
        lods: vec![0.5],
        ..Default::default()
    };
    for options in [&skinned, &with_levels] {
        assert!(export_mesh::write(&export, options, &dir.path().join("x.obj")).is_err());
        assert!(export_mesh::write(&export, options, &dir.path().join("x.usda")).is_err());
        export_mesh::write(&export, options, &dir.path().join("x.glb")).unwrap();
        export_mesh::write(&export, options, &dir.path().join("x.fbx")).unwrap();
    }
    // A take is not skinned: the file holds the drape as it is shown.
    let take = fashioncraft::avatar_animation::Take {
        fps: 24.,
        frames: vec![
            fitted
                .state
                .x
                .iter()
                .map(|p| p.as_vec3().to_array())
                .collect();
            2
        ],
    };
    let mut moving = scene(&project, &fitted);
    moving.take = Some((&take, None));
    assert!(export_mesh::write(&moving, &skinned, &dir.path().join("t.glb")).is_err());
    assert!(export_mesh::write(&moving, &skinned, &dir.path().join("t.fbx")).is_err());
    // Levels of a take are morph targets on each level's own vertices.
    export_mesh::write(&moving, &with_levels, &dir.path().join("t.glb")).unwrap();
    let glb = Glb::read(&std::fs::read(dir.path().join("t.glb")).unwrap());
    for name in ["garment", "garment_LOD1"] {
        let mesh = glb.json["nodes"][glb.node(name)]["mesh"].as_u64().unwrap() as usize;
        let primitive = &glb.json["meshes"][mesh]["primitives"][0];
        let vertices = glb.floats(&primitive["attributes"]["POSITION"]).len();
        let target = &primitive["targets"][0]["POSITION"];
        assert_eq!(glb.floats(target).len(), vertices);
    }
}

#[test]
fn the_command_line_writes_a_skinned_asset_with_levels_from_a_saved_project() {
    let (mut project, fitted, skeleton) = posed_shirt();
    project.state = Some(fitted.state.clone());
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("shirt.json");
    project.save(&saved).unwrap();
    let out = dir.path().join("shirt.glb");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
        .args([
            "export-mesh".as_ref(),
            saved.as_os_str(),
            out.as_os_str(),
            "--project".as_ref(),
            "--skin".as_ref(),
            "--lods".as_ref(),
            "2".as_ref(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["welded"], true);
    assert_eq!(report["skinned_bones"], skeleton.rig.bones.len());
    let counts: Vec<u64> = report["level_triangles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap())
        .collect();
    assert_eq!(counts.len(), 3);
    assert!(counts[1] < counts[0] && counts[2] < counts[1], "{counts:?}");

    // FASHIONCRAFT_KEEP_EXPORTS names a folder to leave the project and a skinned GLB and FBX
    // in, for opening in another program.
    if let Some(keep) = std::env::var_os("FASHIONCRAFT_KEEP_EXPORTS").map(PathBuf::from) {
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::copy(&saved, keep.join("shirt.json")).unwrap();
        std::fs::copy(&out, keep.join("shirt.glb")).unwrap();
        let options = MeshOptions {
            lods: vec![0.5, 0.25],
            skin: Some(&skeleton),
            ..Default::default()
        };
        export_mesh::write(&scene(&project, &fitted), &options, &keep.join("shirt.fbx")).unwrap();
        let drape = Surface::welded(
            &fitted.garment,
            &front_triangles(&project.template, &fitted.garment),
        )
        .positions(&fitted.state.x);
        let rows: Vec<[f64; 3]> = drape.iter().map(|p| p.to_array()).collect();
        std::fs::write(keep.join("drape.json"), serde_json::to_vec(&rows).unwrap()).unwrap();
    }

    // The file holds what the report says: three levels, each skinned to the same skeleton.
    let glb = Glb::read(&std::fs::read(&out).unwrap());
    assert_eq!(
        glb.json["skins"][0]["joints"].as_array().unwrap().len(),
        skeleton.rig.bones.len()
    );
    for (level, name) in ["garment", "garment_LOD1", "garment_LOD2"]
        .iter()
        .enumerate()
    {
        let node = &glb.json["nodes"][glb.node(name)];
        assert_eq!(node["skin"], 0, "{name}");
        let mesh = node["mesh"].as_u64().unwrap() as usize;
        let triangles: usize = glb.json["meshes"][mesh]["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let accessor = p["indices"].as_u64().unwrap() as usize;
                glb.json["accessors"][accessor]["count"].as_u64().unwrap() as usize / 3
            })
            .sum();
        assert_eq!(triangles as u64, counts[level], "{name}");
    }
}
