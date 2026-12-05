//! The garment's surface as the mesh exports (glTF, FBX, USD) write it.
//!
//! Every exported vertex is a point of one of the garment's triangles, given by that
//! triangle's corners and their weights, so anything known at the garment's vertices
//! (positions of the drape or of each frame of a take, texture coordinates) is carried to the
//! exported mesh by [`Surface::sample`]. The plain surface is the simulation mesh itself; a
//! retopologized one is each piece remeshed as quads along its grain (see
//! [`crate::retopology`]). Rest geometry is never rebuilt from the drape: the pattern's 2D
//! coordinates stay the source, and the drape is only sampled.
use crate::{garment::CompiledGarment, retopology};
use glam::DVec3;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::{Add, Mul},
};

pub use crate::retopology::Point;

/// How the exported mesh is made from the garment's.
#[derive(Clone, Debug, Default)]
pub struct MeshOptions {
    /// Each piece remeshed as quads of this size, metres; the simulation triangles when absent.
    pub retopology: Option<f64>,
}

/// One piece of the surface.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    /// Its vertices, as indices into [`Surface::points`].
    pub vertices: Vec<usize>,
    /// Its faces (triangles and quads), wound counter-clockwise seen from the fabric's front.
    pub faces: Vec<Vec<usize>>,
}

impl Piece {
    /// The faces as triangles: a quad is cut along the diagonal from its first corner.
    pub fn triangles(&self) -> Vec<[usize; 3]> {
        self.faces
            .iter()
            .flat_map(|f| (1..f.len() - 1).map(move |i| [f[0], f[i], f[i + 1]]))
            .collect()
    }
}

/// A surface to export: one piece per piece of the garment, in the garment's order.
#[derive(Clone, Debug)]
pub struct Surface {
    pub points: Vec<Point>,
    /// Each vertex's position group: the vertices of a group are one point in space (the two
    /// sides of a welded seam), each keeping its own texture coordinates.
    pub group: Vec<usize>,
    pub pieces: Vec<Piece>,
}

impl Surface {
    /// The simulation mesh as it is. `triangles` are the garment's, wound to face front.
    pub fn plain(garment: &CompiledGarment, triangles: &[[usize; 3]]) -> Self {
        let n = garment.mesh.uv.len();
        Self {
            points: (0..n).map(|i| [(i, 1.), (i, 0.), (i, 0.)]).collect(),
            group: (0..n).collect(),
            pieces: garment
                .panels
                .iter()
                .map(|p| Piece {
                    vertices: p.vertices.clone().collect(),
                    faces: triangles[p.triangles.clone()]
                        .iter()
                        .map(|t| t.to_vec())
                        .collect(),
                })
                .collect(),
        }
    }

    /// Each piece remeshed as quads of `size` metres along its grain.
    pub fn retopologized(
        garment: &CompiledGarment,
        triangles: &[[usize; 3]],
        size: f64,
    ) -> Result<Self, String> {
        let all = vec![true; garment.panels.len()];
        let retopo = retopology::retopologize(garment, triangles, size, &all)?;
        Ok(Self {
            group: (0..retopo.points.len()).collect(),
            points: retopo.points,
            pieces: retopo
                .pieces
                .into_iter()
                .map(|p| Piece {
                    vertices: p.vertices,
                    faces: p.faces,
                })
                .collect(),
        })
    }

    /// The surface `options` ask for.
    pub fn build(
        garment: &CompiledGarment,
        triangles: &[[usize; 3]],
        options: &MeshOptions,
    ) -> Result<Self, String> {
        match options.retopology {
            Some(size) => Self::retopologized(garment, triangles, size),
            None => Ok(Self::plain(garment, triangles)),
        }
    }

    /// A quantity given at the garment's vertices, at this surface's.
    pub fn sample<T: Copy + Mul<f64, Output = T> + Add<Output = T>>(&self, values: &[T]) -> Vec<T> {
        self.points
            .iter()
            .map(|[(a, wa), (b, wb), (c, wc)]| {
                values[*a] * *wa + values[*b] * *wb + values[*c] * *wc
            })
            .collect()
    }

    /// Positions at this surface's vertices from the garment's `x`: the vertices of a group
    /// share the mean of theirs.
    pub fn positions(&self, x: &[DVec3]) -> Vec<DVec3> {
        let own = self.sample(x);
        let groups = self.group.iter().copied().max().map_or(0, |g| g + 1);
        if groups == own.len() {
            return own;
        }
        let mut sum = vec![DVec3::ZERO; groups];
        let mut count = vec![0usize; groups];
        for (p, g) in own.iter().zip(&self.group) {
            sum[*g] += *p;
            count[*g] += 1;
        }
        self.group
            .iter()
            .zip(&own)
            .map(|(g, p)| {
                if count[*g] > 1 {
                    sum[*g] / count[*g] as f64
                } else {
                    *p
                }
            })
            .collect()
    }

    pub fn face_count(&self) -> usize {
        self.pieces.iter().map(|p| p.faces.len()).sum()
    }

    pub fn triangle_count(&self) -> usize {
        self.pieces
            .iter()
            .flat_map(|p| &p.faces)
            .map(|f| f.len() - 2)
            .sum()
    }

    /// How regular the surface is, measured on the positions `x` of its vertices.
    pub fn quality(&self, x: &[DVec3]) -> Quality {
        quality(self.pieces.iter().flat_map(|p| &p.faces), x)
    }
}

/// How regular a mesh of triangles and quads is. A quad mesh made for subdivision, sculpting or
/// hand editing wants mostly quads, inside vertices where four edges meet, and edges of one
/// length.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Quality {
    pub vertices: usize,
    pub quads: usize,
    pub triangles: usize,
    /// Quads among the faces, 0 to 1.
    pub quad_share: f64,
    /// Vertices off the outline.
    pub interior_vertices: usize,
    /// Inside vertices where exactly four edges meet, among the inside vertices, 0 to 1.
    pub regular_share: f64,
    /// Edge lengths, metres.
    pub edge_min: f64,
    pub edge_mean: f64,
    pub edge_max: f64,
    /// The edge lengths' standard deviation over their mean: 0 when all are equal.
    pub edge_spread: f64,
}

/// See [`Quality`]. An edge used by one face is on the outline, and so are its ends.
pub fn quality<'a>(faces: impl Iterator<Item = &'a Vec<usize>>, x: &[DVec3]) -> Quality {
    let mut q = Quality::default();
    // Ordered, so the sums below are the same on every run.
    let mut uses: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for f in faces {
        match f.len() {
            4 => q.quads += 1,
            _ => q.triangles += 1,
        }
        for i in 0..f.len() {
            let (a, b) = (f[i], f[(i + 1) % f.len()]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let faces = q.quads + q.triangles;
    if faces == 0 {
        return q;
    }
    q.quad_share = q.quads as f64 / faces as f64;
    let mut valence: HashMap<usize, usize> = HashMap::new();
    let mut outline: HashSet<usize> = HashSet::new();
    let (mut sum, mut squares) = (0., 0.);
    q.edge_min = f64::INFINITY;
    for (&(a, b), &count) in &uses {
        *valence.entry(a).or_default() += 1;
        *valence.entry(b).or_default() += 1;
        if count == 1 {
            outline.insert(a);
            outline.insert(b);
        }
        let length = x[a].distance(x[b]);
        q.edge_min = q.edge_min.min(length);
        q.edge_max = q.edge_max.max(length);
        sum += length;
        squares += length * length;
    }
    let edges = uses.len() as f64;
    q.edge_mean = sum / edges;
    q.edge_spread = (squares / edges - q.edge_mean * q.edge_mean).max(0.).sqrt() / q.edge_mean;
    q.vertices = valence.len();
    let inside = valence.iter().filter(|(v, _)| !outline.contains(v));
    q.interior_vertices = inside.clone().count();
    if q.interior_vertices > 0 {
        q.regular_share =
            inside.filter(|(_, n)| **n == 4).count() as f64 / q.interior_vertices as f64;
    }
    q
}

/// The garment to write, whatever the file format.
pub struct Scene<'a> {
    pub template: &'a crate::garment::GarmentTemplate,
    pub garment: &'a CompiledGarment,
    pub state: &'a crate::model::State,
    /// Image files of fabric textures, by asset ID.
    pub images: &'a [(String, std::path::PathBuf)],
    pub avatar: Option<&'a crate::avatar::SurfaceMesh>,
    /// A recorded take of the cloth, and the avatar's vertices at each of its frames. OBJ
    /// has no animation and leaves it out.
    pub take: Option<(&'a crate::avatar_animation::Take, Option<&'a [Vec<DVec3>]>)>,
}

/// The mesh file formats, by file extension: `obj`, `glb`, `gltf`, `fbx`, `usda`, `usdz`.
pub const EXTENSIONS: [&str; 6] = ["obj", "glb", "gltf", "fbx", "usda", "usdz"];

/// Write the garment to `path` in the format its extension names, the mesh made as `options`
/// ask, and report the written garment surface's [`Quality`] on the drape.
pub fn write(
    scene: &Scene,
    options: &MeshOptions,
    path: &std::path::Path,
) -> Result<Quality, String> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let take = || {
        scene
            .take
            .map(|(t, bodies)| (t, bodies.map(|b| b.to_vec())))
    };
    match extension.as_str() {
        "obj" => {
            let obj = crate::obj_export::ObjScene {
                template: scene.template,
                garment: scene.garment,
                state: scene.state,
                images: scene.images,
                avatar: scene.avatar,
                atlas: None,
            };
            let obj_options = crate::obj_export::ObjOptions {
                retopology: options.retopology,
                ..Default::default()
            };
            crate::obj_export::write(&obj, &obj_options, path)?;
        }
        "glb" | "gltf" => {
            let gltf = crate::gltf_export::GltfScene {
                template: scene.template,
                garment: scene.garment,
                state: scene.state,
                images: scene.images,
                avatar: scene.avatar,
                take: take(),
            };
            crate::gltf_export::write_with(&gltf, options, path)?;
        }
        "fbx" => {
            let fbx = crate::fbx_export::FbxScene {
                template: scene.template,
                garment: scene.garment,
                state: scene.state,
                images: scene.images,
                avatar: scene.avatar,
                take: take(),
            };
            crate::fbx_export::write_with(&fbx, options, path)?;
        }
        "usda" | "usdz" => {
            let usd = crate::usd_export::UsdScene {
                template: scene.template,
                garment: scene.garment,
                state: scene.state,
                images: scene.images,
                avatar: scene.avatar,
                take: take(),
            };
            crate::usd_export::write_with(&usd, options, path)?;
        }
        other => {
            return Err(format!(
                "Unknown mesh format .{other}: use .obj, .glb, .gltf, .fbx, .usda or .usdz"
            ));
        }
    }
    let triangles = crate::gltf_export::front_triangles(scene.template, scene.garment);
    let surface = Surface::build(scene.garment, &triangles, options)?;
    Ok(surface.quality(&surface.positions(&scene.state.x)))
}
