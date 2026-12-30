//! Walls with a thickness (#358): centrelines and how thick each is, made
//! into the faces a plan draws — one wall where walls meet, the openings in
//! them cut — and the doors and windows in those openings.
//!
//! A wall is one object, its faces derived from its centreline and its
//! thickness: a revision that thickens a partition replaces it, and never
//! leaves the old line between two new faces, as the house's plan did.
//!
//! - **Joints.** Each wall is first a member as wide as it is thick
//!   ([`crate::members`]): mitred where walls end together, butted where
//!   one ends on another's side, through where collinear walls of one
//!   thickness meet. The faces are then the outline of all of them
//!   together: where a partition meets a wall there is no line across the
//!   joint, as a plan shows walls of one construction.
//! - **Openings.** An opening is a stretch of a wall's centreline: the
//!   faces are cut across it, its jambs closing the wall at each end. It is
//!   cut out of that wall from face to face: a lining or a pier beside the
//!   wall is whole, and another wall is cut only where it is in it. A
//!   window's glass runs along it; a door's leaf stands open into the side
//!   it swings to, hinged at the end asked, its swing drawn to the other
//!   jamb ([`crate::opening`]).
//!
//! What is drawn are segments and arcs, in the walls' own units.

use std::collections::HashMap;

use cad_core::tolerance::LinearTolerance;
use cad_core::{Aabb, Point2, Vec2};

use crate::Segment;
use crate::members::{self, Member, MembersError};
use crate::opening::Opening as Cut;

/// A wall: its centreline and how thick it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub from: Point2,
    pub to: Point2,
    pub thickness: f64,
}

/// What fills an opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Door,
    Window,
    /// A gap with nothing in it: a passage, an arch.
    Opening,
}

/// An opening in a wall: `at` along its centreline from its `from` to the
/// opening's middle, `width` wide. A door swings to the `left` of the wall
/// looking from `from` to `to`, or to its right, hinged at the opening's
/// end nearer the wall's `from` when `hinge_at_start`, else at the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    pub wall: usize,
    pub at: f64,
    pub width: f64,
    pub kind: Kind,
    pub left: bool,
    pub hinge_at_start: bool,
}

/// An arc: its centre, radius, and the angles it runs between,
/// counter-clockwise, radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    pub center: Point2,
    pub radius: f64,
    pub start: f64,
    pub end: f64,
}

/// What walls are drawn as.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walled {
    /// The faces and the jambs: where wall meets no wall.
    pub faces: Vec<Segment>,
    /// The doors' leaves, each a thin rectangle's four sides.
    pub leaves: Vec<Segment>,
    /// The doors' swings.
    pub swings: Vec<Swing>,
    /// The windows' glass.
    pub glass: Vec<Segment>,
}

/// Why walls cannot be drawn, each by the index of what is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallsError {
    /// A wall with no length.
    NoLength(usize),
    /// A wall whose thickness is not a size.
    BadThickness(usize),
    /// An opening that names no wall.
    NoWall(usize),
    /// An opening not wholly on its wall, or of no width.
    OffTheWall(usize),
    /// An opening overlapping another on its wall.
    Overlap(usize),
}

/// How far either side of an edge is looked at to tell whether it is a
/// face: this many tolerances off it — far enough to be on one side, near
/// enough that no other edge lies between.
const PROBE: f64 = 1000.0;

/// How far out of a wall another may be and still lie in it, in the wall's
/// thicknesses: what rounding their coordinates does to two on one line.
const ROUNDING: f64 = 0.01;

/// Whether `q` is inside the closed `ring`, by the crossings of a ray.
fn inside(ring: &[Point2], q: Point2) -> bool {
    let mut odd = false;
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if (a.y > q.y) != (b.y > q.y) {
            let x = a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > q.x {
                odd = !odd;
            }
        }
    }
    odd
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Where, along `s` from 0 to 1, the segments of `all` cut or touch it, or
/// end having run along it within `reach`: as far as it is looked at to
/// either side, for a wall seen there is beside it only as far as it goes.
fn cuts(s: Segment, all: &[Segment], tolerance: f64, reach: f64) -> Vec<f64> {
    let d = s.end - s.start;
    let length = d.length();
    let mut at = vec![0.0, 1.0];
    for o in all {
        let e = o.end - o.start;
        let denominator = cross(d, e);
        let off = |q: Point2| cross(d, q - s.start).abs() / length;
        if off(o.start) <= reach && off(o.end) <= reach {
            // Along this one: its ends, where they are on it.
            for q in [o.start, o.end] {
                let t = (q - s.start).dot(d) / (length * length);
                if (0.0..=1.0).contains(&t) {
                    at.push(t);
                }
            }
        } else if denominator.abs() > tolerance * length.max(e.length()) {
            // Crossing lines: where they meet, if on both.
            let w = o.start - s.start;
            let t = cross(w, e) / denominator;
            let u = cross(w, d) / denominator;
            let slack = tolerance / length;
            if (-slack..=1.0 + slack).contains(&t) && (-slack..=1.0 + slack).contains(&u) {
                at.push(t.clamp(0.0, 1.0));
            }
        }
    }
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() * length <= tolerance);
    at
}

/// A closed ring, and the box round it: most points asked about are
/// outside the box of most rings.
struct Boxed<'a> {
    ring: &'a [Point2],
    bounds: Aabb,
}

impl<'a> Boxed<'a> {
    fn new(ring: &'a [Point2]) -> Self {
        let first = Aabb::from_points(ring[0], ring[0]);
        let bounds = ring
            .iter()
            .fold(first, |b, p| b.union(&Aabb::from_points(*p, *p)));
        Self { ring, bounds }
    }
    fn contains(&self, q: Point2) -> bool {
        self.bounds.contains_point(q) && inside(self.ring, q)
    }
}

/// The pieces of the rings' edges where one side is in a ring of `solid`
/// and in none of `cut_out` and the other is not, each once.
fn boundary(solid: &[Boxed], cut_out: &[Boxed], tolerance: f64) -> Pieces {
    let probe = tolerance * PROBE;
    let edges: Vec<(Segment, Aabb)> = solid
        .iter()
        .chain(cut_out)
        .flat_map(|b| {
            let r = b.ring;
            (0..r.len()).map(|i| Segment::new(r[i], r[(i + 1) % r.len()]))
        })
        .map(|s| (s, Aabb::from_points(s.start, s.end)))
        .collect();
    let mut out = Pieces::new(tolerance);
    for (s, bounds) in &edges {
        let d = s.end - s.start;
        let length = d.length();
        if length <= tolerance {
            continue;
        }
        // Only what is near the edge cuts it, or is on either side of it.
        let near = bounds.expanded(2.0 * probe);
        let others: Vec<Segment> = edges
            .iter()
            .filter(|(_, other)| near.intersects(other))
            .map(|(o, _)| *o)
            .collect();
        let near = bounds.expanded(2.0 * probe);
        let beside = |rings: &'_ [Boxed]| -> Vec<usize> {
            (0..rings.len())
                .filter(|&i| near.intersects(&rings[i].bounds))
                .collect()
        };
        let (walls, gaps) = (beside(solid), beside(cut_out));
        let filled = |q: Point2| {
            walls.iter().any(|&i| solid[i].contains(q))
                && !gaps.iter().any(|&i| cut_out[i].contains(q))
        };
        let n = Vec2::new(-d.y / length, d.x / length);
        for pair in cuts(*s, &others, tolerance, probe).windows(2) {
            let a = s.start + d * pair[0];
            let b = s.start + d * pair[1];
            if (b - a).length() <= tolerance {
                continue;
            }
            let m = a + (b - a) * 0.5;
            if filled(m + n * probe) != filled(m - n * probe) && !out.has(a, b) {
                out.push(Segment::new(a, b));
            }
        }
    }
    out
}

/// Pieces of faces, each longer than the tolerance, found by where their
/// ends are: a grid of cells as wide as the tolerance, so that what ends
/// at a point is looked up and not looked for among them all (#614).
struct Pieces {
    tolerance: f64,
    /// `None` where a piece was joined to another.
    all: Vec<Option<Segment>>,
    /// The pieces with an end in each cell, and whether it is their `end`.
    cells: HashMap<(i64, i64), Vec<(usize, bool)>>,
}

impl Pieces {
    fn new(tolerance: f64) -> Self {
        Self {
            tolerance,
            all: Vec::new(),
            cells: HashMap::new(),
        }
    }

    fn cell(&self, p: Point2) -> (i64, i64) {
        (
            (p.x / self.tolerance).floor() as i64,
            (p.y / self.tolerance).floor() as i64,
        )
    }

    fn push(&mut self, s: Segment) {
        let i = self.all.len();
        self.all.push(Some(s));
        for (p, end) in [(s.start, false), (s.end, true)] {
            self.cells.entry(self.cell(p)).or_default().push((i, end));
        }
    }

    /// The pieces' ends within the tolerance of `p`: which piece, and the
    /// piece from that end to its other.
    fn ending_at(&self, p: Point2) -> impl Iterator<Item = (usize, Segment)> + '_ {
        let (x, y) = self.cell(p);
        (-1..=1)
            .flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .filter_map(move |&(i, end)| {
                let s = self.all[i]?;
                let from = if end { Segment::new(s.end, s.start) } else { s };
                ((from.start - p).length() <= self.tolerance).then_some((i, from))
            })
    }

    /// Whether there is a piece from `a` to `b`, either way round.
    fn has(&self, a: Point2, b: Point2) -> bool {
        self.ending_at(a)
            .any(|(_, s)| (s.end - b).length() <= self.tolerance)
    }

    /// The piece that continues piece `i`, which is `s`, past its end, and
    /// how far it goes: in a line with it, and nothing else ending there.
    fn next(&self, i: usize, s: Segment) -> Option<(usize, Point2)> {
        let mut found = None;
        for (j, o) in self.ending_at(s.end).filter(|(j, _)| *j != i) {
            if found.is_some_and(|(k, _)| k != j) {
                return None;
            }
            let (u, v) = (s.end - s.start, o.end - s.end);
            let lined =
                cross(u, v).abs() <= self.tolerance * u.length().max(v.length()) && u.dot(v) > 0.0;
            if lined || found.is_none() {
                found = Some((j, lined.then_some(o.end)));
            }
        }
        found.and_then(|(j, far)| Some((j, far?)))
    }

    /// The pieces, those that continue each other in a line joined: one
    /// segment for a face, not one per piece the other edges cut it into.
    fn joined(mut self) -> Vec<Segment> {
        for i in 0..self.all.len() {
            while let Some(s) = self.all[i] {
                let back = Segment::new(s.end, s.start);
                let (forth, back) = (self.next(i, s), self.next(i, back));
                // The earlier piece first.
                let (j, joined) = match (forth, back) {
                    (Some((j, far)), back) if back.is_none_or(|(k, _)| j <= k) => {
                        (j, Segment::new(s.start, far))
                    }
                    (_, Some((k, far))) => (k, Segment::new(s.end, far)),
                    _ => break,
                };
                self.all[j] = None;
                self.all[i] = Some(joined);
                for (p, end) in [(joined.start, false), (joined.end, true)] {
                    let cell = self.cells.entry(self.cell(p)).or_default();
                    cell.retain(|(k, _)| *k != i);
                    cell.push((i, end));
                }
            }
        }
        self.all.into_iter().flatten().collect()
    }
}

/// Where `wall` starts on the line of `centre`, which it is drawn along,
/// and its direction there, from its `from` to its `to`.
fn along(centre: Segment, wall: &Wall) -> (Point2, Vec2) {
    let d = centre.end - centre.start;
    let u = d * (1.0 / d.length());
    let from = centre.start + u * (wall.from - centre.start).dot(u);
    let forth = (wall.to - wall.from).dot(u) >= 0.0;
    (from, if forth { u } else { -u })
}

/// The walls drawn, their openings cut and filled.
pub fn walls(walls: &[Wall], openings: &[Opening]) -> Result<Walled, WallsError> {
    let points: Vec<Point2> = walls.iter().flat_map(|w| [w.from, w.to]).collect();
    let tolerance = LinearTolerance::DEFAULT.around(&points);
    let members: Vec<Member> = walls
        .iter()
        .map(|w| Member {
            centre: Segment::new(w.from, w.to),
            width: w.thickness,
        })
        .collect();
    let rings = members::outlines(&members, tolerance).map_err(|error| match error {
        MembersError::NoLength(i) => WallsError::NoLength(i),
        MembersError::BadWidth(i) => WallsError::BadThickness(i),
    })?;
    // Each opening: its wall's frame, its stretch, the box cut out of it.
    let mut cut_out: Vec<[Point2; 4]> = Vec::new();
    let mut taken: Vec<(usize, f64, f64)> = Vec::new();
    let mut out = Walled::default();
    for (k, opening) in openings.iter().enumerate() {
        let wall = walls.get(opening.wall).ok_or(WallsError::NoWall(k))?;
        let length = wall.from.distance_to(wall.to);
        // Laid out on the wall as it is drawn: one of collinear pieces is
        // drawn along the line of them all, which its own is only near.
        let drawn = rings
            .iter()
            .find(|o| o.sources.contains(&opening.wall))
            .map_or(members[opening.wall], |o| o.member);
        let (from, u) = along(drawn.centre, wall);
        let v = Vec2::new(-u.y, u.x);
        let (s0, s1) = (
            opening.at - opening.width / 2.0,
            opening.at + opening.width / 2.0,
        );
        if !(opening.width > tolerance.value()
            && s0 >= -tolerance.value()
            && s1 <= length + tolerance.value())
        {
            return Err(WallsError::OffTheWall(k));
        }
        if taken.iter().any(|(w, a, b)| {
            *w == opening.wall && s0 < *b - tolerance.value() && *a < s1 - tolerance.value()
        }) {
            return Err(WallsError::Overlap(k));
        }
        taken.push((opening.wall, s0, s1));
        let at = |s: f64, across: f64| from + u * s + v * across;
        let t = drawn.width;
        // From face to face and no further: a wall beside this one is not
        // cut, and one that meets it only where it is in it (#621).
        let mut depth = [[t / 2.0; 2]; 2];
        // But a wall there that lies along this one, its centreline in it
        // and its faces out of it by no more than a rounding, is cut to its
        // own faces: what was left of it would close the opening.
        for o in rings.iter().map(|o| o.member) {
            let (start, along) = along(o.centre, wall);
            let across = |s: f64| (at(s, 0.0) - start).dot(Vec2::new(-along.y, along.x));
            let off = [across(s0), across(s1)];
            let its = [-1.0, 1.0].map(|side| off.map(|off| o.width / 2.0 - side * off));
            let ends = [o.centre.start, o.centre.end].map(|q| (q - from).dot(u));
            let there = ends[0].min(ends[1]) < s1 && ends[0].max(ends[1]) > s0;
            if there
                && off.iter().all(|off| off.abs() <= t / 2.0)
                && its.iter().flatten().all(|d| *d <= t * (0.5 + ROUNDING))
            {
                for (depth, its) in depth.iter_mut().flatten().zip(its.iter().flatten()) {
                    *depth = depth.max(*its);
                }
            }
        }
        let [[a, b], [d, c]] = depth;
        cut_out.push([at(s0, -a), at(s1, -b), at(s1, c), at(s0, d)]);
        // What fills it, from the wall's two faces.
        let first = Segment::new(at(0.0, -t / 2.0), at(length, -t / 2.0));
        let second = Segment::new(at(0.0, t / 2.0), at(length, t / 2.0));
        let cut = Cut::new(first, second, at(opening.at, 0.0), opening.width, tolerance)
            .map_err(|_| WallsError::OffTheWall(k))?;
        match opening.kind {
            Kind::Window => {
                out.glass
                    .extend(cut.glass().iter().map(|(a, b)| Segment::new(*a, *b)));
            }
            Kind::Door => {
                let side = if opening.left { 1.0 } else { -1.0 };
                let end = if opening.hinge_at_start { s0 } else { s1 };
                let into = at(end, side * opening.width);
                let leaf = cut.leaf(into, t / 4.0);
                let ring = leaf.outline;
                for i in 0..4 {
                    out.leaves.push(Segment::new(ring[i], ring[(i + 1) % 4]));
                }
                out.swings.push(Swing {
                    center: leaf.hinge,
                    radius: leaf.radius,
                    start: leaf.swing.0,
                    end: leaf.swing.1,
                });
            }
            Kind::Opening => {}
        }
    }
    let solid: Vec<Boxed> = rings.iter().map(|o| Boxed::new(&o.ring)).collect();
    let gaps: Vec<Boxed> = cut_out.iter().map(|b| Boxed::new(b)).collect();
    out.faces = boundary(&solid, &gaps, tolerance.value()).joined();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }

    fn wall(a: (f64, f64), b: (f64, f64), t: f64) -> Wall {
        Wall {
            from: p(a.0, a.1),
            to: p(b.0, b.1),
            thickness: t,
        }
    }

    fn on(s: &Segment, y: f64) -> bool {
        (s.start.y - y).abs() < 1e-6 && (s.end.y - y).abs() < 1e-6
    }

    fn total(faces: &[Segment]) -> f64 {
        faces.iter().map(Segment::length).sum()
    }

    /// A box of four 200 mm walls: its outside and inside faces, one
    /// segment each, nothing across the corners.
    #[test]
    fn a_closed_box_of_walls_is_two_rings_of_faces() {
        let box_ = [
            wall((0.0, 0.0), (7000.0, 0.0), 200.0),
            wall((7000.0, 0.0), (7000.0, 15000.0), 200.0),
            wall((7000.0, 15000.0), (0.0, 15000.0), 200.0),
            wall((0.0, 15000.0), (0.0, 0.0), 200.0),
        ];
        let w = walls(&box_, &[]).unwrap();
        assert_eq!(w.faces.len(), 8, "{:?}", w.faces);
        // Outside 7200 × 15200, inside 6800 × 14800.
        let perimeter = 2.0 * (7200.0 + 15200.0) + 2.0 * (6800.0 + 14800.0);
        assert!(
            (total(&w.faces) - perimeter).abs() < 1e-6,
            "{}",
            total(&w.faces)
        );
    }

    /// A 150 mm partition meeting a 200 mm wall (#358): its two faces run
    /// to the wall's inner face, which is broken there, and no line crosses
    /// the joint — never the three lines of a centreline left between faces.
    #[test]
    fn a_partition_meets_a_wall_with_no_line_across_the_joint() {
        let w = walls(
            &[
                wall((0.0, 0.0), (7000.0, 0.0), 200.0),
                wall((3000.0, 0.0), (3000.0, 4000.0), 150.0),
            ],
            &[],
        )
        .unwrap();
        // The wall's inner face, y = 100, is broken by the partition's 150.
        let inner: Vec<&Segment> = w.faces.iter().filter(|s| on(s, 100.0)).collect();
        assert_eq!(inner.len(), 2, "{inner:?}");
        assert!((inner.iter().map(|s| s.length()).sum::<f64>() - (7000.0 - 150.0)).abs() < 1e-6);
        // The partition's faces at x = 2925 and 3075, from the wall's face.
        let faces: Vec<&Segment> = w
            .faces
            .iter()
            .filter(|s| (s.start.x - s.end.x).abs() < 1e-9 && (2900.0..3100.0).contains(&s.start.x))
            .collect();
        assert_eq!(faces.len(), 2, "{faces:?}");
        for f in faces {
            assert!((f.start.y.min(f.end.y) - 100.0).abs() < 1e-6, "{f:?}");
        }
        // Nothing along the partition's centreline.
        assert!(
            !w.faces
                .iter()
                .any(|s| (s.start.x - 3000.0).abs() < 1e-6 && (s.end.x - 3000.0).abs() < 1e-6)
        );
    }

    /// Two walls that overlap along one line, the second a hair off it by
    /// rounding: each is drawn in its own outline. One was cut at the
    /// other's face ten thousand kilometres away, a cell of the grid that
    /// does not exist.
    #[test]
    fn walls_that_overlap_along_a_line_are_drawn_where_they_are() {
        let drawn = |a: Wall, b: Wall, case: &str| {
            for pair in [[a, b], [b, a]] {
                let w = walls(&pair, &[]).unwrap();
                // A square end's corner is half a diagonal from the end.
                let reach = 100.0 * std::f64::consts::SQRT_2;
                for q in w.faces.iter().flat_map(|s| [s.start, s.end]) {
                    let near = pair.iter().any(|w| {
                        Segment::new(w.from, w.to).closest_point(q).distance_to(q) < reach
                    });
                    assert!(near, "{case}: {q:?}");
                }
                // The far end of each wall that is outside the other is
                // closed: a face through it.
                for end in [a.from, b.to] {
                    let closed = w
                        .faces
                        .iter()
                        .any(|s| s.closest_point(end).distance_to(end) < 1e-6);
                    assert!(closed, "{case}: {end:?} in {:?}", w.faces);
                }
            }
        };
        drawn(
            wall((0.0, 0.0), (3912.5904, 831.6468), 200.0),
            wall((978.1476, 207.9117), (5868.8856, 1247.4701), 200.0),
            "as reported",
        );
        for (angle, places) in (0..360)
            .step_by(7)
            .flat_map(|a| (3..=12).map(move |d| (a, d)))
        {
            let unit = 10f64.powi(-places);
            let round = |v: f64| (v / unit).round() * unit;
            let (sin, cos) = f64::from(angle).to_radians().sin_cos();
            let (x, y) = (round(1000.0 * cos), round(1000.0 * sin));
            // The far end, one unit in the last place off the line.
            let (dx, dy) = (round(-sin * unit), round(cos * unit));
            for sign in [1.0, -1.0] {
                drawn(
                    wall((0.0, 0.0), (4.0 * x, 4.0 * y), 200.0),
                    wall((x, y), (6.0 * x + sign * dx, 6.0 * y + sign * dy), 200.0),
                    &format!("{angle}\u{b0}, {places} places, {sign}"),
                );
            }
        }
    }

    /// A door in a wall: both faces cut, a jamb at each end, the leaf
    /// standing into the side asked and its swing; a window's glass.
    #[test]
    fn openings_are_cut_with_jambs_and_filled() {
        let w = walls(
            &[wall((0.0, 0.0), (5000.0, 0.0), 200.0)],
            &[
                Opening {
                    wall: 0,
                    at: 1000.0,
                    width: 900.0,
                    kind: Kind::Door,
                    left: true,
                    hinge_at_start: true,
                },
                Opening {
                    wall: 0,
                    at: 3500.0,
                    width: 1500.0,
                    kind: Kind::Window,
                    left: true,
                    hinge_at_start: true,
                },
            ],
        )
        .unwrap();
        // Each face in three stretches: before, between, after.
        for y in [-100.0, 100.0] {
            let face: f64 = w
                .faces
                .iter()
                .filter(|s| on(s, y))
                .map(Segment::length)
                .sum();
            assert!(
                (face - (5000.0 - 900.0 - 1500.0)).abs() < 1e-6,
                "{y}: {face}"
            );
        }
        // Four jambs across the wall, and the two ends.
        let across = w
            .faces
            .iter()
            .filter(|s| (s.start.x - s.end.x).abs() < 1e-9)
            .count();
        assert_eq!(across, 6);
        // The door's leaf stands up, into +y, from its hinge at x = 550.
        assert_eq!(w.leaves.len(), 4);
        assert_eq!(w.swings.len(), 1);
        assert!((w.swings[0].radius - 900.0).abs() < 1e-6);
        assert!((w.swings[0].center.x - 550.0).abs() < 1e-6 && w.swings[0].center.y > 0.0);
        assert!(w.leaves.iter().all(|s| s.start.y >= 100.0 - 1e-6));
        assert_eq!(w.glass.len(), 2);
    }

    /// #621: an opening is in its own wall. What stands beside the wall is
    /// drawn as it is alone, and what is in it is cut at its face; at any
    /// angle, near the origin and far from it.
    #[test]
    fn an_opening_cuts_no_wall_but_its_own() {
        // The wall is 300 thick, its faces 150 either side, its opening
        // from 1550 to 2450. Each other wall, and the stretches of it that
        // are out of the wall, each drawn whole.
        type Line = ((f64, f64), (f64, f64));
        let beside: [(Line, f64, Vec<Line>); 10] = [
            // A lining 20 clear of the wall, on either side.
            (
                ((0.0, 200.0), (4000.0, 200.0)),
                60.0,
                vec![((0.0, 200.0), (4000.0, 200.0))],
            ),
            (
                ((4000.0, -200.0), (0.0, -200.0)),
                60.0,
                vec![((4000.0, -200.0), (0.0, -200.0))],
            ),
            // One hardly thicker than a line, 1 clear of the wall.
            (
                ((0.0, 151.5), (4000.0, 151.5)),
                1.0,
                vec![((0.0, 151.5), (4000.0, 151.5))],
            ),
            (
                ((4000.0, -152.0), (0.0, -152.0)),
                2.0,
                vec![((4000.0, -152.0), (0.0, -152.0))],
            ),
            // One that ends near the opening, one that ends on the wall's
            // face, and one that ends on its centreline.
            (
                ((2000.0, 160.0), (2000.0, 3000.0)),
                100.0,
                vec![((2000.0, 160.0), (2000.0, 3000.0))],
            ),
            (
                ((2000.0, 150.0), (2000.0, 3000.0)),
                100.0,
                vec![((2000.0, 150.0), (2000.0, 3000.0))],
            ),
            (
                ((2000.0, 0.0), (2000.0, 3000.0)),
                100.0,
                vec![((2000.0, 150.0), (2000.0, 3000.0))],
            ),
            // One that runs through the opening.
            (
                ((2000.0, -2000.0), (2000.0, 3000.0)),
                100.0,
                vec![
                    ((2000.0, -2000.0), (2000.0, -150.0)),
                    ((2000.0, 150.0), (2000.0, 3000.0)),
                ],
            ),
            // A pier near the jamb, and one further along.
            (
                ((1500.0, 180.0), (1700.0, 180.0)),
                40.0,
                vec![((1500.0, 180.0), (1700.0, 180.0))],
            ),
            (
                ((3000.0, 220.0), (3400.0, 220.0)),
                60.0,
                vec![((3000.0, 220.0), (3400.0, 220.0))],
            ),
        ];
        for degrees in (0..360).step_by(7).map(f64::from) {
            for far in [0.0, 1.0e6] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let at = |(x, y): (f64, f64)| p(x * cos - y * sin + far, x * sin + y * cos - far);
                let turned = |(a, b): Line, thickness: f64| Wall {
                    from: at(a),
                    to: at(b),
                    thickness,
                };
                let its = turned(((0.0, 0.0), (4000.0, 0.0)), 300.0);
                let opening = Opening {
                    wall: 0,
                    at: 2000.0,
                    width: 900.0,
                    kind: Kind::Opening,
                    left: true,
                    hinge_at_start: true,
                };
                let alone = walls(&[its], &[opening]).unwrap().faces;
                for (other, thickness, out_of_it) in &beside {
                    let both = walls(&[its, turned(*other, *thickness)], &[opening]).unwrap();
                    let mut left = both.faces;
                    let whole = out_of_it
                        .iter()
                        .flat_map(|l| walls(&[turned(*l, *thickness)], &[]).unwrap().faces);
                    for face in alone.iter().copied().chain(whole) {
                        let near = |a: Point2, b: Point2| a.distance_to(b) < 1e-3;
                        let k = left.iter().position(|s| {
                            near(s.start, face.start) && near(s.end, face.end)
                                || near(s.start, face.end) && near(s.end, face.start)
                        });
                        let k = k.unwrap_or_else(|| {
                            panic!("{other:?} at {degrees} from {far}: no {face:?} in {left:?}")
                        });
                        left.swap_remove(k);
                    }
                    assert!(left.is_empty(), "{other:?} at {degrees}, more: {left:?}");
                }
            }
        }
    }

    /// #621: a lining on the wall's face, however thin, is not cut with it:
    /// it closes the opening on its side, and its far face is whole.
    #[test]
    fn a_lining_on_the_face_is_whole_at_the_opening() {
        let opening = Opening {
            wall: 0,
            at: 2000.0,
            width: 900.0,
            kind: Kind::Opening,
            left: true,
            hinge_at_start: true,
        };
        for thickness in [0.5, 1.0, 2.0, 3.0, 4.0, 60.0] {
            for side in [-1.0, 1.0] {
                for degrees in (0..360).map(f64::from) {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let turned = |y: f64, t: f64| {
                        let at = |x: f64| (x * cos - y * sin, x * sin + y * cos);
                        wall(at(0.0), at(4000.0), t)
                    };
                    let lining = turned(side * (150.0 + thickness / 2.0), thickness);
                    let faces = walls(&[turned(0.0, 300.0), lining], &[opening])
                        .unwrap()
                        .faces;
                    // The two together are one ring; the opening takes 900
                    // of the far face, and shows two jambs and the lining.
                    let ring = 2.0 * (4000.0 + 300.0 + thickness);
                    let expected = ring - 900.0 + 2.0 * 300.0 + 900.0;
                    let length = total(&faces);
                    assert!(
                        (length - expected).abs() < 1e-3,
                        "{thickness} on {side} at {degrees}: {length}, not {expected}"
                    );
                }
            }
        }
    }

    /// #621: a wall given in collinear pieces is one wall, whose faces are
    /// not quite where a piece's own are when the coordinates are rounded;
    /// the opening is cut in the wall as drawn, whichever piece it is in
    /// and whichever way each piece runs.
    #[test]
    fn an_opening_in_a_wall_of_rounded_pieces_is_cut_from_face_to_face() {
        for decimals in [3, 6, 7, 8, 9, 12] {
            let to = 10.0_f64.powi(decimals);
            for degrees in (0..360).map(f64::from) {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let at = |s: f64| ((s * cos * to).round() / to, (s * sin * to).round() / to);
                for turned in 0..4 {
                    let piece = |a: f64, b: f64, back: bool| {
                        let (a, b) = if back { (b, a) } else { (a, b) };
                        wall(at(a), at(b), 200.0)
                    };
                    let pieces = [
                        piece(0.0, 2000.0, turned & 1 != 0),
                        piece(2000.0, 6000.0, turned & 2 != 0),
                    ];
                    for (own, middle) in [(0, 1000.0), (1, 1000.0), (1, 2000.0)] {
                        let opening = Opening {
                            wall: own,
                            at: middle,
                            width: 900.0,
                            kind: Kind::Opening,
                            left: true,
                            hinge_at_start: true,
                        };
                        let faces = walls(&pieces, &[opening]).unwrap().faces;
                        let (count, length) = (faces.len(), total(&faces));
                        let what = format!("{decimals} decimals, {degrees}, {turned}, {own}");
                        // The ring of 6000 by 200, less 900 of either face,
                        // and two jambs. Pieces a thousandth out of line are
                        // two walls, and a face may be in two.
                        assert!((length - 11_000.0).abs() < 0.01, "{what}: {length}");
                        assert!(count == 8 || decimals == 3, "{what}: {count}");
                    }
                }
            }
        }
    }

    /// #621: with coordinates rounded, a wall that ends on another's face
    /// ends a little in it or short of it, and one that lies along it is a
    /// little out of it. The opening is open all the same: across either
    /// face there is the end of the wall that stands there, and no more.
    #[test]
    fn an_opening_stays_open_beside_walls_with_rounded_coordinates() {
        type Line = ((f64, f64), (f64, f64));
        // The other wall, how thick it is, and how much of a face it ends on.
        let others: [(Line, f64, f64); 6] = [
            (((2000.0, 100.0), (2000.0, 3000.0)), 100.0, 100.0),
            (((2000.0, 0.0), (2000.0, 3000.0)), 100.0, 100.0),
            (((2000.0, -3000.0), (2000.0, -100.0)), 100.0, 100.0),
            (((1100.0, 0.0), (6000.0, 0.0)), 200.0, 0.0),
            (((3500.0, 0.0), (500.0, 0.0)), 200.0, 0.0),
            (((1000.0, 0.0), (3000.0, 0.0)), 100.0, 0.0),
        ];
        let opening = Opening {
            wall: 0,
            at: 2000.0,
            width: 900.0,
            kind: Kind::Opening,
            left: true,
            hinge_at_start: true,
        };
        // How much of 0 to `to` the stretches cover, however many times.
        let covered = |mut stretches: Vec<(f64, f64)>, to: f64| {
            stretches.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut length, mut upto) = (0.0, 0.0);
            for (a, b) in stretches {
                length += (b.min(to) - a.max(upto)).max(0.0);
                upto = b.max(upto);
            }
            length
        };
        for decimals in [3, 4, 5, 6, 7, 8, 9, 12] {
            let to = 10.0_f64.powi(decimals);
            for degrees in (0..360).map(f64::from) {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let turned = |((x0, y0), (x1, y1)): Line, thickness: f64| {
                    let at = |x: f64, y: f64| {
                        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
                        ((x * to).round() / to, (y * to).round() / to)
                    };
                    wall(at(x0, y0), at(x1, y1), thickness)
                };
                let its = turned(((0.0, 0.0), (4000.0, 0.0)), 200.0);
                for (other, thickness, ends) in others {
                    let faces = walls(&[its, turned(other, thickness)], &[opening])
                        .unwrap()
                        .faces;
                    // Each line as the wall lies, from the opening's corner.
                    let back = |q: Point2| {
                        let (x, y) = (q.x * cos + q.y * sin, q.y * cos - q.x * sin);
                        (x - 1550.0, y + 100.0)
                    };
                    let lines: Vec<Line> =
                        faces.iter().map(|f| (back(f.start), back(f.end))).collect();
                    let is = |a: f64, b: f64| (a - b).abs() < 0.01;
                    let across = |y: f64| {
                        let on = lines.iter().filter(|(a, b)| is(a.1, y) && is(b.1, y));
                        covered(
                            on.map(|(a, b)| (a.0.min(b.0), a.0.max(b.0))).collect(),
                            900.0,
                        )
                    };
                    let jamb = |x: f64| {
                        let on = lines.iter().filter(|(a, b)| is(a.0, x) && is(b.0, x));
                        covered(
                            on.map(|(a, b)| (a.1.min(b.1), a.1.max(b.1))).collect(),
                            200.0,
                        )
                    };
                    let what = format!("{other:?}, {decimals} decimals, {degrees}");
                    let shut = across(0.0) + across(200.0);
                    assert!(is(shut, ends), "{what}: {shut} across, {lines:?}");
                    assert!(
                        is(jamb(0.0), 200.0) && is(jamb(900.0), 200.0),
                        "{what}: {lines:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_cannot_be_walls_is_refused_by_its_index() {
        let one = [wall((0.0, 0.0), (1000.0, 0.0), 200.0)];
        let door = |wall, at, width| Opening {
            wall,
            at,
            width,
            kind: Kind::Door,
            left: true,
            hinge_at_start: true,
        };
        assert_eq!(
            walls(&[wall((0.0, 0.0), (0.0, 0.0), 200.0)], &[]),
            Err(WallsError::NoLength(0))
        );
        assert_eq!(
            walls(&[wall((0.0, 0.0), (1.0, 0.0), 0.0)], &[]),
            Err(WallsError::BadThickness(0))
        );
        assert_eq!(
            walls(&one, &[door(1, 500.0, 300.0)]),
            Err(WallsError::NoWall(0))
        );
        assert_eq!(
            walls(&one, &[door(0, 900.0, 300.0)]),
            Err(WallsError::OffTheWall(0))
        );
        assert_eq!(
            walls(&one, &[door(0, 300.0, 300.0), door(0, 500.0, 300.0)]),
            Err(WallsError::Overlap(1))
        );
    }

    /// Pieces joined as [`Pieces::joined`] joins them, by looking at every
    /// pair and starting over after each: what the grid is held to.
    fn joined_by_pairs(mut pieces: Vec<Segment>, tolerance: f64) -> Vec<Segment> {
        let near = |a: Point2, b: Point2| (a - b).length() <= tolerance;
        let pair = |pieces: &[Segment]| {
            for i in 0..pieces.len() {
                for j in i + 1..pieces.len() {
                    let (p, q) = (pieces[i], pieces[j]);
                    for (a, shared) in [(p.start, p.end), (p.end, p.start)] {
                        for (other, b) in [(q.start, q.end), (q.end, q.start)] {
                            let (u, v) = (shared - a, b - shared);
                            if near(shared, other)
                                && cross(u, v).abs() <= tolerance * u.length().max(v.length())
                                && u.dot(v) > 0.0
                                && pieces.iter().enumerate().all(|(k, o)| {
                                    k == i
                                        || k == j
                                        || !(near(o.start, shared) || near(o.end, shared))
                                })
                            {
                                return Some((i, j, Segment::new(a, b)));
                            }
                        }
                    }
                }
            }
            None
        };
        while let Some((i, j, s)) = pair(&pieces) {
            pieces.remove(j);
            pieces[i] = s;
        }
        pieces
    }

    proptest::proptest! {
        /// #614: joined in one pass, the pieces of a face are the segments
        /// joining them pair by pair gives, in the same order: the walls on
        /// a grid, so that they cross, end on each other, go on from each
        /// other, and lie along each other, near the origin and far from it.
        #[test]
        fn pieces_are_joined_as_pair_by_pair(
            lines in proptest::collection::vec((0..6i32, 0..6i32, 0..6i32, 0..6i32, 1..4i32), 1..10),
            far in proptest::bool::ANY,
        ) {
            let off = if far { 1.0e6 } else { 0.0 };
            let at = |i: i32| f64::from(i) * 1000.0 + off;
            let members: Vec<Member> = lines
                .iter()
                .filter(|(a, b, c, d, _)| (a, b) != (c, d))
                .map(|(a, b, c, d, t)| Member {
                    centre: Segment::new(p(at(*a), at(*b)), p(at(*c), at(*d))),
                    width: f64::from(*t) * 100.0,
                })
                .collect();
            let tolerance = LinearTolerance::DEFAULT.at_magnitude(at(6));
            let rings = members::outlines(&members, tolerance).unwrap();
            let solid: Vec<Boxed> = rings.iter().map(|o| Boxed::new(&o.ring)).collect();
            let pieces = boundary(&solid, &[], tolerance.value());
            let all: Vec<Segment> = pieces.all.iter().copied().flatten().collect();
            proptest::prop_assert_eq!(
                pieces.joined(),
                joined_by_pairs(all, tolerance.value())
            );
        }
    }

    /// #614: 200 walls that cross took over a minute, and a grid of rooms
    /// drawn wall by wall as long: they are made in a time that grows with
    /// what is drawn. The bound is generous, for an unoptimised build.
    #[test]
    fn a_plan_of_many_walls_is_made_at_once() {
        let started = std::time::Instant::now();
        let (n, length) = (100, 400_000.0);
        let mut crossing = Vec::new();
        for i in 0..n {
            let c = f64::from(i) * 4000.0 + 2000.0;
            let t = if i % 2 == 0 { 200.0 } else { 100.0 };
            crossing.push(wall((0.0, c), (length, c), t));
            crossing.push(wall((c, 0.0), (c, length), t));
        }
        let w = walls(&crossing, &[]).unwrap();
        // Each wall's two faces broken at every crossing, and its two ends.
        assert_eq!(w.faces.len(), 200 * (2 * 101 + 2));

        // Forty rooms by forty, a wall for each side of each.
        let mut rooms = Vec::new();
        for i in 0..=40 {
            for j in 0..40 {
                let [a, b, c] = [i, j, j + 1].map(|k| f64::from(k) * 4000.0);
                rooms.push(wall((a, b), (a, c), 200.0));
                rooms.push(wall((b, a), (c, a), 200.0));
            }
        }
        let w = walls(&rooms, &[]).unwrap();
        // Four faces in each room, and the four outside.
        assert_eq!(w.faces.len(), 4 * 40 * 40 + 4);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }
}
