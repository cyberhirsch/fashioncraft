//! Phase P1-B verification:
//! 1. Collision-free `SdfShellArrange` (`band_collar` + `patch_pocket`) across 5 diverse bodies
//!    in both flat and draped states (`>= 95 %`, `>= 19/20`, 0 OGC intersections, 0 pocket seam
//!    gaps > 20 mm).
//! 2. Coupled OGC separation on 2D sleeve lengthening (`move_points`) + `simulation.reset` with
//!    an attached cuff (0 OGC deadlock, 2D rest coordinates untouched), plus gentle implicit seam
//!    stiffness ramp (`0.25 -> 0.60 -> 1.00`).
//! 3. `check_garment` <-> 9-zone OGC `BodyComfort` parity (`±0.01 kPa`, detecting `NeckClavicle`
//!    pressure > 1.05 kPa below the legacy 2.0 kPa flat threshold).
//! 4. Stateless CLI transcript compaction cutting multi-turn verbose history by `> 50 %` while
//!    keeping the latest `scene_summary` / `piece_detail` and recent tool turns intact.
use fashioncraft::{
    agent_build::{self, Lay},
    agent_check, agent_ops, assistant,
    authoring::{self, Command},
    avatar::{MeshCollider, SurfaceMesh, diagnostics::check_vbd_initialization},
    avatar_maker::{MacroBody, MacroTargets},
    body_comfort,
    garment::{
        GarmentTemplate,
        arrangement::load_sidecar,
        presets::{self, ShirtMeasurements},
        sdf_arrange::{self, ArrangeOptions, SEAM_RAMP_STAGES},
    },
    garment_spec::{self, Body, GarmentSpec},
    ogc::OgcSettings,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

type Avatar = (String, SurfaceMesh, BTreeMap<String, DVec3>);

fn mannequin() -> Avatar {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let joints = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    (
        "mannequin-175cm".into(),
        SurfaceMesh::load_obj(&path).unwrap(),
        joints,
    )
}

fn made_avatar(label: &str, mut body: MacroBody, height_cm: f64) -> Avatar {
    let targets = MacroTargets::bundled().unwrap();
    body.height = targets.height_for(&body, height_cm).unwrap();
    let made = targets.make(&body).unwrap();
    (label.into(), made.surface, made.joints)
}

fn five_diverse_bodies() -> Vec<Avatar> {
    let petite = MacroBody {
        weight: 0.4,
        asian: 1.0,
        african: 0.0,
        european: 0.0,
        ..MacroBody::typical(0.0, 26.0)
    };
    let muscular_male = MacroBody {
        muscle: 0.85,
        weight: 0.70,
        european: 1.0,
        african: 0.0,
        asian: 0.0,
        ..MacroBody::typical(1.0, 28.0)
    };
    let mut curvy_female = MacroBody {
        weight: 0.70,
        cupsize: 0.75,
        european: 0.6,
        african: 0.2,
        asian: 0.2,
        ..MacroBody::typical(0.0, 32.0)
    };
    curvy_female.measures[3] = 0.5;
    let slim_youth = MacroBody {
        weight: 0.32,
        muscle: 0.35,
        cupsize: 0.15,
        european: 0.5,
        asian: 0.5,
        african: 0.0,
        ..MacroBody::typical(0.0, 14.0)
    };
    vec![
        mannequin(),
        made_avatar("petite-161cm", petite, 161.0),
        made_avatar("muscular-male-180cm", muscular_male, 180.0),
        made_avatar("curvy-female-168cm", curvy_female, 168.0),
        made_avatar("slim-youth-156cm", slim_youth, 156.0),
    ]
}

fn fitted_shirt_for(surface: &SurfaceMesh, joints: &BTreeMap<String, DVec3>) -> GarmentTemplate {
    let body = Body::measure(surface, joints).unwrap();
    let upper_arm = (body.bust * 0.34).clamp(0.24, 0.42);
    let m = ShirtMeasurements {
        bust_m: body.bust,
        hip_m: body.hip.max(body.bust),
        ease_m: 0.12,
        length_m: (body.shoulder_y - body.hip_y).clamp(0.45, 0.75),
        shoulder_m: body.shoulders.min((body.bust + 0.12) * 0.5 + 0.04),
        upper_arm_m: upper_arm,
        sleeve_m: (body.arm * 0.48).clamp(0.24, 0.38),
        cuff_m: (upper_arm * 0.95).clamp(0.20, 0.40),
        top_m: body.shoulder_y + 0.02,
        arms: [
            [body.arms[0][0], body.arms[0][1]],
            [body.arms[1][0], body.arms[1][1]],
        ],
    };
    presets::shirt_around(&m, 1, Some(&surface.vertices)).unwrap()
}

fn body_axis(surface: &SurfaceMesh) -> DVec3 {
    surface.vertices.iter().copied().sum::<DVec3>() / surface.vertices.len().max(1) as f64
}

fn lay_and_validate_detail(
    template: &GarmentTemplate,
    base_garment: &fashioncraft::garment::CompiledGarment,
    base_state: &fashioncraft::model::State,
    collider: &MeshCollider,
    build: &agent_build::Build,
    contact_radius: f64,
) -> Result<
    (
        GarmentTemplate,
        fashioncraft::garment::CompiledGarment,
        fashioncraft::model::State,
    ),
    String,
> {
    let lay = build.lay.as_ref().ok_or("Build has no Lay spec")?;
    let (piece_id, host_id) = match lay {
        Lay::Over { piece, host, .. } => (piece.clone(), Some(host.clone())),
        Lay::Up { piece, .. } | Lay::Down { piece, .. } => (piece.clone(), None),
    };
    let edit = agent_build::compose(template, &build.commands)?;
    let mut start = edit.state_keeping_drape(base_garment, base_state);
    let after_template = agent_build::applied(template, build)?;
    let after_garment = edit.garment;
    if let Some(host) = &host_id {
        let trigger = (contact_radius * 0.7).max(0.002);
        let target = contact_radius + 0.001;
        sdf_arrange::lift_remeshed_panel_clear(
            &after_garment,
            &mut start.x,
            host,
            collider,
            trigger,
            target,
        );
    }
    let mut sep_panels = vec![piece_id];
    if let Some(host) = host_id {
        sep_panels.push(host);
    }
    let axis = body_axis(&collider.surface);
    let base = contact_radius * 2.0 + 0.002;
    let mut last_err = String::new();
    for clearance in [base, 2.0 * base, 4.0 * base] {
        let placed = agent_build::lay_with_collider(
            &after_garment,
            &start.x,
            lay,
            clearance,
            axis,
            Some(collider),
        );
        if placed.is_empty() {
            last_err = "nothing to lay".into();
            continue;
        }
        let mut candidate = start.clone();
        for (v, p) in placed {
            if v < candidate.x.len() {
                candidate.x[v] = p;
                candidate.v[v] = DVec3::ZERO;
            }
        }
        let ok = check_vbd_initialization(
            Arc::new(after_garment.clone()),
            &collider.surface,
            &candidate,
        )
        .or_else(|_| {
            let mut opts = ArrangeOptions::from_contact_radius(contact_radius);
            opts.cloth_clearance_m = opts.cloth_clearance_m.max(clearance);
            sdf_arrange::separate_for_ogc(
                &after_template,
                &after_garment,
                &mut candidate,
                Some(collider),
                &sep_panels,
                opts,
            )
            .map(|_| ())
        });
        match ok {
            Ok(()) => {
                // Re-verify directly via VbdSolver::new to certify 0 OGC intersections.
                VbdSolver::new(
                    Arc::new(after_garment.clone()),
                    Some(&collider.surface),
                    &candidate,
                )?;
                return Ok((after_template, after_garment, candidate));
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

#[test]
fn band_collar_and_patch_pocket_clear_ogc_across_five_bodies_flat_and_draped() {
    let bodies = five_diverse_bodies();
    assert_eq!(bodies.len(), 5);
    let contact = OgcSettings::default();
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut pocket_cases = 0usize;
    let mut pocket_over_20mm = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for (label, surface, joints) in &bodies {
        let collider = MeshCollider::new(Arc::new(surface.clone()), 1e5).unwrap();
        let template = fitted_shirt_for(surface, joints);
        let flat_garment = template.compile().unwrap();
        let mut flat_state = flat_garment.initial_state.clone();
        // Ensure the drafted shirt itself starts clear before testing details.
        if check_vbd_initialization(
            Arc::new(flat_garment.clone()),
            &collider.surface,
            &flat_state,
        )
        .is_err()
        {
            sdf_arrange::separate_for_ogc(
                &template,
                &flat_garment,
                &mut flat_state,
                Some(&collider),
                &[],
                ArrangeOptions::from_contact_radius(contact.radius),
            )
            .unwrap_or_else(|e| panic!("{label}: base shirt could not separate: {e}"));
        }

        // Drape briefly on CPU so front/back close around the neck and hug chest/shoulders.
        let mut draped_state = flat_state.clone();
        let mut solver = VbdSolver::new(
            Arc::new(flat_garment.clone()),
            Some(&collider.surface),
            &draped_state,
        )
        .unwrap();
        let sim_settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 10,
            friction: 0.3,
            ..Default::default()
        };
        while draped_state.time < 0.55 {
            solver
                .step(&mut draped_state, &sim_settings, None)
                .unwrap_or_else(|e| panic!("{label}: drape step failed: {e}"));
        }

        let front = template.panels.iter().find(|p| p.id == "front").unwrap();
        let poly = front.polygon.as_ref().unwrap();
        let lo = poly
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |a, b| a.min(*b));
        let hi = poly
            .points
            .iter()
            .fold(DVec2::splat(f64::NEG_INFINITY), |a, b| a.max(*b));
        let centre_cm = ((lo + hi) * 0.5) * 100.0;

        let collar_args = json!({
            "kind": "band_collar",
            "height_cm": 3.5,
            "segments": [
                {"piece": "front", "segment": "neck-left"},
                {"piece": "front", "segment": "neck-bottom"},
                {"piece": "front", "segment": "neck-right"},
                {"piece": "back", "segment": "neck-right"},
                {"piece": "back", "segment": "neck-bottom"},
                {"piece": "back", "segment": "neck-left"},
            ]
        });
        let pocket_args = json!({
            "kind": "patch_pocket",
            "piece": "front",
            "width_cm": 11.0,
            "height_cm": 12.0,
            "centre_cm": [centre_cm.x, centre_cm.y],
        });

        for (state_kind, base_state) in [("flat", &flat_state), ("draped", &draped_state)] {
            // 1. band_collar
            total += 1;
            let collar_build = agent_build::add_detail(&template, &collar_args).unwrap();
            match lay_and_validate_detail(
                &template,
                &flat_garment,
                base_state,
                &collider,
                &collar_build,
                contact.radius,
            ) {
                Ok(_) => passed += 1,
                Err(e) => failures.push(format!("{label}/{state_kind}/band_collar: {e}")),
            }

            // 2. patch_pocket
            total += 1;
            pocket_cases += 1;
            let pocket_build = agent_build::add_detail(&template, &pocket_args).unwrap();
            match lay_and_validate_detail(
                &template,
                &flat_garment,
                base_state,
                &collider,
                &pocket_build,
                contact.radius,
            ) {
                Ok((_, after_garment, after_state)) => {
                    let seam = after_garment.seams.last().unwrap();
                    let gap_mm = seam.max_gap(&after_state.x) * 1000.0;
                    if gap_mm > 20.0 {
                        pocket_over_20mm += 1;
                        failures.push(format!(
                            "{label}/{state_kind}/patch_pocket: seam gap {gap_mm:.1} mm > 20 mm"
                        ));
                    } else {
                        passed += 1;
                    }
                }
                Err(e) => failures.push(format!("{label}/{state_kind}/patch_pocket: {e}")),
            }
        }
    }

    assert_eq!(total, 20);
    assert_eq!(pocket_cases, 10);
    assert_eq!(
        pocket_over_20mm, 0,
        "pocket seam gap > 20 mm in {pocket_over_20mm} case(s): {failures:#?}"
    );
    assert!(
        passed >= 19,
        "expected >= 19/20 (>= 95%) passing OGC initialization, got {passed}/{total}; failures: {failures:#?}"
    );
}

#[test]
fn lengthening_sleeve_with_attached_cuff_and_reset_never_deadlocks_ogc() {
    let (_, surface, joints) = mannequin();
    let collider = MeshCollider::new(Arc::new(surface.clone()), 1e5).unwrap();
    let body = Body::measure(&surface, &joints).unwrap();
    let spec: GarmentSpec = serde_json::from_value(json!({
        "kind": "hoodie",
        "sleeve_style": "set_in",
        "cuffs": "rib",
    }))
    .unwrap();
    let template = garment_spec::compile(&spec, &body, Some(&surface.vertices))
        .unwrap()
        .template;
    let sleeve = template
        .panels
        .iter()
        .find(|p| p.id == "sleeve-right")
        .expect("hoodie has sleeve-right");
    assert!(
        template.panels.iter().any(|p| p.id == "cuff-right"),
        "hoodie has cuff-right"
    );
    let poly = sleeve.polygon.as_ref().unwrap();
    let hem_idx = poly
        .edges
        .iter()
        .position(|e| e == "hem")
        .expect("sleeve has hem edge");
    let n = poly.points.len();
    let hem_pts = [hem_idx, (hem_idx + 1) % n];

    // Lengthen sleeve-right downward by +10 cm via 2D move_points (just like the hoodie bug).
    let plan = agent_ops::plan(
        &template,
        "move_points",
        &json!({
            "piece": "sleeve-right",
            "points": hem_pts,
            "dx_cm": 0.0,
            "dy_cm": 10.0,
        }),
    )
    .unwrap();
    let edit = authoring::apply(&template, plan.command).unwrap();
    let after_template = edit.template;
    let after_garment = edit.garment;
    let rest_uv_before = after_garment.mesh.uv.clone();

    // Confirm raw initial_state hits an OGC collision (sleeve overlaps cuff / arm).
    let raw_state = after_garment.initial_state.clone();
    assert!(
        check_vbd_initialization(
            Arc::new(after_garment.clone()),
            &collider.surface,
            &raw_state,
        )
        .is_err(),
        "expected raw +10 cm sleeve lengthening to collide with cuff/arm before separation"
    );

    // 1. Coupled separator for edited panel `sleeve-right` + directly sewn `cuff-right`.
    let mut separated = raw_state.clone();
    let report = sdf_arrange::separate_for_ogc(
        &after_template,
        &after_garment,
        &mut separated,
        Some(&collider),
        &["sleeve-right".to_owned()],
        ArrangeOptions::default(),
    )
    .expect("separate_for_ogc should clear sleeve + cuff collision");
    assert!(report.cleared);
    assert!(
        check_vbd_initialization(
            Arc::new(after_garment.clone()),
            &collider.surface,
            &separated,
        )
        .is_ok()
    );
    // 2D material rest coordinates must remain completely untouched.
    assert_eq!(after_garment.mesh.uv, rest_uv_before);

    // 2. Simulate `simulation.reset` (empty edited_panels -> inferred colliding panels + coupled cuffs).
    let mut reset_state = after_garment.initial_state.clone();
    let reset_report = sdf_arrange::separate_for_ogc(
        &after_template,
        &after_garment,
        &mut reset_state,
        Some(&collider),
        &[],
        ArrangeOptions::default(),
    )
    .expect("simulation.reset separator should never deadlock OGC");
    assert!(reset_report.cleared);
    VbdSolver::new(
        Arc::new(after_garment.clone()),
        Some(&collider.surface),
        &reset_state,
    )
    .expect("post-reset state must pass VbdSolver::new");

    // 3. Verify gentle implicit seam stiffness ramp progression (0.25 -> 0.60 -> 1.00).
    assert!(sdf_arrange::needs_seam_ramp(&after_garment, &reset_state.x));
    let base_stiff: Vec<f64> = after_garment.seams.iter().map(|s| s.stiffness).collect();
    assert_eq!(sdf_arrange::seam_ramp_stage(0.0, 10.0), (0, 0.25));
    assert_eq!(sdf_arrange::seam_ramp_stage(0.40, 10.0), (1, 0.60));
    assert_eq!(sdf_arrange::seam_ramp_stage(0.80, 10.0), (2, 1.00));
    assert_eq!(SEAM_RAMP_STAGES[2].1, 1.0);
    let ramped_garment = sdf_arrange::scale_garment_seams(&after_garment, &base_stiff, 0.25);
    assert!(
        ramped_garment
            .seams
            .iter()
            .zip(&base_stiff)
            .all(|(s, &b)| (s.stiffness - b * 0.25).abs() < 1e-6)
    );
    let mut solver = VbdSolver::new(
        Arc::new(ramped_garment),
        Some(&collider.surface),
        &reset_state,
    )
    .unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 8,
        friction: 0.3,
        ..Default::default()
    };
    for _ in 0..3 {
        solver.step(&mut reset_state, &settings, None).unwrap();
    }
    assert!(reset_state.x.iter().all(|p| p.is_finite()));
}

#[test]
fn editing_front_away_from_neck_keeps_shared_band_collar_stationary_during_ogc_separation() {
    let (_, surface, joints) = mannequin();
    let collider = MeshCollider::new(Arc::new(surface.clone()), 1e5).unwrap();
    let contact = OgcSettings::default();
    let template = fitted_shirt_for(&surface, &joints);
    let flat_garment = template.compile().unwrap();
    let mut state = flat_garment.initial_state.clone();
    if check_vbd_initialization(Arc::new(flat_garment.clone()), &collider.surface, &state).is_err()
    {
        sdf_arrange::separate_for_ogc(
            &template,
            &flat_garment,
            &mut state,
            Some(&collider),
            &[],
            ArrangeOptions::from_contact_radius(contact.radius),
        )
        .unwrap();
    }
    // Drape briefly so front/back hug the torso and neckline.
    let mut solver = VbdSolver::new(
        Arc::new(flat_garment.clone()),
        Some(&collider.surface),
        &state,
    )
    .unwrap();
    let sim_settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 10,
        friction: 0.3,
        ..Default::default()
    };
    while state.time < 0.55 {
        solver.step(&mut state, &sim_settings, None).unwrap();
    }

    // 1. Attach a band_collar sewn to both front and back.
    let collar_args = json!({
        "kind": "band_collar",
        "height_cm": 3.5,
        "segments": [
            {"piece": "front", "segment": "neck-left"},
            {"piece": "front", "segment": "neck-bottom"},
            {"piece": "front", "segment": "neck-right"},
            {"piece": "back", "segment": "neck-right"},
            {"piece": "back", "segment": "neck-bottom"},
            {"piece": "back", "segment": "neck-left"},
        ]
    });
    let collar_build = agent_build::add_detail(&template, &collar_args).unwrap();
    let collar_id = match collar_build.lay.as_ref().unwrap() {
        Lay::Up { piece, .. } | Lay::Down { piece, .. } | Lay::Over { piece, .. } => piece.clone(),
    };
    let (t1, g1, s1) = lay_and_validate_detail(
        &template,
        &flat_garment,
        &state,
        &collider,
        &collar_build,
        contact.radius,
    )
    .expect("band_collar attaches cleanly on draped shirt");

    // 2. Attach a patch_pocket on front.
    let front_panel = t1.panels.iter().find(|p| p.id == "front").unwrap();
    let poly = front_panel.polygon.as_ref().unwrap();
    let lo = poly
        .points
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |a, b| a.min(*b));
    let hi = poly
        .points
        .iter()
        .fold(DVec2::splat(f64::NEG_INFINITY), |a, b| a.max(*b));
    let centre_cm = ((lo + hi) * 0.5) * 100.0;
    let pocket_args = json!({
        "kind": "patch_pocket",
        "piece": "front",
        "width_cm": 11.0,
        "height_cm": 12.0,
        "centre_cm": [centre_cm.x, centre_cm.y],
    });
    let pocket_build = agent_build::add_detail(&t1, &pocket_args).unwrap();
    let (t2, g2, s2) =
        lay_and_validate_detail(&t1, &g1, &s1, &collider, &pocket_build, contact.radius)
            .expect("patch_pocket attaches cleanly on draped shirt with collar");

    // 3. Apply a MovePoints authoring edit on `front` hem (away from the neck).
    let mut t2 = t2;
    for seam in &mut t2.seams {
        if seam.id == "side-left" || seam.id == "side-right" {
            seam.allow_ease = true;
        }
    }
    let front_poly = t2
        .panels
        .iter()
        .find(|p| p.id == "front")
        .unwrap()
        .polygon
        .as_ref()
        .unwrap();
    let max_y = front_poly
        .points
        .iter()
        .map(|p| p.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let hem_pts: Vec<usize> = front_poly
        .points
        .iter()
        .enumerate()
        .filter(|(_, p)| (max_y - p.y).abs() < 0.03)
        .map(|(i, _)| i)
        .collect();
    assert!(!hem_pts.is_empty(), "front panel has hem vertices");
    let plan = agent_ops::plan(
        &t2,
        "move_points",
        &json!({
            "piece": "front",
            "points": hem_pts,
            "dx_cm": 0.0,
            "dy_cm": 3.0,
        }),
    )
    .unwrap();
    let edit = authoring::apply(&t2, plan.command).unwrap();
    let mut edited_state = edit.state_keeping_drape(&g2, &s2);
    let after_template = edit.template;
    let after_garment = edit.garment;

    // Ensure `front` triggers an OGC conflict away from the neck (colliding front with body/pocket)
    // while leaving the collar and neckline completely untouched.
    let front_idx = after_garment
        .panels
        .iter()
        .position(|p| p.id == "front")
        .unwrap();
    let collar_idx = after_garment
        .panels
        .iter()
        .position(|p| p.id == collar_id)
        .unwrap();
    let collar_min_y = after_garment.panels[collar_idx]
        .vertices
        .clone()
        .map(|v| edited_state.x[v].y)
        .fold(f64::INFINITY, f64::min);
    if check_vbd_initialization(
        Arc::new(after_garment.clone()),
        &collider.surface,
        &edited_state,
    )
    .is_ok()
    {
        for v in after_garment.panels[front_idx].vertices.clone() {
            if edited_state.x[v].y < collar_min_y - 0.14 {
                edited_state.x[v].z -= 0.025;
            }
        }
    }
    assert!(
        check_vbd_initialization(
            Arc::new(after_garment.clone()),
            &collider.surface,
            &edited_state,
        )
        .is_err(),
        "expected front edit away from neck to require OGC separation"
    );

    let collar_before: Vec<DVec3> = after_garment.panels[collar_idx]
        .vertices
        .clone()
        .map(|v| edited_state.x[v])
        .collect();
    let collar_seam_id = after_template
        .seams
        .iter()
        .find(|s| s.references().any(|r| r.panel == collar_id))
        .expect("collar seam exists")
        .id
        .clone();
    let collar_seam = after_garment
        .seams
        .iter()
        .find(|s| s.id == collar_seam_id)
        .unwrap();
    let gap_before = collar_seam.max_gap(&edited_state.x);

    let report = sdf_arrange::separate_for_ogc(
        &after_template,
        &after_garment,
        &mut edited_state,
        Some(&collider),
        &["front".to_owned()],
        ArrangeOptions::from_contact_radius(contact.radius),
    )
    .expect("separate_for_ogc should clear front conflict without disturbing collar");
    assert!(report.cleared);
    VbdSolver::new(
        Arc::new(after_garment.clone()),
        Some(&collider.surface),
        &edited_state,
    )
    .expect("post-separation state must pass VbdSolver::new");

    let max_collar_disp = after_garment.panels[collar_idx]
        .vertices
        .clone()
        .zip(&collar_before)
        .map(|(v, &p0)| edited_state.x[v].distance(p0))
        .fold(0.0_f64, f64::max);
    assert!(
        max_collar_disp < 0.001,
        "shared band_collar moved by {:.4} m (>= 1 mm) during unrelated front edit; moved_panels={:?}",
        max_collar_disp,
        report.moved_panels
    );
    let gap_after = collar_seam.max_gap(&edited_state.x);
    assert!(
        (gap_after - gap_before).abs() < 0.001,
        "collar neckline seam gap changed from {:.4} m to {:.4} m",
        gap_before,
        gap_after
    );
}

#[test]
fn check_garment_matches_body_comfort_within_0_01_kpa_and_catches_neck_tightness() {
    let (_, surface, _) = mannequin();
    let collider = MeshCollider::new(Arc::new(surface.clone()), 1e5).unwrap();
    let contact = OgcSettings::default();

    // Locate an avatar vertex classified in NeckClavicle so we press a small cloth strip gently
    // against the throat/clavicle well below the legacy 2.0 kPa flat threshold (> 1.05 kPa, < 2.0 kPa).
    let normals = body_comfort::vertex_normals(&surface);
    let zones = body_comfort::classify_zones(&surface, &normals);
    let neck_vertex = (0..surface.vertices.len())
        .filter(|&i| {
            zones[i] == body_comfort::Zone::NeckClavicle
                && normals[i].z > 0.75
                && surface.vertices[i].x.abs() < 0.03
        })
        .max_by(|&a, &b| surface.vertices[a].z.total_cmp(&surface.vertices[b].z))
        .expect("mannequin has anterior NeckClavicle vertices");
    let anchor = surface.vertices[neck_vertex];
    let n = normals[neck_vertex].normalize();
    let tangent_x = DVec3::Y.cross(n).normalize_or(DVec3::X);
    let tangent_y = n.cross(tangent_x).normalize();

    // Build a small 2×2 cm cloth strip positioned parallel to the anterior neck surface.
    let mut template = presets::empty();
    let side = 0.02;
    let edit = authoring::apply(
        &template,
        Command::Polygon {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(side, 0.0),
                DVec2::new(side, side),
                DVec2::new(0.0, side),
            ],
            tangents: vec![],
            meshing: fashioncraft::garment::meshing::MeshingSettings {
                target_edge_m: 0.02,
                ..Default::default()
            },
            fabric: template.fabrics[0].id.clone(),
            replace: false,
        },
    )
    .unwrap();
    template = edit.template;
    let garment = edit.garment;
    let v_zero = vec![DVec3::ZERO; garment.mesh.uv.len()];

    // Place the cloth patch on the tangent plane at `anchor` so the convex neck surface has
    // exact closest distance `offset_m` (no chordal sagitta), allowing bisection to land
    // NeckClavicle p95 cleanly in (1.25 kPa, 1.90 kPa) — above 1.05 kPa and below 2.0 kPa.
    let place_strip = |offset_m: f64| -> Vec<DVec3> {
        garment
            .mesh
            .uv
            .iter()
            .map(|uv| {
                let dx = uv.x - side * 0.5;
                let dy = side * 0.5 - uv.y;
                anchor + n * offset_m + tangent_x * dx + tangent_y * dy
            })
            .collect()
    };

    let (mut lo, mut hi) = (0.0005_f64, 0.015_f64);
    let mut chosen = None;
    let mut last_seen = 0.0_f64;
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        let x = place_strip(mid);
        let trims = body_comfort::trim_sites(&template, &garment, &x);
        if let Ok(c) = body_comfort::evaluate_static(&garment, &x, &surface, &contact, &trims, true)
        {
            let neck_p95 = c
                .hotspots
                .iter()
                .filter(|h| h.zone == body_comfort::Zone::NeckClavicle)
                .map(|h| h.p95_pa)
                .fold(0.0_f64, f64::max);
            last_seen = neck_p95;
            if (1250.0..=1900.0).contains(&neck_p95) {
                chosen = Some((x, c));
                break;
            }
            if neck_p95 > 1900.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        } else {
            lo = mid;
        }
    }
    let (x, comfort) = chosen.unwrap_or_else(|| {
        panic!("found NeckClavicle contact pressure in 1.25..1.90 kPa (last={last_seen} Pa, lo={lo}, hi={hi})")
    });
    let worst = comfort.worst().expect("NeckClavicle hotspot present");
    assert_eq!(worst.zone, body_comfort::Zone::NeckClavicle);
    assert!(
        worst.p95_pa > 1050.0 && worst.p95_pa < 2000.0,
        "expected NeckClavicle p95 in (1.05, 2.0) kPa, got {} Pa",
        worst.p95_pa
    );
    assert!(worst.ratio >= body_comfort::SHOW_RATIO);

    let input = agent_check::Input {
        template: &template,
        live: agent_ops::Live {
            garment: &garment,
            x: &x,
            simulated: true,
        },
        v: &v_zero,
        body: Some(&collider),
        pressure: None,
        body_cm: None,
    };
    let report = agent_check::check_with_ogc(&input, &contact);
    let report_direct = agent_check::check_with_comfort(&input, Some(&comfort));
    assert_eq!(report["comfort"], report_direct["comfort"]);
    assert_eq!(report["ok"], json!(false), "{report:#}");
    assert_eq!(report["pressure_measured"], json!(true));

    let problems: Vec<&str> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("Tight (Neck & clavicle):")),
        "expected Neck & clavicle tightness problem below 2.0 kPa; got {problems:?}"
    );

    let reported_peak_p95 = report["comfort"]["peak_p95_kpa"].as_f64().unwrap();
    let expected_peak_p95 = comfort.peak_p95_pa() / 1000.0;
    assert!(
        (reported_peak_p95 - expected_peak_p95).abs() <= 0.01,
        "peak_p95_kpa mismatch: report={reported_peak_p95} vs BodyComfort={expected_peak_p95}"
    );

    let reported_ratio = report["comfort"]["worst_ratio"].as_f64().unwrap();
    assert!(
        (reported_ratio - worst.ratio).abs() <= 0.01,
        "worst_ratio mismatch: report={reported_ratio} vs BodyComfort={}",
        worst.ratio
    );
    assert_eq!(report["comfort"]["worst_zone"], json!("neck_clavicle"));

    let hotspots = report["comfort"]["hotspots"].as_array().unwrap();
    assert_eq!(hotspots.len(), comfort.hotspots.len());
    for (row, h) in hotspots.iter().zip(&comfort.hotspots) {
        assert_eq!(row["zone"], json!(h.zone.id()));
        assert!((row["p95_kpa"].as_f64().unwrap() - h.p95_pa / 1000.0).abs() <= 0.01);
        assert!((row["peak_kpa"].as_f64().unwrap() - h.peak_pa / 1000.0).abs() <= 0.01);
        assert!((row["ratio"].as_f64().unwrap() - h.ratio).abs() <= 0.01);
        assert_eq!(row["cause"], json!(h.cause.label()));
    }

    let brief = agent_check::brief(&report);
    assert_eq!(brief["comfort"]["worst_zone"], json!("neck_clavicle"));
    assert_eq!(
        brief["comfort"]["peak_p95_kpa"],
        report["comfort"]["peak_p95_kpa"]
    );
}

#[test]
fn stateless_cli_transcript_compaction_cuts_verbose_history_over_50_percent() {
    let make_scene_summary = |tag: &str| {
        let pieces: Vec<Value> = (0..6)
            .map(|i| {
                json!({
                    "id": format!("panel_{i}"),
                    "name": format!("Panel {i} ({tag})"),
                    "size_cm": [42.5, 66.0],
                    "centre_3d_cm": [0.0, 118.0, 12.0],
                    "segments": (0..10).map(|s| json!({"id": format!("edge_{s}"), "length_cm": 14.5, "side": "left"})).collect::<Vec<_>>(),
                })
            })
            .collect();
        let seams: Vec<Value> = (0..10)
            .map(|i| json!({"id": format!("seam_{i}"), "a": "front.side", "b": "back.side", "gap_mm": 1.2, "closed": true}))
            .collect();
        json!({"tag": tag, "pieces": pieces, "seams": seams}).to_string()
    };
    let make_piece_detail = |piece: &str, rev: &str| {
        let pts: Vec<Value> = (0..14)
            .map(|i| json!({"index": i, "at_cm": [i as f64 * 3.1, i as f64 * 4.7]}))
            .collect();
        let segs: Vec<Value> = (0..14)
            .map(|i| json!({"id": format!("seg_{i}"), "length_cm": 12.4, "curve": "straight", "seam_allowance_mm": 10.0}))
            .collect();
        json!({"id": piece, "revision": rev, "points": pts, "segments": segs}).to_string()
    };
    let make_more_tools = |batch: usize| {
        let tools: Vec<Value> = (0..22)
            .map(|i| {
                json!({
                    "name": format!("tool_{batch}_{i}"),
                    "description": "Detailed schema documentation for an extended editing tool in FashionCraft.",
                    "parameters": {"type": "object", "properties": {"piece": {"type": "string"}, "value_cm": {"type": "number"}}}
                })
            })
            .collect();
        json!({"tools": tools}).to_string()
    };
    let make_check_details = |rev: &str, ok: bool| {
        let spots: Vec<Value> = (0..8)
            .map(|i| {
                json!({
                    "piece": format!("panel_{i}"),
                    "worst": 14.2,
                    "where": {"piece": format!("panel_{i}"), "area": "top centre", "height_cm": 135.0}
                })
            })
            .collect();
        json!({
            "revision": rev,
            "ok": ok,
            "simulated": true,
            "problems": if ok { json!([]) } else { json!(["Tight (Neck & clavicle): 1.65 kPa"]) },
            "seams": {"total": 10, "open": []},
            "strain_over_limit": spots,
            "comfort": {"peak_p95_kpa": 1.65, "worst_zone": "neck_clavicle", "hotspots": spots},
        })
        .to_string()
    };

    let mut messages = vec![
        json!({"role": "system", "content": "You are FashionCraft's assistant."}),
        json!({"role": "user", "content": "Draft a shirt, inspect the front and back, refine the collar and verify fit."}),
    ];
    fn push_tool(messages: &mut Vec<Value>, id: &str, name: &str, args: Value, result: String) {
        messages.push(json!({
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "id": id,
                "type": "function",
                "function": {"name": name, "arguments": args.to_string()}
            }]
        }));
        messages.push(json!({
            "role": "tool",
            "tool_call_id": id,
            "content": result
        }));
    }

    // Turn 1 verbose exploration.
    push_tool(
        &mut messages,
        "fc_1",
        "scene_summary",
        json!({}),
        make_scene_summary("turn1-old"),
    );
    push_tool(
        &mut messages,
        "fc_2",
        "more_tools",
        json!({}),
        make_more_tools(1),
    );
    push_tool(
        &mut messages,
        "fc_3",
        "piece_detail",
        json!({"piece": "front"}),
        make_piece_detail("front", "front-rev1-old"),
    );
    push_tool(
        &mut messages,
        "fc_4",
        "piece_detail",
        json!({"piece": "back"}),
        make_piece_detail("back", "back-rev1-old"),
    );
    push_tool(
        &mut messages,
        "fc_5",
        "check_garment",
        json!({"details": true}),
        make_check_details("check-rev1-old", false),
    );
    messages.push(json!({"role": "assistant", "content": "Initial draft checked; adjusting front and collar."}));

    // Turn 2 verbose refinement.
    messages
        .push(json!({"role": "user", "content": "Fix the neckline tightness and inspect again."}));
    push_tool(
        &mut messages,
        "fc_6",
        "scene_summary",
        json!({}),
        make_scene_summary("turn2-old"),
    );
    push_tool(
        &mut messages,
        "fc_7",
        "more_tools",
        json!({}),
        make_more_tools(2),
    );
    push_tool(
        &mut messages,
        "fc_8",
        "piece_detail",
        json!({"piece": "front"}),
        make_piece_detail("front", "front-rev2-old"),
    );
    push_tool(
        &mut messages,
        "fc_9",
        "check_garment",
        json!({"details": true}),
        make_check_details("check-rev2-old", false),
    );
    messages.push(json!({"role": "assistant", "content": "Widened neckline and re-simulated."}));

    // Turn 3 latest state.
    messages.push(json!({"role": "user", "content": "Confirm the final measurements and fit."}));
    push_tool(
        &mut messages,
        "fc_10",
        "scene_summary",
        json!({}),
        make_scene_summary("turn3-latest"),
    );
    push_tool(
        &mut messages,
        "fc_11",
        "piece_detail",
        json!({"piece": "front"}),
        make_piece_detail("front", "front-rev3-latest"),
    );
    push_tool(
        &mut messages,
        "fc_12",
        "piece_detail",
        json!({"piece": "back"}),
        make_piece_detail("back", "back-rev3-latest"),
    );
    push_tool(
        &mut messages,
        "fc_13",
        "check_garment",
        json!({"details": true}),
        make_check_details("check-rev3-latest", true),
    );

    let history = json!({"messages": messages});
    let mut uncompacted =
        String::from("SYSTEM\nYou are FashionCraft's assistant.\n\nCONVERSATION\n");
    for m in history["messages"].as_array().unwrap().iter().skip(1) {
        uncompacted.push_str(&assistant::format_transcript_message(m));
    }
    let compacted = assistant::stateless_transcript(&history);

    let savings = 1.0 - (compacted.len() as f64 / uncompacted.len() as f64);
    assert!(
        savings > 0.50,
        "expected > 50% compaction savings, got {:.1}% (uncompacted={} bytes, compacted={} bytes)",
        savings * 100.0,
        uncompacted.len(),
        compacted.len()
    );

    // Newest scene_summary, newest piece_detail per piece, newest check_garment, and user/assistant prose stay intact.
    assert!(compacted.contains("turn3-latest"));
    assert!(compacted.contains("front-rev3-latest"));
    assert!(compacted.contains("back-rev3-latest"));
    assert!(compacted.contains("check-rev3-latest"));
    assert!(compacted.contains("Initial draft checked; adjusting front and collar."));
    assert!(compacted.contains("Fix the neckline tightness and inspect again."));

    // Superseded earlier verbose payloads are replaced by concise digests.
    assert!(!compacted.contains("turn1-old"));
    assert!(!compacted.contains("turn2-old"));
    assert!(!compacted.contains("front-rev1-old"));
    assert!(!compacted.contains("front-rev2-old"));
    assert!(!compacted.contains("back-rev1-old"));
    assert!(!compacted.contains("check-rev1-old"));
    assert!(!compacted.contains("check-rev2-old"));
    // Older duplicate `more_tools({})` is compacted, while the latest lookup stays intact.
    assert!(!compacted.contains("tool_1_0"));
    assert!(compacted.contains("tool_2_0"));
}
