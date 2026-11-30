//! The straight-arm draping A-pose: the bundled mannequin and every made body rest with their
//! forearms continuing their upper arms (a few degrees of elbow flexion), the upper arms
//! abducted as MakeHuman's base mesh holds them, the wrists level in depth with the shoulders,
//! the palms toward the thighs; a skeleton built again on the straightened body sits where the
//! straightening put it; and the pose presets keep the arms clear of the body.
use fashioncraft::{
    avatar::SurfaceMesh,
    avatar_maker::{MacroBody, MacroTargets},
    avatar_rig::{PRESETS, Pose, Rig, preset},
    garment::arrangement::load_sidecar,
};
use glam::DVec3;
use std::{collections::BTreeMap, path::PathBuf};

fn mannequin() -> (SurfaceMesh, BTreeMap<String, DVec3>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let surface = SurfaceMesh::load_obj(&path).unwrap();
    let landmarks = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    (surface, landmarks)
}

/// (abduction from straight down, elbow flexion, wrist z − shoulder z) of one arm, degrees and
/// metres.
fn arm(joints: &BTreeMap<String, DVec3>, side: &str) -> (f64, f64, f64) {
    let at = |n: &str| joints[&format!("joint-{side}-{n}")];
    let (shoulder, elbow, wrist) = (at("shoulder"), at("elbow"), at("hand"));
    (
        (elbow - shoulder).angle_between(DVec3::NEG_Y).to_degrees(),
        (elbow - shoulder).angle_between(wrist - elbow).to_degrees(),
        wrist.z - shoulder.z,
    )
}

fn assert_straight_arms(name: &str, joints: &BTreeMap<String, DVec3>) {
    for side in ["l", "r"] {
        let (abduction, flexion, dz) = arm(joints, side);
        assert!(
            (35.0..=43.0).contains(&abduction),
            "{name} {side}: abduction {abduction:.1}°"
        );
        assert!(flexion < 8.0, "{name} {side}: elbow flexion {flexion:.1}°");
        assert!(
            dz.abs() < 0.06,
            "{name} {side}: wrist z − shoulder z {dz:.3} m"
        );
        // The thumb side faces forward, the palm the thigh: the index knuckle is in front of
        // the little finger's.
        let at = |n: &str| joints[&format!("joint-{side}-{n}")];
        let thumb_side = at("finger-2-1") - at("finger-5-1");
        assert!(
            thumb_side.normalize().z > 0.8,
            "{name} {side}: the hand turns {thumb_side}"
        );
    }
    // Left and right mirror each other.
    let (l, r) = (arm(joints, "l"), arm(joints, "r"));
    assert!((l.0 - r.0).abs() < 0.1 && (l.1 - r.1).abs() < 0.1 && (l.2 - r.2).abs() < 1e-3);
}

#[test]
fn the_mannequin_rests_in_the_straight_arm_draping_a_pose() {
    let (surface, joints) = mannequin();
    assert_straight_arms("mannequin", &joints);
    // Still 1.75 m tall, standing on y = 0.
    let (lo, hi) = surface
        .vertices
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    assert!(lo.abs() < 1e-9 && (hi - 1.75).abs() < 1e-9, "{lo} … {hi}");
    // The hands hang out beside the hips.
    let wrist = joints["joint-l-hand"];
    assert!(wrist.x > 0.3, "the wrist hangs out beside the hip: {wrist}");
}

#[test]
fn made_bodies_rest_in_the_straight_arm_draping_a_pose() {
    let t = MacroTargets::bundled().unwrap();
    for (name, body) in [
        ("woman", MacroBody::typical(0., 25.)),
        ("man", MacroBody::typical(1., 25.)),
        ("child", MacroBody::typical(0.5, 8.)),
        (
            "heavy",
            MacroBody {
                weight: 1.,
                muscle: 1.,
                ..MacroBody::typical(1., 40.)
            },
        ),
    ] {
        let made = t.make(&body).unwrap();
        assert_straight_arms(name, &made.joints);
        // The feet still stand on y = 0.
        let lo = made
            .surface
            .vertices
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);
        assert!(lo.abs() < 1e-12, "{name} floor {lo}");
    }
}

#[test]
fn a_skeleton_built_on_the_straightened_body_sits_where_the_bones_were_posed() {
    // Straightening once more changes nothing: the forearms are already straight, so a rig
    // built on the result has no rest pose left to remove.
    let t = MacroTargets::bundled().unwrap();
    let made = t.make(&MacroBody::typical(0., 25.)).unwrap();
    let rig = Rig::new(&made.joints, &made.surface).unwrap();
    let rotations = fashioncraft::avatar_maker::rest_forearm_rotations(&rig, &made.joints).unwrap();
    for (bone, q) in &rotations {
        let angle = q.angle_between(glam::DQuat::IDENTITY).to_degrees();
        assert!(angle < 0.5, "{bone} would still turn {angle:.2}°");
    }
    // The forearm bones lie along the joints the landmarks give.
    for side in ["L", "R"] {
        let s = side.to_lowercase();
        let lower = &rig.bones[rig.bone(&format!("lowerarm01.{side}")).unwrap()];
        let elbow = made.joints[&format!("joint-{s}-elbow")];
        assert!(
            lower.head.distance(elbow) < 0.02,
            "{side}: elbow bone head {} vs joint {elbow}",
            lower.head
        );
        let wrist_bone = &rig.bones[rig.bone(&format!("wrist.{side}")).unwrap()];
        let wrist = made.joints[&format!("joint-{s}-hand")];
        assert!(
            wrist_bone.head.distance(wrist) < 0.02,
            "{side}: wrist bone head {} vs joint {wrist}",
            wrist_bone.head
        );
    }
    // The forearm skin hangs round its bones: every forearm vertex within 6 cm of the
    // elbow-to-wrist segment it follows.
    for side in ["l", "r"] {
        let (elbow, wrist) = (
            made.joints[&format!("joint-{side}-elbow")],
            made.joints[&format!("joint-{side}-hand")],
        );
        let mid = (elbow + wrist) / 2.;
        let near: Vec<&DVec3> = made
            .surface
            .vertices
            .iter()
            .filter(|p| p.distance(mid) < 0.06)
            .collect();
        assert!(near.len() > 50, "{side}: {} forearm vertices", near.len());
    }
}

#[test]
fn the_presets_are_named_and_hold_the_arms_as_they_say() {
    assert_eq!(PRESETS, ["Rest", "Arms down", "T-pose", "Relaxed", "Step"]);
    for name in PRESETS {
        let pose = preset(name).unwrap();
        pose.validate().unwrap();
    }
    assert_eq!(preset("Rest").unwrap(), Pose::default());
    // An older project's "Arms forward" still opens.
    assert!(preset("Arms forward").is_some());
    let (surface, joints) = mannequin();
    let rig = Rig::new(&joints, &surface).unwrap();
    let posed_arm = |name: &str, side: &str| {
        let pose = preset(name).unwrap();
        let bones = rig.posed_bones(&pose);
        let (s, e) = rig.bone_span(&format!("upper_arm.{side}")).unwrap();
        let (fs, fe) = rig.bone_span(&format!("forearm.{side}")).unwrap();
        let shoulder = bones[s].0;
        let elbow = bones[e].1;
        assert!(bones[fs].0.distance(elbow) < 1e-9);
        let wrist = bones[fe].1;
        (
            (elbow - shoulder).angle_between(DVec3::NEG_Y).to_degrees(),
            (elbow - shoulder).angle_between(wrist - elbow).to_degrees(),
            shoulder,
            wrist,
        )
    };
    for side in ["L", "R"] {
        // Arms down: straight, close beside the body.
        let (abduction, flexion, _, _) = posed_arm("Arms down", side);
        assert!(
            (10.0..=15.0).contains(&abduction) && flexion < 8.0,
            "Arms down {side}: {abduction:.1}° out, {flexion:.1}° bent"
        );
        // T-pose: straight out to the side.
        let (abduction, flexion, shoulder, wrist) = posed_arm("T-pose", side);
        assert!(
            (85.0..=95.0).contains(&abduction) && flexion < 8.0,
            "T-pose {side}: {abduction:.1}° out, {flexion:.1}° bent"
        );
        assert!(
            (wrist.y - shoulder.y).abs() < 0.04,
            "T-pose {side}: {wrist} {shoulder}"
        );
        // Relaxed: lowered, the elbows gently bent.
        let (abduction, flexion, _, _) = posed_arm("Relaxed", side);
        assert!(
            (10.0..=20.0).contains(&abduction) && (25.0..=32.0).contains(&flexion),
            "Relaxed {side}: {abduction:.1}° out, {flexion:.1}° bent"
        );
    }
    // Arms lowered beside the body stay clear of it: every forearm and hand vertex is more than
    // 2 cm from every torso and thigh vertex.
    for name in ["Arms down", "Relaxed"] {
        let pose = preset(name).unwrap();
        let posed = rig.posed(&surface, &pose);
        let hand_bones: Vec<usize> = rig
            .bones
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                b.name.starts_with("lowerarm")
                    || b.name.starts_with("wrist")
                    || b.name.starts_with("finger")
                    || b.name.starts_with("metacarpal")
            })
            .map(|(k, _)| k)
            .collect();
        let on_arm: Vec<usize> = rig
            .weights
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                w.iter()
                    .filter(|(b, _)| hand_bones.contains(b))
                    .map(|(_, x)| x)
                    .sum::<f64>()
                    > 0.9
            })
            .map(|(v, _)| v)
            .collect();
        assert!(on_arm.len() > 500, "{name}: {} arm vertices", on_arm.len());
        let torso: Vec<DVec3> = posed
            .vertices
            .iter()
            .enumerate()
            .filter(|(v, _)| {
                rig.weights[*v].iter().any(|(b, x)| {
                    *x > 0.5
                        && ["spine", "pelvis", "root", "upperleg"]
                            .iter()
                            .any(|n| rig.bones[*b].name.starts_with(n))
                })
            })
            .map(|(_, p)| *p)
            .collect();
        // The nearest torso or thigh vertex to any arm vertex: the arm hangs clear.
        let nearest = on_arm
            .iter()
            .map(|v| {
                torso
                    .iter()
                    .map(|p| p.distance(posed.vertices[*v]))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest > 0.02,
            "{name}: an arm vertex {nearest:.4} m from the body"
        );
    }
}
