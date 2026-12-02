//! Pure-CPU collision-free 3D arrangement and OGC separation over [`MeshCollider`] and
//! [`crate::vbd::VbdSolver`].
//!
//! Everything here adjusts only transient 3D starting positions (`State.x`); 2D pattern
//! coordinates in metres remain untouched as the material rest geometry.
use crate::{
    avatar::{MeshCollider, SurfaceMesh, diagnostics::check_vbd_initialization},
    avatar_landmarks,
    garment::{CompiledGarment, GarmentTemplate, seam::BoundaryRef, transfer::closest_on_triangle},
    model::State,
    ogc::geometry::segment_triangle,
    vbd::VbdSolver,
};
use glam::{DVec2, DVec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
    sync::Arc,
};

/// Minimum open seam 3D gap (metres) that triggers the gentle implicit seam stiffness ramp.
pub const SEAM_RAMP_GAP_THRESHOLD_M: f64 = 0.05;

/// Implicit seam stiffness ramp stages `(min_elapsed_sim_s, stiffness_scale)`.
///
/// Always scales the existing implicit sewing objective (`CompiledSeam.stiffness`) and returns
/// to `1.0` before any rest check; zero post-Newton position projections are added.
pub const SEAM_RAMP_STAGES: [(f64, f64); 3] = [(0.0, 0.25), (0.35, 0.60), (0.75, 1.0)];

/// Options for collision-free arrangement and OGC separation.
#[derive(Clone, Copy, Debug)]
pub struct ArrangeOptions {
    /// Minimum separation from the avatar surface, metres.
    pub avatar_clearance_m: f64,
    /// Minimum separation between non-excluded cloth surfaces, metres.
    pub cloth_clearance_m: f64,
    /// OGC contact radius used for clearance sizing, metres.
    pub contact_radius_m: f64,
    /// Maximum separation iterations per attempt.
    pub max_iterations: usize,
    /// Maximum local clearance retries when `VbdSolver::new` reports a remaining conflict.
    pub max_retries: usize,
}

impl ArrangeOptions {
    pub fn from_contact_radius(radius: f64) -> Self {
        let r = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            0.003
        };
        Self {
            avatar_clearance_m: (2.0 * r + 0.003).max(0.008),
            cloth_clearance_m: (2.0 * r + 0.002).max(0.006),
            contact_radius_m: r,
            max_iterations: 16,
            max_retries: 4,
        }
    }
}

impl Default for ArrangeOptions {
    fn default() -> Self {
        Self::from_contact_radius(0.003)
    }
}

/// Summary of an OGC separation pass.
#[derive(Clone, Debug, Default)]
pub struct SeparateReport {
    pub moved_panels: Vec<String>,
    pub iterations: usize,
    pub retries: usize,
    pub cleared: bool,
}

/// Whether the garment currently has an active seam whose 3D gap exceeds
/// [`SEAM_RAMP_GAP_THRESHOLD_M`].
pub fn needs_seam_ramp(garment: &CompiledGarment, x: &[DVec3]) -> bool {
    garment
        .seams
        .iter()
        .any(|s| s.max_gap(x) > SEAM_RAMP_GAP_THRESHOLD_M)
}

/// Stage index (`0..SEAM_RAMP_STAGES.len()`) and stiffness scale for `elapsed_sim_s` simulated
/// seconds into a simulation of total planned wall/sim budget `budget_s`.
pub fn seam_ramp_stage(elapsed_sim_s: f64, budget_s: f64) -> (usize, f64) {
    let elapsed = elapsed_sim_s.max(0.0);
    let t1 = SEAM_RAMP_STAGES[1].0.min((budget_s * 0.25).max(0.05));
    let t2 = SEAM_RAMP_STAGES[2].0.min((budget_s * 0.55).max(0.10));
    if elapsed >= t2 {
        (2, SEAM_RAMP_STAGES[2].1)
    } else if elapsed >= t1 {
        (1, SEAM_RAMP_STAGES[1].1)
    } else {
        (0, SEAM_RAMP_STAGES[0].1)
    }
}

/// Return a clone of `garment` whose compiled seam stiffnesses equal `base_stiffnesses[i] * scale`
/// (clamped to positive finite values), keeping all rest geometry and topology identical.
pub fn scale_garment_seams(
    garment: &CompiledGarment,
    base_stiffnesses: &[f64],
    scale: f64,
) -> CompiledGarment {
    let mut out = garment.clone();
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    for (seam, &base) in out.seams.iter_mut().zip(base_stiffnesses) {
        seam.stiffness = (base * s).max(1.0);
    }
    out
}

// ---------------------------------------------------------------------------------------
// Shared geometry helpers
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Aabb {
    lo: DVec3,
    hi: DVec3,
}

impl Aabb {
    fn from_points(pts: impl IntoIterator<Item = DVec3>) -> Self {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        for p in pts {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        Self { lo, hi }
    }

    fn inflate(self, m: f64) -> Self {
        Self {
            lo: self.lo - DVec3::splat(m),
            hi: self.hi + DVec3::splat(m),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.lo.x <= other.hi.x
            && other.lo.x <= self.hi.x
            && self.lo.y <= other.hi.y
            && other.lo.y <= self.hi.y
            && self.lo.z <= other.hi.z
            && other.lo.z <= self.hi.z
    }

    fn contains(self, p: DVec3) -> bool {
        p.x >= self.lo.x
            && p.x <= self.hi.x
            && p.y >= self.lo.y
            && p.y <= self.hi.y
            && p.z >= self.lo.z
            && p.z <= self.hi.z
    }
}

fn body_bounds(surface: &SurfaceMesh) -> Option<(f64, f64, f64)> {
    let mut body = vec![false; surface.vertices.len()];
    for t in &surface.triangles {
        let p = t.map(|i| surface.vertices[i]);
        let longest = (0..3)
            .map(|k| p[k].distance(p[(k + 1) % 3]))
            .fold(0.0, f64::max);
        if longest < 0.5 {
            for &i in t {
                body[i] = true;
            }
        }
    }
    let (mut lo, mut hi, mut sum_x, mut count) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, 0usize);
    for (p, &b) in surface.vertices.iter().zip(&body) {
        if b {
            lo = lo.min(p.y);
            hi = hi.max(p.y);
            sum_x += p.x;
            count += 1;
        }
    }
    if count == 0 || !lo.is_finite() || !hi.is_finite() || hi - lo < 0.5 {
        return None;
    }
    Some((lo, hi, sum_x / count as f64))
}

fn outward_reference(p: DVec3, axis: DVec3, collider: Option<&MeshCollider>) -> DVec3 {
    if let Some(c) = collider
        && !c.surface.vertices.is_empty()
    {
        let (nearest, _, face_normal) = c.nearest_point(p);
        let delta = p - nearest;
        if delta.length_squared() > 1e-10 {
            let d_signed = c.signed_distance(p);
            let dir = delta.normalize();
            return if d_signed < 0.0 { -dir } else { dir };
        }
        if face_normal.length_squared() > 1e-10 {
            return face_normal.normalize();
        }
    }
    let mut radial = p - axis;
    radial.y = 0.0;
    radial.normalize_or(DVec3::Z)
}

/// Coherent outward-facing smoothed vertex normals for one panel (`range`).
/// Returns `(vertex_normals_for_range_offset, face_normals_for_range_triangles)`.
fn panel_outward_normals(
    garment: &CompiledGarment,
    x: &[DVec3],
    panel_idx: usize,
    axis: DVec3,
    collider: Option<&MeshCollider>,
) -> (Vec<DVec3>, Vec<DVec3>) {
    let range = &garment.panels[panel_idx];
    let v_start = range.vertices.start;
    let v_len = range.vertices.len();
    let tris = &garment.mesh.triangles[range.triangles.clone()];
    let mut raw_fn: Vec<DVec3> = Vec::with_capacity(tris.len());
    let mut vote = 0.0;
    for t in tris {
        let [a, b, c] = t.vertices.map(|v| x[v]);
        let n = (b - a).cross(c - a);
        let centre = (a + b + c) / 3.0;
        let out = outward_reference(centre, axis, collider);
        vote += n.dot(out);
        raw_fn.push(n);
    }
    let sign = if vote < 0.0 { -1.0 } else { 1.0 };
    let mut v_norm = vec![DVec3::ZERO; v_len];
    let mut f_norm = Vec::with_capacity(tris.len());
    let mut rings: Vec<Vec<usize>> = vec![Vec::new(); v_len];
    for (t, n) in tris.iter().zip(raw_fn) {
        let oriented = n * sign;
        f_norm.push(oriented.normalize_or_zero());
        let local = t.vertices.map(|v| v - v_start);
        for k in 0..3 {
            let lv = local[k];
            if lv < v_len {
                v_norm[lv] += oriented;
                rings[lv].push(local[(k + 1) % 3]);
                rings[lv].push(local[(k + 2) % 3]);
            }
        }
    }
    for (lv, n) in v_norm.iter_mut().enumerate() {
        let fallback = outward_reference(x[v_start + lv], axis, collider);
        *n = n.normalize_or(fallback);
    }
    for r in &mut rings {
        r.sort_unstable();
        r.dedup();
    }
    // Two smoothing passes keep normals consistent across draped folds.
    for _ in 0..2 {
        let prev = v_norm.clone();
        for (lv, n) in v_norm.iter_mut().enumerate() {
            let mut sum = prev[lv] * 2.0;
            for &nb in &rings[lv] {
                if nb < prev.len() {
                    sum += prev[nb];
                }
            }
            *n = sum.normalize_or(prev[lv]);
        }
    }
    (v_norm, f_norm)
}

fn dist2_point_segment_2d(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 1e-24 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = a + ab * t;
    (p.distance_squared(q), t)
}

/// Exact 2D Euclidean distance from `q` to triangle `[a, b, c]`, plus unclamped barycentric
/// coordinates `[w0, w1, w2]` and clamped barycentric coordinates `[c0, c1, c2]`.
fn locate_2d(q: DVec2, [a, b, c]: [DVec2; 3]) -> Option<(f64, [f64; 3], [f64; 3])> {
    let (e0, e1, e2) = (b - a, c - a, q - a);
    let det = e0.perp_dot(e1);
    if !det.is_finite() || det.abs() < 1e-14 {
        return None;
    }
    let wb = e2.perp_dot(e1) / det;
    let wc = e0.perp_dot(e2) / det;
    let wa = 1.0 - wb - wc;
    let unclamped = [wa, wb, wc];
    if wa >= -1e-9 && wb >= -1e-9 && wc >= -1e-9 {
        let clamped = unclamped.map(|w| w.clamp(0.0, 1.0));
        let sum = clamped[0] + clamped[1] + clamped[2];
        let clamped = if sum > 0.0 {
            clamped.map(|w| w / sum)
        } else {
            [1.0 / 3.0; 3]
        };
        return Some((0.0, unclamped, clamped));
    }
    let (d0, t0) = dist2_point_segment_2d(q, a, b);
    let (d1, t1) = dist2_point_segment_2d(q, b, c);
    let (d2, t2) = dist2_point_segment_2d(q, c, a);
    let (d2_min, clamped) = if d0 <= d1 && d0 <= d2 {
        (d0, [1.0 - t0, t0, 0.0])
    } else if d1 <= d2 {
        (d1, [0.0, 1.0 - t1, t1])
    } else {
        (d2, [t2, 0.0, 1.0 - t2])
    };
    Some((d2_min.sqrt(), unclamped, clamped))
}

// ---------------------------------------------------------------------------------------
// Lay::Over — patch pockets and plackets without fallback teleports
// ---------------------------------------------------------------------------------------

/// Project every vertex of `piece` onto `host` in 2D `(u, v)` rest space (smoothly extrapolating
/// off the nearest valid host triangle when slightly overhanging), offset along the smoothed
/// outward host normal, and lift clear of host folds and `collider`.
#[allow(clippy::too_many_arguments)]
pub fn lay_over(
    garment: &CompiledGarment,
    x: &[DVec3],
    piece: &str,
    host: &str,
    offset: DVec2,
    along: DVec2,
    clearance: f64,
    axis: DVec3,
    collider: Option<&MeshCollider>,
) -> Vec<(usize, DVec3)> {
    let Some(range) = garment.panels.iter().find(|p| p.id == piece) else {
        return vec![];
    };
    let Some(host_idx) = garment.panels.iter().position(|p| p.id == host) else {
        return vec![];
    };
    let host_range = &garment.panels[host_idx];
    if host_range.triangles.is_empty() {
        return vec![];
    }
    let (host_v_normals, host_f_normals) =
        panel_outward_normals(garment, x, host_idx, axis, collider);
    let host_v_start = host_range.vertices.start;
    let host_tris = &garment.mesh.triangles[host_range.triangles.clone()];
    let host_uv_tris: Vec<([usize; 3], [DVec2; 3])> = host_tris
        .iter()
        .map(|t| (t.vertices, t.vertices.map(|v| garment.mesh.uv[v])))
        .collect();
    let vertices: Vec<usize> = range.vertices.clone().collect();
    let perp = DVec2::new(-along.y, along.x);
    let clearance = clearance.max(0.004);
    let avatar_margin = clearance.max(0.008);

    let mut positions: Vec<DVec3> = Vec::with_capacity(vertices.len());
    let mut normals: Vec<DVec3> = Vec::with_capacity(vertices.len());

    for &v in &vertices {
        let uv = garment.mesh.uv[v];
        let q_uv = offset + along * uv.x + perp * uv.y;
        let mut best: Option<(f64, usize, [f64; 3], [f64; 3])> = None;
        for (ti, (_, uv_tri)) in host_uv_tris.iter().enumerate() {
            let Some((d, unclamped, clamped)) = locate_2d(q_uv, *uv_tri) else {
                continue;
            };
            if best.is_none_or(|(bd, ..)| d < bd) {
                best = Some((d, ti, unclamped, clamped));
                if d == 0.0 {
                    break;
                }
            }
        }
        let Some((dist_2d, ti, unclamped, clamped)) = best else {
            return vec![];
        };
        let verts = host_uv_tris[ti].0;
        let p_clamped =
            x[verts[0]] * clamped[0] + x[verts[1]] * clamped[1] + x[verts[2]] * clamped[2];
        let p_host = if dist_2d <= 1e-9 {
            x[verts[0]] * unclamped[0] + x[verts[1]] * unclamped[1] + x[verts[2]] * unclamped[2]
        } else {
            let p_extrap = x[verts[0]] * unclamped[0]
                + x[verts[1]] * unclamped[1]
                + x[verts[2]] * unclamped[2];
            if p_extrap.is_finite() && p_extrap.distance(p_clamped) <= 2.5 * dist_2d + 0.015 {
                p_extrap
            } else {
                // Bounded tangential extrapolation in the triangle plane when a boundary sliver
                // would amplify affine extrapolation.
                let uv_tri = host_uv_tris[ti].1;
                let uv_clamped =
                    uv_tri[0] * clamped[0] + uv_tri[1] * clamped[1] + uv_tri[2] * clamped[2];
                let duv = q_uv - uv_clamped;
                let e1_2d = uv_tri[1] - uv_tri[0];
                let e2_2d = uv_tri[2] - uv_tri[0];
                let e1_3d = x[verts[1]] - x[verts[0]];
                let e2_3d = x[verts[2]] - x[verts[0]];
                let det = e1_2d.perp_dot(e2_2d);
                let step = if det.abs() > 1e-14 {
                    let s1 = duv.perp_dot(e2_2d) / det;
                    let s2 = e1_2d.perp_dot(duv) / det;
                    let raw = e1_3d * s1 + e2_3d * s2;
                    let len = raw.length();
                    if len > 1e-12 {
                        raw * (dist_2d / len).min(1.5)
                    } else {
                        DVec3::ZERO
                    }
                } else {
                    DVec3::ZERO
                };
                p_clamped + step
            }
        };
        let n_blend = host_v_normals[verts[0] - host_v_start] * clamped[0]
            + host_v_normals[verts[1] - host_v_start] * clamped[1]
            + host_v_normals[verts[2] - host_v_start] * clamped[2];
        let fallback_n = if host_f_normals[ti].length_squared() > 1e-10 {
            host_f_normals[ti]
        } else {
            outward_reference(p_host, axis, collider)
        };
        let n_host = n_blend.normalize_or(fallback_n);
        let mut pos = p_host + n_host * clearance;
        if let Some(c) = collider
            && !c.surface.vertices.is_empty()
        {
            pos = c.lift_outside(pos, avatar_margin);
        }
        positions.push(pos);
        normals.push(n_host);
    }

    // Polish against host folds, convex bust/chest curvature, and collider chordal hits.
    let host_3d_tris: Vec<([DVec3; 3], Aabb)> = host_tris
        .iter()
        .map(|t| {
            let pts = t.vertices.map(|v| x[v]);
            (pts, Aabb::from_points(pts).inflate(clearance * 1.5))
        })
        .collect();
    let v_start = range.vertices.start;
    let piece_tris = &garment.mesh.triangles[range.triangles.clone()];

    let min_host_dist = |p: DVec3| -> (f64, DVec3) {
        let mut best_d2 = f64::INFINITY;
        let mut best_q = p;
        for (pts, aabb) in &host_3d_tris {
            if !aabb.contains(p) {
                continue;
            }
            let q = closest_on_triangle(p, *pts);
            let d2 = p.distance_squared(q);
            if d2 < best_d2 {
                best_d2 = d2;
                best_q = q;
            }
        }
        (best_d2.sqrt(), best_q)
    };

    for _ in 0..4 {
        let mut moved = false;
        // 1. Vertex clearance from host triangles & collider.
        for (k, pos) in positions.iter_mut().enumerate() {
            let (d, q) = min_host_dist(*pos);
            if d < clearance * 0.92 {
                let away = (*pos - q).normalize_or(normals[k]);
                let dir = if away.dot(normals[k]) >= 0.0 {
                    normals[k]
                } else {
                    away
                };
                *pos += dir * (clearance - d);
                moved = true;
            }
            if let Some(c) = collider
                && !c.surface.vertices.is_empty()
            {
                let lifted = c.lift_outside(*pos, avatar_margin);
                if lifted.distance_squared(*pos) > 1e-10 {
                    *pos = lifted;
                    moved = true;
                }
            }
        }
        // 2. Chordal midpoint/centroid lift across curved host or avatar surfaces.
        let mut bump = vec![0.0_f64; positions.len()];
        for t in piece_tris {
            let local = t.vertices.map(|v| v - v_start);
            let pts = local.map(|i| positions[i]);
            let samples: [(DVec3, &[usize]); 4] = [
                ((pts[0] + pts[1]) * 0.5, &[local[0], local[1]]),
                ((pts[1] + pts[2]) * 0.5, &[local[1], local[2]]),
                ((pts[2] + pts[0]) * 0.5, &[local[2], local[0]]),
                ((pts[0] + pts[1] + pts[2]) / 3.0, &local),
            ];
            for (q, idxs) in samples {
                let (d_host, _) = min_host_dist(q);
                let mut need = (clearance * 0.65 - d_host).max(0.0);
                if let Some(c) = collider
                    && !c.surface.vertices.is_empty()
                {
                    let d_av = c.signed_distance(q);
                    need = need.max((avatar_margin * 0.85 - d_av).max(0.0));
                }
                if need > 1e-5 {
                    for &idx in idxs {
                        bump[idx] = bump[idx].max(need);
                    }
                }
            }
        }
        for (k, b) in bump.into_iter().enumerate() {
            if b > 1e-5 {
                positions[k] += normals[k] * b;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    vertices.into_iter().zip(positions).collect()
}

/// Gently lift any vertex or triangle chord of a remeshed draped panel (`panel`) that dipped
/// closer than `trigger_margin` to `collider` up to `target_margin`, leaving the rest of the
/// drape untouched. Prevents sub-millimetre retriangulation chords (e.g. after adding an
/// internal stitching line for a patch pocket) from tripping OGC initial intersection.
pub fn lift_remeshed_panel_clear(
    garment: &CompiledGarment,
    x: &mut [DVec3],
    panel: &str,
    collider: &MeshCollider,
    trigger_margin: f64,
    target_margin: f64,
) -> bool {
    if collider.surface.vertices.is_empty() {
        return false;
    }
    let Some(range) = garment.panels.iter().find(|p| p.id == panel) else {
        return false;
    };
    let v_start = range.vertices.start;
    let v_len = range.vertices.len();
    let mut changed = false;
    for _ in 0..4 {
        let mut iter_changed = false;
        for v in range.vertices.clone() {
            if collider.signed_distance(x[v]) < trigger_margin {
                x[v] = collider.lift_outside(x[v], target_margin);
                iter_changed = true;
            }
        }
        let mut push = vec![DVec3::ZERO; v_len];
        for t in &garment.mesh.triangles[range.triangles.clone()] {
            let local = t.vertices.map(|v| v - v_start);
            let pts = t.vertices.map(|v| x[v]);
            let samples: [(DVec3, &[usize]); 4] = [
                ((pts[0] + pts[1]) * 0.5, &[local[0], local[1]]),
                ((pts[1] + pts[2]) * 0.5, &[local[1], local[2]]),
                ((pts[2] + pts[0]) * 0.5, &[local[2], local[0]]),
                ((pts[0] + pts[1] + pts[2]) / 3.0, &local),
            ];
            for (q, idxs) in samples {
                if collider.signed_distance(q) < trigger_margin {
                    let delta = collider.lift_outside(q, target_margin) - q;
                    for &idx in idxs {
                        if delta.length_squared() > push[idx].length_squared() {
                            push[idx] = delta;
                        }
                    }
                }
            }
        }
        for (lv, delta) in push.into_iter().enumerate() {
            if delta.length_squared() > 1e-12 {
                x[v_start + lv] = collider.lift_outside(x[v_start + lv] + delta, target_margin);
                iter_changed = true;
            }
        }
        changed |= iter_changed;
        if !iter_changed {
            break;
        }
    }
    changed
}

// ---------------------------------------------------------------------------------------
// Lay::Up — collider-aware neck/collarbone elliptical frustum
// ---------------------------------------------------------------------------------------

/// Each segment of a chain on the drape, in chain order: its cloth points and rest length.
pub(crate) fn chain_runs(
    garment: &CompiledGarment,
    x: &[DVec3],
    chain: &[BoundaryRef],
    starts: &[DVec2],
) -> Vec<(Vec<DVec3>, f64)> {
    let uv = &garment.mesh.uv;
    chain
        .iter()
        .zip(starts)
        .filter_map(|(r, start)| {
            let range = garment.panels.iter().find(|p| p.id == r.panel)?;
            let mut run = range.boundaries.get(r.edge.as_ref()?)?.clone();
            if run.len() > 1
                && uv[run[run.len() - 1]].distance(*start) < uv[run[0]].distance(*start)
            {
                run.reverse();
            }
            if r.reversed {
                run.reverse();
            }
            let rest = run.windows(2).map(|w| uv[w[0]].distance(uv[w[1]])).sum();
            Some((run.iter().map(|v| x[*v]).collect(), rest))
        })
        .collect()
}

fn at_share(points: &[DVec3], t: f64) -> DVec3 {
    let total: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = t.clamp(0.0, 1.0) * total;
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d {
            return if d > 0.0 {
                w[0].lerp(w[1], left / d)
            } else {
                w[0]
            };
        }
        left -= d;
    }
    points.last().copied().unwrap_or(DVec3::ZERO)
}

fn on_chain(runs: &[(Vec<DVec3>, f64)], s: f64) -> DVec3 {
    let mut left = s.max(0.0);
    for (k, (run, rest)) in runs.iter().enumerate() {
        if left <= *rest || k + 1 == runs.len() {
            return at_share(run, if *rest > 0.0 { left / rest } else { 0.0 });
        }
        left -= rest;
    }
    DVec3::ZERO
}

fn wrap_angle_diff(mut d: f64) -> f64 {
    while d > std::f64::consts::PI {
        d -= TAU;
    }
    while d <= -std::f64::consts::PI {
        d += TAU;
    }
    d
}

struct NeckProfile {
    /// Fixed neck axis in XZ (metres).
    cx: f64,
    cz: f64,
    /// Height of the narrowest mid-neck section, metres.
    mid_y: f64,
    /// Body vertical bounds `(lo, hi)` and height scale (`height / 1.75`).
    body_lo: f64,
    body_h: f64,
    scale: f64,
    /// Sampled `(y, section_centre_xz)` slices along the upper torso and neck so outward
    /// rays always start strictly inside the body cross-section.
    slices: Vec<(f64, DVec2)>,
}

impl NeckProfile {
    fn estimate(collider: &MeshCollider, chain_centre: DVec3) -> Option<Self> {
        let (body_lo, body_hi, body_cx) = body_bounds(&collider.surface)?;
        let body_h = body_hi - body_lo;
        let scale = (body_h / 1.75).clamp(0.45, 1.5);
        // Only treat as a neck if the chain sits in the upper torso / neck band.
        if chain_centre.y < body_lo + 0.62 * body_h {
            return None;
        }
        let mut best_neck: Option<(f64, f64, f64, f64)> = None; // (length, cx, cz, y)
        let mut slices = Vec::new();
        for k in 0..=16 {
            let h = 0.72 + (k as f64) * 0.01125; // 0.72 .. 0.90
            let y = body_lo + h * body_h;
            let secs =
                avatar_landmarks::sections(&collider.surface, DVec3::new(0.0, y, 0.0), DVec3::Y);
            let target_x = body_cx;
            // Pick central section loop (neck or upper torso), excluding separated arm loops.
            let central = secs
                .into_iter()
                .filter(|s| (s.centre.x - target_x).abs() < 0.14 * body_h)
                .min_by(|a, b| {
                    (a.centre.x - target_x)
                        .abs()
                        .total_cmp(&(b.centre.x - target_x).abs())
                });
            if let Some(sec) = central {
                slices.push((y, DVec2::new(sec.centre.x, sec.centre.z)));
                if (0.815..=0.875).contains(&h)
                    && (0.16 * scale..=0.70 * scale).contains(&sec.length)
                    && best_neck.is_none_or(|(len, ..)| sec.length < len)
                {
                    best_neck = Some((sec.length, sec.centre.x, sec.centre.z, y));
                }
            }
        }
        let (_, cx, cz, mid_y) = best_neck?;
        Some(Self {
            cx,
            cz,
            mid_y,
            body_lo,
            body_h,
            scale,
            slices,
        })
    }

    fn inner_origin_xz(&self, y: f64) -> DVec2 {
        if self.slices.is_empty() {
            return DVec2::new(self.cx, self.cz);
        }
        if y <= self.slices[0].0 {
            return self.slices[0].1;
        }
        if y >= self.slices[self.slices.len() - 1].0 {
            return self.slices[self.slices.len() - 1].1;
        }
        for w in self.slices.windows(2) {
            if y >= w[0].0 && y <= w[1].0 {
                let t = ((y - w[0].0) / (w[1].0 - w[0].0).max(1e-9)).clamp(0.0, 1.0);
                return w[0].1.lerp(w[1].1, t);
            }
        }
        DVec2::new(self.cx, self.cz)
    }

    /// Outermost neck/upper-torso skin radius measured radially from `(self.cx, self.cz)`
    /// in horizontal direction `theta` at height `y`, ignoring distant limbs.
    fn skin_radius(&self, collider: &MeshCollider, y: f64, theta: f64) -> f64 {
        let dir = DVec3::new(theta.cos(), 0.0, theta.sin());
        let axis_p = DVec3::new(self.cx, y, self.cz);
        let inner_xz = self.inner_origin_xz(y);
        let inner = DVec3::new(inner_xz.x, y, inner_xz.y);
        let max_r = 0.24 * self.scale;
        let mut r_best = 0.0_f64;

        // 1. Outward ray from strictly inside the neck/torso section avoids hitting arms.
        let r_out = collider.first_hit(inner, dir, max_r).map(|(t, _)| {
            let hit = inner + dir * t;
            (hit - axis_p).dot(dir).max(0.0)
        });
        if let Some(r) = r_out {
            r_best = r_best.max(r);
        }

        // 2. Inward ray from a tight outer shell captures local folds/chin/trapezius overhangs
        //    without latching onto distant arms.
        let shell_r = r_out.map_or(0.18 * self.scale, |r| (r + 0.065 * self.scale).min(max_r));
        let outer = axis_p + dir * shell_r;
        if let Some((t, _)) = collider.first_hit(outer, -dir, shell_r) {
            let r_in = (shell_r - t).max(0.0);
            if r_out.is_none_or(|r| r_in <= r + 0.065 * self.scale) {
                r_best = r_best.max(r_in);
            }
        }
        r_best
    }

    /// Conservative skin radius over a small `(y, theta)` stencil so collar triangle chords also
    /// stay outside the neck, trapezius and jawline.
    fn skin_radius_stencil(&self, collider: &MeshCollider, y: f64, theta: f64) -> f64 {
        let mut r = 0.0_f64;
        for dy in [-0.008, 0.0, 0.008] {
            for dth in [-0.08, 0.0, 0.08] {
                r = r.max(self.skin_radius(collider, y + dy, theta + dth));
            }
        }
        r
    }
}

/// Lay a standing strip (`Lay::Up`, e.g. `band_collar`) along `chain`.
///
/// Replaces blind `+Y` extrusion and linear inter-panel chords with a collider-aware neck
/// elliptical frustum that clears the avatar's neck/trapezius and existing bodice edges in
/// both flat (`FRONT_Z`/`BACK_Z`) and draped states.
#[allow(clippy::too_many_arguments)]
pub fn lay_up(
    garment: &CompiledGarment,
    x: &[DVec3],
    piece: &str,
    chain: &[BoundaryRef],
    starts: &[DVec2],
    height: f64,
    clearance: f64,
    axis: DVec3,
    collider: Option<&MeshCollider>,
) -> Vec<(usize, DVec3)> {
    let Some(range) = garment.panels.iter().find(|p| p.id == piece) else {
        return vec![];
    };
    let runs = chain_runs(garment, x, chain, starts);
    let total: f64 = runs.iter().map(|(_, r)| *r).sum();
    if runs.is_empty() || total <= 1e-9 {
        return vec![];
    }
    let vertices: Vec<usize> = range.vertices.clone().collect();
    let length = vertices
        .iter()
        .map(|v| garment.mesh.uv[*v].x)
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    let clearance = clearance.max(0.004);
    let avatar_clearance = (clearance + 0.004).max(0.010);

    // Measure chain geometry & detect split (flat) vs continuous (draped) state.
    let mut chain_y_min = f64::INFINITY;
    let mut chain_y_max = f64::NEG_INFINITY;
    let mut chain_z_min = f64::INFINITY;
    let mut chain_z_max = f64::NEG_INFINITY;
    let mut chain_sum = DVec3::ZERO;
    let mut chain_count = 0usize;
    for (run, _) in &runs {
        for &p in run {
            chain_y_min = chain_y_min.min(p.y);
            chain_y_max = chain_y_max.max(p.y);
            chain_z_min = chain_z_min.min(p.z);
            chain_z_max = chain_z_max.max(p.z);
            chain_sum += p;
            chain_count += 1;
        }
    }
    let chain_centre = if chain_count > 0 {
        chain_sum / chain_count as f64
    } else {
        axis
    };
    let max_run_jump = runs
        .windows(2)
        .filter_map(|w| Some(w[0].0.last()?.distance(*w[1].0.first()?)))
        .fold(0.0_f64, f64::max);
    let end_gap = runs
        .first()
        .and_then(|r| r.0.first())
        .zip(runs.last().and_then(|r| r.0.last()))
        .map_or(f64::INFINITY, |(a, b)| a.distance(*b));
    let is_split = max_run_jump > 0.08;

    let active_collider = collider.filter(|c| !c.surface.vertices.is_empty());
    let neck = active_collider.and_then(|c| NeckProfile::estimate(c, chain_centre));
    let (neck_cx, neck_cz) = neck.as_ref().map_or((axis.x, axis.z), |n| (n.cx, n.cz));

    // Determine winding direction around (neck_cx, neck_cz) purely from in-run tangents
    // (immune to 180° jumps between flat front and back panels).
    let mut winding_vote = 0.0;
    for (run, _) in &runs {
        for w in run.windows(2) {
            let rx = w[0].x - neck_cx;
            let rz = w[0].z - neck_cz;
            let dx = w[1].x - w[0].x;
            let dz = w[1].z - w[0].z;
            winding_vote += rx * dz - rz * dx;
        }
    }
    let dir = if winding_vote < 0.0 { -1.0 } else { 1.0 };

    // Sample the chain at uniform rest-arclength stations.
    const SAMPLES: usize = 64;
    let mut sample_pts = Vec::with_capacity(SAMPLES + 1);
    let mut sample_angles = Vec::with_capacity(SAMPLES + 1);
    for k in 0..=SAMPLES {
        let t = k as f64 / SAMPLES as f64;
        let p = on_chain(&runs, t * total);
        sample_pts.push(p);
        sample_angles.push((p.z - neck_cz).atan2(p.x - neck_cx));
    }
    let total_abs_dtheta: f64 = sample_angles
        .windows(2)
        .map(|w| wrap_angle_diff(w[1] - w[0]).abs())
        .sum();
    let spans_front_back = chain_z_max > neck_cz + 0.03 && chain_z_min < neck_cz - 0.03;
    let closed_loop =
        (is_split && spans_front_back) || (!is_split && (end_gap < 0.06 || total_abs_dtheta > 4.2));

    // Continuous single-panel open arc (e.g. front-only neckline): stay directly above the chain
    // while still respecting the collider's skin profile when present.
    if !is_split && !closed_loop {
        let margin = (2.0 * clearance).min(total * 0.02);
        let mut out_pts: Vec<(usize, DVec3)> = Vec::with_capacity(vertices.len());
        for &v in &vertices {
            let uv = garment.mesh.uv[v];
            let s = margin + uv.x / length * (total - 2.0 * margin);
            let p = on_chain(&runs, s);
            let h_up = (height - uv.y).max(0.0);
            let mut out = DVec3::new(p.x - neck_cx, 0.0, p.z - neck_cz);
            out = out.normalize_or(DVec3::Z);
            let mut pos = p + DVec3::Y * h_up + out * clearance;
            if let (Some(c), Some(profile)) = (active_collider, &neck) {
                let theta = (pos.z - neck_cz).atan2(pos.x - neck_cx);
                let r_now = (pos.x - neck_cx).hypot(pos.z - neck_cz);
                let r_min = profile.skin_radius_stencil(c, pos.y, theta) + avatar_clearance;
                if r_now < r_min {
                    pos.x = neck_cx + r_min * theta.cos();
                    pos.z = neck_cz + r_min * theta.sin();
                }
                pos = c.lift_outside(pos, avatar_clearance);
            }
            out_pts.push((v, pos));
        }
        return out_pts;
    }

    // Closed or flat/split neckline: collider-aware elliptical frustum around `(neck_cx, neck_cz)`.
    let r_nominal = (total / TAU).max(0.06);
    let gap_rad = ((2.4 * clearance) / r_nominal).clamp(0.08, 0.30);

    // Build strictly monotonic angular schedule `theta_grid[k]` and base height/radius profiles.
    let (theta_grid, y_bot_grid, r_base_grid): (Vec<f64>, Vec<f64>, Vec<f64>) = if is_split {
        // Flat state: distribute angle uniformly around the neck, circular-aligned to the flat
        // front/back runs so zero twist occurs when seams close.
        let span = dir * (TAU - gap_rad);
        let (mut sum_c, mut sum_s) = (0.0, 0.0);
        for (k, &alpha) in sample_angles.iter().enumerate() {
            let t = k as f64 / SAMPLES as f64;
            let diff = alpha - span * t;
            sum_c += diff.cos();
            sum_s += diff.sin();
        }
        let theta_0 = sum_s.atan2(sum_c);
        let theta_grid: Vec<f64> = (0..=SAMPLES)
            .map(|k| theta_0 + span * (k as f64 / SAMPLES as f64))
            .collect();

        // Pick a safe neck base height that clears trapezius/shoulders and fits cleanly between
        // flat FRONT_Z and BACK_Z panels.
        let mut y_bot = match &neck {
            Some(profile) => (profile.mid_y - 0.014 * profile.scale).clamp(
                profile.body_lo + 0.815 * profile.body_h,
                profile.body_lo + 0.848 * profile.body_h,
            ),
            None => chain_y_max + clearance,
        };
        // Check if any non-collar cloth panel lies in the collar's Z/Y band in flat state.
        let flat_z_clearance = |yb: f64, r_fn: &dyn Fn(f64) -> f64| -> bool {
            let y_lo = yb - clearance;
            let y_hi = yb + height + clearance;
            for other in &garment.panels {
                if other.id == piece {
                    continue;
                }
                let mut o_lo = DVec3::splat(f64::INFINITY);
                let mut o_hi = DVec3::splat(f64::NEG_INFINITY);
                for v in other.vertices.clone() {
                    o_lo = o_lo.min(x[v]);
                    o_hi = o_hi.max(x[v]);
                }
                if o_hi.y < y_lo || o_lo.y > y_hi {
                    continue;
                }
                // Check sampled frustum points against other panel triangles in this Y band.
                for &th in &theta_grid {
                    let r = r_fn(th);
                    for &yy in &[yb, yb + height * 0.5, yb + height] {
                        let p = DVec3::new(neck_cx + r * th.cos(), yy, neck_cz + r * th.sin());
                        if p.x < o_lo.x - clearance
                            || p.x > o_hi.x + clearance
                            || p.z < o_lo.z - clearance
                            || p.z > o_hi.z + clearance
                        {
                            continue;
                        }
                        for t in &garment.mesh.triangles[other.triangles.clone()] {
                            let tri = t.vertices.map(|v| x[v]);
                            if closest_on_triangle(p, tri).distance(p) < clearance * 1.1 {
                                return false;
                            }
                        }
                    }
                }
            }
            true
        };

        let compute_r_grid = |yb: f64| -> Vec<f64> {
            let mut r_grid: Vec<f64> = theta_grid
                .iter()
                .map(|&th| {
                    if let (Some(c), Some(profile)) = (active_collider, &neck) {
                        let r_bot = profile.skin_radius_stencil(c, yb, th);
                        let r_mid = profile.skin_radius_stencil(c, yb + 0.5 * height, th);
                        let r_top = profile.skin_radius_stencil(c, yb + height, th);
                        r_bot.max(r_mid).max(r_top) + avatar_clearance
                    } else {
                        r_nominal.max(0.065)
                    }
                })
                .collect();
            // Smooth periodically to keep an elliptical frustum without jagged kinks, then floor.
            for _ in 0..2 {
                let prev = r_grid.clone();
                let n = prev.len();
                for i in 0..n {
                    let prev_i = if i == 0 { n - 1 } else { i - 1 };
                    let next_i = if i + 1 == n { 0 } else { i + 1 };
                    r_grid[i] = 0.25 * prev[prev_i] + 0.5 * prev[i] + 0.25 * prev[next_i];
                }
            }
            for (i, &th) in theta_grid.iter().enumerate() {
                if let (Some(c), Some(profile)) = (active_collider, &neck) {
                    let r_skin = profile
                        .skin_radius_stencil(c, yb, th)
                        .max(profile.skin_radius_stencil(c, yb + height, th));
                    r_grid[i] = r_grid[i].max(r_skin + avatar_clearance);
                }
                r_grid[i] = r_grid[i].max(0.055);
            }
            r_grid
        };

        let mut r_grid = compute_r_grid(y_bot);
        // If flat front/back sits unusually close to the neck at y_bot, lift y_bot slightly above
        // the bodice top so the collar frustum clears both panels cleanly.
        if !flat_z_clearance(y_bot, &|th| {
            let frac = ((th - theta_0) / span).clamp(0.0, 1.0) * SAMPLES as f64;
            let i0 = (frac.floor() as usize).min(SAMPLES);
            r_grid[i0]
        }) {
            let lifted_y = chain_y_max + clearance + 0.008;
            if lifted_y > y_bot {
                y_bot = lifted_y;
                r_grid = compute_r_grid(y_bot);
            }
        }
        (theta_grid, vec![y_bot; SAMPLES + 1], r_grid)
    } else {
        // Draped closed neckline: track the draped neckline smoothly while enforcing strict
        // angular monotonicity and clearing both the avatar's neck/trapezius and draped cloth.
        let mut unwrapped = vec![sample_angles[0]];
        for k in 1..=SAMPLES {
            let prev = unwrapped[k - 1];
            let mut d = wrap_angle_diff(sample_angles[k] - prev);
            if d * dir < 0.01 {
                d = dir * 0.01;
            }
            unwrapped.push(prev + d);
        }
        let raw_span = (unwrapped[SAMPLES] - unwrapped[0]).abs();
        let max_span = TAU - gap_rad;
        if raw_span > max_span && raw_span > 1e-6 {
            let s = max_span / raw_span;
            let t0 = unwrapped[0];
            for a in &mut unwrapped {
                *a = t0 + (*a - t0) * s;
            }
        }
        // Smooth y and radius along the draped neckline.
        let mut y_grid: Vec<f64> = sample_pts.iter().map(|p| p.y + clearance * 0.65).collect();
        let mut r_grid: Vec<f64> = sample_pts
            .iter()
            .map(|p| (p.x - neck_cx).hypot(p.z - neck_cz) + clearance)
            .collect();
        for _ in 0..2 {
            let prev_y = y_grid.clone();
            let prev_r = r_grid.clone();
            for k in 0..=SAMPLES {
                let km = if k == 0 { SAMPLES - 1 } else { k - 1 };
                let kp = if k == SAMPLES { 1 } else { k + 1 };
                y_grid[k] = 0.25 * prev_y[km] + 0.5 * prev_y[k] + 0.25 * prev_y[kp];
                r_grid[k] = 0.25 * prev_r[km] + 0.5 * prev_r[k] + 0.25 * prev_r[kp];
            }
        }
        // Floor draped radius against nearby draped bodice vertices in the collar height band
        // so the collar starts cleanly outside any shoulder/neckline ridge.
        let mut other_pts: Vec<(f64, f64, f64)> = Vec::new(); // (theta, y, r)
        for other in &garment.panels {
            if other.id == piece {
                continue;
            }
            for v in other.vertices.clone() {
                let p = x[v];
                if p.y >= chain_y_min - 0.02 && p.y <= chain_y_max + height + 0.02 {
                    let th = (p.z - neck_cz).atan2(p.x - neck_cx);
                    let r = (p.x - neck_cx).hypot(p.z - neck_cz);
                    if r < 0.28 {
                        other_pts.push((th, p.y, r));
                    }
                }
            }
        }
        for k in 0..=SAMPLES {
            let th = unwrapped[k];
            let yb = y_grid[k];
            for &(oth, oy, or) in &other_pts {
                if oy >= yb - 0.008
                    && oy <= yb + height + 0.012
                    && wrap_angle_diff(oth - th).abs() < 0.14
                {
                    r_grid[k] = r_grid[k].max(or + clearance);
                }
            }
        }
        (unwrapped, y_grid, r_grid)
    };

    let sample_lerp = |grid: &[f64], t: f64| -> f64 {
        let f = t.clamp(0.0, 1.0) * SAMPLES as f64;
        let i0 = (f.floor() as usize).min(SAMPLES);
        let i1 = (i0 + 1).min(SAMPLES);
        let a = f - i0 as f64;
        grid[i0] * (1.0 - a) + grid[i1] * a
    };

    let flare = if is_split { 0.10 } else { 0.18 };
    let v_start = range.vertices.start;
    let mut coords: Vec<(f64, f64, f64)> = Vec::with_capacity(vertices.len()); // (theta, y, r)
    for &v in &vertices {
        let uv = garment.mesh.uv[v];
        let t = (uv.x / length).clamp(0.0, 1.0);
        let h_up = (height - uv.y).max(0.0);
        let theta = sample_lerp(&theta_grid, t);
        let y = sample_lerp(&y_bot_grid, t) + h_up;
        let mut r = sample_lerp(&r_base_grid, t) + flare * h_up;
        if let (Some(c), Some(profile)) = (active_collider, &neck) {
            r = r.max(profile.skin_radius_stencil(c, y, theta) + avatar_clearance);
        }
        coords.push((theta, y, r));
    }

    let to_pos = |(theta, y, r): (f64, f64, f64)| -> DVec3 {
        DVec3::new(neck_cx + r * theta.cos(), y, neck_cz + r * theta.sin())
    };

    // Ensure every collar vertex and edge midpoint clears the avatar while staying in the
    // injective `(theta, y, r)` coordinate chart (guaranteed zero self-intersection).
    if let Some(c) = active_collider {
        let collar_tris = &garment.mesh.triangles[range.triangles.clone()];
        for _ in 0..4 {
            let mut changed = false;
            for c_entry in &mut coords {
                let p = to_pos(*c_entry);
                let d = c.signed_distance(p);
                if d < avatar_clearance {
                    c_entry.2 += (avatar_clearance - d) + 0.002;
                    changed = true;
                }
            }
            let mut r_bump = vec![0.0_f64; coords.len()];
            for t in collar_tris {
                let local = t.vertices.map(|v| v - v_start);
                let pts = local.map(|i| to_pos(coords[i]));
                for &(a, b) in &[(0, 1), (1, 2), (2, 0)] {
                    let mid = (pts[a] + pts[b]) * 0.5;
                    let d = c.signed_distance(mid);
                    if d < avatar_clearance * 0.85 {
                        let need = (avatar_clearance - d) + 0.002;
                        r_bump[local[a]] = r_bump[local[a]].max(need);
                        r_bump[local[b]] = r_bump[local[b]].max(need);
                    }
                }
                let g = (pts[0] + pts[1] + pts[2]) / 3.0;
                let dg = c.signed_distance(g);
                if dg < avatar_clearance * 0.85 {
                    let need = (avatar_clearance - dg) + 0.002;
                    for &idx in &local {
                        r_bump[idx] = r_bump[idx].max(need);
                    }
                }
            }
            for (c_entry, b) in coords.iter_mut().zip(r_bump) {
                if b > 1e-5 {
                    c_entry.2 += b;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    vertices
        .into_iter()
        .zip(coords.into_iter().map(to_pos))
        .collect()
}

// ---------------------------------------------------------------------------------------
// Coupled OGC separator (`separate_for_ogc`)
// ---------------------------------------------------------------------------------------

fn seam_exclusions(garment: &CompiledGarment) -> BTreeSet<[usize; 2]> {
    let mut excluded = BTreeSet::new();
    for seam in &garment.seams {
        for sample in &seam.samples {
            for (a, wa) in &sample.point.terms {
                for (b, wb) in &sample.point.terms {
                    if wa * wb < 0.0 {
                        excluded.insert([(*a).min(*b), (*a).max(*b)]);
                    }
                }
            }
        }
    }
    excluded.extend(garment.seams.iter().flat_map(|s| s.contact_exclusions()));
    excluded
}

fn check_init(
    garment: &CompiledGarment,
    collider: Option<&MeshCollider>,
    state: &State,
) -> Result<(), String> {
    let arc = Arc::new(garment.clone());
    match collider.filter(|c| !c.surface.vertices.is_empty()) {
        Some(c) => check_vbd_initialization(arc, &c.surface, state),
        None => VbdSolver::new(arc, None, state).map(|_| ()),
    }
}

fn parse_conflict_faces(error: &str) -> Option<(usize, usize)> {
    let nums: Vec<usize> = error
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|w| w.parse().ok())
        .collect();
    if nums.len() >= 2 {
        Some((nums[0], nums[1]))
    } else {
        None
    }
}

fn panel_rest_area(garment: &CompiledGarment, panel_idx: usize) -> f64 {
    garment.mesh.triangles[garment.panels[panel_idx].triangles.clone()]
        .iter()
        .map(|t| t.area)
        .sum()
}

fn looks_like_child_band(id: &str, name: &str) -> bool {
    let hay = format!("{} {}", id.to_ascii_lowercase(), name.to_ascii_lowercase());
    [
        "cuff", "band", "collar", "hem", "waist", "pocket", "placket", "ruffle", "rib", "facing",
        "trim", "strap",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
}

/// Directly sewn `(parent_idx, child_idx, seam_idx)` edges where `child` is a smaller or
/// band-like piece sewn to `parent`.
fn coupled_children(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    parents: &BTreeSet<usize>,
) -> Vec<(usize, usize, usize)> {
    let panel_index = |id: &str| garment.panels.iter().position(|p| p.id == id);
    let areas: Vec<f64> = (0..garment.panels.len())
        .map(|i| panel_rest_area(garment, i))
        .collect();
    let mut out = Vec::new();
    for (si, seam) in template.seams.iter().enumerate() {
        if template.inactive_seams.contains(&seam.id) {
            continue;
        }
        let side_a: BTreeSet<usize> = seam
            .side(false)
            .filter_map(|r| panel_index(&r.panel))
            .collect();
        let side_b: BTreeSet<usize> = seam
            .side(true)
            .filter_map(|r| panel_index(&r.panel))
            .collect();
        for &a in &side_a {
            for &b in &side_b {
                if a == b {
                    continue;
                }
                for (p, c) in [(a, b), (b, a)] {
                    if !parents.contains(&p) || parents.contains(&c) {
                        continue;
                    }
                    let c_panel = template
                        .panels
                        .iter()
                        .find(|tp| tp.id == garment.panels[c].id);
                    let c_name = c_panel.map_or("", |tp| tp.name.as_str());
                    if areas[c] < areas[p] * 0.65
                        || looks_like_child_band(&garment.panels[c].id, c_name)
                    {
                        out.push((p, c, si));
                    }
                }
            }
        }
    }
    out
}

fn panel_centroid(garment: &CompiledGarment, x: &[DVec3], panel_idx: usize) -> DVec3 {
    let range = &garment.panels[panel_idx].vertices;
    if range.is_empty() {
        return DVec3::ZERO;
    }
    range.clone().map(|v| x[v]).sum::<DVec3>() / range.len() as f64
}

/// Centerline `(origin, unit_dir)` of a wrapped tubular panel (sleeve, cuff, trouser leg) from
/// its top-edge (`min uv.y`) centroid to its bottom-edge (`max uv.y`) centroid.
fn wrapped_tube_axis(
    garment: &CompiledGarment,
    x: &[DVec3],
    panel_idx: usize,
) -> Option<(DVec3, DVec3)> {
    let range = &garment.panels[panel_idx].vertices;
    if range.len() < 4 {
        return None;
    }
    let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in range.clone() {
        let y = garment.mesh.uv[v].y;
        y_min = y_min.min(y);
        y_max = y_max.max(y);
    }
    let span = y_max - y_min;
    if span < 1e-4 {
        return None;
    }
    let band = (span * 0.25).max(0.015);
    let (mut top_sum, mut top_n) = (DVec3::ZERO, 0usize);
    let (mut bot_sum, mut bot_n) = (DVec3::ZERO, 0usize);
    for v in range.clone() {
        let y = garment.mesh.uv[v].y;
        if y <= y_min + band {
            top_sum += x[v];
            top_n += 1;
        }
        if y >= y_max - band {
            bot_sum += x[v];
            bot_n += 1;
        }
    }
    if top_n == 0 || bot_n == 0 {
        return None;
    }
    let top = top_sum / top_n as f64;
    let bot = bot_sum / bot_n as f64;
    let dir = (bot - top).normalize_or_zero();
    (dir.length_squared() > 0.5).then_some((top, dir))
}

/// Smoothly dilate a wrapped tubular panel radially outward around its centerline wherever
/// vertices, edge midpoints or triangle centroids approach `collider` closer than `margin` (or
/// around an explicit axial coordinate `focus_s`). Prevents thin limbs/fingers from being
/// straddled by opposing per-vertex lifts.
fn dilate_wrapped_tube(
    garment: &CompiledGarment,
    x: &mut [DVec3],
    panel_idx: usize,
    collider: &MeshCollider,
    margin: f64,
    focus_s: Option<(f64, f64)>,
) -> bool {
    let Some((origin, dir)) = wrapped_tube_axis(garment, x, panel_idx) else {
        return false;
    };
    let range = &garment.panels[panel_idx];
    let v_start = range.vertices.start;
    let proj_s: Vec<f64> = range
        .vertices
        .clone()
        .map(|v| (x[v] - origin).dot(dir))
        .collect();
    let mut needs: Vec<(f64, f64)> = Vec::new();
    if let Some((fs, amount)) = focus_s {
        needs.push((fs, amount));
    }
    for (lv, v) in range.vertices.clone().enumerate() {
        let d = collider.signed_distance(x[v]);
        if d < margin {
            needs.push((proj_s[lv], (margin - d) + 0.004));
        }
    }
    for t in &garment.mesh.triangles[range.triangles.clone()] {
        let pts = t.vertices.map(|v| x[v]);
        let samples = [
            (pts[0] + pts[1]) * 0.5,
            (pts[1] + pts[2]) * 0.5,
            (pts[2] + pts[0]) * 0.5,
            (pts[0] + pts[1] + pts[2]) / 3.0,
        ];
        for q in samples {
            let d = collider.signed_distance(q);
            if d < margin * 0.9 {
                let s = (q - origin).dot(dir);
                needs.push((s, (margin - d) + 0.005));
            }
        }
    }
    if needs.is_empty() {
        return false;
    }
    let bandwidth = 0.10_f64;
    let mut changed = false;
    for (lv, &s) in proj_s.iter().enumerate() {
        let mut expand = 0.0_f64;
        for &(ns, amt) in &needs {
            let ds = (s - ns).abs();
            if ds < bandwidth {
                let w = 0.5 * (1.0 + (std::f64::consts::PI * ds / bandwidth).cos());
                expand = expand.max(amt * w.max(0.35));
            }
        }
        if expand > 1e-5 {
            let v = v_start + lv;
            let on_axis = origin + dir * s;
            let radial = (x[v] - on_axis).normalize_or_zero();
            if radial.length_squared() > 0.5 {
                x[v] += radial * expand;
                changed = true;
            }
        }
    }
    changed
}

fn panel_rings(garment: &CompiledGarment, panel_idx: usize) -> Vec<Vec<usize>> {
    let range = &garment.panels[panel_idx];
    let start = range.vertices.start;
    let mut rings = vec![Vec::new(); range.vertices.len()];
    for t in &garment.mesh.triangles[range.triangles.clone()] {
        let l = t.vertices.map(|v| v - start);
        for k in 0..3 {
            rings[l[k]].push(l[(k + 1) % 3]);
            rings[l[k]].push(l[(k + 2) % 3]);
        }
    }
    for r in &mut rings {
        r.sort_unstable();
        r.dedup();
    }
    rings
}

fn triangles_excluded(
    a: [usize; 3],
    b: [usize; 3],
    excluded: &BTreeSet<[usize; 2]>,
    inert: &[bool],
) -> bool {
    if a.iter()
        .chain(&b)
        .any(|&v| inert.get(v).copied().unwrap_or(false))
    {
        return true;
    }
    for &u in &a {
        for &v in &b {
            if u == v || excluded.contains(&[u.min(v), u.max(v)]) {
                return true;
            }
        }
    }
    false
}

fn triangles_intersect(x: &[DVec3], a: [usize; 3], b: [usize; 3]) -> bool {
    let pa = a.map(|v| x[v]);
    let pb = b.map(|v| x[v]);
    for k in 0..3 {
        if segment_triangle(pa[k], pa[(k + 1) % 3], pb)
            || segment_triangle(pb[k], pb[(k + 1) % 3], pa)
        {
            return true;
        }
    }
    false
}

fn panels_overlap_or_close(
    garment: &CompiledGarment,
    x: &[DVec3],
    p_idx: usize,
    q_idx: usize,
    excluded: &BTreeSet<[usize; 2]>,
    margin: f64,
) -> bool {
    let pa =
        Aabb::from_points(garment.panels[p_idx].vertices.clone().map(|v| x[v])).inflate(margin);
    let qa = Aabb::from_points(garment.panels[q_idx].vertices.clone().map(|v| x[v]));
    if !pa.overlaps(qa) {
        return false;
    }
    let p_tris = &garment.mesh.triangles[garment.panels[p_idx].triangles.clone()];
    let q_tris = &garment.mesh.triangles[garment.panels[q_idx].triangles.clone()];
    for pt in p_tris {
        let p_pts = pt.vertices.map(|v| x[v]);
        let p_box = Aabb::from_points(p_pts).inflate(margin);
        if !p_box.overlaps(qa) {
            continue;
        }
        for qt in q_tris {
            if triangles_excluded(pt.vertices, qt.vertices, excluded, &garment.inert) {
                continue;
            }
            let q_pts = qt.vertices.map(|v| x[v]);
            if !p_box.overlaps(Aabb::from_points(q_pts)) {
                continue;
            }
            if triangles_intersect(x, pt.vertices, qt.vertices) {
                return true;
            }
            if p_pts
                .iter()
                .any(|&p| closest_on_triangle(p, q_pts).distance(p) < margin)
            {
                return true;
            }
        }
    }
    false
}

/// Centroids `(seam_p, seam_c)` computed exclusively from compiled seam pairs that directly
/// link `parent_idx` to `child_idx`, ignoring pairs on the same seam attached to other panels
/// (such as a collar sewn across both `bodice-front` and `bodice-back`).
fn parent_child_seam_centroids(
    garment: &CompiledGarment,
    x: &[DVec3],
    compiled: &crate::garment::seam::CompiledSeam,
    parent_idx: usize,
    child_idx: usize,
) -> Option<(DVec3, DVec3)> {
    let p_range = &garment.panels[parent_idx].vertices;
    let c_range = &garment.panels[child_idx].vertices;
    let side_in = |side: &[(usize, f64); 2], range: &std::ops::Range<usize>| {
        side.iter().all(|&(v, w)| w == 0.0 || range.contains(&v)) && range.contains(&side[0].0)
    };
    let (mut sum_p, mut cnt_p, mut sum_c, mut cnt_c) = (DVec3::ZERO, 0usize, DVec3::ZERO, 0usize);
    for &[s0, s1] in &compiled.pairs {
        let (p_side, c_side) = if side_in(&s0, p_range) && side_in(&s1, c_range) {
            (s0, s1)
        } else if side_in(&s0, c_range) && side_in(&s1, p_range) {
            (s1, s0)
        } else {
            continue;
        };
        let pt_p: DVec3 = p_side.iter().map(|&(v, w)| x[v] * w).sum();
        let pt_c: DVec3 = c_side.iter().map(|&(v, w)| x[v] * w).sum();
        sum_p += pt_p;
        cnt_p += 1;
        sum_c += pt_c;
        cnt_c += 1;
    }
    (cnt_p > 0 && cnt_c > 0).then(|| (sum_p / cnt_p as f64, sum_c / cnt_c as f64))
}

/// Whether `child` is actively sewn to any panel `other != parent` outside `movable`.
/// Shifting such a child axially along `parent` (for example a collar sewn to both front and
/// back when only front is movable) would pull it away from the stationary panel's seam.
fn child_sewn_outside_movable(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    child: usize,
    parent: usize,
    movable: &BTreeSet<usize>,
) -> bool {
    let panel_index = |id: &str| garment.panels.iter().position(|p| p.id == id);
    for seam in &template.seams {
        if template.inactive_seams.contains(&seam.id) {
            continue;
        }
        let side_a: BTreeSet<usize> = seam
            .side(false)
            .filter_map(|r| panel_index(&r.panel))
            .collect();
        let side_b: BTreeSet<usize> = seam
            .side(true)
            .filter_map(|r| panel_index(&r.panel))
            .collect();
        if side_a.contains(&child)
            && side_b
                .iter()
                .any(|&o| o != child && o != parent && !movable.contains(&o))
        {
            return true;
        }
        if side_b.contains(&child)
            && side_a
                .iter()
                .any(|&o| o != child && o != parent && !movable.contains(&o))
        {
            return true;
        }
    }
    false
}

/// Identify panels that currently violate OGC initialization: cloth–avatar vertex or triangle
/// chordal penetration, non-excluded cloth–cloth triangle intersection or tight contact, plus
/// any cloth panel owning a face reported in `first_err`.
fn conflicting_panels(
    garment: &CompiledGarment,
    x: &[DVec3],
    collider: Option<&MeshCollider>,
    excluded: &BTreeSet<[usize; 2]>,
    options: ArrangeOptions,
    first_err: &str,
) -> BTreeSet<usize> {
    let mut conflicts = BTreeSet::new();
    let owner_of_face = |face: usize| -> Option<usize> {
        garment
            .panels
            .iter()
            .position(|p| p.triangles.contains(&face))
    };
    if let Some((fa, fb)) = parse_conflict_faces(first_err) {
        for f in [fa, fb] {
            if let Some(p) = owner_of_face(f) {
                conflicts.insert(p);
            }
        }
    }

    // 1. Cloth-avatar penetration (vertex or triangle chordal sample at or inside the surface).
    let avatar_penetration_eps = 1e-4_f64;
    if let Some(c) = collider {
        for (p_idx, range) in garment.panels.iter().enumerate() {
            if conflicts.contains(&p_idx) {
                continue;
            }
            let vertex_penetrates = range
                .vertices
                .clone()
                .any(|v| c.signed_distance(x[v]) <= avatar_penetration_eps);
            if vertex_penetrates {
                conflicts.insert(p_idx);
                continue;
            }
            let chord_penetrates =
                garment.mesh.triangles[range.triangles.clone()]
                    .iter()
                    .any(|t| {
                        let pts = t.vertices.map(|v| x[v]);
                        let samples = [
                            (pts[0] + pts[1]) * 0.5,
                            (pts[1] + pts[2]) * 0.5,
                            (pts[2] + pts[0]) * 0.5,
                            (pts[0] + pts[1] + pts[2]) / 3.0,
                        ];
                        samples
                            .into_iter()
                            .any(|q| c.signed_distance(q) <= avatar_penetration_eps)
                    });
            if chord_penetrates {
                conflicts.insert(p_idx);
            }
        }
    }

    // 2. Non-excluded cloth-cloth intersection or touching/sub-clearance overlap.
    let cloth_touch_eps = (options.contact_radius_m * 0.25)
        .min(options.cloth_clearance_m)
        .max(1e-4);
    for p_idx in 0..garment.panels.len() {
        for q_idx in (p_idx + 1)..garment.panels.len() {
            if panels_overlap_or_close(garment, x, p_idx, q_idx, excluded, cloth_touch_eps) {
                conflicts.insert(p_idx);
                conflicts.insert(q_idx);
            }
        }
    }
    conflicts
}

/// Shift a directly sewn child band/cuff axially past its parent's seam edge when lengthening
/// the parent (or resetting) caused them to overlap along the limb/garment axis.
fn realign_coupled_child(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    x: &mut [DVec3],
    (parent_idx, child_idx, seam_idx): (usize, usize, usize),
    clearance: f64,
    excluded: &BTreeSet<[usize; 2]>,
) -> bool {
    if !panels_overlap_or_close(garment, x, child_idx, parent_idx, excluded, clearance) {
        return false;
    }
    let seam_spec = &template.seams[seam_idx];
    let Some(compiled) = garment.seams.iter().find(|s| s.id == seam_spec.id) else {
        return false;
    };
    let Some((seam_p, seam_c)) =
        parent_child_seam_centroids(garment, x, compiled, parent_idx, child_idx)
    else {
        return false;
    };
    let p_range = &garment.panels[parent_idx].vertices;
    let c_range = &garment.panels[child_idx].vertices;
    let centre_p = panel_centroid(garment, x, parent_idx);
    let centre_c = panel_centroid(garment, x, child_idx);
    let axial = (seam_p - centre_p).normalize_or_zero();
    if axial.length_squared() < 0.5 {
        return false;
    }
    // Only apply axial continuation shift when the child extends *beyond* its seam edge along the
    // same outward axis (e.g. a cuff beyond a sleeve hem, not an interior patch pocket).
    let child_ext = (centre_c - seam_c).dot(axial);
    if child_ext <= 0.002 {
        return false;
    }
    // Ensure the shifted child clears the furthest parent vertex along `axial`.
    let parent_max = p_range
        .clone()
        .map(|v| (x[v] - seam_p).dot(axial))
        .fold(0.0_f64, f64::max);
    let child_min_rel = c_range
        .clone()
        .map(|v| (x[v] - seam_c).dot(axial))
        .fold(0.0_f64, f64::min);
    let extra = (parent_max - child_min_rel).max(0.0) + clearance + 0.004;
    let shift = (seam_p - seam_c) + axial * extra;
    if !shift.is_finite() || shift.length() < 1e-5 {
        return false;
    }
    for v in c_range.clone() {
        x[v] += shift;
    }
    true
}

/// Adjust ONLY 3D initial positions `state.x` (never 2D rest coordinates!) on `edited_panels`
/// and their directly sewn child bands/cuffs (or on the conflicting panels when `edited_panels`
/// is empty, e.g. after `simulation.reset`) so [`VbdSolver::new`] passes without OGC initial
/// intersections.
pub fn separate_for_ogc(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    state: &mut State,
    collider: Option<&MeshCollider>,
    edited_panels: &[String],
    options: ArrangeOptions,
) -> Result<SeparateReport, String> {
    if state.x.len() != garment.mesh.uv.len() {
        return Err("State positions do not match the compiled garment".into());
    }
    let active_collider = collider.filter(|c| !c.surface.vertices.is_empty());
    let first_err = match check_init(garment, active_collider, state) {
        Ok(()) => {
            return Ok(SeparateReport {
                moved_panels: Vec::new(),
                iterations: 0,
                retries: 0,
                cleared: true,
            });
        }
        Err(e) => e,
    };

    let original_state = state.clone();
    let axis = match active_collider {
        Some(c) => {
            c.surface.vertices.iter().copied().sum::<DVec3>() / c.surface.vertices.len() as f64
        }
        None => state.x.iter().copied().sum::<DVec3>() / state.x.len().max(1) as f64,
    };
    let excluded = seam_exclusions(garment);
    let owner_of_face = |face: usize| -> Option<usize> {
        garment
            .panels
            .iter()
            .position(|p| p.triangles.contains(&face))
    };
    let layer_of = |panel_idx: usize| -> u32 {
        template
            .panel_layers
            .get(&garment.panels[panel_idx].id)
            .copied()
            .unwrap_or(0)
    };

    let mut edited_scope: BTreeSet<usize> = BTreeSet::new();
    for id in edited_panels {
        if let Some(i) = garment.panels.iter().position(|p| &p.id == id) {
            edited_scope.insert(i);
        }
    }
    let open_scope = edited_scope.is_empty();
    let conflicting = conflicting_panels(
        garment,
        &state.x,
        active_collider,
        &excluded,
        options,
        &first_err,
    );
    let parent_conflicts: BTreeSet<usize> = if !open_scope {
        let scoped: BTreeSet<usize> = edited_scope.intersection(&conflicting).copied().collect();
        if scoped.is_empty() {
            edited_scope.clone()
        } else {
            scoped
        }
    } else if !conflicting.is_empty() {
        conflicting.clone()
    } else {
        (0..garment.panels.len()).collect()
    };
    let mut movable = parent_conflicts.clone();

    // Expand coupled children ONLY from parent panels that actually conflict, and only include
    // a child panel when that child itself conflicts with OGC initialization.
    let mut children: Vec<(usize, usize, usize)> = Vec::new();
    for link @ (_, child, _) in coupled_children(template, garment, &parent_conflicts) {
        if conflicting.contains(&child) {
            movable.insert(child);
            children.push(link);
        }
    }

    // Step A: axial realignment of conflicting coupled child bands/cuffs before local separation.
    // Never shift a child axially along one parent if it is actively sewn to another stationary
    // panel outside `movable` (e.g. a collar shared across front and back).
    let mut moved_set: BTreeSet<usize> = BTreeSet::new();
    for &link @ (parent, child, _) in &children {
        if child_sewn_outside_movable(template, garment, child, parent, &movable) {
            continue;
        }
        if realign_coupled_child(
            template,
            garment,
            &mut state.x,
            link,
            options.cloth_clearance_m,
            &excluded,
        ) {
            moved_set.insert(child);
        }
    }

    let rings_by_panel: Vec<Vec<Vec<usize>>> = (0..garment.panels.len())
        .map(|i| panel_rings(garment, i))
        .collect();
    let mut last_err = first_err;
    let mut total_iters = 0usize;

    for retry in 0..=options.max_retries {
        let avatar_margin = options.avatar_clearance_m + (retry as f64) * 0.005;
        let cloth_margin = options.cloth_clearance_m + (retry as f64) * 0.004;

        for _ in 0..options.max_iterations {
            total_iters += 1;
            let mut max_delta = 0.0_f64;

            // 1. Cloth-avatar separation on movable panels (radial tube dilation for wrapped
            //    limb panels, plus per-vertex + chordal lift).
            if let Some(c) = active_collider {
                for &p_idx in &movable {
                    let is_wrapped = template.panel_wraps.contains_key(&garment.panels[p_idx].id);
                    if is_wrapped
                        && dilate_wrapped_tube(garment, &mut state.x, p_idx, c, avatar_margin, None)
                    {
                        moved_set.insert(p_idx);
                        max_delta = max_delta.max(avatar_margin);
                    }
                    let range = &garment.panels[p_idx];
                    let v_start = range.vertices.start;
                    let v_len = range.vertices.len();
                    let mut lifted_mask = vec![false; v_len];
                    for (lv, lifted_flag) in lifted_mask.iter_mut().enumerate() {
                        let v = v_start + lv;
                        let p = state.x[v];
                        let lifted = c.lift_outside(p, avatar_margin);
                        let d = lifted.distance(p);
                        if d > 1e-6 {
                            state.x[v] = lifted;
                            *lifted_flag = true;
                            moved_set.insert(p_idx);
                            max_delta = max_delta.max(d);
                        }
                    }
                    let mut chord_push = vec![DVec3::ZERO; v_len];
                    for t in &garment.mesh.triangles[range.triangles.clone()] {
                        let local = t.vertices.map(|v| v - v_start);
                        let pts = t.vertices.map(|v| state.x[v]);
                        let samples: [(DVec3, &[usize]); 4] = [
                            ((pts[0] + pts[1]) * 0.5, &[local[0], local[1]]),
                            ((pts[1] + pts[2]) * 0.5, &[local[1], local[2]]),
                            ((pts[2] + pts[0]) * 0.5, &[local[2], local[0]]),
                            ((pts[0] + pts[1] + pts[2]) / 3.0, &local),
                        ];
                        for (q, idxs) in samples {
                            let d = c.signed_distance(q);
                            if d < avatar_margin * 0.85 {
                                let delta = c.lift_outside(q, avatar_margin) - q;
                                for &idx in idxs {
                                    if delta.length_squared() > chord_push[idx].length_squared() {
                                        chord_push[idx] = delta;
                                    }
                                }
                            }
                        }
                    }
                    for (lv, delta) in chord_push.into_iter().enumerate() {
                        let len = delta.length();
                        if len > 1e-6 {
                            state.x[v_start + lv] =
                                c.lift_outside(state.x[v_start + lv] + delta, avatar_margin);
                            lifted_mask[lv] = true;
                            moved_set.insert(p_idx);
                            max_delta = max_delta.max(len);
                        }
                    }
                    // Gentle 1-ring smoothing on lifted non-wrapped vertices prevents folds.
                    if !is_wrapped && lifted_mask.iter().any(|&b| b) {
                        let snap: Vec<DVec3> = range.vertices.clone().map(|v| state.x[v]).collect();
                        for lv in 0..v_len {
                            if !lifted_mask[lv] || rings_by_panel[p_idx][lv].is_empty() {
                                continue;
                            }
                            let avg = rings_by_panel[p_idx][lv]
                                .iter()
                                .map(|&nb| snap[nb])
                                .sum::<DVec3>()
                                / rings_by_panel[p_idx][lv].len() as f64;
                            let blended = snap[lv].lerp(avg, 0.2);
                            state.x[v_start + lv] = c.lift_outside(blended, avatar_margin);
                        }
                    }
                }
            }

            // 2. Cloth-cloth separation between movable panels and all other panels.
            let panel_boxes: Vec<Aabb> = (0..garment.panels.len())
                .map(|i| Aabb::from_points(garment.panels[i].vertices.clone().map(|v| state.x[v])))
                .collect();
            let mut normals_cache: BTreeMap<usize, (Vec<DVec3>, Vec<DVec3>)> = BTreeMap::new();
            let mut pushes: BTreeMap<usize, DVec3> = BTreeMap::new();

            for &p_idx in &movable {
                let p_box = panel_boxes[p_idx].inflate(cloth_margin);
                let p_layer = layer_of(p_idx);
                let p_v_start = garment.panels[p_idx].vertices.start;
                for (q_idx, &q_box) in panel_boxes.iter().enumerate() {
                    if q_idx == p_idx || !p_box.overlaps(q_box) {
                        continue;
                    }
                    // When both panels are movable, resolve from the higher-layer (or higher-index)
                    // panel's side so we don't fight in opposite directions.
                    if movable.contains(&q_idx) {
                        let q_layer = layer_of(q_idx);
                        if p_layer < q_layer || (p_layer == q_layer && p_idx < q_idx) {
                            continue;
                        }
                    }
                    let q_normals = normals_cache
                        .entry(q_idx)
                        .or_insert_with(|| {
                            panel_outward_normals(garment, &state.x, q_idx, axis, active_collider)
                        })
                        .1
                        .clone();
                    let p_tris = &garment.mesh.triangles[garment.panels[p_idx].triangles.clone()];
                    let q_tris = &garment.mesh.triangles[garment.panels[q_idx].triangles.clone()];
                    let q_boxes: Vec<Aabb> = q_tris
                        .iter()
                        .map(|t| Aabb::from_points(t.vertices.map(|v| state.x[v])))
                        .collect();
                    for pt in p_tris {
                        let pt_pts = pt.vertices.map(|v| state.x[v]);
                        let pt_box = Aabb::from_points(pt_pts).inflate(cloth_margin);
                        if !pt_box.overlaps(q_box) {
                            continue;
                        }
                        for (qi, qt) in q_tris.iter().enumerate() {
                            if !pt_box.overlaps(q_boxes[qi])
                                || triangles_excluded(
                                    pt.vertices,
                                    qt.vertices,
                                    &excluded,
                                    &garment.inert,
                                )
                            {
                                continue;
                            }
                            let qt_pts = qt.vertices.map(|v| state.x[v]);
                            let hit = triangles_intersect(&state.x, pt.vertices, qt.vertices);
                            let q_out = if q_normals[qi].length_squared() > 1e-10 {
                                q_normals[qi]
                            } else {
                                let qc = (qt_pts[0] + qt_pts[1] + qt_pts[2]) / 3.0;
                                outward_reference(qc, axis, active_collider)
                            };
                            for &v in &pt.vertices {
                                let vp = state.x[v];
                                let closest = closest_on_triangle(vp, qt_pts);
                                let d = vp.distance(closest);
                                if hit || d < cloth_margin {
                                    let signed = (vp - closest).dot(q_out);
                                    let need = if hit || signed < cloth_margin {
                                        (cloth_margin - signed.min(0.0)).max(cloth_margin - d)
                                    } else {
                                        0.0
                                    };
                                    if need > 1e-6 {
                                        let push = q_out * need;
                                        let entry = pushes.entry(v).or_insert(DVec3::ZERO);
                                        if push.length_squared() > entry.length_squared() {
                                            *entry = push;
                                        }
                                        // Smoothly blend 1-ring neighbours to avoid folding.
                                        let lv = v - p_v_start;
                                        for &nb in &rings_by_panel[p_idx][lv] {
                                            let nb_v = p_v_start + nb;
                                            let nb_push = push * 0.35;
                                            let nb_entry =
                                                pushes.entry(nb_v).or_insert(DVec3::ZERO);
                                            if nb_push.length_squared() > nb_entry.length_squared()
                                            {
                                                *nb_entry = nb_push;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            for (v, delta) in pushes {
                let len = delta.length();
                if len > 1e-6 {
                    let mut next = state.x[v] + delta;
                    if let Some(c) = active_collider {
                        next = c.lift_outside(next, avatar_margin);
                    }
                    state.x[v] = next;
                    if let Some(p_idx) = garment.panels.iter().position(|p| p.vertices.contains(&v))
                    {
                        moved_set.insert(p_idx);
                    }
                    max_delta = max_delta.max(len);
                }
            }

            if max_delta < 1e-5 {
                break;
            }
        }

        match check_init(garment, active_collider, state) {
            Ok(()) => {
                for &p_idx in &moved_set {
                    for v in garment.panels[p_idx].vertices.clone() {
                        state.v[v] = DVec3::ZERO;
                    }
                }
                let moved_panels: Vec<String> = moved_set
                    .into_iter()
                    .map(|i| garment.panels[i].id.clone())
                    .collect();
                return Ok(SeparateReport {
                    moved_panels,
                    iterations: total_iters,
                    retries: retry,
                    cleared: true,
                });
            }
            Err(err) => {
                last_err = err;
                if retry == options.max_retries {
                    break;
                }
                // Targeted resolution of the exact conflicting face pair reported by OGC.
                if let Some((fa, fb)) = parse_conflict_faces(&last_err) {
                    let pa = owner_of_face(fa);
                    let pb = owner_of_face(fb);
                    match (pa, pb) {
                        (Some(p), None) | (None, Some(p)) => {
                            if open_scope {
                                movable.insert(p);
                            }
                            if movable.contains(&p)
                                && let Some(c) = active_collider
                            {
                                let (f, av_f) = if pa.is_some() { (fa, fb) } else { (fb, fa) };
                                let tri = garment.mesh.triangles[f].vertices;
                                let cloth_c =
                                    (state.x[tri[0]] + state.x[tri[1]] + state.x[tri[2]]) / 3.0;
                                let v_start = garment.panels[p].vertices.start;
                                let boost = avatar_margin + 0.012;
                                // For wrapped limb panels (sleeves/cuffs), smoothly dilate radially
                                // around the tube centerline so triangles clear fingers/hands cleanly.
                                let dilated =
                                    if template.panel_wraps.contains_key(&garment.panels[p].id)
                                        && let Some((origin, dir)) =
                                            wrapped_tube_axis(garment, &state.x, p)
                                    {
                                        let focus_s = (cloth_c - origin).dot(dir);
                                        dilate_wrapped_tube(
                                            garment,
                                            &mut state.x,
                                            p,
                                            c,
                                            boost,
                                            Some((focus_s, 0.015 + (retry as f64) * 0.008)),
                                        )
                                    } else {
                                        false
                                    };
                                if !dilated {
                                    // Coherent outward escape along the intersecting avatar face's normal.
                                    let av_idx = av_f.saturating_sub(garment.mesh.triangles.len());
                                    let escape =
                                        c.surface
                                            .triangles
                                            .get(av_idx)
                                            .map(|t| {
                                                let pts = t.map(|i| c.surface.vertices[i]);
                                                let av_c = (pts[0] + pts[1] + pts[2]) / 3.0;
                                                c.nearest_point(av_c).2.normalize_or(
                                                    outward_reference(cloth_c, axis, Some(c)),
                                                )
                                            })
                                            .unwrap_or_else(|| {
                                                outward_reference(cloth_c, axis, Some(c))
                                            });
                                    let push = 0.012 + (retry as f64) * 0.006;
                                    let mut touched = BTreeSet::new();
                                    for &v in &tri {
                                        state.x[v] =
                                            c.lift_outside(state.x[v] + escape * push, boost);
                                        touched.insert(v);
                                        for &nb in &rings_by_panel[p][v - v_start] {
                                            let nb_v = v_start + nb;
                                            if touched.insert(nb_v) {
                                                state.x[nb_v] = c.lift_outside(
                                                    state.x[nb_v] + escape * (push * 0.5),
                                                    avatar_margin + 0.004,
                                                );
                                            }
                                        }
                                    }
                                }
                                moved_set.insert(p);
                            }
                        }
                        (Some(p), Some(q)) if p == q => {
                            if open_scope {
                                movable.insert(p);
                            }
                            if movable.contains(&p) {
                                // Local relaxation on self-intersecting faces within one panel.
                                let v_start = garment.panels[p].vertices.start;
                                let mut local_vs = BTreeSet::new();
                                for f in [fa, fb] {
                                    for &v in &garment.mesh.triangles[f].vertices {
                                        let lv = v - v_start;
                                        local_vs.insert(lv);
                                        for &nb in &rings_by_panel[p][lv] {
                                            local_vs.insert(nb);
                                        }
                                    }
                                }
                                let snap: Vec<DVec3> = garment.panels[p]
                                    .vertices
                                    .clone()
                                    .map(|v| state.x[v])
                                    .collect();
                                for lv in local_vs {
                                    if rings_by_panel[p][lv].is_empty() {
                                        continue;
                                    }
                                    let avg = rings_by_panel[p][lv]
                                        .iter()
                                        .map(|&nb| snap[nb])
                                        .sum::<DVec3>()
                                        / rings_by_panel[p][lv].len() as f64;
                                    let mut next = snap[lv].lerp(avg, 0.45);
                                    if let Some(c) = active_collider {
                                        next = c.lift_outside(next, avatar_margin);
                                    }
                                    state.x[v_start + lv] = next;
                                }
                                moved_set.insert(p);
                            }
                        }
                        (Some(p), Some(q)) => {
                            if open_scope {
                                movable.insert(p);
                                movable.insert(q);
                            } else {
                                // If a newly-conflicting panel is a directly sewn coupled child
                                // of a movable parent, include it now so local separation can
                                // resolve the parent-child overlap without touching unrelated
                                // children.
                                for link @ (par, ch, _) in
                                    coupled_children(template, garment, &movable)
                                {
                                    if (par == p && ch == q) || (par == q && ch == p) {
                                        movable.insert(ch);
                                        if !children.contains(&link) {
                                            children.push(link);
                                        }
                                    }
                                }
                            }
                            // Check if one is a coupled child of the other and needs axial shift.
                            let coupled = children
                                .iter()
                                .find(|&&(par, ch, _)| {
                                    (par == p && ch == q) || (par == q && ch == p)
                                })
                                .copied();
                            let shifted = if let Some(link) = coupled
                                && !child_sewn_outside_movable(
                                    template, garment, link.1, link.0, &movable,
                                ) {
                                realign_coupled_child(
                                    template,
                                    garment,
                                    &mut state.x,
                                    link,
                                    cloth_margin + 0.008,
                                    &excluded,
                                )
                            } else {
                                false
                            };
                            if shifted {
                                let ch = coupled.unwrap().1;
                                moved_set.insert(ch);
                            } else {
                                // Push the movable (preferring higher-layer / child) face outward.
                                let (move_p, move_f, ref_p, ref_f) =
                                    if movable.contains(&p) && !movable.contains(&q) {
                                        (p, fa, q, fb)
                                    } else if movable.contains(&q) && !movable.contains(&p) {
                                        (q, fb, p, fa)
                                    } else if layer_of(p) >= layer_of(q) {
                                        (p, fa, q, fb)
                                    } else {
                                        (q, fb, p, fa)
                                    };
                                if movable.contains(&move_p) {
                                    let (_, ref_f_norms) = panel_outward_normals(
                                        garment,
                                        &state.x,
                                        ref_p,
                                        axis,
                                        active_collider,
                                    );
                                    let rf_local = ref_f - garment.panels[ref_p].triangles.start;
                                    let out = ref_f_norms
                                        .get(rf_local)
                                        .copied()
                                        .filter(|n| n.length_squared() > 1e-10)
                                        .unwrap_or_else(|| {
                                            let c = garment.mesh.triangles[ref_f]
                                                .vertices
                                                .iter()
                                                .map(|&v| state.x[v])
                                                .sum::<DVec3>()
                                                / 3.0;
                                            outward_reference(c, axis, active_collider)
                                        });
                                    let step = cloth_margin + 0.008;
                                    let v_start = garment.panels[move_p].vertices.start;
                                    let mut touched = BTreeSet::new();
                                    for &v in &garment.mesh.triangles[move_f].vertices {
                                        state.x[v] += out * step;
                                        touched.insert(v);
                                        for &nb in &rings_by_panel[move_p][v - v_start] {
                                            let nb_v = v_start + nb;
                                            if touched.insert(nb_v) {
                                                state.x[nb_v] += out * (step * 0.5);
                                            }
                                        }
                                    }
                                    if let Some(c) = active_collider {
                                        for v in touched {
                                            state.x[v] = c.lift_outside(state.x[v], avatar_margin);
                                        }
                                    }
                                    moved_set.insert(move_p);
                                }
                            }
                        }
                        (None, None) => {}
                    }
                }
            }
        }
    }

    // Transactional rollback on failure.
    *state = original_state;
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::garment::{
        polygon::PolygonPattern,
        presets,
        seam::{BoundaryRef, SeamSpec, Side},
        template::{CutInfo, Panel, Placement},
    };
    use crate::model::Pattern;
    use glam::DVec2;

    fn rect_panel(id: &str, fabric: &str, w: f64, h: f64, translation: DVec3) -> Panel {
        Panel {
            id: id.into(),
            name: id.into(),
            fabric: fabric.into(),
            grain_degrees: 0.0,
            pattern: Pattern {
                width: w,
                height: h,
                nx: 2,
                ny: 2,
            },
            polygon: Some(PolygonPattern {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(w, 0.0),
                    DVec2::new(w, h),
                    DVec2::new(0.0, h),
                ],
                edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
                subdivisions: 2,
                meshing: None,
                curves: Default::default(),
                holes: Vec::new(),
                lines: Vec::new(),
                target_lengths: Default::default(),
                seam_allowances: Default::default(),
                notches: Default::default(),
            }),
            placement: Placement {
                translation,
                rotation_degrees: DVec3::ZERO,
            },
            layout_2d: None,
            layout_rotation_degrees: 0.0,
            pins: Vec::new(),
            pin_points: Vec::new(),
            cutting: CutInfo::default(),
        }
    }

    fn edge_ref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range,
            reversed: false,
        }
    }

    #[test]
    fn realign_coupled_child_uses_only_parent_child_pairs_when_seam_spans_front_and_back() {
        // Front panel at z = +0.10, back panel at z = -0.10, collar sewn across BOTH front and
        // back (first half of collar bottom edge to front top, second half to back top).
        let mut template = presets::empty();
        let fabric = template.fabrics[0].id.clone();
        let front = rect_panel(
            "bodice-front",
            &fabric,
            0.20,
            0.30,
            DVec3::new(-0.10, 1.00, 0.10),
        );
        let back = rect_panel(
            "bodice-back",
            &fabric,
            0.20,
            0.30,
            DVec3::new(-0.10, 1.00, -0.10),
        );
        let collar = rect_panel("collar", &fabric, 0.40, 0.05, DVec3::new(-0.20, 1.05, 0.10));
        template.panels = vec![front, back, collar];
        template.seams.push(SeamSpec {
            id: "neck-seam".into(),
            a: edge_ref("bodice-front", "top", [0.0, 1.0]),
            a_tail: vec![edge_ref("bodice-back", "top", [0.0, 1.0])],
            b: edge_ref("collar", "bottom", [0.0, 1.0]),
            b_tail: Vec::new(),
            stiffness: 100.0,
            reverse_b: true,
            allow_ease: false,
            notches: Vec::new(),
        });
        let garment = template.compile().unwrap();
        let mut x = garment.initial_state.x.clone();
        // With `reverse_b: true`, collar bottom runs from uv.x = 0 -> 0.40, so uv.x <= 0.20 is
        // sewn to bodice-front (z = +0.10) and uv.x > 0.20 is sewn to bodice-back (z = -0.10).
        // Shift the collar down by 1.5 cm so its front-attached half overlaps bodice-front along
        // y and triggers realign_coupled_child.
        let c_range = &garment.panels[2].vertices;
        for v in c_range.clone() {
            let uv = garment.mesh.uv[v];
            if uv.x > 0.20 + 1e-6 {
                x[v].z = -0.10;
            } else {
                x[v].z = 0.10;
            }
            x[v].y -= 0.015;
        }

        let compiled_seam = garment.seams.iter().find(|s| s.id == "neck-seam").unwrap();
        let (seam_p, seam_c) =
            parent_child_seam_centroids(&garment, &x, compiled_seam, 0, 2).unwrap();
        // Both centroids must sit on the front plane z = +0.10 (NOT averaged with back z = -0.10!).
        assert!(
            (seam_p.z - 0.10).abs() < 1e-6,
            "seam_p.z={:.4} should stay on front plane 0.10",
            seam_p.z
        );
        assert!(
            (seam_c.z - 0.10).abs() < 1e-6,
            "seam_c.z={:.4} must ignore back-attached collar pairs (would drift toward 0.0 if mixed)",
            seam_c.z
        );

        let before_z: Vec<f64> = c_range.clone().map(|v| x[v].z).collect();
        let excluded = seam_exclusions(&garment);
        let moved = realign_coupled_child(&template, &garment, &mut x, (0, 2, 0), 0.008, &excluded);
        assert!(moved, "overlapping collar should realign axially along +y");
        // Axial realignment must shift along +y without dragging collar vertices in z!
        for (k, v) in c_range.clone().enumerate() {
            let dz = (x[v].z - before_z[k]).abs();
            assert!(
                dz < 1e-4,
                "collar vertex {v} shifted in z by {dz:.4} m (back-seam contamination)"
            );
        }
    }
}
