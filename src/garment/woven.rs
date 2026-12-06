//! Woven fabric maps made from threads, and woven bands laid along garment edges.
//!
//! A [`WeaveSpec`] (thread density, warp and weft colour sequences and a weave draft) is woven
//! into the maps of one repeat: base colour, normal, roughness, metalness, height and ambient
//! occlusion and opacity. Every thread runs all the way through the cloth as a rounded,
//! twisted cord in its own colour, rising over the threads it crosses and diving under them
//! as the draft says; its rounding, its twist and its rise and fall give the height and
//! normal map, it is darker in the occlusion map where it dives, and its fibre gives
//! roughness and metalness (gold: metal 1, glossy). Between threads the cloth is open.
//!
//! Two modes share the generator ([`WeaveMode`]): an endless fabric, repeating both ways, and
//! a band of a set width, repeating only along its length (the warp), with a selvedge on
//! each long side where the weft turns.
//!
//! A [`WovenBand`] lays a band along a named boundary edge of a panel. Its coordinates come
//! from the rest geometry ([`band_field`]): a point lies in the band when its distance in the
//! 2D pattern to the edge is under the band's width, and the coordinate along the band is the
//! arc length along the edge. Across a seam at an edge's end, the band on the next edge
//! continues the arc-length phase. Looks only: nothing here changes the cloth's mechanics.
use super::appearance::{FabricAppearance, FabricTexture};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Pixel size the generator aims for, mm.
pub const TARGET_MM_PER_PX: f64 = 0.1;
/// Fewest pixels a thread is drawn with when the map's size allows: enough for its twist.
pub const MIN_PX_PER_THREAD: u32 = 12;
/// Largest side of a generated map, pixels.
pub const MAX_SIDE_PX: u32 = 4096;
/// Densities the generator accepts, threads per centimetre.
pub const THREADS_PER_CM: std::ops::RangeInclusive<f64> = 2.0..=60.0;
/// Band widths the generator accepts, mm.
pub const BAND_WIDTH_MM: std::ops::RangeInclusive<f64> = 3.0..=300.0;

/// What a thread is spun from: it sets the roughness, the metalness and the twist of the
/// thread, each of which a thread may also set for itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fibre {
    #[default]
    Wool,
    Linen,
    Silk,
    /// Metal thread (gold): metalness 1 and low roughness.
    Gold,
    Cotton,
    Hemp,
    /// Metal thread, like gold; give it a pale grey colour.
    Silver,
    /// Smooth man-made filament (polyester, nylon): hardly any twist to see, a soft sheen.
    Synthetic,
}

impl Fibre {
    pub const ALL: [Self; 8] = [
        Self::Wool,
        Self::Cotton,
        Self::Linen,
        Self::Hemp,
        Self::Silk,
        Self::Synthetic,
        Self::Gold,
        Self::Silver,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Wool => "Wool",
            Self::Linen => "Linen",
            Self::Silk => "Silk",
            Self::Gold => "Gold",
            Self::Cotton => "Cotton",
            Self::Hemp => "Hemp",
            Self::Silver => "Silver",
            Self::Synthetic => "Synthetic",
        }
    }
    /// Perceptual roughness of a float of this fibre.
    pub fn roughness(self) -> f64 {
        match self {
            Self::Wool => 0.86,
            Self::Linen => 0.72,
            Self::Silk => 0.42,
            Self::Gold => 0.26,
            Self::Cotton => 0.8,
            Self::Hemp => 0.78,
            Self::Silver => 0.3,
            Self::Synthetic => 0.5,
        }
    }
    /// Length of one turn of the thread's twist, in thread pitches, and how deep the grooves
    /// between its plies are (0 to 1): wool is loosely plied, silk fine and smooth, gold a
    /// metal strip wound round a core.
    pub fn twist(self) -> (f64, f64) {
        match self {
            Self::Wool => (0.62, 0.55),
            Self::Linen => (0.8, 0.45),
            Self::Silk => (0.45, 0.22),
            Self::Gold | Self::Silver => (0.4, 0.5),
            Self::Cotton => (0.55, 0.4),
            Self::Hemp => (0.9, 0.5),
            Self::Synthetic => (0.5, 0.15),
        }
    }
    /// How hairy a thread of this fibre is, 0 (a bare filament) to 1: the stray fibres that
    /// stand off it and the streaks of the fibres along it.
    pub fn hairiness(self) -> f64 {
        match self {
            Self::Wool => 1.,
            Self::Hemp => 0.6,
            Self::Cotton => 0.5,
            Self::Linen => 0.3,
            Self::Silk => 0.06,
            Self::Synthetic | Self::Gold | Self::Silver => 0.,
        }
    }
    pub fn metalness(self) -> f64 {
        if matches!(self, Self::Gold | Self::Silver) {
            1.
        } else {
            0.
        }
    }
}

fn is_default_fibre(f: &Fibre) -> bool {
    *f == Fibre::Wool
}

/// One thread of a colour sequence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    pub color_srgb: [u8; 3],
    #[serde(default, skip_serializing_if = "is_default_fibre")]
    pub fibre: Fibre,
    /// Colours of the other plies twisted into the thread (a marl): the twist shows
    /// `color_srgb` and these in turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plies: Vec<[u8; 3]>,
    /// Space-dyed thread: the colours that follow `color_srgb` along its length, each over
    /// `dye_length_mm`, then round again. With several plies, each ply is dyed out of step
    /// with the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dyed: Vec<[u8; 3]>,
    /// Length of each dyed colour along the thread, mm.
    #[serde(
        default = "default_dye_length",
        skip_serializing_if = "is_default_dye_length"
    )]
    pub dye_length_mm: f64,
    /// Thickness relative to the other threads: 1 fills the weave's `cover` of its spacing.
    /// A thread is never wider than its spacing.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub thickness: f64,
    /// Spun S, the other way round from the usual Z: the ridges of the twist lean the other
    /// way.
    #[serde(default, skip_serializing_if = "is_false")]
    pub s_twist: bool,
    /// How tightly the thread is twisted, relative to its fibre's own twist: 2 has twice the
    /// turns in a length, 0.5 half.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub twist: f64,
    /// Depth of the grooves between the plies, 0 (smooth) to 1, in place of the fibre's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove: Option<f64>,
    /// Perceptual roughness, 0 to 1, in place of the fibre's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    /// Metalness, 0 to 1, in place of the fibre's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metalness: Option<f64>,
    /// Hairiness, 0 to 1, in place of the fibre's own: stray fibres standing off the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hairiness: Option<f64>,
}

fn one() -> f64 {
    1.
}
fn is_one(v: &f64) -> bool {
    *v == 1.
}
fn is_false(v: &bool) -> bool {
    !*v
}

/// Range of a thread's relative thickness.
pub const THREAD_THICKNESS: std::ops::RangeInclusive<f64> = 0.3..=2.0;
/// Range of a thread's relative twist.
pub const THREAD_TWIST: std::ops::RangeInclusive<f64> = 0.25..=4.0;

fn default_dye_length() -> f64 {
    40.
}
fn is_default_dye_length(v: &f64) -> bool {
    *v == default_dye_length()
}

/// Threads an uneven or hairy weave's tile spans at least, each way.
pub const UNEVEN_TILE_THREADS: usize = 32;
/// How far the fibres at the edge of the hairiest thread stand out of it and leave gaps in
/// it, in half thread widths.
const EDGE_FRINGE: f64 = 0.5;
/// Fibres drawn side by side on one ply of a thread.
const FIBRES_PER_PLY: f64 = 5.;
/// Stray fibres standing off one thread pitch of the hairiest thread.
const HAIRS_PER_PITCH: f64 = 2.5;

/// Longest stretch of thread a tile is lengthened to, to show a space-dyed thread's colours, mm.
pub const MAX_DYE_REPEAT_MM: f64 = 160.;

impl Thread {
    pub fn new(color_srgb: [u8; 3], fibre: Fibre) -> Self {
        Self {
            color_srgb,
            fibre,
            plies: vec![],
            dyed: vec![],
            dye_length_mm: default_dye_length(),
            thickness: 1.,
            s_twist: false,
            twist: 1.,
            groove: None,
            roughness: None,
            metalness: None,
            hairiness: None,
        }
    }
    /// Hairiness: the thread's own, or its fibre's.
    pub fn hairiness(&self) -> f64 {
        self.hairiness.unwrap_or(self.fibre.hairiness())
    }
    /// Perceptual roughness: the thread's own, or its fibre's.
    pub fn roughness(&self) -> f64 {
        self.roughness.unwrap_or(self.fibre.roughness())
    }
    /// Metalness: the thread's own, or its fibre's.
    pub fn metalness(&self) -> f64 {
        self.metalness.unwrap_or(self.fibre.metalness())
    }
    /// Length of one turn of the twist in thread pitches, the depth of its grooves (0 to 1)
    /// and which way it leans (1: Z, -1: S).
    pub fn twist(&self) -> (f64, f64, f64) {
        let (turn, depth) = self.fibre.twist();
        (
            turn / self.twist,
            self.groove.unwrap_or(depth),
            if self.s_twist { -1. } else { 1. },
        )
    }
    /// A plied, space-dyed thread.
    pub fn variegated(
        color_srgb: [u8; 3],
        fibre: Fibre,
        plies: Vec<[u8; 3]>,
        dyed: Vec<[u8; 3]>,
        dye_length_mm: f64,
    ) -> Self {
        Self {
            plies,
            dyed,
            dye_length_mm,
            ..Self::new(color_srgb, fibre)
        }
    }
    fn validate(&self) -> Result<(), String> {
        if self.plies.len() > 7 || self.dyed.len() > 15 {
            return Err("A thread has up to 8 plies and 16 dyed colours".into());
        }
        if !(2.0..=1000.0).contains(&self.dye_length_mm) {
            return Err("A dyed colour runs 2 to 1000 mm along the thread".into());
        }
        if !THREAD_THICKNESS.contains(&self.thickness) {
            return Err("A thread's thickness is 0.3 to 2 times the others'".into());
        }
        if !THREAD_TWIST.contains(&self.twist) {
            return Err("A thread's twist is 0.25 to 4 times its fibre's".into());
        }
        if [self.groove, self.roughness, self.metalness, self.hairiness]
            .iter()
            .flatten()
            .any(|v| !(0.0..=1.0).contains(v))
        {
            return Err(
                "A thread's groove depth, roughness, metalness and hairiness are 0 to 1".into(),
            );
        }
        Ok(())
    }
    /// Length of thread after which the dyed colours come round again, mm (0 when not dyed).
    fn dye_cycle_mm(&self) -> f64 {
        if self.dyed.is_empty() {
            0.
        } else {
            (self.dyed.len() + 1) as f64 * self.dye_length_mm
        }
    }
    /// The colour of ply `ply` at `turns` of the dye cycle along the thread.
    fn color_at(&self, ply: usize, turns: f64) -> [u8; 3] {
        let plies = self.plies.len() + 1;
        // The plies' own colours when the thread is not dyed; dyed, every ply runs through
        // the dye colours, each out of step with the next.
        if self.dyed.is_empty() {
            return if ply.is_multiple_of(plies) {
                self.color_srgb
            } else {
                self.plies[ply % plies - 1]
            };
        }
        let n = self.dyed.len() + 1;
        let color = |k: usize| {
            let k = k % n;
            let dye = if k == 0 {
                self.color_srgb
            } else {
                self.dyed[k - 1]
            };
            // A ply of another colour tints the dye it took.
            if ply.is_multiple_of(plies) {
                dye
            } else {
                let own = self.plies[ply % plies - 1];
                [0, 1, 2].map(|c| ((u16::from(dye[c]) * 3 + u16::from(own[c])) / 4) as u8)
            }
        };
        let at = (turns + (ply % plies) as f64 / plies as f64).rem_euclid(1.) * n as f64;
        let (k, f) = (at.floor() as usize, at.fract());
        // Colours run into each other over the last quarter of a stretch.
        let t = ((f - 0.75) / 0.25).clamp(0., 1.);
        let t = t * t * (3. - 2. * t);
        let (a, b) = (color(k), color(k + 1));
        [0, 1, 2].map(|c| (f64::from(a[c]) * (1. - t) + f64::from(b[c]) * t).round() as u8)
    }
}

/// A card of tablet weaving: the warp threads in its four holes (indices into the warp
/// sequence), and its threading direction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub holes: [usize; 4],
    /// Threaded Z (the other way round from S): the cord twists the other way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub z: bool,
}

/// The weave draft: which thread lies on top at each crossing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Draft {
    /// Over one, under one.
    Plain,
    /// The warp floats over `over` picks and under `under`, stepping one pick each warp: a
    /// diagonal (Z, rising to the right, unless `s`).
    Twill {
        over: u32,
        under: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        s: bool,
    },
    /// Warp-faced satin of `shafts` with a move of `step` between neighbouring warps.
    Satin { shafts: u32, step: u32 },
    /// Tablet (card) weaving: one card per warp cord; `turns` is the turning sequence, one
    /// letter per pick, F forward and B backward. The cards' warp covers the weft.
    Tablet { cards: Vec<Card>, turns: String },
    /// A plain ground with a supplementary pattern weft: in `pattern` (rows across the
    /// warp, columns along it), `#` makes the pattern thread float on top at that crossing.
    SupplementaryWeft {
        pattern: Vec<String>,
        thread: Thread,
    },
    /// A draft drawn as a grid, for any weave of warp over weft: rows are warp threads,
    /// columns picks, and `#` lifts the warp over the weft at that crossing (`.` leaves the
    /// weft on top). The grid is one repeat. Basket, rib, herringbone and diamond twill are
    /// such grids ([`example`]).
    Grid { lift: Vec<String> },
}

impl Draft {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Twill { .. } => "Twill",
            Self::Satin { .. } => "Satin",
            Self::Tablet { .. } => "Tablet weaving",
            Self::SupplementaryWeft { .. } => "Supplementary weft",
            Self::Grid { .. } => "Draft grid",
        }
    }
}

/// Everything the generator weaves from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaveSpec {
    /// Threads per centimetre, warp and weft alike.
    pub threads_per_cm: f64,
    /// Warp colour sequence, repeated across the cloth (for tablet weaving, the threads the
    /// cards' holes name).
    pub warp: Vec<Thread>,
    /// Weft colour sequence, repeated along the cloth.
    pub weft: Vec<Thread>,
    pub draft: Draft,
    /// How uneven the threads are, 0 (machine-even) to 1: slubs (thick and thin places), a
    /// wandering thread line and colour that varies along each thread.
    #[serde(default = "default_irregularity")]
    pub irregularity: f64,
    /// How much of its pitch a thread fills, 0.5 (open, gauze) to 1 (packed). Under
    /// [`OPEN_WEAVE_COVER`] the holes between threads show through.
    #[serde(default = "default_cover")]
    pub cover: f64,
}

fn default_irregularity() -> f64 {
    0.5
}
fn default_cover() -> f64 {
    0.84
}
/// Below this cover a woven fabric's opacity map is put in its texture: the holes show.
pub const OPEN_WEAVE_COVER: f64 = 0.78;

/// Endless fabric or a band of a set width.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WeaveMode {
    /// Repeats in both directions.
    Endless,
    /// A band this wide (mm), repeating only along its length; selvedges on both sides.
    Band { width_mm: f64 },
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
fn lcm(a: usize, b: usize) -> usize {
    a / gcd(a, b).max(1) * b
}

fn pattern_cell(c: char) -> Option<bool> {
    match c {
        '#' | 'X' | 'x' | '1' | '*' | 'o' | 'O' => Some(true),
        '.' | ' ' | '0' | '-' | '_' => Some(false),
        _ => None,
    }
}

impl WeaveSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !self.threads_per_cm.is_finite() || !THREADS_PER_CM.contains(&self.threads_per_cm) {
            return Err(format!(
                "A weave needs {} to {} threads per centimetre",
                THREADS_PER_CM.start(),
                THREADS_PER_CM.end()
            ));
        }
        for thread in self.warp.iter().chain(&self.weft) {
            thread.validate()?;
        }
        if let Draft::SupplementaryWeft { thread, .. } = &self.draft {
            thread.validate()?;
        }
        for (name, seq) in [("warp", &self.warp), ("weft", &self.weft)] {
            if seq.is_empty() || seq.len() > 256 {
                return Err(format!(
                    "The {name} needs 1 to 256 threads in its colour sequence"
                ));
            }
        }
        if !(0.0..=1.0).contains(&self.irregularity) || !(0.5..=1.0).contains(&self.cover) {
            return Err("A weave's irregularity is 0 to 1 and its thread cover 0.5 to 1".into());
        }
        match &self.draft {
            Draft::Plain => {}
            Draft::Twill { over, under, .. } => {
                if *over < 1 || *under < 1 || over + under > 16 {
                    return Err(
                        "A twill floats over and under at least one thread, 16 in all at most"
                            .into(),
                    );
                }
            }
            Draft::Satin { shafts, step } => {
                if !(5..=16).contains(shafts)
                    || *step < 2
                    || *step + 1 >= *shafts
                    || gcd(*shafts as usize, *step as usize) != 1
                {
                    return Err("A satin needs 5 to 16 shafts and a move between 2 and shafts − 2 that shares no factor with them".into());
                }
            }
            Draft::Tablet { cards, turns } => {
                if cards.is_empty() || cards.len() > 400 {
                    return Err("Tablet weaving needs 1 to 400 cards".into());
                }
                if cards
                    .iter()
                    .any(|c| c.holes.iter().any(|h| *h >= self.warp.len()))
                {
                    return Err(
                        "A card's hole names a thread past the end of the warp sequence".into(),
                    );
                }
                if turns.is_empty()
                    || turns.len() > 512
                    || !turns.chars().all(|c| matches!(c, 'F' | 'f' | 'B' | 'b'))
                {
                    return Err(
                        "The turning sequence is 1 to 512 letters F (forward) or B (backward)"
                            .into(),
                    );
                }
            }
            Draft::Grid { lift } => {
                let width = lift.first().map_or(0, |r| r.chars().count());
                if lift.is_empty() || lift.len() > 256 || width == 0 || width > 256 {
                    return Err("A draft grid needs 1 to 256 rows of 1 to 256 cells".into());
                }
                if lift.iter().any(|r| {
                    r.chars().count() != width || r.chars().any(|c| pattern_cell(c).is_none())
                }) {
                    return Err("Every row of a draft grid needs the same length, of # (warp on top) and . (weft on top)".into());
                }
            }
            Draft::SupplementaryWeft { pattern, .. } => {
                let width = pattern.first().map_or(0, |r| r.chars().count());
                if pattern.is_empty() || pattern.len() > 512 || width == 0 || width > 512 {
                    return Err("A pattern needs 1 to 512 rows of 1 to 512 cells".into());
                }
                if pattern.iter().any(|r| {
                    r.chars().count() != width || r.chars().any(|c| pattern_cell(c).is_none())
                }) {
                    return Err("Every pattern row needs the same length, of # (pattern on top) and . (ground)".into());
                }
            }
        }
        Ok(())
    }

    /// Distance between neighbouring threads, mm.
    pub fn pitch_mm(&self) -> f64 {
        10. / self.threads_per_cm
    }

    /// The pattern's cells, `true` where the pattern thread is on top.
    fn pattern(&self) -> Option<Vec<Vec<bool>>> {
        match &self.draft {
            Draft::SupplementaryWeft { pattern, .. } => Some(
                pattern
                    .iter()
                    .map(|r| {
                        r.chars()
                            .map(|c| pattern_cell(c).unwrap_or(false))
                            .collect()
                    })
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Picks of one repeat of the draft along the warp, and warps across it.
    fn draft_period(&self) -> (usize, usize) {
        match &self.draft {
            Draft::Plain => (2, 2),
            Draft::Twill { over, under, .. } => {
                let n = (over + under) as usize;
                (n, n)
            }
            Draft::Satin { shafts, .. } => (*shafts as usize, *shafts as usize),
            Draft::Tablet { cards, .. } => (self.tablet_turns().len(), cards.len()),
            Draft::Grid { lift } => (lift.first().map_or(1, |r| r.chars().count()), lift.len()),
            Draft::SupplementaryWeft { pattern, .. } => (
                lcm(2, pattern.first().map_or(1, |r| r.chars().count())),
                lcm(2, pattern.len()),
            ),
        }
    }

    /// The turning sequence repeated until the cards are back where they started.
    fn tablet_turns(&self) -> Vec<bool> {
        let Draft::Tablet { turns, .. } = &self.draft else {
            return vec![];
        };
        let one: Vec<bool> = turns.chars().map(|c| c == 'F' || c == 'f').collect();
        let net = one
            .iter()
            .map(|f| if *f { 1i64 } else { -1 })
            .sum::<i64>()
            .rem_euclid(4);
        let repeats = 4 / gcd(net as usize, 4).max(1);
        one.repeat(if net == 0 { 1 } else { repeats })
    }
}

/// A thread of the cloth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strand {
    Warp(usize),
    Weft(usize),
    Pattern(usize),
}

#[derive(Clone, Copy)]
struct Cell {
    top: Strand,
    /// The top thread runs along the warp (x); otherwise along the weft (y).
    along_warp: bool,
    /// Tablet cords lean one way or the other: -1, 0 or 1.
    slant: f32,
}

/// The maps of one woven repeat. Image x runs along the warp (the band's length), image y
/// across it; row 0 of a band is its first selvedge.
#[derive(Clone, Debug)]
pub struct WovenMaps {
    pub mode: WeaveMode,
    /// Picks (along x) and warp threads (across y) in one repeat.
    pub threads: [usize; 2],
    pub px_per_thread: u32,
    pub mm_per_px: f64,
    /// Size of one repeat, mm: along the warp, across it.
    pub repeat_mm: [f64; 2],
    pub color: image::RgbImage,
    pub normal: image::RgbImage,
    pub roughness: image::GrayImage,
    pub metalness: image::GrayImage,
    pub occlusion: image::GrayImage,
    /// Height: white the top of a float, black the gaps between threads.
    pub height: image::GrayImage,
    /// Opacity: white where a thread covers, black in the holes between threads.
    pub opacity: image::GrayImage,
}

impl WovenMaps {
    pub fn size(&self) -> [u32; 2] {
        [self.color.width(), self.color.height()]
    }
    /// Relief between the height map's black and white, mm.
    pub fn relief_mm(&self) -> f64 {
        0.45 * self.repeat_mm[1] / self.threads[1].max(1) as f64
    }
}

fn hash(a: usize, b: u64) -> f64 {
    let mut x = (a as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x % 10_000) as f64 / 10_000.
}

/// Weave the maps of one repeat.
pub fn generate(spec: &WeaveSpec, mode: WeaveMode) -> Result<WovenMaps, String> {
    spec.validate()?;
    let (draft_x, draft_y) = spec.draft_period();
    let tablet = matches!(spec.draft, Draft::Tablet { .. });
    let picks = lcm(draft_x, spec.weft.len());
    let (warps, band) = match mode {
        WeaveMode::Endless => (
            if tablet {
                draft_y
            } else {
                lcm(draft_y, spec.warp.len())
            },
            false,
        ),
        WeaveMode::Band { width_mm } => {
            if !width_mm.is_finite() || !BAND_WIDTH_MM.contains(&width_mm) {
                return Err(format!(
                    "A band is {} to {} mm wide",
                    BAND_WIDTH_MM.start(),
                    BAND_WIDTH_MM.end()
                ));
            }
            (
                (width_mm / 10. * spec.threads_per_cm).round().max(3.) as usize,
                true,
            )
        }
    };
    let pitch = spec.pitch_mm();
    // A space-dyed thread needs a tile long enough to show its colours: the repeat is taken
    // as often as it takes along the dyed threads.
    let lengthened = |threads: usize, dyed: &mut dyn Iterator<Item = &Thread>| -> usize {
        let cycle = dyed.map(Thread::dye_cycle_mm).fold(0., f64::max);
        let want = (cycle.min(MAX_DYE_REPEAT_MM) / pitch - 1e-9).ceil() as usize;
        threads * want.div_ceil(threads).max(1)
    };
    let picks = lengthened(picks, &mut spec.warp.iter());
    let warps = if band {
        warps
    } else {
        let pattern_thread = match &spec.draft {
            Draft::SupplementaryWeft { thread, .. } => Some(thread),
            _ => None,
        };
        lengthened(warps, &mut spec.weft.iter().chain(pattern_thread))
    };
    // Flaws and stray hairs that came round with every repeat of a small draft would show
    // as a pattern: an uneven or hairy weave takes its repeat as often as it takes to
    // spread them over `UNEVEN_TILE_THREADS` threads.
    let uneven = spec.irregularity > 0.
        || spec
            .warp
            .iter()
            .chain(&spec.weft)
            .any(|t| t.hairiness() > 0.);
    let spread = |threads: usize| -> usize {
        if uneven {
            threads * UNEVEN_TILE_THREADS.div_ceil(threads).max(1)
        } else {
            threads
        }
    };
    let (picks, warps) = (spread(picks), if band { warps } else { spread(warps) });
    let mut ppt = ((pitch / TARGET_MM_PER_PX).round() as u32).max(MIN_PX_PER_THREAD);
    let longest = picks.max(warps) as u32;
    if longest * ppt > MAX_SIDE_PX {
        ppt = (MAX_SIDE_PX / longest).max(2);
    }
    if longest * ppt > MAX_SIDE_PX {
        return Err(format!(
            "One repeat is {picks} × {warps} threads: too many for a {MAX_SIDE_PX}-pixel map. Shorten the colour sequences or the pattern"
        ));
    }
    let pattern = spec.pattern();
    let turns = spec.tablet_turns();
    // Each card's turning position after every pick.
    let mut position = vec![0i64; picks];
    let mut slant = vec![0f32; picks];
    if tablet {
        let mut pos = 0i64;
        for p in 0..picks {
            let forward = turns[p % turns.len()];
            pos += if forward { 1 } else { -1 };
            position[p] = pos;
            slant[p] = if forward { 1. } else { -1. };
        }
    }
    let grid: Vec<Vec<bool>> = match &spec.draft {
        Draft::Grid { lift } => lift
            .iter()
            .map(|r| {
                r.chars()
                    .map(|c| pattern_cell(c).unwrap_or(false))
                    .collect()
            })
            .collect(),
        _ => vec![],
    };
    let lift = |p: usize, w: usize| -> bool {
        match &spec.draft {
            Draft::Plain | Draft::SupplementaryWeft { .. } => (p + w).is_multiple_of(2),
            Draft::Twill { over, under, s } => {
                let n = (over + under) as usize;
                let k = if *s {
                    (p + w) % n
                } else {
                    (p + n * warps - w % n) % n
                };
                k < *over as usize
            }
            Draft::Satin { shafts, step } => {
                let n = *shafts as usize;
                (w * *step as usize) % n != p % n
            }
            Draft::Tablet { .. } => true,
            Draft::Grid { .. } => grid[w % grid.len()][p % grid[0].len()],
        }
    };
    // The pattern thread's cell, if any, at pick p over warp w.
    let pattern_at = |p: usize, w: usize| -> bool {
        let Some(rows) = &pattern else { return false };
        let (r, c) = (rows.len(), rows[0].len());
        if band {
            // Centred across the band; the selvedge warps are always ground.
            if w == 0 || w + 1 >= warps {
                return false;
            }
            let inner = warps as i64 - 2;
            let offset = (inner - r as i64).div_euclid(2);
            let row = w as i64 - 1 - offset;
            (0..r as i64).contains(&row) && rows[row as usize][p % c]
        } else {
            rows[w % r][p % c]
        }
    };
    let mut cells = vec![
        Cell {
            top: Strand::Warp(0),
            along_warp: true,
            slant: 0.,
        };
        picks * warps
    ];
    for w in 0..warps {
        for p in 0..picks {
            let up = lift(p, w);
            let top = if pattern_at(p, w) {
                Strand::Pattern(p)
            } else if up {
                Strand::Warp(w)
            } else {
                Strand::Weft(p)
            };
            cells[w * picks + p] = Cell {
                top,
                along_warp: matches!(top, Strand::Warp(_)),
                slant: if tablet { slant[p] } else { 0. },
            };
        }
    }
    let thread = |s: Strand| -> &Thread {
        match s {
            Strand::Warp(w) => &spec.warp[w % spec.warp.len()],
            Strand::Weft(p) => &spec.weft[p % spec.weft.len()],
            Strand::Pattern(_) => match &spec.draft {
                Draft::SupplementaryWeft { thread, .. } => thread,
                _ => &spec.weft[0],
            },
        }
    };
    // A tablet cord's colour at pick p.
    let cord = |w: usize, p: usize| -> &Thread {
        let Draft::Tablet { cards, .. } = &spec.draft else {
            return thread(Strand::Warp(w));
        };
        let card = &cards[w % cards.len()];
        // The hole on top after this many quarter turns; a Z card runs the other way round.
        let turn = if card.z { -position[p] } else { position[p] };
        &spec.warp[card.holes[turn.rem_euclid(4) as usize]]
    };
    let strand_thread = |s: Strand, p: usize| -> &Thread {
        match s {
            Strand::Warp(w) if tablet => cord(w, p),
            other => thread(other),
        }
    };
    let key = |s: Strand| -> (usize, u64) {
        match s {
            Strand::Warp(w) => (w, 1),
            Strand::Weft(p) => (p, 2),
            Strand::Pattern(p) => (p, 3),
        }
    };
    // Smooth noise along a thread, one value per pitch, repeating with the tile.
    let noise = |s: Strand, salt: u64, a: f64, period: usize| -> f64 {
        let (k, kind) = key(s);
        let i = a.floor();
        let f = a - i;
        let f = f * f * (3. - 2. * f);
        let at = |j: i64| {
            hash(
                k * 7919 + j.rem_euclid(period as i64) as usize,
                kind * 16 + salt,
            )
        };
        at(i as i64) * (1. - f) + at(i as i64 + 1) * f
    };
    let irregular = spec.irregularity;
    let half_cover = spec.cover * 0.5;
    // What a thread looks like at a point: `a` along it (pitches), `across` from its middle
    // line (pitches). Gives how far the point
    // stands out across the thread's rounding (none outside the thread), how deep it lies
    // in a groove of the twist, the thread's colour factor there, and how much of the point
    // the thread covers: a thread is a bundle of fibres, so its edge is not a line but a
    // fringe of them, thinning out from the thread into the hole beside it.
    let strand_at = |s: Strand, a: f64, period: usize, across: f64, thread: &Thread| {
        let slub = 1. + irregular * 0.34 * (noise(s, 1, a, period) - 0.5);
        let wander = irregular * 0.09 * (noise(s, 3, a, period) - 0.5);
        let half = (half_cover * thread.thickness * slub).min(0.5);
        let half = half.max(1e-9);
        let q = (across - wander) / half;
        let (turn, depth, lean) = thread.twist();
        // The edge: one pixel soft on a bare filament. On a hairy thread the fibres at its
        // edge stand out of it and leave gaps in it, slanting with the twist, as far as
        // there is room beside the thread.
        let room = (0.5 / half - 1.).max(0.);
        let soft = 0.5 / (f64::from(ppt) * half);
        let fringe = EDGE_FRINGE * thread.hairiness() * (0.6 + 0.4 * irregular);
        let (inward, outward) = (fringe, (fringe * 1.4).min(room));
        if q.abs() >= 1. + outward + soft {
            return None;
        }
        let span = period.min(1 << 20);
        let fibre_edge = 0.6 * noise(s, 6, a * 7. - lean * q * 9., span * 7)
            + 0.4 * noise(s, 7, a * 17. - lean * q * 23., span * 17);
        let reach = 1. - inward + (inward + outward) * fibre_edge;
        let soft = soft + 0.3 * (inward + outward);
        let cover =
            ((reach - q.abs()) / (2. * soft) + 1. - 0.5 * (room / soft).min(1.)).clamp(0., 1.);
        let cover = cover * cover * (3. - 2. * cover);
        if cover <= 0. {
            return None;
        }
        let q = q.clamp(-1., 1.);
        let bulge = (1. - q * q).sqrt().max(0.15);
        // The plies wind round the thread: ridges slanting across it, a whole number of
        // turns in the tile.
        let plies = thread.plies.len() + 1;
        let span = period.min(1 << 20) as f64;
        // Every ply comes round a whole number of times in the tile.
        let turns = ((span / turn / plies as f64).round().max(1.)) * plies as f64;
        let length = span / turns;
        let (k, kind) = key(s);
        let phase = a / length + hash(k, kind + 40) + lean * q.asin() / std::f64::consts::PI;
        let ridge = 0.5 + 0.5 * (std::f64::consts::TAU * phase).cos();
        // The ply on this ridge, and how far along its dye the thread is: a whole number of
        // dye cycles in the tile (none when the tile is shorter than one), each thread
        // starting somewhere else.
        let ply = phase.round().rem_euclid(plies as f64) as usize;
        let cycle = thread.dye_cycle_mm() / pitch;
        let cycles = if cycle > 0. {
            (span / cycle).round()
        } else {
            0.
        };
        let dye = hash(k, kind + 80)
            + a / span * cycles
            + irregular * 0.06 * (noise(s, 4, a, period) - 0.5);
        let rgb = thread.color_at(ply, dye);
        // The fibres of the thread lie along its plies: fine streaks that follow the twist,
        // each a little lighter or darker and a little proud of or sunk into the thread,
        // stronger on a hairy fibre and an irregular thread.
        let fibres = (turns * FIBRES_PER_PLY) as i64;
        let along = phase * FIBRES_PER_PLY;
        let (j, f) = (along.floor(), along - along.floor());
        let f = f * f * (3. - 2. * f);
        let fibre_at = |j: i64| hash(k * 7919 + j.rem_euclid(fibres) as usize, kind * 16 + 60);
        let streak = fibre_at(j as i64) * (1. - f) + fibre_at(j as i64 + 1) * f;
        let fleck = noise(s, 5, a * 4., period.min(1 << 20) * 4);
        let fibrous = (0.3 + 0.7 * irregular) * (0.35 + 0.65 * thread.hairiness());
        let groove =
            ((depth * (1. - ridge) + fibrous * 0.3 * (1. - streak)) * bulge.sqrt()).min(1.);
        let tint = (0.95 + 0.1 * hash(k, kind))
            * (1. + irregular * 0.22 * (noise(s, 2, a, period) - 0.5))
            * (1. + fibrous * (0.24 * (streak - 0.5) + 0.12 * (fleck - 0.5)));
        Some((bulge, groove, tint, rgb, cover))
    };
    // A band's weft does not come round across it.
    let (period_x, period_y) = (picks, if band { 1 << 30 } else { warps });
    let (width, height) = (picks as u32 * ppt, warps as u32 * ppt);
    let mut color = image::RgbImage::new(width, height);
    let mut rough = image::GrayImage::new(width, height);
    let mut metal = image::GrayImage::new(width, height);
    let mut occl = image::GrayImage::new(width, height);
    let mut opacity = image::GrayImage::new(width, height);
    let mut heights = vec![0f32; (width * height) as usize];
    let edge_px = ppt as f64 * 0.5;
    // How high a thread rides at each crossing along it: over (1) or under (-1) the thread
    // it crosses, easing from one to the next in the gaps between them.
    let ease = |from: f64, to: f64, f: f64| from + (to - from) * f * f * (3. - 2. * f);
    let rides = |warp: bool, p: i64, w: i64| -> f64 {
        let p = p.rem_euclid(picks as i64) as usize;
        let w = if band {
            w.clamp(0, warps as i64 - 1) as usize
        } else {
            w.rem_euclid(warps as i64) as usize
        };
        if cells[w * picks + p].along_warp == warp {
            1.
        } else {
            -1.
        }
    };
    for y in 0..height {
        let w = (y / ppt) as usize;
        let fy = ((y % ppt) as f64 + 0.5) / ppt as f64;
        for x in 0..width {
            let p = (x / ppt) as usize;
            let fx = ((x % ppt) as f64 + 0.5) / ppt as f64;
            let c = cells[w * picks + p];
            // The two threads that pass here run all the way through the cloth: the warp
            // along x, and along y the weft (or the pattern thread where it floats).
            let (ax, ay) = (p as f64 + fx, w as f64 + fy);
            let warp_strand = Strand::Warp(w);
            let weft_strand = match c.top {
                Strand::Pattern(_) => c.top,
                _ => Strand::Weft(p),
            };
            let (warp_thread, weft_thread) =
                (strand_thread(warp_strand, p), strand_thread(weft_strand, p));
            // A tablet cord leans across its pick.
            let lean = f64::from(c.slant) * 0.32 * (fx - 0.5);
            let warp_here = strand_at(warp_strand, ax, period_x, fy - 0.5 - lean, warp_thread);
            let weft_here = strand_at(weft_strand, ay, period_y, fx - 0.5, weft_thread);
            let grain = 1. + irregular * 0.07 * (hash((y * width + x) as usize, 9) - 0.5);
            // One thread's look here: its colour in linear light, then height, roughness,
            // metalness and occlusion, and how much of the pixel it covers.
            let look = |sample: Option<(f64, f64, f64, [u8; 3], f64)>, warp: bool| {
                let (bulge, groove, tint, rgb, cover) = sample?;
                // How high the thread rides here, 0 under the crossing thread to 1 over it.
                let (i, f) = if warp {
                    ((ax - 0.5).floor(), (ax - 0.5).rem_euclid(1.))
                } else {
                    ((ay - 0.5).floor(), (ay - 0.5).rem_euclid(1.))
                };
                let ride = if warp {
                    ease(
                        rides(true, i as i64, w as i64),
                        rides(true, i as i64 + 1, w as i64),
                        f,
                    )
                } else {
                    ease(
                        rides(false, p as i64, i as i64),
                        rides(false, p as i64, i as i64 + 1),
                        f,
                    )
                } * 0.5
                    + 0.5;
                // A tablet cord is pinched between its picks.
                let bulge =
                    bulge * (1. - 0.3 * c.slant.abs() as f64 * (2. * fx - 1.).abs().powi(3));
                let h = (0.25 + 0.3 * ride + 0.45 * bulge) * (1. - 0.4 * groove);
                let shade = tint
                    * grain
                    * (0.78 + 0.22 * bulge)
                    * (0.62 + 0.38 * ride)
                    * (1. - 0.5 * groove);
                let occlusion = (0.45 + 0.55 * bulge) * (0.45 + 0.55 * ride) * (1. - 0.6 * groove);
                let thread = if warp { warp_thread } else { weft_thread };
                Some((
                    rgb.map(|v| linear(v) * shade),
                    [h, thread.roughness(), thread.metalness(), occlusion],
                    cover,
                ))
            };
            // Under everything a hole through the cloth, dark as the shade between the
            // threads where the opacity map is not used. Over it the two threads, the one
            // the draft puts on top last: through the fringe of a thread's edge the thread
            // under it shows, or the hole.
            let (warp_look, weft_look) = (look(warp_here, true), look(weft_here, false));
            let layers = if c.along_warp {
                [weft_look, warp_look]
            } else {
                [warp_look, weft_look]
            };
            let mut rgb = weft_thread.color_srgb.map(|v| linear(v) * 0.12);
            let mut maps = [0., 0.95, 0., 0.08];
            let mut open = 1.;
            for (thread_rgb, thread_maps, cover) in layers.into_iter().flatten() {
                for (under, over) in rgb.iter_mut().zip(thread_rgb) {
                    *under += (over - *under) * cover;
                }
                for (under, over) in maps.iter_mut().zip(thread_maps) {
                    *under += (over - *under) * cover;
                }
                open *= 1. - cover;
            }
            let [h, roughness, metalness, occlusion] = maps;
            // Selvedges: the weft turns round the outermost warp, so the relief falls away.
            let edge = if band {
                let from_edge = (y as f64 + 0.5).min(height as f64 - y as f64 - 0.5);
                (from_edge / edge_px).min(1.)
            } else {
                1.
            };
            let h = h * edge.sqrt();
            let k = (y * width + x) as usize;
            heights[k] = h as f32;
            color.put_pixel(x, y, image::Rgb(rgb.map(encode)));
            rough.put_pixel(x, y, image::Luma([unit(roughness)]));
            metal.put_pixel(x, y, image::Luma([unit(metalness)]));
            occl.put_pixel(x, y, image::Luma([unit(occlusion * (0.4 + 0.6 * edge))]));
            opacity.put_pixel(x, y, image::Luma([unit(1. - open)]));
        }
    }
    // Stray fibres stand off every thread: fine hairs lying over the cloth and across its
    // holes, as many as the thread is hairy. They come round with the tile.
    let mut hairs = vec![(0f32, [0u8; 3], 0u8); (width * height) as usize];
    let px = f64::from(ppt);
    let strands = (0..warps)
        .map(|w| (Strand::Warp(w), true, w, picks))
        .chain((0..picks).map(|p| (Strand::Weft(p), false, p, warps)));
    for (strand, along_x, line, length) in strands {
        let (k, kind) = key(strand);
        let count = (length as f64 * HAIRS_PER_PITCH).ceil() as usize;
        for i in 0..count {
            let r = |salt: u64| hash(k * 7919 + i, kind * 16 + 100 + salt);
            let start = r(0) * length as f64;
            let thread = strand_thread(
                strand,
                if along_x {
                    start as usize % picks
                } else {
                    line
                },
            );
            if r(1) >= thread.hairiness() {
                continue;
            }
            let side = if r(2) < 0.5 { -1. } else { 1. };
            let forward = if r(3) < 0.5 { -1. } else { 1. };
            let across = line as f64 + 0.5 + side * 0.3 * r(4);
            let angle = side * (0.15 + 0.9 * r(5));
            let long = 0.25 + 0.75 * r(6) * r(6);
            let bend = (r(7) - 0.5) * 0.6;
            let strength = 0.45 + 0.4 * r(8);
            // A hair is a little lighter than its thread: light passes through it.
            let rgb = thread
                .color_at(i, r(9))
                .map(|v| v + ((255 - v) as f64 * 0.22) as u8);
            let rough = unit(thread.roughness());
            let steps = (long * px * 2.).ceil().max(1.) as usize;
            for t in 0..=steps {
                let u = t as f64 / steps as f64;
                let a = start + forward * angle.cos() * long * u;
                let c = across
                    + angle.sin() * long * u
                    + bend * long * (std::f64::consts::PI * u).sin();
                let (fx, fy) = if along_x { (a, c) } else { (c, a) };
                let (fx, fy) = (fx * px - 0.5, fy * px - 0.5);
                let cover = strength * (1. - u * u);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (x, y) = (fx.floor() as i64 + dx, fy.floor() as i64 + dy);
                    let weight = (1. - (fx - x as f64).abs()) * (1. - (fy - y as f64).abs());
                    if band && !(0..height as i64).contains(&y) {
                        continue;
                    }
                    let x = x.rem_euclid(width as i64) as u32;
                    let y = y.rem_euclid(height as i64) as u32;
                    let hair = &mut hairs[(y * width + x) as usize];
                    let cover = (cover * weight) as f32;
                    if cover > hair.0 {
                        *hair = (cover, rgb, rough);
                    }
                }
            }
        }
    }
    for (k, (cover, rgb, hair_rough)) in hairs.into_iter().enumerate() {
        if cover <= 0. {
            continue;
        }
        let (x, y) = (k as u32 % width, k as u32 / width);
        let c = f64::from(cover);
        let mix = |from: u8, to: u8, c: f64| {
            (f64::from(from) + (f64::from(to) - f64::from(from)) * c).round() as u8
        };
        let under = color.get_pixel(x, y).0;
        color.put_pixel(
            x,
            y,
            image::Rgb([0, 1, 2].map(|n| mix(under[n], rgb[n], c))),
        );
        heights[k] = (heights[k] + 0.15 * cover).min(1.);
        let was = rough.get_pixel(x, y).0[0];
        rough.put_pixel(x, y, image::Luma([mix(was, hair_rough, c)]));
        let was = metal.get_pixel(x, y).0[0];
        metal.put_pixel(x, y, image::Luma([mix(was, 0, c)]));
        let was = occl.get_pixel(x, y).0[0];
        occl.put_pixel(x, y, image::Luma([mix(was, 215, c * 0.6)]));
        let was = opacity.get_pixel(x, y).0[0];
        opacity.put_pixel(x, y, image::Luma([was.max(unit(c))]));
    }
    let mut height_map = image::GrayImage::new(width, height);
    for (k, h) in heights.iter().enumerate() {
        height_map.as_mut()[k] = unit(f64::from(*h));
    }
    let mm_per_px = pitch / ppt as f64;
    let relief_mm = 0.45 * pitch;
    let at = |x: i64, y: i64| -> f64 {
        let x = x.rem_euclid(width as i64);
        let y = if band {
            y.clamp(0, height as i64 - 1)
        } else {
            y.rem_euclid(height as i64)
        };
        f64::from(heights[(y as u32 * width + x as u32) as usize])
    };
    let mut normal = image::RgbImage::new(width, height);
    let scale = relief_mm / (2. * mm_per_px);
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let dx = (at(x + 1, y) - at(x - 1, y)) * scale;
            let dy = (at(x, y + 1) - at(x, y - 1)) * scale;
            // Red along the repeat's width, green up it (against the rows), blue out of the
            // cloth: the OpenGL convention the fabric maps read.
            let n = glam::DVec3::new(-dx, dy, 1.).normalize();
            normal.put_pixel(
                x as u32,
                y as u32,
                image::Rgb([
                    unit(n.x * 0.5 + 0.5),
                    unit(n.y * 0.5 + 0.5),
                    unit(n.z * 0.5 + 0.5),
                ]),
            );
        }
    }
    Ok(WovenMaps {
        mode,
        threads: [picks, warps],
        px_per_thread: ppt,
        mm_per_px,
        repeat_mm: [picks as f64 * pitch, warps as f64 * pitch],
        color,
        normal,
        roughness: rough,
        metalness: metal,
        occlusion: occl,
        height: height_map,
        opacity,
    })
}

/// An sRGB channel in linear light, 0 to 1.
fn linear(v: u8) -> f64 {
    let s = f64::from(v) / 255.;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}
/// A channel in linear light as sRGB.
fn encode(l: f64) -> u8 {
    let l = l.clamp(0., 1.);
    let s = if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.powf(1. / 2.4) - 0.055
    };
    (s * 255.).round() as u8
}

fn unit(v: f64) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

/// The files of a written set of maps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WrittenMaps {
    pub color: PathBuf,
    pub normal: PathBuf,
    pub roughness: PathBuf,
    pub metalness: PathBuf,
    pub occlusion: PathBuf,
    pub height: PathBuf,
    pub opacity: PathBuf,
}

impl WrittenMaps {
    pub fn all(&self) -> [&Path; 7] {
        [
            &self.color,
            &self.normal,
            &self.roughness,
            &self.metalness,
            &self.occlusion,
            &self.height,
            &self.opacity,
        ]
    }
}

/// Write the maps as PNG files `<stem>_basecolor.png`, `_normal`, `_roughness`, `_metallic`,
/// `_ao`, `_height` and `_opacity` in `dir` (created when missing), the names texture sets use.
pub fn write_maps(maps: &WovenMaps, dir: &Path, stem: &str) -> Result<WrittenMaps, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let path = |suffix: &str| dir.join(format!("{stem}_{suffix}.png"));
    let written = WrittenMaps {
        color: path("basecolor"),
        normal: path("normal"),
        roughness: path("roughness"),
        metalness: path("metallic"),
        occlusion: path("ao"),
        height: path("height"),
        opacity: path("opacity"),
    };
    let fail = |p: &Path, e: image::ImageError| format!("Cannot write {}: {e}", p.display());
    maps.color
        .save(&written.color)
        .map_err(|e| fail(&written.color, e))?;
    maps.normal
        .save(&written.normal)
        .map_err(|e| fail(&written.normal, e))?;
    maps.roughness
        .save(&written.roughness)
        .map_err(|e| fail(&written.roughness, e))?;
    maps.metalness
        .save(&written.metalness)
        .map_err(|e| fail(&written.metalness, e))?;
    maps.occlusion
        .save(&written.occlusion)
        .map_err(|e| fail(&written.occlusion, e))?;
    maps.height
        .save(&written.height)
        .map_err(|e| fail(&written.height, e))?;
    maps.opacity
        .save(&written.opacity)
        .map_err(|e| fail(&written.opacity, e))?;
    Ok(written)
}

/// A file name stem from free text: lower-case letters, digits and `_`.
pub fn file_stem(text: &str) -> String {
    let stem: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('_').to_string();
    if stem.is_empty() {
        "weave".into()
    } else {
        stem
    }
}

/// Image asset IDs of a set of woven maps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapAssets {
    pub color: String,
    pub normal: String,
    pub roughness: String,
    pub metalness: String,
    pub occlusion: String,
    pub height: String,
    pub opacity: String,
}

impl MapAssets {
    /// Give each written file an asset ID through `add` (which registers the file).
    pub fn register(written: &WrittenMaps, mut add: impl FnMut(PathBuf) -> String) -> Self {
        Self {
            color: add(written.color.clone()),
            normal: add(written.normal.clone()),
            roughness: add(written.roughness.clone()),
            metalness: add(written.metalness.clone()),
            occlusion: add(written.occlusion.clone()),
            height: add(written.height.clone()),
            opacity: add(written.opacity.clone()),
        }
    }
    pub fn ids(&self) -> [&str; 7] {
        [
            &self.color,
            &self.normal,
            &self.roughness,
            &self.metalness,
            &self.occlusion,
            &self.height,
            &self.opacity,
        ]
    }
}

/// The look of a fabric woven from `spec`: its maps in the texture slots, one repeat the
/// size of the woven tile, white colour (the maps carry the colours). Settings that are not
/// the texture's (back colour, look thickness) are kept from `base`.
pub fn fabric_appearance(
    base: Option<&FabricAppearance>,
    spec: &WeaveSpec,
    maps: &WovenMaps,
    assets: &MapAssets,
) -> FabricAppearance {
    let mut a = base.cloned().unwrap_or_default();
    a.color_srgb = [255; 3];
    a.back_color_srgb = a.back_color_srgb.map(|_| [255; 3]);
    a.weave = None;
    a.metalness = 0.;
    a.roughness = spec.weft[0].roughness();
    a.texture = Some(FabricTexture {
        asset_id: assets.color.clone(),
        width_mm: maps.repeat_mm[0],
        height_mm: maps.repeat_mm[1],
        rotation_degrees: 0.,
        relief_mm: 0.,
        normal_asset_id: Some(assets.normal.clone()),
        roughness_asset_id: Some(assets.roughness.clone()),
        normal_directx: false,
        roughness_is_glossiness: false,
        metalness_asset_id: Some(assets.metalness.clone()),
        // A packed cloth's pinholes are left closed; an open weave shows through.
        opacity_asset_id: (spec.cover < OPEN_WEAVE_COVER).then(|| assets.opacity.clone()),
        displacement_asset_id: None,
        displacement_mm: 0.,
        occlusion_asset_id: Some(assets.occlusion.clone()),
    });
    a
}

/// A woven band laid along a named boundary edge of a panel. Its pixels are never stored on
/// the panel: where it lies is worked out from the rest geometry every time it is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WovenBand {
    pub id: String,
    pub panel: String,
    /// The boundary edge's stable name.
    pub edge: String,
    pub width_mm: f64,
    /// Length of one repeat along the edge, mm.
    pub repeat_mm: f64,
    pub maps: MapAssets,
    /// What it was woven from, to weave it again.
    pub spec: WeaveSpec,
}

impl WovenBand {
    pub fn new(
        id: String,
        panel: String,
        edge: String,
        spec: WeaveSpec,
        maps: &WovenMaps,
        assets: MapAssets,
    ) -> Self {
        Self {
            id,
            panel,
            edge,
            width_mm: maps.repeat_mm[1],
            repeat_mm: maps.repeat_mm[0],
            maps: assets,
            spec,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let ok = |id: &str| {
            !id.is_empty()
                && id.len() <= 80
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        if !ok(&self.id) || !self.maps.ids().iter().all(|id| ok(id)) {
            return Err(format!("Woven band {} needs well-formed IDs", self.id));
        }
        if !BAND_WIDTH_MM.contains(&self.width_mm) || !(1.0..=5000.0).contains(&self.repeat_mm) {
            return Err(format!(
                "Woven band {} must be {} to {} mm wide with a repeat of 1 to 5000 mm",
                self.id,
                BAND_WIDTH_MM.start(),
                BAND_WIDTH_MM.end()
            ));
        }
        self.spec.validate()
    }
}

/// A band's edge in the panel's rest coordinates, with its arc-length phase.
#[derive(Clone, Debug)]
pub struct BandPath {
    /// Index of the band in the template's list.
    pub band: usize,
    /// Index of its panel in the compiled garment.
    pub panel: usize,
    /// Mesh vertices along the edge, in its direction.
    pub vertices: Vec<usize>,
    pub points: Vec<DVec2>,
    /// Arc length at each point, m.
    pub arc: Vec<f64>,
    /// Coordinate along the band at the edge's start, m, and its sense along the edge (±1).
    pub phase: f64,
    pub sense: f64,
}

impl BandPath {
    pub fn length(&self) -> f64 {
        *self.arc.last().unwrap_or(&0.)
    }
    /// The coordinate along the band (m) at arc length `s` along the edge.
    pub fn along(&self, s: f64) -> f64 {
        self.phase + self.sense * s
    }
    /// Distance from `p` to the edge (m) and the arc length of the nearest point on it.
    pub fn nearest(&self, p: DVec2) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.);
        for k in 0..self.points.len().saturating_sub(1) {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let ab = b - a;
            let len2 = ab.length_squared();
            let t = if len2 > 0. {
                ((p - a).dot(ab) / len2).clamp(0., 1.)
            } else {
                0.
            };
            let d = p.distance(a + ab * t);
            if d < best.0 {
                best = (d, self.arc[k] + t * (self.arc[k + 1] - self.arc[k]));
            }
        }
        best
    }
}

/// The edge paths of the template's bands, with phases chained from edge to edge: where a
/// band's edge ends at a corner where another band's edge starts, on the same piece or sewn
/// to it by a seam, that band continues the coordinate along it, so motifs run on round a
/// corner point and across the seam. Bands whose panel or edge is
/// missing are left out.
pub fn band_paths(
    template: &super::GarmentTemplate,
    garment: &super::CompiledGarment,
) -> Vec<BandPath> {
    let mut paths: Vec<BandPath> = template
        .woven_bands
        .iter()
        .enumerate()
        .filter_map(|(band, b)| {
            let panel = garment.panels.iter().position(|p| p.id == b.panel)?;
            let vertices = garment.panels[panel].boundaries.get(&b.edge)?.clone();
            if vertices.len() < 2 {
                return None;
            }
            let points: Vec<DVec2> = vertices.iter().map(|&v| garment.mesh.uv[v]).collect();
            let mut arc = vec![0.];
            for w in points.windows(2) {
                arc.push(arc.last().unwrap() + w[0].distance(w[1]));
            }
            Some(BandPath {
                band,
                panel,
                vertices,
                points,
                arc,
                phase: 0.,
                sense: 1.,
            })
        })
        .collect();
    // The vertex sewn to `v` on another piece, by the seams' stitch pairs.
    let sewn_to = |v: usize| -> Vec<usize> {
        let dominant =
            |side: &[(usize, f64); 2]| side.iter().find(|(_, w)| *w > 0.999).map(|(i, _)| *i);
        let mut out = vec![];
        for seam in &garment.seams {
            for pair in &seam.pairs {
                for s in 0..2 {
                    if dominant(&pair[s]) == Some(v)
                        && let Some(other) = dominant(&pair[1 - s])
                        && !out.contains(&other)
                    {
                        out.push(other);
                    }
                }
            }
        }
        out
    };
    let n = paths.len();
    let mut done = vec![false; n];
    for root in 0..n {
        if done[root] {
            continue;
        }
        done[root] = true;
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            for end in [false, true] {
                let corner = if end {
                    *paths[i].vertices.last().unwrap()
                } else {
                    paths[i].vertices[0]
                };
                let s_end = if end { paths[i].length() } else { 0. };
                let u = paths[i].along(s_end);
                // How fast the coordinate grows walking towards this end.
                let rate = paths[i].sense * if end { 1. } else { -1. };
                // The next edge starts at this very corner (two edges of one piece), or at
                // the corner a seam sews to it.
                for other in std::iter::once(corner).chain(sewn_to(corner)) {
                    for j in 0..n {
                        if done[j] {
                            continue;
                        }
                        let at_start = paths[j].vertices[0] == other;
                        let at_end = *paths[j].vertices.last().unwrap() == other;
                        if !(at_start || at_end) {
                            continue;
                        }
                        // Walking into the next edge from its start, arc length grows.
                        let sense = if at_start { rate } else { -rate };
                        let s_there = if at_start { 0. } else { paths[j].length() };
                        paths[j].sense = sense;
                        paths[j].phase = u - sense * s_there;
                        done[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
    }
    paths
}

/// Where a face shows a band: which band, and each corner's coordinates in it (along the
/// band in repeats, across it in widths: 0 at the edge, 1 at the band's inner side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceBand {
    pub band: usize,
    pub corners: [[f32; 2]; 3],
}

/// Distance to an edge and arc length there, for a face's three corners.
type Nearest = [(f64, f64); 3];

/// For every face of the garment, the band it shows, if any: the band of its piece whose
/// edge is nearest, when a corner lies within the band's width of it in the rest geometry.
pub fn band_field(
    template: &super::GarmentTemplate,
    garment: &super::CompiledGarment,
) -> Vec<Option<FaceBand>> {
    let mut out = vec![None; garment.mesh.triangles.len()];
    let paths = band_paths(template, garment);
    for (panel_index, range) in garment.panels.iter().enumerate() {
        let here: Vec<&BandPath> = paths.iter().filter(|p| p.panel == panel_index).collect();
        if here.is_empty() {
            continue;
        }
        for face in range.triangles.clone() {
            let corners = garment.mesh.triangles[face]
                .vertices
                .map(|v| garment.mesh.uv[v]);
            let mut best: Option<(f64, &BandPath, Nearest)> = None;
            for path in &here {
                let band = &template.woven_bands[path.band];
                let width = band.width_mm / 1000.;
                let near = corners.map(|c| path.nearest(c));
                let closest = near.iter().map(|n| n.0).fold(f64::INFINITY, f64::min);
                if closest >= width {
                    continue;
                }
                let mean = near.iter().map(|n| n.0).sum::<f64>() / 3. / width;
                if best.as_ref().is_none_or(|b| mean < b.0) {
                    best = Some((mean, path, near));
                }
            }
            if let Some((_, path, near)) = best {
                let band = &template.woven_bands[path.band];
                let (width, repeat) = (band.width_mm / 1000., band.repeat_mm / 1000.);
                out[face] = Some(FaceBand {
                    band: path.band,
                    corners: near
                        .map(|(d, s)| [(path.along(s) / repeat) as f32, (d / width) as f32]),
                });
            }
        }
    }
    out
}

/// A pattern from a black-and-white image: dark pixels (under half grey, opaque) put the
/// pattern thread on top. One pixel is one crossing: columns along the warp, rows across.
pub fn pattern_from_image(path: &Path) -> Result<Vec<String>, String> {
    let image = image::open(path)
        .map_err(|e| format!("Cannot open {}: {e}", path.display()))?
        .to_rgba8();
    if image.width() == 0 || image.height() == 0 || image.width() > 512 || image.height() > 512 {
        return Err("A pattern image is 1 to 512 pixels on each side, one per crossing".into());
    }
    Ok(image
        .rows()
        .map(|row| {
            row.map(|p| {
                let l = (u32::from(p[0]) * 2126 + u32::from(p[1]) * 7152 + u32::from(p[2]) * 722)
                    / 10_000;
                if p[3] >= 128 && l < 128 { '#' } else { '.' }
            })
            .collect()
        })
        .collect())
}

/// A small example of each draft, to start from.
pub fn example(kind: &str) -> Option<WeaveSpec> {
    let red = Thread::new([150, 32, 28], Fibre::Wool);
    let blue = Thread::new([34, 52, 110], Fibre::Wool);
    let cream = Thread::new([226, 214, 186], Fibre::Linen);
    let gold = Thread::new([212, 168, 62], Fibre::Gold);
    let ochre = Thread::new([196, 138, 46], Fibre::Wool);
    Some(match kind {
        "plain" => WeaveSpec {
            threads_per_cm: 15.,
            warp: vec![cream.clone()],
            weft: vec![cream.clone(), cream.clone(), red.clone()],
            draft: Draft::Plain,
            irregularity: default_irregularity(),
            cover: default_cover(),
        },
        "twill" => WeaveSpec {
            threads_per_cm: 20.,
            warp: vec![blue.clone()],
            weft: vec![cream.clone()],
            draft: Draft::Twill {
                over: 2,
                under: 1,
                s: false,
            },
            irregularity: default_irregularity(),
            cover: default_cover(),
        },
        "satin" => WeaveSpec {
            threads_per_cm: 30.,
            warp: vec![Thread::new([120, 20, 40], Fibre::Silk)],
            weft: vec![Thread::new([60, 10, 20], Fibre::Silk)],
            draft: Draft::Satin { shafts: 5, step: 2 },
            irregularity: default_irregularity(),
            cover: default_cover(),
        },
        "tablet" => WeaveSpec {
            threads_per_cm: 12.,
            warp: vec![red.clone(), cream.clone(), gold.clone(), blue.clone()],
            weft: vec![red.clone()],
            draft: Draft::Tablet {
                cards: (0..12)
                    .map(|k| Card {
                        holes: if k % 4 < 2 {
                            [0, 0, 2, 2]
                        } else {
                            [1, 3, 1, 3]
                        },
                        z: k >= 6,
                    })
                    .collect(),
                turns: "FFFFFFFFBBBBBBBB".into(),
            },
            irregularity: default_irregularity(),
            cover: default_cover(),
        },
        "supplementary_weft" | "spiral" => WeaveSpec {
            threads_per_cm: 15.,
            warp: vec![red.clone()],
            weft: vec![ochre],
            draft: Draft::SupplementaryWeft {
                pattern: RUNNING_SPIRAL.iter().map(|r| r.to_string()).collect(),
                thread: gold,
            },
            irregularity: default_irregularity(),
            cover: default_cover(),
        },
        "basket" | "rib" | "herringbone" | "diamond_twill" => {
            let rows: Vec<String> = match kind {
                // Two threads over two, in blocks.
                "basket" => vec!["##..".into(), "##..".into(), "..##".into(), "..##".into()],
                // Plain weave with the picks in pairs: ribs across the cloth.
                "rib" => vec!["##..".into(), "..##".into()],
                // A 2/2 twill that turns back every eight warps, cut clean at the turn.
                "herringbone" => (0..16usize)
                    .map(|w| {
                        let shift = if w < 8 { w } else { 17 - w };
                        (0..4)
                            .map(|p| if (p + shift) % 4 < 2 { '#' } else { '.' })
                            .collect()
                    })
                    .collect(),
                // A 2/2 twill pointed both ways: diamonds (goose-eye).
                _ => {
                    let point = [0usize, 1, 2, 3, 2, 1];
                    (0..6)
                        .map(|w| {
                            (0..6)
                                .map(|p| {
                                    if (point[p] + point[w]) % 4 < 2 {
                                        '#'
                                    } else {
                                        '.'
                                    }
                                })
                                .collect()
                        })
                        .collect()
                }
            };
            WeaveSpec {
                threads_per_cm: 12.,
                warp: vec![cream.clone()],
                weft: vec![blue.clone()],
                draft: Draft::Grid { lift: rows },
                irregularity: default_irregularity(),
                cover: default_cover(),
            }
        }
        // Space-dyed, plied wool: every thread runs through the colours, its plies out of
        // step with each other.
        "variegated" => {
            let yarn = Thread::variegated(
                [214, 58, 120],
                Fibre::Wool,
                vec![[236, 190, 96], [70, 150, 110]],
                vec![
                    [232, 150, 60],
                    [96, 170, 96],
                    [40, 140, 150],
                    [120, 70, 150],
                ],
                24.,
            );
            WeaveSpec {
                threads_per_cm: 6.,
                warp: vec![yarn.clone()],
                weft: vec![yarn],
                draft: Draft::Plain,
                irregularity: 0.8,
                cover: default_cover(),
            }
        }
        _ => return None,
    })
}

/// A name for an example, for a button.
pub fn example_label(kind: &str) -> &'static str {
    match kind {
        "plain" => "Plain",
        "twill" => "Twill",
        "satin" => "Satin",
        "tablet" => "Tablet weaving",
        "supplementary_weft" => "Supplementary weft",
        "variegated" => "Variegated yarn",
        "basket" => "Basket weave",
        "rib" => "Rib weave",
        "herringbone" => "Herringbone twill",
        "diamond_twill" => "Diamond twill",
        _ => "",
    }
}

/// The examples [`example`] knows.
pub const EXAMPLES: [&str; 10] = [
    "plain",
    "twill",
    "satin",
    "basket",
    "rib",
    "herringbone",
    "diamond_twill",
    "tablet",
    "supplementary_weft",
    "variegated",
];

/// A running spiral (running dog), 14 crossings high and 16 long.
const RUNNING_SPIRAL: [&str; 14] = [
    "................",
    "....######......",
    "...#......#.....",
    "..#..####..#....",
    "..#.#....#.#....",
    "..#.#.##.#.#....",
    "..#.#..#.#.#....",
    "..#..##..#..#...",
    "..##.....#...#..",
    "...#######....##",
    "#..............#",
    ".##...........#.",
    "...###......##..",
    "......######....",
];
