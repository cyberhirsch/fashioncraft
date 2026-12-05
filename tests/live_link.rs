//! Live Link: frames of the drape published to a folder and to a local port, read back by a
//! receiver written here (a plain TCP client), by the repository's USD reader and from the
//! command line.
use fashioncraft::{
    fitting::{FittingProject, FittingScene},
    garment::presets::GarmentKind,
    live_link::{
        self, DEFAULT_PORT, Frame, LinkConfig, LiveLink, Manifest, PROTOCOL, Pacer, Reason,
        VERSION, fnv1a64, read_frame,
    },
    usd_export::UsdScene,
};
use glam::DVec3;
use std::{
    io::{BufRead, BufReader, Read},
    net::TcpStream,
    path::PathBuf,
    time::{Duration, Instant},
};

fn mannequin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj")
}

fn shirt() -> (FittingProject, FittingScene) {
    let project = FittingProject::basic(GarmentKind::Tshirt, 1, mannequin());
    let scene = project.compile().unwrap();
    (project, scene)
}

fn frame_of(project: &FittingProject, fitted: &FittingScene, reason: Reason) -> Frame {
    live_link::frame(
        &UsdScene {
            template: &project.template,
            garment: &fitted.garment,
            state: &fitted.state,
            images: &[],
            avatar: None,
            take: None,
        },
        reason,
    )
    .unwrap()
}

/// Every `point3f[] points` array of a layer, in order.
fn usd_points(text: &str) -> Vec<Vec<DVec3>> {
    let key = "point3f[] points = [";
    let mut out = vec![];
    let mut rest = text;
    while let Some(at) = rest.find(key) {
        let body = &rest[at + key.len()..];
        let end = body.find(']').unwrap();
        let numbers: Vec<f64> = body[..end]
            .split(|c: char| c == '(' || c == ')' || c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().unwrap())
            .collect();
        out.push(
            numbers
                .chunks(3)
                .map(|c| DVec3::new(c[0], c[1], c[2]))
                .collect(),
        );
        rest = &body[end..];
    }
    out
}

fn connect(port: u16) -> BufReader<TcpStream> {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    BufReader::new(stream)
}

#[test]
fn a_receiver_on_the_port_gets_each_frame_the_folder_holds() {
    let (project, mut fitted) = shirt();
    let dir = tempfile::tempdir().unwrap();
    let mut link = LiveLink::start(LinkConfig {
        folder: dir.path().join("link"),
        name: "garment".into(),
        port: Some(0),
    })
    .unwrap();
    let port = link.status().port.unwrap();
    assert_ne!(port, 0);

    // A receiver that is there before the first frame.
    let mut receiver = connect(port);
    let first = link
        .publish(&frame_of(&project, &fitted, Reason::Start))
        .unwrap();
    let (manifest, layer) = read_frame(&mut receiver).unwrap();
    assert_eq!(manifest, first);
    assert_eq!(manifest.protocol, PROTOCOL);
    assert_eq!(manifest.version, VERSION);
    assert_eq!(manifest.sequence, 1);
    assert_eq!(manifest.reason, Reason::Start);
    assert_eq!(manifest.layer, "garment.usda");
    assert_eq!(manifest.bytes, layer.len());
    assert_eq!(manifest.fnv1a64, format!("{:016x}", fnv1a64(&layer)));
    assert_eq!(manifest.pieces, fitted.garment.panels.len());
    assert_eq!(manifest.points, fitted.state.x.len());
    assert_eq!(
        (manifest.meters_per_unit, manifest.up_axis.as_str()),
        (1., "Y")
    );

    // What the receiver got is the layer in the folder, byte for byte, and the manifest file
    // names it.
    let on_disk = std::fs::read(link.layer_path()).unwrap();
    assert_eq!(on_disk, layer);
    let named: Manifest =
        serde_json::from_slice(&std::fs::read(link.manifest_path()).unwrap()).unwrap();
    assert_eq!(named, manifest);
    let text = String::from_utf8(layer).unwrap();
    assert!(text.starts_with("#usda 1.0"), "{}", &text[..40]);
    assert!(text.contains("upAxis = \"Y\"") && text.contains("metersPerUnit = 1"));

    // The layer's points are the drape: every garment vertex, piece by piece.
    let points: Vec<DVec3> = usd_points(&text).concat();
    assert_eq!(points.len(), fitted.state.x.len());
    let worst = points
        .iter()
        .zip(&fitted.state.x)
        .map(|(a, b)| (*a - *b).length())
        .fold(0., f64::max);
    assert!(worst < 3e-5, "{worst}");

    // The drape moves: the next frame carries the new positions and the next number.
    let shift = DVec3::new(0.01, 0.02, -0.03);
    for p in &mut fitted.state.x {
        *p += shift;
    }
    fitted.state.time += 0.25;
    let second = link
        .publish(&frame_of(&project, &fitted, Reason::Simulation))
        .unwrap();
    let (manifest, layer) = read_frame(&mut receiver).unwrap();
    assert_eq!(manifest, second);
    assert_eq!(
        (manifest.sequence, manifest.reason),
        (2, Reason::Simulation)
    );
    assert_eq!(manifest.time, fitted.state.time);
    let moved: Vec<DVec3> = usd_points(std::str::from_utf8(&layer).unwrap()).concat();
    let worst = moved
        .iter()
        .zip(&points)
        .map(|(a, b)| (*a - *b - shift).length())
        .fold(0., f64::max);
    assert!(worst < 3e-5, "{worst}");
    assert_eq!(std::fs::read(link.layer_path()).unwrap(), layer);

    // A receiver that connects late is sent the latest frame at once, not the ones it missed.
    let mut late = connect(port);
    let (manifest, late_layer) = read_frame(&mut late).unwrap();
    assert_eq!(manifest.sequence, 2);
    assert_eq!(late_layer, layer);

    // Both are counted while they are connected.
    let deadline = Instant::now() + Duration::from_secs(5);
    while link.status().receivers != 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = link.status();
    assert_eq!((status.receivers, status.sequence), (2, 2));
    assert_eq!(status.last_bytes, layer.len());
    assert_eq!(status.last_error, None);

    // Turned off, the port closes and the last layer stays in the folder.
    let layer_path = link.layer_path();
    drop(link);
    let mut rest = vec![];
    assert_eq!(receiver.read_to_end(&mut rest).unwrap_or(0), 0);
    assert!(read_frame(&mut late).is_err());
    assert_eq!(std::fs::read(layer_path).unwrap(), layer);
}

#[test]
fn a_reader_of_the_folder_never_sees_half_a_layer() {
    let (project, mut fitted) = shirt();
    let dir = tempfile::tempdir().unwrap();
    let mut link = LiveLink::start(LinkConfig {
        folder: dir.path().to_path_buf(),
        name: "shirt".into(),
        port: None,
    })
    .unwrap();
    assert_eq!(link.status().port, None);
    link.publish(&frame_of(&project, &fitted, Reason::Start))
        .unwrap();
    let layer = link.layer_path();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let (layer, stop) = (layer.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut seen = 0usize;
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                // A read can fail while the file is being replaced; what is read is whole.
                if let Ok(text) = std::fs::read_to_string(&layer) {
                    assert!(text.starts_with("#usda 1.0"));
                    assert!(text.trim_end().ends_with('}'), "a cut layer");
                    seen += 1;
                }
            }
            seen
        })
    };
    for k in 0..40 {
        for p in &mut fitted.state.x {
            p.y += 0.001;
        }
        fitted.state.time = k as f64;
        link.publish(&frame_of(&project, &fitted, Reason::Simulation))
            .unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Release);
    assert!(reader.join().unwrap() > 0);
    assert_eq!(link.status().sequence, 41);
    // No temporary file is left behind.
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    assert!(
        names.contains(&"shirt.usda".to_string()) && names.contains(&"shirt.link.json".to_string())
    );
}

#[test]
fn a_frame_that_is_not_the_protocol_s_is_refused() {
    let good = Manifest {
        protocol: PROTOCOL.into(),
        version: VERSION,
        sequence: 1,
        layer: "g.usda".into(),
        bytes: 5,
        fnv1a64: format!("{:016x}", fnv1a64(b"#usda")),
        time: 0.,
        pieces: 0,
        points: 0,
        reason: Reason::Start,
        meters_per_unit: 1.,
        up_axis: "Y".into(),
    };
    let wire = |m: &Manifest, body: &[u8]| {
        let mut bytes = serde_json::to_vec(m).unwrap();
        bytes.push(b'\n');
        bytes.extend_from_slice(body);
        bytes
    };
    assert!(read_frame(&mut &wire(&good, b"#usda")[..]).is_ok());
    // A damaged layer, a short one, a newer version, another protocol, no frame at all.
    assert!(read_frame(&mut &wire(&good, b"#usdb")[..]).is_err());
    assert!(read_frame(&mut &wire(&good, b"#us")[..]).is_err());
    let newer = Manifest {
        version: VERSION + 1,
        ..good.clone()
    };
    assert!(read_frame(&mut &wire(&newer, b"#usda")[..]).is_err());
    let other = Manifest {
        protocol: "something-else".into(),
        ..good.clone()
    };
    assert!(read_frame(&mut &wire(&other, b"#usda")[..]).is_err());
    assert!(read_frame(&mut &b""[..]).is_err());
    assert!(read_frame(&mut &b"hello\n"[..]).is_err());

    // The link refuses a name that is not a file stem and a relative folder.
    let dir = tempfile::tempdir().unwrap();
    for (folder, name) in [
        (dir.path().to_path_buf(), "../x"),
        (dir.path().to_path_buf(), ""),
        (PathBuf::from("relative"), "garment"),
    ] {
        let config = LinkConfig {
            folder,
            name: name.into(),
            port: None,
        };
        assert!(LiveLink::start(config).is_err(), "{name}");
    }
    assert_ne!(DEFAULT_PORT, 0);
}

#[test]
fn the_pacer_publishes_on_change_at_a_bounded_rate_and_once_more_at_rest() {
    let period = Duration::from_millis(100);
    let mut pacer = Pacer::new(period);
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    // Turned on: the drape as it is.
    assert_eq!(pacer.due(1, false, at(0)), Some(Reason::Start));
    // Unchanged: nothing, however long.
    assert_eq!(pacer.due(1, false, at(500)), None);
    // An edit goes at once.
    assert_eq!(pacer.due(2, true, at(510)), Some(Reason::Edit));
    // The simulation moves every 10 ms: one frame a period.
    let mut sent = vec![];
    for step in 1..=30u64 {
        if let Some(reason) = pacer.due(2 + step, false, at(510 + step * 10)) {
            sent.push((step, reason));
        }
    }
    assert_eq!(
        sent,
        vec![
            (10, Reason::Simulation),
            (20, Reason::Simulation),
            (30, Reason::Simulation)
        ]
    );
    // Two more steps, then rest: the last state is not lost.
    assert_eq!(pacer.due(33, false, at(820)), None);
    assert_eq!(pacer.due(34, false, at(830)), None);
    assert_eq!(pacer.due(34, false, at(860)), None);
    assert_eq!(pacer.due(34, false, at(935)), Some(Reason::Settled));
    assert_eq!(pacer.due(34, false, at(2000)), None);
}

#[test]
fn the_command_line_publishes_a_saved_project_once_to_a_receiver() {
    let (mut project, fitted) = shirt();
    project.state = Some(fitted.state.clone());
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("shirt.json");
    project.save(&saved).unwrap();
    let folder = dir.path().join("out");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
        .args([
            "live-link".as_ref(),
            saved.as_os_str(),
            folder.as_os_str(),
            "--project".as_ref(),
            "--port".as_ref(),
            "0".as_ref(),
            "--wait-receivers".as_ref(),
            "1".as_ref(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Its first line says where it listens.
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let hello: serde_json::Value = serde_json::from_str(&line).unwrap();
    let port = hello["port"].as_u64().unwrap() as u16;
    let mut receiver = connect(port);
    let (manifest, layer) = read_frame(&mut receiver).unwrap();
    assert_eq!(manifest.sequence, 1);
    assert_eq!(manifest.points, fitted.state.x.len());
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    let status = child.wait().unwrap();
    assert!(status.success(), "{rest}");
    let report: serde_json::Value = serde_json::from_str(&rest).unwrap();
    assert_eq!(report["manifest"]["sequence"], 1);
    assert_eq!(report["manifest"]["fnv1a64"], manifest.fnv1a64);
    assert_eq!(std::fs::read(folder.join("garment.usda")).unwrap(), layer);
    let points: Vec<DVec3> = usd_points(std::str::from_utf8(&layer).unwrap()).concat();
    assert_eq!(points.len(), fitted.state.x.len());
}
