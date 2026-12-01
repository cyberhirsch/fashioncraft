//! A bodysuit (a leotard, a one-piece swimsuit): the bodice block carried down past the hip to
//! the crotch, its front and back each ending in a narrow crotch, sewn front to back, between
//! two leg openings curved from the outer hip.
//!
//! Cut from a stretch knit it is smaller than the body (negative ease, [`STRETCH_EASE`]) and
//! has no darts: the knit's stretch takes the body's shape, so bust and waist need no seams.
//! The front's leg openings are scooped in toward the centre, the back's fuller over the seat.
//! The crotch is about 6.5 cm across, the gusset width of a leotard, and its seam is sewn
//! as stiffly as the shoulders: it holds the garment down against them.
use super::{
    BACK_Z, BODICE_CLEARANCE, Block, Body, Draft, FRONT_Z, GarmentSpec, LegCut, Piece, Seg, Straps,
    bust_dart, curved, lengthen_top, mirror_path, seg, top_right,
};
use glam::{DVec2, DVec3};

/// A stretch knit bodysuit's ease, a share of each girth (bust, waist, hip).
pub(super) const STRETCH_EASE: f64 = -0.06;

/// The front and back, sewn at the shoulders (or straps), the sides and the crotch. `fabric`
/// is the preset's id: a woven one keeps a bust dart.
pub(super) fn pieces(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    b: &Block,
    fabric: &str,
    leg_cut: LegCut,
) -> Result<(), String> {
    let s = body.scale();
    // The armhole 1.5 cm deeper than a bodice's: cut 6 % under the body, a stretch leotard's
    // armhole edge pulled 40–48 % over the armpit on the CPU (and a colour-blocked panel along
    // it, small, failed the check on that share of it); this deeper, 28–32 %.
    let b = &Block {
        underarm: b.underarm + 0.015 * s,
        ..*b
    };
    let stretch = fabric == "stretch";
    let knit = matches!(fabric, "stretch" | "jersey");
    if body.crotch_y > body.hip_y - 0.04 || body.crotch_y < body.leg[1].y {
        return Err(
            "This avatar's crotch could not be told from its hip: a bodysuit needs the legs \
             parting below the pelvis"
                .into(),
        );
    }
    // Heights in the pieces' frame: down from the shoulder line.
    let frame = |y: f64| body.shoulder_y - y;
    // Below where the legs part, the cloth still has to reach under the body to the seam in
    // the middle. With 3.5 cm and no extra length from the shoulders, a stretch leotard on the
    // mannequin hung 4 cm under the shoulder line and its crotch strained about 50 %; with
    // 6 cm and the bodice's extra length, 33 %; with 7.5 cm (and the deeper armhole) the crotch
    // is no longer among its most strained spots (under 25 %; the hip's side 28–32 %).
    let under = 0.075 * s;
    let crotch = DVec2::new(0.0325 * s, frame(body.crotch_y) + under);
    let leg_top = match leg_cut {
        LegCut::Classic => body.hip_y,
        LegCut::High => body.hip_y + 0.55 * (body.waist_y - body.hip_y),
        LegCut::Low => body.hip_y - 0.35 * (body.hip_y - body.crotch_y),
    };
    let hip_y = frame(body.hip_y);
    let top_y = frame(leg_top);
    if top_y < b.underarm + 0.08 {
        return Err("This avatar's waist is too close to its underarm for a high leg".into());
    }
    // The side seam runs from the underarm to the waist and on to where the leg opening
    // starts, its width from the girths with ease between them.
    let width_at = |y: f64| {
        if y >= hip_y {
            b.hip
        } else if y >= b.waist_y {
            b.waist + (b.hip - b.waist) * (y - b.waist_y) / (hip_y - b.waist_y)
        } else {
            b.waist
        }
    };
    let outer = DVec2::new(width_at(top_y), top_y);
    let shoulders = matches!(
        spec.straps,
        Straps::Sleeveless | Straps::WideStraps | Straps::ShortSleeves | Straps::LongSleeves
    );
    let (front_z, back_z) = match body.z_extent(body.crotch_y - 0.10, body.shoulder_y) {
        Some([f, k]) => (
            (f + BODICE_CLEARANCE).min(FRONT_Z),
            (k - BODICE_CLEARANCE).max(BACK_Z),
        ),
        None => (FRONT_Z, BACK_Z),
    };
    for front in [true, false] {
        let (mut right, underarm) = top_right(spec, b, front)?;
        right.push(seg(underarm.x, underarm.y, "side-right"));
        if top_y > b.waist_y + 0.02 {
            right.push(seg(b.waist, b.waist_y, "hip-right"));
        }
        // The leg opening, from the outer hip down to the crotch: scooped in on the front, so
        // it follows the crease of the leg, fuller on the back over the seat. Both arrive at
        // the crotch steeply, so the crotch is a narrow strip.
        let (dx, h) = (outer.x - crotch.x, crotch.y - outer.y);
        let (c1, c2) = if front {
            (
                DVec2::new(outer.x - 0.45 * dx, outer.y + 0.25 * h),
                DVec2::new(crotch.x + 0.12 * dx, crotch.y - 0.45 * h),
            )
        } else {
            (
                DVec2::new(outer.x - 0.15 * dx, outer.y + 0.45 * h),
                DVec2::new(crotch.x + 0.30 * dx, crotch.y - 0.15 * h),
            )
        };
        right.push(curved(outer, "leg-right", c1, c2));
        if shoulders {
            lengthen_top(&mut right, b.shoulder_length);
        }
        // A woven front needs more length over the bust than the back, taken out by a dart in
        // the side seam; a knit stretches over it.
        let bust_darts = front
            && !knit
            && body.bust_projection > super::BUST_DART_PROJECTION
            && spec.straps != Straps::Strapless
            && bust_dart(&mut right, b.bust_x, b.bust_length);
        let mut outline: Vec<Seg> = right.clone();
        outline.push(seg(crotch.x, crotch.y, "crotch"));
        outline.extend(mirror_path(&right, crotch));
        let side = if front { "front" } else { "back" };
        let piece = Piece::new(
            &format!("bodice-{side}"),
            &format!("bodysuit {side}"),
            outline,
            DVec3::new(0., body.shoulder_y, if front { front_z } else { back_z }),
        );
        if bust_darts {
            for (id, a, b) in [
                ("bust-dart-right", "bust-dart-right-a", "bust-dart-right-b"),
                ("bust-dart-left", "bust-dart-left-b", "bust-dart-left-a"),
            ] {
                d.sew(
                    id,
                    vec![(piece.id.clone(), a.into())],
                    vec![(piece.id.clone(), b.into())],
                    true,
                    false,
                );
            }
        }
        d.pieces.push(piece);
    }
    let (f, k) = ("bodice-front", "bodice-back");
    for edge in ["shoulder-right", "shoulder-left"] {
        d.sew_same(edge, f, k, edge, false);
    }
    for edge in ["side-right", "side-left"] {
        // Below a bust dart the side goes on as a second segment, both sewn to the back's.
        let second = format!("{edge}-2");
        if d.piece(f).has(&second) {
            let r = |e: &str| (f.to_owned(), e.to_owned());
            let a = if edge == "side-right" {
                vec![r(edge), r(&second)]
            } else {
                vec![r(&second), r(edge)]
            };
            d.sew(edge, a, vec![(k.into(), edge.into())], false, false);
        } else {
            d.sew_same(edge, f, k, edge, false);
        }
    }
    for edge in ["hip-right", "hip-left"] {
        d.sew_same(edge, f, k, edge, false);
    }
    // Front and back crotches both run from the pattern's right to its left, as worn.
    d.sew(
        "crotch",
        vec![(f.into(), "crotch".into())],
        vec![(k.into(), "crotch".into())],
        false,
        false,
    );
    d.built.push(format!(
        "bodysuit to the crotch, {} leg openings, a {:.1} cm crotch sewn front to back",
        match leg_cut {
            LegCut::Low => "low",
            LegCut::Classic => "classic",
            LegCut::High => "high-cut",
        },
        crotch.x * 200.
    ));
    d.built.push(super::neckline_word(spec.neckline).into());
    d.built.push(super::straps_word(spec.straps).into());
    d.built.push(if stretch {
        format!(
            "cut {:.0} % under the body's girths, no darts: the stretch knit shapes it",
            -STRETCH_EASE * 100.
        )
    } else if knit {
        "cut to the body's girths, no darts: the knit shapes it".into()
    } else {
        "shaped at the side seams, a bust dart in the front".into()
    });
    Ok(())
}
