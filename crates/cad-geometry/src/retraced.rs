//! Which of several curves are drawn again on top of another (#573): a
//! loop that bounds the region one before it does, a line over a line.
//!
//! Two curves are the same when each lies along the other. The point a
//! curve starts at, the way it goes, and the pieces it is cut into — a
//! circle in two arcs or in four, a side with a vertex in its middle — make
//! no difference to where it is, or to the region it bounds.

use cad_core::tolerance::LinearTolerance;
use cad_core::{Aabb, Point2};

use crate::Primitive;

/// Where along each piece a curve is compared with another: its ends, and
/// inside it.
const SHARES: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// A curve as it is compared: its pieces, the box round them, and how near
/// is the same at the size of its coordinates.
struct Outline<'a> {
    pieces: &'a [Primitive],
    bounds: Aabb,
    tolerance: LinearTolerance,
}

impl<'a> Outline<'a> {
    /// `None` for a curve with no pieces.
    fn of(pieces: &'a [Primitive]) -> Option<Self> {
        let bounds = pieces
            .iter()
            .map(Primitive::bounds)
            .reduce(|a, b| a.union(&b))?;
        // An arc is no more exact than its centre, which for a shallow one
        // is far from the curve.
        let centers = pieces.iter().filter_map(|piece| match piece {
            Primitive::Arc(arc) => Some(arc.center),
            Primitive::Segment(_) | Primitive::Circle(_) => None,
        });
        let points: Vec<Point2> = centers.chain([bounds.min(), bounds.max()]).collect();
        Some(Self {
            pieces,
            bounds,
            tolerance: LinearTolerance::DEFAULT.around(&points),
        })
    }

    fn is_same(&self, other: &Self) -> bool {
        let tolerance = if self.tolerance.value() > other.tolerance.value() {
            self.tolerance
        } else {
            other.tolerance
        };
        tolerance.coincident(self.bounds.min(), other.bounds.min())
            && tolerance.coincident(self.bounds.max(), other.bounds.max())
            && self.lies_along(other, tolerance)
            && other.lies_along(self, tolerance)
    }

    /// Whether this curve is on `other` all along. Each point is looked for
    /// first where the one before it was found, and from there both ways:
    /// two curves that match are walked side by side.
    fn lies_along(&self, other: &Self, tolerance: LinearTolerance) -> bool {
        let n = other.pieces.len();
        let mut at = 0;
        self.pieces
            .iter()
            .flat_map(|piece| SHARES.map(|share| point_on(piece, share)))
            .all(|point| {
                let found = (0..=n / 2)
                    .flat_map(|away| [(at + away) % n, (at + n - away) % n])
                    .find(|i| tolerance.is_zero(other.pieces[*i].distance_to_point(point)));
                at = found.unwrap_or(at);
                found.is_some()
            })
    }
}

/// The point a `share` of the way along a piece.
fn point_on(piece: &Primitive, share: f64) -> Point2 {
    match piece {
        Primitive::Segment(segment) => segment.start + (segment.end - segment.start) * share,
        Primitive::Arc(arc) => arc.point_at(arc.start + arc.sweep * share),
        Primitive::Circle(circle) => circle.point_at(std::f64::consts::TAU * share),
    }
}

/// `items` without those whose curve, as `pieces` gives it, is that of one
/// before them, in the order they came. One with no pieces is kept.
pub fn without_retraced<T>(items: Vec<T>, pieces: impl Fn(&T) -> Vec<Primitive>) -> Vec<T> {
    let pieces: Vec<Vec<Primitive>> = items.iter().map(pieces).collect();
    // By their left edges, so that each is compared only with those that
    // begin where it does.
    let mut order: Vec<(usize, Outline<'_>)> = pieces
        .iter()
        .enumerate()
        .filter_map(|(index, pieces)| Some((index, Outline::of(pieces)?)))
        .collect();
    let left = |outline: &Outline<'_>| outline.bounds.min().x;
    order.sort_by(|(i, a), (j, b)| left(a).total_cmp(&left(b)).then(i.cmp(j)));
    let mut again = vec![false; items.len()];
    for (place, (i, a)) in order.iter().enumerate() {
        for (j, b) in &order[place + 1..] {
            let near = a.tolerance.value().max(b.tolerance.value());
            if left(b) - left(a) > near {
                break;
            }
            if !again[*i] && !again[*j] && a.is_same(b) {
                again[(*i).max(*j)] = true;
            }
        }
    }
    items
        .into_iter()
        .zip(again)
        .filter_map(|(item, again)| (!again).then_some(item))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_8, TAU};

    use proptest::prelude::*;

    use super::*;
    use crate::{Path, Segment, arc_from_bulge};

    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }

    fn closed(vertices: Vec<Point2>, bulges: Vec<f64>) -> Path {
        Path {
            vertices,
            bulges,
            closed: true,
        }
    }

    fn polygon(vertices: Vec<Point2>) -> Path {
        let bulges = vec![0.0; vertices.len()];
        closed(vertices, bulges)
    }

    /// A circle in `n` arcs, the first from the angle `from`.
    fn circle(center: Point2, radius: f64, n: usize, from: f64) -> Path {
        let step = TAU / n as f64;
        let vertices = (0..n)
            .map(|i| center + cad_core::Vec2::from_polar(radius, from + step * i as f64))
            .collect();
        closed(vertices, vec![(step / 4.0).tan(); n])
    }

    /// The same path the other way round.
    fn reversed(path: &Path) -> Path {
        let n = path.vertices.len();
        closed(
            path.vertices.iter().rev().copied().collect(),
            (0..n).map(|i| -path.bulges[(2 * n - 2 - i) % n]).collect(),
        )
    }

    /// The same path from its vertex `by`.
    fn turned(path: &Path, by: usize) -> Path {
        let mut path = path.clone();
        path.vertices.rotate_left(by);
        path.bulges.rotate_left(by);
        path
    }

    /// The same path with a vertex more, halfway along the piece `at`.
    fn split(path: &Path, at: usize) -> Path {
        let mut path = path.clone();
        let (start, bulge) = (path.vertices[at], path.bulges[at]);
        let end = path.vertices[(at + 1) % path.vertices.len()];
        let middle = match arc_from_bulge(start, end, bulge) {
            Some(arc) => arc.point_at(arc.start + arc.sweep / 2.0),
            None => start + (end - start) * 0.5,
        };
        let half = (bulge.atan() / 2.0).tan();
        path.bulges[at] = half;
        path.vertices.insert(at + 1, middle);
        path.bulges.insert(at + 1, half);
        path
    }

    fn distinct(paths: Vec<Path>) -> Vec<Path> {
        without_retraced(paths, Path::primitives)
    }

    fn same(a: &Path, b: &Path) -> bool {
        distinct(vec![a.clone(), b.clone()]).len() == 1
    }

    #[test]
    fn a_circle_is_the_same_however_it_is_cut() {
        let round = circle(p(50.0, 50.0), 10.0, 2, 0.0);
        for (n, from) in [(2, 0.0), (2, 1.0), (4, FRAC_PI_8), (3, 2.0)] {
            assert!(same(&round, &circle(p(50.0, 50.0), 10.0, n, from)), "{n}");
        }
        assert!(!same(&round, &circle(p(50.0, 50.0), 10.001, 2, 0.0)));
        assert!(!same(&round, &circle(p(50.001, 50.0), 10.0, 2, 0.0)));
        // As a polygon of its own vertices it is another region.
        let square = polygon(circle(p(50.0, 50.0), 10.0, 4, 0.0).vertices);
        assert!(!same(&round, &square));
    }

    #[test]
    fn what_shares_corners_and_bounds_is_not_the_same() {
        let square = polygon(vec![p(0.0, 0.0), p(4.0, 0.0), p(4.0, 4.0), p(0.0, 4.0)]);
        let notched = polygon(vec![
            p(0.0, 0.0),
            p(4.0, 0.0),
            p(4.0, 4.0),
            p(2.0, 2.0),
            p(0.0, 4.0),
        ]);
        let crossed = polygon(vec![p(0.0, 0.0), p(4.0, 0.0), p(0.0, 4.0), p(4.0, 4.0)]);
        for other in [&notched, &crossed] {
            assert!(!same(&square, other) && !same(other, &square));
        }
    }

    #[test]
    fn the_first_of_each_region_is_kept_in_order() {
        let at = |x: f64| circle(p(x, 0.0), 5.0, 2, 0.0);
        let again = |x: f64| circle(p(x, 0.0), 5.0, 4, 1.0);
        let paths = vec![
            at(20.0),
            at(0.0),
            again(20.0),
            again(0.0),
            at(20.0),
            at(9.0),
        ];
        assert_eq!(distinct(paths), [at(20.0), at(0.0), at(9.0)]);
        // A path of no pieces is not a region, and is left as it is.
        let point = polygon(vec![p(1.0, 1.0)]);
        assert_eq!(distinct(vec![point.clone(), at(0.0)]).len(), 2);
        assert!(distinct(Vec::new()).is_empty());
    }

    #[test]
    fn an_open_curve_is_the_same_only_from_end_to_end() {
        let line = |a: f64, b: f64| Segment::new(p(a, 0.0), p(b, 0.0));
        let lines = vec![
            line(0.0, 10.0),
            line(10.0, 0.0),
            line(0.0, 9.0),
            line(1.0, 10.0),
            line(0.0, 10.0),
        ];
        let kept = without_retraced(lines, |line| vec![Primitive::Segment(*line)]);
        assert_eq!(kept, [line(0.0, 10.0), line(0.0, 9.0), line(1.0, 10.0)]);
    }

    /// A closed path round `center`: its vertices at rising angles, each
    /// piece straight or an arc.
    fn round_path() -> impl Strategy<Value = Path> {
        let vertex = (1.0..50.0_f64, prop_oneof![Just(0.0), -0.9..0.9_f64]);
        let center = prop_oneof![Just(0.0), -1e6..1e6_f64];
        (proptest::collection::vec(vertex, 3..12), center).prop_map(|(vertices, c)| {
            let step = TAU / vertices.len() as f64;
            let at = |(i, (r, _)): (usize, &(f64, f64))| {
                p(c, -c) + cad_core::Vec2::from_polar(*r, step * i as f64)
            };
            let points = vertices.iter().enumerate().map(at).collect();
            closed(points, vertices.iter().map(|(_, bulge)| *bulge).collect())
        })
    }

    proptest! {
        /// Another start, the other way round, and a vertex more leave the
        /// region as it is; a vertex moved does not.
        #[test]
        fn a_path_said_another_way_is_the_same_region(
            path in round_path(),
            by in 0..12_usize,
            at in 0..12_usize,
            back in any::<bool>(),
        ) {
            let n = path.vertices.len();
            let mut other = split(&turned(&path, by % n), at % n);
            if back {
                other = reversed(&other);
            }
            prop_assert!(same(&path, &other));
            prop_assert!(same(&other, &path));
            let mut moved = path.clone();
            moved.vertices[at % n].x += 0.01;
            prop_assert!(!same(&path, &moved));
        }
    }
}
