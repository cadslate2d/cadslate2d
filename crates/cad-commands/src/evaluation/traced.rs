//! L7's judge (ADR-0042 §8, #530): a drawing made from an image is held to
//! what the image writes and shows — four scores apart, as a composed
//! sheet's are: sizes, structure, dimensions, and placement.

use cad_core::{Point2, Vec2};
use cad_document::{Drawing, Entity, ImageEntity};
use cad_geometry::Primitive;
use serde_json::Value;

/// How far from the point it shows a mark of the image may lie, as a part
/// of the image's width. The service sends an image at its own size and an
/// underlay lands within 0.012 of it; shrunk by the provider it landed 0.07
/// to 0.11 out, which this tells apart (cadslate2d-ai-service#33).
pub const PLACEMENT: f64 = 0.05;

/// How exact a size is drawn when a case does not say: to the hundredth, as
/// drawings are compared.
const EXACT: f64 = 0.01;

/// What a drawing made from an image must have. Its points are measured
/// from the lower left corner of the drawing's box, wherever the answer
/// put it: an image's corner is no coordinate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TracedWanted {
    /// The outline's overall width and height.
    pub size: [f64; 2],
    /// Corners the outline has, each the end of a line or an arc.
    pub corners: Vec<[f64; 2]>,
    /// Holes: each a circle's centre and diameter; no other circle is drawn.
    pub holes: Vec<[f64; 3]>,
    /// How many regions the lines close: 1 for an outline, 3 for a house of
    /// three rooms drawn as single lines.
    pub regions: Option<usize>,
    /// How many corners the outline turns at, for a shape whose sizes do not
    /// say where each is: 6 for an L, which a rectangle of its size is not.
    pub turns: Option<usize>,
    /// How many openings the lines leave: each two loose ends.
    pub openings: Option<usize>,
    /// Sizes the request asks to be dimensioned, each read by a dimension.
    pub dimensions: Vec<f64>,
    /// How exact a size is: looser where feet and inches are converted.
    pub within: f64,
    /// Two pixels of the image and the points they show, from the outline's
    /// lower left corner; none where the request wants no image under it.
    pub marks: Vec<[f64; 4]>,
}

/// Numbers, `N` to a row.
fn rows<const N: usize>(value: &Value, key: &str) -> Result<Vec<[f64; N]>, String> {
    let Some(rows) = value.get(key) else {
        return Ok(Vec::new());
    };
    serde_json::from_value::<Vec<Vec<f64>>>(rows.clone())
        .ok()
        .and_then(|rows| {
            rows.into_iter()
                .map(|row| row.try_into().ok())
                .collect::<Option<_>>()
        })
        .ok_or_else(|| format!("`{key}` is rows of {N} numbers"))
}

impl TracedWanted {
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        let count = |key: &str| value[key].as_u64().map(|n| n as usize);
        let marks = rows::<4>(value, "marks")?;
        if !matches!(marks.len(), 0 | 2) {
            return Err("`marks` are two, or none".to_owned());
        }
        Ok(Self {
            size: serde_json::from_value(value["size"].clone())
                .map_err(|_| "`size` is a width and a height".to_owned())?,
            corners: rows(value, "corners")?,
            holes: rows(value, "holes")?,
            regions: count("regions"),
            turns: count("turns"),
            openings: count("openings"),
            dimensions: value["dimensions"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default(),
            within: value["within"].as_f64().unwrap_or(EXACT),
            marks,
        })
    }

    /// The first of the four scores `drawing` misses, said; `None` when it
    /// has everything.
    pub(crate) fn missed(&self, drawing: &Drawing) -> Option<String> {
        let tables = drawing.tables();
        let mut drawn: Vec<Primitive> = Vec::new();
        let mut dimensions: Vec<f64> = Vec::new();
        let mut images: Vec<(&ImageEntity, i16)> = Vec::new();
        let mut lowest = i16::MAX;
        for (id, entity) in drawing.entities() {
            let order = drawing.record(id).map_or(0, |r| r.order);
            if let Entity::Image(image) = entity {
                images.push((image, order));
                continue;
            }
            lowest = lowest.min(order);
            match entity {
                Entity::Dimension(d) => {
                    dimensions.push(d.value() * tables.dim_style(d.style).linear_factor);
                }
                Entity::Line(_)
                | Entity::Polyline(_)
                | Entity::Circle(_)
                | Entity::Arc(_)
                | Entity::BlockRef(_) => drawn.extend(entity.primitives(tables)),
                _ => {}
            }
        }
        let boxed = drawn
            .iter()
            .map(Primitive::bounds)
            .reduce(|a, b| a.union(&b));
        let Some(boxed) = boxed else {
            return Some("sizes: nothing is drawn".to_owned());
        };
        let from = boxed.min();
        let near = |a: f64, b: f64| (a - b).abs() <= self.within;

        // 1. Sizes: the outline's, and each corner where the sizes put it.
        let size = boxed.max() - from;
        if !near(size.x, self.size[0]) || !near(size.y, self.size[1]) {
            return Some(format!(
                "sizes: the outline is {:.2} × {:.2}, not {} × {}",
                size.x, size.y, self.size[0], self.size[1]
            ));
        }
        let network = Network::of(&drawn, self.within);
        for [x, y] in &self.corners {
            let corner = from + Vec2::new(*x, *y);
            if !network
                .points
                .iter()
                .any(|p| near(p.x, corner.x) && near(p.y, corner.y))
            {
                return Some(format!("sizes: no corner at {x}, {y} of the outline"));
            }
        }
        let holes: Vec<(Vec2, f64)> = drawn
            .iter()
            .filter_map(|p| match p {
                Primitive::Circle(c) => Some((c.center - from, 2.0 * c.radius)),
                _ => None,
            })
            .collect();
        for [x, y, diameter] in &self.holes {
            if !holes
                .iter()
                .any(|(at, d)| near(at.x, *x) && near(at.y, *y) && near(*d, *diameter))
            {
                return Some(format!("sizes: no hole of {diameter} at {x}, {y}"));
            }
        }

        // 2. Structure: what the lines close and leave open.
        if holes.len() != self.holes.len() {
            return Some(format!(
                "structure: {} circles, not {}",
                holes.len(),
                self.holes.len()
            ));
        }
        if let Some(wanted) = self.regions
            && network.regions() != wanted
        {
            return Some(format!(
                "structure: the lines close {} regions, not {wanted}",
                network.regions()
            ));
        }
        if let Some(wanted) = self.turns
            && network.turns(self.within) != wanted
        {
            return Some(format!(
                "structure: the outline turns at {} corners, not {wanted}",
                network.turns(self.within)
            ));
        }
        if let Some(wanted) = self.openings
            && network.loose_ends() != 2 * wanted
        {
            return Some(format!(
                "structure: {} loose ends, not the {} of {wanted} openings",
                network.loose_ends(),
                2 * wanted
            ));
        }

        // 3. Dimensions, where the request asks for them.
        for wanted in &self.dimensions {
            if !dimensions.iter().any(|shown| near(*shown, *wanted)) {
                return Some(format!("dimensions: {wanted} is not dimensioned"));
            }
        }

        // 4. Placement: the image once, beneath the drawing, its marks near
        // the points they show; or not there at all.
        let [(image, order)] = images[..] else {
            return (!(images.is_empty() && self.marks.is_empty())).then(|| {
                format!(
                    "placement: {} images lie under the drawing, not {}",
                    images.len(),
                    usize::from(!self.marks.is_empty())
                )
            });
        };
        if self.marks.is_empty() {
            return Some("placement: an image under a drawing that wants none".to_owned());
        }
        if order >= lowest {
            return Some("placement: the image does not lie beneath the drawing".to_owned());
        }
        let shows = |x: f64, y: f64| {
            image.insertion + image.u * x + image.v * (f64::from(image.pixels[1]) - y)
        };
        let out = self
            .marks
            .iter()
            .map(|[px, py, x, y]| {
                shows(*px, *py).distance_to(from + Vec2::new(*x, *y)) / image.across().length()
            })
            .fold(0.0, f64::max);
        (out > PLACEMENT).then(|| {
            format!(
                "placement: the image is {:.1}% of its width out, more than {:.0}%",
                100.0 * out,
                100.0 * PLACEMENT
            )
        })
    }
}

/// How far `b` turns from `a`: the area the two span.
fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// The lines and arcs drawn, as the points where they end, meet, or cross
/// and the pieces between them: what they close and what they leave open
/// does not depend on how they were drawn — one polyline or six lines, a
/// wall ending on another or crossing it.
struct Network {
    points: Vec<Point2>,
    pieces: std::collections::BTreeSet<(usize, usize)>,
    /// Arcs, kept apart: two may join the same points as a line does.
    arcs: Vec<(usize, usize)>,
}

impl Network {
    /// `drawn` as a network, points within `near` of each other the same.
    fn of(drawn: &[Primitive], near: f64) -> Self {
        let mut points: Vec<Point2> = Vec::new();
        let mut at = |p: Point2| {
            points
                .iter()
                .position(|q| q.distance_to(p) <= near)
                .unwrap_or_else(|| {
                    points.push(p);
                    points.len() - 1
                })
        };
        let segments: Vec<(Point2, Point2)> = drawn
            .iter()
            .filter_map(|p| match p {
                Primitive::Segment(s) => Some((s.start, s.end)),
                _ => None,
            })
            .collect();
        let mut pieces = std::collections::BTreeSet::new();
        for &(a, b) in &segments {
            let along = b - a;
            let length = along.length();
            if length <= near {
                continue;
            }
            // Where others end on it or cross it, in order along it.
            let mut stops = vec![(0.0, a), (length, b)];
            for &(c, d) in &segments {
                for p in [c, d] {
                    let t = (p - a).dot(along) / length;
                    let off = cross(p - a, along).abs() / length;
                    if off <= near && t > 0.0 && t < length {
                        stops.push((t, p));
                    }
                }
                let across = d - c;
                let turn = cross(along, across);
                if turn.abs() > 1e-9 * length * across.length() {
                    let t = cross(c - a, across) / turn;
                    let u = cross(c - a, along) / turn;
                    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                        stops.push((t * length, a + along * t));
                    }
                }
            }
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            let ends: Vec<usize> = stops.into_iter().map(|(_, p)| at(p)).collect();
            for pair in ends.windows(2) {
                if pair[0] != pair[1] {
                    pieces.insert((pair[0].min(pair[1]), pair[0].max(pair[1])));
                }
            }
        }
        let arcs = drawn
            .iter()
            .filter_map(|p| match p {
                Primitive::Arc(a) => Some((at(a.start_point()), at(a.end_point()))),
                _ => None,
            })
            .collect();
        Self {
            points,
            pieces,
            arcs,
        }
    }

    fn joins(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.pieces.iter().chain(&self.arcs).copied()
    }

    /// How many regions it closes: Euler's formula, the pieces less the
    /// points plus the parts it falls into.
    fn regions(&self) -> usize {
        let mut part: Vec<usize> = (0..self.points.len()).collect();
        let mut parts = part.len();
        for (a, b) in self.joins() {
            let (from, to) = (part[a], part[b]);
            if from != to {
                parts -= 1;
                for p in &mut part {
                    if *p == from {
                        *p = to;
                    }
                }
            }
        }
        self.joins().count() + parts - self.points.len()
    }

    /// How many points two lines meet at and turn: not where one goes
    /// straight on, a line drawn in two pieces, by more than `near`.
    fn turns(&self, near: f64) -> usize {
        (0..self.points.len())
            .filter(|&at| {
                let ends: Vec<Vec2> = self
                    .pieces
                    .iter()
                    .filter(|(a, b)| *a == at || *b == at)
                    .map(|(a, b)| self.points[a + b - at] - self.points[at])
                    .collect();
                let [a, b] = ends[..] else { return false };
                cross(a, b).abs() / (a - b).length() > near
            })
            .count()
    }

    /// How many points only one piece reaches.
    fn loose_ends(&self) -> usize {
        let mut reached = vec![0usize; self.points.len()];
        for (a, b) in self.joins() {
            reached[a] += 1;
            reached[b] += 1;
        }
        reached.iter().filter(|n| **n == 1).count()
    }
}
