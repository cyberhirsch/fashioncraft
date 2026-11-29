use fashioncraft::{
    garment::spec_json_import::{self, ImportOptions, MAX_SPEC_BYTES},
    vbd::{VbdSettings, VbdSolver},
};
use glam::DVec3;
use std::{path::Path, sync::Arc};

#[test]
fn imports_all_curvature_types_winding_flip_right_wrong_ease_and_runs_vbd() {
    // Two facing panels plus a waistband:
    // - `front` has positive XY area (negative UV area -> triggers winding reversal),
    //   a >90° circular arc hem (split into 2 sub-edges, sewn to `back` hem), a legacy
    //   list-quadratic side, a dict-quadratic waist, and a cubic side.
    // - `back` has negative XY area (positive UV area -> unflipped), a straight hem,
    //   and slightly taller side edges (~46 cm vs ~42 cm -> triggers allow_ease).
    // - `waistband` has a matching top edge running in the same 3D direction as
    //   `front` edge 2, sewn with an explicit `"right_wrong"` tag (`reverse_b = false`).
    let spec = r#"{
        "pattern": {
            "panels": {
                "front": {
                    "translation": [0.0, 100.0, 6.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [-20.0, 0.0],
                        [20.0, 0.0],
                        [18.0, 42.0],
                        [-18.0, 42.0]
                    ],
                    "edges": [
                        {
                            "endpoints": [0, 1],
                            "curvature": {"type": "circle", "params": [22.0, 0, 1]}
                        },
                        {
                            "endpoints": [1, 2],
                            "curvature": [0.5, 0.05]
                        },
                        {
                            "endpoints": [2, 3],
                            "curvature": {"type": "quadratic", "params": [[0.5, 0.04]]}
                        },
                        {
                            "endpoints": [3, 0],
                            "curvature": {"type": "cubic", "params": [[0.33, 0.04], [0.66, 0.04]]}
                        }
                    ]
                },
                "back": {
                    "translation": [0.0, 100.0, -6.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [-20.0, 0.0],
                        [-18.0, 46.0],
                        [18.0, 46.0],
                        [20.0, 0.0]
                    ],
                    "edges": [
                        {"endpoints": [0, 1]},
                        {"endpoints": [1, 2]},
                        {"endpoints": [2, 3]},
                        {"endpoints": [3, 0]}
                    ]
                },
                "waistband": {
                    "translation": [0.0, 100.0, 8.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [18.0, 44.0],
                        [-18.0, 44.0],
                        [-18.0, 50.0],
                        [18.0, 50.0]
                    ],
                    "edges": [
                        {"endpoints": [0, 1]},
                        {"endpoints": [1, 2]},
                        {"endpoints": [2, 3]},
                        {"endpoints": [3, 0]}
                    ]
                }
            },
            "stitches": [
                [{"panel": "front", "edge": 1}, {"panel": "back", "edge": 2}],
                [{"panel": "front", "edge": 3}, {"panel": "back", "edge": 0}],
                [{"panel": "front", "edge": 0}, {"panel": "back", "edge": 3}],
                [{"panel": "front", "edge": 2}, {"panel": "waistband", "edge": 0}, "right_wrong"],
                [{"panel": "back", "edge": 2}, {"panel": "front", "edge": 1}]
            ]
        },
        "properties": {"units_in_meter": 100, "curvature_coords": "relative"},
        "parameters": {"ignored": 123}
    }"#;

    let template = spec_json_import::from_str(spec).expect("inline spec should import");
    assert_eq!(template.version, 2);
    assert_eq!(template.panels.len(), 3);
    // Duplicate symmetric stitch (5th entry) must be deduplicated cleanly.
    assert_eq!(template.seams.len(), 4);

    // Circular arc on `front` edge 0 has sweep > PI/2 (chord 40 cm, radius 22 cm -> ~131°),
    // so it must split into 2 cubic sub-edges (`edge_0_p0`, `edge_0_p1`), and its seam
    // must populate `a_tail` with the continuation sub-edge.
    let front = template.panels.iter().find(|p| p.id == "front").unwrap();
    let poly = front.polygon.as_ref().unwrap();
    assert!(poly.edges.iter().any(|e| e == "edge_0_p0"));
    assert!(poly.edges.iter().any(|e| e == "edge_0_p1"));
    assert_eq!(poly.curves.len(), 5);

    let arc_seam = template
        .seams
        .iter()
        .find(|s| s.a.panel == "front" && s.a.edge.as_deref() == Some("edge_0_p0"))
        .expect("split circular arc seam should exist");
    assert_eq!(arc_seam.a_tail.len(), 1);
    assert_eq!(arc_seam.a_tail[0].edge.as_deref(), Some("edge_0_p1"));
    assert!(arc_seam.a.reversed && arc_seam.a_tail[0].reversed);
    assert!(arc_seam.reverse_b);

    // Unequal side seams (~42 cm vs ~46 cm) must have allow_ease enabled.
    assert!(template.seams.iter().any(|s| s.allow_ease));
    // Explicit right_wrong stitch sets reverse_b = false.
    let wb_seam = template
        .seams
        .iter()
        .find(|s| s.a.panel == "front" && s.b.panel == "waistband")
        .expect("waistband seam should exist");
    assert!(!wb_seam.reverse_b);

    let compiled = Arc::new(template.compile().expect("compiled garment should build"));
    let initial_gap = compiled.max_seam_gap(&compiled.initial_state.x);
    assert!(initial_gap > 0.05, "panels start separated: {initial_gap}");

    let mut state = compiled.initial_state.clone();
    let mut solver = VbdSolver::new(compiled.clone(), None, &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        gravity: DVec3::ZERO,
        iterations: 10,
        ..Default::default()
    };
    for step in 0..20 {
        solver
            .step(&mut state, &settings, None)
            .unwrap_or_else(|e| panic!("VBD step {step} failed: {e}"));
    }
    assert!(state.x.iter().all(|p| p.is_finite()));
    assert!(state.v.iter().all(|v| v.is_finite()));
    let final_gap = compiled.max_seam_gap(&state.x);
    assert!(
        final_gap < 0.02,
        "seams should close after 20 VBD steps (initial {initial_gap:.4} m -> final {final_gap:.4} m)"
    );
}

#[test]
fn shifts_pelvis_centered_negative_y_panels_above_floor_clearance() {
    // Pelvis-centered GPG-style panel extending to y = -60 cm with non-sequential
    // closed loop endpoints [0, 3], [3, 2], [2, 1], [1, 0].
    let spec = r#"{
        "panels": {
            "skirt_front": {
                "translation": [0.0, -30.0, 15.0],
                "rotation": [0.0, 0.0, 0.0],
                "vertices": [
                    [-20.0, -30.0],
                    [-20.0, 30.0],
                    [20.0, 30.0],
                    [20.0, -30.0]
                ],
                "edges": [
                    {"endpoints": [0, 3]},
                    {"endpoints": [3, 2]},
                    {"endpoints": [2, 1]},
                    {"endpoints": [1, 0]}
                ]
            },
            "skirt_back": {
                "translation": [0.0, -30.0, -15.0],
                "rotation": [0.0, 0.0, 0.0],
                "vertices": [
                    [-20.0, -30.0],
                    [20.0, -30.0],
                    [20.0, 30.0],
                    [-20.0, 30.0]
                ],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]},
                    {"endpoints": [3, 0]}
                ]
            }
        },
        "stitches": [
            [{"panel": "skirt_front", "edge": 1}, {"panel": "skirt_back", "edge": 1}]
        ]
    }"#;

    let template = spec_json_import::from_str(spec).expect("direct spec should import");
    let compiled = template.compile().unwrap();
    let min_y = compiled
        .initial_state
        .x
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        (min_y - 0.05).abs() < 1e-6,
        "expected uniform floor lift to y = 0.05 m, got {min_y}"
    );

    // Disabling shift_above_floor keeps the original negative world Y.
    let unshifted = spec_json_import::from_slice_with_options(
        spec.as_bytes(),
        &ImportOptions {
            shift_above_floor: false,
            ..Default::default()
        },
    )
    .unwrap();
    let unshifted_min_y = unshifted
        .compile()
        .unwrap()
        .initial_state
        .x
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        (unshifted_min_y - (-0.60)).abs() < 1e-6,
        "expected unshifted min_y = -0.60 m, got {unshifted_min_y}"
    );
}

#[test]
fn rejects_malformed_and_oversized_specifications() {
    // 1. Oversized input (> 8 MiB).
    let oversized = vec![b' '; MAX_SPEC_BYTES + 1];
    let err = spec_json_import::from_slice(&oversized).unwrap_err();
    assert!(err.contains("MiB"), "unexpected oversized error: {err}");

    // 2. Empty panels map.
    let err = spec_json_import::from_str(r#"{"panels": {}, "stitches": []}"#).unwrap_err();
    assert!(err.contains("no panels"), "unexpected empty error: {err}");

    // 3. Stitch referencing missing panel.
    let missing_panel = r#"{
        "panels": {
            "p": {
                "vertices": [[0, 0], [20, 0], [20, 20], [0, 20]],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]},
                    {"endpoints": [3, 0]}
                ]
            }
        },
        "stitches": [[{"panel": "p", "edge": 0}, {"panel": "ghost", "edge": 0}]]
    }"#;
    let err = spec_json_import::from_str(missing_panel).unwrap_err();
    assert!(
        err.contains("unknown panel"),
        "unexpected missing-panel error: {err}"
    );

    // 4. Open edge loop (disconnected chain).
    let open_loop = r#"{
        "panels": {
            "p": {
                "vertices": [[0, 0], [20, 0], [20, 20], [0, 20]],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]}
                ]
            }
        },
        "stitches": []
    }"#;
    let err = spec_json_import::from_str(open_loop).unwrap_err();
    assert!(err.contains("open"), "unexpected open-loop error: {err}");
}

#[test]
fn local_reference_catalog_batch_import_and_compile() {
    let catalog_dir =
        Path::new("/Users/ricochet/Developer/fashioncraft-patrones-referencia/specs-parametricos");
    if !catalog_dir.is_dir() {
        eprintln!(
            "Skipping local reference catalog test: {} not present",
            catalog_dir.display()
        );
        return;
    }

    let mut files: Vec<_> = std::fs::read_dir(catalog_dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            name.ends_with("_specification.json").then_some(path)
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "expected *_specification.json files in {}",
        catalog_dir.display()
    );

    let core_garments = [
        "garmentcode_dress_pencil_specification.json",
        "garmentcode_gen_hoodie_specification.json",
        "garmentcode_gen_cuffed_pants_specification.json",
        "garmentcode_gen_jumpsuit_specification.json",
        "garmentcode_gen_circle_skirt_specification.json",
        "gpg_jacket_hood_specification.json",
        "gpg_skirt_4_panels_specification.json",
    ];

    let mut passed = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let fname = path.file_name().unwrap().to_string_lossy().into_owned();
        match spec_json_import::from_path(path).and_then(|t| t.compile().map(|_| t)) {
            Ok(_) => {
                passed += 1;
            }
            Err(err) => {
                println!("FAIL {fname}: {err}");
                failures.push((fname, err));
            }
        }
    }

    let total = files.len();
    println!("Reference catalog batch result: {passed} / {total} specs imported & compiled");

    for core in core_garments {
        if let Some((_, err)) = failures.iter().find(|(name, _)| name == core) {
            panic!("Core garment '{core}' failed import/compile: {err}");
        }
    }

    let pass_ratio = passed as f64 / total as f64;
    assert!(
        pass_ratio >= 0.90,
        "Catalog pass rate too low: {passed}/{total} ({:.1}%)",
        pass_ratio * 100.0
    );
}
