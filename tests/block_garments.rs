//! The block garments: each compiles in every size, sizes differ as graded, and the command
//! line writes a file that loads.
use fashioncraft::{
    block_garments::{BlockGarment, build, sizes},
    garment::GarmentTemplate,
};
use std::process::Command;

fn width(t: &GarmentTemplate, id: &str) -> f64 {
    t.panels.iter().find(|p| p.id == id).unwrap().pattern.width
}

#[test]
fn all_fourteen_garments_compile_in_five_sizes_that_grade_up() {
    assert_eq!(BlockGarment::ALL.len(), 14);
    assert_eq!(
        sizes().map(|s| s.name),
        ["US4", "US8", "US12", "US16", "US20"]
    );
    for garment in BlockGarment::ALL {
        let mut areas = vec![];
        let mut widths = vec![];
        for size in sizes() {
            let t = build(garment, &size)
                .unwrap_or_else(|e| panic!("{} {}: {e}", garment.id(), size.name));
            let compiled = t.compile().unwrap();
            assert_eq!(compiled.seams.len(), t.seams.len());
            assert!(!t.seams.is_empty());
            areas.push(compiled.mesh.triangles.iter().map(|q| q.area).sum::<f64>());
            widths.push(t.panels.iter().map(|q| q.pattern.width).sum::<f64>());
        }
        // A cape hangs from the neck: only its neck opening grades.
        let step = if garment == BlockGarment::Cape {
            1.0
        } else {
            1.01
        };
        assert!(
            areas.windows(2).all(|w| w[1] > w[0] * step),
            "{}: {areas:?}",
            garment.id()
        );
        assert!(
            widths.windows(2).all(|w| w[1] > w[0]),
            "{}: {widths:?}",
            garment.id()
        );
    }
}

#[test]
fn the_grade_is_a_quarter_of_the_girth_step_and_sewn_edges_match() {
    let s = sizes();
    // The suit jacket's back is widest at the underarm or the hip: a quarter of the girth.
    let small = build(BlockGarment::SuitJacket, &s[0]).unwrap();
    let next = build(BlockGarment::SuitJacket, &s[1]).unwrap();
    let grown = width(&next, "back-left") - width(&small, "back-left");
    assert!((grown - 0.051 / 4.).abs() < 2e-3, "{grown}");
    for garment in BlockGarment::ALL {
        let compiled = build(garment, &s[2]).unwrap().compile().unwrap();
        let template = build(garment, &s[2]).unwrap();
        for (seam, built) in template.seams.iter().zip(&compiled.seams) {
            let [a, b] = built.lengths;
            // Sleeve caps are eased and the trouser rises and collars differ by design.
            let allowed = if seam.id.starts_with("armhole") {
                0.12
            } else if seam.id.starts_with("collar") {
                0.08
            } else {
                0.05
            };
            assert!(
                (a - b).abs() <= allowed * a.max(b),
                "{} {}: {a} vs {b}",
                garment.id(),
                seam.id
            );
        }
    }
}

#[test]
fn the_command_line_writes_a_template_that_loads() {
    let dir = std::env::temp_dir().join(format!("fc-blocks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("vest.json");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .args(args)
            .output()
            .unwrap()
    };
    let path = output.to_str().unwrap();
    let first = run(&["block-garment", "waistcoat", path, "--size", "US12"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let loaded = GarmentTemplate::load(&output).unwrap();
    assert_eq!(loaded.name, "Waistcoat · US12");
    assert!(!run(&["block-garment", "waistcoat", path]).status.success());
    assert!(!run(&["block-garment", "tutu", path]).status.success());
    for garment in BlockGarment::ALL {
        let file = dir.join(format!("{}.json", garment.id()));
        let made = run(&["block-garment", garment.id(), file.to_str().unwrap()]);
        assert!(made.status.success(), "{}", garment.id());
        GarmentTemplate::load(&file).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_block_garment_opens_as_a_fitting_project_with_its_loose_pieces_set_aside() {
    use fashioncraft::{fitting::FittingProject, garment::presets::GarmentKind};
    let template = build(BlockGarment::TrenchCoat, &sizes()[0]).unwrap();
    assert_eq!(template.deactivated_panels.len(), 6);
    let mut project = FittingProject::basic(
        GarmentKind::Tshirt,
        1,
        "assets/makehuman/mannequin.obj".into(),
    );
    project.template = template;
    project.compile().unwrap();
}
