//! Body comfort: contact pressure on the avatar from the OGC contact energy. Falsifiable CPU
//! checks: Laplace's law for a band on a cylinder, the weight of settled cloth, rigid-motion
//! objectivity, exact zero without contact, the EMA's seeding and convergence, fabric
//! stiffness ordering and attribution by IDs only. Default suite, no GPU.
use fashioncraft::{
    avatar::SurfaceMesh,
    body_comfort::{
        Cause, ComfortInput, ComfortOptions, ComfortTracker, FeatureIndex, static_pressure,
        vertex_areas, vertex_normals,
    },
    energy,
    garment::{
        CompiledGarment, GarmentTemplate,
        presets::{TshirtMeasurements, tshirt},
    },
    model::{Pattern, State},
    ogc::OgcSettings,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DQuat, DVec3};
use std::f64::consts::{PI, TAU};

const RADIUS: f64 = 0.08;
const CYLINDER_HEIGHT: f64 = 0.3;
const SIDES: usize = 96;
/// Ring spacing of the cylinder, m.
const RING: f64 = 0.01;
const BAND_HEIGHT: f64 = 0.06;
/// Off the cylinder's ring heights, so no cloth vertex lies exactly over an avatar edge.
const BAND_Y: f64 = 0.1234567;
/// Wrapped angle of the band: its two ends are pinned, tangent to the cylinder.
const WRAP: f64 = 300. * PI / 180.;
/// Rest length of the band as a share of the arc it is laid on.
const STRETCH: f64 = 1.04;

/// A closed cylinder on y = 0 of radius `RADIUS`, rings every `RING`, axis along y.
fn cylinder() -> SurfaceMesh {
    let rings = (CYLINDER_HEIGHT / RING).round() as usize + 1;
    let mut vertices = Vec::new();
    for j in 0..rings {
        for k in 0..SIDES {
            let a = k as f64 * TAU / SIDES as f64;
            vertices.push(DVec3::new(
                RADIUS * a.cos(),
                j as f64 * RING,
                RADIUS * a.sin(),
            ));
        }
    }
    let bottom = vertices.len();
    vertices.push(DVec3::ZERO);
    vertices.push(DVec3::new(0., CYLINDER_HEIGHT, 0.));
    let top = bottom + 1;
    let mut triangles = Vec::new();
    for j in 0..rings - 1 {
        for k in 0..SIDES {
            let (a, b) = (j * SIDES + k, j * SIDES + (k + 1) % SIDES);
            let (c, d) = (a + SIDES, b + SIDES);
            // Outward winding (the normal points away from the axis).
            triangles.push([a, c, b]);
            triangles.push([b, c, d]);
        }
    }
    let last = (rings - 1) * SIDES;
    for k in 0..SIDES {
        let j = (k + 1) % SIDES;
        triangles.push([bottom, j, k]);
        triangles.push([top, last + k, last + j]);
    }
    SurfaceMesh {
        vertices,
        triangles,
    }
}

/// One rectangular panel `width` × `height` with `nx` × `ny` cells and its fabric's moduli.
fn panel(width: f64, height: f64, nx: usize, ny: usize, modulus: f64) -> CompiledGarment {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels.truncate(1);
    t.seams.clear();
    let props = &mut t.fabrics[0].properties;
    props.warp = modulus;
    props.weft = modulus;
    props.shear = modulus * 0.1;
    let p = &mut t.panels[0];
    p.pins.clear();
    p.pin_points.clear();
    p.grain_degrees = 0.;
    p.pattern = Pattern {
        width,
        height,
        nx,
        ny,
    };
    t.compile().unwrap()
}

/// The band of a given modulus wrapped `WRAP` round the cylinder, `gap` off it, its rest
/// length `1/STRETCH` of the arc, both end columns pinned where they lie.
fn band(modulus: f64, gap: f64) -> (CompiledGarment, State) {
    let rb = RADIUS + gap;
    let arc = rb * WRAP;
    let width = arc / STRETCH;
    let mut g = panel(width, BAND_HEIGHT, 48, 4, modulus);
    // Off the cylinder's vertex angles, for the same reason.
    let start = -0.5 * WRAP + 0.0123;
    let mut x = Vec::with_capacity(g.mesh.uv.len());
    for (i, uv) in g.mesh.uv.iter().enumerate() {
        let a = start + uv.x * STRETCH / rb;
        let p = DVec3::new(rb * a.cos(), BAND_Y + uv.y, rb * a.sin());
        x.push(p);
        let end = uv.x.abs() < 1e-9 || (uv.x - width).abs() < 1e-9;
        g.mesh.pins[i] = end.then_some(p);
    }
    let v = vec![DVec3::ZERO; x.len()];
    g.initial_state = State {
        x: x.clone(),
        v: v.clone(),
        time: 0.,
    };
    (g, State { x, v, time: 0. })
}

fn settle(g: CompiledGarment, mut state: State, avatar: &SurfaceMesh, steps: usize) -> State {
    let settings = VbdSettings {
        dt: 1. / 120.,
        iterations: 24,
        gravity: DVec3::ZERO,
        friction: 0.,
        ..Default::default()
    };
    let mut solver = VbdSolver::new(std::sync::Arc::new(g), Some(avatar), &state).unwrap();
    for _ in 0..steps {
        solver.step(&mut state, &settings, None).unwrap();
    }
    state
}

/// Hoop tension (N/m) across the band's middle column: the membrane forces the triangles on
/// one side of the cut put on the column's vertices, along the band, per metre of height.
fn cut_tension(g: &CompiledGarment, x: &[DVec3]) -> f64 {
    let width = g.mesh.uv.iter().map(|uv| uv.x).fold(0., f64::max);
    let cut = g
        .mesh
        .uv
        .iter()
        .map(|uv| uv.x)
        .min_by(|a, b| (a - 0.5 * width).abs().total_cmp(&(b - 0.5 * width).abs()))
        .unwrap();
    let column: Vec<usize> = (0..x.len())
        .filter(|&i| (g.mesh.uv[i].x - cut).abs() < 1e-12)
        .collect();
    let mut f = DVec3::ZERO;
    for t in &g.mesh.triangles {
        if t.vertices.iter().any(|v| g.mesh.uv[*v].x < cut - 1e-12) {
            continue;
        }
        let e = energy::membrane_element(x, t, &g.materials[t.material]);
        for (k, v) in t.vertices.iter().enumerate() {
            if column.contains(v) {
                f -= DVec3::new(
                    e.gradient[3 * k],
                    e.gradient[3 * k + 1],
                    e.gradient[3 * k + 2],
                );
            }
        }
    }
    // The far side pulls the column on round the cylinder, along the tangent there.
    let c = column.iter().map(|&i| x[i]).sum::<DVec3>() / column.len() as f64;
    let along = DVec3::new(-c.z, 0., c.x).normalize();
    f.dot(along) / BAND_HEIGHT
}

/// Reaction of the pins (N): minus the membrane and bending forces on the pinned vertices.
fn pin_reaction(g: &CompiledGarment, x: &[DVec3]) -> DVec3 {
    let mut r = DVec3::ZERO;
    for t in &g.mesh.triangles {
        let e = energy::membrane_element(x, t, &g.materials[t.material]);
        for (k, v) in t.vertices.iter().enumerate() {
            if g.mesh.pins[*v].is_some() {
                r += DVec3::new(
                    e.gradient[3 * k],
                    e.gradient[3 * k + 1],
                    e.gradient[3 * k + 2],
                );
            }
        }
    }
    for h in &g.mesh.hinges {
        let e = energy::bending_element(x, h, &g.materials[h.material]);
        for (k, v) in h.vertices.iter().enumerate() {
            if g.mesh.pins[*v].is_some() {
                r += DVec3::new(
                    e.gradient[3 * k],
                    e.gradient[3 * k + 1],
                    e.gradient[3 * k + 2],
                );
            }
        }
    }
    r
}

fn speed(s: &State) -> f64 {
    s.v.iter().map(|v| v.length()).fold(0., f64::max)
}

struct LaplaceOutcome {
    tension: f64,
    total_normal: f64,
    mid_pressure: f64,
    /// |Σ F_avatar + pin reaction| ÷ Σ|F_avatar|: the cloth's force balance.
    imbalance: f64,
}

fn laplace(modulus: f64) -> LaplaceOutcome {
    let avatar = cylinder();
    // Laid 4 mm off the cylinder, outside the 3 mm contact shell: the pinned ends never touch
    // it, and the stretched band pulls itself onto the cylinder in between.
    let (g, s) = band(modulus, 0.004);
    let settled = settle(g.clone(), s, &avatar, 360);
    assert!(speed(&settled) < 2e-3, "settled: {} m/s", speed(&settled));
    let contact = OgcSettings::default();
    let (pressure, force) = static_pressure(&g, &settled.x, &avatar, &contact).unwrap();
    let normals = vertex_normals(&avatar);
    let total_normal: f64 = force
        .iter()
        .zip(&normals)
        .map(|(f, n)| f.dot(*n).abs())
        .sum();
    let net: DVec3 = force.iter().sum();
    let imbalance = (net - pin_reaction(&g, &settled.x)).length()
        / force.iter().map(|f| f.length()).sum::<f64>();
    // Ring vertices in the middle of the band, away from its ends and edges.
    let mid: Vec<f64> = avatar
        .vertices
        .iter()
        .zip(&pressure)
        .filter(|(p, _)| {
            let a = p.z.atan2(p.x);
            (p.y - (BAND_Y + 0.5 * BAND_HEIGHT)).abs() < 0.016
                && a.abs() < 0.3 * WRAP
                && (p.x * p.x + p.z * p.z).sqrt() > 0.5 * RADIUS
        })
        .map(|(_, p)| *p)
        .collect();
    LaplaceOutcome {
        tension: cut_tension(&g, &settled.x),
        total_normal,
        mid_pressure: mid.iter().sum::<f64>() / mid.len() as f64,
        imbalance,
    }
}

#[test]
fn a_tensioned_band_on_a_cylinder_follows_laplace_and_scales_with_the_modulus() {
    let stiff = laplace(600.);
    let laplace_p = stiff.tension / RADIUS;
    eprintln!(
        "Laplace: T = {:.3} N/m, mid-band P = {:.1} Pa vs T/R = {:.1} Pa ({:+.2} %), \
         Σ|F·n| = {:.4} N vs T·θ·h = {:.4} N, force imbalance {:.2e}",
        stiff.tension,
        stiff.mid_pressure,
        laplace_p,
        (stiff.mid_pressure / laplace_p - 1.) * 100.,
        stiff.total_normal,
        stiff.tension * WRAP * BAND_HEIGHT,
        stiff.imbalance
    );
    assert!(
        stiff.tension > 1.,
        "the band is in tension: {}",
        stiff.tension
    );
    assert!(stiff.total_normal > 0.);
    // The radial load spreads over at most the wrap: ∫P dA ≤ (T/R)·(R·θ·h).
    assert!(stiff.total_normal < 1.02 * stiff.tension * WRAP * BAND_HEIGHT);
    assert!(stiff.total_normal > 0.8 * stiff.tension * WRAP * BAND_HEIGHT);
    // Every contact force the cloth feels from the body is accounted for.
    assert!(stiff.imbalance < 0.01, "imbalance {}", stiff.imbalance);
    assert!(
        (stiff.mid_pressure / laplace_p - 1.).abs() < 0.05,
        "mid-band pressure {} vs T/R {}",
        stiff.mid_pressure,
        laplace_p
    );
    // A softer fabric at the same wrap: less tension, proportionally less pressure.
    let soft = laplace(150.);
    eprintln!(
        "Soft band: T = {:.3} N/m, mid-band P = {:.1} Pa vs T/R = {:.1} Pa",
        soft.tension,
        soft.mid_pressure,
        soft.tension / RADIUS
    );
    assert!(soft.mid_pressure > 0. && soft.mid_pressure < 0.5 * stiff.mid_pressure);
    assert!((soft.mid_pressure / (soft.tension / RADIUS) - 1.).abs() < 0.05);
}

/// A 16 cm square of cloth lying flat `height` above y = 0, `n` × `n` cells.
fn patch(height: f64, n: usize, density: f64) -> CompiledGarment {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels.truncate(1);
    t.seams.clear();
    t.fabrics[0].properties.density = density;
    let p = &mut t.panels[0];
    p.pins.clear();
    p.pin_points.clear();
    p.pattern = Pattern {
        width: 0.16,
        height: 0.16,
        nx: n,
        ny: n,
    };
    p.placement.rotation_degrees = DVec3::new(90., 0., 0.);
    p.placement.translation = DVec3::new(-0.08, height, 0.08);
    t.compile().unwrap()
}

#[test]
fn settled_cloth_on_the_floor_presses_with_its_weight() {
    let settings = VbdSettings {
        dt: 1. / 120.,
        floor: Some(0.),
        ..Default::default()
    };
    let g = patch(0.02, 8, 0.3);
    let floor = SurfaceMesh {
        vertices: vec![
            DVec3::new(5., 0.5, 5.),
            DVec3::new(5.1, 0.5, 5.),
            DVec3::new(5., 0.6, 5.),
        ],
        triangles: vec![[0, 1, 2]],
    }
    .with_floor(0.);
    let mut s = g.initial_state.clone();
    let mut solver = VbdSolver::new(std::sync::Arc::new(g.clone()), Some(&floor), &s).unwrap();
    for _ in 0..240 {
        solver.step(&mut s, &settings, None).unwrap();
    }
    let vertical = s.v.iter().map(|v| v.y.abs()).fold(0., f64::max);
    assert!(vertical < 0.01, "settled: {vertical} m/s");
    let (_, force) = static_pressure(&g, &s.x, &floor, &settings.contact).unwrap();
    let weight: f64 = g.mesh.masses.iter().sum::<f64>() * 9.81;
    let up: f64 = force.iter().map(|f| f.y).sum();
    let normals = vertex_normals(&floor);
    let normal: f64 = force
        .iter()
        .zip(&normals)
        .map(|(f, n)| f.dot(*n).abs())
        .sum();
    eprintln!(
        "Floor: weight {weight:.5} N, Σ F_y = {up:.5} N ({:+.2} %), Σ|F·n| = {normal:.5} N",
        (-up / weight - 1.) * 100.
    );
    // The cloth pushes the floor down with its weight.
    assert!(
        (-up / weight - 1.).abs() < 0.03,
        "Σ F_y {up} vs weight {weight}"
    );
    assert!((normal / weight - 1.).abs() < 0.03);
}

/// Rotate and translate every point.
fn moved(points: &[DVec3], q: DQuat, t: DVec3) -> Vec<DVec3> {
    points.iter().map(|p| q * *p + t).collect()
}

#[test]
fn rigid_motion_of_the_whole_scene_leaves_every_pressure_unchanged() {
    let avatar = cylinder();
    let (g, s) = band(600., 0.0015);
    let contact = OgcSettings::default();
    let (before, _) = static_pressure(&g, &s.x, &avatar, &contact).unwrap();
    let q = DQuat::from_axis_angle(DVec3::new(0.3, 1., -0.2).normalize(), 0.7);
    let t = DVec3::new(0.21, -0.43, 0.137);
    let turned = SurfaceMesh {
        vertices: moved(&avatar.vertices, q, t),
        triangles: avatar.triangles.clone(),
    };
    let (after, _) = static_pressure(&g, &moved(&s.x, q, t), &turned, &contact).unwrap();
    let peak = before.iter().copied().fold(0., f64::max);
    let worst = before
        .iter()
        .zip(&after)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    eprintln!("Objectivity: peak {peak:.3} Pa, largest change {worst:.3e} Pa");
    assert!(peak > 100., "the band presses: {peak}");
    // Rounding only: the same contacts, forces turned with the scene.
    assert!(worst < 1e-12 * peak, "largest change {worst} Pa of {peak}");
}

#[test]
fn no_contact_gives_exactly_zero() {
    let avatar = cylinder();
    // Well outside the 3 mm contact radius.
    let (g, s) = band(600., 0.01);
    let (p, f) = static_pressure(&g, &s.x, &avatar, &OgcSettings::default()).unwrap();
    assert!(p.iter().all(|p| *p == 0.));
    assert!(f.iter().all(|f| *f == DVec3::ZERO));
}

#[test]
fn the_tracker_seeds_at_once_blends_completed_steps_and_caches_still_frames() {
    let avatar = cylinder();
    let contact = OgcSettings::default();
    let (g, near) = band(600., 0.0012);
    let (_, far) = band(600., 0.0022);
    let options = ComfortOptions::default();
    let at = |s: &State, time: f64| State { time, ..s.clone() };
    let (instant_far, _) = static_pressure(&g, &far.x, &avatar, &contact).unwrap();
    let (instant_near, _) = static_pressure(&g, &near.x, &avatar, &contact).unwrap();
    let close = |a: &[f64], b: &[f64], tol: f64| {
        a.iter()
            .zip(b)
            .all(|(x, y)| (x - y).abs() <= tol * y.abs().max(1.))
    };

    // A garment loaded mid-drape: the very first update shows the static field.
    let mut tracker = ComfortTracker::default();
    let loaded = at(&far, 3.7);
    let report = tracker
        .update(
            comfort_input(&g, &loaded, &avatar, &contact),
            options,
            Vec::new,
        )
        .unwrap();
    assert!(close(&report.pressure_pa, &instant_far, 1e-12));
    let generation = report.generation;
    assert!(report.total_normal_force_n > 0.);

    // Same time, same positions (camera orbit, hover): the cached report, not a new field.
    let report = tracker
        .update(
            comfort_input(&g, &loaded, &avatar, &contact),
            options,
            || unreachable!(),
        )
        .unwrap();
    assert_eq!(report.generation, generation);
    // Changing only the zone weighting re-ranks without a new field either.
    let flat = ComfortOptions {
        zone_weighting: false,
        ..options
    };
    let report = tracker
        .update(
            comfort_input(&g, &loaded, &avatar, &contact),
            flat,
            || unreachable!(),
        )
        .unwrap();
    assert_eq!(report.generation, generation);
    assert!(!report.zone_weighting);

    // A completed step blends in with α.
    let a = options.alpha;
    let report = tracker
        .update(
            comfort_input(&g, &at(&near, 3.8), &avatar, &contact),
            options,
            Vec::new,
        )
        .unwrap();
    let blended: Vec<f64> = instant_near
        .iter()
        .zip(&instant_far)
        .map(|(n, f)| a * n + (1. - a) * f)
        .collect();
    assert!(close(&report.pressure_pa, &blended, 1e-12));
    // A constant load converges to itself geometrically.
    let mut last = Vec::new();
    for k in 0..60 {
        let r = tracker
            .update(
                comfort_input(&g, &at(&near, 3.9 + 0.1 * k as f64), &avatar, &contact),
                options,
                Vec::new,
            )
            .unwrap();
        last = r.pressure_pa.clone();
    }
    assert!(close(&last, &instant_near, 1e-6));

    // A time going backwards (a reset drape) seeds again with the static field.
    let report = tracker
        .update(
            comfort_input(&g, &at(&far, 0.), &avatar, &contact),
            options,
            Vec::new,
        )
        .unwrap();
    assert!(close(&report.pressure_pa, &instant_far, 1e-12));
}

fn comfort_input<'a>(
    garment: &'a CompiledGarment,
    state: &'a State,
    avatar: &'a SurfaceMesh,
    contact: &'a OgcSettings,
) -> ComfortInput<'a> {
    ComfortInput {
        garment,
        state,
        avatar,
        contact,
    }
}

#[test]
fn stiff_heavy_denim_presses_harder_than_soft_jersey() {
    // Same wrap and stretch; denim's tension modulus is 25 times jersey's.
    let denim = laplace(1500.);
    let jersey = laplace(60.);
    eprintln!(
        "Denim P = {:.1} Pa, jersey P = {:.1} Pa",
        denim.mid_pressure, jersey.mid_pressure
    );
    assert!(jersey.mid_pressure > 0.);
    assert!(denim.mid_pressure > 5. * jersey.mid_pressure);
}

#[test]
fn hotspots_cite_seams_edges_and_panels_by_id_never_indices() {
    let template = tshirt(&TshirtMeasurements::default(), 2).unwrap();
    let g = template.compile().unwrap();
    let x = &g.initial_state.x;
    let index = FeatureIndex::new(&g, x, &[]);
    let seam_point = |seam: &fashioncraft::garment::seam::CompiledSeam| -> DVec3 {
        seam.probes[seam.probes.len() / 2]
            .terms
            .iter()
            .filter(|(_, w)| *w > 0.)
            .map(|(v, w)| x[*v] * *w)
            .sum()
    };
    // Halfway along every seam, 4 mm off it: that seam (or one it meets there).
    for seam in &g.seams {
        let cause = index.cause_at(seam_point(seam) + DVec3::new(0., 0., 0.004));
        assert!(
            matches!(cause, Cause::Seam { .. }),
            "{:?} at {}",
            cause,
            seam.id
        );
    }
    let front = &g.panels[0];
    // On the hem, a free edge away from every seam: that panel's boundary.
    let (hem, chain) = front
        .boundaries
        .iter()
        .find(|(name, _)| name.contains("hem"))
        .expect("the front has a hem");
    let on_hem = x[chain[chain.len() / 2]];
    assert!(
        g.seams
            .iter()
            .all(|s| seam_point(s).distance(on_hem) > 0.05)
    );
    assert_eq!(
        index.cause_at(on_hem),
        &Cause::Edge {
            panel: front.id.clone(),
            boundary: hem.clone()
        }
    );
    // In the middle of the front, far from its edges: its membrane.
    let centre = front.vertices.clone().map(|v| x[v]).sum::<DVec3>() / front.vertices.len() as f64;
    let nearest = front
        .vertices
        .clone()
        .map(|v| x[v])
        .min_by(|a, b| a.distance(centre).total_cmp(&b.distance(centre)))
        .unwrap();
    assert_eq!(
        index.cause_at(nearest),
        &Cause::Membrane {
            panel: front.id.clone()
        }
    );
    // Far from the garment: no cause.
    assert_eq!(index.cause_at(DVec3::splat(10.)), &Cause::Unknown);

    // The whole pipeline on the band: every hotspot's label names the panel or one of its
    // boundaries, and nothing in it is a number.
    let avatar = cylinder();
    let (band, s) = band(600., 0.0012);
    let mut tracker = ComfortTracker::default();
    let report = tracker
        .update(
            ComfortInput {
                garment: &band,
                state: &s,
                avatar: &avatar,
                contact: &OgcSettings::default(),
            },
            ComfortOptions {
                zone_weighting: false,
                ..Default::default()
            },
            Vec::new,
        )
        .unwrap();
    assert!(!report.hotspots.is_empty());
    let panel = &band.panels[0];
    for h in &report.hotspots {
        let label = h.cause.label();
        assert!(label.starts_with(panel.id.as_str()), "{label}");
        let rest = label
            .trim_start_matches(panel.id.as_str())
            .trim_start_matches(" · ");
        assert!(
            rest.is_empty() || panel.boundaries.contains_key(rest),
            "{label}"
        );
        assert!(!label.chars().any(|c| c.is_ascii_digit()), "{label}");
        assert!(h.p95_pa > 0. && h.p95_pa <= h.peak_pa);
        assert!(h.ratio > 0.);
    }
    let shares = report.membrane_share + report.line_share;
    assert!((shares - 1.).abs() < 1e-12, "{shares}");
    // A tributary area per avatar vertex, the whole surface.
    let total: f64 = vertex_areas(&avatar).iter().sum();
    assert!((report.avatar_area_m2 - total).abs() < 1e-12);
}

#[test]
fn a_failed_evaluation_is_reported_and_not_retried_every_frame() {
    let (g, s) = band(600., 0.0015);
    let broken = SurfaceMesh {
        vertices: vec![DVec3::ZERO; 3],
        triangles: vec![[0, 1, 2]],
    };
    let contact = OgcSettings::default();
    let mut tracker = ComfortTracker::default();
    let options = ComfortOptions::default();
    let first = tracker
        .update(comfort_input(&g, &s, &broken, &contact), options, Vec::new)
        .err();
    assert!(first.is_some());
    assert!(tracker.report().is_none() && tracker.error().is_some());
    // The same inputs again: the same error at once, nothing evaluated.
    let again = tracker.update(
        comfort_input(&g, &s, &broken, &contact),
        options,
        || unreachable!(),
    );
    assert_eq!(again.err(), first);
    // A valid avatar evaluates again.
    let avatar = cylinder();
    assert!(
        tracker
            .update(comfort_input(&g, &s, &avatar, &contact), options, Vec::new)
            .is_ok()
    );
    assert!(tracker.error().is_none());
}
