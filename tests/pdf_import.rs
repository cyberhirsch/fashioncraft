//! Closed vector paths read from PDF files: the fixtures in `tests/fixtures/pdf` (made by
//! `make_fixtures.py` there) and FashionCraft's own 1:1 pattern print.
use fashioncraft::{
    fitting::FittingProject,
    garment::{
        GarmentTemplate, domain,
        meshing::MeshingSettings,
        pdf_import::{self, Options},
        presets::GarmentKind,
        print_pdf::{Paper, PrintOptions, print_pattern_pdf},
        svg_import::{self, Drawing, Outline},
    },
};
use glam::{DVec2, DVec3};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pdf")
            .join(name),
    )
    .unwrap()
}
fn read(name: &str) -> Result<Drawing, String> {
    pdf_import::read_pdf(&fixture(name), Options::default())
}
fn bounds(o: &Outline) -> (DVec2, DVec2) {
    o.points
        .iter()
        .fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(*p), hi.max(*p))
        })
}
/// Within a micrometre: the fixtures write their numbers with six decimals.
fn near(a: DVec2, b: DVec2) -> bool {
    a.distance(b) < 1e-6
}

#[test]
fn compressed_objects_transforms_and_nested_drawings() {
    // A 200 × 300 mm page whose page tree lies in an object stream; millimetres from the
    // bottom left in the file, metres from the top left here.
    let d = read("compressed.pdf").unwrap();
    let names: Vec<_> = d.outlines.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Page 1 · outline 1",
            "Page 1 · outline 2",
            "Page 1 · outline 3",
            "Page 1 · outline 4"
        ]
    );
    // The rectangle, 100 × 50 mm, 10 mm from the left and the bottom.
    let rectangle = &d.outlines[0].points;
    let want = [
        (0.010, 0.290),
        (0.110, 0.290),
        (0.110, 0.240),
        (0.010, 0.240),
    ];
    assert_eq!(rectangle.len(), 4);
    for (p, (x, y)) in rectangle.iter().zip(want) {
        assert!(near(*p, DVec2::new(x, y)), "{p:?}");
    }
    // The circle of radius 30 mm about (150, 200): four Béziers, flattened.
    let circle = &d.outlines[1];
    let (lo, hi) = bounds(circle);
    assert!(lo.distance(DVec2::new(0.120, 0.070)) < 2e-5, "{lo:?}");
    assert!(hi.distance(DVec2::new(0.180, 0.130)) < 2e-5, "{hi:?}");
    for p in &circle.points {
        let r = p.distance(DVec2::new(0.150, 0.100));
        assert!((r - 0.030).abs() < 1.1e-4, "{r}");
    }
    assert!(circle.points.len() > 24);
    let disc = std::f64::consts::PI * 0.03 * 0.03;
    assert!((domain::area(&circle.points).abs() - disc).abs() < 2e-5);
    // The triangle closed by `s`, and the square drawn by the nested form 20 mm right and
    // 100 mm up.
    assert!((domain::area(&d.outlines[2].points).abs() - 0.0012).abs() < 1e-8);
    let (lo, hi) = bounds(&d.outlines[3]);
    assert!(near(lo, DVec2::new(0.020, 0.160)) && near(hi, DVec2::new(0.060, 0.200)));
    // What was left out, and why. The clip rectangle and the inline image are not drawings.
    let has = |text: &str| d.losses.iter().any(|l| l.contains(text));
    assert!(has("1 open paths"));
    assert!(has("1 closed paths smaller than 20 mm"));
    assert!(has("1 paths drawn twice"));
    assert!(has("1/72 inch"));
    assert!(!has("Each page is read on its own"));
}

#[test]
fn a_smaller_limit_offers_the_small_square_too() {
    let options = Options {
        min_size_m: 0.004,
        ..Default::default()
    };
    let d = pdf_import::read_pdf(&fixture("compressed.pdf"), options).unwrap();
    assert_eq!(d.outlines.len(), 5);
    let (lo, hi) = bounds(&d.outlines[3]);
    assert!(near(hi - lo, DVec2::splat(0.005)));
    assert!(!d.losses.iter().any(|l| l.contains("smaller than")));
}

#[test]
fn a_classic_file_with_ascii85_user_units_and_curve_shorthands() {
    let d = read("classic.pdf").unwrap();
    assert_eq!(d.outlines.len(), 2);
    let inch = 0.0254;
    // Page 1 counts two units to the 1/72 inch: 72 × 144 units are 2 × 4 inches, an inch
    // from the left and three from the top. Its path is split over two content streams.
    assert_eq!(d.outlines[0].name, "Page 1 · outline 1");
    let (lo, hi) = bounds(&d.outlines[0]);
    assert!(near(lo, DVec2::new(1., 3.) * inch), "{lo:?}");
    assert!(near(hi, DVec2::new(3., 7.) * inch), "{hi:?}");
    // Page 2: a lens drawn with `v` and `y`, from (1, 3) inches to (3, 2) and back.
    let lens = &d.outlines[1];
    assert_eq!(lens.name, "Page 2 · outline 1");
    assert!(near(lens.points[0], DVec2::new(1., 3.) * inch));
    assert!(
        lens.points
            .iter()
            .any(|p| near(*p, DVec2::new(3., 2.) * inch))
    );
    let (lo, hi) = bounds(lens);
    assert!(lo.x >= inch - 1e-9 && hi.x <= 3. * inch + 1e-9);
    assert!(lo.y >= 2. * inch - 1e-9 && hi.y <= 3. * inch + 1e-9);
    assert!(lens.points.len() > 12);
    let has = |text: &str| d.losses.iter().any(|l| l.contains(text));
    assert!(has("Each page is read on its own"));
    assert!(has("Page 2: its 90° rotation is not applied"));
}

#[test]
fn files_that_cannot_be_read_say_why() {
    let options = Options::default();
    assert!(read("encrypted.pdf").unwrap_err().contains("Encrypted"));
    assert!(
        pdf_import::read_pdf(b"<svg/>", options)
            .unwrap_err()
            .contains("%PDF-")
    );
    assert!(
        pdf_import::read_pdf(b"%PDF-1.4\nnothing here\n", options)
            .unwrap_err()
            .contains("no object")
    );
    // Pages, but nothing drawn that could be a piece: a scan, for instance.
    let empty = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
        2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
        3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n";
    assert!(
        pdf_import::read_pdf(empty, options)
            .unwrap_err()
            .contains("no closed vector path")
    );
    let coarse = Options {
        chord_error_m: 1.,
        ..Default::default()
    };
    assert!(pdf_import::read_pdf(&fixture("classic.pdf"), coarse).is_err());
    // A truncated file still gives the pages that are whole.
    let whole = fixture("classic.pdf");
    let cut = &whole[..whole.len() - 200];
    assert_eq!(
        pdf_import::read_pdf(cut, options).unwrap().outlines.len(),
        2
    );
}

#[test]
fn the_pattern_print_comes_back_at_its_size() {
    // FashionCraft's own 1:1 print on one sheet, without the cover page: every piece's
    // sewing outline is in it at its drawn size.
    let project = FittingProject::basic(GarmentKind::Tshirt, 1, PathBuf::from("unused.obj"));
    let template = &project.template;
    let options = PrintOptions {
        paper: Paper::Sheet,
        cover: false,
        ..Default::default()
    };
    let (pdf, summary) = print_pattern_pdf(template, &options).unwrap();
    assert_eq!(summary.pages, 1);
    let d = pdf_import::read_pdf(&pdf, Options::default()).unwrap();
    let sizes: Vec<DVec2> = d
        .outlines
        .iter()
        .map(|o| {
            let (lo, hi) = bounds(o);
            hi - lo
        })
        .collect();
    for panel in &template.panels {
        // The drawn outline, not the panel's nominal box: a shaped piece is narrower.
        let want = panel.polygon.as_ref().map_or(
            DVec2::new(panel.pattern.width, panel.pattern.height),
            |poly| {
                let (lo, hi) = poly
                    .points
                    .iter()
                    .fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
                        (lo.min(*p), hi.max(*p))
                    });
                hi - lo
            },
        );
        // The print writes millimetres with three decimals; a piece may be laid turned.
        let found = sizes
            .iter()
            .any(|s| s.distance(want) < 1e-5 || s.distance(DVec2::new(want.y, want.x)) < 1e-5);
        assert!(
            found,
            "no outline the size of {}: {want:?} in {sizes:?}",
            panel.name
        );
    }
}

#[test]
fn outlines_become_unsewn_panels_and_nested_ones_are_refused() {
    let template: GarmentTemplate =
        serde_json::from_str(include_str!("../examples/templates/two-panel.json")).unwrap();
    let d = read("compressed.pdf").unwrap();
    let prepare = |selected: &[usize]| {
        svg_import::prepare_outlines(
            &template,
            &d,
            selected,
            &template.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(2., 1.5, 0.5),
            pdf_import::KIND,
        )
    };
    let edit = prepare(&[0, 1, 2, 3]).unwrap();
    let added = &edit.template.panels[template.panels.len()..];
    assert_eq!(added.len(), 4);
    assert_eq!(added[0].id, "pdf_1");
    assert!((added[0].pattern.width - 0.1).abs() < 1e-6);
    assert!((added[0].pattern.height - 0.05).abs() < 1e-6);
    assert_eq!(edit.template.seams.len(), template.seams.len());
    assert_eq!(edit.garment.panels.len(), template.panels.len() + 4);
    assert!(prepare(&[0, 0]).err().unwrap().contains("PDF"));
}
