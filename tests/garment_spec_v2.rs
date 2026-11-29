//! GarmentSpec v2: fabrics named by their preset, bodysuits (leotards, one-piece swimsuits)
//! with their leg cuts, and style lines that cut a piece into colour blocks. Everything here
//! runs on the CPU.
use fashioncraft::{
    avatar::{SurfaceMesh, diagnostics::check_vbd_initialization},
    avatar_shape::{BodyMeasurements, measure, reshape},
    garment::{GarmentTemplate, arrangement::load_sidecar, seam::audit},
    garment_spec::{self, Body, GarmentSpec, Kind, LegCut},
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

fn mannequin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj")
}

fn mannequin() -> (SurfaceMesh, BTreeMap<String, DVec3>) {
    let path = mannequin_path();
    let joints = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    (SurfaceMesh::load_obj(&path).unwrap(), joints)
}

/// The mannequin reshaped to a 1.61 m woman's proportions, as the library's first avatar.
fn petite() -> (SurfaceMesh, BTreeMap<String, DVec3>) {
    let (surface, joints) = mannequin();
    let now = measure(&surface, &joints).unwrap();
    reshape(
        &surface,
        &joints,
        &BodyMeasurements {
            height_m: 1.61,
            bust_m: now.bust_m - 0.02,
            waist_m: now.waist_m - 0.03,
            hip_m: now.hip_m,
            arm_m: now.arm_m - 0.05,
            inseam_m: now.inseam_m * 1.61 / 1.75,
        },
    )
    .unwrap()
}

fn spec(v: Value) -> GarmentSpec {
    serde_json::from_value(v).unwrap()
}

fn build(v: Value, avatar: &(SurfaceMesh, BTreeMap<String, DVec3>)) -> garment_spec::Compiled {
    let body = Body::measure(&avatar.0, &avatar.1).unwrap();
    garment_spec::compile(&spec(v), &body, Some(&avatar.0.vertices)).unwrap()
}

fn compile_error(v: Value) -> String {
    let (surface, joints) = mannequin();
    let body = Body::measure(&surface, &joints).unwrap();
    garment_spec::compile(&spec(v), &body, None)
        .err()
        .unwrap_or_default()
}

fn panel<'a>(t: &'a GarmentTemplate, id: &str) -> &'a fashioncraft::garment::template::Panel {
    t.panels
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no piece {id}"))
}

/// Start and end of a piece's named segment, in its material coordinates.
fn ends(t: &GarmentTemplate, piece: &str, edge: &str) -> (DVec2, DVec2) {
    let poly = panel(t, piece).polygon.as_ref().unwrap();
    let i = poly.edges.iter().position(|e| e == edge).unwrap();
    let pts = poly.edge_points(i).unwrap();
    (pts[0], pts[pts.len() - 1])
}

/// The template compiles, its sewing audit is clean, it starts clear of the avatar, and a few
/// CPU VBD steps keep every vertex finite while the seams start closing.
fn starts_and_steps(t: &GarmentTemplate, surface: &SurfaceMesh, steps: usize) {
    let report = audit::report(t).unwrap();
    assert!(
        report.valid,
        "{}",
        serde_json::to_string(&report.seams).unwrap()
    );
    let garment = Arc::new(t.compile().unwrap());
    let mut state = garment.initial_state.clone();
    check_vbd_initialization(garment.clone(), surface, &state).unwrap();
    let gap = |x: &[DVec3]| {
        garment
            .seams
            .iter()
            .map(|s| s.max_gap(x))
            .fold(0., f64::max)
    };
    let before = gap(&state.x);
    let mut solver = VbdSolver::new(garment.clone(), Some(surface), &state).unwrap();
    let settings = VbdSettings {
        dt: 1. / 120.,
        iterations: 12,
        friction: 0.3,
        ..Default::default()
    };
    for _ in 0..steps {
        solver.step(&mut state, &settings, None).unwrap();
    }
    assert!(state.x.iter().chain(&state.v).all(|p| p.is_finite()));
    assert!(gap(&state.x) < before, "{} -> {}", before, gap(&state.x));
}

#[test]
fn the_fabric_is_named_by_its_preset_everywhere() {
    let avatar = mannequin();
    for (fabric, id) in [
        (Some("stretch"), "stretch"),
        (Some("silk"), "silk"),
        (Some("satin"), "silk"),
        (Some("Lycra"), "stretch"),
        (None, "cotton"),
    ] {
        let mut v = json!({"color_rgb": [10, 20, 30]});
        if let Some(f) = fabric {
            v["fabric"] = json!(f);
        }
        let built = build(v, &avatar);
        let t = &built.template;
        assert_eq!(t.fabrics.len(), 1);
        assert_eq!(t.fabrics[0].id, id, "{fabric:?}");
        assert!(t.panels.iter().all(|p| p.fabric == id), "{fabric:?}");
        assert_eq!(
            t.fabric_appearance.keys().collect::<Vec<_>>(),
            vec![id],
            "{fabric:?}"
        );
        assert!(
            built.summary.contains(&format!("id {id}")),
            "{}",
            built.summary
        );
    }
}

#[test]
fn leotard_swimsuit_and_one_piece_are_bodysuits() {
    for word in ["bodysuit", "leotard", "swimsuit", "one_piece"] {
        assert_eq!(spec(json!({"kind": word})).kind, Kind::Bodysuit, "{word}");
    }
    for (word, cut) in [
        ("low", LegCut::Low),
        ("classic", LegCut::Classic),
        ("high", LegCut::High),
    ] {
        assert_eq!(spec(json!({"leg_cut": word})).leg_cut, Some(cut));
    }
    // Written back under its own name, and leg_cut and style_cuts left out when unset.
    let back = serde_json::to_value(spec(json!({"kind": "leotard"}))).unwrap();
    assert_eq!(back["kind"], "bodysuit");
    assert!(back.get("leg_cut").is_none() && back.get("style_cuts").is_none());
    assert!(serde_json::from_value::<GarmentSpec>(json!({"leg_cut": "thong"})).is_err());
}

#[test]
fn a_bodysuit_is_a_stretch_knit_cut_to_the_crotch() {
    let avatar = mannequin();
    let body = Body::measure(&avatar.0, &avatar.1).unwrap();
    let built = build(json!({"kind": "leotard"}), &avatar);
    let t = &built.template;
    assert_eq!(t.fabrics[0].id, "stretch");
    let ids: Vec<&str> = t.panels.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["bodice-front", "bodice-back"]);
    // No darts on a stretch knit: shoulders, sides, hips and the crotch.
    let seams: Vec<&str> = t.seams.iter().map(|s| s.id.as_str()).collect();
    assert!(!seams.iter().any(|s| s.contains("dart")), "{seams:?}");
    let crotch = t.seams.iter().find(|s| s.id == "crotch").unwrap();
    let shoulder = t.seams.iter().find(|s| s.id == "shoulder-right").unwrap();
    let side = t.seams.iter().find(|s| s.id == "side-right").unwrap();
    assert_eq!(crotch.stiffness, shoulder.stiffness);
    assert!(crotch.stiffness > side.stiffness);
    for piece in ["bodice-front", "bodice-back"] {
        let (a, b) = ends(t, piece, "crotch");
        assert!((a.distance(b) - 0.065).abs() < 0.005, "{piece}: {a} {b}");
        // Each leg opening ends where the crotch begins, the hip seam where it starts.
        assert!(ends(t, piece, "leg-right").1.distance(a) < 1e-9);
        assert!(ends(t, piece, "leg-left").0.distance(b) < 1e-9);
        assert!(
            ends(t, piece, "hip-right")
                .1
                .distance(ends(t, piece, "leg-right").0)
                < 1e-9
        );
    }
    // Negative ease: across the hip, front and back together are smaller than the body.
    // (The pieces are symmetric: the leg opening starts a quarter of the girth from the
    // centre line, which runs through the crotch's middle.)
    let (outer, _) = ends(t, "bodice-front", "leg-right");
    let (c0, c1) = ends(t, "bodice-front", "crotch");
    let quarter = outer.x - (c0.x + c1.x) / 2.;
    assert!(4. * quarter < body.hip, "{quarter} {}", body.hip);
    assert!(4. * quarter > 0.9 * body.hip, "{quarter} {}", body.hip);
    // The crotch sits below where the legs part, by what reaches under the body.
    let poly = panel(t, "bodice-front").polygon.as_ref().unwrap();
    let top = poly
        .points
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let crotch_down = ends(t, "bodice-front", "crotch").0.y - top;
    assert!(
        crotch_down > body.shoulder_y - body.crotch_y,
        "{crotch_down}"
    );
    assert!(built.summary.contains("bodysuit"), "{}", built.summary);
}

#[test]
fn leg_cuts_rise_from_low_to_classic_to_high() {
    let avatar = mannequin();
    let outer_y = |cut: &str| {
        let t = build(json!({"kind": "bodysuit", "leg_cut": cut}), &avatar).template;
        let (outer, crotch) = ends(&t, "bodice-front", "leg-right");
        crotch.y - outer.y
    };
    let (low, classic, high) = (outer_y("low"), outer_y("classic"), outer_y("high"));
    assert!(
        low + 0.02 < classic && classic + 0.04 < high,
        "{low} {classic} {high}"
    );
}

#[test]
fn a_bodysuit_starts_clear_of_the_mannequin_and_of_a_petite_body() {
    for avatar in [mannequin(), petite()] {
        for v in [
            json!({"kind": "bodysuit"}),
            json!({"kind": "leotard", "leg_cut": "high", "neckline": "scoop", "straps": "wide_straps"}),
            json!({"kind": "swimsuit", "leg_cut": "low", "neckline": "v", "straps": "halter", "fabric": "jersey"}),
            json!({"kind": "bodysuit", "straps": "long_sleeves", "neckline": "round"}),
        ] {
            let built = build(v.clone(), &avatar);
            let t = &built.template;
            let garment = Arc::new(t.compile().unwrap());
            check_vbd_initialization(garment.clone(), &avatar.0, &garment.initial_state)
                .unwrap_or_else(|e| panic!("{v}: {e}"));
            assert!(audit::report(t).unwrap().valid, "{v}");
        }
    }
}

#[test]
fn a_bodysuit_drapes_a_few_steps_on_the_cpu() {
    let avatar = mannequin();
    let t = build(json!({"kind": "leotard", "leg_cut": "high"}), &avatar).template;
    starts_and_steps(&t, &avatar.0, 6);
}

/// A navy gymnastics leotard with white panels from each shoulder down to the side seam, front
/// and back.
fn colorblock() -> Value {
    json!({
        "kind": "leotard",
        "neckline": "scoop",
        "leg_cut": "high",
        "color_rgb": [20, 32, 72],
        "style_cuts": [{
            "on": "both",
            "from_edge": "shoulder", "from_t": 0.5,
            "to_edge": "side", "to_t": 0.7,
            "color_rgb": [245, 245, 245]
        }]
    })
}

#[test]
fn style_cuts_make_a_colour_blocked_leotard() {
    let avatar = mannequin();
    let built = build(colorblock(), &avatar);
    let t = &built.template;
    let ids: Vec<&str> = t.panels.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "bodice-front",
            "bodice-front-style-1-right",
            "bodice-front-style-1-left",
            "bodice-back",
            "bodice-back-style-1-right",
            "bodice-back-style-1-left",
        ]
    );
    // The white panels are cut from a contrast fabric of their own; the rest stays navy.
    let fabrics: Vec<&str> = t.fabrics.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(fabrics, ["stretch", "contrast-1"]);
    for p in &t.panels {
        let want = if p.id.contains("style") {
            "contrast-1"
        } else {
            "stretch"
        };
        assert_eq!(p.fabric, want, "{}", p.id);
    }
    assert_eq!(t.fabric_appearance["stretch"].color_srgb, [20, 32, 72]);
    assert_eq!(
        t.fabric_appearance["contrast-1"].color_srgb,
        [245, 245, 245]
    );
    assert_eq!(
        t.fabrics[1].properties.density,
        t.fabrics[0].properties.density
    );
    // Each panel is mirrored: the left one is the right one's image.
    for side in ["front", "back"] {
        let area = |id: &str| {
            let poly = panel(t, id).polygon.as_ref().unwrap();
            let n = poly.points.len();
            (0..n)
                .map(|k| poly.points[k].perp_dot(poly.points[(k + 1) % n]))
                .sum::<f64>()
                .abs()
                / 2.
        };
        let right = area(&format!("bodice-{side}-style-1-right"));
        let left = area(&format!("bodice-{side}-style-1-left"));
        assert!((right - left).abs() < 1e-3 * right, "{right} {left}");
        assert!(right < 0.4 * area(&format!("bodice-{side}")), "{side}");
    }
    // The shoulder and side seams now sew both parts of each cut edge, one after the other.
    for edge in ["shoulder-right", "side-right", "shoulder-left", "side-left"] {
        let seam = t.seams.iter().find(|s| s.id == edge).unwrap();
        let a: Vec<&str> = seam.side(false).map(|r| r.panel.as_str()).collect();
        let b: Vec<&str> = seam.side(true).map(|r| r.panel.as_str()).collect();
        assert_eq!(a.len(), 2, "{edge}: {a:?}");
        assert_eq!(b.len(), 2, "{edge}: {b:?}");
        assert!(a.iter().any(|p| p.contains("style")), "{edge}: {a:?}");
    }
    // And each line is sewn panel to piece.
    for id in [
        "bodice-front-style-1-right",
        "bodice-front-style-1-left",
        "bodice-back-style-1-right",
        "bodice-back-style-1-left",
    ] {
        let seam = t.seams.iter().find(|s| s.id == id).unwrap();
        assert!(seam.reverse_b && seam.b.panel == id);
    }
    assert!(built.summary.contains("style line 1"), "{}", built.summary);
    starts_and_steps(t, &avatar.0, 6);
}

#[test]
fn a_style_cut_can_be_one_sided_and_on_a_dress() {
    let avatar = mannequin();
    let t = build(
        json!({
            "style_cuts": [{
                "from_edge": "neck", "from_t": 0.5, "to_edge": "armhole", "to_t": 0.6,
                "symmetric": false, "fabric": "satin"
            }]
        }),
        &avatar,
    )
    .template;
    assert!(
        t.panels
            .iter()
            .any(|p| p.id == "bodice-front-style-1-right")
    );
    assert!(!t.panels.iter().any(|p| p.id.ends_with("style-1-left")));
    let contrast = t.fabrics.iter().find(|f| f.id == "contrast-1").unwrap();
    assert!(contrast.name.contains("silk") || contrast.name.contains("Silk"));
    assert!(audit::report(&t).unwrap().valid);
}

#[test]
fn bad_style_cuts_say_what_is_wrong() {
    let cut = |c: Value| json!({"kind": "leotard", "style_cuts": [c]});
    for (v, says) in [
        (
            cut(json!({"from_edge": "collar", "to_edge": "side"})),
            "Its edges:",
        ),
        (
            cut(json!({"from_edge": "side", "to_edge": "side"})),
            "two different edges",
        ),
        (
            cut(json!({"from_edge": "shoulder", "from_t": 1.5, "to_edge": "side"})),
            "from_t",
        ),
        (cut(json!({"to_edge": "side"})), "needs from_edge"),
        (
            cut(json!({"from_edge": "shoulder", "to_edge": "side", "curve_cm": 80})),
            "curve_cm",
        ),
        (
            cut(json!({"from_edge": "shoulder", "to_edge": "side", "fabric": "velvet"})),
            "Unknown fabric",
        ),
        // Bowed toward a panel that narrows to a point, the line leaves it a sliver.
        (
            {
                let mut v = colorblock();
                v["style_cuts"][0]["curve_cm"] = json!(2);
                v
            },
            "sliver",
        ),
        // Across the piece and out past the other side: it crosses the outline.
        (
            cut(
                json!({"from_edge": "armhole", "from_t": 0.2, "to_edge": "leg", "to_t": 0.9, "curve_cm": -19}),
            ),
            "style_cuts[0]",
        ),
        (
            json!({"kind": "skirt", "style_cuts": [{"from_edge": "shoulder", "to_edge": "hem"}]}),
            "no front piece",
        ),
        // A dress's front has a bust dart cut into its side seam: a line down to the side
        // below it crosses the dart.
        (
            json!({"style_cuts": [{"from_edge": "neck", "from_t": 0.5, "to_edge": "side", "to_t": 0.4}]}),
            "crosses",
        ),
    ] {
        let e = compile_error(v.clone());
        assert!(e.contains(says), "{v}: {e}");
    }
    // An unknown field in a cut is named.
    let e = serde_json::from_value::<GarmentSpec>(
        json!({"style_cuts": [{"from_edge": "neck", "to_edge": "side", "colour": [1, 2, 3]}]}),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("colour"), "{e}");
}
