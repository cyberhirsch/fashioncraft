//! The tech pack PDF, re-read from the written file: page count, text and numbers.
use fashioncraft::garment::{
    GarmentTemplate,
    print_pdf::PrintLanguage,
    production_metrics,
    tech_pack::tech_pack_pdf,
    trims::{Trim, TrimKind},
};
use glam::DVec2;
use std::process::Command;

/// Every page's text runs, read from the file's content streams (one string per `Tj`).
fn pages(pdf: &[u8]) -> Vec<Vec<String>> {
    // WinAnsi is Latin-1 for the characters checked here.
    let text: String = pdf.iter().map(|b| *b as char).collect();
    assert!(text.starts_with("%PDF-1.4\n") && text.ends_with("%%EOF\n"));
    let count: usize = text[text.find("/Count ").unwrap() + 7..]
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let pages: Vec<Vec<String>> = text
        .split("stream\n")
        .filter(|s| s.starts_with("q "))
        .map(|stream| {
            stream
                .lines()
                .filter_map(|l| {
                    let l = l.strip_suffix(") Tj ET")?;
                    let at = l.find(" Tm (")?;
                    Some(l[at + 5..].replace(r"\(", "(").replace(r"\)", ")"))
                })
                .collect()
        })
        .collect();
    assert_eq!(pages.len(), count);
    pages
}

fn garment() -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.name = "Workshop sample".into();
    let panel = t.panels[0].id.clone();
    t.trims.push(Trim {
        id: "button-1".into(),
        panel_id: panel.clone(),
        kind: TrimKind::Button {
            center_m: DVec2::new(0.1, 0.1),
            diameter_m: 0.015,
        },
    });
    t.trims.push(Trim {
        id: "stitch-1".into(),
        panel_id: panel,
        kind: TrimKind::Topstitch {
            path_m: vec![DVec2::new(0.05, 0.05), DVec2::new(0.25, 0.05)],
            rows: 2,
            spacing_m: 0.006,
        },
    });
    t
}

#[test]
fn the_pdf_lists_pieces_fabrics_seams_and_trims_with_the_templates_numbers() {
    let t = garment();
    let (pdf, summary) = tech_pack_pdf(&t, PrintLanguage::English).unwrap();
    let dir = std::env::temp_dir().join(format!("fc-tech-pack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pack.pdf");
    std::fs::write(&path, &pdf).unwrap();
    let pages = pages(&std::fs::read(&path).unwrap());
    std::fs::remove_dir_all(dir).unwrap();

    assert_eq!(summary.pages, pages.len());
    assert!(summary.pages >= 2);
    assert_eq!(summary.pieces, t.panels.len());
    assert_eq!(summary.trims, 2);
    let all: Vec<&str> = pages.iter().flatten().map(String::as_str).collect();
    let has = |s: &str| assert!(all.contains(&s), "{s:?} missing from {all:?}");
    for s in [
        "Workshop sample",
        "Pieces",
        "Fabrics",
        "Seams",
        "Trims",
        "Total",
    ] {
        has(s);
    }
    let metrics = production_metrics::report(&t).unwrap();
    for (i, panel) in metrics.panels.iter().enumerate() {
        has(&format!("{} {}", i + 1, panel.panel_name));
        has(&format!("{:.4}", panel.net_area_m2));
        let [w, h] = [0, 1]
            .map(|k| (panel.material_bounds.max_m[k] - panel.material_bounds.min_m[k]) * 100.);
        has(&format!("{w:.1} × {h:.1}"));
    }
    has(&format!("{:.4}", metrics.net_area_m2));
    has(&format!("{:.1}", metrics.mass_kg * 1000.));
    for seam in &t.seams {
        has(&seam.id);
    }
    for length in t.compile().unwrap().seams[0].lengths {
        has(&format!("{:.1}", length * 100.));
    }
    has("button-1");
    has("Ø 15.0 mm");
    has("20.0 cm × 2, 6.0 mm");
}

#[test]
fn long_lists_run_onto_further_pages_and_headings_follow_the_language() {
    let mut t = garment();
    let panel = t.panels[0].id.clone();
    for i in 0..80 {
        t.trims.push(Trim {
            id: format!("extra-{i}"),
            panel_id: panel.clone(),
            kind: TrimKind::Button {
                center_m: DVec2::new(0.1, 0.1),
                diameter_m: 0.01,
            },
        });
    }
    let (pdf, summary) = tech_pack_pdf(&t, PrintLanguage::Spanish).unwrap();
    let pages = pages(&pdf);
    assert!(summary.pages >= 3);
    let all: Vec<&str> = pages.iter().flatten().map(String::as_str).collect();
    assert!(all.contains(&"extra-0") && all.contains(&"extra-79"));
    assert!(all.contains(&"Piezas") && all.contains(&"Avíos"));
    // The trim table's heading is repeated where it runs over.
    assert!(all.iter().filter(|s| **s == "Especificación").count() >= 2);
}

#[test]
fn the_command_line_writes_the_file_and_never_overwrites() {
    let dir = std::env::temp_dir().join(format!("fc-tech-pack-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let template = dir.join("garment.json");
    let output = dir.join("pack.pdf");
    let t = garment();
    t.save(&template).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .arg("tech-pack")
            .arg(&template)
            .arg(&output)
            .output()
            .unwrap()
    };
    let first = run();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let written = std::fs::read(&output).unwrap();
    assert_eq!(
        pages(&written).len(),
        tech_pack_pdf(&t, PrintLanguage::English).unwrap().1.pages
    );
    assert!(!run().status.success());
    assert_eq!(std::fs::read(&output).unwrap(), written);
    std::fs::remove_dir_all(dir).unwrap();
}
