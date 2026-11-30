//! Full-length sleeves in the straight-arm draping A-pose: long sleeves (set-in on dresses,
//! tops, jumpsuits and jackets, raglan on hoodies and bombers, with or without ribbed cuffs)
//! run past the elbow down the straight arm to just above the wrist, narrow round the wrist,
//! and start with no cloth inside the 1.75 m mannequin or the 1.61 m avatar.
use fashioncraft::{
    avatar::{MeshCollider, SurfaceMesh, diagnostics::check_vbd_initialization},
    avatar_shape::{BodyMeasurements, measure, reshape},
    garment::arrangement::load_sidecar,
    garment_spec::{self, Body, GarmentSpec, WRIST_GAP},
};
use glam::DVec3;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

type Avatar = (SurfaceMesh, BTreeMap<String, DVec3>);

fn mannequin() -> Avatar {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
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
fn petite() -> Avatar {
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

/// Long-sleeved specs of every kind that has sleeves.
fn sleeved() -> Vec<(&'static str, Value)> {
    vec![
        (
            "top",
            json!({"kind": "top", "straps": "long_sleeves", "fabric": "jersey"}),
        ),
        (
            "dress",
            json!({"silhouette": "fit_and_flare", "length": "ankle", "neckline": "v",
                   "straps": "long_sleeves", "fabric": "wool"}),
        ),
        (
            "jumpsuit",
            json!({"kind": "jumpsuit", "straps": "long_sleeves", "front_opening": "zip",
                   "fabric": "denim"}),
        ),
        ("bomber", json!({"kind": "bomber", "fabric": "leather"})),
        (
            "hoodie-raglan",
            json!({"kind": "hoodie", "sleeve_style": "raglan"}),
        ),
        ("hoodie", json!({"kind": "hoodie"})),
        ("coat", json!({"kind": "coat"})),
        ("blazer", json!({"kind": "blazer"})),
        (
            "bomber-raglan",
            json!({"kind": "bomber", "sleeve_style": "raglan", "collar": "stand"}),
        ),
    ]
}

#[test]
fn long_sleeves_reach_the_wrist_and_start_clear_of_both_avatars() {
    for (name, avatar) in [("mannequin", mannequin()), ("petite", petite())] {
        let body = Body::measure(&avatar.0, &avatar.1).unwrap();
        let collider = MeshCollider::new(Arc::new(avatar.0.clone()), 1.).unwrap();
        for (id, v) in sleeved() {
            let spec: GarmentSpec = serde_json::from_value(v.clone()).unwrap();
            let built = garment_spec::compile(&spec, &body, Some(&avatar.0.vertices))
                .unwrap_or_else(|e| panic!("{id} on the {name}: {e}"));
            assert!(
                built.notes.iter().all(|n| !n.contains("elbow")),
                "{id} on the {name}: {:?}",
                built.notes
            );
            let garment = Arc::new(built.template.compile().unwrap());
            let x = &garment.initial_state.x;
            // No cloth starts inside the body, and the solver accepts the start.
            let inside = x
                .iter()
                .filter(|p| collider.signed_distance(**p) < 0.)
                .count();
            assert_eq!(inside, 0, "{id} on the {name}: {inside} vertices inside");
            check_vbd_initialization(garment.clone(), &avatar.0, &garment.initial_state)
                .unwrap_or_else(|e| panic!("{id} on the {name}: {e}"));
            for (k, side) in [(0, "right"), (1, "left")] {
                // Each sleeve (and its cuff) reaches past the elbow to just above the wrist,
                // measured down the arm's straight line.
                let [shoulder, elbow] = body.arms[k];
                let wrist = body.wrists[k];
                let along = (wrist - shoulder).normalize();
                let reach = garment
                    .panels
                    .iter()
                    .filter(|p| p.id == format!("sleeve-{side}") || p.id == format!("cuff-{side}"))
                    .flat_map(|p| p.vertices.clone())
                    .map(|i| (x[i] - shoulder).dot(along))
                    .fold(f64::NEG_INFINITY, f64::max);
                let to_wrist = wrist.distance(shoulder);
                let to_elbow = (elbow - shoulder).dot(along);
                assert!(
                    reach > to_elbow + 0.12,
                    "{id} on the {name}: sleeve-{side} reaches {reach:.3} m, the elbow is at \
                     {to_elbow:.3}"
                );
                assert!(
                    reach > to_wrist - WRIST_GAP - 0.025 && reach < to_wrist - 0.005,
                    "{id} on the {name}: sleeve-{side} reaches {reach:.3} m, the wrist is at \
                     {to_wrist:.3}"
                );
            }
        }
    }
}

#[test]
fn a_long_sleeve_narrows_to_the_wrist() {
    let avatar = mannequin();
    let body = Body::measure(&avatar.0, &avatar.1).unwrap();
    // The wrist is measured round the forearm just above it, and lies on the arm's line.
    assert!(
        (0.13..0.20).contains(&body.wrist_girth),
        "wrist {}",
        body.wrist_girth
    );
    for k in 0..2 {
        let [shoulder, elbow] = body.arms[k];
        let off = (body.wrists[k] - shoulder)
            .reject_from((elbow - shoulder).normalize())
            .length();
        assert!(
            off < 0.03,
            "the wrist is {off:.3} m off the upper arm's line"
        );
    }
    let spec: GarmentSpec =
        serde_json::from_value(json!({"kind": "top", "straps": "long_sleeves"})).unwrap();
    let t = garment_spec::compile(&spec, &body, Some(&avatar.0.vertices))
        .unwrap()
        .template;
    let sleeve = t.panels.iter().find(|p| p.id == "sleeve-right").unwrap();
    let outline = sleeve.polygon.as_ref().unwrap();
    let hem = outline.edges.iter().position(|e| e == "hem").unwrap();
    let (a, b) = (
        outline.points[hem],
        outline.points[(hem + 1) % outline.points.len()],
    );
    let width = outline.points.iter().map(|p| p.x).fold(0., f64::max)
        - outline
            .points
            .iter()
            .map(|p| p.x)
            .fold(f64::INFINITY, f64::min);
    let round = a.distance(b);
    // Round the wrist with ease, narrower than the sleeve at the underarm.
    assert!(
        round >= body.wrist_girth + 0.05 && round < 0.85 * width + 1e-9 && round < 0.30,
        "hem {round:.3} m, wrist {:.3}, width {width:.3}",
        body.wrist_girth
    );
    // The tube narrows toward the wrist, about the same axis.
    let wrap = t.panel_wraps["sleeve-right"];
    assert!(wrap.taper_per_m.is_some_and(|k| k > 0.), "{wrap:?}");
}
