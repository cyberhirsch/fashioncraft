//! A tech pack for a workshop as an A4 PDF: a not-to-scale overview of the pieces, one row
//! per piece, totals per fabric, the seams with their lengths and the trims.
//!
//! Areas and masses are net, from [`production_metrics`]: one of each authored piece, without
//! seam allowance, nesting loss or shrinkage. Lengths are rest lengths of the sewing lines.
//! Text is Helvetica in WinAnsi; other characters print as '?'.
use super::{
    GarmentTemplate, markings,
    print_pdf::{Canvas, Ink, PrintLanguage, write_pdf},
    production_metrics,
    seam::audit,
    trims::TrimKind,
};
use glam::DVec2;

/// What a tech pack holds.
#[derive(Debug, PartialEq, Eq)]
pub struct TechPackSummary {
    pub pages: usize,
    pub pieces: usize,
    pub fabrics: usize,
    pub seams: usize,
    pub trims: usize,
}

const PAGE: DVec2 = DVec2::new(210., 297.);
const LEFT: f64 = 15.;
const WIDTH: f64 = 180.;
const TOP: f64 = 18.;
const BOTTOM: f64 = 280.;
const ROW: f64 = 5.2;
const BLACK: [f64; 3] = [0., 0., 0.];
const GREY: [f64; 3] = [0.4, 0.4, 0.4];
const BODY: f64 = 2.9;

fn tr(language: PrintLanguage, en: &'static str) -> &'static str {
    if language == PrintLanguage::English {
        return en;
    }
    match en {
        "Tech pack" => "Ficha técnica",
        "Pattern overview (not to scale)" => "Vista general del patrón (sin escala)",
        "Pieces" => "Piezas",
        "Fabrics" => "Telas",
        "Seams" => "Costuras",
        "Trims" => "Avíos",
        "Piece" => "Pieza",
        "Fabric" => "Tela",
        "Cut" => "Cortar",
        "Size (cm)" => "Medida (cm)",
        "Area (m²)" => "Área (m²)",
        "Perimeter (cm)" => "Perímetro (cm)",
        "Grain" => "Hilo",
        "Density (g/m²)" => "Gramaje (g/m²)",
        "Mass (g)" => "Masa (g)",
        "Total" => "Total",
        "Seam" => "Costura",
        "Side A" => "Lado A",
        "Side B" => "Lado B",
        "Length A (cm)" => "Largo A (cm)",
        "Length B (cm)" => "Largo B (cm)",
        "Type" => "Tipo",
        "Specification" => "Especificación",
        "Button" => "Botón",
        "Buttonhole" => "Ojal",
        "Zipper" => "Cremallera",
        "Topstitch" => "Pespunte",
        "Piping" => "Vivo",
        "Fray" => "Deshilachado",
        "Object" => "Objeto",
        "None." => "Ninguno.",
        "page" => "página",
        "of" => "de",
        "Net quantities: one of each piece as drawn, without seam allowance, waste or shrinkage. Cut: pieces as drawn + mirrored; fold: laid on the fold." => {
            "Cantidades netas: una de cada pieza dibujada, sin margen de costura, desperdicio ni encogimiento. Cortar: como se dibuja + en espejo; doblez: al doblez."
        }
        "fold" => "doblez",
        _ => en,
    }
}

/// A table's columns: heading and width, millimetres.
type Columns<'a> = &'a [(&'static str, f64)];

struct Doc {
    language: PrintLanguage,
    done: Vec<Canvas>,
    canvas: Canvas,
    y: f64,
}

/// `text` cut to what fits `width` millimetres of `size` Helvetica.
fn fit(text: &str, width: f64, size: f64) -> String {
    let room = ((width / (size * 0.52)) as usize).max(3);
    if text.chars().count() <= room {
        return text.into();
    }
    let mut out: String = text.chars().take(room - 1).collect();
    out.push('…');
    out
}

impl Doc {
    fn break_page(&mut self) {
        let full = std::mem::replace(&mut self.canvas, Canvas::new(PAGE));
        self.done.push(full);
        self.y = TOP;
    }

    fn room(&mut self, height: f64) {
        if self.y + height > BOTTOM {
            self.break_page();
        }
    }

    fn line(&mut self, size: f64, bold: bool, rgb: [f64; 3], text: &str) {
        self.room(size * 1.5);
        self.y += size;
        self.canvas
            .text(DVec2::new(LEFT, self.y), size, bold, rgb, text);
        self.y += size * 0.5;
    }

    fn heading(&mut self, columns: Columns) {
        let mut x = LEFT;
        self.y += ROW;
        for &(name, width) in columns {
            let name = fit(tr(self.language, name), width, BODY);
            self.canvas
                .text(DVec2::new(x, self.y), BODY, true, BLACK, &name);
            x += width;
        }
        self.rule(1.4);
    }

    fn rule(&mut self, below: f64) {
        let y = self.y + below;
        self.canvas.path(
            &[DVec2::new(LEFT, y), DVec2::new(LEFT + WIDTH, y)],
            false,
            Ink::solid(GREY, 0.2),
        );
    }

    /// A titled table, its headings repeated on every page it runs onto.
    fn table(&mut self, title: &'static str, columns: Columns, rows: &[Vec<String>]) {
        self.room(ROW * 4. + 4.);
        self.y += 4.;
        self.line(4.2, true, BLACK, tr(self.language, title));
        if rows.is_empty() {
            self.line(BODY, false, GREY, tr(self.language, "None."));
            return;
        }
        self.heading(columns);
        for row in rows {
            if self.y + ROW > BOTTOM {
                self.break_page();
                self.heading(columns);
            }
            self.y += ROW;
            let mut x = LEFT;
            for (cell, &(_, width)) in row.iter().zip(columns) {
                let cell = fit(cell, width, BODY);
                self.canvas
                    .text(DVec2::new(x, self.y), BODY, false, BLACK, &cell);
                x += width;
            }
        }
        self.y += 2.;
    }
}

/// A piece's sewing outline and holes, in its material metres.
fn rings(panel: &crate::garment::template::Panel) -> Result<Vec<Vec<DVec2>>, String> {
    if let Some(polygon) = &panel.polygon {
        let mut outer = vec![];
        for i in 0..polygon.edges.len() {
            let points = polygon.edge_points(i)?;
            outer.extend(points.into_iter().skip(usize::from(i > 0)));
        }
        if outer.len() > 1 && outer[0].distance(outer[outer.len() - 1]) < 1e-9 {
            outer.pop();
        }
        let mut rings = vec![outer];
        rings.extend(polygon.holes.iter().map(|h| h.points.clone()));
        Ok(rings)
    } else {
        let p = &panel.pattern;
        Ok(vec![vec![
            DVec2::ZERO,
            DVec2::new(p.width, 0.),
            DVec2::new(p.width, p.height),
            DVec2::new(0., p.height),
        ]])
    }
}

fn length(points: &[DVec2]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn perimeter(ring: &[DVec2]) -> f64 {
    length(ring)
        + ring
            .first()
            .zip(ring.last())
            .map_or(0., |(a, b)| a.distance(*b))
}

fn bounds(ring: &[DVec2]) -> (DVec2, DVec2) {
    ring.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    )
}

/// The pieces side by side in rows, all at one scale, numbered as in the piece table.
fn overview(doc: &mut Doc, template: &GarmentTemplate, outlines: &[Vec<Vec<DVec2>>]) {
    const GAP: f64 = 6.;
    doc.line(
        4.2,
        true,
        BLACK,
        tr(doc.language, "Pattern overview (not to scale)"),
    );
    let top = doc.y + 3.;
    let room = BOTTOM - top;
    let sizes: Vec<DVec2> = outlines
        .iter()
        .map(|r| {
            let (lo, hi) = bounds(&r[0]);
            hi - lo
        })
        .collect();
    // Shelves at `scale` millimetres per metre; the height used.
    let place = |scale: f64| -> (Vec<DVec2>, f64, bool) {
        let (mut x, mut y, mut shelf, mut fits) = (0., 0., 0f64, true);
        let mut at = vec![];
        for size in &sizes {
            let s = *size * scale;
            if x > 0. && x + s.x > WIDTH {
                x = 0.;
                y += shelf + GAP;
                shelf = 0.;
            }
            fits &= s.x <= WIDTH;
            at.push(DVec2::new(x, y));
            x += s.x + GAP;
            shelf = shelf.max(s.y);
        }
        (at, y + shelf, fits)
    };
    let (mut low, mut high) = (0., 1000.);
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        let (_, height, fits) = place(mid);
        if fits && height <= room {
            low = mid;
        } else {
            high = mid;
        }
    }
    let (at, height, _) = place(low);
    for (i, ((panel, rings), at)) in template.panels.iter().zip(outlines).zip(at).enumerate() {
        let (lo, hi) = bounds(&rings[0]);
        let origin = DVec2::new(LEFT, top) + at - lo * low;
        let page = |p: DVec2| origin + p * low;
        for ring in rings {
            let points: Vec<DVec2> = ring.iter().map(|p| page(*p)).collect();
            doc.canvas.path(&points, true, Ink::solid(BLACK, 0.3));
        }
        if rings[0].len() >= 3 && panel.grain_degrees.is_finite() {
            let [a, b] = markings::grain_line(&rings[0], panel.grain_degrees);
            let (a, b) = (page(a), page(b));
            doc.canvas.path(&[a, b], false, Ink::solid(GREY, 0.2));
            let d = (b - a).normalize_or_zero();
            for (tip, back) in [(b, -d), (a, d)] {
                let side = DVec2::new(-back.y, back.x) * 0.7;
                doc.canvas.path(
                    &[tip + back * 1.8 + side, tip, tip + back * 1.8 - side],
                    false,
                    Ink::solid(GREY, 0.2),
                );
            }
        }
        let centre = page(0.5 * (lo + hi));
        doc.canvas.text(
            centre + DVec2::new(-1.5, 1.2),
            3.4,
            true,
            BLACK,
            &(i + 1).to_string(),
        );
    }
    doc.y = top + height;
}

/// The tech pack of `template`: the PDF's bytes and what it holds.
pub fn tech_pack_pdf(
    template: &GarmentTemplate,
    language: PrintLanguage,
) -> Result<(Vec<u8>, TechPackSummary), String> {
    let metrics = production_metrics::report(template)?;
    let sewing = audit::report(template)?;
    let t = |en: &'static str| tr(language, en);
    let cm = |m: f64| format!("{:.1}", m * 100.);
    let outlines = template
        .panels
        .iter()
        .map(rings)
        .collect::<Result<Vec<_>, _>>()?;
    let fabric_name = |id: &str| {
        template
            .fabrics
            .iter()
            .find(|f| f.id == id)
            .map_or_else(|| id.to_string(), |f| f.name.clone())
    };
    let piece = |id: &str| {
        template.panels.iter().position(|p| p.id == id).map_or_else(
            || id.to_string(),
            |i| format!("{} {}", i + 1, template.panels[i].name),
        )
    };

    let mut doc = Doc {
        language,
        done: vec![],
        canvas: Canvas::new(PAGE),
        y: TOP,
    };
    doc.line(7., true, BLACK, &fit(&template.name, WIDTH, 7.));
    doc.line(
        3.4,
        false,
        GREY,
        &format!(
            "{} · {}: {} · {}: {}",
            t("Tech pack"),
            t("Pieces"),
            template.panels.len(),
            t("Seams"),
            template.seams.len()
        ),
    );
    doc.y += 3.;
    overview(&mut doc, template, &outlines);
    doc.break_page();
    doc.line(
        2.4,
        false,
        GREY,
        t("Net quantities: one of each piece as drawn, without seam allowance, waste or shrinkage. Cut: pieces as drawn + mirrored; fold: laid on the fold."),
    );

    let pieces: Vec<Vec<String>> = template
        .panels
        .iter()
        .zip(&metrics.panels)
        .zip(&outlines)
        .enumerate()
        .map(|(i, ((panel, m), rings))| {
            let (lo, hi) = bounds(&rings[0]);
            let size = hi - lo;
            let c = &panel.cutting;
            let mut cut = format!("{}+{}", c.right, c.left);
            if c.fold_edge.is_some() {
                cut.push(' ');
                cut.push_str(t("fold"));
            }
            vec![
                format!("{} {}", i + 1, panel.name),
                fabric_name(&panel.fabric),
                cut,
                format!("{} × {}", cm(size.x), cm(size.y)),
                format!("{:.4}", m.net_area_m2),
                cm(perimeter(&rings[0])),
                format!("{:.0}°", panel.grain_degrees),
            ]
        })
        .collect();
    doc.table(
        "Pieces",
        &[
            ("Piece", 50.),
            ("Fabric", 38.),
            ("Cut", 16.),
            ("Size (cm)", 30.),
            ("Area (m²)", 17.),
            ("Perimeter (cm)", 20.),
            ("Grain", 9.),
        ],
        &pieces,
    );

    let mut fabrics: Vec<Vec<String>> = metrics
        .fabrics
        .iter()
        .map(|f| {
            vec![
                f.fabric_name.clone(),
                format!("{:.0}", f.density_kg_m2 * 1000.),
                f.panel_count.to_string(),
                format!("{:.4}", f.net_area_m2),
                format!("{:.1}", f.mass_kg * 1000.),
            ]
        })
        .collect();
    fabrics.push(vec![
        t("Total").into(),
        String::new(),
        metrics.panel_count.to_string(),
        format!("{:.4}", metrics.net_area_m2),
        format!("{:.1}", metrics.mass_kg * 1000.),
    ]);
    doc.table(
        "Fabrics",
        &[
            ("Fabric", 80.),
            ("Density (g/m²)", 30.),
            ("Pieces", 20.),
            ("Area (m²)", 25.),
            ("Mass (g)", 25.),
        ],
        &fabrics,
    );

    let seams: Vec<Vec<String>> = sewing
        .seams
        .iter()
        .map(|s| {
            let side = |segments: &[audit::Segment]| {
                segments
                    .iter()
                    .map(|g| piece(&g.panel_id))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let lengths = s.lengths_m.unwrap_or([f64::NAN; 2]);
            let mut name = s.seam_id.clone();
            if template.seam_zippers.contains_key(&s.seam_id) {
                name = format!("{name} ({})", t("Zipper"));
            }
            vec![name, side(&s.a), side(&s.b), cm(lengths[0]), cm(lengths[1])]
        })
        .collect();
    doc.table(
        "Seams",
        &[
            ("Seam", 48.),
            ("Side A", 44.),
            ("Side B", 44.),
            ("Length A (cm)", 22.),
            ("Length B (cm)", 22.),
        ],
        &seams,
    );

    let mm = |m: f64| format!("{:.1} mm", m * 1000.);
    let trims: Vec<Vec<String>> = template
        .trims
        .iter()
        .map(|trim| {
            let (kind, spec) = match &trim.kind {
                TrimKind::Button { diameter_m, .. } => ("Button", format!("Ø {}", mm(*diameter_m))),
                TrimKind::Buttonhole {
                    start_m,
                    end_m,
                    width_m,
                } => (
                    "Buttonhole",
                    format!("{} × {}", mm(start_m.distance(*end_m)), mm(*width_m)),
                ),
                TrimKind::Zipper { path_m, width_m } => (
                    "Zipper",
                    format!("{} cm × {}", cm(length(path_m)), mm(*width_m)),
                ),
                TrimKind::Topstitch {
                    path_m,
                    rows,
                    spacing_m,
                } => (
                    "Topstitch",
                    format!("{} cm × {rows}, {}", cm(length(path_m)), mm(*spacing_m)),
                ),
                TrimKind::Piping { path_m, diameter_m } => (
                    "Piping",
                    format!("{} cm, Ø {}", cm(length(path_m)), mm(*diameter_m)),
                ),
                TrimKind::Fray {
                    path_m, length_m, ..
                } => (
                    "Fray",
                    format!("{} cm, {}", cm(length(path_m)), mm(*length_m)),
                ),
                TrimKind::Object { name, scale, .. } => ("Object", format!("{name} × {scale:.2}")),
            };
            vec![trim.id.clone(), t(kind).into(), piece(&trim.panel_id), spec]
        })
        .collect();
    doc.table(
        "Trims",
        &[
            ("Trims", 45.),
            ("Type", 30.),
            ("Piece", 50.),
            ("Specification", 55.),
        ],
        &trims,
    );

    let Doc {
        mut done, canvas, ..
    } = doc;
    done.push(canvas);
    let total = done.len();
    let pages: Vec<(DVec2, Vec<u8>)> = done
        .into_iter()
        .enumerate()
        .map(|(i, mut canvas)| {
            canvas.text(
                DVec2::new(LEFT, 290.),
                2.4,
                false,
                GREY,
                &format!(
                    "{} · {} {} {} {total}",
                    fit(&template.name, 120., 2.4),
                    t("page"),
                    i + 1,
                    t("of")
                ),
            );
            (PAGE, canvas.finish())
        })
        .collect();
    let title = format!("{} · {}", template.name, t("Tech pack"));
    Ok((
        write_pdf(&pages, &title),
        TechPackSummary {
            pages: total,
            pieces: template.panels.len(),
            fabrics: metrics.fabrics.len(),
            seams: sewing.seams.len(),
            trims: template.trims.len(),
        },
    ))
}
