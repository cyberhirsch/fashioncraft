//! Closed vector outlines from the pages of a PDF, in physical metres, +Y down.
//!
//! A pattern PDF is a drawing: its pieces are paths that are stroked or filled. This reader
//! finds the pages, replays the path operators of their content with the transforms in
//! force, and returns every closed path that is large enough to be a piece. It reads no
//! text, colour, layer or line style, and it never guesses a scale: one PDF unit is 1/72
//! inch (times the page's `UserUnit`), as the file says.
//!
//! The file is read the way a repairing reader does: every `N G obj` in the file is parsed
//! in order, later definitions replacing earlier ones, and the objects inside object streams
//! are unpacked. No cross-reference table is trusted, so files with a classic table, a
//! cross-reference stream or a damaged one are read alike. Encrypted files are refused.
//! Streams are read with `FlateDecode`, `ASCII85Decode` and `ASCIIHexDecode`.
use super::svg_import::{Drawing, Outline, OutlineKind};
use glam::{DAffine2, DMat2, DVec2};
use std::collections::{BTreeMap, BTreeSet};

/// How `svg_import::prepare_outlines` names what this reader yields.
pub const KIND: OutlineKind = OutlineKind {
    label: "PDF",
    id_stem: "pdf",
    drawn_apart: true,
};

pub const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_OBJECTS: usize = 2_000_000;
const MAX_STREAM: usize = 128 * 1024 * 1024;
const MAX_INFLATED: usize = 512 * 1024 * 1024;
const MAX_PAGES: usize = 64;
const MAX_OPERATORS: usize = 8_000_000;
const MAX_POINTS: usize = 4_000_000;
const MAX_OUTLINES: usize = 512;
const MAX_CONTOUR_POINTS: usize = 4096;
const MAX_FORM_DEPTH: usize = 8;
const POINT_M: f64 = 0.0254 / 72.;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Maximum curve-to-chord error, in metres.
    pub chord_error_m: f64,
    /// A closed path whose larger side is under this is not offered as a piece, in metres.
    pub min_size_m: f64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            chord_error_m: 0.0001,
            min_size_m: 0.02,
        }
    }
}

type Dict = BTreeMap<String, Obj>;

#[derive(Clone, Debug)]
enum Obj {
    Null,
    Bool,
    Num(f64),
    Name(String),
    Str,
    Array(Vec<Obj>),
    Dict(Dict),
    Ref(u32),
    /// A stream's dictionary and where its undecoded bytes lie in the file.
    Stream(Dict, usize, usize),
    /// An operator of a content stream.
    Op(String),
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}
fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

struct Lexer<'a> {
    data: &'a [u8],
    at: usize,
}
impl<'a> Lexer<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }
    fn skip_space(&mut self) {
        while let Some(&b) = self.data.get(self.at) {
            if is_space(b) {
                self.at += 1;
            } else if b == b'%' {
                while self
                    .data
                    .get(self.at)
                    .is_some_and(|b| !matches!(b, 10 | 13))
                {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> &'a [u8] {
        let start = self.at;
        while self
            .data
            .get(self.at)
            .is_some_and(|b| !is_space(*b) && !is_delimiter(*b))
        {
            self.at += 1;
        }
        &self.data[start..self.at]
    }
    fn number(word: &[u8]) -> Option<f64> {
        if word.is_empty()
            || !word
                .iter()
                .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
        std::str::from_utf8(word)
            .ok()?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
    }
    /// The next object, or an operator when `operators` and a bare word that is no number or
    /// literal is met. `None` at the end of the data or on text that is no object.
    fn object(&mut self, depth: usize, operators: bool) -> Option<Obj> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.skip_space();
        let b = *self.data.get(self.at)?;
        match b {
            b'/' => {
                self.at += 1;
                let raw = self.word();
                let mut name = String::with_capacity(raw.len());
                let mut i = 0;
                while i < raw.len() {
                    // `#xx` is a byte written in hexadecimal.
                    let hex = |k: usize| raw.get(k).and_then(|c| (*c as char).to_digit(16));
                    if raw[i] == b'#'
                        && let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2))
                    {
                        name.push((h * 16 + l) as u8 as char);
                        i += 3;
                    } else {
                        name.push(raw[i] as char);
                        i += 1;
                    }
                }
                Some(Obj::Name(name))
            }
            b'(' => {
                let mut nesting = 0;
                while let Some(&c) = self.data.get(self.at) {
                    self.at += 1;
                    match c {
                        b'\\' => self.at += 1,
                        b'(' => nesting += 1,
                        b')' => {
                            nesting -= 1;
                            if nesting == 0 {
                                return Some(Obj::Str);
                            }
                        }
                        _ => {}
                    }
                }
                None
            }
            b'<' if self.data.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut dict = Dict::new();
                loop {
                    self.skip_space();
                    if self.data[self.at..].starts_with(b">>") {
                        self.at += 2;
                        return Some(Obj::Dict(dict));
                    }
                    let Obj::Name(key) = self.object(depth + 1, false)? else {
                        return None;
                    };
                    let value = self.object(depth + 1, false)?;
                    dict.insert(key, value);
                }
            }
            b'<' => {
                while let Some(&c) = self.data.get(self.at) {
                    self.at += 1;
                    if c == b'>' {
                        return Some(Obj::Str);
                    }
                }
                None
            }
            b'[' => {
                self.at += 1;
                let mut items = vec![];
                loop {
                    self.skip_space();
                    if self.data.get(self.at) == Some(&b']') {
                        self.at += 1;
                        return Some(Obj::Array(items));
                    }
                    items.push(self.object(depth + 1, false)?);
                }
            }
            b')' | b'>' | b']' | b'{' | b'}' => {
                // Stray in a content stream: step over it.
                self.at += 1;
                operators.then(|| Obj::Op(String::new()))
            }
            _ => {
                let start = self.at;
                let word = self.word();
                if word.is_empty() {
                    return None;
                }
                if let Some(n) = Self::number(word) {
                    // `N G R` is a reference to object N.
                    if !operators && n >= 0. && n.fract() == 0. {
                        let after = self.at;
                        self.skip_space();
                        let generation = self.word();
                        if !generation.is_empty() && generation.iter().all(u8::is_ascii_digit) {
                            self.skip_space();
                            if self.data.get(self.at) == Some(&b'R')
                                && self
                                    .data
                                    .get(self.at + 1)
                                    .is_none_or(|b| is_space(*b) || is_delimiter(*b))
                            {
                                self.at += 1;
                                return Some(Obj::Ref(n as u32));
                            }
                        }
                        self.at = after;
                    }
                    return Some(Obj::Num(n));
                }
                match word {
                    b"true" | b"false" => Some(Obj::Bool),
                    b"null" => Some(Obj::Null),
                    _ if operators => Some(Obj::Op(String::from_utf8_lossy(word).into_owned())),
                    _ => {
                        self.at = start;
                        None
                    }
                }
            }
        }
    }
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

struct Document<'a> {
    data: &'a [u8],
    objects: BTreeMap<u32, Obj>,
    /// Decoded object streams are kept here; the objects parsed from them hold no borrow.
    inflated: usize,
    losses: Vec<String>,
}

impl<'a> Document<'a> {
    fn resolve<'o>(&'o self, mut obj: &'o Obj) -> &'o Obj {
        for _ in 0..32 {
            match obj {
                Obj::Ref(n) => match self.objects.get(n) {
                    Some(target) => obj = target,
                    None => return &Obj::Null,
                },
                _ => break,
            }
        }
        obj
    }
    fn dict<'o>(&'o self, obj: &'o Obj) -> Option<&'o Dict> {
        match self.resolve(obj) {
            Obj::Dict(d) | Obj::Stream(d, _, _) => Some(d),
            _ => None,
        }
    }
    fn get<'o>(&'o self, dict: &'o Dict, key: &str) -> &'o Obj {
        dict.get(key).map_or(&Obj::Null, |o| self.resolve(o))
    }
    fn name<'o>(&'o self, dict: &'o Dict, key: &str) -> Option<&'o str> {
        match self.get(dict, key) {
            Obj::Name(n) => Some(n),
            _ => None,
        }
    }
    fn numbers(&self, obj: &Obj) -> Option<Vec<f64>> {
        match self.resolve(obj) {
            Obj::Array(items) => items
                .iter()
                .map(|i| match self.resolve(i) {
                    Obj::Num(n) => Some(*n),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }

    /// The decoded bytes of a stream object.
    fn decode(&mut self, obj: &Obj) -> Result<Vec<u8>, String> {
        let (dict, start, end) = match self.resolve(obj) {
            Obj::Stream(d, s, e) => (d.clone(), *s, *e),
            _ => return Err("a stream is missing".into()),
        };
        let mut bytes = self.data[start..end].to_vec();
        let filters: Vec<String> = match self.get(&dict, "Filter") {
            Obj::Name(n) => vec![n.clone()],
            Obj::Array(items) => items
                .iter()
                .filter_map(|i| match self.resolve(i) {
                    Obj::Name(n) => Some(n.clone()),
                    _ => None,
                })
                .collect(),
            _ => vec![],
        };
        for filter in filters {
            bytes = match filter.as_str() {
                "FlateDecode" | "Fl" => {
                    if let Some(parms) = self.dict(dict.get("DecodeParms").unwrap_or(&Obj::Null))
                        && matches!(self.get(parms, "Predictor"), Obj::Num(p) if *p > 1.)
                    {
                        return Err("a stream uses a predictor, which is not supported".into());
                    }
                    let left = MAX_INFLATED.saturating_sub(self.inflated).min(MAX_STREAM);
                    let out = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&bytes, left)
                        .map_err(|_| "a compressed stream is damaged or too large")?;
                    self.inflated += out.len();
                    out
                }
                "ASCII85Decode" | "A85" => ascii85(&bytes)?,
                "ASCIIHexDecode" | "AHx" => ascii_hex(&bytes),
                other => return Err(format!("a stream uses the unsupported filter {other}")),
            };
        }
        Ok(bytes)
    }

    fn scan(data: &'a [u8]) -> Result<Self, String> {
        let mut document = Self {
            data,
            objects: BTreeMap::new(),
            inflated: 0,
            losses: vec![],
        };
        let mut encrypted = false;
        let mut at = 0;
        while let Some(i) = find(data, b"obj", at) {
            at = i + 3;
            // `N G obj`, with the word ending there: not `endobj`.
            if i == 0 || !is_space(data[i - 1]) {
                continue;
            }
            if data
                .get(i + 3)
                .is_some_and(|b| !is_space(*b) && !is_delimiter(*b))
            {
                continue;
            }
            let mut k = i;
            let mut back = |digits: bool| {
                let end = k;
                while k > 0
                    && (if digits {
                        data[k - 1].is_ascii_digit()
                    } else {
                        is_space(data[k - 1])
                    })
                {
                    k -= 1;
                }
                (k, end)
            };
            back(false);
            let (g0, g1) = back(true);
            back(false);
            let (n0, n1) = back(true);
            if g0 == g1 || n0 == n1 || n1 - n0 > 9 {
                continue;
            }
            let Some(number) = std::str::from_utf8(&data[n0..n1])
                .ok()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            let mut lexer = Lexer::new(data, i + 3);
            let Some(mut object) = lexer.object(0, false) else {
                continue;
            };
            lexer.skip_space();
            if let Obj::Dict(dict) = &object
                && data[lexer.at..].starts_with(b"stream")
            {
                let mut start = lexer.at + 6;
                if data.get(start) == Some(&13) {
                    start += 1;
                }
                if data.get(start) == Some(&10) {
                    start += 1;
                }
                // The length the dictionary gives, when the stream does end there.
                let stated = match dict.get("Length") {
                    Some(Obj::Num(n)) if *n >= 0. => Some(*n as usize),
                    _ => None,
                }
                .and_then(|n| start.checked_add(n))
                .filter(|end| {
                    let mut tail = Lexer::new(data, (*end).min(data.len()));
                    tail.skip_space();
                    data[tail.at..].starts_with(b"endstream")
                });
                let end = match stated {
                    Some(end) => end,
                    None => {
                        let Some(mut end) = find(data, b"endstream", start) else {
                            continue;
                        };
                        if end > start && data[end - 1] == 10 {
                            end -= 1;
                        }
                        if end > start && data[end - 1] == 13 {
                            end -= 1;
                        }
                        end
                    }
                };
                if dict.contains_key("Encrypt") {
                    encrypted = true;
                }
                object = Obj::Stream(dict.clone(), start, end);
                at = end;
            } else {
                at = lexer.at;
            }
            if document.objects.len() >= MAX_OBJECTS {
                return Err("PDF exceeds the object budget".into());
            }
            document.objects.insert(number, object);
        }
        // A classic trailer names the encryption dictionary.
        let mut from = 0;
        while let Some(i) = find(data, b"trailer", from) {
            from = i + 7;
            if let Some(Obj::Dict(d)) = Lexer::new(data, from).object(0, false)
                && d.contains_key("Encrypt")
            {
                encrypted = true;
            }
        }
        if encrypted {
            return Err("Encrypted PDF: remove its password protection first".into());
        }
        if document.objects.is_empty() {
            return Err("Not a PDF: no object was found".into());
        }
        document.unpack_object_streams();
        Ok(document)
    }

    fn unpack_object_streams(&mut self) {
        let packed: Vec<u32> = self
            .objects
            .iter()
            .filter(|(_, o)| matches!(o, Obj::Stream(d, _, _) if matches!(d.get("Type"), Some(Obj::Name(n)) if n == "ObjStm")))
            .map(|(n, _)| *n)
            .collect();
        for number in packed {
            let object = self.objects[&number].clone();
            let Obj::Stream(dict, _, _) = &object else {
                continue;
            };
            let (Obj::Num(count), Obj::Num(first)) =
                (self.get(dict, "N").clone(), self.get(dict, "First").clone())
            else {
                continue;
            };
            let bytes = match self.decode(&object) {
                Ok(bytes) => bytes,
                Err(e) => {
                    self.losses
                        .push(format!("An object stream was skipped: {e}"));
                    continue;
                }
            };
            let mut header = Lexer::new(&bytes, 0);
            let mut entries = vec![];
            for _ in 0..(count as usize).min(MAX_OBJECTS) {
                let (Some(Obj::Num(n)), Some(Obj::Num(offset))) =
                    (header.object(0, false), header.object(0, false))
                else {
                    break;
                };
                entries.push((n as u32, first as usize + offset as usize));
            }
            for (n, offset) in entries {
                if offset >= bytes.len() || self.objects.len() >= MAX_OBJECTS {
                    continue;
                }
                if let Some(inner) = Lexer::new(&bytes, offset).object(0, false) {
                    // A definition written directly in the file is the later one.
                    self.objects.entry(n).or_insert(inner);
                }
            }
        }
    }

    /// The page dictionaries in reading order, with what they inherit from the page tree.
    fn pages(&self) -> Vec<Page> {
        let mut out = vec![];
        let root = self
            .objects
            .values()
            .find(|o| {
                self.dict(o)
                    .is_some_and(|d| self.name(d, "Type") == Some("Catalog"))
            })
            .and_then(|o| self.dict(o))
            .map(|d| self.get(d, "Pages"));
        let mut seen = BTreeSet::new();
        if let Some(root) = root {
            self.walk(root, &Inherited::default(), &mut out, &mut seen, 0);
        }
        if out.is_empty() {
            // No usable tree: every page object, in the order of their numbers.
            for object in self.objects.values() {
                if let Some(d) = self.dict(object)
                    && self.name(d, "Type") == Some("Page")
                {
                    self.walk(object, &Inherited::default(), &mut out, &mut seen, 0);
                }
            }
        }
        out
    }
    fn walk(
        &self,
        node: &Obj,
        inherited: &Inherited,
        out: &mut Vec<Page>,
        seen: &mut BTreeSet<usize>,
        depth: usize,
    ) {
        let Some(dict) = self.dict(node) else {
            return;
        };
        // A node is visited once: a tree that loops is a damaged file.
        if depth > MAX_DEPTH || !seen.insert(std::ptr::from_ref(dict) as usize) {
            return;
        }
        let mut here = inherited.clone();
        if let Some(b) = self.numbers(dict.get("MediaBox").unwrap_or(&Obj::Null))
            && b.len() == 4
        {
            here.media_box = Some([b[0], b[1], b[2], b[3]]);
        }
        if let Some(r) = self.dict(dict.get("Resources").unwrap_or(&Obj::Null)) {
            here.resources = Some(r.clone());
        }
        if let Obj::Num(r) = self.get(dict, "Rotate") {
            here.rotate = *r;
        }
        match self.get(dict, "Kids") {
            Obj::Array(kids) => {
                for kid in kids {
                    self.walk(kid, &here, out, seen, depth + 1);
                }
            }
            _ => {
                let contents = match self.get(dict, "Contents") {
                    Obj::Array(items) => items.clone(),
                    Obj::Null => vec![],
                    _ => vec![dict.get("Contents").cloned().unwrap_or(Obj::Null)],
                };
                let user_unit = match self.get(dict, "UserUnit") {
                    Obj::Num(u) if *u > 0. => *u,
                    _ => 1.,
                };
                out.push(Page {
                    contents,
                    media_box: here.media_box.unwrap_or([0., 0., 612., 792.]),
                    resources: here.resources.clone().unwrap_or_default(),
                    rotate: here.rotate,
                    user_unit,
                });
            }
        }
    }
}

#[derive(Clone, Default)]
struct Inherited {
    media_box: Option<[f64; 4]>,
    resources: Option<Dict>,
    rotate: f64,
}
struct Page {
    contents: Vec<Obj>,
    media_box: [f64; 4],
    resources: Dict,
    rotate: f64,
    user_unit: f64,
}

fn ascii85(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    let mut group = [0u8; 5];
    let mut filled = 0;
    for &b in data {
        match b {
            b'~' => break,
            b'z' if filled == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group[filled] = b - b'!';
                filled += 1;
                if filled == 5 {
                    let value = group.iter().fold(0u64, |v, d| v * 85 + u64::from(*d));
                    out.extend_from_slice(&(value as u32).to_be_bytes());
                    filled = 0;
                }
            }
            b if is_space(b) => {}
            _ => return Err("an ASCII85 stream is damaged".into()),
        }
    }
    if filled > 1 {
        // A short last group is padded with the highest digit and gives one byte fewer.
        for slot in group.iter_mut().skip(filled) {
            *slot = 84;
        }
        let value = group.iter().fold(0u64, |v, d| v * 85 + u64::from(*d));
        out.extend_from_slice(&(value as u32).to_be_bytes()[..filled - 1]);
    }
    Ok(out)
}
fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = data
        .iter()
        .take_while(|b| **b != b'>')
        .filter_map(|b| (*b as char).to_digit(16).map(|d| d as u8))
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] * 16 + pair.get(1).copied().unwrap_or(0))
        .collect()
}

struct Subpath {
    points: Vec<DVec2>,
    closed: bool,
}

struct Interpreter<'d, 'a> {
    document: &'d mut Document<'a>,
    /// Curve tolerance in page units.
    tolerance: f64,
    operators: usize,
    points: usize,
    /// Closed paths that were stroked or filled, in page units.
    closed: Vec<Vec<DVec2>>,
    open: usize,
    notes: BTreeSet<String>,
}

impl Interpreter<'_, '_> {
    fn run(
        &mut self,
        content: &[u8],
        resources: &Dict,
        mut ctm: DAffine2,
        depth: usize,
    ) -> Result<(), String> {
        let mut lexer = Lexer::new(content, 0);
        let mut stack: Vec<DAffine2> = vec![];
        let mut operands: Vec<Obj> = vec![];
        let mut path: Vec<Subpath> = vec![];
        let mut current = DVec2::ZERO;
        while let Some(token) = lexer.object(0, true) {
            let Obj::Op(op) = token else {
                if operands.len() < 64 {
                    operands.push(token);
                }
                continue;
            };
            self.operators += 1;
            if self.operators > MAX_OPERATORS {
                return Err("PDF exceeds the drawing operator budget".into());
            }
            let n: Vec<f64> = operands
                .iter()
                .filter_map(|o| match o {
                    Obj::Num(n) => Some(*n),
                    _ => None,
                })
                .collect();
            let at = |i: usize| ctm.transform_point2(DVec2::new(n[i], n[i + 1]));
            match (op.as_str(), n.len()) {
                ("q", _) => {
                    if stack.len() < 256 {
                        stack.push(ctm);
                    }
                }
                ("Q", _) => {
                    if let Some(saved) = stack.pop() {
                        ctm = saved;
                    }
                }
                ("cm", 6) => {
                    let m = DAffine2::from_mat2_translation(
                        DMat2::from_cols(DVec2::new(n[0], n[1]), DVec2::new(n[2], n[3])),
                        DVec2::new(n[4], n[5]),
                    );
                    ctm *= m;
                }
                ("m", 2) => {
                    current = at(0);
                    path.push(Subpath {
                        points: vec![current],
                        closed: false,
                    });
                }
                ("l", 2) => {
                    current = at(0);
                    if let Some(sub) = path.last_mut() {
                        sub.points.push(current);
                        self.points += 1;
                    }
                }
                ("c", 6) | ("v", 4) | ("y", 4) => {
                    let (c1, c2, end) = match op.as_str() {
                        "c" => (at(0), at(2), at(4)),
                        // The first control point is the current point.
                        "v" => (current, at(0), at(2)),
                        // The second control point is the end point.
                        _ => (at(0), at(2), at(2)),
                    };
                    if let Some(sub) = path.last_mut() {
                        let bend = (current - 2. * c1 + c2)
                            .length()
                            .max((c1 - 2. * c2 + end).length());
                        let steps =
                            ((0.75 * bend / self.tolerance).sqrt().ceil() as usize).clamp(1, 1024);
                        for i in 1..=steps {
                            let t = i as f64 / steps as f64;
                            let u = 1. - t;
                            sub.points.push(
                                current * (u * u * u)
                                    + c1 * (3. * u * u * t)
                                    + c2 * (3. * u * t * t)
                                    + end * (t * t * t),
                            );
                        }
                        self.points += steps;
                    }
                    current = end;
                }
                ("h", _) => {
                    if let Some(sub) = path.last_mut() {
                        sub.closed = true;
                        current = sub.points[0];
                    }
                }
                ("re", 4) => {
                    let (x, y, w, h) = (n[0], n[1], n[2], n[3]);
                    let corner = |x, y| ctm.transform_point2(DVec2::new(x, y));
                    path.push(Subpath {
                        points: vec![
                            corner(x, y),
                            corner(x + w, y),
                            corner(x + w, y + h),
                            corner(x, y + h),
                        ],
                        closed: true,
                    });
                    current = corner(x, y);
                    self.points += 4;
                }
                // Painted: these are the drawing. `s`, `b` and `b*` close the path first.
                ("S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*", _) => {
                    let closes = matches!(op.as_str(), "s" | "b" | "b*");
                    for mut sub in path.drain(..) {
                        if closes {
                            sub.closed = true;
                        }
                        let ends_meet = sub.points.len() > 3
                            && sub.points[0].distance(sub.points[sub.points.len() - 1])
                                <= self.tolerance;
                        if sub.closed || ends_meet {
                            self.closed.push(sub.points);
                        } else if sub.points.len() > 1 {
                            self.open += 1;
                        }
                    }
                }
                // A path ended without paint is a clip region or nothing: not drawn.
                ("n", _) => path.clear(),
                ("Do", _) => {
                    if let Some(Obj::Name(name)) = operands.last() {
                        self.form(name, resources, ctm, depth)?;
                    }
                }
                ("BI", _) => {
                    // An inline image: its bytes run to `EI` standing alone.
                    let mut from = lexer.at;
                    loop {
                        let Some(i) = find(content, b"EI", from) else {
                            lexer.at = content.len();
                            break;
                        };
                        from = i + 2;
                        let before = i == 0 || is_space(content[i - 1]);
                        let after = content.get(i + 2).is_none_or(|b| is_space(*b));
                        if before && after {
                            lexer.at = i + 2;
                            break;
                        }
                    }
                }
                _ => {}
            }
            if self.points > MAX_POINTS {
                return Err("PDF exceeds the path point budget".into());
            }
            operands.clear();
        }
        Ok(())
    }

    fn form(
        &mut self,
        name: &str,
        resources: &Dict,
        ctm: DAffine2,
        depth: usize,
    ) -> Result<(), String> {
        let document = &*self.document;
        let Some(object) = document
            .dict(resources.get("XObject").unwrap_or(&Obj::Null))
            .and_then(|x| x.get(name))
            .cloned()
        else {
            return Ok(());
        };
        let Some(dict) = document.dict(&object).cloned() else {
            return Ok(());
        };
        if document.name(&dict, "Subtype") != Some("Form") {
            return Ok(());
        }
        if depth >= MAX_FORM_DEPTH {
            self.notes
                .insert("Drawings nested more than 8 deep were not followed".into());
            return Ok(());
        }
        let matrix = match document.numbers(dict.get("Matrix").unwrap_or(&Obj::Null)) {
            Some(m) if m.len() == 6 => DAffine2::from_mat2_translation(
                DMat2::from_cols(DVec2::new(m[0], m[1]), DVec2::new(m[2], m[3])),
                DVec2::new(m[4], m[5]),
            ),
            _ => DAffine2::IDENTITY,
        };
        let inner = document
            .dict(dict.get("Resources").unwrap_or(&Obj::Null))
            .cloned()
            .unwrap_or_else(|| resources.clone());
        match self.document.decode(&object) {
            Ok(content) => self.run(&content, &inner, ctm * matrix, depth + 1),
            Err(e) => {
                self.notes
                    .insert(format!("A nested drawing was skipped: {e}"));
                Ok(())
            }
        }
    }
}

fn area(points: &[DVec2]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| points[i].perp_dot(points[(i + 1) % n]))
        .sum::<f64>()
        / 2.
}

/// Read the closed, painted paths of every page. Fails when the bytes are not a readable
/// PDF or no page holds a closed path of at least `min_size_m`; what was left out of a
/// successful read is listed in `losses`, which the caller must show.
pub fn read_pdf(bytes: &[u8], options: Options) -> Result<Drawing, String> {
    if bytes.len() > MAX_BYTES {
        return Err("PDF exceeds the 64 MiB input limit".into());
    }
    if !options.chord_error_m.is_finite()
        || options.chord_error_m <= 0.
        || options.chord_error_m > 0.01
    {
        return Err("Curve tolerance must be positive and at most 10 mm".into());
    }
    if !options.min_size_m.is_finite() || options.min_size_m < 0. {
        return Err("The smallest piece size must be zero or more".into());
    }
    if find(&bytes[..bytes.len().min(1024)], b"%PDF-", 0).is_none() {
        return Err("Not a PDF: the file does not start with %PDF-".into());
    }
    let mut document = Document::scan(bytes)?;
    let pages = document.pages();
    if pages.is_empty() {
        return Err("PDF has no pages".into());
    }
    let mut losses = vec![
        "Geometry only: no sewing, seam allowances, notches, grain, text or line styles are read"
            .into(),
        "Scale is the file's own: one PDF unit is 1/72 inch. A drawing made at another scale \
         imports at that scale"
            .into(),
        format!(
            "Curves become polygon edges with chord error at most {} m",
            options.chord_error_m
        ),
    ];
    if pages.len() > 1 {
        losses.push(
            "Each page is read on its own: a pattern tiled over several pages is not joined".into(),
        );
    }
    if pages.len() > MAX_PAGES {
        losses.push(format!(
            "Only the first {MAX_PAGES} of {} pages were read",
            pages.len()
        ));
    }
    let mut outlines: Vec<(f64, Outline)> = vec![];
    let (mut small, mut open, mut oversized, mut repeated) = (0, 0, 0, 0);
    let mut notes = BTreeSet::new();
    for (index, page) in pages.iter().take(MAX_PAGES).enumerate() {
        let unit = POINT_M * page.user_unit;
        let mut content = vec![];
        for part in &page.contents {
            match document.decode(part) {
                Ok(bytes) => {
                    content.extend_from_slice(&bytes);
                    content.push(b'\n');
                }
                Err(e) => {
                    notes.insert(format!("Page {}: {e}", index + 1));
                }
            }
        }
        let mut interpreter = Interpreter {
            document: &mut document,
            tolerance: options.chord_error_m / unit,
            operators: 0,
            points: 0,
            closed: vec![],
            open: 0,
            notes: BTreeSet::new(),
        };
        interpreter.run(&content, &page.resources, DAffine2::IDENTITY, 0)?;
        open += interpreter.open;
        notes.append(&mut interpreter.notes);
        if page.rotate.rem_euclid(360.) != 0. {
            notes.insert(format!(
                "Page {}: its {}° rotation is not applied",
                index + 1,
                page.rotate
            ));
        }
        let [x0, _, _, y1] = {
            let b = page.media_box;
            [
                b[0].min(b[2]),
                b[1].min(b[3]),
                b[0].max(b[2]),
                b[1].max(b[3]),
            ]
        };
        let mut serial = 0;
        let mut seen: Vec<(DVec2, DVec2, usize)> = vec![];
        for path in interpreter.closed {
            // Page units with y up become metres with y down, from the page's top left.
            let mut points: Vec<DVec2> = vec![];
            for p in path {
                let p = DVec2::new(p.x - x0, y1 - p.y) * unit;
                if !p.is_finite() {
                    points.clear();
                    break;
                }
                if points
                    .last()
                    .is_none_or(|last: &DVec2| last.distance(p) > 1e-7)
                {
                    points.push(p);
                }
            }
            if points.len() > 1 && points[0].distance(points[points.len() - 1]) <= 1e-7 {
                points.pop();
            }
            if points.len() < 3 {
                continue;
            }
            let (lo, hi) = points
                .iter()
                .fold((DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(*p), hi.max(*p))
                });
            let size = hi - lo;
            let signed = area(&points);
            if size.max_element() < options.min_size_m || signed.abs() < 1e-10 {
                small += 1;
                continue;
            }
            if points.len() > MAX_CONTOUR_POINTS {
                oversized += 1;
                continue;
            }
            // The same path filled and then stroked is one piece.
            if seen.iter().any(|(l, h, n)| {
                *n == points.len() && l.distance(lo) < 1e-6 && h.distance(hi) < 1e-6
            }) {
                repeated += 1;
                continue;
            }
            seen.push((lo, hi, points.len()));
            serial += 1;
            outlines.push((
                signed.abs(),
                Outline {
                    name: format!("Page {} · outline {serial}", index + 1),
                    points,
                },
            ));
        }
    }
    losses.append(&mut document.losses);
    losses.extend(notes);
    if open > 0 {
        losses.push(format!(
            "{open} open paths are not pieces and were left out"
        ));
    }
    if small > 0 {
        losses.push(format!(
            "{small} closed paths smaller than {} mm were left out",
            options.min_size_m * 1000.
        ));
    }
    if oversized > 0 {
        losses.push(format!(
            "{oversized} closed paths with more than {MAX_CONTOUR_POINTS} points were left out"
        ));
    }
    if repeated > 0 {
        losses.push(format!(
            "{repeated} paths drawn twice (filled, then stroked) are offered once"
        ));
    }
    if outlines.len() > MAX_OUTLINES {
        // Keep the largest, in the order the file draws them.
        let mut areas: Vec<f64> = outlines.iter().map(|(a, _)| *a).collect();
        areas.sort_by(|a, b| b.total_cmp(a));
        let least = areas[MAX_OUTLINES - 1];
        let before = outlines.len();
        let mut kept = 0;
        outlines.retain(|(a, _)| {
            let keep = *a >= least && kept < MAX_OUTLINES;
            kept += usize::from(keep);
            keep
        });
        losses.push(format!(
            "Only the {MAX_OUTLINES} largest of {before} closed paths are offered"
        ));
    }
    if outlines.is_empty() {
        return Err(format!(
            "PDF has no closed vector path of at least {} mm: a scanned or image-only \
             pattern cannot be imported",
            options.min_size_m * 1000.
        ));
    }
    Ok(Drawing {
        outlines: outlines.into_iter().map(|(_, o)| o).collect(),
        losses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_lexed_with_references_names_and_nesting() {
        let mut lexer = Lexer::new(
            b"<< /Type /Page /Kids [3 0 R 4 0 R] /A#20B (a(b)\\)c) /N 12 /H <AB> /Box [0 0 1.5 -2] >>",
            0,
        );
        let Some(Obj::Dict(d)) = lexer.object(0, false) else {
            panic!("not a dictionary");
        };
        assert!(matches!(&d["Type"], Obj::Name(n) if n == "Page"));
        assert!(matches!(&d["Kids"], Obj::Array(k) if matches!(k[..], [Obj::Ref(3), Obj::Ref(4)])));
        assert!(d.contains_key("A B"));
        assert!(matches!(d["N"], Obj::Num(n) if n == 12.));
        assert!(matches!(&d["Box"], Obj::Array(b) if b.len() == 4));
    }

    #[test]
    fn ascii_filters_decode() {
        // "Man " is 9jqo^ in ASCII85.
        assert_eq!(ascii85(b"9jqo^~>").unwrap(), b"Man ");
        assert_eq!(ascii85(b"9jqo^BlbD-~>").unwrap(), b"Man is d");
        assert_eq!(ascii85(b"z~>").unwrap(), [0; 4]);
        assert_eq!(ascii85(b"9jqo~>").unwrap(), b"Man");
        assert_eq!(ascii_hex(b"4d 61 6E>"), b"Man");
        assert_eq!(ascii_hex(b"4d6>"), [0x4d, 0x60]);
    }
}
