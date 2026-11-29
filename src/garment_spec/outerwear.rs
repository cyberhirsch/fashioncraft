//! GarmentSpec v3 outerwear: a jacket (bomber, hoodie, coat, blazer) and a cape, plus the
//! bands, hood, cuffs, pockets and zipper they share with the jumpsuit.
//!
//! A jacket is a shell of two front halves and a full back, drafted at the shoulder line from
//! the avatar's girths with a jacket's ease and no waist shaping. Its sleeves are set in (the
//! dress's eased cap, wrapped round the arm) or raglan: the shell is cut along a straight line
//! from the neckline to the underarm and the sleeve takes the shoulder, both diagonal seams
//! exactly as long as each other. Ribbed bands (cuffs, hem, neck) are straight strips shorter
//! than the edge they are eased onto; a waistband or a stand collar is as long as its edge.
//! A hood is two side panels sewn to each half of the neckline and to each other along the
//! crown. A zipped front is sewn shut for draping and a zipper drawn along each half; an open
//! front is left unsewn. Patch and cargo pockets are stitched on through add_detail's engine.
//!
//! A cape is a jacket shell without sleeves or armholes whose shoulder line runs on down the
//! arm to the hem: front and back are sewn along it, the front left open.
//!
//! The construction follows the blueprint in `docs/garment-archetypes-blueprint.md`, which
//! adapts block proportions from FreeSewing and GarmentCode (both MIT; see
//! `THIRD_PARTY_NOTICES.md`). Pieces start flat in front of and behind the body (from the
//! avatar's vertices when given), sleeves and cuffs wrapped round the arms or, for raglan
//! sleeves, flat beside them.
use super::{
    BACK_Z, Block, Body, Collar, Cuffs, Draft, FRONT_Z, FrontOpening, GarmentSpec, HemBand, Kind,
    LAYER_GAP, Length, Neckline, Piece, Pocket, Pockets, Seg, SleeveStyle, Straps, add_sleeves,
    curved, lengthen_top, mirror_path, seg, style, symmetric, top_right,
};
use crate::garment::template::Placement;
use glam::{DVec2, DVec3};

/// Ribbed bands: how much shorter than their edge, and how deep (on a 1.75 m body).
const RIB_CUFF: (f64, f64) = (0.85, 0.055);
const RIB_HEM: (f64, f64) = (0.90, 0.055);
const RIB_NECK: (f64, f64) = (0.92, 0.028);
/// A stand collar and a jacket's waistband: as long as their edge.
const STAND: (f64, f64) = (1.0, 0.036);
const WAISTBAND: (f64, f64) = (1.0, 0.040);
/// How far a band starts from its edge, metres.
const BAND_GAP: f64 = 0.01;
/// How far beside the avatar a piece starts, metres.
const CLEARANCE: f64 = 0.03;

/// The fields of a v3 spec, defaults resolved and reserved values refused.
pub(super) struct Options {
    pub sleeve_style: SleeveStyle,
    pub collar: Collar,
    pub cuffs: Cuffs,
    pub hem_band: HemBand,
    pub opening: FrontOpening,
    pub pockets: Pockets,
}

impl Options {
    fn of(spec: &GarmentSpec) -> Result<Self, String> {
        let reserved = |what: &str| {
            Err(format!(
                "{what} is reserved and not built yet: it needs its own geometry and seam \
                 tests. Leave it out, or choose a value the tool lists"
            ))
        };
        let sleeve_style = spec.sleeve_style.unwrap_or_default();
        if matches!(sleeve_style, SleeveStyle::TwoPiece | SleeveStyle::Kimono) {
            return reserved("sleeve_style two_piece or kimono");
        }
        let collar = spec.collar.unwrap_or_default();
        if matches!(collar, Collar::ShirtCollar | Collar::Lapel) {
            return reserved("collar shirt_collar or lapel");
        }
        let cuffs = spec.cuffs.unwrap_or_default();
        if cuffs == Cuffs::ShirtCuff {
            return reserved("cuffs shirt_cuff");
        }
        let opening = spec.front_opening.unwrap_or(if spec.kind == Kind::Cape {
            FrontOpening::Open
        } else {
            FrontOpening::Closed
        });
        if matches!(
            opening,
            FrontOpening::SingleBreasted | FrontOpening::DoubleBreasted
        ) {
            return reserved("front_opening single_breasted or double_breasted");
        }
        let pockets = spec.pockets.unwrap_or_default();
        if pockets == Pockets::Welt {
            return reserved("pockets welt");
        }
        Ok(Self {
            sleeve_style,
            collar,
            cuffs,
            hem_band: spec.hem_band.unwrap_or_default(),
            opening,
            pockets,
        })
    }
}

/// Drafts a v3 kind into `d`.
pub(super) fn draft(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
) -> Result<(), String> {
    let o = Options::of(spec)?;
    if spec.closure != super::Closure::None {
        return Err(format!(
            "A {} closes with front_opening (closed, zip or open), not closure",
            spec.kind.word()
        ));
    }
    if !spec.style_cuts.is_empty() {
        return Err(
            "style_cuts are drawn on dresses, tops, skirts and bodysuits for now: leave them out \
             of a jacket, trousers, jumpsuit or cape"
                .into(),
        );
    }
    if spec.slit.is_some() || spec.skirt != super::Skirt::Plain {
        return Err(format!(
            "A {} has no skirt or slit: leave skirt and slit out",
            spec.kind.word()
        ));
    }
    let mut ignored: Vec<&str> = Vec::new();
    if spec.bodice.is_some() || spec.ruching.is_some() {
        ignored.push("bodice");
    }
    if spec.leg_cut.is_some() {
        ignored.push("leg_cut");
    }
    if spec.silhouette != super::Silhouette::default() {
        ignored.push("silhouette");
    }
    if !ignored.is_empty() {
        d.notes.push(format!(
            "{} {} not used by a {}: left out",
            ignored.join(", "),
            if ignored.len() == 1 { "is" } else { "are" },
            spec.kind.word()
        ));
    }
    match spec.kind {
        Kind::Jacket => jacket(d, spec, body, vertices, &o),
        Kind::Cape => cape(d, spec, body, vertices, &o),
        Kind::Trousers => super::lower::trousers(d, spec, body, vertices, &o),
        Kind::Jumpsuit => super::lower::jumpsuit(d, spec, body, vertices, &o),
        _ => unreachable!("only v3 kinds are drafted here"),
    }
}

/// The reach of the avatar in front (max z) and behind (min z) between heights `lo` and `hi`
/// within `x_half` of the centre, from its vertices.
pub(super) fn reach(vertices: Option<&[DVec3]>, lo: f64, hi: f64, x_half: f64) -> Option<[f64; 2]> {
    let v = vertices?;
    let [f, b] = v
        .iter()
        .filter(|p| p.y >= lo && p.y <= hi && p.x.abs() <= x_half)
        .fold([f64::NEG_INFINITY, f64::INFINITY], |[f, b], p| {
            [f.max(p.z), b.min(p.z)]
        });
    (f.is_finite() && b.is_finite()).then_some([f, b])
}

/// Where flat front and back pieces spanning heights `lo` to `hi` and `x_half` across start:
/// clear of the avatar's vertices by [`CLEARANCE`], or the dress's planes without them.
pub(super) fn planes(vertices: Option<&[DVec3]>, lo: f64, hi: f64, x_half: f64) -> (f64, f64) {
    match reach(vertices, lo, hi, x_half) {
        Some([f, b]) => (f + CLEARANCE, b - CLEARANCE),
        None => (FRONT_Z, BACK_Z),
    }
}

/// A point of a flat piece in the world: its frame's x right, y down from its origin.
pub(super) fn world(piece: &Piece, p: DVec2) -> DVec2 {
    DVec2::new(piece.origin.x + p.x, piece.origin.y - p.y)
}

/// Start and end of a flat piece's segment `edge`, in the world (x, y).
fn ends(d: &Draft, piece: &str, edge: &str) -> (DVec2, DVec2) {
    let p = d.piece(piece);
    let i = p
        .outline
        .iter()
        .position(|s| s.name == edge)
        .unwrap_or_else(|| panic!("{piece} has no {edge}"));
    let next = p.outline[(i + 1) % p.outline.len()].at;
    (world(p, p.outline[i].at), world(p, next))
}

/// Start and end of a chain of flat segments as traversed (a reversed one end first).
fn chain_ends(d: &Draft, chain: &[(String, String)]) -> (DVec2, DVec2) {
    let oriented = |(piece, edge): &(String, String)| {
        let (a, b) = ends(d, piece, edge);
        if d.reversed.contains(&(piece.clone(), edge.clone())) {
            (b, a)
        } else {
            (a, b)
        }
    };
    let first = oriented(&chain[0]);
    let last = oriented(&chain[chain.len() - 1]);
    (first.0, last.1)
}

/// Whether chain `b` runs against chain `a`, both flat, judged by where their ends lie.
fn opposite(d: &Draft, a: &[(String, String)], b: &[(String, String)]) -> bool {
    let (a0, a1) = chain_ends(d, a);
    let (b0, b1) = chain_ends(d, b);
    a0.distance(b1) + a1.distance(b0) < a0.distance(b0) + a1.distance(b1)
}

fn r(piece: &str, edge: &str) -> (String, String) {
    (piece.to_owned(), edge.to_owned())
}

/// Sews two flat chains, the direction worked out from where they lie.
pub(super) fn sew_flat(
    d: &mut Draft,
    id: &str,
    a: Vec<(String, String)>,
    b: Vec<(String, String)>,
    ease: bool,
) {
    if a.is_empty() || b.is_empty() {
        return;
    }
    let reverse = opposite(d, &a, &b);
    d.sew(id, a, b, reverse, ease);
}

/// Sews segment `edge` of two flat pieces to each other.
pub(super) fn sew_pair(d: &mut Draft, id: &str, a: &str, b: &str, edge_a: &str, edge_b: &str) {
    sew_flat(d, id, vec![r(a, edge_a)], vec![r(b, edge_b)], false);
}

/// Length of a chain of segments, metres along their curves.
pub(super) fn chain_length(d: &Draft, chain: &[(String, String)]) -> f64 {
    chain
        .iter()
        .map(|(piece, edge)| {
            let p = d.piece(piece);
            let i = p
                .outline
                .iter()
                .position(|s| &s.name == edge)
                .expect("the chain's segments exist");
            style::seg_length(&p.outline, i)
        })
        .sum()
}

/// The highest point of a piece's outline, as its frame's y (smallest).
pub(super) fn top_of(piece: &Piece) -> f64 {
    piece
        .outline
        .iter()
        .flat_map(|s| std::iter::once(s.at).chain(s.bend.into_iter().flatten()))
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min)
}

/// A straight band from x `xa` to `xb` (xa < xb), its top at `y0` and `depth` deep. Its edge
/// along the host is `attach` (the top, or the bottom when `below` is false), the other
/// `free`, its ends `end_a` (at xa) and `end_b` (at xb).
pub(super) fn band(
    xa: f64,
    xb: f64,
    y0: f64,
    depth: f64,
    attach_top: bool,
    ends: [&str; 2],
) -> Vec<Seg> {
    let (top, bottom) = if attach_top {
        ("attach", "free")
    } else {
        ("free", "attach")
    };
    vec![
        seg(xa, y0, top),
        seg(xb, y0, ends[1]),
        seg(xb, y0 + depth, bottom),
        seg(xa, y0 + depth, ends[0]),
    ]
}

/// One band of a band set: its piece id, its host chain (in the order the band runs along
/// it), and where its two ends are (`centre`, `plus`, `minus`).
struct BandSpec {
    id: String,
    host: Vec<(String, String)>,
    /// The piece whose frame and plane the band starts in.
    plane_of: String,
    ends: [&'static str; 2],
}

/// Sews a set of bands, one per host chain, each `ratio` times its host's length and `depth`
/// deep: below its host (a hem) or above it (a neckline), centred along it. Adjacent ends
/// (the same name in two bands) are sewn to each other; `centre` ends only when `close`.
fn band_set(
    d: &mut Draft,
    bands: Vec<BandSpec>,
    (ratio, depth): (f64, f64),
    below: bool,
    close: bool,
    what: &str,
) {
    let s_depth = depth;
    for b in &bands {
        let host_len = chain_length(d, &b.host);
        let len = ratio * host_len;
        let host = d.piece(&b.plane_of).clone();
        // The flat part of the host chain (a raglan sleeve's top is placed apart): its x span
        // in the host's frame, and which way it runs.
        let flat: Vec<(String, String)> = b
            .host
            .iter()
            .filter(|(piece, _)| !d.sleeves.iter().any(|(id, ..)| id == piece))
            .cloned()
            .collect();
        let xs: Vec<f64> = flat
            .iter()
            .flat_map(|(piece, edge)| {
                let (a, z) = ends(d, piece, edge);
                [a.x - host.origin.x, z.x - host.origin.x]
            })
            .collect();
        let (lo, hi) = xs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| {
                (l.min(*x), h.max(*x))
            });
        // Centred on the chain, except a band ending at the centre front, which starts there
        // (two such bands side by side would overlap at the centre).
        let (xa, xb) = if b.ends[0] == "centre" {
            (lo.max(0.) + 0.002, lo.max(0.) + 0.002 + len)
        } else if b.ends[1] == "centre" {
            (hi.min(0.) - 0.002 - len, hi.min(0.) - 0.002)
        } else {
            let mid = (lo + hi) / 2.;
            (mid - len / 2., mid + len / 2.)
        };
        let y0 = if below {
            // Under the lowest point of its host chain.
            let bottom = flat
                .iter()
                .flat_map(|(piece, edge)| {
                    let (a, z) = ends(d, piece, edge);
                    [host.origin.y - a.y, host.origin.y - z.y]
                })
                .fold(f64::NEG_INFINITY, f64::max);
            bottom + BAND_GAP
        } else {
            top_of(&host) - BAND_GAP - s_depth
        };
        let names = b.ends.map(|e| match e {
            "centre" => "end-centre",
            "plus" => "end-plus",
            _ => "end-minus",
        });
        let piece = Piece {
            layer: host.layer,
            ..Piece::new(
                &b.id,
                &format!(
                    "{what} {}",
                    b.id.split('-')
                        .skip_while(|w| !matches!(*w, "front" | "back"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                band(xa, xb, y0, s_depth, below, names),
                host.origin,
            )
        };
        d.pieces.push(piece);
        let ease = (ratio - 1.).abs() > 1e-12 || bent(d, &b.host);
        let attach = vec![r(&b.id, "attach")];
        let reverse = opposite(d, &flat, &attach);
        d.sew(
            &format!("{}-attach", b.id),
            b.host.clone(),
            attach,
            reverse,
            ease,
        );
    }
    // Ends: the same name on two bands meets.
    for end in ["plus", "minus", "centre"] {
        if end == "centre" && !close {
            continue;
        }
        let with: Vec<&BandSpec> = bands.iter().filter(|b| b.ends.contains(&end)).collect();
        if let [x, y] = with[..] {
            let edge = format!("end-{end}");
            sew_pair(d, &format!("{}-{end}", x.id), &x.id, &y.id, &edge, &edge);
        }
    }
}

/// Whether any segment of a chain is curved.
fn bent(d: &Draft, chain: &[(String, String)]) -> bool {
    chain.iter().any(|(piece, edge)| {
        d.piece(piece)
            .outline
            .iter()
            .any(|s| &s.name == edge && s.bend.is_some())
    })
}

/// The segments of a piece whose names start with `prefix`, in outline order.
fn named(d: &Draft, piece: &str, prefix: &str) -> Vec<(String, String)> {
    d.piece(piece)
        .outline
        .iter()
        .filter(|s| s.name.starts_with(prefix))
        .map(|s| r(piece, &s.name))
        .collect()
}

/// What the shell's raglan cut moved to the sleeve: the neck lengths and the diagonal
/// seam's length, front and back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Raglan {
    pub nf: f64,
    pub nb: f64,
    pub f: f64,
    pub k: f64,
}

/// Cuts a shell's right half for a raglan sleeve: the neckline is split at `frac` of its
/// length from the centre, and from there a straight `raglan-right` runs to the underarm,
/// replacing the shoulder and the armhole. Returns the neck length moved to the sleeve and
/// the diagonal's length.
fn raglan_cut(right: &mut Vec<Seg>, frac: f64) -> Result<(f64, f64), String> {
    let neck = right
        .iter()
        .position(|s| s.name == "neck-right")
        .ok_or("a raglan needs a neckline")?;
    let side = right
        .iter()
        .position(|s| s.name == "side-right")
        .ok_or("a raglan needs a side seam")?;
    if side != neck + 3 {
        return Err("a raglan is cut from a neckline, a shoulder and an armhole".into());
    }
    let p0 = right[neck].at;
    let p3 = right[neck + 1].at;
    let u_point = right[side].at;
    let (t, removed, first_bend) = match right[neck].bend {
        Some([p1, p2]) => {
            // The parameter at `frac` of the curve's length, by sampling.
            let n = 200;
            let pts: Vec<DVec2> = (0..=n)
                .map(|k| style::cubic(p0, p1, p2, p3, k as f64 / n as f64))
                .collect();
            let total: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
            let mut walked = 0.;
            let mut u = 1.;
            for (k, w) in pts.windows(2).enumerate() {
                let step = w[0].distance(w[1]);
                if walked + step >= frac * total {
                    u = (k as f64 + ((frac * total - walked) / step).clamp(0., 1.)) / n as f64;
                    break;
                }
                walked += step;
            }
            let (p01, p12, p23) = (p0.lerp(p1, u), p1.lerp(p2, u), p2.lerp(p3, u));
            let (p012, p123) = (p01.lerp(p12, u), p12.lerp(p23, u));
            let t = p012.lerp(p123, u);
            let rest: f64 = (0..=n)
                .map(|k| style::cubic(t, p123, p23, p3, k as f64 / n as f64))
                .collect::<Vec<_>>()
                .windows(2)
                .map(|w| w[0].distance(w[1]))
                .sum();
            (t, rest, Some([p01, p012]))
        }
        None => {
            let t = p0.lerp(p3, frac);
            (t, t.distance(p3), None)
        }
    };
    right[neck].bend = first_bend;
    right.splice(neck + 1..side, [seg(t.x, t.y, "raglan-right")]);
    Ok((removed, t.distance(u_point)))
}

/// The jacket's (or jumpsuit's) shell options.
pub(super) struct ShellSpec<'a> {
    /// The spec the neckline and shoulders are drawn from (top_right's).
    pub top: &'a GarmentSpec,
    /// Where the hem (or a band, or the trousers) attaches, below the shoulder line.
    pub e: f64,
    /// Half the hem's width.
    pub hem_x: f64,
    pub raglan: bool,
    /// Front and back planes.
    pub z: (f64, f64),
    /// How far a bodice is lengthened above its side seam.
    pub lengthen: f64,
    /// The pieces' frame origin height in the world (the shoulder line).
    pub origin_y: f64,
    /// The shoulder line runs on down the side to the hem (a cape): the side seam is sewn and
    /// there is no armhole.
    pub cape: bool,
}

/// The shell: two front halves (`bodice-front-right`, `bodice-front-left`, sewn together at
/// `front-center` unless the front is open) and a full back, sewn at the shoulders (unless
/// raglan) and the sides.
pub(super) fn shell(
    d: &mut Draft,
    b: &Block,
    sh: &ShellSpec,
    opening: FrontOpening,
) -> Result<Option<Raglan>, String> {
    let mut rag = [(0., 0.); 2];
    for front in [true, false] {
        let (mut right, under) = top_right(sh.top, b, front)?;
        if sh.cape {
            // The shoulder runs on to the hem: no armhole.
            right.retain(|s| s.name != "armhole-right");
            right.push(seg(under.x, under.y, "side-right"));
        } else {
            right.push(seg(under.x, under.y, "side-right"));
        }
        right.push(seg(sh.hem_x, sh.e, "hem-right"));
        lengthen_top(&mut right, sh.lengthen);
        if sh.raglan {
            rag[usize::from(!front)] = raglan_cut(&mut right, if front { 0.8 } else { 0.7 })?;
        }
        let origin = |x: f64, z: f64| DVec3::new(x, sh.origin_y, z);
        if front {
            let mut outline = right;
            outline.push(seg(0., sh.e, "front-center"));
            let start = outline[0].at;
            let left = mirror_path(&outline, start);
            d.pieces.push(Piece::new(
                "bodice-front-right",
                "front right",
                outline,
                origin(0.005, sh.z.0),
            ));
            d.pieces.push(Piece::new(
                "bodice-front-left",
                "front left",
                left,
                origin(-0.005, sh.z.0),
            ));
        } else {
            let outline = symmetric(right, DVec2::new(0., sh.e));
            d.pieces.push(Piece::new(
                "bodice-back",
                "back",
                outline,
                origin(0., sh.z.1),
            ));
        }
    }
    let (fr, fl, bk) = ("bodice-front-right", "bodice-front-left", "bodice-back");
    if !sh.raglan {
        sew_pair(
            d,
            "shoulder-right",
            fr,
            bk,
            "shoulder-right",
            "shoulder-right",
        );
        sew_pair(d, "shoulder-left", fl, bk, "shoulder-left", "shoulder-left");
    }
    sew_pair(d, "side-right", fr, bk, "side-right", "side-right");
    sew_pair(d, "side-left", fl, bk, "side-left", "side-left");
    if opening != FrontOpening::Open {
        sew_pair(d, "front-center", fr, fl, "front-center", "front-center");
    }
    if opening == FrontOpening::Zip {
        d.zippers.push(r(fr, "front-center"));
        d.zippers.push(r(fl, "front-center"));
    }
    Ok(sh.raglan.then_some(Raglan {
        nf: rag[0].0,
        nb: rag[1].0,
        f: rag[0].1,
        k: rag[1].1,
    }))
}

/// A jacket's block: a jacket's ease at the bust and hip, no waist shaping, an armhole deep
/// enough for its sleeve.
pub(super) fn block(body: &Body, ease: f64, sleeves: bool) -> (Block, f64) {
    let s = body.scale();
    let shoulder = (body.shoulders + 0.04) / 2.;
    let neck = (0.085 * shoulder / 0.22).min(shoulder - 0.04);
    let chest = (body.bust + ease) / 4.;
    let sleeve_width = 0.30 * s + 0.06;
    let mut armhole = (4. * chest * 0.22).max(0.17);
    if sleeves {
        let reach = (chest - shoulder).abs();
        armhole = armhole.max(
            ((sleeve_width / 2. + 0.03).powi(2) - reach * reach)
                .max(0.)
                .sqrt(),
        );
    }
    (
        Block {
            neck,
            shoulder,
            drop: 0.04,
            chest,
            underarm: 0.04 + armhole,
            waist: chest,
            waist_y: body.shoulder_y - body.waist_y,
            bust_y: body.shoulder_y - body.bust_y,
            bust_x: (0.09 * s).min(chest - 0.05),
            hip: (body.hip + 0.8 * ease) / 4.,
            strapless_top: (0., 0.),
            close_knit: false,
            bust_length: 0.,
            shoulder_length: 0.06 * s,
            strap_side: 0.,
            strap_root: 0.,
        },
        sleeve_width,
    )
}

/// The neckline a shell is drawn with: the spec's when it can take a collar or a raglan cut,
/// round otherwise (said in a note).
pub(super) fn shell_top(d: &mut Draft, spec: &GarmentSpec, straps: Straps) -> GarmentSpec {
    let neckline = match spec.neckline {
        Neckline::Round | Neckline::Scoop | Neckline::V | Neckline::Boat => spec.neckline,
        other => {
            d.notes.push(format!(
                "A {} takes a round, scoop, V or boat neckline: drawn round instead of a {}",
                spec.kind.word(),
                super::neckline_word(other)
            ));
            Neckline::Round
        }
    };
    GarmentSpec {
        neckline,
        neckline_depth_cm: spec.neckline_depth_cm,
        straps,
        ..GarmentSpec::default()
    }
}

/// The upper body's sleeves, cuffs, collar (or hood), hem band and pockets on a shell already
/// drafted. `hem_band` is false where the shell's hem is sewn to something else (a
/// jumpsuit's trousers).
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_upper(
    d: &mut Draft,
    body: &Body,
    b: &Block,
    o: &Options,
    rag: Option<Raglan>,
    sleeves: Option<(bool, f64)>,
    vertices: Option<&[DVec3]>,
    top: &GarmentSpec,
    hem_band: Option<(f64, f64)>,
) -> Result<(), String> {
    let s = body.scale();
    let close = o.opening != FrontOpening::Open;
    let cuff = (o.cuffs == Cuffs::Rib).then_some(RIB_CUFF.1 * s);
    match sleeves {
        Some((long, width)) => match rag {
            None => {
                let (length, hem, depth) =
                    add_sleeves(d, top, body, b, width, vertices, cuff.unwrap_or(0.))?;
                if cuff.is_some() {
                    for id in ["sleeve-right", "sleeve-left"] {
                        let x = width / 2.;
                        cuff_on(
                            d,
                            id,
                            (
                                DVec2::new(x + hem / 2., length),
                                DVec2::new(x - hem / 2., length),
                            ),
                            depth,
                        );
                    }
                }
                d.built.push(format!(
                    "set-in sleeves {}",
                    if long { "to the elbow" } else { "short" }
                ));
            }
            Some(rag) => {
                raglan_sleeves(d, body, rag, long, cuff, vertices)?;
                d.built.push(format!(
                    "raglan sleeves {}",
                    if long { "to the elbow" } else { "short" }
                ));
            }
        },
        None => {
            if cuff.is_some() {
                d.notes
                    .push("There are no sleeves, so no cuffs: cuffs was left out".into());
            }
        }
    }
    if cuff.is_some() && sleeves.is_some() {
        d.built.push("ribbed cuffs eased on".into());
    }
    // The neckline, from the front's centre round to the other front's, as chains.
    let (fr, fl, bk) = ("bodice-front-right", "bodice-front-left", "bodice-back");
    let neck_fr = named(d, fr, "neck");
    let neck_fl = named(d, fl, "neck");
    let mut back_chain: Vec<(String, String)> = Vec::new();
    // Back neck: its left half then its right, both running toward +x.
    let mut back_neck = named(d, bk, "neck");
    back_neck.sort_by(|x, y| {
        let (a, _) = ends(d, &x.0, &x.1);
        let (c, _) = ends(d, &y.0, &y.1);
        a.x.total_cmp(&c.x)
    });
    let sleeve_tops = |side: &str| -> Vec<(String, String)> {
        vec![
            r(&format!("sleeve-{side}"), "neck-front"),
            r(&format!("sleeve-{side}"), "neck-back"),
        ]
    };
    match o.collar {
        Collar::None => {}
        Collar::BandRib | Collar::Stand => {
            if rag.is_some() {
                // Round the back from the -x front: the left sleeve's top front to back, the
                // back's neck, the right sleeve's top back to front.
                for e in sleeve_tops("left") {
                    d.reversed.insert(e.clone());
                    back_chain.push(e);
                }
                back_chain.extend(back_neck.clone());
                for e in sleeve_tops("right").into_iter().rev() {
                    d.reversed.insert(e.clone());
                    back_chain.push(e);
                }
            } else {
                back_chain = back_neck.clone();
            }
            let (spec_band, what) = if o.collar == Collar::Stand {
                (STAND, "stand collar")
            } else {
                (RIB_NECK, "ribbed neck band")
            };
            band_set(
                d,
                vec![
                    BandSpec {
                        id: "collar-front-right".into(),
                        host: neck_fr,
                        plane_of: fr.into(),
                        ends: ["centre", "plus"],
                    },
                    BandSpec {
                        id: "collar-back".into(),
                        host: back_chain,
                        plane_of: bk.into(),
                        ends: ["minus", "plus"],
                    },
                    BandSpec {
                        id: "collar-front-left".into(),
                        host: neck_fl,
                        plane_of: fl.into(),
                        ends: ["minus", "centre"],
                    },
                ],
                (spec_band.0, spec_band.1 * s),
                false,
                close,
                what,
            );
            d.built.push(what.into());
        }
        Collar::Hood => {
            hood(
                d,
                body,
                rag.is_some(),
                neck_fr,
                neck_fl,
                back_neck,
                vertices,
            )?;
            d.built.push("a two-panel hood".into());
        }
        Collar::ShirtCollar | Collar::Lapel => unreachable!("refused in Options::of"),
    }
    if let Some((ratio, depth)) = hem_band {
        let hem_fr = named(d, fr, "hem");
        let hem_fl = named(d, fl, "hem");
        let mut hem_bk = named(d, bk, "hem");
        hem_bk.sort_by(|x, y| {
            let (a, _) = ends(d, &x.0, &x.1);
            let (c, _) = ends(d, &y.0, &y.1);
            c.x.total_cmp(&a.x)
        });
        let prefix = if o.hem_band == HemBand::Waistband {
            "waistband"
        } else {
            "hem-band"
        };
        band_set(
            d,
            vec![
                BandSpec {
                    id: format!("{prefix}-front-right"),
                    host: hem_fr,
                    plane_of: fr.into(),
                    ends: ["centre", "plus"],
                },
                BandSpec {
                    id: format!("{prefix}-back"),
                    host: hem_bk,
                    plane_of: bk.into(),
                    ends: ["minus", "plus"],
                },
                BandSpec {
                    id: format!("{prefix}-front-left"),
                    host: hem_fl,
                    plane_of: fl.into(),
                    ends: ["minus", "centre"],
                },
            ],
            (ratio, depth),
            true,
            close,
            if prefix == "waistband" {
                "waistband"
            } else {
                "ribbed hem band"
            },
        );
        d.built.push(
            if prefix == "waistband" {
                "a waistband at the hem"
            } else {
                "a ribbed hem band"
            }
            .into(),
        );
    }
    if matches!(o.pockets, Pockets::Patch | Pockets::Cargo) {
        let size = if o.pockets == Pockets::Cargo {
            DVec2::new(0.16, 0.19) * s
        } else {
            DVec2::new(0.14, 0.15) * s
        };
        for (id, sign) in [(fr, 1.), (fl, -1.)] {
            let p = d.piece(id);
            let (hem_x, e) = p
                .outline
                .iter()
                .filter(|q| q.name.starts_with("hem"))
                .map(|q| q.at)
                .fold((0f64, 0f64), |(x, y), a| (x.max(a.x.abs()), y.max(a.y)));
            let centre = DVec2::new(sign * 0.55 * hem_x, e - 0.04 * s - size.y / 2.);
            d.pockets.push(Pocket {
                host: id.into(),
                centre,
                size,
                name: if o.pockets == Pockets::Cargo {
                    "Cargo pocket".into()
                } else {
                    "Patch pocket".into()
                },
                outward: 1.,
            });
        }
        d.built.push(format!(
            "{} pockets on the fronts",
            if o.pockets == Pockets::Cargo {
                "cargo"
            } else {
                "patch"
            }
        ));
    }
    Ok(())
}

/// A ribbed cuff under a sleeve's hem (`hem`: its start and end in the sleeve's frame),
/// starting in the sleeve's own placement (and wrap) a centimetre below it, eased on and
/// closed into a tube.
fn cuff_on(d: &mut Draft, sleeve: &str, hem: (DVec2, DVec2), depth: f64) {
    let (a, b) = hem;
    let len = RIB_CUFF.0 * a.distance(b);
    let mid = (a + b) / 2.;
    let y0 = a.y.max(b.y) + BAND_GAP;
    let side = sleeve.trim_start_matches("sleeve-");
    let id = format!("cuff-{side}");
    let placement = d
        .sleeves
        .iter()
        .find(|(s, ..)| s == sleeve)
        .map(|(_, p, w)| (p.clone(), *w))
        .expect("the cuff's sleeve is placed");
    d.pieces.push(Piece::new(
        &id,
        &format!("cuff {side}"),
        band(
            mid.x - len / 2.,
            mid.x + len / 2.,
            y0,
            depth,
            true,
            ["end-a", "end-b"],
        ),
        DVec3::ZERO,
    ));
    d.sleeves.push((id.clone(), placement.0, placement.1));
    // The hem runs one way along x, the cuff's top the other or the same.
    let reverse = b.x < a.x;
    d.sew(
        &format!("{id}-attach"),
        vec![r(sleeve, "hem")],
        vec![r(&id, "attach")],
        reverse,
        true,
    );
    d.sew(
        &format!("{id}-closing"),
        vec![r(&id, "end-b")],
        vec![r(&id, "end-a")],
        true,
        false,
    );
}

/// Raglan sleeves: each takes the shoulder from the neckline to the underarm, its diagonal
/// seams exactly as long as the shell's. Placed flat beside the arm, turned to face out, its
/// front edge forward.
fn raglan_sleeves(
    d: &mut Draft,
    body: &Body,
    rag: Raglan,
    long: bool,
    cuff: Option<f64>,
    vertices: Option<&[DVec3]>,
) -> Result<(), String> {
    let s = body.scale();
    let Raglan { nf, nb, f, k } = rag;
    let width = (0.32 * s).max(0.33 * body.bust).max(nf + nb + 0.06 * s);
    let q = (width - nf - nb) / 2.;
    if !(q > 0. && q < f.min(k) - 0.02) {
        return Err("This avatar's shoulders are too narrow for a raglan sleeve".into());
    }
    let df = DVec2::new(-q, (f * f - q * q).sqrt());
    let db = DVec2::new(nf + nb + q, (k * k - q * q).sqrt());
    // Below the underarm: to the elbow (as set-in sleeves stop), or short.
    let elbow = body.arms[0][0].distance(body.arms[0][1]);
    let m = if long {
        (elbow - 0.04 - 0.06 * s).max(0.06 * s)
    } else {
        0.08 * s
    } - cuff.map_or(0., |c| c + BAND_GAP);
    let m = m.max(0.035 * s);
    let z = (0.30 * width).min(((width - 0.23 * s) / 2.).max(0.));
    let qf = df + DVec2::new(z, m);
    let qb = db + DVec2::new(-z, m);
    let shift = DVec2::new(q, 0.);
    let right: Vec<Seg> = [
        (DVec2::ZERO, "neck-front"),
        (DVec2::new(nf, 0.), "neck-back"),
        (DVec2::new(nf + nb, 0.), "raglan-back"),
        (db, "underarm-back"),
        (qb, "hem"),
        (qf, "underarm-front"),
        (df, "raglan-front"),
    ]
    .into_iter()
    .map(|(p, name)| seg(p.x + shift.x, p.y, name))
    .collect();
    // The left sleeve is its mirror image, front edge still forward.
    let left: Vec<Seg> = mirror_path(&right, right[0].at)
        .into_iter()
        .map(|mut sg| {
            sg.at.x += width;
            sg
        })
        .collect();
    let lowest =
        right.iter().map(|sg| sg.at.y).fold(0., f64::max) + cuff.map_or(0., |c| c + BAND_GAP);
    // Beside the arms, clear of everything there, the top a little over the shoulder line.
    let y_top = body.shoulder_y + 0.03;
    let side_x = vertices
        .map(|v| {
            v.iter()
                .filter(|p| p.y >= y_top - lowest - 0.05 && p.y <= y_top + 0.05)
                .map(|p| p.x.abs())
                .fold(0., f64::max)
        })
        .unwrap_or(0.40 * s)
        + CLEARANCE;
    let z_front = width / 2.;
    for (side, outline, sign) in [("right", right, 1.), ("left", left, -1.)] {
        let id = format!("sleeve-{side}");
        // Turned about y so the sleeve's x runs from front (+z) to back: the right one by a
        // quarter turn, the left (mirrored) by the opposite one, both facing out.
        let placement = Placement {
            translation: DVec3::new(
                sign * side_x,
                y_top,
                if sign > 0. { z_front } else { z_front - width },
            ),
            rotation_degrees: DVec3::new(0., 90. * sign, 0.),
        };
        d.pieces.push(Piece::new(
            &id,
            &format!("sleeve {side}"),
            outline,
            DVec3::ZERO,
        ));
        d.sleeves.push((id.clone(), placement, None));
    }
    // Diagonals: the shell's right halves run neck to underarm, its left halves underarm to
    // neck; the right sleeve's front diagonal runs underarm to neck, its back one neck to
    // underarm, the mirrored left sleeve's the other way.
    let rr = |p: &str, e: &str| vec![r(p, e)];
    d.sew(
        "raglan-front-right",
        rr("bodice-front-right", "raglan-right"),
        rr("sleeve-right", "raglan-front"),
        true,
        false,
    );
    d.sew(
        "raglan-front-left",
        rr("bodice-front-left", "raglan-left"),
        rr("sleeve-left", "raglan-front"),
        true,
        false,
    );
    d.sew(
        "raglan-back-right",
        rr("bodice-back", "raglan-right"),
        rr("sleeve-right", "raglan-back"),
        false,
        false,
    );
    d.sew(
        "raglan-back-left",
        rr("bodice-back", "raglan-left"),
        rr("sleeve-left", "raglan-back"),
        false,
        false,
    );
    for side in ["right", "left"] {
        let id = format!("sleeve-{side}");
        d.sew(
            &format!("{id}-underarm"),
            rr(&id, "underarm-back"),
            rr(&id, "underarm-front"),
            true,
            false,
        );
        if let Some(depth) = cuff {
            let p = d.piece(&id);
            let i = p.outline.iter().position(|sg| sg.name == "hem").unwrap();
            let hem = (p.outline[i].at, p.outline[(i + 1) % p.outline.len()].at);
            cuff_on(d, &id, hem, depth);
        }
    }
    Ok(())
}

/// A two-panel hood: each panel's base sewn to its half of the neckline from the centre front
/// to the centre back, the two crowns sewn to each other, the face edges free. It starts flat
/// behind the head, over the shoulders.
fn hood(
    d: &mut Draft,
    body: &Body,
    raglan: bool,
    neck_fr: Vec<(String, String)>,
    neck_fl: Vec<(String, String)>,
    back_neck: Vec<(String, String)>,
    vertices: Option<&[DVec3]>,
) -> Result<(), String> {
    let s = body.scale();
    // Each side's neckline from the centre front to the centre back.
    let back_plus: Vec<(String, String)> = back_neck
        .iter()
        .filter(|e| e.1.contains("right"))
        .cloned()
        .collect();
    let back_minus: Vec<(String, String)> = back_neck
        .iter()
        .filter(|e| e.1.contains("left"))
        .cloned()
        .collect();
    let mut plus = neck_fr;
    let mut minus: Vec<(String, String)> = neck_fl.into_iter().rev().collect();
    for e in &minus {
        d.reversed.insert(e.clone());
    }
    if raglan {
        plus.push(r("sleeve-right", "neck-front"));
        plus.push(r("sleeve-right", "neck-back"));
        // The left sleeve is mirrored: its top runs back to front.
        for e in [
            r("sleeve-left", "neck-front"),
            r("sleeve-left", "neck-back"),
        ] {
            d.reversed.insert(e.clone());
            minus.push(e);
        }
    }
    for e in back_plus.iter().rev() {
        d.reversed.insert(e.clone());
        plus.push(e.clone());
    }
    minus.extend(back_minus);
    let l = chain_length(d, &plus).max(chain_length(d, &minus));
    let a = (0.30 * s).max(0.24 * body.shoulders + 0.12 * body.bust + 0.08);
    let k = 0.46 * l;
    // Hood-local: the base from F (front) to R (back), T at the top; drawn for the +x side
    // with R near the centre line and F outward.
    let x = |u: f64| l - u + 0.003;
    let f_pt = DVec2::new(x(0.), 0.);
    let r_pt = DVec2::new(x(l), 0.);
    let t_pt = DVec2::new(x(k), -a);
    // Reversed into positive area: F → T (face) → R (crown) → F (base).
    let right = vec![
        curved(
            f_pt,
            "face",
            DVec2::new(x(-0.10 * l), -0.24 * a),
            DVec2::new(x(0.12 * l), -0.98 * a),
        ),
        curved(
            t_pt,
            "crown",
            DVec2::new(x(0.84 * l), -a),
            DVec2::new(x(1.17 * l), -0.57 * a),
        ),
        seg(r_pt.x, r_pt.y, "base"),
    ];
    let area = style::signed_area(&style::ring(&right));
    let right = if area < 0. {
        mirror_path(&right, right[0].at)
            .into_iter()
            .map(|mut sg| {
                sg.at.x = -sg.at.x;
                sg.bend = sg
                    .bend
                    .map(|[p, q]| [DVec2::new(-p.x, p.y), DVec2::new(-q.x, q.y)]);
                sg
            })
            .collect()
    } else {
        right
    };
    let left = mirror_path(&right, right[0].at);
    // Behind the head, over the back's top.
    let back = d.piece("bodice-back");
    let base_y = top_of(back) - 0.02;
    let head_back = reach(vertices, body.shoulder_y - 0.05, body.shoulder_y + 0.5, 0.3)
        .map_or(BACK_Z, |[_, b]| b - CLEARANCE);
    let z = head_back.min(back.origin.z) - LAYER_GAP;
    let origin = |dz: f64| DVec3::new(0., body.shoulder_y - base_y, z - dz);
    d.pieces.push(Piece {
        layer: 1,
        ..Piece::new("hood-right", "hood right", right, origin(0.))
    });
    d.pieces.push(Piece {
        layer: 1,
        ..Piece::new("hood-left", "hood left", left, origin(LAYER_GAP))
    });
    // The base runs F → R or R → F: the chain runs front to back.
    for (id, chain) in [("hood-right", plus), ("hood-left", minus)] {
        let p = d.piece(id);
        let i = p.outline.iter().position(|sg| sg.name == "base").unwrap();
        let start = p.outline[i].at;
        let end = p.outline[(i + 1) % p.outline.len()].at;
        // F is the end further from the centre line.
        let front_to_back = start.x.abs() > end.x.abs();
        d.sew(
            &format!("{id}-base"),
            chain,
            vec![r(id, "base")],
            !front_to_back,
            true,
        );
    }
    sew_pair(d, "hood-crown", "hood-right", "hood-left", "crown", "crown");
    Ok(())
}

/// The jacket: shell, sleeves, collar or hood, bands, pockets.
fn jacket(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    o: &Options,
) -> Result<(), String> {
    let s = body.scale();
    let straps = match spec.straps {
        Straps::Sleeveless | Straps::ShortSleeves | Straps::LongSleeves => spec.straps,
        other => {
            return Err(format!(
                "A jacket is sleeveless or has short or long sleeves, not {}",
                super::straps_word(other)
            ));
        }
    };
    let has_sleeves = straps != Straps::Sleeveless;
    let raglan = o.sleeve_style == SleeveStyle::Raglan;
    if raglan && !has_sleeves {
        return Err("A raglan jacket has sleeves: give short_sleeves or long_sleeves".into());
    }
    let top = shell_top(d, spec, straps);
    let (b, sleeve_width) = block(body, 0.14, has_sleeves);
    let length = spec.length.unwrap_or(Length::Hip);
    // The finished hem, below the shoulder line.
    let finished = match spec.length_cm {
        Some(cm) => (cm / 100.).clamp(b.underarm + 0.08, body.shoulder_y - body.floor_y - 0.02),
        // A cropped jacket ends at the waist, its band (if any) on it: cropped as a top is (7 cm
        // over the waist) it left the body only a few centimetres under the armhole.
        None if length == Length::Crop => body.shoulder_y - body.waist_y + 0.02 * s,
        None => body.shoulder_y - body.hem_y(length),
    };
    let band = match o.hem_band {
        HemBand::None => None,
        HemBand::Rib => Some((RIB_HEM.0, RIB_HEM.1 * s)),
        HemBand::Waistband => Some((WAISTBAND.0, WAISTBAND.1 * s)),
    };
    let e = finished - band.map_or(0., |b| b.1 + BAND_GAP);
    // The underarm, as the shell is lengthened above it.
    if e < b.underarm - b.shoulder_length + 0.04 * s {
        return Err(format!(
            "This jacket is too short: its hem (above any hem band) would be {:.0} cm from the \
             shoulder line, its underarm {:.0} cm",
            e * 100.,
            (b.underarm - b.shoulder_length) * 100.
        ));
    }
    // Half the hem: the chest's width down to the hip, the hip's below, flaring on a coat.
    let hip_y = body.shoulder_y - body.hip_y;
    let hem_x = if e <= hip_y {
        let t = ((e - b.underarm) / (hip_y - b.underarm)).clamp(0., 1.);
        b.chest + (b.hip.max(b.chest) - b.chest) * t
    } else {
        let flared = b.hip.max(b.chest) + 0.16 * (e - hip_y);
        flared.max(body.legs_quarter(body.shoulder_y - e))
    };
    // Flat in front of and behind the body as a dress starts, clear of the sleeves wrapped
    // round the arms; behind a raglan's sleeves, which start flat beside the arms.
    let z = planes(
        vertices,
        body.shoulder_y - e - 0.05,
        body.shoulder_y + 0.05,
        hem_x + 0.05,
    );
    let mut z = (z.0.max(FRONT_Z), z.1.min(BACK_Z));
    if raglan {
        z.1 = z.1.min(-0.25 * s);
    }
    let sh = ShellSpec {
        top: &top,
        e,
        hem_x,
        raglan,
        z,
        lengthen: b.shoulder_length,
        origin_y: body.shoulder_y,
        cape: false,
    };
    let rag = shell(d, &b, &sh, o.opening)?;
    d.built.push(format!(
        "{} jacket, {:.0} cm from the shoulder, {}",
        match length {
            Length::Crop => "cropped",
            Length::Waist => "waist-length",
            Length::Hip => "hip-length",
            Length::Knee | Length::Midi | Length::Ankle | Length::Floor => "long",
            Length::Mini => "thigh-length",
        },
        finished * 100.,
        match o.opening {
            FrontOpening::Zip => "zipped at the front (sewn shut, the zipper drawn)",
            FrontOpening::Open => "open at the front",
            _ => "closed at the front",
        }
    ));
    finish_upper(
        d,
        body,
        &b,
        o,
        rag,
        has_sleeves.then_some((straps == Straps::LongSleeves, sleeve_width)),
        vertices,
        &top,
        band,
    )
}

/// The cape: front halves and a back hanging from a shoulder line raised over the avatar's,
/// sewn along the shoulder and on down the side to the hem; open at the front by default.
fn cape(
    d: &mut Draft,
    spec: &GarmentSpec,
    body: &Body,
    vertices: Option<&[DVec3]>,
    o: &Options,
) -> Result<(), String> {
    let s = body.scale();
    if !matches!(spec.straps, Straps::Sleeveless) {
        d.notes
            .push("A cape has no sleeves or straps: straps was left out".into());
    }
    if o.cuffs != Cuffs::None || o.hem_band != HemBand::None || o.pockets != Pockets::None {
        d.notes
            .push("A cape has no cuffs, hem band or pockets here: they were left out".into());
    }
    let top = shell_top(d, spec, Straps::Sleeveless);
    let (mut b, _) = block(body, 0.20, false);
    // The shoulder line raised 2.5 cm over the avatar's, so the cape starts above it.
    let lift = 0.025;
    let origin_y = body.shoulder_y + lift;
    // Wider than the arms: the shoulder runs on 8 cm past the shoulder point and drops.
    b.shoulder += 0.08 * s;
    b.drop = 0.07 * s;
    let arms = vertices
        .map(|v| {
            v.iter()
                .filter(|p| p.y < body.shoulder_y && p.y > body.hip_y - 0.1)
                .map(|p| p.x.abs())
                .fold(0., f64::max)
        })
        .unwrap_or(0.40 * s);
    b.chest = b.shoulder + 0.01;
    b.underarm = b.drop + 0.005;
    let length = spec.length.unwrap_or(Length::Hip);
    let finished = match spec.length_cm {
        Some(cm) => (cm / 100.).clamp(0.25, origin_y - body.floor_y - 0.02),
        None => origin_y - body.hem_y(length),
    };
    let hem_x = (b.chest + 0.25 * finished).max(arms + CLEARANCE + 0.02);
    let z = planes(
        vertices,
        origin_y - finished - 0.05,
        origin_y + 0.3,
        hem_x + 0.05,
    );
    let sh = ShellSpec {
        top: &top,
        e: finished,
        hem_x,
        raglan: false,
        z,
        lengthen: 0.,
        origin_y,
        cape: true,
    };
    shell(d, &b, &sh, o.opening)?;
    d.built.push(format!(
        "cape {:.0} cm from the shoulder, {:.0} cm round its hem, sewn over the shoulders and \
         down the sides, {}",
        finished * 100.,
        hem_x * 400.,
        if o.opening == FrontOpening::Open {
            "open at the front"
        } else {
            "closed at the front"
        }
    ));
    let collar = match o.collar {
        Collar::Hood | Collar::BandRib | Collar::Stand => o.collar,
        _ => Collar::None,
    };
    let cape_o = Options {
        sleeve_style: SleeveStyle::SetIn,
        collar,
        cuffs: Cuffs::None,
        hem_band: HemBand::None,
        opening: o.opening,
        pockets: Pockets::None,
    };
    finish_upper(d, body, &b, &cape_o, None, None, vertices, &top, None)
}
