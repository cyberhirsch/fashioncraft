//! Valentina / Seamly2D drafts read from the fixture files in `tests/fixtures/valentina`.
use fashioncraft::garment::{
    GarmentTemplate, domain,
    meshing::MeshingSettings,
    svg_import::{self, Drawing, Outline},
    valentina_import::{self, Measurements, Options},
};
use glam::{DVec2, DVec3};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/valentina")
        .join(name)
}
fn text(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}
fn measurements(name: &str) -> Measurements {
    valentina_import::read_vit(&text(name)).unwrap()
}
fn read(pattern: &str, vit: Option<&str>) -> Result<Drawing, String> {
    let m = vit.map(measurements);
    valentina_import::read_val(&text(pattern), m.as_ref(), Options::default())
}
fn piece<'a>(drawing: &'a Drawing, name: &str) -> &'a Outline {
    drawing
        .outlines
        .iter()
        .find(|o| o.name == name)
        .unwrap_or_else(|| panic!("no piece {name}"))
}
fn bounds(o: &Outline) -> (DVec2, DVec2) {
    o.points
        .iter()
        .fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(*p), hi.max(*p))
        })
}
fn near(a: DVec2, b: DVec2) -> bool {
    a.distance(b) < 1e-9
}

#[test]
fn measurements_are_read_with_their_unit_and_formulas() {
    let m = measurements("skirt.vit");
    assert_eq!(m.unit_m, 0.01);
    assert_eq!(m.values["waist_circ"], 72.);
    assert_eq!(m.values["@length"], 60.);
    // A value written as a formula over an earlier measurement.
    assert_eq!(m.values["@half_hip"], 48.);
    assert_eq!(measurements("skirt-mm.vit").unit_m, 0.001);
    assert!(
        valentina_import::read_vit("<vst><unit>cm</unit></vst>")
            .unwrap_err()
            .contains("Multisize")
    );
    assert!(valentina_import::read_vit(&text("skirt.val")).is_err());
    assert!(
        valentina_import::read_vit(
            "<vit><unit>cm</unit><body-measurements><m name=\"a\" value=\"b+1\"/>\
             </body-measurements></vit>"
        )
        .unwrap_err()
        .contains("unknown measurement `b`")
    );
}

#[test]
fn a_draft_names_its_measurements_file() {
    assert_eq!(
        valentina_import::measurements_path(&text("skirt.val")).as_deref(),
        Some("skirt.vit")
    );
    assert_eq!(
        valentina_import::measurements_path(&text("tools.val")),
        None
    );
    // The attribute spelling some versions write.
    assert_eq!(
        valentina_import::measurements_path(
            "<pattern><unit>cm</unit><measurements path=\"body.vit\"/></pattern>"
        )
        .as_deref(),
        Some("body.vit")
    );
    let found =
        valentina_import::locate_measurements(&fixture("skirt.val"), &text("skirt.val")).unwrap();
    assert_eq!(found, Some(fixture("skirt.vit")));
    assert_eq!(
        valentina_import::locate_measurements(&fixture("tools.val"), &text("tools.val")).unwrap(),
        None
    );
    assert!(
        valentina_import::locate_measurements(
            &fixture("skirt.val"),
            "<pattern><measurements>nowhere/missing.vit</measurements></pattern>"
        )
        .unwrap_err()
        .contains("missing.vit")
    );
}

#[test]
fn the_skirt_follows_its_measurements() {
    let d = read("skirt.val", Some("skirt.vit")).unwrap();
    assert_eq!(d.outlines.len(), 2);
    let front = piece(&d, "Front");
    // A, then B at waist/4 + ease = 20 cm, and the hem 26 cm wide 60 cm below.
    assert!(near(front.points[0], DVec2::ZERO));
    assert!(near(front.points[1], DVec2::new(0.20, 0.)));
    let n = front.points.len();
    assert!(near(front.points[n - 1], DVec2::new(0., 0.60)));
    assert!(near(front.points[n - 2], DVec2::new(0.26, 0.60)));
    assert!(near(front.points[n - 3], DVec2::new(0.26, 0.20)));
    let (lo, hi) = bounds(front);
    assert!(near(lo, DVec2::ZERO) && near(hi, DVec2::new(0.26, 0.60)));
    // The hip curve between B and F: the exact area under the cubic is 460 cm², so the
    // piece is 1500 cm². Chords at 0.1 mm lose far less than a square millimetre.
    assert!(n > 12, "the hip curve has {n} points in all");
    let area = domain::area(&front.points).abs();
    assert!((area - 0.15).abs() < 1e-6, "{area}");
    let band = piece(&d, "Waistband");
    assert_eq!(band.points.len(), 4);
    assert!(near(band.points[1], DVec2::new(0., -0.04)));
    assert!((domain::area(&band.points).abs() - 0.008).abs() < 1e-12);
    // What is not brought in is said.
    assert!(d.losses.iter().any(|l| l.contains("4 measurements")));
    assert!(
        d.losses
            .iter()
            .any(|l| l.contains("Front") && l.contains("seam allowance"))
    );
    assert!(!d.losses.iter().any(|l| l.contains("Waistband")));
}

#[test]
fn measurements_in_another_unit_give_the_same_skirt() {
    let cm = read("skirt.val", Some("skirt.vit")).unwrap();
    let mm = read("skirt.val", Some("skirt-mm.vit")).unwrap();
    for (a, b) in cm.outlines.iter().zip(&mm.outlines) {
        assert_eq!(a.points.len(), b.points.len());
        for (p, q) in a.points.iter().zip(&b.points) {
            assert!(p.distance(*q) < 1e-12);
        }
    }
}

#[test]
fn a_draft_that_needs_measurements_says_so_without_them() {
    let error = read("skirt.val", None).unwrap_err();
    assert!(error.contains("Front"), "{error}");
    assert!(error.contains("waist_circ"), "{error}");
}

#[test]
fn every_supported_tool_lands_where_geometry_says() {
    let d = read("tools.val", None).unwrap();
    let got = &piece(&d, "Points").points;
    let h = 50. / 2f64.sqrt();
    // Millimetres, +Y down, in the order of the piece's nodes.
    let want = [
        ("normal", (0., -30.)),
        ("bisector", (h, h)),
        ("shoulder", (75., 0.)),
        ("lineIntersect", (50., 50.)),
        ("height", (100., 0.)),
        ("pointOfIntersection", (100., 100.)),
        (
            "pointOfContact",
            (
                100. - (100. / 2f64.sqrt() - 1400f64.sqrt()) / 2f64.sqrt(),
                (100. / 2f64.sqrt() - 1400f64.sqrt()) / 2f64.sqrt(),
            ),
        ),
        ("triangle", (0., 60.)),
        ("lineIntersectAxis", (100., 100.)),
        ("cutArc", (h, -h)),
        ("cutSpline", (75., 50.)),
        ("rotation", (0., -100.)),
        ("curveIntersectAxis", (75., 50.)),
        ("flippingByAxis", (200., 0.)),
        ("flippingByLine", (0., 100.)),
        ("moving", (10., 100.)),
        ("Line_ of a rotated point", (-25., 0.)),
        ("alongLine", (50., 50.)),
        ("AngleLine_", (10. / 2f64.sqrt(), 10. / 2f64.sqrt())),
    ];
    assert_eq!(got.len(), want.len());
    for (p, (tool, (x, y))) in got.iter().zip(want) {
        let expected = DVec2::new(x, y) * 0.001;
        // Lengths along curves are measured on 256 chords per cubic.
        let tolerance = if tool.starts_with("cut") || tool.starts_with("curve") {
            2e-6
        } else {
            1e-12
        };
        assert!(
            p.distance(expected) < tolerance,
            "{tool}: {p:?} is not {expected:?}"
        );
    }
}

#[test]
fn arcs_and_curve_paths_are_walked_in_the_direction_the_piece_says() {
    let d = read("tools.val", None).unwrap();
    let quarter = std::f64::consts::PI * 0.05 * 0.05 / 4.;
    let arc = piece(&d, "Arc");
    // Centre, then the arc from angle 0 counter-clockwise on screen: up is -Y.
    assert!(near(arc.points[0], DVec2::ZERO));
    assert!(near(arc.points[1], DVec2::new(0.05, 0.)));
    assert!(near(*arc.points.last().unwrap(), DVec2::new(0., -0.05)));
    assert!((domain::area(&arc.points).abs() - quarter).abs() < 1e-5);
    for p in &arc.points[1..] {
        assert!((p.length() - 0.05).abs() < 1e-4 + 1e-9);
    }
    let reversed = piece(&d, "ArcReversed");
    assert!(near(reversed.points[1], DVec2::new(0., -0.05)));
    assert!(near(*reversed.points.last().unwrap(), DVec2::new(0.05, 0.)));
    assert_eq!(reversed.points.len(), arc.points.len());
    // Two straight spans of a curve path and one more point: a 100 mm square.
    let path = piece(&d, "Path");
    assert!((domain::area(&path.points).abs() - 0.01).abs() < 1e-12);
    let (lo, hi) = bounds(path);
    assert!(near(lo, DVec2::ZERO) && near(hi, DVec2::splat(0.1)));
}

#[test]
fn an_unsupported_tool_leaves_out_only_the_pieces_that_need_it() {
    let d = read("tools.val", None).unwrap();
    assert_eq!(d.outlines.len(), 4);
    assert!(d.outlines.iter().all(|o| o.name != "Broken"));
    assert!(
        d.losses
            .iter()
            .any(|l| l.contains("trueDarts") && l.contains("#40"))
    );
    assert!(
        d.losses
            .iter()
            .any(|l| l.contains("Broken") && l.contains("left out"))
    );
}

#[test]
fn seamly2d_element_names_and_inches() {
    let d = read("block.val", None).unwrap();
    assert_eq!(d.outlines.len(), 1);
    let square = piece(&d, "Square");
    let inch = 0.0254;
    let want = [(1., 1.), (3., 1.), (3., 3.), (1., 3.)];
    assert_eq!(square.points.len(), 4);
    for (p, (x, y)) in square.points.iter().zip(want) {
        assert!(p.distance(DVec2::new(x, y) * inch) < 1e-12);
    }
    assert!(
        d.losses
            .iter()
            .any(|l| l.contains("Square") && l.contains("0.5"))
    );
}

#[test]
fn files_that_are_not_drafts_are_refused() {
    let options = Options::default();
    assert!(
        valentina_import::read_val("<svg/>", None, options)
            .unwrap_err()
            .contains("root element")
    );
    assert!(
        valentina_import::read_val("<pattern><unit>cm</unit></pattern>", None, options)
            .unwrap_err()
            .contains("no draft block")
    );
    assert!(
        valentina_import::read_val("<pattern><unit>ell</unit></pattern>", None, options)
            .unwrap_err()
            .contains("ell")
    );
    assert!(valentina_import::read_val("<pattern><unit>cm</unit>", None, options).is_err());
    assert!(
        valentina_import::read_val(
            "<!DOCTYPE pattern [<!ENTITY a \"b\">]><pattern/>",
            None,
            options
        )
        .unwrap_err()
        .contains("DOCTYPE")
    );
    let coarse = Options { chord_error_m: 1. };
    assert!(valentina_import::read_val(&text("block.val"), None, coarse).is_err());
}

#[test]
fn pieces_become_unsewn_panels_in_one_prepared_edit() {
    let template: GarmentTemplate =
        serde_json::from_str(include_str!("../examples/templates/two-panel.json")).unwrap();
    let d = read("skirt.val", Some("skirt.vit")).unwrap();
    let edit = svg_import::prepare_outlines(
        &template,
        &d,
        &[0, 1],
        &template.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(2., 1.5, 0.5),
        valentina_import::KIND,
    )
    .unwrap();
    let added = &edit.template.panels[template.panels.len()..];
    assert_eq!(added.len(), 2);
    assert_eq!(added[0].id, "val_1");
    assert_eq!(added[1].id, "val_2");
    assert!(added[0].name.starts_with("Front"));
    assert!((added[0].pattern.width - 0.26).abs() < 1e-12);
    assert!((added[0].pattern.height - 0.60).abs() < 1e-12);
    // No seam is inferred, and the garment compiles with the new pieces.
    assert_eq!(edit.template.seams.len(), template.seams.len());
    assert_eq!(edit.garment.panels.len(), template.panels.len() + 2);
    // The same selection twice is refused in this reader's words.
    let error = svg_import::prepare_outlines(
        &template,
        &d,
        &[0, 0],
        &template.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(2., 1.5, 0.5),
        valentina_import::KIND,
    )
    .err()
    .unwrap();
    assert!(error.contains("Valentina"), "{error}");
}
