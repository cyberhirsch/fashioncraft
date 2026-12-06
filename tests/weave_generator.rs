//! The weave generator on real output: maps are woven, written as PNG files, read back and
//! checked (tile period, band width, selvedges, metal threads), and woven bands are laid on
//! compiled garments and checked against the rest geometry (seam phase, curved edges).
use fashioncraft::{
    authoring::{self, Command},
    garment::{
        GarmentTemplate,
        presets::{self, GarmentKind},
        woven::{
            self, Card, Draft, Fibre, MapAssets, Thread, WeaveMode, WeaveSpec, WovenBand,
            WrittenMaps,
        },
    },
};
use glam::DVec2;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fc-weave-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct Read {
    color: image::RgbImage,
    normal: image::RgbImage,
    roughness: image::GrayImage,
    metalness: image::GrayImage,
    occlusion: image::GrayImage,
    height: image::GrayImage,
    opacity: image::GrayImage,
}

/// Weave, write and read the files back: every check below is on what reached the disk.
fn woven(spec: &WeaveSpec, mode: WeaveMode, name: &str) -> (woven::WovenMaps, WrittenMaps, Read) {
    let maps = woven::generate(spec, mode).unwrap();
    let dir = folder(name);
    let written = woven::write_maps(&maps, &dir, name).unwrap();
    let open = |p: &PathBuf| image::open(p).unwrap();
    let read = Read {
        color: open(&written.color).to_rgb8(),
        normal: open(&written.normal).to_rgb8(),
        roughness: open(&written.roughness).to_luma8(),
        metalness: open(&written.metalness).to_luma8(),
        occlusion: open(&written.occlusion).to_luma8(),
        height: open(&written.height).to_luma8(),
        opacity: open(&written.opacity).to_luma8(),
    };
    for path in written.all() {
        assert_eq!(
            image::image_dimensions(path).unwrap(),
            (maps.size()[0], maps.size()[1]),
            "{}",
            path.display()
        );
    }
    (maps, written, read)
}

/// Wool without its stray hairs, for tests that read single pixels.
fn wool(rgb: [u8; 3]) -> Thread {
    bare(Thread::new(rgb, Fibre::Wool))
}

fn bare(thread: Thread) -> Thread {
    Thread {
        hairiness: Some(0.),
        ..thread
    }
}

/// A spec with every thread's stray hairs taken off.
fn hairless(mut spec: WeaveSpec) -> WeaveSpec {
    for thread in spec.warp.iter_mut().chain(&mut spec.weft) {
        thread.hairiness = Some(0.);
    }
    spec
}

/// Mean absolute difference between an image and itself shifted `dx` pixels along x (wrapping).
fn shift_difference(image: &image::RgbImage, dx: u32) -> f64 {
    let (w, h) = image.dimensions();
    let mut sum = 0.;
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (image.get_pixel(x, y), image.get_pixel((x + dx) % w, y));
            sum += (0..3)
                .map(|c| (f64::from(a[c]) - f64::from(b[c])).abs())
                .sum::<f64>();
        }
    }
    sum / f64::from(w * h * 3)
}

#[test]
fn an_endless_tile_is_one_period_of_the_draft_and_the_colour_sequences() {
    // Plain weave (period 2) with a three-colour weft and a two-colour warp: 6 picks by 2
    // warps repeat.
    let spec = WeaveSpec {
        threads_per_cm: 15.,
        warp: vec![wool([230, 220, 200]), wool([40, 60, 120])],
        weft: vec![
            wool([230, 220, 200]),
            wool([230, 220, 200]),
            wool([160, 30, 30]),
        ],
        draft: Draft::Plain,
        irregularity: 0.,
        cover: 0.94,
    };
    let (maps, _, read) = woven(&spec, WeaveMode::Endless, "tile");
    assert_eq!(maps.threads, [6, 2]);
    // An uneven weave takes the repeat until it spans 32 threads each way.
    let uneven = WeaveSpec {
        irregularity: 0.5,
        ..spec.clone()
    };
    assert_eq!(
        woven::generate(&uneven, WeaveMode::Endless)
            .unwrap()
            .threads,
        [36, 32]
    );
    // 15 threads/cm is a 0.667 mm pitch: 0.1 mm a pixel would be 7 pixels a thread, and the
    // twist needs 12.
    assert_eq!(maps.px_per_thread, 12);
    assert!((maps.mm_per_px - 0.0556).abs() < 1e-3, "{}", maps.mm_per_px);
    assert_eq!(read.color.dimensions(), (6 * 12, 2 * 12));
    // Coarser thread is drawn at 0.1 mm a pixel.
    let coarse = WeaveSpec {
        threads_per_cm: 5.,
        ..spec.clone()
    };
    let coarse = woven::generate(&coarse, WeaveMode::Endless).unwrap();
    assert_eq!((coarse.px_per_thread, coarse.mm_per_px), (20, 0.1));
    assert!((maps.repeat_mm[0] - 4.0).abs() < 1e-9 && (maps.repeat_mm[1] - 4. / 3.).abs() < 1e-9);
    // No shorter period along the warp: shifting by 2 or 3 picks changes the picture.
    assert!(shift_difference(&read.color, 2 * 12) > 3.);
    assert!(shift_difference(&read.color, 3 * 12) > 3.);
    assert_eq!(shift_difference(&read.color, 6 * 12), 0.);
    // The tile joins itself: the step across its right and bottom edges is no larger than the
    // largest step between neighbouring pixels inside.
    let (w, h) = read.height.dimensions();
    let at = |x: u32, y: u32| i32::from(read.height.get_pixel(x % w, y % h)[0]);
    let inside = (0..h)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .map(|(x, y)| (at(x, y) - at(x + 1, y)).abs())
        .max()
        .unwrap();
    let wrap = (0..h)
        .map(|y| (at(w - 1, y) - at(0, y)).abs())
        .max()
        .unwrap();
    assert!(wrap <= inside, "wrap {wrap} > inside {inside}");
    let inside = (0..w)
        .flat_map(|x| (0..h - 1).map(move |y| (x, y)))
        .map(|(x, y)| (at(x, y) - at(x, y + 1)).abs())
        .max()
        .unwrap();
    let wrap = (0..w)
        .map(|x| (at(x, h - 1) - at(x, 0)).abs())
        .max()
        .unwrap();
    assert!(wrap <= inside, "wrap {wrap} > inside {inside}");
    // Floats are rounded: the normal map leans both ways along x and y, and is flat on average.
    let mean =
        |c: usize| read.normal.pixels().map(|p| f64::from(p[c])).sum::<f64>() / f64::from(w * h);
    assert!((mean(0) - 127.5).abs() < 3. && (mean(1) - 127.5).abs() < 3.);
    assert!(read.normal.pixels().any(|p| p[0] < 100) && read.normal.pixels().any(|p| p[0] > 155));
    assert!(mean(2) > 150.);
}

#[test]
fn twill_and_satin_repeat_over_their_shafts() {
    let two = |draft| WeaveSpec {
        threads_per_cm: 20.,
        warp: vec![wool([30, 50, 110])],
        weft: vec![wool([230, 220, 200])],
        draft,
        irregularity: 0.,
        cover: 0.94,
    };
    let (twill, _, read) = woven(
        &two(Draft::Twill {
            over: 2,
            under: 1,
            s: false,
        }),
        WeaveMode::Endless,
        "twill",
    );
    assert_eq!(twill.threads, [3, 3]);
    // Two thirds of a 2/1 twill's face is warp: more blue than cream.
    let blue = read.color.pixels().filter(|p| p[2] > p[0]).count() as f64;
    let share = blue / f64::from(read.color.width() * read.color.height());
    assert!(share > 0.5 && share < 0.8, "{share}");
    let (satin, _, _) = woven(
        &two(Draft::Satin { shafts: 5, step: 2 }),
        WeaveMode::Endless,
        "satin",
    );
    assert_eq!(satin.threads, [5, 5]);
    assert!(
        woven::generate(
            &two(Draft::Satin { shafts: 6, step: 2 }),
            WeaveMode::Endless
        )
        .is_err()
    );
    assert!(
        woven::generate(
            &two(Draft::Twill {
                over: 0,
                under: 2,
                s: false
            }),
            WeaveMode::Endless
        )
        .is_err()
    );
}

#[test]
fn a_band_is_its_width_times_the_density_in_threads_with_two_selvedges() {
    let spec = hairless(woven::example("supplementary_weft").unwrap());
    assert_eq!(spec.threads_per_cm, 15.);
    let (maps, _, read) = woven(&spec, WeaveMode::Band { width_mm: 30. }, "band");
    // 3 cm at 15 threads/cm: 45 warp threads, each 12 pixels.
    assert_eq!(maps.threads[1], 45);
    let (w, h) = read.color.dimensions();
    assert_eq!(h, 45 * maps.px_per_thread);
    assert!((f64::from(h) * maps.mm_per_px - 30.).abs() < 1e-9);
    assert!((maps.repeat_mm[1] - 30.).abs() < 1e-9);
    // It repeats along its length over the pattern (16 picks; even, so the ground fits),
    // taken twice because the weave is uneven.
    assert_eq!(maps.threads[0], 32);
    assert_eq!(w, 32 * maps.px_per_thread);
    // Selvedges: the relief falls away at both long edges, where the weft turns…
    let row_mean = |y: u32| {
        (0..w)
            .map(|x| f64::from(read.height.get_pixel(x, y)[0]))
            .sum::<f64>()
            / f64::from(w)
    };
    let middle = row_mean(h / 2 + maps.px_per_thread / 2);
    assert!(middle > 60., "{middle}");
    for y in [0, h - 1] {
        assert!(
            row_mean(y) < 0.45 * middle,
            "row {y}: {} vs {middle}",
            row_mean(y)
        );
    }
    // …and the outermost warp on each side is plain ground: no pattern thread reaches it.
    let ppt = maps.px_per_thread;
    let gold_in = |rows: std::ops::Range<u32>| {
        rows.flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| read.metalness.get_pixel(x, y)[0] == 255)
            .count()
    };
    assert_eq!(gold_in(0..ppt), 0);
    assert_eq!(gold_in(h - ppt..h), 0);
    assert!(gold_in(ppt..h - ppt) > 500);
    // An endless fabric has no selvedge: the band's second row is far lower than its own.
    let (_, _, endless) = woven(&spec, WeaveMode::Endless, "band-endless");
    let first = (0..endless.height.width())
        .map(|x| f64::from(endless.height.get_pixel(x, 1)[0]))
        .sum::<f64>()
        / f64::from(endless.height.width());
    assert!(
        first > 5. && row_mean(1) < 0.65 * first,
        "{} vs {first}",
        row_mean(1)
    );
    assert!(woven::generate(&spec, WeaveMode::Band { width_mm: 1. }).is_err());
}

#[test]
fn gold_floats_are_metal_and_glossy_and_wool_is_neither() {
    let spec = hairless(woven::example("supplementary_weft").unwrap());
    let Draft::SupplementaryWeft { pattern, thread } = &spec.draft else {
        panic!("the example is a supplementary weft");
    };
    assert_eq!(thread.fibre, Fibre::Gold);
    let (maps, _, read) = woven(&spec, WeaveMode::Endless, "gold");
    let ppt = maps.px_per_thread;
    let (mut gold, mut wool_px) = (0, 0);
    for (r, row) in pattern.iter().enumerate() {
        for (c, cell) in row.chars().enumerate() {
            // The middle of the crossing: on the float that lies on top there.
            let (x, y) = (c as u32 * ppt + ppt / 2, r as u32 * ppt + ppt / 2);
            let metal = read.metalness.get_pixel(x, y)[0];
            let rough = read.roughness.get_pixel(x, y)[0];
            let rgb = read.color.get_pixel(x, y);
            if cell == '#' {
                gold += 1;
                assert_eq!(metal, 255, "pattern crossing {c},{r}");
                assert!(rough < 90, "gold is glossy: {rough}");
                assert!(rgb[0] > rgb[2] + 40, "gold colour: {rgb:?}");
            } else {
                wool_px += 1;
                assert_eq!(metal, 0, "ground crossing {c},{r}");
                assert!(rough > 200, "wool is matt: {rough}");
            }
        }
    }
    assert!(gold > 40 && wool_px > 40);
    // Ends of floats are darker in the occlusion map than their middles.
    let top = read.occlusion.pixels().map(|p| p[0]).max().unwrap();
    let low = read.occlusion.pixels().map(|p| p[0]).min().unwrap();
    assert!(top > 230 && low < 110, "{low}..{top}");
}

#[test]
fn tablet_cards_show_their_holes_in_turn_and_come_back_round() {
    let (red, cream) = ([150, 30, 30], [230, 220, 200]);
    let spec = WeaveSpec {
        threads_per_cm: 10.,
        warp: vec![wool(red), wool(cream)],
        weft: vec![wool(red)],
        draft: Draft::Tablet {
            cards: vec![
                Card {
                    holes: [0, 0, 1, 1],
                    z: false,
                },
                Card {
                    holes: [1, 1, 0, 0],
                    z: true,
                },
            ],
            // Three forward turns do not bring a card round: the repeat is four times as long.
            turns: "FFF".into(),
        },
        irregularity: 0.5,
        cover: 0.94,
    };
    let (maps, _, read) = woven(&spec, WeaveMode::Band { width_mm: 6. }, "tablet");
    assert_eq!(maps.threads, [36, 6]);
    let ppt = maps.px_per_thread;
    // Card 0 (second cord: the first is a selvedge, also card 0) shows holes 1, 2, 3, 0, …:
    // red, cream, cream, red.
    let cord = |card: u32, pick: u32| {
        let p = read
            .color
            .get_pixel(pick * ppt + ppt / 2, card * ppt + ppt / 2);
        p[1] > 120
    };
    let seen: Vec<bool> = (0..8).map(|p| cord(2, p)).collect();
    assert_eq!(seen, [false, true, true, false, false, true, true, false]);
    // The Z card beside it turns its holes the other way round.
    let z: Vec<bool> = (0..4).map(|p| cord(3, p)).collect();
    assert_eq!(z, [false, false, true, true]);
    assert!(read.metalness.pixels().all(|p| p[0] == 0));
    let bad = WeaveSpec {
        draft: Draft::Tablet {
            cards: vec![Card {
                holes: [0, 1, 2, 3],
                z: false,
            }],
            turns: "F".into(),
        },
        ..spec
    };
    assert!(
        woven::generate(&bad, WeaveMode::Endless).is_err(),
        "hole past the warp"
    );
}

#[test]
fn a_black_and_white_image_becomes_the_pattern() {
    let dir = folder("pattern");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("motif.png");
    let mut image = image::GrayImage::from_pixel(4, 2, image::Luma([255]));
    image.put_pixel(1, 0, image::Luma([0]));
    image.put_pixel(2, 1, image::Luma([10]));
    image.save(&path).unwrap();
    assert_eq!(woven::pattern_from_image(&path).unwrap(), [".#..", "..#."]);
}

/// The basic dress (front and back sewn at both sides) with a band along both hems.
fn dress_with_hem_bands(curved: bool) -> (GarmentTemplate, WeaveSpec) {
    let mut template = presets::basic(GarmentKind::Dress, 2);
    if curved {
        for panel in &mut template.panels {
            let polygon = panel.polygon.as_mut().unwrap();
            // The hem runs from (0.94, 1.08) to (0.06, 1.08): bow it down by 6 cm.
            polygon.curves.insert(
                "hem".into(),
                [DVec2::new(0.70, 1.16), DVec2::new(0.30, 1.16)],
            );
        }
    }
    let spec = woven::example("supplementary_weft").unwrap();
    let maps = woven::generate(&spec, WeaveMode::Band { width_mm: 30. }).unwrap();
    for panel in ["front", "back"] {
        let assets = MapAssets {
            color: format!("{panel}_color"),
            normal: format!("{panel}_normal"),
            roughness: format!("{panel}_roughness"),
            metalness: format!("{panel}_metal"),
            occlusion: format!("{panel}_ao"),
            height: format!("{panel}_height"),
            opacity: format!("{panel}_opacity"),
        };
        let band = WovenBand::new(
            format!("band_{panel}"),
            panel.into(),
            "hem".into(),
            spec.clone(),
            &maps,
            assets,
        );
        let edit = authoring::apply(&template, Command::WovenBand { band }).unwrap();
        assert!(!edit.reset_simulation, "a band is a look: the drape stays");
        template = edit.template;
    }
    (template, spec)
}

#[test]
fn a_band_continues_its_phase_across_a_sewn_seam() {
    let (template, _) = dress_with_hem_bands(false);
    let garment = template.compile().unwrap();
    let paths = woven::band_paths(&template, &garment);
    assert_eq!(paths.len(), 2);
    let (front, back) = (&paths[0], &paths[1]);
    assert!((front.length() - 0.88).abs() < 1e-9 && (back.length() - 0.88).abs() < 1e-9);
    // The hems meet at the side seams. The first band starts at 0 along its edge; where its
    // end corner is sewn to the other hem's corner, that hem takes up the same coordinate and
    // carries it on in the same sense round the body.
    let sewn_corner = |v: usize| {
        garment
            .seams
            .iter()
            .flat_map(|s| &s.pairs)
            .find_map(|pair| {
                let at = |side: &[(usize, f64); 2]| {
                    side.iter().find(|(_, w)| *w > 0.999).map(|(i, _)| *i)
                };
                match (at(&pair[0]), at(&pair[1])) {
                    (Some(a), Some(b)) if a == v => Some(b),
                    (Some(a), Some(b)) if b == v => Some(a),
                    _ => None,
                }
            })
    };
    assert_eq!((front.phase, front.sense), (0., 1.));
    let ends = [
        (0., front.vertices[0]),
        (front.length(), *front.vertices.last().unwrap()),
    ];
    let mut joined = 0;
    for (s, corner) in ends {
        let Some(partner) = sewn_corner(corner) else {
            continue;
        };
        let s_back = if back.vertices[0] == partner {
            0.
        } else {
            assert_eq!(*back.vertices.last().unwrap(), partner);
            back.length()
        };
        let (u_front, u_back) = (front.along(s), back.along(s_back));
        if (u_front - u_back).abs() < 1e-12 {
            joined += 1;
            // Walking on past the seam, the coordinate keeps growing (or shrinking) as before.
            let towards = if s == 0. { -front.sense } else { front.sense };
            let inward = if s_back == 0. {
                back.sense
            } else {
                -back.sense
            };
            assert_eq!(towards, inward);
        }
    }
    assert!(
        joined >= 1,
        "no hem corner carries the phase across its seam"
    );
    // The same holds in what the renderer gets: faces at the seam corner show the same
    // coordinate along the band on both pieces.
    let field = woven::band_field(&template, &garment);
    let repeat = template.woven_bands[0].repeat_mm / 1000.;
    let corner_u = |panel: usize, vertex: usize| -> f32 {
        let range = &garment.panels[panel];
        range
            .triangles
            .clone()
            .find_map(|f| {
                let band = field[f]?;
                let k = garment.mesh.triangles[f]
                    .vertices
                    .iter()
                    .position(|v| *v == vertex)?;
                Some(band.corners[k][0])
            })
            .expect("a banded face at the corner")
    };
    let (s, corner) = ends
        .into_iter()
        .find(|(s, c)| {
            sewn_corner(*c).is_some_and(|p| {
                let s_back = if back.vertices[0] == p {
                    0.
                } else {
                    back.length()
                };
                (front.along(*s) - back.along(s_back)).abs() < 1e-12
            })
        })
        .unwrap();
    let partner = sewn_corner(corner).unwrap();
    let (u_a, u_b) = (corner_u(front.panel, corner), corner_u(back.panel, partner));
    assert!((u_a - u_b).abs() < 1e-5, "{u_a} vs {u_b}");
    assert!((f64::from(u_a) - front.along(s) / repeat).abs() < 1e-5);
}

#[test]
fn a_band_follows_a_curved_edge_at_constant_distance() {
    let (template, _) = dress_with_hem_bands(true);
    let garment = template.compile().unwrap();
    let field = woven::band_field(&template, &garment);
    let band = &template.woven_bands[0];
    let (width, repeat) = (band.width_mm / 1000., band.repeat_mm / 1000.);
    // The edge as the pattern has it (not as the mesh sampled it), finely subdivided.
    let polygon = template.panels[0].polygon.as_ref().unwrap();
    let edge = polygon.edges.iter().position(|e| e == "hem").unwrap();
    let outline = polygon.edge_points(edge).unwrap();
    assert!(outline.len() > 4, "the hem is a curve");
    let bow = outline.iter().map(|p| p.y).fold(f64::MIN, f64::max);
    assert!(bow > 1.08 + 0.03, "the hem bows down: {bow}");
    let distance = |p: DVec2| {
        outline
            .windows(2)
            .map(|w| {
                let ab = w[1] - w[0];
                let t = ((p - w[0]).dot(ab) / ab.length_squared()).clamp(0., 1.);
                p.distance(w[0] + ab * t)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let range = &garment.panels[0];
    let (mut banded, mut inside, mut on_edge) = (0, 0, 0);
    let (mut u_min, mut u_max) = (f32::MAX, f32::MIN);
    for face in range.triangles.clone() {
        let corners = garment.mesh.triangles[face]
            .vertices
            .map(|v| garment.mesh.uv[v]);
        let nearest = corners
            .iter()
            .map(|c| distance(*c))
            .fold(f64::INFINITY, f64::min);
        match field[face] {
            Some(shown) => {
                banded += 1;
                assert_eq!(shown.band, 0);
                for (corner, [u, v]) in corners.iter().zip(shown.corners) {
                    // Across the band is the distance to the curve, whatever its bend; the mesh
                    // samples the curve by chords, so allow their sag.
                    let d = distance(*corner);
                    assert!((f64::from(v) * width - d).abs() < 5e-4, "{v} vs {d}");
                    if d < 1e-9 {
                        on_edge += 1;
                    }
                    if v <= 1. {
                        inside += 1;
                        (u_min, u_max) = (u_min.min(u), u_max.max(u));
                    }
                }
            }
            // A face left out has no corner within the band.
            None => assert!(nearest >= width - 5e-4, "{nearest}"),
        }
    }
    assert!(
        banded > 20 && inside > 20 && on_edge > 10,
        "{banded} {inside} {on_edge}"
    );
    // Along the band is the arc length of the curve: longer than the straight hem's 88 cm.
    let length: f64 = outline.windows(2).map(|w| w[0].distance(w[1])).sum();
    assert!(length > 0.885, "{length}");
    assert!(f64::from(u_min) >= -1e-4 && f64::from(u_max) <= length / repeat + 1e-4);
    assert!(f64::from(u_max - u_min) > 0.95 * length / repeat);
}

#[test]
fn bands_and_woven_fabrics_are_looks_saved_with_the_garment() {
    let (template, spec) = dress_with_hem_bands(false);
    let before = presets::basic(GarmentKind::Dress, 2);
    assert!(authoring::same_physics(&before, &template));
    // The document round trip keeps the bands; an old document has none.
    let json = serde_json::to_string(&template).unwrap();
    let back: GarmentTemplate = serde_json::from_str(&json).unwrap();
    assert_eq!(back.woven_bands, template.woven_bands);
    assert!(!serde_json::to_string(&before).unwrap().contains("woven_"));
    // Editing the outline needs no band to be removed first: it is laid again from the new
    // rest geometry.
    let moved = authoring::apply(
        &template,
        Command::WovenBand {
            band: WovenBand {
                width_mm: 50.,
                ..template.woven_bands[0].clone()
            },
        },
    )
    .unwrap()
    .template;
    assert_eq!(moved.woven_bands.len(), 2, "the same id replaces the band");
    let wide = woven::band_field(&moved, &moved.compile().unwrap());
    let narrow = woven::band_field(&template, &template.compile().unwrap());
    let count = |f: &[Option<woven::FaceBand>]| f.iter().flatten().filter(|b| b.band == 0).count();
    assert!(count(&wide) > count(&narrow));
    // A band on an edge the piece does not have is refused; removing works once.
    let stray = WovenBand {
        id: "stray".into(),
        edge: "no-such-edge".into(),
        ..template.woven_bands[0].clone()
    };
    assert!(authoring::apply(&template, Command::WovenBand { band: stray }).is_err());
    let removed = authoring::apply(
        &template,
        Command::RemoveWovenBand {
            id: "band_front".into(),
        },
    )
    .unwrap()
    .template;
    assert_eq!(removed.woven_bands.len(), 1);
    assert!(
        authoring::apply(
            &removed,
            Command::RemoveWovenBand {
                id: "band_front".into()
            }
        )
        .is_err()
    );
    // A woven fabric: the maps in the texture slots, one repeat the size of the tile.
    let maps = woven::generate(&spec, WeaveMode::Endless).unwrap();
    let dir = folder("fabric");
    let written = woven::write_maps(&maps, &dir, "cloth").unwrap();
    let mut ids = vec![];
    let assets = MapAssets::register(&written, |path| {
        ids.push(path);
        format!("woven_{}", ids.len())
    });
    assert_eq!(ids.len(), 7);
    let fabric = template.fabrics[0].id.clone();
    let appearance = woven::fabric_appearance(None, &spec, &maps, &assets);
    let texture = appearance.texture.clone().unwrap();
    assert_eq!(
        (texture.width_mm, texture.height_mm),
        (maps.repeat_mm[0], maps.repeat_mm[1])
    );
    assert_eq!(texture.metalness_asset_id.as_deref(), Some("woven_4"));
    assert_eq!(appearance.color_srgb, [255; 3]);
    let edit = authoring::apply(
        &template,
        Command::WovenFabric {
            fabric: fabric.clone(),
            appearance,
            spec: spec.clone(),
        },
    )
    .unwrap();
    assert!(!edit.reset_simulation);
    assert_eq!(edit.template.woven_fabrics.get(&fabric), Some(&spec));
    edit.template.compile().unwrap();
}

/// Mean of an image's pixels where `keep` says so.
fn mean_where(image: &image::GrayImage, keep: impl Fn(u32, u32) -> bool) -> f64 {
    let (mut sum, mut n) = (0., 0.);
    for (x, y, p) in image.enumerate_pixels() {
        if keep(x, y) {
            sum += f64::from(p[0]);
            n += 1.;
        }
    }
    sum / f64::max(n, 1.)
}

#[test]
fn threads_show_their_twist_in_height_occlusion_and_colour() {
    // A long warp float (satin) of one even thread: across its middle line, the twist's
    // grooves come and go along it.
    let spec = WeaveSpec {
        threads_per_cm: 5.,
        warp: vec![wool([200, 60, 60])],
        weft: vec![wool([200, 60, 60])],
        draft: Draft::Satin { shafts: 8, step: 3 },
        irregularity: 0.,
        cover: 0.9,
    };
    let (maps, _, read) = woven(&spec, WeaveMode::Endless, "twist");
    let ppt = maps.px_per_thread;
    assert_eq!(ppt, 20);
    // Along the middle of the first warp, away from the float's ends: find its float.
    let y = ppt / 2;
    let line = |image: &image::GrayImage| -> Vec<f64> {
        (0..image.width())
            .map(|x| f64::from(image.get_pixel(x, y)[0]))
            .collect()
    };
    let (height, occlusion) = (line(&read.height), line(&read.occlusion));
    // Grooves: the height along the thread's ridge line dips several times, and the
    // occlusion with it.
    let dips = |v: &[f64]| {
        let top = v.iter().cloned().fold(0., f64::max);
        (1..v.len() - 1)
            .filter(|&i| {
                v[i] < v[i - 1] && v[i] <= v[i + 1] && v[i] < 0.9 * top && v[i] > 0.35 * top
            })
            .count()
    };
    assert!(
        dips(&height) >= 6,
        "{} grooves in the height",
        dips(&height)
    );
    assert!(
        dips(&occlusion) >= 6,
        "{} grooves in the occlusion",
        dips(&occlusion)
    );
    // The grooves slant across the thread: the height a quarter of the way across leads or
    // lags the middle line's, so the two lines differ where both are on the float.
    let off: Vec<f64> = (0..read.height.width())
        .map(|x| f64::from(read.height.get_pixel(x, y - ppt / 5)[0]))
        .collect();
    let lagged = height
        .iter()
        .zip(&off)
        .filter(|(a, b)| (**a - **b).abs() > 12.)
        .count();
    assert!(lagged > height.len() / 5, "{lagged}");
    // Gold wound round its core is grooved too, and stays metal in the grooves.
    let gold = WeaveSpec {
        warp: vec![Thread::new([212, 168, 62], Fibre::Gold)],
        ..spec.clone()
    };
    let (_, _, gold) = woven(&gold, WeaveMode::Endless, "twist-gold");
    assert!(dips(&line(&gold.height)) >= 8);
    assert!(mean_where(&gold.metalness, |_, yy| yy == y) > 170.);
}

#[test]
fn irregular_threads_have_slubs_and_an_even_weave_has_none() {
    let spec = |irregularity| WeaveSpec {
        threads_per_cm: 8.,
        warp: vec![wool([230, 220, 200]); 8],
        weft: vec![wool([60, 60, 70]); 8],
        draft: Draft::Plain,
        irregularity,
        cover: 0.84,
    };
    // How much of each crossing its float covers, crossing by crossing.
    let cover_of = |name: &str, irregularity: f64| -> Vec<f64> {
        let (maps, _, read) = woven(&spec(irregularity), WeaveMode::Endless, name);
        let ppt = maps.px_per_thread;
        assert_eq!(
            maps.threads,
            if irregularity > 0. { [32, 32] } else { [8, 8] }
        );
        (0..64)
            .map(|k| {
                let (p, w) = (k % 8, k / 8);
                // Bright pixels are the float on top; the crossing thread shows lower and darker.
                mean_where(&read.height, |x, y| x / ppt == p && y / ppt == w)
            })
            .collect()
    };
    let spread = |v: &[f64]| {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    };
    let (even, uneven) = (cover_of("even", 0.), cover_of("uneven", 1.));
    assert!(
        spread(&uneven) > 2.5 * spread(&even) + 1.,
        "{} vs {}",
        spread(&uneven),
        spread(&even)
    );
    // Uneven or not, the tile still joins itself.
    let (_, _, read) = woven(&spec(1.), WeaveMode::Endless, "uneven-wrap");
    let (w, h) = read.height.dimensions();
    let at = |x: u32, y: u32| i32::from(read.height.get_pixel(x % w, y % h)[0]);
    let inside = (0..h)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .map(|(x, y)| (at(x, y) - at(x + 1, y)).abs())
        .max()
        .unwrap();
    let wrap = (0..h)
        .map(|y| (at(w - 1, y) - at(0, y)).abs())
        .max()
        .unwrap();
    assert!(wrap <= inside, "wrap {wrap} > inside {inside}");
}

#[test]
fn an_open_weave_has_holes_in_its_opacity_map_and_a_packed_one_has_none() {
    let spec = |cover| WeaveSpec {
        threads_per_cm: 6.,
        warp: vec![wool([230, 220, 200])],
        weft: vec![wool([230, 220, 200])],
        draft: Draft::Plain,
        irregularity: 0.,
        cover,
    };
    let holes = |name: &str, cover: f64| -> (f64, Read) {
        let (_, _, read) = woven(&spec(cover), WeaveMode::Endless, name);
        // A thread's edge is soft, so a pixel is open where less than half of it is covered.
        let open = read.opacity.pixels().filter(|p| p[0] < 128).count() as f64;
        (
            open / f64::from(read.opacity.width() * read.opacity.height()),
            read,
        )
    };
    // Threads half as wide as their spacing leave a quarter of the cloth open.
    let (gauze, read) = holes("gauze", 0.5);
    assert!((gauze - 0.25).abs() < 0.03, "{gauze}");
    // The holes are where no thread is: no height, and the middle of a crossing is covered.
    for (x, y, p) in read.opacity.enumerate_pixels() {
        if p[0] == 0 {
            assert_eq!(read.height.get_pixel(x, y)[0], 0);
        }
    }
    assert!(read.opacity.get_pixel(8, 8)[0] == 255);
    let (packed, _) = holes("packed", 1.);
    assert_eq!(packed, 0.);
    // An open weave's fabric is cut away at its holes; a packed one is left whole.
    let assets = |written: &WrittenMaps| {
        let mut n = 0;
        MapAssets::register(written, |_| {
            n += 1;
            format!("a{n}")
        })
    };
    for (cover, cut) in [(0.6, true), (0.9, false)] {
        let (maps, written, _) = woven(&spec(cover), WeaveMode::Endless, "cut");
        let look = woven::fabric_appearance(None, &spec(cover), &maps, &assets(&written));
        assert_eq!(
            look.texture.unwrap().opacity_asset_id.is_some(),
            cut,
            "cover {cover}"
        );
    }
}

#[test]
fn a_space_dyed_plied_thread_changes_colour_along_its_length_and_ply_by_ply() {
    let spec = woven::example("variegated").unwrap();
    let yarn = &spec.warp[0];
    assert_eq!((yarn.plies.len(), yarn.dyed.len()), (2, 4));
    // Five colours of 24 mm: the tile is lengthened to one whole dye cycle, 120 mm.
    let (maps, _, read) = woven(&spec, WeaveMode::Endless, "variegated");
    assert!((maps.repeat_mm[0] - 120.).abs() < 1e-6 && (maps.repeat_mm[1] - 120.).abs() < 1e-6);
    assert_eq!(maps.threads, [72, 72]);
    // Every dye colour shows somewhere, as the dominant hue of some crossings.
    let ppt = maps.px_per_thread;
    let nearest = |rgb: [u8; 3]| -> usize {
        let dyes: Vec<[u8; 3]> = std::iter::once(yarn.color_srgb)
            .chain(yarn.dyed.iter().copied())
            .collect();
        (0..dyes.len())
            .min_by_key(|&k| {
                (0..3)
                    .map(|c| (i32::from(dyes[k][c]) - i32::from(rgb[c])).pow(2))
                    .sum::<i32>()
            })
            .unwrap()
    };
    let mut seen = [0usize; 5];
    // Along one warp thread (its float middles, every other pick), the colour moves on.
    let mut along = vec![];
    for p in 0..72u32 {
        for w in 0..72u32 {
            let px = read.color.get_pixel(p * ppt + ppt / 2, w * ppt + ppt / 2);
            let k = nearest([px[0], px[1], px[2]]);
            seen[k] += 1;
            if w == 0 && p % 2 == 0 {
                along.push(k);
            }
        }
    }
    assert!(seen.iter().all(|n| *n > 100), "{seen:?}");
    along.dedup();
    assert!(
        along.len() >= 4,
        "one thread runs through its colours: {along:?}"
    );
    // A thread that is only plied (a marl) shows its plies' colours side by side on a float.
    let marl = WeaveSpec {
        threads_per_cm: 5.,
        warp: vec![bare(Thread::variegated(
            [20, 20, 20],
            Fibre::Wool,
            vec![[240, 240, 240]],
            vec![],
            40.,
        ))],
        weft: vec![wool([120, 120, 120])],
        draft: Draft::Satin { shafts: 8, step: 3 },
        irregularity: 0.,
        cover: 0.9,
    };
    let (maps, _, read) = woven(&marl, WeaveMode::Endless, "marl");
    assert_eq!(maps.threads, [8, 8], "no dye, no lengthened tile");
    let y = maps.px_per_thread / 2;
    let row: Vec<bool> = (0..read.color.width())
        .map(|x| read.color.get_pixel(x, y)[0] > 110)
        .collect();
    let changes = row.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(
        changes >= 6,
        "black and white plies alternate along the float: {changes}"
    );
    assert!(
        woven::generate(
            &WeaveSpec {
                warp: vec![Thread::variegated(
                    [0; 3],
                    Fibre::Wool,
                    vec![],
                    vec![[9; 3]],
                    1.
                )],
                ..marl
            },
            WeaveMode::Endless
        )
        .is_err()
    );
}

#[test]
fn a_draft_grid_weaves_any_lift_pattern_and_the_presets_are_grids() {
    let cloth = |draft| WeaveSpec {
        threads_per_cm: 10.,
        warp: vec![wool([230, 220, 200])],
        weft: vec![wool([30, 40, 110])],
        draft,
        irregularity: 0.,
        cover: 0.9,
    };
    let grid = |rows: &[&str]| Draft::Grid {
        lift: rows.iter().map(|r| r.to_string()).collect(),
    };
    // The grid of plain weave weaves exactly what the plain draft does.
    let (_, _, plain) = woven(&cloth(Draft::Plain), WeaveMode::Endless, "grid-plain");
    let (_, _, same) = woven(
        &cloth(grid(&["#.", ".#"])),
        WeaveMode::Endless,
        "grid-as-plain",
    );
    assert_eq!(plain.color.as_raw(), same.color.as_raw());
    assert_eq!(plain.height.as_raw(), same.height.as_raw());
    // At every crossing of a grid the thread on top is the one the grid names: cream warp at
    // `#`, blue weft at `.`.
    let check = |name: &str, spec: &WeaveSpec| {
        let Draft::Grid { lift } = &spec.draft else {
            panic!("{name} is a draft grid");
        };
        // Even and hairless, the tile is one repeat of the grid.
        let spec = &WeaveSpec {
            irregularity: 0.,
            ..hairless(spec.clone())
        };
        let (maps, _, read) = woven(spec, WeaveMode::Endless, name);
        assert_eq!(maps.threads, [lift[0].len(), lift.len()], "{name}");
        let ppt = maps.px_per_thread;
        for (w, row) in lift.iter().enumerate() {
            for (p, cell) in row.chars().enumerate() {
                let px = read
                    .color
                    .get_pixel(p as u32 * ppt + ppt / 2, w as u32 * ppt + ppt / 2);
                assert_eq!(
                    px[0] > px[2],
                    cell == '#',
                    "{name} at pick {p}, warp {w}: {px:?}"
                );
            }
        }
        lift.clone()
    };
    let basket = check("basket", &woven::example("basket").unwrap());
    assert_eq!(basket, ["##..", "##..", "..##", "..##"]);
    check("rib", &woven::example("rib").unwrap());
    // Herringbone: a 2/2 twill whose diagonal turns back half way across the repeat.
    let herringbone = check("herringbone", &woven::example("herringbone").unwrap());
    assert_eq!(herringbone.len(), 16);
    let step = |a: &str, b: &str| {
        (0..4)
            .find(|k| (0..4).all(|p| a.as_bytes()[(p + k) % 4] == b.as_bytes()[p]))
            .unwrap()
    };
    assert!(
        (0..7).all(|w| step(&herringbone[w], &herringbone[w + 1]) == 1),
        "rising"
    );
    assert!(
        (8..15).all(|w| step(&herringbone[w], &herringbone[w + 1]) == 3),
        "falling"
    );
    assert!(herringbone.iter().all(|r| r.matches('#').count() == 2));
    // Diamond twill is the same seen from either side of its points.
    let diamond = check("diamond", &woven::example("diamond_twill").unwrap());
    for w in 0..6 {
        for p in 0..6 {
            let at = |p: usize, w: usize| diamond[w % 6].as_bytes()[p % 6];
            assert_eq!(at(p, w), at(6 - p, w));
            assert_eq!(at(p, w), at(p, 6 - w));
        }
    }
    // Ragged or empty grids are refused; a grid also weaves a band.
    assert!(woven::generate(&cloth(grid(&["##.", "#."])), WeaveMode::Endless).is_err());
    assert!(woven::generate(&cloth(grid(&[])), WeaveMode::Endless).is_err());
    assert!(woven::generate(&cloth(grid(&["#?"])), WeaveMode::Endless).is_err());
    let band = woven::generate(
        &cloth(grid(&["##..", "##..", "..##", "..##"])),
        WeaveMode::Band { width_mm: 20. },
    )
    .unwrap();
    assert_eq!(band.threads, [4, 20]);
    for kind in woven::EXAMPLES {
        assert!(
            woven::example(kind).is_some() && !woven::example_label(kind).is_empty(),
            "{kind}"
        );
    }
}

#[test]
fn a_thread_sets_its_own_thickness_twist_and_sheen() {
    let cloth = |thread: Thread, cover: f64| WeaveSpec {
        threads_per_cm: 5.,
        warp: vec![thread.clone()],
        weft: vec![thread],
        draft: Draft::Plain,
        irregularity: 0.,
        cover,
    };
    let plain = wool([200, 190, 170]);
    // A thick thread covers more of an open cloth than a thin one.
    let open = |name: &str, thickness: f64| -> f64 {
        let thread = Thread {
            thickness,
            ..plain.clone()
        };
        let (_, _, read) = woven(&cloth(thread, 0.6), WeaveMode::Endless, name);
        read.opacity.pixels().filter(|p| p[0] < 128).count() as f64
            / f64::from(read.opacity.width() * read.opacity.height())
    };
    let (thin, normal, thick) = (open("thin", 0.5), open("normal", 1.), open("thick", 1.5));
    assert!(
        thin > normal + 0.1 && normal > thick + 0.1,
        "{thin} {normal} {thick}"
    );
    // The ridges of a Z twist lean like `/`, those of an S twist like `\`: the height
    // changes less along the ridges than across them.
    let lean = |name: &str, s_twist: bool| -> f64 {
        let thread = Thread {
            s_twist,
            ..plain.clone()
        };
        let (_, _, read) = woven(&cloth(thread, 1.), WeaveMode::Endless, name);
        let (w, h) = read.height.dimensions();
        let at = |x: u32, y: u32| f64::from(read.height.get_pixel(x % w, y % h)[0]);
        let (mut rising, mut falling) = (0., 0.);
        for y in 0..h {
            for x in 0..w {
                rising += (at(x, y + 1) - at(x + 1, y)).abs();
                falling += (at(x, y) - at(x + 1, y + 1)).abs();
            }
        }
        rising / falling
    };
    let (z, s) = (lean("z", false), lean("s", true));
    assert!(z < 0.9 && s > 1.1, "{z} {s}");
    // A tighter twist has more grooves along the thread.
    let grooves = |name: &str, twist: f64| -> f64 {
        let thread = Thread {
            twist,
            ..plain.clone()
        };
        let (maps, _, read) = woven(&cloth(thread, 1.), WeaveMode::Endless, name);
        let y = maps.px_per_thread / 2;
        let w = read.height.width();
        (0..w)
            .map(|x| {
                (f64::from(read.height.get_pixel(x, y)[0])
                    - f64::from(read.height.get_pixel((x + 1) % w, y)[0]))
                .abs()
            })
            .sum::<f64>()
            / f64::from(w)
    };
    let (loose, tight) = (grooves("loose", 0.5), grooves("tight", 2.));
    assert!(tight > 1.3 * loose, "{tight} vs {loose}");
    // No grooves at all: the thread is smooth along its length but for its rise and fall.
    let smooth = Thread {
        groove: Some(0.),
        ..plain.clone()
    };
    let (maps, _, read) = woven(&cloth(smooth, 1.), WeaveMode::Endless, "smooth");
    let y = maps.px_per_thread / 2;
    let steps = (0..read.height.width() - 1)
        .map(|x| {
            (i32::from(read.height.get_pixel(x, y)[0])
                - i32::from(read.height.get_pixel(x + 1, y)[0]))
            .abs()
        })
        .max()
        .unwrap();
    assert!(f64::from(steps) < 0.6 * 255., "{steps}");
    assert!(grooves("smooth-again", 1.) > 0.);
    // A thread's own roughness and metalness replace its fibre's.
    let foil = Thread {
        roughness: Some(0.1),
        metalness: Some(1.),
        ..plain.clone()
    };
    let (_, _, read) = woven(&cloth(foil, 1.), WeaveMode::Endless, "foil");
    assert!(read.metalness.pixels().all(|p| p[0] == 255));
    assert!(read.roughness.pixels().all(|p| p[0] < 40));
    // Silver is metal like gold; cotton is not, and is rougher than silk.
    let fibre = |name: &str, fibre: Fibre| {
        let (_, _, read) = woven(
            &cloth(bare(Thread::new([200, 200, 205], fibre)), 1.),
            WeaveMode::Endless,
            name,
        );
        (
            read.metalness.get_pixel(3, 3)[0],
            read.roughness.get_pixel(3, 3)[0],
        )
    };
    let (silver, cotton, silk) = (
        fibre("silver", Fibre::Silver),
        fibre("cotton", Fibre::Cotton),
        fibre("silk", Fibre::Silk),
    );
    assert_eq!((silver.0, cotton.0), (255, 0));
    assert!(
        silver.1 < 100 && cotton.1 > silk.1 + 50,
        "{silver:?} {cotton:?} {silk:?}"
    );
    // The settings are saved with the thread, and only when they are set.
    let set = Thread {
        thickness: 1.4,
        s_twist: true,
        hairiness: Some(0.2),
        ..Thread::new([1, 2, 3], Fibre::Hemp)
    };
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(serde_json::from_str::<Thread>(&json).unwrap(), set);
    assert!(
        !serde_json::to_string(&Thread::new([1, 2, 3], Fibre::Wool))
            .unwrap()
            .contains("thickness")
    );
    // Out of range is refused.
    let wide = Thread {
        thickness: 3.,
        ..plain.clone()
    };
    assert!(woven::generate(&cloth(wide, 0.8), WeaveMode::Endless).is_err());
}

#[test]
fn hairy_threads_have_stray_fibres_and_bare_ones_have_none() {
    let cloth = |thread: Thread| WeaveSpec {
        threads_per_cm: 5.,
        warp: vec![thread.clone()],
        weft: vec![thread],
        draft: Draft::Plain,
        irregularity: 0.,
        cover: 0.6,
    };
    // Hairs lie across the holes of an open cloth: something in the middle of a hole, where
    // neither a thread nor the fringe of fibres at its edge reaches.
    let hairs = |name: &str, thread: Thread| -> (usize, [usize; 2], Read) {
        let (maps, _, read) = woven(&cloth(thread), WeaveMode::Endless, name);
        let ppt = maps.px_per_thread;
        let mid = |v: u32| (f64::from(v % ppt) + 0.5) / f64::from(ppt);
        let in_hole = |v: u32| (mid(v) - 0.5).abs() > 0.46;
        (
            read.opacity
                .enumerate_pixels()
                .filter(|(x, y, p)| in_hole(*x) && in_hole(*y) && p[0] != 0)
                .count(),
            maps.threads,
            read,
        )
    };
    let (wool_hairs, threads, read) = hairs("hairy", Thread::new([200, 190, 170], Fibre::Wool));
    // A hairy weave's tile spans 32 threads, so that its hairs do not come round every two.
    assert_eq!(threads, [woven::UNEVEN_TILE_THREADS; 2]);
    assert!(wool_hairs > 100, "{wool_hairs}");
    // The fibres at a hairy thread's edge make it soft: many partly covered pixels, far more
    // than the one soft pixel at the edge of a filament.
    let soft = |read: &Read| {
        read.opacity
            .pixels()
            .filter(|p| p[0] > 16 && p[0] < 240)
            .count() as f64
            / f64::from(read.opacity.width() * read.opacity.height())
    };
    let wool_soft = soft(&read);
    // A hair stands a little proud of the hole it crosses.
    assert!(
        read.opacity
            .enumerate_pixels()
            .filter(|(_, _, p)| p[0] > 64 && p[0] != 255)
            .all(|(x, y, _)| read.height.get_pixel(x, y)[0] > 0)
    );
    // The tile still joins itself.
    let (w, h) = read.height.dimensions();
    let at = |x: u32, y: u32| i32::from(read.height.get_pixel(x % w, y % h)[0]);
    let inside = (0..h)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .map(|(x, y)| (at(x, y) - at(x + 1, y)).abs())
        .max()
        .unwrap();
    let wrap = (0..h)
        .map(|y| (at(w - 1, y) - at(0, y)).abs())
        .max()
        .unwrap();
    assert!(wrap <= inside, "{wrap} vs {inside}");
    // A filament has none, and neither has wool whose hairiness is set to nothing; silk has
    // far fewer than wool, for the same length of thread.
    let (none, threads, bare) = hairs("filament", Thread::new([200, 190, 170], Fibre::Synthetic));
    assert_eq!((none, threads), (0, [2, 2]));
    assert!(
        wool_soft > 2. * soft(&bare),
        "{wool_soft} vs {}",
        soft(&bare)
    );
    let (none, _, _) = hairs("shorn", wool([200, 190, 170]));
    assert_eq!(none, 0);
    let (silk_hairs, threads, _) = hairs("silk-hairs", Thread::new([200, 190, 170], Fibre::Silk));
    assert_eq!(threads, [woven::UNEVEN_TILE_THREADS; 2]);
    assert!(silk_hairs * 5 < wool_hairs, "{silk_hairs} vs {wool_hairs}");
}
