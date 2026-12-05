//! The engine behind the Python SDK: a real template file through open, edit, simulate, export
//! and re-read, on the CPU.
use fashioncraft::{garment::GarmentTemplate, sdk::Document};
use serde_json::json;
use std::path::Path;

fn template_path() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/templates/two-panel.json"
    ))
}

fn value(t: &GarmentTemplate) -> serde_json::Value {
    serde_json::to_value(t).unwrap()
}

/// The `v` lines of an OBJ file.
fn obj_vertices(text: &str) -> Vec<[f64; 3]> {
    text.lines()
        .filter_map(|l| l.strip_prefix("v "))
        .map(|l| {
            let mut it = l.split_whitespace().map(|v| v.parse::<f64>().unwrap());
            [it.next().unwrap(), it.next().unwrap(), it.next().unwrap()]
        })
        .collect()
}

#[test]
fn a_template_file_is_opened_edited_simulated_exported_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new().unwrap();
    let opened = doc.open_file(template_path()).unwrap();
    assert_eq!(opened["revision"], 0);
    let panel = opened["template"]["panels"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // An edit through the protocol: move the first panel on the board.
    let edited = doc
        .edit(json!({"kind":"layout","panel":panel,"origin":[0.5,0.25]}))
        .unwrap();
    assert_eq!(edited["revision"], 1);
    assert_eq!(edited["canUndo"], true);

    let initial = doc.positions().unwrap();
    let report = doc.simulate(3, 1.0 / 60.0, 2).unwrap();
    assert_eq!(report["steps"], 3);
    assert_eq!(report["convergedSteps"], 3, "{report}");
    assert_eq!(doc.simulated_steps(), 3);
    let draped = doc.positions().unwrap();
    assert_eq!(draped.len(), initial.len());
    // The solver acted: the sewing closes the seam gap, and the cloth moved.
    let (before, after) = (
        report["seamGapBefore"].as_f64().unwrap(),
        report["seamGapAfter"].as_f64().unwrap(),
    );
    assert!(after < before, "seam gap {after} !< {before}");
    let moved = initial
        .iter()
        .zip(&draped)
        .map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0., f64::max))
        .fold(0., f64::max);
    assert!(moved > 1e-4, "moved {moved} m");
    // Continuing on the same revision adds steps instead of starting over.
    let more = doc.simulate(1, 1.0 / 60.0, 2).unwrap();
    assert_eq!(more["steps"], 4);
    let draped = doc.positions().unwrap();

    // Export, then read the files back.
    let obj = dir.path().join("drape.obj");
    doc.export_obj(&obj).unwrap();
    let read = obj_vertices(&std::fs::read_to_string(&obj).unwrap());
    assert_eq!(read.len(), draped.len());
    for (a, b) in read.iter().zip(&draped) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-9, "{a:?} vs {b:?}");
        }
    }
    let saved = dir.path().join("edited.json");
    doc.save(&saved).unwrap();
    let reread = GarmentTemplate::load(&saved).unwrap();
    assert_eq!(value(&reread), value(doc.template().unwrap()));
    let artifacts = dir.path().join("artifacts");
    doc.export_artifacts(&artifacts).unwrap();
    for file in ["cloth.obj", "patterns.svg", "template.json"] {
        assert!(artifacts.join(file).is_file(), "{file}");
    }

    // An undo is a new revision: the drape no longer belongs to it.
    let undone = doc.undo().unwrap();
    assert_eq!(undone["revision"], 2);
    assert_eq!(doc.simulated_steps(), 0);
    let original = GarmentTemplate::load(template_path()).unwrap();
    assert_eq!(value(doc.template().unwrap()), value(&original));
}

#[test]
fn protocol_errors_come_back_with_their_codes() {
    let mut doc = Document::new().unwrap();
    assert!(
        doc.simulate(1, 1.0 / 60.0, 1)
            .unwrap_err()
            .starts_with("no_document")
    );
    doc.open_file(template_path()).unwrap();
    let err = doc
        .edit(json!({"kind":"layout","panel":"no-such-panel","origin":[0,0]}))
        .unwrap_err();
    assert!(err.starts_with("invalid_geometry"), "{err}");
    let err = doc.edit(json!({"kind":"teleport"})).unwrap_err();
    assert!(err.starts_with("unsupported_operation"), "{err}");
    assert!(doc.simulate(0, 1.0 / 60.0, 1).is_err());
    assert!(doc.simulate(1, 1.0 / 60.0, 0).is_err());
    // Nothing above changed the document.
    assert_eq!(doc.snapshot().unwrap()["revision"], 0);
}
