//! The garment's surface as the mesh exports (glTF, FBX, USD) write it.
//!
//! Every exported vertex is a point of one of the garment's triangles, given by that
//! triangle's corners and their weights, so anything known at the garment's vertices
//! (positions of the drape or of each frame of a take, texture coordinates) is carried to the
//! exported mesh by [`Surface::sample`]. The plain surface is the simulation mesh itself; a
//! retopologized one is each piece remeshed as quads along its grain (see
//! [`crate::retopology`]); a welded one joins each seam's two edges vertex to vertex (see
//! [`crate::weld`]); and levels of detail thin a welded surface ([`lod`]). [`skin`] binds a
//! surface to the avatar's rig. Rest geometry is never rebuilt from the drape: the pattern's 2D
//! coordinates stay the source, and the drape is only sampled.
use crate::{garment::CompiledGarment, retopology};
use glam::DVec3;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::{Add, Mul},
};

pub mod lod;
pub mod skin;

pub use crate::retopology::Point;

/// The most levels of detail after the full mesh.
pub const MAX_LODS: usize = 4;

/// How the exported mesh is made from the garment's.
#[derive(Clone, Debug, Default)]
pub struct MeshOptions<'a> {
    /// Each piece remeshed as quads of this size, metres; the simulation triangles when absent.
    pub retopology: Option<f64>,
    /// Each seam's two edges joined vertex to vertex, so the pieces are one connected mesh
    /// whose seams stay closed however it is posed. A vertex on a seam stays one vertex per
    /// piece, at one shared position, each with its own texture coordinates.
    pub weld: bool,
    /// Levels of detail after the full mesh: for each, the share of the full mesh's triangles
    /// it keeps, between 0 and 1 and falling (0.5, 0.25, …). Levels are welded.
    pub lods: Vec<f64>,
    /// The avatar's rig to skin the garment to.
    pub skin: Option<&'a skin::Skeleton>,
}

impl MeshOptions<'_> {
    /// Whether the mesh is welded: asked for, or needed by levels of detail.
    pub fn welded(&self) -> bool {
        self.weld || !self.lods.is_empty()
    }

    /// Whether these options ask for what only the game formats (glTF, FBX) hold.
    pub fn for_engines(&self) -> bool {
        !self.lods.is_empty() || self.skin.is_some()
    }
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

    /// Every seam's two edges joined vertex to vertex (see [`crate::weld`]): each point where
    /// either side has a vertex becomes a vertex of both, and the two share a position group.
    pub fn welded(garment: &CompiledGarment, triangles: &[[usize; 3]]) -> Self {
        let all = vec![true; garment.panels.len()];
        let welded = crate::weld::weld(garment, triangles, &all);
        let mut points: Vec<Point> = (0..welded.vertices)
            .map(|i| [(i, 1.), (i, 0.), (i, 0.)])
            .collect();
        points.extend(
            welded
                .added
                .iter()
                .map(|a| [(a.edge[0], 1. - a.t), (a.edge[1], a.t), (a.edge[0], 0.)]),
        );
        let pieces = garment
            .panels
            .iter()
            .zip(&welded.triangles)
            .zip(&welded.piece_added)
            .map(|((panel, triangles), added)| {
                // Only the vertices its triangles use: a triangle whose corners were merged
                // is gone.
                let mut used = vec![false; points.len()];
                for v in triangles.iter().flatten() {
                    used[*v] = true;
                }
                Piece {
                    vertices: panel
                        .vertices
                        .clone()
                        .chain(added.iter().copied())
                        .filter(|v| used[*v])
                        .collect(),
                    faces: triangles.iter().map(|t| t.to_vec()).collect(),
                }
            })
            .collect();
        Self {
            points,
            group: welded.group,
            pieces,
        }
    }

    /// The surface `options` ask for: the full mesh, before any level of detail.
    pub fn build(
        garment: &CompiledGarment,
        triangles: &[[usize; 3]],
        options: &MeshOptions,
    ) -> Result<Self, String> {
        match (options.retopology, options.welded()) {
            (Some(_), true) => Err(
                "Retopology keeps pieces apart: it cannot be welded or thinned into levels of detail"
                    .into(),
            ),
            (Some(size), false) => Self::retopologized(garment, triangles, size),
            (None, true) => Ok(Self::welded(garment, triangles)),
            (None, false) => Ok(Self::plain(garment, triangles)),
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

/// The full surface `options` ask for and then each of its levels of detail, every level on
/// the same vertices as the full surface (see [`lod::decimate`]). `x` are the garment's
/// positions, as draped.
pub fn levels(
    garment: &CompiledGarment,
    triangles: &[[usize; 3]],
    options: &MeshOptions,
    x: &[DVec3],
) -> Result<Vec<Surface>, String> {
    if options.lods.len() > MAX_LODS {
        return Err(format!("At most {MAX_LODS} levels of detail"));
    }
    let mut kept = 1.;
    for share in &options.lods {
        if !(*share > 0. && *share < kept) {
            return Err(
                "Each level of detail keeps a share of the triangles between 0 and 1, less than the level before"
                    .into(),
            );
        }
        kept = *share;
    }
    let mut out = vec![Surface::build(garment, triangles, options)?];
    if options.lods.is_empty() {
        return Ok(out);
    }
    let positions = out[0].positions(x);
    let pattern = out[0].sample(&garment.mesh.uv);
    let full = out[0].triangle_count() as f64;
    for share in &options.lods {
        // Each level is thinned from the one before, towards its share of the full mesh.
        let previous = out.last().unwrap();
        let ratio = share * full / previous.triangle_count().max(1) as f64;
        out.push(lod::decimate(previous, &positions, &pattern, ratio));
    }
    Ok(out)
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
            if options.for_engines() {
                return Err("OBJ has no levels of detail and no skin: use .glb or .fbx".into());
            }
            let obj_options = crate::obj_export::ObjOptions {
                retopology: options.retopology,
                weld: options.weld,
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
            if options.for_engines() {
                return Err(
                    "The USD export has no levels of detail and no skin: use .glb or .fbx".into(),
                );
            }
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

/// The triangles of the full mesh and of each level of detail `options` ask for, as written.
pub fn level_triangles(scene: &Scene, options: &MeshOptions) -> Result<Vec<usize>, String> {
    let triangles = crate::gltf_export::front_triangles(scene.template, scene.garment);
    Ok(levels(scene.garment, &triangles, options, &scene.state.x)?
        .iter()
        .map(Surface::triangle_count)
        .collect())
}
