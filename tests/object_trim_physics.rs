//! Physical object trims: a mass added to the cloth under the object, and a rigid patch
//! solidified to its flat rest shape. Checked by balances (exact total mass, centre-of-mass
//! free fall at g), by a torque the trim's weight must produce, and by the patch's shape.
use fashioncraft::{
    authoring,
    avatar::SurfaceMesh,
    garment::{
        GarmentTemplate,
        pins::MaterialPinTarget,
        trims::{Trim, TrimKind, object_patch},
    },
    model::State,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use std::sync::Arc;

fn far_away() -> SurfaceMesh {
    SurfaceMesh {
        vertices: vec![
            DVec3::new(50., 0.5, 50.),
            DVec3::new(50.1, 0.5, 50.),
            DVec3::new(50., 0.6, 50.),
        ],
        triangles: vec![[0, 1, 2]],
    }
}

/// A flat 24 cm square lying horizontal at 1 m, 12 × 12 cells.
fn square() -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels.truncate(1);
    t.seams.clear();
    let p = &mut t.panels[0];
    p.pins.clear();
    p.pattern = fashioncraft::model::Pattern {
        width: 0.24,
        height: 0.24,
        nx: 12,
        ny: 12,
    };
    p.placement.rotation_degrees = DVec3::new(90., 0., 0.);
    p.placement.translation = DVec3::new(-0.12, 1., 0.12);
    t
}

/// The square held at the vertex nearest its centre.
fn held(mut t: GarmentTemplate) -> GarmentTemplate {
    let g = t.compile().unwrap();
    let centre = DVec2::splat(0.12);
    let i = (0..g.mesh.uv.len())
        .min_by(|a, b| {
            g.mesh.uv[*a]
                .distance(centre)
                .total_cmp(&g.mesh.uv[*b].distance(centre))
        })
        .unwrap();
    t.pin_targets = vec![MaterialPinTarget {
        panel: t.panels[0].id.clone(),
        uv: g.mesh.uv[i],
        world: g.initial_state.x[i],
    }];
    t.version = 2;
    t
}

/// A `w` × `h` m flat box object at `at` on the square.
fn plate(t: &GarmentTemplate, at: DVec2, w: f32, h: f32, mass_kg: f64, rigid: bool) -> Trim {
    let (x, y) = (w / 2., h / 2.);
    Trim {
        id: "plate".into(),
        panel_id: t.panels[0].id.clone(),
        kind: TrimKind::Object {
            name: "Plate".into(),
            center_m: at,
            turn_degrees: 0.,
            scale: 1.,
            vertices: vec![[-x, -y, 0.], [x, -y, 0.], [x, y, 0.], [-x, y, 0.002]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            mass_kg,
            rigid,
        },
    }
}

fn with(mut t: GarmentTemplate, trim: Trim) -> GarmentTemplate {
    t.trims.push(trim);
    t
}

fn settings(dt: f64, damping: f64) -> VbdSettings {
    VbdSettings {
        dt,
        iterations: 32,
        damping,
        ..Default::default()
    }
}

fn run(t: &GarmentTemplate, dt: f64, steps: usize, damping: f64) -> State {
    let g = Arc::new(t.compile().unwrap());
    let mut s = g.initial_state.clone();
    let mut solver = VbdSolver::new(g, Some(&far_away()), &s).unwrap();
    for _ in 0..steps {
        solver.step(&mut s, &settings(dt, damping), None).unwrap();
    }
    s
}

#[test]
fn the_trim_mass_is_added_exactly_to_the_cloth_under_it() {
    let t = square();
    let bare = t.compile().unwrap();
    let trim = plate(&t, DVec2::new(0.06, 0.12), 0.065, 0.045, 0.35, false);
    let heavy = with(t.clone(), trim.clone()).compile().unwrap();
    let total = |m: &[f64]| m.iter().sum::<f64>();
    let added = total(&heavy.mesh.masses) - total(&bare.mesh.masses);
    assert!((added - 0.35).abs() < 1e-12, "added {added} kg");
    let patch = object_patch(&heavy, &trim);
    assert!(patch.len() >= 6, "{patch:?}");
    for v in 0..bare.mesh.masses.len() {
        let delta = heavy.mesh.masses[v] - bare.mesh.masses[v];
        if patch.contains(&v) {
            // Under the plate, every vertex is in [0.0275, 0.0925] × [0.0975, 0.1425] and
            // gained mass.
            let uv = heavy.mesh.uv[v];
            assert!((0.0275..=0.0925).contains(&uv.x), "{uv}");
            assert!((0.0975..=0.1425).contains(&uv.y), "{uv}");
            assert!(delta > 0., "vertex {v}");
        } else {
            assert_eq!(delta, 0., "vertex {v} is not under the plate");
        }
    }

    // Smaller than one cell: the mass goes to the triangle under the centre, still exactly.
    let tiny = plate(&t, DVec2::new(0.105, 0.115), 0.002, 0.002, 0.01, false);
    let g = with(t.clone(), tiny.clone()).compile().unwrap();
    assert!(object_patch(&g, &tiny).is_empty());
    let added = total(&g.mesh.masses) - total(&bare.mesh.masses);
    assert!((added - 0.01).abs() < 1e-14, "added {added} kg");
}

#[test]
fn a_look_only_trim_changes_nothing_and_its_file_is_unchanged() {
    let t = square();
    let trim = plate(&t, DVec2::new(0.06, 0.12), 0.06, 0.04, 0., false);
    let text = serde_json::to_string(&trim).unwrap();
    assert!(
        !text.contains("mass_kg") && !text.contains("rigid"),
        "{text}"
    );
    let g = with(t.clone(), trim.clone()).compile().unwrap();
    assert_eq!(g.mesh.masses, t.compile().unwrap().mesh.masses);
    assert!(g.solid.is_empty());
    assert!(authoring::same_physics(&t, &with(t.clone(), trim)));
    // A weighted one is physics: placing it resets the drape.
    let heavy = plate(&t, DVec2::new(0.06, 0.12), 0.06, 0.04, 0.1, false);
    assert!(!authoring::same_physics(&t, &with(t.clone(), heavy)));
}

#[test]
fn a_weighted_square_falls_at_g_and_the_weight_tips_a_held_square() {
    // Momentum balance: inertia and gravity read the same masses, so the mass-weighted mean
    // velocity of a free square falls at g with or without the plate. Were the trim's mass
    // given to gravity alone it would fall faster.
    let t = square();
    let heavy = with(
        t.clone(),
        plate(&t, DVec2::new(0.05, 0.12), 0.06, 0.06, 0.5, false),
    );
    let g = heavy.compile().unwrap();
    let state = run(&heavy, 1. / 480., 60, 0.);
    let mass: f64 = g.mesh.masses.iter().sum();
    let momentum = state
        .v
        .iter()
        .zip(&g.mesh.masses)
        .map(|(v, m)| *v * *m)
        .sum::<DVec3>();
    let fall = momentum.y / mass;
    assert!((fall + 9.81 * 0.125).abs() < 0.02, "{fall} m/s");

    // Torque: held at its centre, a square with a 300 g plate on one side tips toward it;
    // with the same plate weighing nothing it stays level.
    let tilt = |t: &GarmentTemplate| {
        let s = run(t, 1. / 240., 240, 2.);
        let g = t.compile().unwrap();
        let side = |left: bool| {
            let ys: Vec<f64> = (0..s.x.len())
                .filter(|&v| {
                    let u = g.mesh.uv[v].x;
                    if left { u < 0.06 } else { u > 0.18 }
                })
                .map(|v| s.x[v].y)
                .collect();
            ys.iter().sum::<f64>() / ys.len() as f64
        };
        side(false) - side(true)
    };
    let at = DVec2::new(0.03, 0.12);
    let light = tilt(&held(with(t.clone(), plate(&t, at, 0.05, 0.08, 0., false))));
    let weighted = tilt(&held(with(
        t.clone(),
        plate(&t, at, 0.05, 0.08, 0.3, false),
    )));
    assert!(light.abs() < 0.01, "a massless plate tilts {light} m");
    assert!(weighted > 0.03, "the weighted side drops: {weighted} m");
}

#[test]
fn a_rigid_plate_keeps_the_cloth_under_it_flat() {
    // Held at its centre, the square droops like an umbrella. A rigid plate covering its middle
    // keeps that patch flat: the patch's points stay at their rest distances.
    let t = square();
    let at = DVec2::splat(0.12);
    let soft = held(with(t.clone(), plate(&t, at, 0.125, 0.125, 0., false)));
    let hard = held(with(t.clone(), plate(&t, at, 0.125, 0.125, 0., true)));
    let g = hard.compile().unwrap();
    assert_eq!(g.solid.len(), 1);
    // The held vertex is not drawn to the plate's shape (a pin wins), so it is left out.
    let patch: Vec<usize> = g.solid[0]
        .vertices
        .iter()
        .copied()
        .filter(|&v| g.mesh.pins[v].is_none())
        .collect();
    assert!(patch.len() >= 25, "{}", patch.len());
    // Shape, not pose: the plate may tip as a whole (rigid motion is free), but its points
    // must keep their rest distances and stay in one plane.
    let shape = |t: &GarmentTemplate| {
        let s = run(t, 1. / 240., 240, 2.);
        let mut strain = 0f64;
        for (i, &a) in patch.iter().enumerate() {
            for &b in &patch[i + 1..] {
                let rest = g.mesh.uv[a].distance(g.mesh.uv[b]);
                strain = strain.max((s.x[a].distance(s.x[b]) - rest).abs() / rest);
            }
        }
        // Out of plane: distance from the plane through the patch's centre whose normal is
        // the cross product of its two diagonals.
        let at = |uv: DVec2| {
            patch
                .iter()
                .copied()
                .min_by(|a, b| {
                    g.mesh.uv[*a]
                        .distance(uv)
                        .total_cmp(&g.mesh.uv[*b].distance(uv))
                })
                .unwrap()
        };
        let (lo, hi) = (DVec2::splat(0.06), DVec2::splat(0.18));
        let d1 = s.x[at(hi)] - s.x[at(lo)];
        let d2 = s.x[at(DVec2::new(hi.x, lo.y))] - s.x[at(DVec2::new(lo.x, hi.y))];
        let n = d1.cross(d2).normalize();
        let centre = patch.iter().map(|&v| s.x[v]).sum::<DVec3>() / patch.len() as f64;
        let bow = patch
            .iter()
            .map(|&v| (s.x[v] - centre).dot(n).abs())
            .fold(0f64, f64::max);
        (strain, bow)
    };
    let (soft_strain, soft_bow) = shape(&soft);
    let (hard_strain, hard_bow) = shape(&hard);
    eprintln!(
        "soft: strain {soft_strain} bow {soft_bow} m; rigid: strain {hard_strain} bow {hard_bow} m"
    );
    assert!(soft_bow > 0.01, "the soft middle bows {soft_bow} m");
    assert!(hard_bow < 0.2 * soft_bow, "{hard_bow} m vs {soft_bow} m");
    assert!(
        hard_strain < 0.1 * soft_strain.max(1e-6),
        "{hard_strain} vs {soft_strain}"
    );
}

#[test]
fn physical_trims_are_validated() {
    let t = square();
    let mut too_heavy = plate(&t, DVec2::splat(0.12), 0.05, 0.05, 25., false);
    assert!(too_heavy.validate().is_err());
    if let TrimKind::Object { mass_kg, .. } = &mut too_heavy.kind {
        *mass_kg = -0.1;
    }
    assert!(too_heavy.validate().is_err());
    // Rigid needs an area of cloth under it.
    let speck = plate(&t, DVec2::new(0.105, 0.115), 0.002, 0.002, 0., true);
    let err = with(t.clone(), speck).compile().unwrap_err();
    assert!(err.contains("fewer than three"), "{err}");
    // Two rigid plates may not share cloth.
    let mut a = plate(&t, DVec2::splat(0.10), 0.06, 0.06, 0., true);
    let mut b = a.clone();
    b.id = "plate-2".into();
    if let TrimKind::Object { center_m, .. } = &mut b.kind {
        *center_m = DVec2::splat(0.12);
    }
    let err = with(with(t.clone(), a.clone()), b).compile().unwrap_err();
    assert!(err.contains("overlaps"), "{err}");
    a.id = "plate-1".into();
    assert!(with(t, a).compile().is_ok());
}
