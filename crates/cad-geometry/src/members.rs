//! Members with a width (#329): the centrelines of a frame — a truss, a
//! portal, a grid of beams — made into the outlines of members as wide as
//! they are, meeting as a fabricator would join them.
//!
//! Each member is a closed outline half its width either side of its
//! centreline. Where members meet:
//!
//! - **Through.** Collinear centrelines of one width that meet end to end
//!   are one member, and a member is continuous through any joint along
//!   it: a chord runs past the webs that meet it.
//! - **Butted.** A member that ends on another's side is cut by that
//!   member's face: a web stops at the chord. Where two such members end
//!   at the same point, they are also cut where they meet each other, so
//!   they do not overlap. One that is barely out of the face, one edge out
//!   and the other not yet at its far end, is the corner that is out,
//!   unless it is mitred there.
//! - **Mitred.** Members that end at one point and none through it are cut
//!   along the lines where each one's face meets its neighbour's around
//!   the point, and every outline there runs through the point itself, so
//!   together they fill the joint with no gap and no overlap. A mitre that
//!   would run out further than [`MITRE_LIMIT`] widths from the point is cut
//!   square there instead.
//! - **Free.** A member's end that meets nothing is square.
//!
//! Members that cross without a joint, or overlap along their length, are
//! not resolved: each keeps its own outline. A member that ends on another's
//! line and never comes out of that one's face overlaps it along its length,
//! whatever the angle rounding leaves between them.

use cad_core::tolerance::LinearTolerance;
use cad_core::{Point2, Vec2};

use crate::Segment;
use crate::intersect::segment_segment;

/// How far a mitre may run from its joint, in the wider member's widths.
pub const MITRE_LIMIT: f64 = 4.0;

/// A member as drawn: its centreline and how wide it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Member {
    pub centre: Segment,
    pub width: f64,
}

/// A member's outline: a closed ring, counter-clockwise, the member it is
/// the outline of, and the members given that it was made from — more than
/// one where collinear ones were one member. Its centreline is then its own,
/// and theirs only near it: they are joined by direction, so an end they
/// share may be off it by more than the linear tolerance.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub ring: Vec<Point2>,
    pub member: Member,
    pub sources: Vec<usize>,
}

/// Why there are no outlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MembersError {
    /// A member with no length, by its index.
    NoLength(usize),
    /// A width that is not a size, by the member's index.
    BadWidth(usize),
}

/// One member after the collinear ones are joined: its ends, width, and
/// where it came from.
#[derive(Clone, Debug)]
struct Joined {
    start: Point2,
    end: Point2,
    width: f64,
    sources: Vec<usize>,
}

impl Joined {
    fn direction(&self) -> Vec2 {
        let d = self.end - self.start;
        d * (1.0 / d.length())
    }
    fn length(&self) -> f64 {
        self.start.distance_to(self.end)
    }
}

/// The left normal of a direction: a quarter turn counter-clockwise.
fn left(v: Vec2) -> Vec2 {
    Vec2::new(-v.y, v.x)
}

/// Where the line through `p` along `u` meets the line through `q` along
/// `v`, as the distance along the first; `None` when they are parallel.
fn meet(p: Point2, u: Vec2, q: Point2, v: Vec2) -> Option<f64> {
    let cross = u.x * v.y - u.y * v.x;
    if cross.abs() < 1e-12 {
        return None;
    }
    let w = q - p;
    Some((w.x * v.y - w.y * v.x) / cross)
}

/// Joins collinear members of one width that meet end to end.
fn join(members: &[Member], tolerance: LinearTolerance) -> Vec<Joined> {
    let mut joined: Vec<Joined> = members
        .iter()
        .enumerate()
        .map(|(i, m)| Joined {
            start: m.centre.start,
            end: m.centre.end,
            width: m.width,
            sources: vec![i],
        })
        .collect();
    // Each against those after it, looked at again as it grows: what it was
    // not joined to before it, it is not joined to longer (#614).
    let mut i = 0;
    while i < joined.len() {
        let next = (i + 1..joined.len())
            .find_map(|j| Some((j, end_to_end(&joined[i], &joined[j], tolerance)?)));
        match next {
            Some((j, longer)) => {
                joined[i] = longer;
                joined.remove(j);
            }
            None => i += 1,
        }
    }
    joined
}

/// `a` and `b` as one member, when they are of one width, share an end, and
/// go on from it in a line.
fn end_to_end(a: &Joined, b: &Joined, tolerance: LinearTolerance) -> Option<Joined> {
    if (a.width - b.width).abs() > tolerance.value() {
        return None;
    }
    // The far ends, when they share an end; and the shared end between them
    // on the line.
    let same = |a: Point2, b: Point2| tolerance.coincident(a, b);
    let (from, to) = if same(a.end, b.start) {
        (a.start, b.end)
    } else if same(a.end, b.end) {
        (a.start, b.start)
    } else if same(a.start, b.start) {
        (a.end, b.end)
    } else if same(a.start, b.end) {
        (a.end, b.start)
    } else {
        return None;
    };
    let (da, db) = (a.direction(), b.direction());
    if (da.x * db.y - da.y * db.x).abs() >= 1e-9 {
        return None;
    }
    // Collinear and end to end, not folded back on itself.
    if from.distance_to(to) + tolerance.value() < a.length() + b.length() {
        return None;
    }
    let mut sources = a.sources.clone();
    sources.extend(&b.sources);
    sources.sort_unstable();
    Some(Joined {
        start: from,
        end: to,
        width: a.width,
        sources,
    })
}

/// How one end of a member is cut: the two corners, on its right and its
/// left looking out of the member, whether the joint's point is a vertex
/// between them, and whether other members end there too.
struct End {
    right: Point2,
    left: Point2,
    through_point: bool,
    mitred: bool,
}

/// The ring round `member`, cut at its ends, in either direction. Where one
/// edge has nothing left between its two cuts — a member barely out of the
/// face it is cut at — the ends cross, and it is the corner on the side
/// where they have not yet. A mitred end is left as it is: what is past it
/// may be in none of the members it meets.
fn ring(member: &Joined, start: &End, end: &End) -> Vec<Point2> {
    let u = member.direction();
    let runs = |from: Point2, to: Point2| (to - from).dot(u) >= 0.0;
    // Looking out of the start, right is what is left at the end.
    let left_runs = runs(start.right, end.left);
    let right_runs = runs(start.left, end.right);
    if left_runs != right_runs
        && !(start.mitred || end.mitred)
        && let Some(crossing) = segment_segment(
            &Segment::new(end.right, end.left),
            &Segment::new(start.right, start.left),
        )
    {
        return if right_runs {
            vec![end.right, crossing, start.left]
        } else {
            vec![end.left, start.right, crossing]
        };
    }
    let mut ring = vec![end.right];
    if end.through_point {
        ring.push(member.end);
    }
    ring.push(end.left);
    ring.push(start.right);
    if start.through_point {
        ring.push(member.start);
    }
    ring.push(start.left);
    ring
}

/// The outlines of `members`, in the order of the joined members.
pub fn outlines(
    members: &[Member],
    tolerance: LinearTolerance,
) -> Result<Vec<Outline>, MembersError> {
    for (i, m) in members.iter().enumerate() {
        if !(m.width.is_finite() && m.width > 0.0) {
            return Err(MembersError::BadWidth(i));
        }
        if m.centre.length() <= tolerance.value() {
            return Err(MembersError::NoLength(i));
        }
    }
    let joined = join(members, tolerance);
    let mut out = Vec::with_capacity(joined.len());
    for (index, member) in joined.iter().enumerate() {
        let u = member.direction();
        // Each end, looking out of the member.
        let start = cut(&joined, index, member.start, -u, tolerance);
        let end = cut(&joined, index, member.end, u, tolerance);
        let mut ring = ring(member, &start, &end);
        // Counter-clockwise.
        if crate::signed_area(&ring) < 0.0 {
            ring.reverse();
        }
        out.push(Outline {
            ring,
            member: Member {
                centre: Segment::new(member.start, member.end),
                width: member.width,
            },
            sources: member.sources.clone(),
        });
    }
    Ok(out)
}

/// How member `index` is cut at its end `point`, looking out along `out`.
fn cut(
    joined: &[Joined],
    index: usize,
    point: Point2,
    out: Vec2,
    tolerance: LinearTolerance,
) -> End {
    let member = &joined[index];
    let half = member.width / 2.0;
    let n = left(out);
    // The edges, as lines through these points along `out`.
    let (left_edge, right_edge) = (point + n * half, point - n * half);
    let square = End {
        right: right_edge,
        left: left_edge,
        through_point: false,
        mitred: false,
    };
    // How far along `out` each edge must stop: the most a cut asks for,
    // measured from `point` (negative is back into the member).
    let mut stop_left: Option<f64> = None;
    let mut stop_right: Option<f64> = None;
    let cut_at = |stop: &mut Option<f64>, t: f64| {
        *stop = Some(stop.map_or(t, |s: f64| s.min(t)));
    };

    // Members the point is on, between their ends: the member stops at
    // their face.
    let mut through = false;
    for (j, other) in joined.iter().enumerate() {
        if j == index {
            continue;
        }
        let v = other.direction();
        let along = (point - other.start).dot(v);
        let off = (point - other.start).dot(left(v));
        if off.abs() > tolerance.value()
            || along <= tolerance.value()
            || along >= other.length() - tolerance.value()
        {
            continue;
        }
        // Its face on this member's side: back along `-out` from the point.
        let side = if (-out).dot(left(v)) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let face = other.start + left(v) * (side * other.width / 2.0);
        // Against it, not along it: the member comes out of that face
        // before its other end. The angle between the two does not say so:
        // rounding turns members along one line by more than any angle that
        // is nothing, and the face is then met ever so far away.
        let other_end = point - out * member.length();
        if (other_end - face).dot(left(v)) * side <= tolerance.value() {
            continue;
        }
        through = true;
        if let Some(t) = meet(left_edge, out, face, v) {
            cut_at(&mut stop_left, t);
        }
        if let Some(t) = meet(right_edge, out, face, v) {
            cut_at(&mut stop_right, t);
        }
    }

    // Members that end at the point too, by the angle they leave it at.
    let mut ending: Vec<(f64, usize, Vec2)> = joined
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != index)
        .filter_map(|(j, other)| {
            let leaving = if tolerance.coincident(other.start, point) {
                other.direction()
            } else if tolerance.coincident(other.end, point) {
                -other.direction()
            } else {
                return None;
            };
            Some((leaving.y.atan2(leaving.x), j, leaving))
        })
        .collect();
    if ending.is_empty() && !through {
        return square;
    }
    // This member leaves the point back along `-out`.
    let own = (-out).y.atan2(-out.x);
    let turn = |angle: f64| (angle - own).rem_euclid(std::f64::consts::TAU);
    ending.sort_by(|a, b| turn(a.0).total_cmp(&turn(b.0)));
    let limit = MITRE_LIMIT
        * ending
            .iter()
            .map(|(_, j, _)| joined[*j].width)
            .fold(member.width, f64::max);
    if let (Some(first), Some(last)) = (ending.first(), ending.last()) {
        // The neighbour counter-clockwise from this member, as both leave
        // the point, is on this member's right looking out, and this member
        // on its right; the one clockwise is on the left, and this member
        // on its left.
        for ((_, j, leaving), on_left) in [(first, false), (last, true)] {
            let other = &joined[*j];
            let m = left(*leaving);
            // The neighbour's face towards this member.
            let towards = if on_left { 1.0 } else { -1.0 };
            let face = point + m * (towards * other.width / 2.0);
            let edge = if on_left { left_edge } else { right_edge };
            match meet(edge, out, face, *leaving) {
                Some(t) if t.abs() <= limit => {
                    if on_left {
                        cut_at(&mut stop_left, t);
                    } else {
                        cut_at(&mut stop_right, t);
                    }
                }
                // Parallel, or a mitre too long: square at the point.
                _ => {
                    if on_left {
                        cut_at(&mut stop_left, 0.0);
                    } else {
                        cut_at(&mut stop_right, 0.0);
                    }
                }
            }
        }
    }
    let left_stop = stop_left.unwrap_or(0.0);
    let right_stop = stop_right.unwrap_or(0.0);
    End {
        left: left_edge + out * left_stop,
        right: right_edge + out * right_stop,
        // Members mitred round a point all run through it.
        through_point: !through && !ending.is_empty(),
        mitred: !ending.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }

    fn m(a: Point2, b: Point2, width: f64) -> Member {
        Member {
            centre: Segment::new(a, b),
            width,
        }
    }

    const T: LinearTolerance = LinearTolerance::DEFAULT;

    fn area(o: &Outline) -> f64 {
        crate::signed_area(&o.ring)
    }

    /// Whether two outlines overlap: a vertex of one strictly inside the
    /// other, or their edges crossing properly.
    fn overlap(a: &Outline, b: &Outline) -> bool {
        let inside = |ring: &[Point2], q: Point2| {
            // Strictly: nudged towards the ring's centre, still inside, and
            // not on an edge of it.
            let on_edge = ring
                .iter()
                .zip(ring.iter().cycle().skip(1))
                .any(|(s, e)| Segment::new(*s, *e).closest_point(q).distance_to(q) < 1e-7);
            !on_edge && crate::ring_contains(ring, q)
        };
        if a.ring.iter().any(|q| inside(&b.ring, *q)) || b.ring.iter().any(|q| inside(&a.ring, *q))
        {
            return true;
        }
        let edges = |r: &[Point2]| -> Vec<Segment> {
            r.iter()
                .zip(r.iter().cycle().skip(1))
                .map(|(s, e)| Segment::new(*s, *e))
                .collect()
        };
        for ea in edges(&a.ring) {
            for eb in edges(&b.ring) {
                if let Some(x) = crate::intersect::segment_segment(&ea, &eb) {
                    let at_end = [ea.start, ea.end, eb.start, eb.end]
                        .iter()
                        .any(|q| q.distance_to(x) < 1e-7);
                    if !at_end {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[test]
    fn a_lone_member_is_a_rectangle_with_square_ends() {
        let out = outlines(&[m(p(0.0, 0.0), p(100.0, 0.0), 10.0)], T).unwrap();
        assert_eq!(out.len(), 1);
        assert!((area(&out[0]) - 1000.0).abs() < 1e-9);
        assert_eq!(out[0].ring.len(), 4);
        assert_eq!(
            outlines(&[m(p(0.0, 0.0), p(0.0, 0.0), 10.0)], T),
            Err(MembersError::NoLength(0))
        );
        assert_eq!(
            outlines(&[m(p(0.0, 0.0), p(1.0, 0.0), 0.0)], T),
            Err(MembersError::BadWidth(0))
        );
    }

    #[test]
    fn collinear_pieces_of_one_width_are_one_member() {
        let out = outlines(
            &[
                m(p(0.0, 0.0), p(50.0, 0.0), 10.0),
                m(p(100.0, 0.0), p(50.0, 0.0), 10.0),
                m(p(100.0, 0.0), p(150.0, 0.0), 10.0),
            ],
            T,
        )
        .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].sources, vec![0, 1, 2]);
        assert!((area(&out[0]) - 1500.0).abs() < 1e-9);
    }

    #[test]
    fn a_corner_is_mitred_and_fills_the_joint_exactly() {
        // An L of two members 100 long, 10 wide: together the L's area.
        let out = outlines(
            &[
                m(p(0.0, 0.0), p(100.0, 0.0), 10.0),
                m(p(0.0, 0.0), p(0.0, 100.0), 10.0),
            ],
            T,
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        let total: f64 = out.iter().map(area).sum();
        assert!((total - 2000.0).abs() < 1e-9, "{total}");
        assert!(!overlap(&out[0], &out[1]));
        // The mitre's corners are the L's: (-5, -5) outside, (5, 5) inside.
        for o in &out {
            assert!(o.ring.iter().any(|q| q.distance_to(p(-5.0, -5.0)) < 1e-9));
            assert!(o.ring.iter().any(|q| q.distance_to(p(5.0, 5.0)) < 1e-9));
        }
    }

    #[test]
    fn a_member_ending_on_anothers_side_stops_at_its_face() {
        // A post 6 wide standing on a beam 10 wide, at the beam's middle.
        let out = outlines(
            &[
                m(p(0.0, 0.0), p(100.0, 0.0), 10.0),
                m(p(50.0, 0.0), p(50.0, 80.0), 6.0),
            ],
            T,
        )
        .unwrap();
        assert!((area(&out[0]) - 1000.0).abs() < 1e-9, "the beam is whole");
        assert!(
            (area(&out[1]) - 6.0 * 75.0).abs() < 1e-9,
            "the post from y = 5"
        );
        assert!(out[1].ring.iter().all(|q| q.y >= 5.0 - 1e-9));
        assert!(!overlap(&out[0], &out[1]));
    }

    /// Two walls 200 thick along one line, the second starting a quarter of
    /// the way along the first: rounding puts that start on the first's
    /// line and turns the second a hair from it. It lies along the first
    /// and does not end on its side: cut at that face, a corner of it was
    /// ten thousand kilometres away.
    #[test]
    fn a_member_that_lies_along_another_keeps_its_own_outline() {
        let (first, second) = (
            m(p(0.0, 0.0), p(3912.5904, 831.6468), 200.0),
            m(p(978.1476, 207.9117), p(5868.8856, 1247.4701), 200.0),
        );
        assert_own_outlines(&[first, second], "as reported");
        // Whichever way round either is drawn, at any angle, rounded to any
        // number of places; the second as wide, narrower, and wider.
        for (angle, places) in (0..360)
            .step_by(7)
            .flat_map(|a| (3..=12).map(move |d| (a, d)))
        {
            let unit = 10f64.powi(-places);
            let round = |v: f64| (v / unit).round() * unit;
            let (sin, cos) = f64::from(angle).to_radians().sin_cos();
            let step = Vec2::new(round(1000.0 * cos), round(1000.0 * sin));
            let start = p(0.0, 0.0) + step;
            // The far end, one unit in the last place off the line.
            let aside = left(step) * (1.0 / step.length());
            let nudge = Vec2::new(round(aside.x * unit), round(aside.y * unit));
            for (nudge, width) in [nudge, -nudge]
                .into_iter()
                .flat_map(|n| [200.0, 100.0, 300.0].map(|w| (n, w)))
            {
                let far = p(0.0, 0.0) + step * 6.0 + nudge;
                let first = Segment::new(p(0.0, 0.0), p(0.0, 0.0) + step * 4.0);
                let second = Segment::new(start, far);
                for (a, b) in [
                    (first, second),
                    (first, Segment::new(far, start)),
                    (Segment::new(first.end, first.start), second),
                ] {
                    let pair = [m(a.start, a.end, 200.0), m(b.start, b.end, width)];
                    let case = format!("{angle}\u{b0}, {places} places, {pair:?}");
                    assert_own_outlines(&pair, &case);
                }
            }
        }
    }

    /// Each of `members` is drawn as if it were alone.
    fn assert_own_outlines(members: &[Member], case: &str) {
        let out = outlines(members, T).unwrap();
        assert_eq!(out.len(), members.len(), "{case}");
        for (o, member) in out.iter().zip(members) {
            let alone = &outlines(&[*member], T).unwrap()[0];
            assert_eq!(o.ring, alone.ring, "{case}");
        }
    }

    /// A web that leaves a chord at a shallow angle is still cut at the
    /// chord's face, however far along that is.
    #[test]
    fn a_member_meeting_another_at_a_shallow_angle_stops_at_its_face() {
        let chord = m(p(0.0, 0.0), p(100_000.0, 0.0), 200.0);
        for degrees in [0.2, 0.5, 1.0, 3.0, 10.0, 30.0] {
            for (side, width) in [(1.0, 100.0), (-1.0, 100.0), (1.0, 200.0), (-1.0, 300.0)] {
                let (sin, cos) = f64::to_radians(degrees).sin_cos();
                let web = m(
                    p(1000.0, 0.0),
                    p(1000.0 + 80_000.0 * cos, side * 80_000.0 * sin),
                    width,
                );
                let out = outlines(&[chord, web], T).unwrap();
                let case = format!("{degrees}\u{b0}, {width} wide, side {side}");
                let on_face = |q: &&Point2| (q.y * side - 100.0).abs() < 1e-6;
                assert_eq!(out[1].ring.iter().filter(on_face).count(), 2, "{case}");
                assert!(
                    out[1].ring.iter().all(|q| q.y * side > 100.0 - 1e-6),
                    "{case}"
                );
                assert!(!overlap(&out[0], &out[1]), "{case}");
            }
        }
    }

    /// `ring` cut to what is past the horizontal line at `y`, on `side`.
    fn past(ring: &[Point2], y: f64, side: f64) -> Vec<Point2> {
        let mut out = Vec::new();
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (da, db) = ((a.y - y) * side, (b.y - y) * side);
            if da >= 0.0 {
                out.push(*a);
            }
            if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
                out.push(*a + (*b - *a) * (da / (da - db)));
            }
        }
        out
    }

    /// A member that comes out of another's face with one edge and not yet
    /// with the other at its far end is what is past the face, a corner of
    /// it: its outline ran on to where the other edge would come out, past
    /// that end, and crossed itself.
    #[test]
    fn a_member_with_one_edge_out_of_anothers_face_is_cut_there() {
        let beam = m(p(0.0, 0.0), p(8000.0, 0.0), 200.0);
        let splay = 200.0 * std::f64::consts::FRAC_1_SQRT_2;
        let mut corners = 0;
        let mut check = |end: Point2, width: f64| {
            let start = p(1000.0, 0.0);
            let side = end.y.signum();
            for web in [m(start, end, width), m(end, start, width)] {
                let out = outlines(&[beam, web], T).unwrap();
                let case = format!("{web:?}: {:?}", out[1].ring);
                // The member, long enough at the beam for both its edges to
                // reach the face, and what of it is past the face.
                let u = (end - start) * (1.0 / start.distance_to(end));
                let longer = outlines(&[m(start - u * 1e5, end, width)], T).unwrap();
                let expected = past(&longer[0].ring, 100.0 * side, side);
                let expected = crate::signed_area(&expected);
                assert!((area(&out[1]) - expected).abs() < 1e-3, "{case}");
                for q in &out[1].ring {
                    assert!(q.y * side > 100.0 - 1e-6, "{case}");
                    assert!((*q - end).dot(u) < 1e-6, "past its end, {case}");
                }
                assert!(!overlap(&out[0], &out[1]), "{case}");
                corners += usize::from(out[1].ring.len() == 3);
            }
        };
        // As the review of #747 has them, and more on both sides.
        check(p(6000.0, 110.0), 200.0);
        check(p(1000.0 + splay, splay), 200.0);
        for width in [50.0, 200.0, 350.0] {
            for degrees in [2.0, 10.0, 45.0, 80.0, 100.0, 170.0] {
                for out_by in [1.0, 20.0, 60.0, 400.0] {
                    for side in [1.0, -1.0] {
                        let (sin, cos) = f64::to_radians(degrees).sin_cos();
                        let length = (100.0 + out_by) / sin;
                        check(p(1000.0 + length * cos, side * length * sin), width);
                    }
                }
            }
        }
        assert!(corners > 50, "{corners}");
    }

    /// A web wider than the gap it crosses: neither edge is past the face
    /// of the one chord before the other chord's centreline, and it is cut
    /// at both faces all the same.
    #[test]
    fn a_wide_member_between_two_near_ones_is_cut_at_both_faces() {
        let (sin, cos) = f64::to_radians(30.0).sin_cos();
        let length = 170.0 / sin;
        let out = outlines(
            &[
                m(p(0.0, 0.0), p(5000.0, 0.0), 100.0),
                m(p(0.0, 170.0), p(5000.0, 170.0), 100.0),
                m(p(2000.0, 0.0), p(2000.0 + length * cos, 170.0), 300.0),
            ],
            T,
        )
        .unwrap();
        let ring = &out[2].ring;
        assert_eq!(ring.len(), 4);
        for q in ring {
            assert!((q.y - 50.0).abs().min((q.y - 120.0).abs()) < 1e-6, "{q:?}");
        }
        assert!((area(&out[2]) - 300.0 * 70.0 / sin).abs() < 1e-6);
        assert!(!overlap(&out[0], &out[2]) && !overlap(&out[1], &out[2]));
    }

    /// A stub no longer than half the width of what it stands on never comes
    /// out of its face: there is nothing to cut it back to.
    #[test]
    fn a_member_that_never_leaves_anothers_width_keeps_its_own_outline() {
        let beam = m(p(0.0, 0.0), p(1000.0, 0.0), 200.0);
        for length in [40.0, 100.0] {
            let stub = m(p(500.0, 0.0), p(500.0, length), 50.0);
            assert_own_outlines(&[beam, stub], &format!("{length} long"));
        }
    }

    #[test]
    fn a_sharp_mitre_is_cut_square_at_the_limit() {
        // Two members at a hair's angle: a mitre would run out far past the
        // joint; each stops square there instead.
        let out = outlines(
            &[
                m(p(0.0, 0.0), p(100.0, 0.0), 10.0),
                m(p(0.0, 0.0), p(100.0, 1.0), 10.0),
            ],
            T,
        )
        .unwrap();
        for o in &out {
            let reach = o.ring.iter().map(|q| q.x).fold(f64::MAX, f64::min);
            assert!(reach > -MITRE_LIMIT * 10.0 - 1e-9, "{reach}");
        }
    }

    /// The maintainer's truss: span 1200, rise 200, eight panels of 150;
    /// chords 10 wide, Warren diagonals 5. No two outlines overlap, the
    /// chords are continuous, and the whole is symmetric about x = 600.
    #[test]
    fn a_warren_truss_has_members_that_meet_and_never_overlap() {
        let rise = |x: f64| {
            if x <= 600.0 {
                x / 3.0
            } else {
                (1200.0 - x) / 3.0
            }
        };
        let mut members = vec![
            m(p(0.0, 0.0), p(1200.0, 0.0), 10.0),
            m(p(0.0, 0.0), p(600.0, 200.0), 10.0),
            m(p(600.0, 200.0), p(1200.0, 0.0), 10.0),
        ];
        // Warren: diagonals from each bottom panel point up to the top
        // chord at the next and back down, alternating.
        for k in 0..8 {
            let (x0, x1) = (150.0 * f64::from(k), 150.0 * f64::from(k + 1));
            let (a, b) = if k % 2 == 0 {
                (p(x0, 0.0), p(x1, rise(x1)))
            } else {
                (p(x0, rise(x0)), p(x1, 0.0))
            };
            // The end diagonals run along the chords at the supports; leave
            // them out, as a Warren truss's first panel is the chords'.
            if a.distance_to(b) > 1.0 && !(k == 0 || k == 7) {
                members.push(m(a, b, 5.0));
            }
        }
        let out = outlines(&members, T).unwrap();
        assert_eq!(out.len(), members.len(), "nothing collinear to join");
        for (i, a) in out.iter().enumerate() {
            assert!(area(a) > 0.0);
            for b in &out[i + 1..] {
                assert!(
                    !overlap(a, b),
                    "{:?} and {:?} overlap",
                    a.sources,
                    b.sources
                );
            }
        }
        // Symmetric: the mirror image of every vertex is a vertex.
        let all: Vec<Point2> = out.iter().flat_map(|o| o.ring.clone()).collect();
        for q in &all {
            let mirrored = p(1200.0 - q.x, q.y);
            assert!(all.iter().any(|r| r.distance_to(mirrored) < 1e-6), "{q:?}");
        }
    }
}
