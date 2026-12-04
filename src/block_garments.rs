//! The fourteen graded block garments of patternForge, each in five sizes.
//! `garment_spec` builds its own archetypes of several of them; the two are independent.
//!
//! The drafting formulas, default style values and size grade are ported from patternForge
//! (`src/garments`, BSD 3-Clause, Copyright (c) 2026 Dan Moore; see
//! `THIRD_PARTY_NOTICES.md`). The conversion to sewn, placed [`GarmentTemplate`] pieces is
//! FashionCraft's own.
//!
//! These are dart-free development blocks for a US women's size run, drawn from fixed body
//! measurements, not from the project's avatar. Facings, belts, flaps, epaulettes and
//! waistbands are drafted as unsewn pieces held out of the simulation.
use crate::authoring::prepare_deactivate_edit;
use crate::garment::{
    GarmentTemplate,
    meshing::MeshingSettings,
    polygon::PolygonPattern,
    presets,
    seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
    template::{CutInfo, Panel, Placement},
    trims::{Trim, TrimKind},
};
use crate::model::Pattern;
use glam::{DVec2, DVec3};

/// A block garment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockGarment {
    Overcoat,
    Peacoat,
    TrenchCoat,
    SuitJacket,
    Suit,
    Waistcoat,
    Dress,
    Skirt,
    Shirt,
    Pants,
    Jumpsuit,
    Bodysuit,
    Cape,
    Coat,
}

impl BlockGarment {
    pub const ALL: [Self; 14] = [
        Self::Overcoat,
        Self::Peacoat,
        Self::TrenchCoat,
        Self::SuitJacket,
        Self::Suit,
        Self::Waistcoat,
        Self::Dress,
        Self::Skirt,
        Self::Shirt,
        Self::Pants,
        Self::Jumpsuit,
        Self::Bodysuit,
        Self::Cape,
        Self::Coat,
    ];
    /// The name the command line takes.
    pub fn id(self) -> &'static str {
        match self {
            Self::Overcoat => "overcoat",
            Self::Peacoat => "peacoat",
            Self::TrenchCoat => "trench-coat",
            Self::SuitJacket => "suit-jacket",
            Self::Suit => "suit",
            Self::Waistcoat => "waistcoat",
            Self::Dress => "dress",
            Self::Skirt => "skirt",
            Self::Shirt => "shirt",
            Self::Pants => "pants",
            Self::Jumpsuit => "jumpsuit",
            Self::Bodysuit => "bodysuit",
            Self::Cape => "cape",
            Self::Coat => "coat",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Overcoat => "Overcoat",
            Self::Peacoat => "Peacoat",
            Self::TrenchCoat => "Trench coat",
            Self::SuitJacket => "Suit jacket",
            Self::Suit => "Trouser suit",
            Self::Waistcoat => "Waistcoat",
            Self::Dress => "Dress",
            Self::Skirt => "Skirt",
            Self::Shirt => "Shirt",
            Self::Pants => "Pants",
            Self::Jumpsuit => "Jumpsuit",
            Self::Bodysuit => "Bodysuit",
            Self::Cape => "Cape",
            Self::Coat => "Coat",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.id() == id)
    }
}

/// One size of the run, body measurements in centimetres.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub name: &'static str,
    pub bust: f64,
    pub waist: f64,
    pub hip: f64,
    pub back_waist: f64,
    pub hip_depth: f64,
    pub neck: f64,
    pub wrist: f64,
    pub bicep: f64,
    pub thigh: f64,
    pub rise: f64,
    pub inseam: f64,
}

/// The five sizes: US4 and the steps patternForge grades from it (girth, length, limb).
pub fn sizes() -> [Size; 5] {
    [
        ("US4", 0.0, 0.0, 0.0),
        ("US8", 5.1, 0.8, 1.5),
        ("US12", 10.2, 1.6, 3.0),
        ("US16", 17.8, 2.6, 5.2),
        ("US20", 25.4, 3.6, 7.4),
    ]
    .map(|(name, girth, length, limb): (&str, f64, f64, f64)| Size {
        name,
        bust: 86.4 + girth,
        waist: 68.6 + girth,
        hip: 94.0 + girth,
        back_waist: 40.0 + length,
        hip_depth: 20.0 + length * 0.4,
        neck: 36.0 + girth * 0.14,
        // The shirt's baseline wrist.
        wrist: 18.0 + limb * 0.45,
        bicep: 30.0 + limb,
        thigh: 55.0 + girth * 0.55,
        rise: 27.0 + length * 0.7,
        inseam: 74.0 + length * 0.9,
    })
}

const SHOULDER_DROP: f64 = 4.0;
/// A sleeve cap is cut this much longer than its armhole and eased in.
const CAP_EASE: f64 = 1.045;

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

/// Points on an ellipse from `from` to `to` degrees, y downward.
fn arc(c: DVec2, rx: f64, ry: f64, from: f64, to: f64, steps: usize) -> Vec<DVec2> {
    (0..=steps)
        .map(|i| {
            let t = (from + (to - from) * i as f64 / steps as f64).to_radians();
            c + p(rx * t.cos(), ry * t.sin())
        })
        .collect()
}

fn length(points: &[DVec2]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Two rounds of corner cutting that keeps the ends.
fn chaikin(points: &[DVec2]) -> Vec<DVec2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut cur = points.to_vec();
    for _ in 0..2 {
        let mut next = vec![cur[0]];
        for w in cur.windows(2) {
            next.push(w[0].lerp(w[1], 0.25));
            next.push(w[0].lerp(w[1], 0.75));
        }
        next.push(cur[cur.len() - 1]);
        cur = next;
    }
    cur
}

#[derive(Clone, Copy)]
struct Torso {
    bust: f64,
    waist: f64,
    hip: f64,
    back_waist: f64,
    hip_depth: f64,
    shoulder: f64,
    neck_drop: f64,
    neck_width: f64,
    armhole_depth: f64,
    ease_bust: f64,
    ease_waist: f64,
    ease_hip: f64,
}

impl Torso {
    fn bust_half(&self) -> f64 {
        (self.bust + self.ease_bust) / 4.0
    }
    fn hip_half(&self) -> f64 {
        (self.hip + self.ease_hip) / 4.0
    }
    fn neck_half(&self) -> f64 {
        (self.neck_width / 2.0).min(self.shoulder - 1.5).max(1.0)
    }
    fn neckline(&self) -> Vec<DVec2> {
        arc(DVec2::ZERO, self.neck_half(), self.neck_drop, 90.0, 0.0, 6)
    }
    fn armhole(&self) -> Vec<DVec2> {
        arc(
            p(self.bust_half(), SHOULDER_DROP),
            self.bust_half() - self.shoulder,
            self.armhole_depth - SHOULDER_DROP,
            180.0,
            90.0,
            16,
        )
    }
    /// Underarm, waist, hip, hem.
    fn side(&self, hem_y: f64, hem_half: f64, waist: Option<DVec2>) -> Vec<DVec2> {
        let hip_y = self.back_waist + self.hip_depth;
        let waist_y = self
            .back_waist
            .max(self.armhole_depth + 2.0)
            .min(hip_y - 2.0);
        let waist_at = waist.unwrap_or_else(|| p((self.waist + self.ease_waist) / 4.0, waist_y));
        let mut chain = vec![p(self.bust_half(), self.armhole_depth)];
        if hem_y > waist_at.y + 0.01 {
            chain.push(waist_at);
        }
        if hem_y > hip_y + 0.01 {
            chain.push(p(self.hip_half(), hip_y));
        }
        chain.push(p(hem_half, hem_y));
        chaikin(&chain)
    }
}

/// A piece's outline as named runs of points, each starting where the last ended.
struct Outline {
    runs: Vec<(&'static str, Vec<DVec2>)>,
}

/// A piece in centimetres, ready to place.
struct Piece {
    id: String,
    name: String,
    points: Vec<DVec2>,
    /// `(run, first edge, edge count)` in the walking order of the outline.
    runs: Vec<(&'static str, usize, usize)>,
    /// Whether the outline was reversed to be counterclockwise.
    reversed: bool,
    sewn: bool,
    translation: DVec3,
}

impl Piece {
    /// Whether `run` of the given outline was mirrored or reversed does not change which
    /// way a seam walks it: `forward` is the direction the run was drafted in.
    fn side(&self, run: &str, forward: bool) -> Vec<BoundaryRef> {
        let &(name, _, count) = self
            .runs
            .iter()
            .find(|r| r.0 == run)
            .unwrap_or_else(|| panic!("{} has no {run}", self.id));
        let mut out: Vec<BoundaryRef> = (0..count)
            .map(|i| BoundaryRef {
                // Reversing the outline turns every edge round.
                reversed: forward == self.reversed,
                panel: self.id.clone(),
                side: Side::Top,
                edge: Some(format!("{name}-{i}")),
                range: [0., 1.],
            })
            .collect();
        if !forward {
            out.reverse();
        }
        out
    }
}

/// Builds a piece from its runs, mirrored across x = 0 for the other side of the body.
fn piece(id: &str, name: &str, outline: &Outline, mirrored: bool, translation: DVec3) -> Piece {
    let mut points: Vec<DVec2> = vec![];
    let mut runs = vec![];
    for (run, run_points) in &outline.runs {
        let start = points.len();
        // The last point of a run is the first of the next.
        for &q in &run_points[..run_points.len() - 1] {
            points.push(if mirrored { p(-q.x, q.y) } else { q });
        }
        runs.push((*run, start, points.len() - start));
    }
    let n = points.len();
    let area: f64 = (0..n)
        .map(|i| points[i].perp_dot(points[(i + 1) % n]))
        .sum();
    let reversed = area < 0.0;
    if reversed {
        points.reverse();
    }
    Piece {
        id: id.into(),
        name: name.into(),
        points,
        runs,
        reversed,
        sewn: true,
        translation,
    }
}

/// An unsewn rectangle or outline: facings, belts and the like.
fn loose(id: &str, name: &str, ring: Vec<DVec2>, at: DVec3) -> Piece {
    let mut ring = ring;
    ring.push(ring[0]);
    let outline = Outline {
        runs: vec![("edge", ring)],
    };
    let mut out = piece(id, name, &outline, false, at);
    out.sewn = false;
    out
}

fn rect(w: f64, h: f64) -> Vec<DVec2> {
    vec![p(0., 0.), p(w, 0.), p(w, h), p(0., h)]
}

struct Draft {
    pieces: Vec<Piece>,
    seams: Vec<(String, Vec<BoundaryRef>, Vec<BoundaryRef>)>,
    buttons: Vec<(String, DVec2, f64)>,
}

impl Draft {
    fn find(&self, id: &str) -> &Piece {
        self.pieces
            .iter()
            .find(|q| q.id == id)
            .expect("drafted piece")
    }
    /// Sews runs `(piece, run, forward)`; each side's runs follow one another.
    fn sew(&mut self, id: &str, a: &[(&str, &str, bool)], b: &[(&str, &str, bool)]) {
        let side = |d: &Draft, runs: &[(&str, &str, bool)]| {
            runs.iter()
                .flat_map(|&(piece, run, forward)| d.find(piece).side(run, forward))
                .collect::<Vec<_>>()
        };
        let (a, b) = (side(self, a), side(self, b));
        self.seams.push((id.into(), a, b));
    }
}

const NAPE_Y: f64 = 1.48;
const FRONT_Z: f64 = 0.24;
const BACK_Z: f64 = -0.2;

/// A sleeve cap's length.
fn cap_length(bicep: f64, cap_height: f64) -> f64 {
    let c = p(0., cap_height);
    length(&arc(c, bicep / 2., cap_height, 270., 360., 48))
        + length(&arc(c, bicep / 2., cap_height, 180., 270., 48))
}

fn bisect(mut lo: f64, mut hi: f64, below: impl Fn(f64) -> bool) -> f64 {
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if below(mid) { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

/// A set-in sleeve for armholes totalling `armhole_total`, and its width at the bicep.
fn sleeve_outline(armhole_total: f64, arm_floor: f64, len: f64, hem: f64) -> (Outline, f64) {
    let target = armhole_total * CAP_EASE;
    let mut cap_height = armhole_total / 3.2;
    let mut bicep = bisect(5., 200., |b| cap_length(b, cap_height) < target);
    if bicep < arm_floor {
        bicep = arm_floor;
        cap_height = bisect(0.5, (len * 0.9).max(6.), |h| cap_length(bicep, h) < target);
    }
    let centre = p(0., cap_height);
    let right = p(bicep / 2., cap_height);
    let left = p(-bicep / 2., cap_height);
    let outline = Outline {
        runs: vec![
            (
                "cap-front",
                arc(centre, bicep / 2., cap_height, 270., 360., 10),
            ),
            ("under-front", vec![right, p(hem / 2., len)]),
            ("hem", vec![p(hem / 2., len), p(-hem / 2., len)]),
            ("under-back", vec![p(-hem / 2., len), left]),
            (
                "cap-back",
                arc(centre, bicep / 2., cap_height, 180., 270., 10),
            ),
        ],
    };
    (outline, bicep)
}

#[derive(Clone, Copy)]
struct Jacket {
    ease: f64,
    waist_ease_share: f64,
    shoulder: f64,
    armhole_depth: f64,
    length: f64,
    hem_flare: f64,
    wrap: f64,
    break_y: f64,
    lapel_width: f64,
    facing_width: f64,
    back_neck_width: f64,
    collar_depth: f64,
    sleeve_length: f64,
    sleeve_ease_share: f64,
    cuff: f64,
    nipped: bool,
    vent: f64,
    button_rows: usize,
    button_mm: f64,
}

/// The notched lapel from the break point up to the neck point, laid out as worn and
/// reflected across the roll line.
fn lapel(break_point: DVec2, neck: DVec2, width: f64) -> Vec<DVec2> {
    let axis = neck - break_point;
    let dir = axis.normalize();
    let mut perp = p(-dir.y, dir.x);
    if perp.x < 0. {
        perp = -perp;
    }
    let at = |u: f64, v: f64| break_point + dir * (u * axis.length()) - perp * v;
    vec![
        break_point,
        at(0.50, width * 0.70),
        at(0.68, width),
        at(0.76, width * 0.55),
        at(0.90, width * 0.90),
        neck,
    ]
}

/// Front, back, sleeve, under collar and facing, left and right.
fn jacket(size: &Size, j: &Jacket) -> Draft {
    let torso = Torso {
        bust: size.bust,
        waist: size.waist,
        hip: size.hip,
        back_waist: size.back_waist,
        hip_depth: size.hip_depth,
        shoulder: j.shoulder,
        neck_drop: 2.5,
        neck_width: j.back_neck_width,
        armhole_depth: j.armhole_depth,
        ease_bust: j.ease,
        ease_waist: j.ease * j.waist_ease_share,
        ease_hip: j.ease,
    };
    let hem_half = torso.hip_half() + j.hem_flare / 4.;
    // A suit jacket is drawn in through the waist before it releases over the hip.
    let waist = j
        .nipped
        .then(|| p((size.waist + j.ease * 0.3) / 4., size.back_waist + 2.));
    let side = torso.side(j.length, hem_half, waist);
    let neck_point = p(torso.neck_half(), 0.);
    let shoulder = p(torso.shoulder, SHOULDER_DROP);
    let armhole = torso.armhole();
    let break_y = j.break_y.clamp(j.armhole_depth + 2.0, j.length - 6.0);
    let upper = lapel(p(-j.wrap, break_y), neck_point, j.lapel_width);
    let gorge = [upper[upper.len() - 2], neck_point];
    let front_hem = p(-j.wrap, j.length);
    let front = Outline {
        runs: vec![
            ("lapel", upper[..upper.len() - 1].to_vec()),
            ("gorge", gorge.to_vec()),
            ("shoulder", vec![neck_point, shoulder]),
            ("armhole", armhole.clone()),
            ("side", side.clone()),
            ("hem", vec![*side.last().unwrap(), front_hem]),
            ("edge", vec![front_hem, upper[0]]),
        ],
    };
    let cb_neck = p(0., torso.neck_drop);
    let mut back_runs = vec![
        ("neck", torso.neckline()),
        ("shoulder", vec![neck_point, shoulder]),
        ("armhole", armhole.clone()),
        ("side", side.clone()),
        ("hem", vec![*side.last().unwrap(), p(0., j.length)]),
    ];
    if j.vent > 0.1 {
        // The vent is an underlap past the centre back seam below its top.
        let top = j.length - j.vent;
        back_runs[4] = ("hem", vec![*side.last().unwrap(), p(-5., j.length)]);
        back_runs.push(("vent", vec![p(-5., j.length), p(-5., top), p(0., top)]));
        back_runs.push(("center", vec![p(0., top), cb_neck]));
    } else {
        back_runs.push(("center", vec![p(0., j.length), cb_neck]));
    }
    let back = Outline { runs: back_runs };

    let (sleeve, bicep) = sleeve_outline(
        2. * length(&armhole),
        size.bicep + j.ease * j.sleeve_ease_share,
        j.sleeve_length,
        j.cuff,
    );

    // The under collar goes round the back neck and forward along the gorge.
    let neck_len = length(&torso.neckline()) + length(&gorge);
    let d = j.collar_depth;
    let collar = Outline {
        runs: vec![
            ("center", vec![p(0., 0.), p(0., d)]),
            ("neck", vec![p(0., d), p(neck_len, d * 0.85)]),
            ("end", vec![p(neck_len, d * 0.85), p(neck_len, -d * 0.15)]),
            ("outer", vec![p(neck_len, -d * 0.15), p(0., 0.)]),
        ],
    };

    let mut facing = upper.clone();
    let dir = (neck_point - upper[0]).normalize();
    let mut perp = p(-dir.y, dir.x);
    if perp.x < 0. {
        perp = -perp;
    }
    let roll = neck_point.distance(upper[0]);
    for (u, v) in [(0.62, 0.9), (0.15, 0.55)] {
        facing.push(upper[0] + dir * (u * roll) + perp * (j.lapel_width * v));
    }
    facing.push(p(-j.wrap + j.facing_width, j.length));
    facing.push(front_hem);

    let nape = NAPE_Y;
    let mut draft = Draft {
        pieces: vec![],
        seams: vec![],
        buttons: vec![],
    };
    // The wearer's left is +x. The fronts cross, so one lies just outside the other.
    for (s, word, mirrored) in [(1., "left", false), (-1., "right", true)] {
        let m = |ring: &[DVec2]| {
            ring.iter()
                .map(|q| p(if mirrored { -q.x } else { q.x }, q.y))
                .collect::<Vec<_>>()
        };
        let lap = if mirrored { 0. } else { 0.012 };
        draft.pieces.push(piece(
            &format!("front-{word}"),
            &format!("Front {word}"),
            &front,
            mirrored,
            DVec3::new(0., nape, FRONT_Z + lap),
        ));
        draft.pieces.push(piece(
            &format!("back-{word}"),
            &format!("Back {word}"),
            &back,
            mirrored,
            // A vented back's underlaps cross too.
            DVec3::new(0., nape, BACK_Z - lap),
        ));
        draft.pieces.push(piece(
            &format!("sleeve-{word}"),
            &format!("Sleeve {word}"),
            &sleeve,
            mirrored,
            DVec3::new(
                s * (torso.bust_half() + bicep / 2. + 6.) / 100.,
                nape - 0.02,
                0.,
            ),
        ));
        draft.pieces.push(piece(
            &format!("collar-{word}"),
            &format!("Under collar {word}"),
            &collar,
            mirrored,
            DVec3::new(s * 0.002, nape + (d + 6.) / 100., BACK_Z),
        ));
        draft.pieces.push(loose(
            &format!("facing-{word}"),
            &format!("Front facing {word}"),
            m(&facing),
            DVec3::new(s * 0.9, nape, 0.),
        ));
        let [front, back, sleeve, collar] =
            ["front", "back", "sleeve", "collar"].map(|k| format!("{k}-{word}"));
        let (f, b, sl, c) = (&front[..], &back[..], &sleeve[..], &collar[..]);
        draft.sew(
            &format!("shoulder-{word}"),
            &[(f, "shoulder", true)],
            &[(b, "shoulder", true)],
        );
        draft.sew(
            &format!("side-{word}"),
            &[(f, "side", true)],
            &[(b, "side", true)],
        );
        // Armhole runs go shoulder to underarm; cap runs are drafted crown to
        // underarm on the front half and underarm to crown on the back half.
        draft.sew(
            &format!("armhole-front-{word}"),
            &[(f, "armhole", true)],
            &[(sl, "cap-front", true)],
        );
        draft.sew(
            &format!("armhole-back-{word}"),
            &[(b, "armhole", true)],
            &[(sl, "cap-back", false)],
        );
        draft.sew(
            &format!("underarm-{word}"),
            &[(sl, "under-front", true)],
            &[(sl, "under-back", false)],
        );
        // From the centre back to the collar point.
        draft.sew(
            &format!("collar-{word}"),
            &[(c, "neck", true)],
            &[(b, "neck", true), (f, "gorge", false)],
        );
    }
    draft.sew(
        "center-back",
        &[("back-left", "center", true)],
        &[("back-right", "center", true)],
    );
    draft.sew(
        "collar-center",
        &[("collar-left", "center", true)],
        &[("collar-right", "center", true)],
    );
    let first = break_y + 1.0;
    let last = (j.length - 18.0).max(first + 10.0);
    let columns: &[f64] = if j.wrap >= 6.0 { &[-1.0, 1.0] } else { &[0.0] };
    for &column in columns {
        let x = column * (j.wrap - 2.0).max(1.5);
        for row in 0..j.button_rows {
            let y = first + (last - first) * row as f64 / (j.button_rows - 1).max(1) as f64;
            draft
                .buttons
                .push(("front-left".into(), p(x, y), j.button_mm));
        }
    }
    draft
}

fn outerwear(size: &Size, kind: BlockGarment) -> Draft {
    // (length, flare, wrap, lapel width, break, collar depth, facing, ease, vent, sleeve, cuff, rows)
    let v: [f64; 11] = match kind {
        BlockGarment::Peacoat => [78., 4., 9., 11., 44., 12., 14., 18., 0., 60., 34.],
        BlockGarment::TrenchCoat => [116., 16., 9., 10., 48., 10., 14., 22., 34., 62., 36.],
        _ => [112., 12., 3., 9., 46., 9., 12., 22., 30., 62., 36.],
    };
    let [
        len,
        flare,
        wrap,
        lapel_width,
        break_y,
        collar,
        facing,
        ease,
        vent,
        sleeve,
        cuff,
    ] = v;
    let mut draft = jacket(
        size,
        &Jacket {
            ease,
            waist_ease_share: 0.9,
            shoulder: 13.5,
            armhole_depth: 24.,
            length: len,
            hem_flare: flare,
            wrap,
            break_y,
            lapel_width,
            facing_width: facing,
            back_neck_width: 13.,
            collar_depth: collar,
            sleeve_length: sleeve,
            sleeve_ease_share: 0.75,
            cuff,
            nipped: false,
            vent,
            button_rows: if kind == BlockGarment::Peacoat { 4 } else { 3 },
            button_mm: 25.,
        },
    );
    if kind == BlockGarment::TrenchCoat {
        let flap = vec![
            p(-wrap, SHOULDER_DROP),
            p(17.5, SHOULDER_DROP + 2.),
            p(16.5, SHOULDER_DROP + 30.),
            p(-wrap, SHOULDER_DROP + 26.),
        ];
        draft.pieces.push(loose(
            "storm-flap",
            "Storm flap",
            flap,
            DVec3::new(-1.4, NAPE_Y, 0.),
        ));
        draft.pieces.push(loose(
            "belt",
            "Belt",
            rect(size.waist + ease + 45., 5.),
            DVec3::new(-0.7, 0.2, 0.),
        ));
        for (word, x) in [("left", 0.9), ("right", 1.1)] {
            draft.pieces.push(loose(
                &format!("epaulette-{word}"),
                &format!("Epaulette {word}"),
                vec![p(0., 0.), p(12.5, 0.), p(12.5, 5.), p(0., 4.)],
                DVec3::new(x, 1.8, 0.),
            ));
        }
    }
    draft
}

fn suit_jacket(size: &Size) -> Draft {
    jacket(
        size,
        &Jacket {
            ease: 10.,
            waist_ease_share: 0.7,
            shoulder: 13.,
            armhole_depth: 22.,
            length: 70.,
            hem_flare: 0.,
            wrap: 2.,
            break_y: 46.,
            lapel_width: 8.,
            facing_width: 9.,
            back_neck_width: 12.,
            collar_depth: 6.4,
            sleeve_length: 60.,
            sleeve_ease_share: 0.7,
            cuff: 28.,
            nipped: true,
            vent: 0.,
            button_rows: 2,
            button_mm: 22.,
        },
    )
}

/// What differs between the trousers of the suit, the pants and the jumpsuit.
struct Legs {
    rise: f64,
    inseam: f64,
    ankle: f64,
    knee: f64,
    ease_waist: f64,
    ease_hip: f64,
    waistband: bool,
}

/// Front and back leg of each side, sewn, with an optional loose waistband.
fn trousers(size: &Size, legs: &Legs, draft: &mut Draft) {
    let &Legs {
        rise,
        inseam,
        ankle,
        knee,
        ease_waist,
        ease_hip,
        waistband,
    } = legs;
    let waist_y = NAPE_Y - size.back_waist / 100.;
    for (front, word, z) in [(true, "front", 0.2), (false, "back", -0.18)] {
        let extension = if front {
            size.hip * 0.05 + 1.
        } else {
            size.hip * 0.11 + 2.
        };
        let waist_half = (size.waist + ease_waist) / 4.;
        let hip_half = (size.hip + ease_hip) / 4.;
        let hip_y = rise * 0.42;
        let hem_y = rise + inseam;
        let knee_y = rise + inseam * 0.45;
        let crease = (extension - hip_half) / 2.;
        let crotch = p(extension, rise);
        let hip = p(0., hip_y);
        let mut crotch_run = vec![p(0., 0.)];
        crotch_run.extend(arc(
            p(extension, hip_y),
            extension,
            rise - hip_y,
            180.,
            90.,
            8,
        ));
        debug_assert!(crotch_run[1].distance(hip) < 1e-9);
        let hem_in = p(crease + ankle / 4., hem_y);
        let hem_out = p(crease - ankle / 4., hem_y);
        let out_hip = p(-hip_half, hip_y);
        let out_waist = p(-waist_half, 0.);
        let inseam_run = chaikin(&[crotch, p(crease + knee / 4., knee_y), hem_in]);
        let mut outseam = chaikin(&[hem_out, p(crease - knee / 4., knee_y), out_hip]);
        outseam.push(out_waist);
        let outline = Outline {
            runs: vec![
                ("rise", crotch_run),
                ("inseam", inseam_run),
                ("hem", vec![hem_in, hem_out]),
                ("outseam", outseam),
                ("waist", vec![out_waist, p(0., 0.)]),
            ],
        };
        for (side, mirrored, s) in [("left", false, 1.), ("right", true, -1.)] {
            // The crotch extension points to the body's middle: the left leg is the
            // drafted half mirrored.
            draft.pieces.push(piece(
                &format!("trouser-{word}-{side}"),
                &format!("Trouser {word} {side}"),
                &outline,
                !mirrored,
                DVec3::new(s * (extension + 1.) / 100., waist_y, z),
            ));
        }
    }
    if waistband {
        draft.pieces.push(loose(
            "waistband",
            "Trouser waistband",
            rect(size.waist + ease_waist + 4., 5.),
            DVec3::new(0.9, waist_y, 0.),
        ));
    }
    for side in ["left", "right"] {
        let (f, b) = (
            format!("trouser-front-{side}"),
            format!("trouser-back-{side}"),
        );
        for run in ["inseam", "outseam"] {
            draft.sew(
                &format!("{run}-{side}"),
                &[(&f, run, true)],
                &[(&b, run, true)],
            );
        }
    }
    for word in ["front", "back"] {
        draft.sew(
            &format!("{word}-rise"),
            &[(&format!("trouser-{word}-left"), "rise", true)],
            &[(&format!("trouser-{word}-right"), "rise", true)],
        );
    }
}

fn waistcoat(size: &Size) -> Draft {
    let (ease, len, point, neck_depth, wrap) = (5., 58., 5., 32f64, 2.);
    let back = Torso {
        bust: size.bust,
        waist: size.waist,
        hip: size.hip,
        back_waist: size.back_waist,
        hip_depth: size.hip_depth,
        shoulder: 10.,
        neck_drop: 2.5,
        neck_width: 13.,
        armhole_depth: 21.,
        ease_bust: ease,
        ease_waist: ease * 0.6,
        ease_hip: ease,
    };
    let waist = p(
        (size.waist + ease * 0.6) / 4.,
        (size.back_waist + 1.).max(23.),
    );
    let side = back.side(len, back.hip_half(), Some(waist));
    let neck_point = p(back.neck_half(), 0.);
    let shoulder = p(back.shoulder, SHOULDER_DROP);
    let body = |upper: Vec<DVec2>| {
        vec![
            ("neck", upper),
            ("shoulder", vec![neck_point, shoulder]),
            ("armhole", back.armhole()),
            ("side", side.clone()),
        ]
    };
    let v_start = p(-wrap, neck_depth.min(len - 8.));
    let mut front_runs = body(vec![v_start, neck_point]);
    // The front drops to a point below the centre front.
    let tip = p(-wrap, len + point);
    front_runs.push(("hem", vec![*side.last().unwrap(), tip]));
    front_runs.push(("edge", vec![tip, v_start]));
    let mut back_runs = body(back.neckline());
    back_runs.push(("hem", vec![*side.last().unwrap(), p(0., len)]));
    back_runs.push(("center", vec![p(0., len), p(0., back.neck_drop)]));
    let (front, back) = (Outline { runs: front_runs }, Outline { runs: back_runs });
    let mut draft = Draft {
        pieces: vec![],
        seams: vec![],
        buttons: vec![],
    };
    for (word, mirrored, lap) in [("left", false, 0.012), ("right", true, 0.)] {
        draft.pieces.push(piece(
            &format!("front-{word}"),
            &format!("Front {word}"),
            &front,
            mirrored,
            DVec3::new(0., NAPE_Y, FRONT_Z + lap),
        ));
        draft.pieces.push(piece(
            &format!("back-{word}"),
            &format!("Back {word}"),
            &back,
            mirrored,
            DVec3::new(0., NAPE_Y, BACK_Z),
        ));
        let (f, b) = (format!("front-{word}"), format!("back-{word}"));
        for run in ["shoulder", "side"] {
            draft.sew(
                &format!("{run}-{word}"),
                &[(&f, run, true)],
                &[(&b, run, true)],
            );
        }
    }
    draft.sew(
        "center-back",
        &[("back-left", "center", true)],
        &[("back-right", "center", true)],
    );
    let (first, last) = (neck_depth + 1., len - 4.);
    for row in 0..5 {
        let y = first + (last - first) * row as f64 / 4.;
        draft.buttons.push(("front-left".into(), p(0., y), 15.));
    }
    draft
}

/// The torso the dress, shirt, coat and one-pieces start from.
fn torso(size: &Size, shoulder: f64, armhole_depth: f64, neck_width: f64, ease: [f64; 3]) -> Torso {
    Torso {
        bust: size.bust,
        waist: size.waist,
        hip: size.hip,
        back_waist: size.back_waist,
        hip_depth: size.hip_depth,
        shoulder,
        neck_drop: 0.,
        neck_width,
        armhole_depth,
        ease_bust: ease[0],
        ease_waist: ease[1],
        ease_hip: ease[2],
    }
}

/// Front and back halves of a plain bodice, sewn at shoulder, side and centre back.
struct Bodice {
    torso: Torso,
    front_drop: f64,
    back_drop: f64,
    /// Cloth past centre front: the fronts then stay open. Zero sews them together.
    extension: f64,
    hem_y: f64,
    hem_half: f64,
}

/// Drafts and sews a bodice. Returns the total armhole length of one side and the length
/// of one side's neckline.
fn bodice(draft: &mut Draft, b: &Bodice) -> (f64, f64) {
    let (mut front, mut back) = (b.torso, b.torso);
    front.neck_drop = b.front_drop;
    back.neck_drop = b.back_drop;
    let neck_point = p(front.neck_half(), 0.);
    let shoulder = p(front.shoulder, SHOULDER_DROP);
    let side = front.side(b.hem_y, b.hem_half, None);
    let hem_end = *side.last().expect("side seam");
    let outline = |neck: Vec<DVec2>, edge_x: f64| {
        let hem = p(edge_x, b.hem_y);
        let top = neck[0];
        Outline {
            runs: vec![
                ("neck", neck),
                ("shoulder", vec![neck_point, shoulder]),
                ("armhole", front.armhole()),
                ("side", side.clone()),
                ("hem", vec![hem_end, hem]),
                ("center", vec![hem, top]),
            ],
        }
    };
    let open = b.extension > 0.;
    let mut front_neck = front.neckline();
    if open {
        front_neck.insert(0, p(-b.extension, b.front_drop));
    }
    let neck_total = length(&front_neck) + length(&back.neckline());
    let front_outline = outline(front_neck, -b.extension);
    let back_outline = outline(back.neckline(), 0.);
    for (word, mirrored, lap) in [("left", false, 0.012), ("right", true, 0.)] {
        let (f, k) = (format!("front-{word}"), format!("back-{word}"));
        draft.pieces.push(piece(
            &f,
            &format!("Front {word}"),
            &front_outline,
            mirrored,
            DVec3::new(0., NAPE_Y, FRONT_Z + if open { lap } else { 0. }),
        ));
        draft.pieces.push(piece(
            &k,
            &format!("Back {word}"),
            &back_outline,
            mirrored,
            DVec3::new(0., NAPE_Y, BACK_Z),
        ));
        for run in ["shoulder", "side"] {
            draft.sew(
                &format!("{run}-{word}"),
                &[(&f, run, true)],
                &[(&k, run, true)],
            );
        }
    }
    draft.sew(
        "center-back",
        &[("back-left", "center", true)],
        &[("back-right", "center", true)],
    );
    if !open {
        draft.sew(
            "center-front",
            &[("front-left", "center", true)],
            &[("front-right", "center", true)],
        );
    }
    (2. * length(&front.armhole()), neck_total)
}

/// Both sleeves of a bodice drafted by [`bodice`].
fn sleeves(draft: &mut Draft, torso: &Torso, armholes: f64, floor: f64, len: f64, hem: f64) {
    let (outline, bicep) = sleeve_outline(armholes, floor, len, hem);
    for (s, word, mirrored) in [(1., "left", false), (-1., "right", true)] {
        let id = format!("sleeve-{word}");
        draft.pieces.push(piece(
            &id,
            &format!("Sleeve {word}"),
            &outline,
            mirrored,
            DVec3::new(
                s * (torso.bust_half() + bicep / 2. + 6.) / 100.,
                NAPE_Y - 0.02,
                0.,
            ),
        ));
        let (f, b) = (format!("front-{word}"), format!("back-{word}"));
        draft.sew(
            &format!("armhole-front-{word}"),
            &[(&f, "armhole", true)],
            &[(&id, "cap-front", true)],
        );
        draft.sew(
            &format!("armhole-back-{word}"),
            &[(&b, "armhole", true)],
            &[(&id, "cap-back", false)],
        );
        draft.sew(
            &format!("underarm-{word}"),
            &[(&id, "under-front", true)],
            &[(&id, "under-back", false)],
        );
    }
}

/// Two collar halves, centre back to the front end, sewn to the `neck` runs of `necks`
/// (a piece id without its side, and the direction its run is walked).
fn collar(draft: &mut Draft, name: &str, len: f64, depth: f64, necks: &[(&str, bool)]) {
    let d = depth;
    let outline = Outline {
        runs: vec![
            ("center", vec![p(0., 0.), p(0., d)]),
            ("neck", vec![p(0., d), p(len, d * 0.85)]),
            ("end", vec![p(len, d * 0.85), p(len, -d * 0.15)]),
            ("outer", vec![p(len, -d * 0.15), p(0., 0.)]),
        ],
    };
    for (s, word, mirrored) in [(1., "left", false), (-1., "right", true)] {
        let id = format!("collar-{word}");
        draft.pieces.push(piece(
            &id,
            &format!("{name} {word}"),
            &outline,
            mirrored,
            DVec3::new(s * 0.002, NAPE_Y + (d + 6.) / 100., BACK_Z),
        ));
        let parts: Vec<(String, bool)> = necks
            .iter()
            .map(|&(part, forward)| (format!("{part}-{word}"), forward))
            .collect();
        let sides: Vec<(&str, &str, bool)> = parts
            .iter()
            .map(|(part, forward)| (part.as_str(), "neck", *forward))
            .collect();
        draft.sew(&id, &[(&id, "neck", true)], &sides);
    }
    draft.sew(
        "collar-center",
        &[("collar-left", "center", true)],
        &[("collar-right", "center", true)],
    );
}

fn empty_draft() -> Draft {
    Draft {
        pieces: vec![],
        seams: vec![],
        buttons: vec![],
    }
}

/// Left and right copies of an unsewn piece, `x` metres out to each side.
fn loose_pair(draft: &mut Draft, id: &str, name: &str, ring: &[DVec2], x: f64, y: f64) {
    for (s, word) in [(1., "left"), (-1., "right")] {
        draft.pieces.push(loose(
            &format!("{id}-{word}"),
            &format!("{name} {word}"),
            ring.iter().map(|q| p(s * q.x, q.y)).collect(),
            DVec3::new(s * x, y, 0.),
        ));
    }
}

/// The top band of a bodice half, down to 6 cm below its neckline.
fn neck_facing(mut torso: Torso, drop: f64) -> Vec<DVec2> {
    torso.neck_drop = drop;
    let limit = drop + 6.;
    let mut ring = torso.neckline();
    let armhole = torso.armhole();
    ring.push(armhole[0]);
    for w in armhole.windows(2) {
        if w[1].y < limit {
            ring.push(w[1]);
        } else {
            ring.push(w[0].lerp(w[1], (limit - w[0].y) / (w[1].y - w[0].y)));
            break;
        }
    }
    ring.push(p(0., limit));
    ring
}

/// Sleeveless A-line dress with a centre back seam and neckline facings.
fn dress(size: &Size) -> Draft {
    let (ease, len, flare) = (6., 100., 10.);
    let t = torso(size, 12.5, 22., 12., [ease, ease * 0.7, ease]);
    let mut draft = empty_draft();
    bodice(
        &mut draft,
        &Bodice {
            torso: t,
            front_drop: 7.,
            back_drop: 2.,
            extension: 0.,
            hem_y: len,
            hem_half: t.hip_half() + flare / 4.,
        },
    );
    for (id, name, drop, x) in [
        ("front-facing", "Front neckline facing", 7., 0.9),
        ("back-facing", "Back neckline facing", 2., 1.3),
    ] {
        loose_pair(&mut draft, id, name, &neck_facing(t, drop), x, NAPE_Y);
    }
    draft
}

/// Classic-fit button-front shirt.
fn shirt(size: &Size) -> Draft {
    let (ease, len, placket, drop) = (14., 72., 2.2, 7.5);
    let t = torso(size, 12.5, 22., 12., [ease, ease * 0.9, ease]);
    let mut draft = empty_draft();
    let (armholes, neck) = bodice(
        &mut draft,
        &Bodice {
            torso: t,
            front_drop: drop,
            back_drop: 2.2,
            extension: placket,
            hem_y: len,
            hem_half: t.hip_half() + 2. / 4.,
        },
    );
    sleeves(&mut draft, &t, armholes, size.bicep + ease * 0.6, 58., 24.);
    // patternForge's collar is the neckline between the centre lines plus 0.6 plackets.
    collar(
        &mut draft,
        "Collar and stand",
        neck - placket * 0.4,
        3.5,
        &[("back", true), ("front", false)],
    );
    let cuff = rect(size.wrist + 3., 6.);
    loose_pair(&mut draft, "cuff", "Cuff", &cuff, 1.0, 0.9);
    let strip = rect(placket, len);
    loose_pair(&mut draft, "placket", "Button placket", &strip, 1.4, NAPE_Y);
    let (first, last) = (drop + 2., len - 6.);
    for row in 0..7 {
        let y = first + (last - first) * row as f64 / 6.;
        draft.buttons.push(("front-left".into(), p(0., y), 11.));
    }
    draft
}

/// A-line coat with a centre front closure, collar and underarm gussets.
fn coat(size: &Size) -> Draft {
    let (ease, len, flare, depth) = (16., 115., 14., 22.);
    let t = torso(size, 13., depth, 12., [ease, ease * 0.8, ease]);
    let mut draft = empty_draft();
    let (armholes, neck) = bodice(
        &mut draft,
        &Bodice {
            torso: t,
            front_drop: 8.,
            back_drop: 2.5,
            extension: 3.,
            hem_y: len,
            hem_half: t.hip_half() + flare / 4.,
        },
    );
    sleeves(&mut draft, &t, armholes, size.bicep + ease * 0.7, 58., 40.);
    collar(
        &mut draft,
        "Collar",
        neck,
        7.,
        &[("back", true), ("front", false)],
    );
    loose_pair(
        &mut draft,
        "gusset",
        "Underarm gusset",
        &rect(7., 7.),
        1.0,
        0.9,
    );
    let (first, last) = (depth + 4., len - 16.);
    for row in 0..4 {
        let y = first + (last - first) * row as f64 / 3.;
        draft.buttons.push(("front-left".into(), p(0., y), 22.));
    }
    draft
}

/// A-line skirt: front and back halves, with a loose waistband.
fn skirt(size: &Size) -> Draft {
    let (len, flare, ease_waist, ease_hip, band) = (60., 24., 2., 4., 4.);
    let waist_half = (size.waist + ease_waist) / 4.;
    let hip_half = (size.hip + ease_hip) / 4.;
    let hem_half = (hip_half + flare / 4.).max(hip_half * 0.92);
    let side = chaikin(&[
        p(waist_half, 0.),
        p(hip_half, size.hip_depth),
        p(hem_half, len),
    ]);
    let outline = Outline {
        runs: vec![
            ("waist", vec![p(0., 0.), p(waist_half, 0.)]),
            ("side", side),
            ("hem", vec![p(hem_half, len), p(0., len)]),
            ("center", vec![p(0., len), p(0., 0.)]),
        ],
    };
    let waist_y = NAPE_Y - size.back_waist / 100.;
    let mut draft = empty_draft();
    for (word, mirrored) in [("left", false), ("right", true)] {
        for (part, title, z) in [("front", "Front", FRONT_Z), ("back", "Back", BACK_Z)] {
            draft.pieces.push(piece(
                &format!("{part}-{word}"),
                &format!("{title} {word}"),
                &outline,
                mirrored,
                DVec3::new(0., waist_y, z),
            ));
        }
        draft.sew(
            &format!("side-{word}"),
            &[(&format!("front-{word}"), "side", true)],
            &[(&format!("back-{word}"), "side", true)],
        );
    }
    for part in ["front", "back"] {
        draft.sew(
            &format!("center-{part}"),
            &[(&format!("{part}-left"), "center", true)],
            &[(&format!("{part}-right"), "center", true)],
        );
    }
    draft.pieces.push(loose(
        "waistband",
        "Waistband",
        rect(size.waist + ease_waist + 4., band),
        DVec3::new(0.9, waist_y, 0.),
    ));
    draft
}

/// Straight-leg trousers.
fn pants(size: &Size) -> Draft {
    let mut draft = empty_draft();
    // Rise and inseam are style values in patternForge, so they do not grade.
    let legs = Legs {
        rise: 27.,
        inseam: 74.,
        ankle: 34.,
        knee: 34.,
        ease_waist: 2.,
        ease_hip: 4.,
        waistband: true,
    };
    trousers(size, &legs, &mut draft);
    draft
}

/// Sleeveless bodice joined to straight trousers at the waist.
fn jumpsuit(size: &Size) -> Draft {
    let (ease, ease_hip) = (8., 5.);
    let ease_waist = ease * 0.75;
    let t = torso(size, 12.5, 21., 13., [ease, ease_waist, ease_hip]);
    let mut draft = empty_draft();
    bodice(
        &mut draft,
        &Bodice {
            torso: t,
            front_drop: 10.,
            back_drop: 2.5,
            extension: 0.,
            hem_y: size.back_waist,
            hem_half: (size.waist + ease_waist) / 4.,
        },
    );
    let legs = Legs {
        rise: 28.,
        inseam: 76.,
        ankle: 40.,
        knee: 40.,
        ease_waist,
        ease_hip,
        waistband: false,
    };
    trousers(size, &legs, &mut draft);
    for part in ["front", "back"] {
        for side in ["left", "right"] {
            draft.sew(
                &format!("waist-{part}-{side}"),
                &[(&format!("{part}-{side}"), "hem", true)],
                &[(&format!("trouser-{part}-{side}"), "waist", true)],
            );
        }
    }
    draft
}

/// Sleeveless knit bodysuit cut with negative ease. The gusset is left unsewn.
fn bodysuit(size: &Size) -> Draft {
    let (ease, rise_y, leg_y, crotch_half) = (-6., 68., 58., 4.5);
    let t = torso(size, 10., 20., 14., [ease, ease, ease]);
    let waist_half = (size.waist + ease) / 4.;
    let hip_half = t.hip_half();
    let hip_y = size.back_waist + size.hip_depth;
    let mut side = vec![p(t.bust_half(), t.armhole_depth)];
    if leg_y > size.back_waist + 1. {
        side.push(p(waist_half, size.back_waist));
    }
    if leg_y > hip_y + 1. {
        side.push(p(hip_half, hip_y));
    }
    let side_half = if leg_y > hip_y + 1. {
        hip_half * 0.97
    } else {
        let u = (leg_y - size.back_waist) / (hip_y - size.back_waist).max(1.);
        waist_half + (hip_half - waist_half) * u.clamp(0., 1.)
    };
    side.push(p(side_half, leg_y));
    let side = chaikin(&side);
    let mut draft = empty_draft();
    for (part, title, drop, crotch, z) in [
        ("front", "Front", 12., crotch_half, FRONT_Z),
        ("back", "Back", 4., crotch_half * 1.45, BACK_Z),
    ] {
        let mut body = t;
        body.neck_drop = drop;
        let outline = Outline {
            runs: vec![
                ("neck", body.neckline()),
                (
                    "shoulder",
                    vec![p(body.neck_half(), 0.), p(body.shoulder, SHOULDER_DROP)],
                ),
                ("armhole", body.armhole()),
                ("side", side.clone()),
                (
                    "leg",
                    chaikin(&[
                        p(side_half, leg_y),
                        p(side_half * 0.62, leg_y + (rise_y - leg_y) * 0.55),
                        p(crotch, rise_y),
                    ]),
                ),
                ("crotch", vec![p(crotch, rise_y), p(0., rise_y)]),
                ("center", vec![p(0., rise_y), p(0., drop)]),
            ],
        };
        for (word, mirrored) in [("left", false), ("right", true)] {
            draft.pieces.push(piece(
                &format!("{part}-{word}"),
                &format!("{title} {word}"),
                &outline,
                mirrored,
                DVec3::new(0., NAPE_Y, z),
            ));
        }
        draft.sew(
            &format!("center-{part}"),
            &[(&format!("{part}-left"), "center", true)],
            &[(&format!("{part}-right"), "center", true)],
        );
    }
    for word in ["left", "right"] {
        for run in ["shoulder", "side"] {
            draft.sew(
                &format!("{run}-{word}"),
                &[(&format!("front-{word}"), run, true)],
                &[(&format!("back-{word}"), run, true)],
            );
        }
    }
    draft.pieces.push(loose(
        "gusset",
        "Crotch gusset",
        rect(crotch_half * 2., 12.),
        DVec3::new(0.9, 0.8, 0.),
    ));
    draft
}

/// Half-circle cape in two quarter sectors, joined at centre back, with a collar.
/// The arm slits of the original are not carried over.
fn cape(size: &Size) -> Draft {
    let (len, neck_ease, collar_depth) = (95., 10., 8.);
    // Unlike patternForge, the radius makes the two quarters' inner edges add up to the
    // neck opening. There they add up to half of it and the collar does not fit.
    let inner = (size.neck + neck_ease) / std::f64::consts::PI;
    let outer = inner + len;
    let mut neck = arc(DVec2::ZERO, inner, inner, 90., 0., 15);
    let mut hem = arc(DVec2::ZERO, outer, outer, 0., 90., 15);
    // Runs must meet exactly.
    (neck[0], neck[15]) = (p(0., inner), p(inner, 0.));
    (hem[0], hem[15]) = (p(outer, 0.), p(0., outer));
    let neck_length = length(&neck);
    let outline = Outline {
        runs: vec![
            ("neck", neck),
            ("front", vec![p(inner, 0.), p(outer, 0.)]),
            ("hem", hem),
            ("center", vec![p(0., outer), p(0., inner)]),
        ],
    };
    let mut draft = empty_draft();
    for (word, mirrored) in [("left", false), ("right", true)] {
        draft.pieces.push(piece(
            &format!("cape-{word}"),
            &format!("Cape {word}"),
            &outline,
            mirrored,
            DVec3::new(0., NAPE_Y + inner / 100., BACK_Z),
        ));
    }
    draft.sew(
        "center-back",
        &[("cape-left", "center", true)],
        &[("cape-right", "center", true)],
    );
    collar(
        &mut draft,
        "Collar",
        neck_length,
        collar_depth,
        &[("cape", true)],
    );
    draft
}

/// `garment` in `size` as a sewn template, placed around a standing body.
pub fn build(garment: BlockGarment, size: &Size) -> Result<GarmentTemplate, String> {
    let mut draft = match garment {
        BlockGarment::Overcoat | BlockGarment::Peacoat | BlockGarment::TrenchCoat => {
            outerwear(size, garment)
        }
        BlockGarment::SuitJacket => suit_jacket(size),
        BlockGarment::Suit => {
            let mut d = suit_jacket(size);
            // patternForge's suit takes a longer inseam and rise than its sizes list.
            let legs = Legs {
                rise: size.rise + 1.,
                inseam: size.inseam + 2.,
                ankle: 44.,
                knee: 44.,
                ease_waist: 2.,
                ease_hip: 6.,
                waistband: true,
            };
            trousers(size, &legs, &mut d);
            d
        }
        BlockGarment::Waistcoat => waistcoat(size),
        BlockGarment::Dress => dress(size),
        BlockGarment::Skirt => skirt(size),
        BlockGarment::Shirt => shirt(size),
        BlockGarment::Pants => pants(size),
        BlockGarment::Jumpsuit => jumpsuit(size),
        BlockGarment::Bodysuit => bodysuit(size),
        BlockGarment::Cape => cape(size),
        BlockGarment::Coat => coat(size),
    };
    let mut template = presets::empty();
    template.name = format!("{} · {}", garment.label(), size.name);
    let fabric = template.fabrics[0].id.clone();
    let mut origins = vec![];
    let mut loose_ids = vec![];
    for q in draft.pieces.drain(..) {
        let min = q.points.iter().fold(DVec2::INFINITY, |a, &b| a.min(b));
        let max = q.points.iter().fold(DVec2::NEG_INFINITY, |a, &b| a.max(b));
        let points: Vec<DVec2> = q.points.iter().map(|&v| (v - min) / 100.).collect();
        // Edge names in the outline's own order.
        let n = points.len();
        let mut edges = vec![String::new(); n];
        for &(run, start, count) in &q.runs {
            for i in 0..count {
                // Reversing the points sends edge k to n - 2 - k.
                let k = start + i;
                let at = if q.reversed { (2 * n - 2 - k) % n } else { k };
                edges[at] = format!("{run}-{i}");
            }
        }
        origins.push((q.id.clone(), min));
        let translation = q.translation + DVec3::new(min.x / 100., -min.y / 100., 0.);
        let size_m = (max - min) / 100.;
        template.panels.push(Panel {
            id: q.id.clone(),
            name: q.name.clone(),
            pattern: Pattern {
                width: size_m.x,
                height: size_m.y,
                nx: 1,
                ny: 1,
            },
            polygon: Some(PolygonPattern {
                points,
                edges,
                subdivisions: 0,
                meshing: Some(MeshingSettings {
                    target_edge_m: 0.04,
                    ..Default::default()
                }),
                curves: Default::default(),
                holes: vec![],
                lines: vec![],
                target_lengths: Default::default(),
                seam_allowances: Default::default(),
                notches: Default::default(),
            }),
            fabric: fabric.clone(),
            grain_degrees: 90.,
            placement: Placement {
                translation,
                ..Default::default()
            },
            layout_2d: None,
            layout_rotation_degrees: 0.,
            pins: vec![],
            pin_points: vec![],
            cutting: CutInfo::default(),
        });
        if !q.sewn {
            loose_ids.push(q.id);
        }
    }
    for (id, a, b) in draft.seams {
        let mut a = a.into_iter();
        let mut b = b.into_iter();
        template.seams.push(SeamSpec {
            id,
            a: a.next().ok_or("empty seam side")?,
            b: b.next().ok_or("empty seam side")?,
            a_tail: a.collect(),
            b_tail: b.collect(),
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
    }
    for (i, (panel_id, at, mm)) in draft.buttons.into_iter().enumerate() {
        let min = origins
            .iter()
            .find(|o| o.0 == panel_id)
            .ok_or("button on a missing piece")?
            .1;
        template.trims.push(Trim {
            id: format!("button-{}", i + 1),
            panel_id,
            kind: TrimKind::Button {
                center_m: (at - min) / 100.,
                diameter_m: mm / 1000.,
            },
        });
    }
    let compiled = template.compile()?;
    if loose_ids.is_empty() {
        return Ok(template);
    }
    // Facings, belts and the like stay where they lie: present, but not simulated.
    let (edit, _) = prepare_deactivate_edit(
        &template,
        &compiled,
        &compiled.initial_state,
        &loose_ids,
        true,
        false,
    )?;
    edit.template.compile()?;
    Ok(edit.template)
}
