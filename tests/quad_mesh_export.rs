//! The draped garment remeshed as quads and written to FBX, USD, glTF and OBJ: each file is
//! read back and its faces, vertices and positions checked against the retopologized surface.
use fashioncraft::{
    avatar_animation::Take,
    export_mesh::{self, MeshOptions, Quality, Scene, Surface, quality},
    fbx_import,
    fitting::{FittingProject, FittingScene},
    garment::presets::GarmentKind,
    gltf_export::front_triangles,
    usd_import,
};
use glam::DVec3;
use serde_json::Value;
use std::path::PathBuf;

fn mannequin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj")
}

fn shirt() -> (FittingProject, FittingScene) {
    let project = FittingProject::basic(GarmentKind::Tshirt, 1, mannequin());
    let scene = project.compile().unwrap();
    (project, scene)
}

fn quad_options(size: f64) -> MeshOptions<'static> {
    MeshOptions {
        retopology: Some(size),
        ..Default::default()
    }
}

fn scene<'a>(project: &'a FittingProject, fitted: &'a FittingScene) -> Scene<'a> {
    Scene {
        template: &project.template,
        garment: &fitted.garment,
        state: &fitted.state,
        images: &[],
        avatar: None,
        take: None,
    }
}

/// The numbers between the brackets that follow `key` in a USD text layer, once per mesh.
fn usd_ints(text: &str, key: &str) -> Vec<Vec<usize>> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(key))
        .map(|l| {
            l.trim_matches(|c| c == '[' || c == ']' || c == ' ')
                .split(", ")
                .map(|n| n.parse().unwrap())
                .collect()
        })
        .collect()
}

/// Every `PolygonVertexIndex` array of a binary FBX, uncompressed as this exporter writes it.
fn fbx_polygons(bytes: &[u8]) -> Vec<Vec<i32>> {
    let key = b"PolygonVertexIndex";
    let mut out = vec![];
    let mut at = 0;
    while let Some(found) = bytes[at..].windows(key.len()).position(|w| w == key) {
        let p = at + found + key.len();
        assert_eq!(bytes[p], b'i');
        let count = u32::from_le_bytes(bytes[p + 1..p + 5].try_into().unwrap()) as usize;
        assert_eq!(&bytes[p + 5..p + 9], &[0u8; 4], "not compressed");
        let data = &bytes[p + 13..p + 13 + count * 4];
        out.push(
            data.chunks(4)
                .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
                .collect(),
        );
        at = p;
    }
    out
}

/// The sizes of the polygons of FBX corner indices: a negative one closes its polygon.
fn fbx_face_sizes(corners: &[i32]) -> Vec<usize> {
    let mut sizes = vec![];
    let mut size = 0;
    for c in corners {
        size += 1;
        if *c < 0 {
            sizes.push(size);
            size = 0;
        }
    }
    assert_eq!(size, 0, "the last polygon is closed");
    sizes
}

fn glb_json(bytes: &[u8]) -> Value {
    assert_eq!(&bytes[..4], b"glTF");
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + length]).unwrap()
}

#[test]
fn the_quality_measure_tells_a_regular_grid_from_a_fan() {
    // A 4 × 4 grid of unit squares: all quads, every inside vertex joins four edges, one length.
    let mut x = vec![];
    for j in 0..5 {
        for i in 0..5 {
            x.push(DVec3::new(i as f64, j as f64, 0.));
        }
    }
    let mut faces = vec![];
    for j in 0..4 {
        for i in 0..4 {
            let a = j * 5 + i;
            faces.push(vec![a, a + 1, a + 6, a + 5]);
        }
    }
    let grid = quality(faces.iter(), &x);
    assert_eq!((grid.quads, grid.triangles, grid.vertices), (16, 0, 25));
    assert_eq!(grid.quad_share, 1.);
    assert_eq!((grid.interior_vertices, grid.regular_share), (9, 1.));
    assert!(grid.edge_spread < 1e-12 && (grid.edge_mean - 1.).abs() < 1e-12);
    // A fan of six triangles around one vertex: no quads, its inside vertex joins six edges.
    let mut x = vec![DVec3::ZERO];
    for k in 0..6 {
        let a = k as f64 * std::f64::consts::FRAC_PI_3;
        x.push(DVec3::new(2. * a.cos(), a.sin(), 0.));
    }
    let faces: Vec<Vec<usize>> = (0..6).map(|k| vec![0, 1 + k, 1 + (k + 1) % 6]).collect();
    let fan = quality(faces.iter(), &x);
    assert_eq!((fan.quads, fan.triangles), (0, 6));
    assert_eq!(
        (fan.quad_share, fan.interior_vertices, fan.regular_share),
        (0., 1, 0.)
    );
    assert!(fan.edge_spread > 0.2, "{}", fan.edge_spread);
    assert!(fan.edge_min < fan.edge_mean && fan.edge_mean < fan.edge_max);
    assert_eq!(quality([].iter(), &x), Quality::default());
}

#[test]
fn a_quad_mesh_is_written_to_fbx_usd_gltf_and_obj_and_reads_back() {
    let (project, fitted) = shirt();
    let garment = &fitted.garment;
    let triangles = front_triangles(&project.template, garment);
    let surface = Surface::retopologized(garment, &triangles, 0.02).unwrap();
    let positions = surface.positions(&fitted.state.x);
    let quads = surface
        .pieces
        .iter()
        .flat_map(|p| &p.faces)
        .filter(|f| f.len() == 4)
        .count();
    let faces = surface.face_count();
    let expected = surface.quality(&positions);
    // The measurable criterion: mostly quads, regular inside, edges of about one length.
    assert_eq!((expected.quads, expected.triangles), (quads, faces - quads));
    assert!(expected.quad_share > 0.85, "{expected:?}");
    assert!(expected.regular_share > 0.85, "{expected:?}");
    assert!(expected.edge_spread < 0.35, "{expected:?}");
    // The simulation triangles, for comparison, have no quads and few regular vertices.
    let plain = Surface::plain(garment, &triangles);
    let plain_quality = plain.quality(&plain.positions(&fitted.state.x));
    assert_eq!(plain_quality.quads, 0);
    assert!(plain_quality.regular_share < 0.2, "{plain_quality:?}");

    let dir = tempfile::tempdir().unwrap();
    let export = scene(&project, &fitted);
    let near = |p: DVec3| {
        positions
            .iter()
            .map(|q| q.distance(p))
            .fold(f64::INFINITY, f64::min)
    };

    // USD keeps the quads; read with this crate's own importer too.
    let path = dir.path().join("quads.usda");
    assert_eq!(
        export_mesh::write(&export, &quad_options(0.02), &path).unwrap(),
        expected
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let counts = usd_ints(&text, "int[] faceVertexCounts = ");
    assert_eq!(counts.len(), garment.panels.len());
    let all: Vec<usize> = counts.concat();
    assert_eq!(all.len(), faces);
    assert_eq!(all.iter().filter(|n| **n == 4).count(), quads);
    assert!(all.iter().all(|n| *n == 3 || *n == 4));
    let indices = usd_ints(&text, "int[] faceVertexIndices = ");
    for ((piece, counts), indices) in surface.pieces.iter().zip(&counts).zip(&indices) {
        assert_eq!(indices.len(), counts.iter().sum::<usize>());
        assert!(indices.iter().all(|i| *i < piece.vertices.len()));
    }
    let read = usd_import::usda(&text).unwrap().mesh;
    assert_eq!(read.triangles.len(), surface.triangle_count());
    assert!(read.vertices.iter().all(|p| near(*p) < 1e-4));

    // FBX keeps the quads, in centimetres.
    let path = dir.path().join("quads.fbx");
    assert_eq!(
        export_mesh::write(&export, &quad_options(0.02), &path).unwrap(),
        expected
    );
    let bytes = std::fs::read(&path).unwrap();
    let polygons = fbx_polygons(&bytes);
    assert_eq!(polygons.len(), garment.panels.len());
    let sizes: Vec<usize> = polygons.iter().flat_map(|p| fbx_face_sizes(p)).collect();
    assert_eq!(sizes.len(), faces);
    assert_eq!(sizes.iter().filter(|n| **n == 4).count(), quads);
    let read = fbx_import::fbx(&bytes).unwrap().mesh;
    assert_eq!(read.triangles.len(), surface.triangle_count());
    assert!(read.vertices.iter().all(|p| near(*p) < 1e-4));

    // glTF has no quads: each is two triangles, on the same vertices.
    let path = dir.path().join("quads.glb");
    assert_eq!(
        export_mesh::write(&export, &quad_options(0.02), &path).unwrap(),
        expected
    );
    let json = glb_json(&std::fs::read(&path).unwrap());
    let primitives = json["meshes"][0]["primitives"].as_array().unwrap();
    let count = |accessor: &Value| {
        json["accessors"][accessor.as_u64().unwrap() as usize]["count"]
            .as_u64()
            .unwrap() as usize
    };
    let indexed: usize = primitives.iter().map(|p| count(&p["indices"])).sum();
    assert_eq!(indexed, 3 * surface.triangle_count());
    assert_eq!(surface.triangle_count(), 2 * quads + (faces - quads));
    for attribute in ["POSITION", "NORMAL", "TEXCOORD_0", "TEXCOORD_1"] {
        assert_eq!(
            count(&primitives[0]["attributes"][attribute]),
            surface.points.len()
        );
    }

    // OBJ, through the same writer.
    let path = dir.path().join("quads.obj");
    assert_eq!(
        export_mesh::write(&export, &quad_options(0.02), &path).unwrap(),
        expected
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let corners: Vec<usize> = text
        .lines()
        .filter_map(|l| l.strip_prefix("f "))
        .map(|l| l.split(' ').count())
        .collect();
    assert_eq!(corners.len(), faces);
    assert_eq!(corners.iter().filter(|n| **n == 4).count(), quads);

    // A format this writer does not know, and a quad size out of range, are refused.
    assert!(
        export_mesh::write(&export, &quad_options(0.02), &dir.path().join("quads.stl")).is_err()
    );
    let tiny = quad_options(0.0001);
    assert!(export_mesh::write(&export, &tiny, &dir.path().join("tiny.usda")).is_err());
}

#[test]
fn without_options_the_files_hold_the_simulation_triangles() {
    let (project, fitted) = shirt();
    let garment = &fitted.garment;
    let dir = tempfile::tempdir().unwrap();
    let export = scene(&project, &fitted);
    let path = dir.path().join("plain.usda");
    let found = export_mesh::write(&export, &MeshOptions::default(), &path).unwrap();
    assert_eq!(
        (found.quads, found.triangles),
        (0, garment.mesh.triangles.len())
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let counts: Vec<usize> = usd_ints(&text, "int[] faceVertexCounts = ").concat();
    assert_eq!(counts.len(), garment.mesh.triangles.len());
    assert!(counts.iter().all(|n| *n == 3));
    let path = dir.path().join("plain.fbx");
    export_mesh::write(&export, &MeshOptions::default(), &path).unwrap();
    let sizes: Vec<usize> = fbx_polygons(&std::fs::read(&path).unwrap())
        .iter()
        .flat_map(|p| fbx_face_sizes(p))
        .collect();
    assert_eq!(sizes.len(), garment.mesh.triangles.len());
    assert!(sizes.iter().all(|n| *n == 3));
}

#[test]
fn a_take_moves_the_quad_mesh_in_usd_gltf_and_fbx() {
    let (project, fitted) = shirt();
    let garment = &fitted.garment;
    let triangles = front_triangles(&project.template, garment);
    let surface = Surface::retopologized(garment, &triangles, 0.03).unwrap();
    let frame = |dy: f32| -> Vec<[f32; 3]> {
        fitted
            .state
            .x
            .iter()
            .map(|p| [p.x as f32, p.y as f32 + dy, p.z as f32])
            .collect()
    };
    let take = Take {
        fps: 24.,
        frames: vec![frame(0.), frame(0.1), frame(0.2)],
    };
    let options = quad_options(0.03);
    let mut export = scene(&project, &fitted);
    export.take = Some((&take, None));
    let dir = tempfile::tempdir().unwrap();

    // USD: one time sample per frame, each with the quad mesh's vertices.
    let path = dir.path().join("take.usda");
    export_mesh::write(&export, &options, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let samples: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with("2: ["))
        .collect();
    assert_eq!(samples.len(), garment.panels.len());
    let points: usize = samples.iter().map(|l| l.matches('(').count()).sum();
    assert_eq!(points, surface.points.len());

    // glTF: a morph target per frame after the first, 0.1 m and 0.2 m up.
    let path = dir.path().join("take.glb");
    export_mesh::write(&export, &options, &path).unwrap();
    let json = glb_json(&std::fs::read(&path).unwrap());
    let targets = json["meshes"][0]["primitives"][0]["targets"]
        .as_array()
        .unwrap();
    assert_eq!(targets.len(), 2);
    for (target, rise) in targets.iter().zip([0.1, 0.2]) {
        let accessor = &json["accessors"][target["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(
            accessor["count"].as_u64().unwrap() as usize,
            surface.points.len()
        );
        for bound in ["min", "max"] {
            assert!((accessor[bound][1].as_f64().unwrap() - rise).abs() < 1e-5);
        }
    }

    // FBX: a blend shape per piece and frame after the first, on the quad mesh's vertices.
    let path = dir.path().join("take.fbx");
    export_mesh::write(&export, &options, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let shapes = bytes
        .windows(17)
        .filter(|w| *w == b"BlendShapeChannel")
        .count();
    assert_eq!(shapes, 2 * garment.panels.len());
}

#[test]
fn the_command_line_writes_a_quad_mesh_of_a_template_and_of_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let template =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/templates/curved-panels.json");
    let run = |args: &[&std::ffi::OsStr]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let out = dir.path().join("panels.usda");
    let report = run(&[
        "export-mesh".as_ref(),
        template.as_os_str(),
        out.as_os_str(),
        "--quad-mm".as_ref(),
        "15".as_ref(),
    ]);
    assert_eq!(report["quad_mm"], 15.);
    let quads = report["mesh"]["quads"].as_u64().unwrap() as usize;
    assert!(
        report["mesh"]["quad_share"].as_f64().unwrap() > 0.8,
        "{report}"
    );
    let text = std::fs::read_to_string(&out).unwrap();
    let counts: Vec<usize> = usd_ints(&text, "int[] faceVertexCounts = ").concat();
    assert_eq!(counts.iter().filter(|n| **n == 4).count(), quads);

    // A saved fitting project is written as it is draped, with its avatar when asked.
    let (mut project, fitted) = shirt();
    project.state = Some(fitted.state.clone());
    let saved = dir.path().join("shirt.json");
    project.save(&saved).unwrap();
    let out = dir.path().join("shirt.fbx");
    let report = run(&[
        "export-mesh".as_ref(),
        saved.as_os_str(),
        out.as_os_str(),
        "--project".as_ref(),
        "--avatar".as_ref(),
        "--quad-mm".as_ref(),
        "20".as_ref(),
    ]);
    let polygons = fbx_polygons(&std::fs::read(&out).unwrap());
    // One mesh per piece, and the avatar's.
    assert_eq!(polygons.len(), fitted.garment.panels.len() + 1);
    let sizes: Vec<usize> = polygons[..fitted.garment.panels.len()]
        .iter()
        .flat_map(|p| fbx_face_sizes(p))
        .collect();
    assert_eq!(
        sizes.iter().filter(|n| **n == 4).count(),
        report["mesh"]["quads"].as_u64().unwrap() as usize
    );
    // An unknown extension fails without output.
    let failed = std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
        .args([
            "export-mesh".as_ref(),
            template.as_os_str(),
            dir.path().join("x.stl").as_os_str(),
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
}
