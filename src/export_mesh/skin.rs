//! Skinning the draped garment to the avatar's rig, for game engines.
//!
//! The avatar has a skeleton and skin weights ([`crate::avatar_rig`]) and is posed by linear
//! blend skinning: a posed vertex is the weighted sum of its rest position moved by each of
//! its bones. The garment has no weights of its own, so each of its vertices takes those of
//! the point of the posed body nearest to it (the weights of that triangle's corners, blended),
//! smoothed a little over the cloth so that neighbours do not follow different limbs. The
//! four largest weights are kept and made to sum to one, as engines expect.
//!
//! A skinned mesh is stored in the skeleton's rest pose. The garment was draped on the posed
//! body, so its rest position is found by undoing the skinning: with weights `w` and bone
//! transforms `T` from rest to pose, the draped point is `(Σ w T) rest`, and `Σ w T` is
//! inverted. Skinning the stored mesh by the same pose then gives the drape back exactly. In
//! any other pose the garment follows the body rigidly blended, as game clothing does: it is
//! not simulated there.
use super::Surface;
use crate::{
    avatar::{MeshCollider, SurfaceMesh},
    avatar_rig::Rig,
    fitting::{AvatarPose, FittingProject},
    garment::CompiledGarment,
};
use glam::{DAffine3, DMat3, DQuat, DVec3};
use std::sync::Arc;

/// Bones a skinned vertex follows.
pub const INFLUENCES: usize = 4;
/// Rounds of smoothing of the garment's weights over its own mesh.
const SMOOTHING_ROUNDS: usize = 2;

/// The avatar's skeleton with the pose the garment was draped in.
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub rig: Rig,
    /// The avatar at rest, with the rig's weights by vertex.
    pub rest: SurfaceMesh,
    /// Each bone's transform from rest to the pose.
    pub transforms: Vec<DAffine3>,
}

/// A surface bound to a skeleton.
#[derive(Clone, Debug)]
pub struct Skin {
    /// Each vertex's bones and weights, largest first, summing to one; unused places have
    /// weight zero on bone 0.
    pub weights: Vec<[(usize, f64); INFLUENCES]>,
    /// Each vertex's position in the skeleton's rest pose.
    pub rest: Vec<DVec3>,
}

impl Skeleton {
    /// The skeleton of a project's avatar in the pose it stands in.
    pub fn of_project(project: &FittingProject) -> Result<Self, String> {
        if project.avatar_removed {
            return Err("The avatar was deleted: there is no rig to skin the garment to".into());
        }
        let rest = SurfaceMesh::load_obj(&project.avatar_path)?;
        let pose = match &project.avatar_pose {
            Some(pose) => pose.clone(),
            None => AvatarPose::from_sidecar(&project.avatar_path)?,
        };
        let rig = pose.rig(&rest)?;
        let transforms = rig.transforms(|bone| pose.pose.rotation(bone));
        Ok(Self {
            rig,
            rest,
            transforms,
        })
    }

    /// The avatar in the pose.
    pub fn posed(&self) -> SurfaceMesh {
        self.rig.skin(&self.rest, &self.transforms)
    }

    /// Each bone's rotation in the pose about its own head, relative to its parent.
    pub fn local_rotations(&self) -> Vec<DQuat> {
        self.rig
            .bones
            .iter()
            .enumerate()
            .map(|(k, bone)| {
                let own = self.transforms[k].matrix3;
                let local = match bone.parent {
                    Some(p) => self.transforms[p].matrix3.inverse() * own,
                    None => own,
                };
                DQuat::from_mat3(&local).normalize()
            })
            .collect()
    }

    /// The avatar's own weights, cut to [`INFLUENCES`] bones a vertex.
    pub fn avatar_weights(&self) -> Vec<[(usize, f64); INFLUENCES]> {
        let bones = self.rig.bones.len();
        let mut dense = vec![0.; bones];
        self.rig
            .weights
            .iter()
            .map(|list| {
                dense.fill(0.);
                for (bone, w) in list {
                    dense[*bone] += *w;
                }
                strongest(&dense)
            })
            .collect()
    }
}

/// The [`INFLUENCES`] largest of `dense` (one weight per bone), made to sum to one.
fn strongest(dense: &[f64]) -> [(usize, f64); INFLUENCES] {
    let mut order: Vec<usize> = (0..dense.len()).filter(|b| dense[*b] > 0.).collect();
    order.sort_by(|a, b| dense[*b].total_cmp(&dense[*a]).then(a.cmp(b)));
    order.truncate(INFLUENCES);
    let sum: f64 = order.iter().map(|b| dense[*b]).sum();
    let mut out = [(0, 0.); INFLUENCES];
    if sum <= 0. {
        // Nothing to follow: the root.
        out[0] = (0, 1.);
        return out;
    }
    for (place, bone) in out.iter_mut().zip(order) {
        *place = (bone, dense[bone] / sum);
    }
    out
}

/// Weights of `p` in the triangle `t`, `p` being on it.
fn barycentric(t: [DVec3; 3], p: DVec3) -> [f64; 3] {
    let (u, v, w) = (t[1] - t[0], t[2] - t[0], p - t[0]);
    let (uu, uv, vv) = (u.dot(u), u.dot(v), v.dot(v));
    let (wu, wv) = (w.dot(u), w.dot(v));
    let det = uu * vv - uv * uv;
    if det.abs() < 1e-300 {
        return [1., 0., 0.];
    }
    let b = ((vv * wu - uv * wv) / det).clamp(0., 1.);
    let c = ((uu * wv - uv * wu) / det).clamp(0., 1. - b);
    [1. - b - c, b, c]
}

/// One weight per bone for each of the garment's vertices at `x`: those of the nearest point
/// of the posed body, smoothed over the garment's mesh.
pub fn garment_weights(
    skeleton: &Skeleton,
    garment: &CompiledGarment,
    x: &[DVec3],
) -> Result<Vec<Vec<f64>>, String> {
    let bones = skeleton.rig.bones.len();
    if skeleton.rig.weights.len() != skeleton.rest.vertices.len() {
        return Err("The rig's weights do not match the avatar".into());
    }
    let body = Arc::new(skeleton.posed());
    let nearest = MeshCollider::new(body.clone(), 1.)?;
    let mut weights: Vec<Vec<f64>> = x
        .iter()
        .map(|p| {
            let (point, triangle, _) = nearest.nearest_point(*p);
            let corners = body.triangles[triangle];
            let share = barycentric(corners.map(|v| body.vertices[v]), point);
            let mut dense = vec![0.; bones];
            for (v, s) in corners.iter().zip(share) {
                for (bone, w) in &skeleton.rig.weights[*v] {
                    dense[*bone] += s * *w;
                }
            }
            dense
        })
        .collect();
    let mut near: Vec<Vec<usize>> = vec![vec![]; x.len()];
    for t in &garment.mesh.triangles {
        let [a, b, c] = t.vertices;
        for (u, v) in [(a, b), (b, c), (c, a)] {
            near[u].push(v);
            near[v].push(u);
        }
    }
    for list in &mut near {
        list.sort_unstable();
        list.dedup();
    }
    for _ in 0..SMOOTHING_ROUNDS {
        let before = weights.clone();
        for (i, list) in near.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            for bone in 0..bones {
                let mean: f64 =
                    list.iter().map(|j| before[*j][bone]).sum::<f64>() / list.len() as f64;
                weights[i][bone] = 0.5 * before[i][bone] + 0.5 * mean;
            }
        }
    }
    Ok(weights)
}

/// Bind `surface` (of `garment`, draped at the garment's `x`) to the skeleton.
pub fn bind(
    skeleton: &Skeleton,
    garment: &CompiledGarment,
    surface: &Surface,
    x: &[DVec3],
) -> Result<Skin, String> {
    let bones = skeleton.rig.bones.len();
    let per_vertex = garment_weights(skeleton, garment, x)?;
    // The vertices of a group are one point: they share the mean of their weights, so the two
    // sides of a welded seam move as one.
    let groups = surface.group.iter().copied().max().map_or(0, |g| g + 1);
    let mut sum = vec![vec![0.; bones]; groups];
    for (point, g) in surface.points.iter().zip(&surface.group) {
        for (v, share) in point {
            if *share == 0. {
                continue;
            }
            for (total, w) in sum[*g].iter_mut().zip(&per_vertex[*v]) {
                *total += share * w;
            }
        }
    }
    let by_group: Vec<[(usize, f64); INFLUENCES]> = sum.iter().map(|d| strongest(d)).collect();
    let weights: Vec<[(usize, f64); INFLUENCES]> =
        surface.group.iter().map(|g| by_group[*g]).collect();
    let rest = surface
        .positions(x)
        .iter()
        .zip(&weights)
        .map(|(p, w)| {
            let mut matrix = DMat3::ZERO;
            let mut translation = DVec3::ZERO;
            for (bone, share) in w {
                matrix += skeleton.transforms[*bone].matrix3 * *share;
                translation += skeleton.transforms[*bone].translation * *share;
            }
            // A blend of rigid motions is not rigid and can flatten; then the strongest
            // bone alone is undone.
            let blend = if matrix.determinant().abs() > 1e-6 {
                DAffine3 {
                    matrix3: matrix,
                    translation,
                }
            } else {
                skeleton.transforms[w[0].0]
            };
            blend.inverse().transform_point3(*p)
        })
        .collect();
    Ok(Skin { weights, rest })
}

/// `rest` skinned by `transforms` with `weights`: the check that a skin gives the drape back.
pub fn skinned(
    rest: &[DVec3],
    weights: &[[(usize, f64); INFLUENCES]],
    transforms: &[DAffine3],
) -> Vec<DVec3> {
    rest.iter()
        .zip(weights)
        .map(|(p, w)| {
            w.iter()
                .map(|(bone, share)| transforms[*bone].transform_point3(*p) * *share)
                .sum()
        })
        .collect()
}
