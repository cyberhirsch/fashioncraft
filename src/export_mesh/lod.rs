//! Levels of detail: a surface's triangles thinned by collapsing edges, keeping what a game
//! engine needs kept.
//!
//! A collapse moves one end of an edge onto the other, so every vertex of a level is a vertex
//! of the surface it was made from: its position, texture coordinates, UV layout and skin
//! weights are the original's, exactly, and nothing is interpolated. The order follows the
//! quadric error of Garland and Heckbert ("Surface Simplification Using Quadric Error
//! Metrics", SIGGRAPH 1997), written here from the paper: each vertex carries the sum of the
//! squared distances to the planes of its triangles, and the cheapest collapse goes first.
//!
//! What is kept:
//! - **Seams and outlines.** A vertex on a piece's outline (sewn or open) only moves along
//!   that outline, onto its neighbour there, and both sides of a welded seam move together,
//!   so a seam stays closed and stays where it was. Ends of seams, corners of a piece and
//!   points where more than two outlines meet do not move at all.
//! - **Texture coordinates.** No triangle may turn over or collapse in its piece's pattern
//!   coordinates, so every island of the UV layout keeps its outline and stays unfolded.
//! - **The surface.** No triangle's normal may turn by more than about 78°, and a collapse
//!   that would pinch the surface (leave an edge with more than two triangles) is refused.
use super::{Piece, Surface};
use glam::{DVec2, DVec3};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap, HashSet},
};

/// The sum of squared distances to a set of planes, as the ten numbers of its symmetric
/// 4 × 4 matrix.
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    /// The plane through `p` with unit normal `n`, weighted.
    fn plane(n: DVec3, p: DVec3, weight: f64) -> Self {
        let d = -n.dot(p);
        let v = [n.x, n.y, n.z, d];
        let mut q = [0.; 10];
        let mut k = 0;
        for i in 0..4 {
            for j in i..4 {
                q[k] = weight * v[i] * v[j];
                k += 1;
            }
        }
        Self(q)
    }

    fn add(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a += *b;
        }
    }

    fn error(&self, p: DVec3) -> f64 {
        let q = &self.0;
        let v = [p.x, p.y, p.z, 1.];
        let m = [
            [q[0], q[1], q[2], q[3]],
            [q[1], q[4], q[5], q[6]],
            [q[2], q[5], q[7], q[8]],
            [q[3], q[6], q[8], q[9]],
        ];
        let mut sum = 0.;
        for i in 0..4 {
            for j in 0..4 {
                sum += v[i] * m[i][j] * v[j];
            }
        }
        sum.max(0.)
    }
}

/// A collapse waiting its turn: group `from` onto group `to`, as costed when both groups had
/// these versions.
struct Candidate {
    cost: f64,
    from: usize,
    to: usize,
    versions: (u32, u32),
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate {
    /// The cheapest first out of a max-heap; ties by the groups, so the order is the same on
    /// every run.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.from.cmp(&self.from))
            .then_with(|| other.to.cmp(&self.to))
    }
}

/// A triangle of a piece, by its vertices; dead once a collapse removed it.
struct Triangle {
    piece: usize,
    v: [usize; 3],
    alive: bool,
}

struct Mesh<'a> {
    group: &'a [usize],
    /// Each group's position.
    position: Vec<DVec3>,
    /// Each vertex's pattern coordinates.
    uv: &'a [DVec2],
    triangles: Vec<Triangle>,
    /// The triangles around each group.
    around: Vec<Vec<usize>>,
    quadric: Vec<Quadric>,
    version: Vec<u32>,
    /// Groups that never move: corners, ends of seams, junctions.
    locked: Vec<bool>,
    alive: usize,
}

/// Cosine of the most a triangle's normal may turn in one collapse.
const MAX_TURN_COS: f64 = 0.2;
/// How much more the outline's shape weighs than the surface's.
const OUTLINE_WEIGHT: f64 = 10.;
/// A turn of a piece's outline sharper than this is a corner, kept.
const CORNER_DEGREES: f64 = 30.;

impl Mesh<'_> {
    fn groups_of(&self, t: usize) -> [usize; 3] {
        self.triangles[t].v.map(|v| self.group[v])
    }

    /// Whether the edge between vertices `a` and `b` of one piece is on that piece's outline:
    /// one live triangle of the piece has it.
    fn outline_edge(&self, a: usize, b: usize) -> bool {
        self.around[self.group[a]]
            .iter()
            .filter(|t| {
                let t = &self.triangles[**t];
                t.alive && t.v.contains(&a) && t.v.contains(&b)
            })
            .count()
            == 1
    }

    /// The groups joined to `g` by an edge.
    fn neighbours(&self, g: usize) -> Vec<usize> {
        let mut out: Vec<usize> = self.around[g]
            .iter()
            .filter(|t| self.triangles[**t].alive)
            .flat_map(|t| self.groups_of(*t))
            .filter(|h| *h != g)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The vertices of group `g` in use, each with its outline neighbours (vertices of its
    /// piece joined to it by an outline edge).
    fn wedges(&self, g: usize) -> Vec<(usize, Vec<usize>)> {
        let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
        let mut vertices: Vec<usize> = vec![];
        for t in &self.around[g] {
            let t = &self.triangles[*t];
            if !t.alive {
                continue;
            }
            for v in t.v {
                if self.group[v] == g {
                    vertices.push(v);
                    for u in t.v {
                        if u != v {
                            *edges.entry((v, u)).or_default() += 1;
                        }
                    }
                }
            }
        }
        vertices.sort_unstable();
        vertices.dedup();
        vertices
            .into_iter()
            .map(|v| {
                let mut outline: Vec<usize> = edges
                    .iter()
                    .filter(|((a, _), count)| *a == v && **count == 1)
                    .map(|((_, u), _)| *u)
                    .collect();
                outline.sort_unstable();
                (v, outline)
            })
            .collect()
    }

    /// What collapsing group `from` onto group `to` costs, or none when it may not be done.
    fn cost(&self, from: usize, to: usize) -> Option<f64> {
        if self.locked[from] {
            return None;
        }
        // Each vertex of `from` goes to the vertex of `to` it shares a triangle with; one on
        // its piece's outline only along that outline.
        let mut target: HashMap<usize, usize> = HashMap::new();
        for (v, outline) in self.wedges(from) {
            let onto = self.around[from].iter().find_map(|t| {
                let t = &self.triangles[*t];
                (t.alive && t.v.contains(&v))
                    .then(|| t.v.into_iter().find(|u| self.group[*u] == to))
                    .flatten()
            })?;
            if !outline.is_empty() && !outline.contains(&onto) {
                return None;
            }
            target.insert(v, onto);
        }
        // The surface stays a surface: the two groups share only the corners opposite their
        // edge.
        let opposite: HashSet<usize> = self.around[from]
            .iter()
            .filter(|t| self.triangles[**t].alive)
            .map(|t| self.groups_of(*t))
            .filter(|g| g.contains(&to))
            .flat_map(|g| g.into_iter().filter(|h| *h != from && *h != to))
            .collect();
        let near_to: HashSet<usize> = self.neighbours(to).into_iter().collect();
        if self
            .neighbours(from)
            .iter()
            .any(|h| *h != to && near_to.contains(h) && !opposite.contains(h))
        {
            return None;
        }
        // No triangle turns over, in space or in its piece's pattern.
        for t in &self.around[from] {
            let triangle = &self.triangles[*t];
            if !triangle.alive {
                continue;
            }
            let groups = self.groups_of(*t);
            if groups.contains(&to) {
                continue;
            }
            let moved = triangle
                .v
                .map(|v| if self.group[v] == from { target[&v] } else { v });
            let normal = |v: [usize; 3]| {
                let [a, b, c] = v.map(|v| self.position[self.group[v]]);
                (b - a).cross(c - a)
            };
            let (before, after) = (normal(triangle.v), normal(moved));
            if after.length_squared() < 1e-24
                || before.normalize_or_zero().dot(after.normalize_or_zero()) < MAX_TURN_COS
            {
                return None;
            }
            let area = |v: [usize; 3]| {
                let [a, b, c] = v.map(|v| self.uv[v]);
                (b - a).perp_dot(c - a)
            };
            let (before, after) = (area(triangle.v), area(moved));
            if after * before.signum() < 1e-12 {
                return None;
            }
        }
        let at = self.position[to];
        let mut q = self.quadric[from];
        q.add(&self.quadric[to]);
        // Among equally flat places, the shortest edge first.
        Some(q.error(at) + 1e-9 * at.distance_squared(self.position[from]))
    }

    fn collapse(&mut self, from: usize, to: usize) {
        let mut target: HashMap<usize, usize> = HashMap::new();
        for t in &self.around[from] {
            let t = &self.triangles[*t];
            if !t.alive {
                continue;
            }
            for v in t.v {
                if self.group[v] == from
                    && let Some(u) = t.v.into_iter().find(|u| self.group[*u] == to)
                {
                    target.insert(v, u);
                }
            }
        }
        let moved = std::mem::take(&mut self.around[from]);
        for t in moved {
            if !self.triangles[t].alive {
                continue;
            }
            if self.groups_of(t).contains(&to) {
                self.triangles[t].alive = false;
                self.alive -= 1;
                continue;
            }
            for v in &mut self.triangles[t].v {
                if self.group[*v] == from {
                    *v = target[v];
                }
            }
            self.around[to].push(t);
        }
        let q = self.quadric[from];
        self.quadric[to].add(&q);
        self.version[from] += 1;
    }
}

/// `surface` with its triangles thinned to about `ratio` of what it has (quads count as
/// two), as far as what must be kept allows. `x` are its vertices' positions and `uv` their
/// pattern coordinates, both as [`Surface::positions`] and [`Surface::sample`] give them. The
/// result has the same vertices: its pieces use fewer of them.
pub fn decimate(surface: &Surface, x: &[DVec3], uv: &[DVec2], ratio: f64) -> Surface {
    let group = &surface.group;
    let groups = group.iter().copied().max().map_or(0, |g| g + 1);
    let mut position = vec![DVec3::ZERO; groups];
    for (v, g) in group.iter().enumerate() {
        position[*g] = x[v];
    }
    let mut triangles = vec![];
    let mut around = vec![vec![]; groups];
    for (k, piece) in surface.pieces.iter().enumerate() {
        for v in piece.triangles() {
            let g = v.map(|v| group[v]);
            if g[0] == g[1] || g[1] == g[2] || g[2] == g[0] {
                continue;
            }
            for g in g {
                around[g].push(triangles.len());
            }
            triangles.push(Triangle {
                piece: k,
                v,
                alive: true,
            });
        }
    }
    let alive = triangles.len();
    let mut mesh = Mesh {
        group,
        position,
        uv,
        triangles,
        around,
        quadric: vec![Quadric::default(); groups],
        version: vec![0; groups],
        locked: vec![false; groups],
        alive,
    };
    // Each triangle's plane, by its area; each outline edge's wall, standing on the edge
    // square to its triangle, so the outline keeps its shape.
    for t in 0..mesh.triangles.len() {
        let v = mesh.triangles[t].v;
        let [a, b, c] = v.map(|v| mesh.position[group[v]]);
        let normal = (b - a).cross(c - a);
        let area = normal.length() / 2.;
        let unit = normal.normalize_or_zero();
        let plane = Quadric::plane(unit, a, area);
        for g in v.map(|v| group[v]) {
            mesh.quadric[g].add(&plane);
        }
        for i in 0..3 {
            let (p, q) = (v[i], v[(i + 1) % 3]);
            if mesh.outline_edge(p, q) {
                let (pp, pq) = (mesh.position[group[p]], mesh.position[group[q]]);
                let edge = pq - pp;
                let wall = edge.cross(unit).normalize_or_zero();
                let weight = OUTLINE_WEIGHT * edge.length_squared();
                let plane = Quadric::plane(wall, pp, weight);
                mesh.quadric[group[p]].add(&plane);
                mesh.quadric[group[q]].add(&plane);
            }
        }
    }
    // What never moves: a group whose outlines do not simply pass through it (an end of a
    // seam, a junction), and a corner of a piece's outline in the pattern.
    for g in 0..groups {
        let wedges = mesh.wedges(g);
        let mut along: Vec<usize> = wedges
            .iter()
            .flat_map(|(_, outline)| outline.iter().map(|u| group[*u]))
            .collect();
        along.sort_unstable();
        along.dedup();
        let on_outline = wedges.iter().filter(|(_, o)| !o.is_empty()).count();
        let passes_through = wedges.iter().all(|(_, o)| o.is_empty() || o.len() == 2);
        if on_outline > 0 && (!passes_through || along.len() != 2) {
            mesh.locked[g] = true;
        }
        for (v, outline) in &wedges {
            if let [a, b] = outline[..] {
                let (u, w) = (uv[*v] - uv[a], uv[b] - uv[*v]);
                if u.angle_to(w).abs() > CORNER_DEGREES.to_radians() {
                    mesh.locked[g] = true;
                }
            }
        }
    }
    let target = ((alive as f64 * ratio.clamp(0., 1.)).ceil() as usize).max(1);
    let mut heap = BinaryHeap::new();
    let push = |mesh: &Mesh, heap: &mut BinaryHeap<Candidate>, from: usize, to: usize| {
        if let Some(cost) = mesh.cost(from, to) {
            heap.push(Candidate {
                cost,
                from,
                to,
                versions: (mesh.version[from], mesh.version[to]),
            });
        }
    };
    for g in 0..groups {
        for h in mesh.neighbours(g) {
            push(&mesh, &mut heap, g, h);
        }
    }
    while mesh.alive > target {
        let Some(candidate) = heap.pop() else {
            break;
        };
        let (from, to) = (candidate.from, candidate.to);
        if candidate.versions != (mesh.version[from], mesh.version[to]) {
            continue;
        }
        // Costed against the mesh as it was then: cost it again against what it is now, and
        // let it wait its turn when it has grown dearer.
        let Some(cost) = mesh.cost(from, to) else {
            continue;
        };
        if cost > candidate.cost * 1.0001 + 1e-18 {
            heap.push(Candidate { cost, ..candidate });
            continue;
        }
        mesh.collapse(from, to);
        // The kept group's error and surroundings changed: cost again what ends or starts
        // at it. Collapses elsewhere keep their cost and are checked again in their turn.
        mesh.version[to] += 1;
        for h in mesh.neighbours(to) {
            push(&mesh, &mut heap, to, h);
            push(&mesh, &mut heap, h, to);
        }
    }
    let mut pieces = vec![Piece::default(); surface.pieces.len()];
    for t in mesh.triangles.iter().filter(|t| t.alive) {
        pieces[t.piece].faces.push(t.v.to_vec());
    }
    for piece in &mut pieces {
        let mut used: Vec<usize> = piece.faces.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        piece.vertices = used;
    }
    Surface {
        points: surface.points.clone(),
        group: surface.group.clone(),
        pieces,
    }
}
