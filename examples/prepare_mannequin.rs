//! Write the bundled mannequin (`assets/makehuman/mannequin.obj`) and its landmarks
//! (`assets/makehuman/measurements.json`) from MakeHuman's CC0 base mesh, in the straight-arm
//! draping A-pose.
//!
//! The extraction is `scripts/prepare-avatar.py`'s: the `body` group's vertices, quads
//! fan-triangulated, scaled to 1.75 m with the feet on y = 0, and every `joint-*` helper group's
//! mean as a landmark. Before scaling, the rest forearms are straightened exactly as every made
//! body's are ([`fashioncraft::avatar_maker::straighten_rest_forearms`]): the upper arms keep the
//! base mesh's abduction, the forearms continue them with a few degrees of elbow flexion, and the
//! palms face the thighs. Deterministic: the same base mesh writes the same bytes.
//!
//! ```text
//! cargo run --locked --no-default-features --example prepare_mannequin
//! ```
use fashioncraft::avatar_maker::{
    BODY_VERTICES, REST_ELBOW_FLEXION_DEG, REST_WRIST_FLEXION_DEG, straighten_rest_forearms,
};
use glam::DVec3;
use std::{collections::BTreeMap, path::Path};

const HEIGHT_M: f64 = 1.75;

fn main() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman");
    let source = std::fs::read(root.join("base.obj")).map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(&source).map_err(|e| e.to_string())?;
    let mut vertices: Vec<DVec3> = Vec::new();
    // Groups in file order, each with its faces (vertex indices).
    let mut groups: Vec<(String, Vec<Vec<usize>>)> = Vec::new();
    let mut group = "default".to_string();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.first() {
            Some(&"v") => {
                let c: Vec<f64> = parts[1..4]
                    .iter()
                    .map(|v| v.parse().map_err(|_| format!("bad vertex {line}")))
                    .collect::<Result<_, _>>()?;
                vertices.push(DVec3::new(c[0], c[1], c[2]));
            }
            Some(&"g") => group = parts[1].to_string(),
            Some(&"f") => {
                let face = parts[1..]
                    .iter()
                    .map(|p| {
                        p.split('/')
                            .next()
                            .and_then(|i| i.parse::<usize>().ok())
                            .map(|i| i - 1)
                            .ok_or_else(|| format!("bad face {line}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                match groups.iter_mut().find(|(g, _)| *g == group) {
                    Some((_, faces)) => faces.push(face),
                    None => groups.push((group.clone(), vec![face])),
                }
            }
            _ => {}
        }
    }
    let body = &groups
        .iter()
        .find(|(g, _)| g == "body")
        .ok_or("base.obj has no body group")?
        .1;
    let mut used: Vec<usize> = body.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    if used.len() != BODY_VERTICES || used.iter().enumerate().any(|(k, i)| k != *i) {
        return Err("The body group is not base.obj's first 13380 vertices".into());
    }
    // Joint landmarks: the mean of each joint helper group's vertices, in file order.
    let joints: Vec<(String, Vec<usize>)> = groups
        .iter()
        .filter(|(g, _)| g.starts_with("joint-"))
        .map(|(g, faces)| {
            let mut ids: Vec<usize> = faces.iter().flatten().copied().collect();
            ids.sort_unstable();
            ids.dedup();
            (g.clone(), ids)
        })
        .collect();
    let mut positions = vertices.clone();
    straighten_rest_forearms(&mut positions, &joints)?;

    let (minimum, maximum) = positions[..BODY_VERTICES].iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let scale = HEIGHT_M / (maximum.y - minimum.y);
    let offset = DVec3::new((minimum.x + maximum.x) / 2., minimum.y, 0.);
    let transform = |p: DVec3| (p - offset) * scale;

    let mut obj = String::from(
        "# MakeHuman CC0 body; normalized to 1.75 metres; helpers removed; straight-arm draping \
         A-pose\no mannequin\n",
    );
    for p in &positions[..BODY_VERTICES] {
        let q = transform(*p);
        obj += &format!("v {:.10} {:.10} {:.10}\n", q.x, q.y, q.z);
    }
    let mut triangles = 0;
    for face in body {
        for k in 1..face.len() - 1 {
            obj += &format!("f {} {} {}\n", face[0] + 1, face[k] + 1, face[k + 1] + 1);
            triangles += 1;
        }
    }
    std::fs::write(root.join("mannequin.obj"), obj).map_err(|e| e.to_string())?;

    let landmarks: Vec<(String, DVec3)> = joints
        .iter()
        .map(|(name, ids)| {
            let sum: DVec3 = ids.iter().map(|i| positions[*i]).sum();
            (name.clone(), transform(sum / ids.len() as f64))
        })
        .collect();
    let number = |x: f64| serde_json::Value::from(x);
    let point = |p: DVec3| serde_json::json!([number(p.x), number(p.y), number(p.z)]);
    let mut json = String::from("{\n");
    let mut field = |key: &str, value: serde_json::Value| {
        let pretty = serde_json::to_string_pretty(&value).expect("JSON");
        json += &format!("  \"{key}\": {},\n", pretty.replace('\n', "\n  "));
    };
    field("height_m", number(HEIGHT_M));
    field("scale", number(scale));
    field("offset_source", serde_json::json!([offset.x, offset.y, 0]));
    field(
        "bounds_m",
        serde_json::json!([point(transform(minimum)), point(transform(maximum))]),
    );
    field("vertices", serde_json::json!(BODY_VERTICES));
    field("triangles", serde_json::json!(triangles));
    field("source_sha256", serde_json::json!(sha256_hex(&source)));
    field(
        "rest_pose",
        serde_json::json!({
            "name": "straight-arm draping A-pose",
            "elbow_flexion_deg": REST_ELBOW_FLEXION_DEG,
            "wrist_flexion_deg": REST_WRIST_FLEXION_DEG,
        }),
    );
    json += "  \"landmarks\": {\n";
    let entries: Vec<String> = landmarks
        .iter()
        .map(|(name, p)| {
            let pretty = serde_json::to_string_pretty(&point(*p)).expect("JSON");
            format!("    \"{name}\": {}", pretty.replace('\n', "\n    "))
        })
        .collect();
    json += &entries.join(",\n");
    json += "\n  }\n}";
    std::fs::write(root.join("measurements.json"), json).map_err(|e| e.to_string())?;

    let by_name: BTreeMap<&str, DVec3> = landmarks.iter().map(|(n, p)| (n.as_str(), *p)).collect();
    for s in ["l", "r"] {
        let at = |n: &str| by_name[format!("joint-{s}-{n}").as_str()];
        let (shoulder, elbow, wrist) = (at("shoulder"), at("elbow"), at("hand"));
        let flexion = (elbow - shoulder).angle_between(wrist - elbow).to_degrees();
        let abduction = (elbow - shoulder).angle_between(-DVec3::Y).to_degrees();
        println!(
            "{s}: abduction {abduction:.1}°, elbow flexion {flexion:.2}°, wrist z − shoulder z \
             {:.4} m",
            wrist.z - shoulder.z
        );
    }
    println!(
        "{} vertices, {triangles} triangles, scale {scale}, bounds {:?} … {:?}",
        BODY_VERTICES,
        transform(minimum),
        transform(maximum)
    );
    Ok(())
}

/// SHA-256 of `data` as lowercase hex (FIPS 180-4), for the source's fingerprint.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in message.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}
