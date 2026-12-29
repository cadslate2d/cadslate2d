//! Reading a HATCH (#169; ADR-0021).
//!
//! A HATCH's groups mean different things where they stand — 10 and 20 are
//! a vertex in a polyline path, a line's start in an edge path, an arc's
//! centre, a seed point; 72, 73, 93, and 97 likewise — so its groups are
//! kept in order and read here by walking them, rather than absorbed into
//! fields like every other record's.

use std::f64::consts::TAU;

use cad_core::{Point2, Vec2};
use cad_document::{HatchPattern, HatchStyle, Path, hatch_pattern};

/// What could not be held of a HATCH, by report key.
pub(crate) const SPLINE_OR_ELLIPSE: &str = "(HATCH boundary with an ellipse)";
pub(crate) const UNKNOWN_PATTERN: &str = "(HATCH pattern not in the table)";
pub(crate) const GRADIENT: &str = "(gradient HATCH)";
/// The file's lines are not those of the table's pattern of that name, at
/// any scale: it is drawn with the table's, as far apart as the file's.
pub(crate) const OTHER_LINES: &str = "(HATCH pattern with other lines)";

/// Millimetres in an inch: a pattern's distances in the table, which is
/// metric, over the same pattern's in an inch drawing's (#634).
const MM_PER_INCH: f64 = 25.4;

/// How far the file's lines may be from the table's and still be them, as a
/// part of the distance between lines: pattern files give their distances
/// to six digits.
const SAME_LINES: f64 = 1e-3;

/// A HATCH as read: its loops and fill, and what was not held.
#[derive(Debug, Default)]
pub(crate) struct ReadHatch {
    pub loops: Vec<Path>,
    pub style: Option<HatchStyle>,
    /// Report keys, one per thing not held.
    pub dropped: Vec<&'static str>,
}

/// The groups of one record, in order, with a cursor.
struct Groups<'a> {
    groups: &'a [(i32, String)],
    at: usize,
}

impl Groups<'_> {
    fn peek(&self) -> Option<i32> {
        self.groups.get(self.at).map(|(code, _)| *code)
    }

    /// The next group if it has `code`.
    fn take(&mut self, code: i32) -> Option<&str> {
        let (found, value) = self.groups.get(self.at)?;
        if *found != code {
            return None;
        }
        self.at += 1;
        Some(value.as_str())
    }

    fn real(&mut self, code: i32) -> Option<f64> {
        self.take(code)?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    }

    fn int(&mut self, code: i32) -> Option<i64> {
        self.take(code)?.trim().parse().ok()
    }

    fn point(&mut self, x: i32) -> Option<Point2> {
        let px = self.real(x)?;
        let py = self.real(x + 10)?;
        // A Z, where a release writes one.
        self.take(x + 20);
        Some(Point2::new(px, py))
    }

    /// Moves on to the next group with `code`, past anything else.
    fn seek(&mut self, code: i32) -> bool {
        while let Some(found) = self.peek() {
            if found == code {
                return true;
            }
            self.at += 1;
        }
        false
    }
}

/// A boundary edge as the start of a path segment: where it starts and
/// ends, and its bulge.
struct Span {
    start: Point2,
    end: Point2,
    bulge: f64,
}

/// Reads a HATCH from its groups, `None` when it is not one at all.
pub(crate) fn read(groups: &[(i32, String)]) -> Option<ReadHatch> {
    let mut g = Groups { groups, at: 0 };
    let mut out = ReadHatch::default();
    g.seek(2);
    let name = g.take(2)?.trim().to_owned();
    g.seek(70);
    let solid = g.int(70)? != 0;
    g.seek(91);
    let paths = g.int(91)?.max(0);
    // The paths end where the hatch style (75) begins; what follows is the
    // pattern. A path not held is skipped to the next, never past them.
    let end = groups[g.at..]
        .iter()
        .position(|(code, _)| *code == 75)
        .map_or(groups.len(), |offset| g.at + offset);
    let mut g = Groups {
        groups: &groups[..end],
        at: g.at,
    };
    for _ in 0..paths {
        if !g.seek(92) {
            break;
        }
        let flags = g.int(92).unwrap_or(0);
        let path = if flags & 2 != 0 {
            polyline_path(&mut g)
        } else {
            edge_path(&mut g)
        };
        match path {
            Ok(path) => out.loops.push(path),
            Err(key) => out.dropped.push(key),
        }
        skip_sources(&mut g);
    }
    // The pattern: after the paths, the style (75) and kind (76), then for
    // a pattern its angle (52), scale (41), and lines (78 …).
    let mut angle = 0.0;
    let mut scale = 1.0;
    let mut lines: Vec<PatternLine> = Vec::new();
    let rest = &groups[end..];
    let mut tail = Groups {
        groups: rest,
        at: 0,
    };
    while let Some(code) = tail.peek() {
        match code {
            52 => angle = tail.real(52).unwrap_or(0.0).to_radians(),
            41 => scale = tail.real(41).unwrap_or(1.0),
            53 => {
                if let Some(line) = tail.pattern_line() {
                    lines.push(line);
                }
            }
            450 => {
                if tail.int(450).unwrap_or(0) != 0 {
                    out.dropped.push(GRADIENT);
                }
            }
            _ => tail.at += 1,
        }
    }
    out.style = Some(if solid {
        HatchStyle::Solid
    } else {
        match hatch_pattern(&name) {
            Some(pattern) => {
                let (scale, same) = scale_of(pattern, angle, scale, &lines);
                if !same {
                    out.dropped.push(OTHER_LINES);
                }
                // Where the pattern starts: its first line's point, as the
                // file placed it, less where that line starts in the table.
                let origin = lines.first().map_or(Point2::ORIGIN, |line| {
                    origin_of(pattern, angle, scale, line)
                });
                HatchStyle::Pattern {
                    name: pattern.name.clone(),
                    angle,
                    scale,
                    origin,
                }
            }
            None => {
                out.dropped.push(UNKNOWN_PATTERN);
                HatchStyle::Solid
            }
        }
    });
    Some(out)
}

/// One family of a pattern's lines, as the file has it: turned and scaled
/// as the hatch is.
struct PatternLine {
    /// Radians from +X (53).
    angle: f64,
    /// A point on the first line (43, 44).
    origin: Point2,
    /// From one line to the next (45, 46); none where the file is short.
    step: Option<Vec2>,
    /// The dashes (49, 79 of them).
    dashes: Vec<f64>,
}

/// Where a hatch's pattern starts: its first line's point, as the file
/// placed it, less where that line starts in the table.
fn origin_of(pattern: &HatchPattern, angle: f64, scale: f64, first: &PatternLine) -> Point2 {
    pattern.families.first().map_or(first.origin, |family| {
        let local = family.placed(angle, scale, Point2::ORIGIN).origin;
        first.origin - (local - Point2::ORIGIN)
    })
}

/// The scale the file's lines have against the table's (#634), and whether
/// they are the table's lines at that scale.
///
/// A file's scale (41) is against the pattern file its writer drew with,
/// and an inch drawing's has distances 25.4 times less than the table's; the
/// lines it carries (53 …) are what was drawn. So the scale is the one they
/// have: the file's own where the lines agree with it, to the last digit,
/// for a file is read back as it was written; the file's for inches; or
/// else the first line's distance to the next over the table's. A file
/// with no lines says no more than its scale.
fn scale_of(pattern: &HatchPattern, angle: f64, scale: f64, lines: &[PatternLine]) -> (f64, bool) {
    let (Some(first), Some(family)) = (lines.first(), pattern.families.first()) else {
        return (scale, true);
    };
    let Some(step) = first.step else {
        return (scale, true);
    };
    let along = Vec2::from_polar(1.0, first.angle);
    let measured = (along.x * step.y - along.y * step.x).abs() / family.spacing.abs();
    if !(measured.is_finite() && measured > 0.0) {
        return (scale, false);
    }
    let scale = [scale, scale / MM_PER_INCH]
        .into_iter()
        .find(|named| (named - measured).abs() <= SAME_LINES * measured)
        .unwrap_or(measured);
    (scale, are_lines_of(pattern, angle, scale, lines))
}

/// Whether `lines` are the pattern's, at `angle` and `scale`: as many
/// families, each in its direction, as far apart, dashed alike, and one
/// of its lines where one of the file's is.
fn are_lines_of(pattern: &HatchPattern, angle: f64, scale: f64, lines: &[PatternLine]) -> bool {
    if lines.len() != pattern.families.len() {
        return false;
    }
    let origin = origin_of(pattern, angle, scale, &lines[0]);
    pattern.families.iter().zip(lines).all(|(family, line)| {
        let family = family.placed(angle, scale, origin);
        let near = SAME_LINES * family.spacing.abs();
        let direction = Vec2::from_polar(1.0, family.angle) - Vec2::from_polar(1.0, line.angle);
        let step = family.step();
        if direction.length() > SAME_LINES
            || line.step.is_none_or(|other| (other - step).length() > near)
            || line.dashes.len() != family.dashes.len()
            || !(line.dashes.iter().zip(&family.dashes)).all(|(a, b)| (a - b).abs() <= near)
        {
            return false;
        }
        // Any of the family's lines may be the first, and any repeat of its
        // dashes: where the file's point is from the nearest.
        let away = line.origin - family.origin;
        let along = Vec2::from_polar(1.0, family.angle);
        let across = along.x * away.y - along.y * away.x;
        let count = (across / family.spacing).round();
        let shifted = along.x * away.x + along.y * away.y - count * family.shift;
        let period: f64 = family.dashes.iter().map(|dash| dash.abs()).sum();
        let off_dash = if period > 0.0 {
            shifted - (shifted / period).round() * period
        } else {
            0.0
        };
        // Far from the origin a coordinate has fewer digits to spare.
        let near = near + 1e-9 * (line.origin.x.abs() + line.origin.y.abs());
        (across - count * family.spacing).abs() <= near && off_dash.abs() <= near
    })
}

impl Groups<'_> {
    /// One line of a pattern: its angle (53), a point on it (43, 44), the
    /// offset to the next (45, 46), and its dashes (79, 49). `None` for one
    /// with no point.
    fn pattern_line(&mut self) -> Option<PatternLine> {
        let angle = self.take(53)?.trim().parse::<f64>().unwrap_or(0.0);
        let origin = self.point_pair(43)?;
        let step = self.point_pair(45).map(|step| step - Point2::ORIGIN);
        let count = self.int(79).unwrap_or(0);
        let mut dashes = Vec::new();
        for _ in 0..count {
            let Some(dash) = self.real(49) else { break };
            dashes.push(dash);
        }
        Some(PatternLine {
            angle: angle.to_radians(),
            origin,
            step,
            dashes,
        })
    }

    /// A point in groups `x` and `x + 1` (43 and 44): the pattern lines'
    /// own pairing, unlike every other point's.
    fn point_pair(&mut self, x: i32) -> Option<Point2> {
        let px = self.real(x)?;
        let py = self.real(x + 1)?;
        Some(Point2::new(px, py))
    }
}

/// A polyline path: whether it has bulges (72), closed (73), the count
/// (93), then each vertex (10, 20) and its bulge (42).
fn polyline_path(g: &mut Groups<'_>) -> Result<Path, &'static str> {
    let bulged = g.int(72).unwrap_or(0) != 0;
    g.int(73);
    let count = g.int(93).unwrap_or(0).max(0) as usize;
    let mut vertices = Vec::new();
    let mut bulges = Vec::new();
    for _ in 0..count {
        let Some(vertex) = g.point(10) else {
            break;
        };
        vertices.push(vertex);
        bulges.push(if bulged {
            g.real(42).unwrap_or(0.0)
        } else {
            0.0
        });
    }
    Ok(Path {
        vertices,
        bulges,
        closed: true,
    })
}

/// An edge path: the count (93), then each edge by its type (72) — a line
/// (1), an arc (2), an ellipse (3), a spline (4). A path with an ellipse
/// or a spline is not held.
fn edge_path(g: &mut Groups<'_>) -> Result<Path, &'static str> {
    let count = g.int(93).unwrap_or(0).max(0);
    let mut spans: Vec<Span> = Vec::new();
    for _ in 0..count {
        match g.int(72) {
            Some(1) => {
                let (Some(start), Some(end)) = (g.point(10), g.point(11)) else {
                    return Err(crate::import::INVALID);
                };
                spans.push(Span {
                    start,
                    end,
                    bulge: 0.0,
                });
            }
            Some(2) => {
                let center = g.point(10).ok_or(crate::import::INVALID)?;
                let radius = g.real(40).ok_or(crate::import::INVALID)?;
                let start = g.real(50).unwrap_or(0.0);
                let end = g.real(51).unwrap_or(360.0);
                let ccw = g.int(73).unwrap_or(1) != 0;
                spans.extend(arc_spans(center, radius, start, end, ccw));
            }
            // A spline edge (#182): its degree (94), rational (73), knots
            // (95 of them, 40), control points (96 of them, 10/20, each
            // with a weight 42 when rational), and fit points (97, 11/21):
            // read as the chords of the spline.
            Some(4) => {
                let degree = g.int(94).unwrap_or(3).max(1) as usize;
                let rational = g.int(73).unwrap_or(0) != 0;
                g.int(74);
                let knot_count = g.int(95).unwrap_or(0).max(0) as usize;
                let control_count = g.int(96).unwrap_or(0).max(0) as usize;
                let mut knots = Vec::with_capacity(knot_count);
                for _ in 0..knot_count {
                    knots.push(g.real(40).ok_or(crate::import::INVALID)?);
                }
                let mut control = Vec::with_capacity(control_count);
                let mut weights = Vec::new();
                for _ in 0..control_count {
                    control.push(g.point(10).ok_or(crate::import::INVALID)?);
                    if rational {
                        weights.push(g.real(42).unwrap_or(1.0));
                    }
                }
                let fit_count = g.int(97).unwrap_or(0).max(0) as usize;
                let mut fit = Vec::with_capacity(fit_count);
                for _ in 0..fit_count {
                    fit.push(g.point(11).ok_or(crate::import::INVALID)?);
                }
                // Tangents, where a writer gives them.
                g.point(12);
                g.point(13);
                let spline = crate::spline::assemble(degree, control, knots, weights, fit)
                    .ok_or(crate::import::INVALID)?;
                let points = spline.spline().chord_points();
                for pair in points.windows(2) {
                    spans.push(Span {
                        start: pair[0],
                        end: pair[1],
                        bulge: 0.0,
                    });
                }
            }
            Some(3) => return Err(SPLINE_OR_ELLIPSE),
            _ => return Err(crate::import::INVALID),
        }
    }
    chain(spans).ok_or(crate::import::INVALID)
}

/// An arc edge as spans. A clockwise arc's angles are stored negated: it
/// runs clockwise from −start to −end. A full turn is two half turns, as a
/// path cannot close on one vertex.
fn arc_spans(center: Point2, radius: f64, start: f64, end: f64, ccw: bool) -> Vec<Span> {
    let sweep_degrees = (end - start).rem_euclid(360.0);
    // The angles as the file wrote them: 0 to 360 is a full turn, 0 to 0
    // nothing — told apart exactly, not within a tolerance.
    #[allow(clippy::float_cmp)]
    let full_turn = sweep_degrees == 0.0 && end != start;
    let sweep = if full_turn {
        TAU
    } else {
        sweep_degrees.to_radians()
    };
    let (from, direction) = if ccw {
        (start.to_radians(), 1.0)
    } else {
        ((-start).to_radians(), -1.0)
    };
    let at = |angle: f64| center + cad_core::Vec2::from_polar(radius, angle);
    if sweep >= TAU - 1e-12 {
        let half = from + direction * std::f64::consts::PI;
        return vec![
            Span {
                start: at(from),
                end: at(half),
                bulge: direction,
            },
            Span {
                start: at(half),
                end: at(from),
                bulge: direction,
            },
        ];
    }
    vec![Span {
        start: at(from),
        end: at(from + direction * sweep),
        bulge: direction * (sweep / 4.0).tan(),
    }]
}

/// The spans joined into a closed path: each starting where the last ended,
/// turned round where it was written the other way.
fn chain(spans: Vec<Span>) -> Option<Path> {
    let mut vertices = Vec::new();
    let mut bulges = Vec::new();
    let mut last: Option<Point2> = None;
    for span in spans {
        let near = |a: Point2, b: Point2| {
            a.distance_to(b) <= 1e-9 * (1.0 + a.x.abs() + a.y.abs() + b.x.abs() + b.y.abs())
        };
        let (start, bulge) = match last {
            Some(previous) if !near(previous, span.start) && near(previous, span.end) => {
                (span.end, -span.bulge)
            }
            _ => (span.start, span.bulge),
        };
        let end = if start == span.start {
            span.end
        } else {
            span.start
        };
        vertices.push(start);
        bulges.push(bulge);
        last = Some(end);
    }
    (!vertices.is_empty()).then_some(Path {
        vertices,
        bulges,
        closed: true,
    })
}

/// The source objects a path names (97, then 330 each): not held.
fn skip_sources(g: &mut Groups<'_>) {
    if let Some(count) = g.int(97) {
        for _ in 0..count.max(0) {
            if g.take(330).is_none() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hatch named `name` at `scale` on a square of 10, with these lines:
    /// angle, point, offset, dashes.
    fn hatch(name: &str, scale: &str, lines: &[(f64, [f64; 4], &[f64])]) -> ReadHatch {
        let mut groups: Vec<(i32, String)> = [
            (2, name),
            (70, "0"),
            (91, "1"),
            (92, "2"),
            (72, "0"),
            (73, "1"),
            (93, "4"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
            (10, "10"),
            (20, "10"),
            (10, "0"),
            (20, "10"),
            (97, "0"),
            (75, "0"),
            (76, "1"),
            (52, "0"),
            (41, scale),
            (77, "0"),
        ]
        .map(|(code, value)| (code, value.to_owned()))
        .to_vec();
        groups.push((78, lines.len().to_string()));
        for (angle, places, dashes) in lines {
            groups.push((53, angle.to_string()));
            for (code, value) in (43..).zip(places) {
                groups.push((code, value.to_string()));
            }
            groups.push((79, dashes.len().to_string()));
            groups.extend(dashes.iter().map(|dash| (49, dash.to_string())));
        }
        read(&groups).unwrap()
    }

    fn scale(read: &ReadHatch) -> f64 {
        match &read.style {
            Some(HatchStyle::Pattern { scale, .. }) => *scale,
            other => panic!("{other:?}"),
        }
    }

    /// 1/8 inch between lines at 45°, and the same in millimetres.
    const INCH: f64 = 0.0883883476;
    const MM: f64 = 2.2450640303;

    /// #634: a scale is against the pattern file the hatch was drawn with;
    /// the lines say which.
    #[test]
    fn a_hatch_is_scaled_as_the_lines_in_the_file_are() {
        let ansi31 = |named: &str, step: f64| {
            let read = hatch("ANSI31", named, &[(45.0, [0.0, 0.0, -step, step], &[])]);
            assert!(read.dropped.is_empty(), "{:?}", read.dropped);
            scale(&read)
        };
        // Exactly the file's, or the file's in inches: neither is measured
        // off lines of ten digits.
        assert_eq!(ansi31("1", MM), 1.0);
        assert_eq!(ansi31("1", INCH), 1.0 / 25.4);
        assert_eq!(ansi31("4", 4.0 * INCH), 4.0 / 25.4);
        // A scale that is not what the lines have, or none a hatch can have.
        assert!((ansi31("1", 7.0 * MM) - 7.0).abs() < 1e-6);
        assert!((ansi31("0", MM) - 1.0).abs() < 1e-6);
        // Nothing to go by but the scale.
        let bare = hatch("ANSI31", "3", &[]);
        assert_eq!((scale(&bare), bare.dropped.len()), (3.0, 0));
    }

    /// #634: lines that are not the table's at any scale are reported, and
    /// the table's drawn as far apart.
    #[test]
    fn a_hatch_with_other_lines_than_the_tables_is_reported() {
        let line = (45.0, [0.0, 0.0, -INCH, INCH], &[][..]);
        let turned = (0.0, [0.0, 0.0, 0.0, 0.125], &[][..]);
        let dashed = (45.0, [0.0, 0.0, -INCH, INCH], &[0.1, -0.1][..]);
        let shifted = (45.0, [0.0, 0.0, 0.0, 2.0 * INCH], &[][..]);
        for other in [&[line, line][..], &[turned], &[dashed], &[shifted]] {
            let read = hatch("ANSI31", "1", other);
            assert_eq!(read.dropped, [OTHER_LINES], "{other:?}");
            assert_eq!(scale(&read), 1.0 / 25.4, "{other:?}");
        }
        // Lines on top of each other are apart by nothing.
        let heap = (45.0, [0.0, 0.0, 0.0, 0.0], &[][..]);
        let read = hatch("ANSI31", "1", &[heap]);
        assert_eq!((read.dropped.len(), scale(&read)), (1, 1.0));
        // The second family of ANSI32 half way between the first's, not a
        // third of it: another pattern. Three lines along, the same one.
        let first = (45.0, [0.0, 0.0, -3.0 * MM, 3.0 * MM], &[][..]);
        let second = |x: f64| (45.0, [x, 0.0, -3.0 * MM, 3.0 * MM], &[][..]);
        let read = |x: f64| hatch("ANSI32", "1", &[first, second(x)]).dropped;
        assert_eq!(read(6.7352), [OTHER_LINES]);
        assert!(read(4.49013).is_empty());
        assert!(read(4.49013 + 18.0 * MM).is_empty());
    }
}
