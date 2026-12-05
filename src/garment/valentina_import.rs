//! Valentina and Seamly2D drafts (`.val`, with `.vit` individual measurements) as closed
//! outlines in physical metres, +Y down like material V and like the SVG importer.
//!
//! A draft is a list of construction tools: points placed by formulas, curves through them,
//! and pieces that walk those objects. This reader replays the supported tools once, with the
//! measurements it is given, and returns each piece's main path. The result is not parametric.
//! Written from the public file schema and the published behaviour of the tools; no code from
//! either program is used. Tools that are not supported are named in `Drawing::losses`, and a
//! piece that needs one is left out rather than guessed.
//!
//! Angles are in degrees, counter-clockwise on screen with +Y down: direction `a` is
//! `(cos a, -sin a)`.
use super::{
    formula,
    svg_import::{Drawing, Outline, OutlineKind},
};
use glam::DVec2;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ELEMENTS: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_PIECES: usize = 128;
const MAX_CONTOUR_POINTS: usize = 4096;
const MAX_LOSSES: usize = 48;
/// Samples per cubic when a length along a curve is measured.
const LENGTH_SAMPLES: usize = 256;

/// How `svg_import::prepare_outlines` names what this reader yields.
pub const KIND: OutlineKind = OutlineKind {
    label: "Valentina",
    id_stem: "val",
    // Pieces are cut from one draft and lie over each other there.
    drawn_apart: false,
};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Maximum curve-to-chord error, in metres.
    pub chord_error_m: f64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            chord_error_m: 0.0001,
        }
    }
}

struct Element {
    tag: String,
    attributes: BTreeMap<String, String>,
    children: Vec<Element>,
    text: String,
}
impl Element {
    fn child(&self, tag: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.tag == tag)
    }
    fn children<'a>(&'a self, tags: &'a [&'a str]) -> impl Iterator<Item = &'a Element> {
        self.children
            .iter()
            .filter(move |c| tags.contains(&c.tag.as_str()))
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }
    fn need(&self, name: &str) -> Result<&str, String> {
        self.get(name)
            .ok_or_else(|| format!("missing attribute `{name}`"))
    }
    fn id(&self, name: &str) -> Result<u32, String> {
        self.need(name)?
            .trim()
            .parse()
            .map_err(|_| format!("attribute `{name}` is not an object id"))
    }
    fn plain(&self, name: &str) -> Result<f64, String> {
        let value: f64 = self
            .need(name)?
            .trim()
            .parse()
            .map_err(|_| format!("attribute `{name}` is not a number"))?;
        if value.is_finite() {
            Ok(value)
        } else {
            Err(format!("attribute `{name}` is not finite"))
        }
    }
    fn flag(&self, name: &str) -> Option<bool> {
        self.get(name)
            .map(|v| matches!(v.trim(), "1" | "true" | "True" | "TRUE"))
    }
}

fn parse(source: &str, what: &str) -> Result<Element, String> {
    use quick_xml::events::Event;
    if source.len() > MAX_BYTES {
        return Err(format!("{what} exceeds the 8 MiB input limit"));
    }
    let mut reader = quick_xml::Reader::from_str(source);
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Element> = vec![];
    let mut root = None;
    let mut count = 0;
    loop {
        let decoder = reader.decoder();
        match reader.read_event().map_err(|e| format!("{what}: {e}"))? {
            Event::Start(e) => {
                count += 1;
                if count > MAX_ELEMENTS || stack.len() >= MAX_DEPTH {
                    return Err(format!("{what} exceeds the element or depth budget"));
                }
                if root.is_some() {
                    return Err(format!("{what} has more than one root element"));
                }
                let tag = std::str::from_utf8(e.name().as_ref())
                    .map_err(|e| e.to_string())?
                    .to_owned();
                let mut attributes = BTreeMap::new();
                for attribute in e.attributes() {
                    let attribute = attribute.map_err(|e| format!("{what}: {e}"))?;
                    let key = std::str::from_utf8(attribute.key.as_ref())
                        .map_err(|e| e.to_string())?
                        .to_owned();
                    let value = attribute
                        .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, decoder)
                        .map_err(|e| format!("{what}: {e}"))?
                        .into_owned();
                    attributes.insert(key, value);
                }
                stack.push(Element {
                    tag,
                    attributes,
                    children: vec![],
                    text: String::new(),
                });
            }
            Event::End(_) => {
                let done = stack
                    .pop()
                    .ok_or_else(|| format!("{what} closes an element twice"))?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => root = Some(done),
                }
            }
            Event::Text(text) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&String::from_utf8_lossy(&text));
                }
            }
            Event::DocType(_) => return Err(format!("{what}: a DOCTYPE is not supported")),
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(format!("{what} ends inside an element"));
    }
    root.ok_or_else(|| format!("{what} has no root element"))
}

fn unit_metres(unit: &str) -> Result<f64, String> {
    match unit.trim() {
        "mm" => Ok(0.001),
        "cm" => Ok(0.01),
        "inch" => Ok(0.0254),
        other => Err(format!(
            "Unsupported unit `{other}`; expected mm, cm or inch"
        )),
    }
}

/// Individual measurements: every value in the file's own unit.
#[derive(Clone, Debug)]
pub struct Measurements {
    /// One file unit in metres.
    pub unit_m: f64,
    pub values: BTreeMap<String, f64>,
}

/// Read a `.vit` file. A value may be a formula over the measurements written before it.
/// Multisize tables (`.vst`) are refused: they have no single value per measurement.
pub fn read_vit(source: &str) -> Result<Measurements, String> {
    let root = parse(source, "Measurements file")?;
    if root.tag == "vst" {
        return Err(
            "Multisize measurements (.vst) are not supported; export individual measurements (.vit)"
                .into(),
        );
    }
    if root.tag != "vit" {
        return Err("Not an individual measurements file: the root element is not <vit>".into());
    }
    let unit_m = unit_metres(
        &root
            .child("unit")
            .ok_or("Measurements file has no <unit>")?
            .text,
    )?;
    let mut values = BTreeMap::new();
    if let Some(body) = root.child("body-measurements") {
        for m in body.children(&["m"]) {
            let name = m
                .need("name")
                .map_err(|e| format!("Measurement: {e}"))?
                .to_owned();
            let text = m
                .need("value")
                .map_err(|e| format!("Measurement {name}: {e}"))?;
            let value = formula::evaluate(text, &mut |other| {
                values
                    .get(other)
                    .copied()
                    .ok_or_else(|| format!("unknown measurement `{other}`"))
            })
            .map_err(|e| format!("Measurement {name}: {e}"))?;
            values.insert(name, value);
        }
    }
    Ok(Measurements { unit_m, values })
}

/// The measurements file a draft names, as written (often relative to the draft).
pub fn measurements_path(source: &str) -> Option<String> {
    let root = parse(source, "Pattern").ok()?;
    let m = root.child("measurements")?;
    let path = m.get("path").unwrap_or(m.text.as_str()).trim();
    (!path.is_empty()).then(|| path.to_owned())
}

/// A draft or measurements file as text, within the input limit.
pub fn load(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if text.len() > MAX_BYTES {
        return Err(format!("{} exceeds the 8 MiB input limit", path.display()));
    }
    Ok(text)
}

/// The measurements file the draft at `pattern` names: as written, relative to the draft's
/// folder, or by its file name beside the draft (a draft moved from another computer keeps
/// an old path). `Ok(None)` when the draft names none; an error when the named file is not
/// in any of those places.
pub fn locate_measurements(pattern: &Path, source: &str) -> Result<Option<PathBuf>, String> {
    let Some(named) = measurements_path(source) else {
        return Ok(None);
    };
    // Both separators: the path may come from another system.
    let named_path = PathBuf::from(named.replace('\\', "/"));
    let folder = pattern.parent().unwrap_or(Path::new(""));
    let mut candidates = vec![named_path.clone(), folder.join(&named_path)];
    if let Some(name) = named_path.file_name() {
        candidates.push(folder.join(name));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(Some)
        .ok_or_else(|| format!("Measurements file not found: {named}"))
}

type Cubic = [DVec2; 4];

#[derive(Clone, Debug)]
enum Object {
    Point(DVec2),
    Curve(Vec<Cubic>),
}

fn direction(degrees: f64) -> DVec2 {
    let a = degrees.to_radians();
    DVec2::new(a.cos(), -a.sin())
}
fn angle_of(v: DVec2) -> f64 {
    (-v.y).atan2(v.x).to_degrees().rem_euclid(360.)
}
fn cubic_at(c: &Cubic, t: f64) -> DVec2 {
    let u = 1. - t;
    c[0] * (u * u * u) + c[1] * (3. * u * u * t) + c[2] * (3. * u * t * t) + c[3] * (t * t * t)
}
/// A curve as a polyline within `tolerance` of it, both ends included.
fn flatten(curve: &[Cubic], tolerance: f64) -> Vec<DVec2> {
    let mut out = vec![];
    for c in curve {
        let bend = (c[0] - 2. * c[1] + c[2])
            .length()
            .max((c[1] - 2. * c[2] + c[3]).length());
        let n = ((0.75 * bend / tolerance).sqrt().ceil() as usize).clamp(1, 1024);
        if out.is_empty() {
            out.push(c[0]);
        }
        for i in 1..=n {
            out.push(cubic_at(c, i as f64 / n as f64));
        }
    }
    out
}
fn samples(curve: &[Cubic]) -> Vec<DVec2> {
    let mut out = vec![];
    for c in curve {
        if out.is_empty() {
            out.push(c[0]);
        }
        for i in 1..=LENGTH_SAMPLES {
            out.push(cubic_at(c, i as f64 / LENGTH_SAMPLES as f64));
        }
    }
    out
}
fn length(curve: &[Cubic]) -> f64 {
    samples(curve).windows(2).map(|w| w[0].distance(w[1])).sum()
}
fn along(curve: &[Cubic], distance: f64) -> Result<DVec2, String> {
    let points = samples(curve);
    let total: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if distance < 0. || distance > total * (1. + 1e-9) + 1e-9 {
        return Err(format!(
            "length {distance} is outside the curve (its length is {total})"
        ));
    }
    let mut left = distance;
    for w in points.windows(2) {
        let step = w[0].distance(w[1]);
        if left <= step {
            return Ok(if step > 0. {
                w[0].lerp(w[1], left / step)
            } else {
                w[0]
            });
        }
        left -= step;
    }
    points.last().copied().ok_or("the curve is empty".into())
}
/// Where the infinite lines through `a,b` and `c,d` cross.
fn line_line(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Result<DVec2, String> {
    let r = b - a;
    let s = d - c;
    let det = r.perp_dot(s);
    if det.abs() <= 1e-12 * r.length() * s.length() || det == 0. {
        return Err("the lines are parallel".into());
    }
    Ok(a + r * ((c - a).perp_dot(s) / det))
}
fn unit(v: DVec2, what: &str) -> Result<DVec2, String> {
    let n = v.normalize_or_zero();
    if n == DVec2::ZERO {
        Err(format!("{what} has no length"))
    } else {
        Ok(n)
    }
}
/// A circular arc from `a0` counter-clockwise through `sweep` degrees, as cubics of at most
/// 45 degrees: each is within four millionths of the radius of the circle.
fn arc(center: DVec2, radius: f64, a0: f64, sweep: f64) -> Vec<Cubic> {
    let pieces = (sweep / 45.).ceil().max(1.) as usize;
    let step = sweep / pieces as f64;
    let k = 4. / 3. * (step.to_radians() / 4.).tan() * radius;
    let tangent = |a: f64| {
        let r = a.to_radians();
        DVec2::new(-r.sin(), -r.cos())
    };
    (0..pieces)
        .map(|i| {
            let a = a0 + step * i as f64;
            let b = a + step;
            let p0 = center + direction(a) * radius;
            let p3 = center + direction(b) * radius;
            [p0, p0 + tangent(a) * k, p3 - tangent(b) * k, p3]
        })
        .collect()
}

struct Draft {
    objects: BTreeMap<u32, Object>,
    /// Modeling objects and other references: id to the object it stands for.
    alias: BTreeMap<u32, u32>,
    point_names: BTreeMap<String, u32>,
    names_of: BTreeMap<u32, String>,
    values: BTreeMap<String, f64>,
    increments: BTreeMap<String, String>,
    evaluating: BTreeSet<String>,
    failed: BTreeMap<u32, String>,
    losses: Vec<String>,
    dropped_losses: usize,
}

impl Draft {
    fn lose(&mut self, text: String) {
        if self.losses.len() < MAX_LOSSES {
            self.losses.push(text);
        } else {
            self.dropped_losses += 1;
        }
    }
    fn resolve(&self, mut id: u32) -> u32 {
        for _ in 0..8 {
            match self.alias.get(&id) {
                Some(&next) if next != id => id = next,
                _ => break,
            }
        }
        id
    }
    fn object(&self, id: u32) -> Result<&Object, String> {
        let id = self.resolve(id);
        self.objects
            .get(&id)
            .ok_or_else(|| match self.failed.get(&id) {
                Some(reason) => format!("object {id} was not built ({reason})"),
                None => format!("object {id} does not exist"),
            })
    }
    fn point(&self, id: u32) -> Result<DVec2, String> {
        match self.object(id)? {
            Object::Point(p) => Ok(*p),
            Object::Curve(_) => Err(format!("object {id} is a curve, not a point")),
        }
    }
    fn curve(&self, id: u32) -> Result<&[Cubic], String> {
        match self.object(id)? {
            Object::Curve(c) => Ok(c),
            Object::Point(_) => Err(format!("object {id} is a point, not a curve")),
        }
    }
    fn named(&self, name: &str) -> Option<DVec2> {
        self.point_names
            .get(name)
            .and_then(|id| self.point(*id).ok())
    }
    /// The two point names in `A_B`, where a name may itself contain `_`.
    fn pair(&self, text: &str) -> Option<(DVec2, DVec2)> {
        text.match_indices('_')
            .find_map(|(i, _)| Some((self.named(&text[..i])?, self.named(&text[i + 1..])?)))
    }
    fn variable(&mut self, name: &str) -> Result<f64, String> {
        if let Some(value) = self.values.get(name) {
            return Ok(*value);
        }
        if let Some(text) = self.increments.get(name).cloned() {
            if !self.evaluating.insert(name.to_owned()) {
                return Err(format!("variable `{name}` depends on itself"));
            }
            let value = self.evaluate(&text);
            self.evaluating.remove(name);
            let value = value.map_err(|e| format!("variable `{name}`: {e}"))?;
            self.values.insert(name.to_owned(), value);
            return Ok(value);
        }
        if let Some(rest) = name.strip_prefix("AngleLine_")
            && let Some((a, b)) = self.pair(rest)
        {
            return Ok(angle_of(b - a));
        }
        if let Some(rest) = name.strip_prefix("Line_")
            && let Some((a, b)) = self.pair(rest)
        {
            return Ok(a.distance(b));
        }
        Err(format!(
            "unknown variable `{name}` (a measurement needs the measurements file)"
        ))
    }
    fn evaluate(&mut self, text: &str) -> Result<f64, String> {
        formula::evaluate(text, &mut |name| self.variable(name))
    }
    fn number(&mut self, e: &Element, name: &str) -> Result<f64, String> {
        let text = e.need(name)?.to_owned();
        self.evaluate(&text)
            .map_err(|error| format!("`{name}`: {error}"))
    }
    fn at(&self, e: &Element, name: &str) -> Result<DVec2, String> {
        self.point(e.id(name)?)
    }

    fn point_tool(&mut self, e: &Element) -> Result<DVec2, String> {
        let kind = e.get("type").unwrap_or("");
        Ok(match kind {
            "single" => DVec2::new(e.plain("x")?, e.plain("y")?),
            "endLine" => {
                let base = self.at(e, "basePoint")?;
                base + direction(self.number(e, "angle")?) * self.number(e, "length")?
            }
            "alongLine" => {
                let first = self.at(e, "firstPoint")?;
                let second = self.at(e, "secondPoint")?;
                first + unit(second - first, "the line")? * self.number(e, "length")?
            }
            "shoulder" => {
                let p1 = self.at(e, "p1Line")?;
                let p2 = self.at(e, "p2Line")?;
                let shoulder = self.at(e, "pShoulder")?;
                let length = self.number(e, "length")?;
                let d = unit(p2 - p1, "the line")?;
                let foot = p1 + d * (shoulder - p1).dot(d);
                let distance = shoulder.distance(foot);
                if distance > length * (1. + 1e-9) {
                    return Err("the length does not reach the line".into());
                }
                foot + d * (length * length - distance * distance).max(0.).sqrt()
            }
            "normal" => {
                let first = self.at(e, "firstPoint")?;
                let second = self.at(e, "secondPoint")?;
                let d = unit(second - first, "the line")?;
                let turn = match e.get("angle") {
                    Some(_) => self.number(e, "angle")?,
                    None => 0.,
                };
                first
                    + direction(angle_of(DVec2::new(d.y, -d.x)) + turn)
                        * self.number(e, "length")?
            }
            "bisector" => {
                let first = self.at(e, "firstPoint")?;
                let second = self.at(e, "secondPoint")?;
                let third = self.at(e, "thirdPoint")?;
                let a1 = angle_of(first - second);
                let between = (angle_of(third - second) - a1).rem_euclid(360.);
                let a = if between > 180. {
                    a1 - (360. - between) / 2.
                } else {
                    a1 + between / 2.
                };
                second + direction(a) * self.number(e, "length")?
            }
            "lineIntersect" => line_line(
                self.at(e, "p1Line1")?,
                self.at(e, "p2Line1")?,
                self.at(e, "p1Line2")?,
                self.at(e, "p2Line2")?,
            )?,
            "height" => {
                let base = self.at(e, "basePoint")?;
                let p1 = self.at(e, "p1Line")?;
                let d = unit(self.at(e, "p2Line")? - p1, "the line")?;
                p1 + d * (base - p1).dot(d)
            }
            "pointOfIntersection" => {
                DVec2::new(self.at(e, "firstPoint")?.x, self.at(e, "secondPoint")?.y)
            }
            "pointOfContact" => {
                let center = self.at(e, "center")?;
                let first = self.at(e, "firstPoint")?;
                let second = self.at(e, "secondPoint")?;
                let radius = self.number(e, "radius")?;
                let d = unit(second - first, "the line")?;
                let middle = (center - first).dot(d);
                let distance = (first + d * middle).distance(center);
                if distance > radius * (1. + 1e-9) {
                    return Err("the circle does not reach the line".into());
                }
                let half = (radius * radius - distance * distance).max(0.).sqrt();
                let span = first.distance(second);
                let inside = |t: f64| (-1e-9..=span + 1e-9).contains(&t);
                let (a, b) = (middle - half, middle + half);
                // The crossing on the segment; when both or neither are, the one nearer
                // the first point.
                let t = match (inside(a), inside(b)) {
                    (true, false) => a,
                    (false, true) => b,
                    _ if a.abs() <= b.abs() => a,
                    _ => b,
                };
                first + d * t
            }
            "triangle" => {
                // The point on the axis that sees the two points at a right angle; of the
                // two, the one further along the axis.
                let a1 = self.at(e, "axisP1")?;
                let u = unit(self.at(e, "axisP2")? - a1, "the axis")?;
                let f = self.at(e, "firstPoint")? - a1;
                let s = self.at(e, "secondPoint")? - a1;
                let b = u.dot(f + s);
                let discriminant = b * b - 4. * f.dot(s);
                if discriminant < 0. {
                    return Err("no point on the axis makes a right angle".into());
                }
                a1 + u * ((b + discriminant.sqrt()) / 2.)
            }
            "lineIntersectAxis" => {
                let base = self.at(e, "basePoint")?;
                let axis = direction(self.number(e, "angle")?);
                line_line(
                    base,
                    base + axis,
                    self.at(e, "p1Line")?,
                    self.at(e, "p2Line")?,
                )?
            }
            "curveIntersectAxis" => {
                let base = self.at(e, "basePoint")?;
                let axis = direction(self.number(e, "angle")?);
                let points = samples(self.curve(e.id("curve")?)?);
                points
                    .windows(2)
                    .find_map(|w| {
                        let side = |p: DVec2| axis.perp_dot(p - base);
                        let (a, b) = (side(w[0]), side(w[1]));
                        (a == 0. || (a < 0.) != (b < 0.)).then(|| {
                            if a == b {
                                w[0]
                            } else {
                                w[0].lerp(w[1], a / (a - b))
                            }
                        })
                    })
                    .ok_or("the axis does not cross the curve")?
            }
            "cutSpline" => {
                let length = self.number(e, "length")?;
                along(self.curve(e.id("spline")?)?, length)?
            }
            "cutSplinePath" => {
                let length = self.number(e, "length")?;
                along(self.curve(e.id("splinePath")?)?, length)?
            }
            "cutArc" => {
                let length = self.number(e, "length")?;
                along(self.curve(e.id("arc")?)?, length)?
            }
            other => return Err(format!("point tool `{other}` is not supported")),
        })
    }

    /// A cubic between two points from the angle and length of each handle.
    fn handles(p1: DVec2, p4: DVec2, a1: f64, l1: f64, a2: f64, l2: f64) -> Cubic {
        [p1, p1 + direction(a1) * l1, p4 + direction(a2) * l2, p4]
    }
    /// The older form: handle lengths as factors of a quarter-circle through the ends.
    fn factors(p1: DVec2, p4: DVec2, a1: f64, k1: f64, a2: f64, k2: f64, k: f64) -> Cubic {
        let radius = p1.distance(p4) / std::f64::consts::SQRT_2;
        let l = k * radius * 4. / 3. * (std::f64::consts::FRAC_PI_2 / 4.).tan();
        Self::handles(p1, p4, a1, l * k1, a2, l * k2)
    }
    fn spline_tool(&mut self, e: &Element) -> Result<Vec<Cubic>, String> {
        let kind = e.get("type").unwrap_or("");
        let path: Vec<&Element> = e.children(&["pathPoint"]).collect();
        let knots = |draft: &Self| -> Result<Vec<DVec2>, String> {
            if path.len() < 2 {
                return Err("a curve path needs at least two points".into());
            }
            path.iter().map(|p| draft.at(p, "pSpline")).collect()
        };
        Ok(match kind {
            "simpleInteractive" => vec![Self::handles(
                self.at(e, "point1")?,
                self.at(e, "point4")?,
                self.number(e, "angle1")?,
                self.number(e, "length1")?,
                self.number(e, "angle2")?,
                self.number(e, "length2")?,
            )],
            "simple" => vec![Self::factors(
                self.at(e, "point1")?,
                self.at(e, "point4")?,
                e.plain("angle1")?,
                e.plain("kAsm1")?,
                e.plain("angle2")?,
                e.plain("kAsm2")?,
                e.plain("kCurve")?,
            )],
            "cubicBezier" => vec![[
                self.at(e, "point1")?,
                self.at(e, "point2")?,
                self.at(e, "point3")?,
                self.at(e, "point4")?,
            ]],
            "pathInteractive" => {
                let knots = knots(self)?;
                let mut out = vec![];
                for i in 0..knots.len() - 1 {
                    out.push(Self::handles(
                        knots[i],
                        knots[i + 1],
                        self.number(path[i], "angle2")?,
                        self.number(path[i], "length2")?,
                        self.number(path[i + 1], "angle1")?,
                        self.number(path[i + 1], "length1")?,
                    ));
                }
                out
            }
            "path" => {
                let knots = knots(self)?;
                let k = e.plain("kCurve")?;
                let mut out = vec![];
                for i in 0..knots.len() - 1 {
                    // One angle per knot: the way out; the way in is opposite.
                    out.push(Self::factors(
                        knots[i],
                        knots[i + 1],
                        path[i].plain("angle")?,
                        path[i].plain("kAsm2")?,
                        path[i + 1].plain("angle")? + 180.,
                        path[i + 1].plain("kAsm1")?,
                        k,
                    ));
                }
                out
            }
            "cubicBezierPath" => {
                let knots = knots(self)?;
                if knots.len() < 4 || (knots.len() - 1) % 3 != 0 {
                    return Err("a cubic Bézier path needs 3n+1 points".into());
                }
                knots
                    .windows(4)
                    .step_by(3)
                    .map(|w| [w[0], w[1], w[2], w[3]])
                    .collect()
            }
            other => return Err(format!("curve tool `{other}` is not supported")),
        })
    }
    fn arc_tool(&mut self, e: &Element) -> Result<Vec<Cubic>, String> {
        let center = self.at(e, "center")?;
        let radius = self.number(e, "radius")?;
        if radius <= 0. {
            return Err("the radius is not positive".into());
        }
        let a1 = self.number(e, "angle1")?;
        let sweep = match e.get("type").unwrap_or("") {
            "simple" => {
                let sweep = (self.number(e, "angle2")? - a1).rem_euclid(360.);
                if sweep == 0. { 360. } else { sweep }
            }
            "arcWithLength" => (self.number(e, "length")? / radius).to_degrees(),
            other => return Err(format!("arc tool `{other}` is not supported")),
        };
        if !(sweep > 0. && sweep <= 360.) {
            return Err("the arc does not sweep between 0 and 360 degrees".into());
        }
        Ok(arc(center, radius, a1, sweep))
    }
    fn operation(&mut self, e: &Element) -> Result<(), String> {
        let kind = e.get("type").unwrap_or("");
        let map: Box<dyn Fn(DVec2) -> DVec2> = match kind {
            "rotation" => {
                let center = self.at(e, "center")?;
                let a = self.number(e, "angle")?.to_radians();
                let (sin, cos) = a.sin_cos();
                Box::new(move |p| {
                    let v = p - center;
                    center + DVec2::new(v.x * cos + v.y * sin, -v.x * sin + v.y * cos)
                })
            }
            "flippingByLine" => {
                let p1 = self.at(e, "p1Line")?;
                let d = unit(self.at(e, "p2Line")? - p1, "the mirror line")?;
                Box::new(move |p| {
                    let v = p - p1;
                    p1 + d * (2. * v.dot(d)) - v
                })
            }
            "flippingByAxis" => {
                let center = self.at(e, "center")?;
                // 1 is the vertical axis through the centre, 2 the horizontal one.
                match e.get("axisType").map(str::trim) {
                    Some("1") => Box::new(move |p| DVec2::new(2. * center.x - p.x, p.y)),
                    Some("2") => Box::new(move |p| DVec2::new(p.x, 2. * center.y - p.y)),
                    _ => return Err("the mirror axis is neither vertical nor horizontal".into()),
                }
            }
            "moving" => {
                if let Some(text) = e.get("rotationAngle")
                    && self.evaluate(text).is_ok_and(|a| a.rem_euclid(360.) != 0.)
                {
                    return Err("moving with a rotation is not supported".into());
                }
                let offset = direction(self.number(e, "angle")?) * self.number(e, "length")?;
                Box::new(move |p| p + offset)
            }
            other => return Err(format!("operation `{other}` is not supported")),
        };
        let items = |tag: &str| -> Result<Vec<u32>, String> {
            e.child(tag)
                .ok_or_else(|| format!("missing <{tag}>"))?
                .children(&["item"])
                .map(|i| i.id("idObject"))
                .collect()
        };
        let (source, destination) = (items("source")?, items("destination")?);
        if source.len() != destination.len() {
            return Err("source and destination lists differ in length".into());
        }
        let suffix = e.get("suffix").unwrap_or("").to_owned();
        for (from, to) in source.into_iter().zip(destination) {
            let moved = match self.object(from)? {
                Object::Point(p) => Object::Point(map(*p)),
                Object::Curve(c) => Object::Curve(c.iter().map(|c| c.map(&map)).collect()),
            };
            if let Some(name) = self.names_of.get(&self.resolve(from)).cloned() {
                self.name_point(to, format!("{name}{suffix}"));
            }
            self.objects.insert(to, moved);
        }
        Ok(())
    }
    fn name_point(&mut self, id: u32, name: String) {
        self.point_names.entry(name.clone()).or_insert(id);
        self.names_of.insert(id, name);
    }
    /// `Spl_A_B` and `SplPath_A_B`: the length of a curve between two named points.
    fn name_curve(&mut self, prefix: &str, curve: &[Cubic], ends: Option<(u32, u32)>) {
        if let Some((a, b)) = ends
            && let (Some(a), Some(b)) = (
                self.names_of.get(&self.resolve(a)),
                self.names_of.get(&self.resolve(b)),
            )
        {
            let name = format!("{prefix}_{a}_{b}");
            self.values.entry(name).or_insert_with(|| length(curve));
        }
    }

    fn calculation(&mut self, e: &Element) {
        let Ok(id) = e.id("id") else {
            return;
        };
        let kind = e.get("type").unwrap_or("").to_owned();
        let built = match e.tag.as_str() {
            "point" => self.point_tool(e).map(|p| {
                if let Some(name) = e.get("name") {
                    self.name_point(id, name.to_owned());
                }
                Some(Object::Point(p))
            }),
            "spline" => self.spline_tool(e).map(|curve| {
                let path: Vec<&Element> = e.children(&["pathPoint"]).collect();
                let ends = if path.is_empty() {
                    e.id("point1").ok().zip(e.id("point4").ok())
                } else {
                    path.first()
                        .and_then(|p| p.id("pSpline").ok())
                        .zip(path.last().and_then(|p| p.id("pSpline").ok()))
                };
                let prefix = if path.is_empty() { "Spl" } else { "SplPath" };
                self.name_curve(prefix, &curve, ends);
                Some(Object::Curve(curve))
            }),
            "arc" => self.arc_tool(e).map(|c| Some(Object::Curve(c))),
            "operation" => self.operation(e).map(|()| None),
            // A line only draws between two points; it makes no object.
            "line" => Ok(None),
            "elArc" => Err("elliptical arcs are not supported".into()),
            _ => return,
        };
        match built {
            Ok(Some(object)) => {
                self.objects.insert(id, object);
            }
            Ok(None) => {}
            Err(reason) => {
                self.lose(format!(
                    "Draft tool {} `{kind}` #{id} skipped: {reason}",
                    e.tag
                ));
                self.failed.insert(id, reason);
            }
        }
    }

    fn piece(&self, e: &Element, tolerance: f64) -> Result<Vec<DVec2>, String> {
        let holder = e.child("nodes").unwrap_or(e);
        let mut points: Vec<DVec2> = vec![];
        let push = |p: DVec2, points: &mut Vec<DVec2>| {
            if points.last().is_none_or(|last| last.distance(p) > 1e-9) {
                points.push(p);
            }
        };
        let mut any = false;
        for node in holder.children(&["node"]) {
            if node.flag("excluded") == Some(true) {
                continue;
            }
            any = true;
            let id = node.id("idObject")?;
            match self.object(id)? {
                Object::Point(p) => push(*p, &mut points),
                Object::Curve(curve) => {
                    let mut line = flatten(curve, tolerance);
                    // The file says which way the curve is walked; without it, the way
                    // that starts nearer the point before.
                    let reversed = node.flag("reverse").unwrap_or_else(|| {
                        points.last().is_some_and(|last| {
                            line.last()
                                .is_some_and(|end| last.distance(*end) < last.distance(line[0]))
                        })
                    });
                    if reversed {
                        line.reverse();
                    }
                    for p in line {
                        push(p, &mut points);
                    }
                }
            }
        }
        if !any {
            return Err("it has no nodes".into());
        }
        if points.len() > 1 && points[0].distance(points[points.len() - 1]) <= 1e-9 {
            points.pop();
        }
        if !(3..=MAX_CONTOUR_POINTS).contains(&points.len()) {
            return Err(format!(
                "its outline has {} points; 3 to {MAX_CONTOUR_POINTS} are needed",
                points.len()
            ));
        }
        Ok(points)
    }
}

/// Replay a `.val` draft with the given measurements and return every piece's main path.
/// Fails when the file is not a draft or no piece can be built; anything left out of a
/// successful read is listed in `losses`, which the caller must show.
pub fn read_val(
    source: &str,
    measurements: Option<&Measurements>,
    options: Options,
) -> Result<Drawing, String> {
    if !options.chord_error_m.is_finite()
        || options.chord_error_m <= 0.
        || options.chord_error_m > 0.01
    {
        return Err("Curve tolerance must be positive and at most 10 mm".into());
    }
    let root = parse(source, "Pattern")?;
    if root.tag != "pattern" {
        return Err(
            "Not a Valentina or Seamly2D pattern: the root element is not <pattern>".into(),
        );
    }
    let unit_m = unit_metres(&root.child("unit").ok_or("Pattern has no <unit>")?.text)?;
    let mut draft = Draft {
        objects: BTreeMap::new(),
        alias: BTreeMap::new(),
        point_names: BTreeMap::new(),
        names_of: BTreeMap::new(),
        values: BTreeMap::new(),
        increments: BTreeMap::new(),
        evaluating: BTreeSet::new(),
        failed: BTreeMap::new(),
        losses: vec![
            "Outlines only: seam allowances, notches, internal paths, grainlines and labels \
             are not imported"
                .into(),
            format!(
                "Curves become polygon edges with chord error at most {} m",
                options.chord_error_m
            ),
            "Formulas are evaluated once: the imported panels do not follow later changes \
             to measurements"
                .into(),
        ],
        dropped_losses: 0,
    };
    match measurements {
        Some(m) => {
            // Lengths are restated in the draft's own unit.
            let scale = m.unit_m / unit_m;
            for (name, value) in &m.values {
                draft.values.insert(name.clone(), value * scale);
            }
            draft
                .losses
                .push(format!("{} measurements were used", m.values.len()));
        }
        None => draft.losses.push(
            "No measurements file was given: tools whose formulas use a measurement are skipped"
                .into(),
        ),
    }
    // Both spellings of the variables table.
    for table in root.children(&["increments", "variables"]) {
        for increment in table.children(&["increment", "variable"]) {
            if let (Some(name), Some(text)) = (increment.get("name"), increment.get("formula")) {
                draft.increments.insert(name.to_owned(), text.to_owned());
            }
        }
    }
    let blocks: Vec<&Element> = root.children(&["draw", "draftBlock"]).collect();
    if blocks.is_empty() {
        return Err("Pattern has no draft block".into());
    }
    for block in &blocks {
        for calculation in block.children(&["calculation"]) {
            for tool in &calculation.children {
                draft.calculation(tool);
            }
        }
        for modeling in block.children(&["modeling"]) {
            for e in &modeling.children {
                if let (Ok(id), Ok(target)) = (e.id("id"), e.id("idObject")) {
                    draft.alias.insert(id, target);
                } else if e.tag == "tools" {
                    draft.lose("United pieces are not supported".into());
                }
            }
        }
    }
    let tolerance = options.chord_error_m / unit_m;
    let mut outlines = vec![];
    let mut first_failure = None;
    for block in &blocks {
        for list in block.children(&["details", "pieces"]) {
            for piece in list.children(&["detail", "piece"]) {
                let name = match piece.get("name").map(str::trim) {
                    Some(name) if !name.is_empty() => name.to_owned(),
                    _ => format!("Piece {}", piece.get("id").unwrap_or("?")),
                };
                if outlines.len() == MAX_PIECES {
                    draft.lose(format!(
                        "Piece `{name}` left out: more than {MAX_PIECES} pieces"
                    ));
                    continue;
                }
                match draft.piece(piece, tolerance) {
                    Ok(points) => {
                        if piece.flag("seamAllowance") == Some(true) {
                            let width = piece.get("width").unwrap_or("?");
                            draft.lose(format!(
                                "Piece `{name}`: its seam allowance ({width}) is not imported; \
                                 the outline is the sewing line"
                            ));
                        }
                        outlines.push(Outline {
                            name,
                            points: points.into_iter().map(|p| p * unit_m).collect(),
                        });
                    }
                    Err(reason) => {
                        let text = format!("Piece `{name}` left out: {reason}");
                        first_failure.get_or_insert_with(|| text.clone());
                        draft.lose(text);
                    }
                }
            }
        }
    }
    if outlines.is_empty() {
        return Err(first_failure.unwrap_or_else(|| "Pattern has no pieces".into()));
    }
    if draft.dropped_losses > 0 {
        draft
            .losses
            .push(format!("… and {} more notes", draft.dropped_losses));
    }
    Ok(Drawing {
        outlines,
        losses: draft.losses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_follow_the_screen() {
        assert!(direction(0.).distance(DVec2::new(1., 0.)) < 1e-12);
        assert!(direction(90.).distance(DVec2::new(0., -1.)) < 1e-12);
        assert!((angle_of(DVec2::new(0., -1.)) - 90.).abs() < 1e-12);
        assert!((angle_of(DVec2::new(-1., 0.)) - 180.).abs() < 1e-12);
    }

    #[test]
    fn an_arc_keeps_its_radius_and_length() {
        let c = DVec2::new(2., 3.);
        let curve = arc(c, 5., 30., 200.);
        for p in samples(&curve) {
            assert!((p.distance(c) - 5.).abs() < 5e-5, "{}", p.distance(c));
        }
        assert!((length(&curve) - 5. * 200f64.to_radians()).abs() < 5e-4);
        assert!(curve[0][0].distance(c + direction(30.) * 5.) < 1e-12);
        assert!(curve.last().unwrap()[3].distance(c + direction(230.) * 5.) < 1e-12);
    }

    #[test]
    fn a_point_along_a_curve_is_at_that_length() {
        let line = [[
            DVec2::ZERO,
            DVec2::new(1., 0.),
            DVec2::new(2., 0.),
            DVec2::new(3., 0.),
        ]];
        assert!(along(&line, 1.25).unwrap().distance(DVec2::new(1.25, 0.)) < 1e-9);
        assert!(along(&line, 3.5).is_err());
        assert!(along(&line, -0.1).is_err());
    }
}
