//! GarmentSpec v3 lower body: trousers (shorts, cargo trousers) in four leg panels, and a
//! jumpsuit, which is a jacket's shell sewn to them at the waist or bib overalls.
//!
//! Each leg's front and back are drafted from the waist down (the avatar's waist, hip and
//! crotch heights, its knee and ankle joints) with a straight outseam, a straight inseam and a
//! cubic crotch curve (a J) from the hip down to the crotch fork, longer at the back. The back's
//! outseam is the front's and its inseam the front's moved over by the back's longer crotch, so
//! both seams are exactly as long front and back (`allow_ease: false`); the two fronts (and the
//! two backs) are mirror images, so the centre and crotch seams are too. The proportions
//! (front and back crotch extensions of a sixteenth and a tenth of the hip with ease) are
//! draft_garment's trousers'; the blueprint (`docs/garment-archetypes-blueprint.md`) cites
//! FreeSewing's and GarmentCode's (MIT) trouser blocks for the construction.
//!
//! The pieces start flat in front of and behind the legs (from the avatar's vertices when
//! given), each leg's crotch fork 1.5 cm off the centre line. Right and left are the
//! pattern's, as everywhere in garment_spec: `front-right` covers the wearer's left leg.
use super::outerwear::{self, Options, ShellSpec, planes, sew_flat, sew_pair};
use super::{
    Body, Draft, FrontOpening, GarmentSpec, HemBand, Length, Piece, Pocket, Pockets, Seg,
    SleeveStyle, Straps, curved, mirror_path, seg,
};
use glam::{DVec2, DVec3};

/// How far each leg's crotch fork starts from the centre line, metres.
const FORK_GAP: f64 = 0.015;

/// Where the hem falls below the waist for `length` (or `length_cm` from the waist).
fn hem_depth(spec: &GarmentSpec, body: &Body, crotch: f64) -> Result<f64, String> {
    let s = body.scale();
    let [_, knee, ankle] = body.leg;
    let (y_knee, y_ankle) = (body.waist_y - knee.y, body.waist_y - ankle.y);
    let most = body.waist_y - body.floor_y - 0.02;
    let y = match spec.length_cm {
        Some(cm) => (cm / 100.).clamp(crotch + 0.04 * s, most),
        None => match spec.length.unwrap_or(Length::Ankle) {
            Length::Mini => crotch + 0.09 * s,
            Length::Knee => y_knee,
            Length::Midi => (y_knee + y_ankle) / 2.,
            Length::Ankle | Length::Floor => y_ankle,
            Length::Crop | Length::Waist | Length::Hip => {
                return Err(format!(
                    "A {} is mini (shorts), knee, midi or ankle length (or give length_cm \
                     from the waist)",
                    spec.kind.word()
                ));
            }
        },
    };
    Ok(y.min(most))
}

/// How the leg panels start at the waist.
struct Waist {
    /// A quarter of the waist, fixed (a jumpsuit's, sewn to its shell).
    quarter: Option<f64>,
    /// How far below the frame's origin the waist runs (a waistband's depth).
    top: f64,
    /// How much higher the back's centre is at the waist.
    raise: f64,
    /// The backs' waists take a bib's strap 10 cm from the centre.
    strap_roots: bool,
    /// The frame's origin height in the world.
    origin_y: f64,
}

/// Drafts the four leg panels into `d` with their seams; `wide` legs for cargo trousers.
fn legs(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    wide: bool,
    waist: Waist,
) -> Result<(), String> {
    let Waist {
        quarter: waist4,
        top,
        raise,
        strap_roots,
        origin_y,
    } = waist;
    let s = body.scale();
    let h_ease = body.hip + 0.045 * s;
    let w4 = waist4.unwrap_or((body.waist + 0.025 * s) / 4.);
    let y_hip = body.waist_y - body.hip_y;
    let y_cr = (body.waist_y - body.crotch_y + 0.015 * s).max(y_hip + 0.04);
    if !(y_hip > top + 0.03 && body.crotch_y < body.hip_y) {
        return Err(
            "This avatar's waist, hip and crotch heights do not leave room for trousers".into(),
        );
    }
    let y_hem = hem_depth(spec, body, y_cr)?;
    if y_hem < y_cr + 0.03 {
        return Err("Trousers reach at least a few centimetres below the crotch".into());
    }
    let [_, _, ankle] = body.leg;
    let y_ankle = (body.waist_y - ankle.y).max(y_hem);
    // Where the waist is wider than the hip (a heavy or apple-shaped body), the side seam runs
    // straight down from the waist past the hip, as wide as the waist: the leg is cut round
    // the belly rather than refused. The crotch extensions stay the hip's.
    let out_x = (h_ease / 4.).max(w4);
    if w4 > h_ease / 4. {
        d.notes.push(format!(
            "The waist ({:.0} cm) is wider than the hip ({:.0} cm): the side seams run straight \
             down from the waist past the hip",
            body.waist * 100.,
            body.hip * 100.
        ));
    }
    let (cf, cb) = (h_ease / 16., h_ease / 10.);
    // The front's crease halfway between its crotch fork and its outseam; the hem as wide
    // as asked at the ankle and the legs' lines cut where the hem falls.
    let crease = (out_x - cf) / 2.;
    let hw = if wide {
        (0.13 * s).max(0.24 * body.hip)
    } else {
        (0.095 * s).max(0.16 * body.hip)
    };
    let h_out = DVec2::new(out_x, y_hip);
    let f_in = DVec2::new(-cf, y_cr);
    let full_out = DVec2::new(crease + hw / 2., y_ankle);
    let full_in = DVec2::new(crease - hw / 2., y_ankle);
    let b_out = h_out.lerp(full_out, (y_hem - y_hip) / (y_ankle - y_hip));
    let b_in = f_in.lerp(full_in, (y_hem - y_cr) / (y_ankle - y_cr));
    let outline = |back: bool| -> Vec<Seg> {
        let ext = if back { cb } else { cf };
        let fork = DVec2::new(-ext, y_cr);
        // The back's inseam is the front's moved over by its longer crotch.
        let b_in = if back { fork + (b_in - f_in) } else { b_in };
        let w_in = DVec2::new(0., top - if back { raise } else { 0. });
        let mut o = vec![
            seg(w_in.x, w_in.y, "waist"),
            seg(w4, top, "outseam-upper"),
            seg(h_out.x, h_out.y, "outseam-lower"),
            seg(b_out.x, b_out.y, "hem"),
            seg(b_in.x, b_in.y, "inseam"),
            curved(
                fork,
                "crotch",
                DVec2::new(-0.45 * ext, y_cr),
                DVec2::new(0., 0.65 * y_cr + 0.35 * y_hip),
            ),
            seg(0., y_hip, "centre"),
        ];
        if back && strap_roots {
            // Bib overalls: the back's waist takes a strap 10 cm from the centre.
            let sw = 0.032 * s;
            let (x0, x1) = (0.10 * s - sw / 2., 0.10 * s + sw / 2.);
            if x1 < w4 - 0.02 {
                o.splice(1..1, [seg(x0, top, "strap-root"), seg(x1, top, "waist-2")]);
            }
        }
        o
    };
    let z = planes(
        vertices,
        origin_y - y_hem - 0.05,
        origin_y + 0.03,
        out_x + cb + 0.10,
    );
    // Clear of the toes in front where the hem comes down to the feet, as draft_garment's
    // trousers start.
    let z = if vertices.is_none() { (0.30, -0.22) } else { z };
    for (part, back, ext, zz) in [("front", false, cf, z.0), ("back", true, cb, z.1)] {
        let right = outline(back);
        let left = mirror_path(&right, right[0].at);
        let dx = FORK_GAP + ext;
        d.pieces.push(Piece::new(
            &format!("{part}-right"),
            &format!("{part} right leg"),
            right,
            DVec3::new(dx, origin_y, zz),
        ));
        d.pieces.push(Piece::new(
            &format!("{part}-left"),
            &format!("{part} left leg"),
            left,
            DVec3::new(-dx, origin_y, zz),
        ));
    }
    for side in ["right", "left"] {
        let (f, b) = (format!("front-{side}"), format!("back-{side}"));
        for edge in ["outseam-upper", "outseam-lower", "inseam"] {
            sew_pair(d, &format!("{edge}-{side}"), &f, &b, edge, edge);
        }
    }
    for part in ["front", "back"] {
        let (r, l) = (format!("{part}-right"), format!("{part}-left"));
        for edge in ["centre", "crotch"] {
            sew_pair(d, &format!("{edge}-{part}"), &r, &l, edge, edge);
        }
    }
    d.built.push(format!(
        "trousers in four leg panels, {:.0} cm from the waist to the hem, {:.0} cm round each \
         leg's hem",
        y_hem * 100.,
        ((b_out.x - b_in.x) * 2. + (cb - cf)) * 100.
    ));
    Ok(())
}

/// Cargo pockets over the fronts' thighs, or patch pockets on the backs' seat.
fn leg_pockets(d: &mut Draft, body: &Body, pockets: Pockets) {
    let s = body.scale();
    let y_hip = body.waist_y - body.hip_y;
    let y_cr = body.waist_y - body.crotch_y;
    let y_knee = body.waist_y - body.leg[1].y;
    let y_hem = d
        .piece("front-right")
        .outline
        .iter()
        .map(|p| p.at.y)
        .fold(0., f64::max);
    match pockets {
        Pockets::Cargo => {
            if y_hem < y_cr + 0.24 * s {
                d.notes.push(
                    "Cargo pockets sit over the thighs: these trousers are too short for them, \
                     so they were left out"
                        .into(),
                );
                return;
            }
            // 14 cm across: 16, set 3 cm in from the outseam, its inner edge lay over the
            // front of the thigh, where the leg presses on it, and the stitching there shook
            // (still moving at 14 simulated seconds); nearer the outseam it strained past 8 %.
            let size = DVec2::new(0.14, 0.19) * s;
            for (id, sign) in [("front-right", 1.), ("front-left", -1.)] {
                let p = d.piece(id);
                let y = 0.5 * (y_cr + y_knee).min(2. * y_hem - 0.1);
                // Toward the outseam, 3 cm from it where the leg is narrowest beside the
                // pocket (its bottom): measured from the hip's width instead, it came within
                // a centimetre or two of the seam down the thigh, where the leg's curve
                // strained it past a woven's limit.
                let i = p
                    .outline
                    .iter()
                    .position(|q| q.name == "outseam-lower")
                    .expect("a leg panel has an outseam");
                let (a, b) = (p.outline[i].at, p.outline[(i + 1) % p.outline.len()].at);
                let bottom = y + size.y / 2.;
                let t = ((bottom - a.y) / (b.y - a.y)).clamp(0., 1.);
                let out = a.x.abs() + (b.x.abs() - a.x.abs()) * t;
                let centre = DVec2::new(sign * (out - size.x / 2. - 0.03 * s), y);
                d.pockets.push(Pocket {
                    host: id.into(),
                    centre,
                    size,
                    name: "Cargo pocket".into(),
                    outward: 1.,
                });
            }
            d.built.push("cargo pockets over the thighs".into());
        }
        Pockets::Patch => {
            let size = DVec2::new(0.13, 0.14) * s;
            for (id, sign) in [("back-right", 1.), ("back-left", -1.)] {
                let centre = DVec2::new(sign * 0.09 * s, y_hip * 0.5 + size.y / 2.);
                d.pockets.push(Pocket {
                    host: id.into(),
                    centre,
                    size,
                    name: "Back pocket".into(),
                    outward: -1.,
                });
            }
            d.built.push("patch pockets on the seat".into());
        }
        Pockets::None | Pockets::Welt => {}
    }
}

/// Trousers, shorts, cargo trousers: four leg panels, optionally a waistband and pockets.
pub(super) fn trousers(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    o: &Options,
) -> Result<(), String> {
    let s = body.scale();
    let mut unused = Vec::new();
    if spec.straps != Straps::Sleeveless {
        unused.push("straps");
    }
    if o.collar != super::Collar::None {
        unused.push("collar");
    }
    if o.cuffs != super::Cuffs::None {
        unused.push("cuffs");
    }
    if spec.front_opening.is_some() {
        unused.push("front_opening");
    }
    if spec.neckline != super::Neckline::default() || spec.neckline_depth_cm.is_some() {
        unused.push("neckline");
    }
    if spec.sleeve_style.is_some() {
        unused.push("sleeve_style");
    }
    if !unused.is_empty() {
        d.notes.push(format!(
            "Trousers have no upper body: {} left out",
            unused.join(", ")
        ));
    }
    if o.hem_band == HemBand::Rib {
        d.notes.push(
            "Trousers take hem_band waistband (a ribbed band is a jacket's): left out".into(),
        );
    }
    let band = (o.hem_band == HemBand::Waistband).then_some(0.04 * s);
    legs(
        d,
        spec,
        body,
        vertices,
        o.pockets == Pockets::Cargo,
        Waist {
            quarter: None,
            top: band.unwrap_or(0.),
            raise: if band.is_some() { 0. } else { 0.025 * s },
            strap_roots: false,
            origin_y: body.waist_y,
        },
    )?;
    if let Some(depth) = band {
        // Front and back, each across both legs' waists, sewn at the sides.
        for part in ["front", "back"] {
            let id = format!("waistband-{part}");
            let host = vec![
                (format!("{part}-left"), "waist".to_owned()),
                (format!("{part}-right"), "waist".to_owned()),
            ];
            let len = outerwear::chain_length(d, &host);
            let z = d.piece(&format!("{part}-right")).origin.z;
            // Centred on the body, its bottom a centimetre over the legs' waist (which runs
            // `depth` under the waist).
            d.pieces.push(Piece::new(
                &id,
                &format!("waistband {part}"),
                outerwear::band(
                    -len / 2.,
                    len / 2.,
                    -0.01,
                    depth,
                    false,
                    ["end-minus", "end-plus"],
                ),
                DVec3::new(0., body.waist_y, z),
            ));
            sew_flat(
                d,
                &format!("{id}-attach"),
                host,
                vec![(id.clone(), "attach".into())],
                false,
            );
        }
        for end in ["end-plus", "end-minus"] {
            sew_pair(
                d,
                &format!("waistband-{end}"),
                "waistband-front",
                "waistband-back",
                end,
                end,
            );
        }
        d.built.push("an interfaced waistband".into());
    }
    leg_pockets(d, body, o.pockets);
    Ok(())
}

/// A jumpsuit: with sleeves or wide straps a jacket's shell to the waist sewn to the trousers
/// there, the waist the same width on both; sleeveless, bib overalls: a bib over the front
/// trousers' waist and two straps from its corners over the shoulders to the back's waist.
pub(super) fn jumpsuit(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    o: &Options,
) -> Result<(), String> {
    let s = body.scale();
    if o.hem_band != HemBand::None {
        return Err(
            "A jumpsuit has no separate waistband or hem band here: leave hem_band out".into(),
        );
    }
    let full = match spec.straps {
        Straps::Sleeveless => false,
        Straps::WideStraps | Straps::ShortSleeves | Straps::LongSleeves => true,
        other => {
            return Err(format!(
                "A jumpsuit is bib overalls (sleeveless) or has wide straps, short or long \
                 sleeves, not {}",
                super::straps_word(other)
            ));
        }
    };
    let w4 = (body.waist + 0.04 * s) / 4.;
    if !full {
        return overalls(d, spec, body, vertices, o, w4);
    }
    let sleeves = matches!(spec.straps, Straps::ShortSleeves | Straps::LongSleeves);
    let raglan = o.sleeve_style == SleeveStyle::Raglan;
    if raglan && !sleeves {
        return Err("A raglan jumpsuit has sleeves: give short_sleeves or long_sleeves".into());
    }
    let top = outerwear::shell_top(d, spec, spec.straps);
    let (b, sleeve_width) = outerwear::block(body, 0.10, sleeves);
    let e = body.shoulder_y - body.waist_y;
    if e < b.underarm + 0.05 {
        return Err("This avatar's waist is too close to its underarm for a jumpsuit".into());
    }
    // Wrapped round the torso as a jacket's shell starts (see outerwear::TorsoWrap).
    let wrap = outerwear::torso_wrap(body, vertices, body.waist_y - 0.05, body.shoulder_y + 0.05);
    let sh = ShellSpec {
        top: &top,
        e,
        hem_x: w4,
        raglan,
        z: (super::FRONT_Z, super::BACK_Z),
        wrap: Some(wrap),
        lengthen: b.shoulder_length,
        origin_y: body.shoulder_y,
        cape: false,
    };
    let opening = match o.opening {
        FrontOpening::Open => {
            d.notes.push(
                "A jumpsuit's front is sewn down to the trousers: it was zipped instead of open"
                    .into(),
            );
            FrontOpening::Zip
        }
        other => other,
    };
    let rag = outerwear::shell(d, &b, &sh, opening)?;
    // The trousers a centimetre under the shell, the waist as wide as its hem.
    legs(
        d,
        spec,
        body,
        vertices,
        false,
        Waist {
            quarter: Some(w4),
            top: 0.,
            raise: 0.,
            strap_roots: false,
            origin_y: body.waist_y - 0.01,
        },
    )?;
    // Each half of the shell's hem to its leg's waist.
    sew_pair(
        d,
        "waist-front-right",
        "bodice-front-right",
        "front-right",
        "hem-right",
        "waist",
    );
    sew_pair(
        d,
        "waist-front-left",
        "bodice-front-left",
        "front-left",
        "hem-left",
        "waist",
    );
    sew_pair(
        d,
        "waist-back-right",
        "bodice-back",
        "back-right",
        "hem-right",
        "waist",
    );
    sew_pair(
        d,
        "waist-back-left",
        "bodice-back",
        "back-left",
        "hem-left",
        "waist",
    );
    d.built.push(format!(
        "upper body sewn to the trousers at the waist, {:.0} cm round, {}",
        w4 * 400.,
        if opening == FrontOpening::Zip {
            "zipped at the front (sewn shut, the zipper drawn)"
        } else {
            "closed at the front"
        }
    ));
    let o2 = Options {
        sleeve_style: o.sleeve_style,
        collar: o.collar,
        cuffs: o.cuffs,
        hem_band: HemBand::None,
        opening,
        pockets: Pockets::None,
        knit: o.knit,
    };
    outerwear::finish_upper(
        d,
        body,
        &b,
        &o2,
        rag,
        sleeves.then_some((spec.straps == Straps::LongSleeves, sleeve_width)),
        vertices,
        &top,
        None,
    )?;
    leg_pockets(d, body, o.pockets);
    Ok(())
}

/// Bib overalls: the trousers, a bib on the front's waist and two straps over the shoulders.
fn overalls(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    o: &Options,
    w4: f64,
) -> Result<(), String> {
    let s = body.scale();
    if o.collar != super::Collar::None || o.cuffs != super::Cuffs::None {
        d.notes
            .push("Bib overalls have no collar or cuffs: left out".into());
    }
    legs(
        d,
        spec,
        body,
        vertices,
        o.pockets == Pockets::Cargo,
        Waist {
            quarter: Some(w4),
            top: 0.,
            raise: 0.,
            strap_roots: true,
            origin_y: body.waist_y - 0.01,
        },
    )?;
    // The bib, from the waist up to a little over the bust, narrower at the top.
    let h = (body.bust_y + 0.04 * s - body.waist_y).max(0.12 * s);
    let tw = 0.65 * w4;
    let sw = 0.032 * s;
    let bib = vec![
        seg(-tw, -h, "strap-root-left"),
        seg(-tw + sw, -h, "top"),
        seg(tw - sw, -h, "strap-root-right"),
        seg(tw, -h, "side-right"),
        seg(w4, 0., "base-right"),
        seg(0., 0., "base-left"),
        seg(-w4, 0., "side-left"),
    ];
    let zf = d.piece("front-right").origin.z;
    // Clear of the head too: the straps start standing up over the bib.
    let ls = (body.shoulder_y - body.bust_y) + (body.shoulder_y - body.waist_y) + 0.12 * s;
    let (front, _) = planes(
        vertices,
        body.waist_y - 0.02,
        body.waist_y + h + ls + 0.05,
        tw + 0.05,
    );
    let zf = zf.max(front);
    d.pieces.push(Piece::new(
        "bib",
        "bib",
        bib,
        DVec3::new(0., body.waist_y, zf),
    ));
    sew_pair(d, "bib-right", "bib", "front-right", "base-right", "waist");
    sew_pair(d, "bib-left", "bib", "front-left", "base-left", "waist");
    // Straps standing up from the bib's top corners, sewn there and to the back's waist.
    for (side, sign) in [("right", 1.), ("left", -1.)] {
        let id = format!("strap-{side}");
        let x0 = if sign > 0. { tw - sw } else { -tw };
        let y0 = -h - 0.01 - ls;
        d.pieces.push(Piece::new(
            &id,
            &format!("strap {side}"),
            outerwear::band(x0, x0 + sw, y0, ls, false, ["end-a", "end-b"])
                .into_iter()
                .map(|mut sg| {
                    sg.name = match sg.name.as_str() {
                        "attach" => "end-front".into(),
                        "free" => "end-back".into(),
                        _ => sg.name,
                    };
                    sg
                })
                .collect(),
            DVec3::new(0., body.waist_y, zf),
        ));
        sew_pair(
            d,
            &format!("strap-{side}-front"),
            &id,
            "bib",
            "end-front",
            &format!("strap-root-{side}"),
        );
        let back = format!("back-{side}");
        if d.piece(&back).has("strap-root") {
            // The strap's far end reaches round to the back: sewn as it lies.
            d.sew(
                &format!("strap-{side}-back"),
                vec![(id.clone(), "end-back".into())],
                vec![(back, "strap-root".into())],
                false,
                false,
            );
        }
    }
    d.built.push(format!(
        "bib overalls: a bib {:.0} cm high on the front's waist, straps {:.0} cm long from its \
         corners over the shoulders to the back's waist",
        h * 100.,
        ls * 100.
    ));
    if o.pockets == Pockets::Patch || o.pockets == Pockets::Cargo {
        d.pockets.push(Pocket {
            host: "bib".into(),
            centre: DVec2::new(0., -h / 2.),
            size: DVec2::new(0.13, 0.11) * s,
            name: "Bib pocket".into(),
            outward: 1.,
        });
        d.built.push("a pocket on the bib".into());
    }
    leg_pockets(d, body, o.pockets);
    Ok(())
}
