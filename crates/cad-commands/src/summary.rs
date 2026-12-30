//! What the Properties panel shows about the selection (#141): how many
//! objects of which kinds, the properties they share, and — for one object
//! — its defining geometry. Computed here, in Rust, and bounded in size:
//! a selection of a hundred thousand objects is four counts and four
//! values, never a hundred thousand records (ADR-0002 §5).

use std::f64::consts::TAU;

use cad_core::{LengthUnit, Point2};
use cad_document::{Drawing, Entity, LayoutId, Properties, ViewportEntity};

use crate::Selection;

/// The kinds an entity can be, in the order they are listed.
const KINDS: [(&str, &str); 20] = [
    ("line", "lines"),
    ("circle", "circles"),
    ("arc", "arcs"),
    ("ellipse", "ellipses"),
    ("spline", "splines"),
    ("polyline", "polylines"),
    ("text", "texts"),
    ("multiline text", "multiline texts"),
    ("attribute definition", "attribute definitions"),
    ("block reference", "block references"),
    ("dimension", "dimensions"),
    ("hatch", "hatches"),
    ("viewport", "viewports"),
    ("point", "points"),
    ("leader", "leaders"),
    ("construction line", "construction lines"),
    ("ray", "rays"),
    ("wipeout", "wipeouts"),
    ("multileader", "multileaders"),
    ("image", "images"),
];

/// The kind named by `name` — singular or plural, any case — if any.
pub(crate) fn kind_named(name: &str) -> Option<usize> {
    let name = name.trim();
    KINDS
        .iter()
        .position(|(one, many)| one.eq_ignore_ascii_case(name) || many.eq_ignore_ascii_case(name))
}

/// The kinds, singular, for a message that lists them.
pub(crate) fn kind_names() -> Vec<&'static str> {
    KINDS.iter().map(|(one, _)| *one).collect()
}

pub(crate) fn kind_index(entity: &Entity) -> usize {
    match entity {
        Entity::Line(_) => 0,
        Entity::Circle(_) => 1,
        Entity::Arc(_) => 2,
        Entity::Ellipse(_) => 3,
        Entity::Spline(_) => 4,
        Entity::Polyline(_) => 5,
        Entity::Text(_) => 6,
        Entity::MText(_) => 7,
        Entity::AttributeDefinition(_) => 8,
        Entity::BlockRef(_) => 9,
        Entity::Dimension(_) => 10,
        Entity::Hatch(_) => 11,
        Entity::Viewport(_) => 12,
        Entity::Point(_) => 13,
        Entity::Leader(_) => 14,
        Entity::XLine(_) => 15,
        Entity::Ray(_) => 16,
        Entity::Wipeout(_) => 17,
        Entity::MLeader(_) => 18,
        Entity::Image(_) => 19,
    }
}

/// The selection as the Properties panel shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionSummary {
    /// Objects selected.
    pub count: usize,
    /// How many of each kind present: `("line", 3)`, `("circles", 2)`,
    /// in a fixed order, the word already plural where it should be.
    pub kinds: Vec<(String, usize)>,
    /// The layer every selected object is on, or `None` when they differ.
    pub layer: Option<String>,
    /// The colour they all have — `ByLayer`, `red`, `42` — or `None`.
    pub color: Option<String>,
    /// The linetype they all have, by name, or `None`.
    pub linetype: Option<String>,
    /// The lineweight they all have — `ByLayer`, `0.25 mm` — or `None`.
    pub lineweight: Option<String>,
    /// For one object, what defines it, as label and value, read only.
    pub geometry: Vec<(String, String)>,
    /// How the objects were selected — "window", "fence", "quick select" —
    /// or empty (#185).
    pub method: String,
    /// The groups the selected objects are in, by name, in the order they
    /// were made (#214).
    pub groups: Vec<String>,
}

impl SelectionSummary {
    /// Summarises `selection` against `drawing`. Selected IDs that are not
    /// in the drawing — there should be none — are passed over.
    pub fn of(drawing: &Drawing, selection: &Selection) -> Self {
        let mut counts = [0usize; KINDS.len()];
        let mut common: Option<Common> = None;
        let mut only: Option<(&Entity, LayoutId)> = None;
        let mut count = 0;
        // Each group once, not each selected object's groups (#614).
        let groups: std::collections::BTreeMap<_, _> = drawing
            .groups()
            .iter()
            .filter(|(_, group)| group.members.iter().any(|m| selection.contains(*m)))
            .map(|(id, group)| (id, group.name.clone()))
            .collect();
        for id in selection.iter() {
            let Some(entity) = drawing.entity(id) else {
                continue;
            };
            let properties = drawing.properties(id).unwrap_or_default();
            counts[kind_index(entity)] += 1;
            count += 1;
            only = (count == 1).then(|| (entity, drawing.space_of(id).unwrap_or(LayoutId::MODEL)));
            common = Some(match common {
                None => Common::of(drawing, properties),
                Some(so_far) => so_far.narrowed(Common::of(drawing, properties)),
            });
        }
        let kinds = KINDS
            .iter()
            .zip(counts)
            .filter(|(_, count)| *count > 0)
            .map(|((one, many), count)| ((if count == 1 { *one } else { *many }).to_owned(), count))
            .collect();
        let common = common.unwrap_or_default();
        Self {
            count,
            kinds,
            layer: common.layer,
            color: common.color,
            linetype: common.linetype,
            lineweight: common.lineweight,
            geometry: only
                .map(|(entity, space)| geometry_of(entity, space, drawing))
                .unwrap_or_default(),
            method: selection.method().describe().to_owned(),
            groups: groups.into_values().collect(),
        }
    }

    /// "3 objects: 2 lines, 1 circle", or "No selection".
    pub fn headline(&self) -> String {
        if self.count == 0 {
            return "No selection".to_owned();
        }
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .map(|(kind, count)| format!("{count} {kind}"))
            .collect();
        if self.kinds.len() == 1 {
            return kinds[0].clone();
        }
        format!("{} objects: {}", self.count, kinds.join(", "))
    }
}

/// The properties a set of objects shares, each `None` once they differ.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Common {
    layer: Option<String>,
    color: Option<String>,
    linetype: Option<String>,
    lineweight: Option<String>,
}

impl Common {
    fn of(drawing: &Drawing, properties: Properties) -> Self {
        Self {
            layer: drawing
                .layers()
                .get(properties.layer)
                .map(|layer| layer.name.clone()),
            color: Some(properties.color.describe()),
            linetype: Some(properties.linetype.describe(drawing.linetypes())),
            lineweight: Some(properties.lineweight.describe()),
        }
    }

    fn narrowed(self, other: Self) -> Self {
        let same = |a: Option<String>, b: Option<String>| if a == b { a } else { None };
        Self {
            layer: same(self.layer, other.layer),
            color: same(self.color, other.color),
            linetype: same(self.linetype, other.linetype),
            lineweight: same(self.lineweight, other.lineweight),
        }
    }
}

/// Four decimals, like the status bar's readout. A value that rounds to
/// zero is `0.0000`, never `-0.0000` (#377).
pub(crate) fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_owned(),
        _ => text,
    }
}

pub(crate) fn point(point: Point2) -> String {
    format!("{}, {}", number(point.x), number(point.y))
}

pub(crate) fn degrees(radians: f64) -> String {
    format!("{}°", number(radians.to_degrees()))
}

/// A direction, in [0°, 360°) as shown: wrapped, rounded, and a direction
/// a hair below +X — which rounds to 360 — shown as the 0 it is (#377).
pub(crate) fn direction(radians: f64) -> String {
    let text = number(radians.to_degrees().rem_euclid(360.0));
    if text == number(360.0) {
        format!("{}°", number(0.0))
    } else {
        format!("{text}°")
    }
}

/// The scale a viewport on the paper of `space` shows the model at, as a
/// drafter writes it: paper to real, `1:50`. The viewport's own number is
/// of paper units to a model unit (ADR-0030), the same only where both are
/// in one unit; a unitless model is taken in millimetres (ADR-0027).
pub(crate) fn viewport_scale(
    viewport: &ViewportEntity,
    space: LayoutId,
    drawing: &Drawing,
) -> String {
    let unit = |space| drawing.unit_in(space).unwrap_or(LengthUnit::Millimetres);
    crate::compose::ratio_text(unit(space).convert(viewport.scale, unit(LayoutId::MODEL)))
}

/// What defines one entity, which is in `space`, as the panel lists it.
pub(crate) fn geometry_of(
    entity: &Entity,
    space: LayoutId,
    drawing: &Drawing,
) -> Vec<(String, String)> {
    let row = |label: &str, value: String| (label.to_owned(), value);
    match entity {
        Entity::Line(line) => {
            let delta = line.end - line.start;
            vec![
                row("Start", point(line.start)),
                row("End", point(line.end)),
                row("Length", number(delta.length())),
                row("Angle", direction(delta.y.atan2(delta.x))),
            ]
        }
        Entity::Circle(circle) => vec![
            row("Centre", point(circle.center)),
            row("Radius", number(circle.radius)),
            row("Diameter", number(2.0 * circle.radius)),
            row("Circumference", number(TAU * circle.radius)),
        ],
        Entity::Arc(arc) => {
            let geometry = arc.arc();
            vec![
                row("Centre", point(arc.center)),
                row("Radius", number(arc.radius)),
                // The directions from the centre to each end (#377).
                row("Start angle", direction(arc.start_angle)),
                row("End angle", direction(arc.end_angle)),
                row("Arc length", number(geometry.radius * geometry.sweep)),
            ]
        }
        Entity::Ellipse(entity) => {
            let ellipse = entity.ellipse();
            let major = ellipse.major.length();
            let mut rows = vec![
                row("Centre", point(entity.center)),
                row("Major axis", number(2.0 * major)),
                row("Minor axis", number(2.0 * major * entity.ratio)),
                row("Ratio", number(entity.ratio)),
                row(
                    "Rotation",
                    direction(ellipse.major.y.atan2(ellipse.major.x)),
                ),
            ];
            if !ellipse.is_full() {
                rows.push(row("Start parameter", degrees(ellipse.start)));
                rows.push(row("End parameter", degrees(ellipse.end())));
            }
            rows
        }
        Entity::Spline(spline) => {
            let length: f64 = spline
                .spline()
                .segments()
                .iter()
                .map(|segment| segment.length())
                .sum();
            vec![
                row("Degree", spline.degree.to_string()),
                row("Control points", spline.control.len().to_string()),
                row("Fit points", spline.fit.len().to_string()),
                row(
                    "Closed",
                    (if spline.is_closed() { "Yes" } else { "No" }).to_owned(),
                ),
                row("Length", number(length)),
            ]
        }
        Entity::Polyline(polyline) => {
            let length: f64 = polyline
                .primitives()
                .map(|primitive| match primitive {
                    cad_geometry::Primitive::Segment(segment) => segment.length(),
                    cad_geometry::Primitive::Arc(arc) => arc.radius * arc.sweep,
                    cad_geometry::Primitive::Circle(circle) => TAU * circle.radius,
                })
                .sum();
            let mut rows = vec![
                row("Vertices", polyline.vertices.len().to_string()),
                row(
                    "Closed",
                    (if polyline.closed { "Yes" } else { "No" }).to_owned(),
                ),
                row("Length", number(length)),
            ];
            if polyline.width() > 0.0 {
                rows.push(row("Width", number(polyline.width())));
            }
            rows
        }
        Entity::Text(text) => vec![
            row("Contents", text.content.clone()),
            row("Insertion", point(text.insertion)),
            row("Height", number(text.height)),
            row("Rotation", degrees(text.rotation)),
            row("Justification", text.justification.label().to_owned()),
            row("Width", number(text.width())),
        ],
        Entity::MText(text) => vec![
            row("Contents", text.content.replace('\n', " ⏎ ")),
            row("Insertion", point(text.insertion)),
            row("Height", number(text.height)),
            row("Width", number(text.width)),
            row("Rotation", degrees(text.rotation)),
            row("Lines", text.lines().len().to_string()),
        ],
        Entity::Viewport(viewport) => vec![
            row("Centre", point(viewport.center)),
            row("Width", number(viewport.width)),
            row("Height", number(viewport.height)),
            row("View centre", point(viewport.view_center)),
            row("Scale", viewport_scale(viewport, space, drawing)),
            row("On", if viewport.on { "yes" } else { "no" }.to_owned()),
        ],
        Entity::Point(place) => vec![row("Position", point(place.position))],
        Entity::Wipeout(wipeout) => vec![
            row("Vertices", wipeout.vertices.len().to_string()),
            row(
                "Area",
                number(cad_geometry::signed_area(&wipeout.vertices).abs()),
            ),
            row(
                "Frame",
                if drawing.settings().wipeout_frame {
                    "shown"
                } else {
                    "hidden"
                }
                .to_owned(),
            ),
        ],
        Entity::Image(image) => {
            let def = drawing.image_defs().get(image.def);
            let size = |v: cad_core::Vec2| number(v.length());
            vec![
                row(
                    "Picture",
                    def.map_or("(missing)", |d| d.name.as_str()).to_owned(),
                ),
                row(
                    "Pixels",
                    format!("{} × {}", image.pixels[0], image.pixels[1]),
                ),
                row("Insertion", point(image.insertion)),
                row("Width", size(image.across())),
                row("Height", size(image.up())),
                row("Rotation", direction(image.u.y.atan2(image.u.x))),
                row("Fade", format!("{}%", image.fade)),
                row(
                    "Frame",
                    if drawing.settings().image_frame {
                        "shown"
                    } else {
                        "hidden"
                    }
                    .to_owned(),
                ),
            ]
        }
        Entity::XLine(line) => vec![
            row("Base point", point(line.base)),
            row("Angle", direction(line.direction.y.atan2(line.direction.x))),
        ],
        Entity::Ray(ray) => vec![
            row("Start", point(ray.start)),
            row("Angle", direction(ray.direction.y.atan2(ray.direction.x))),
        ],
        Entity::MLeader(mleader) => {
            let style = drawing.tables().mleader_style(mleader.style);
            vec![
                row("Leaders", mleader.leaders.len().to_string()),
                row("Landing", point(mleader.landing)),
                row(
                    "Note",
                    match &mleader.content {
                        cad_document::MLeaderContent::Text(text) => text.clone(),
                        cad_document::MLeaderContent::Block { block, .. } => drawing
                            .blocks()
                            .get(*block)
                            .map_or_else(|| "(block)".to_owned(), |b| format!("block {}", b.name)),
                        cad_document::MLeaderContent::None => "(none)".to_owned(),
                    },
                ),
                row("Style", style.name.clone()),
            ]
        }
        Entity::Leader(leader) => {
            let style = drawing.tables().dim_style(leader.style);
            vec![
                row("Vertices", leader.vertices.len().to_string()),
                row("Start", point(leader.vertices[0])),
                row(
                    "Text",
                    leader.text.clone().unwrap_or_else(|| "(none)".to_owned()),
                ),
                row("Style", style.name.clone()),
            ]
        }
        Entity::Hatch(hatch) => {
            let mut rows = vec![row("Pattern", hatch.style.name().to_owned())];
            if let cad_document::HatchStyle::Pattern { angle, scale, .. } = &hatch.style {
                rows.push(row("Angle", degrees(*angle)));
                rows.push(row("Scale", number(*scale)));
            }
            rows.push(row("Loops", hatch.loops.len().to_string()));
            rows.push(row("Area", number(hatch.area())));
            rows
        }
        Entity::Dimension(dimension) => {
            let style = drawing.tables().dim_style(dimension.style);
            let value = dimension.value();
            vec![
                row("Kind", {
                    let mut kind = dimension.measure.kind().to_owned();
                    kind[..1].make_ascii_uppercase();
                    kind
                }),
                row(
                    "Value",
                    if matches!(dimension.measure, cad_document::Measure::Angular { .. }) {
                        degrees(value.to_radians())
                    } else {
                        number(value)
                    },
                ),
                row("Text", {
                    let words = dimension.content(style);
                    if words.is_empty() {
                        "None".to_owned()
                    } else {
                        words
                    }
                }),
                row("Style", style.name.clone()),
            ]
        }
        Entity::AttributeDefinition(definition) => vec![
            row("Tag", definition.tag.clone()),
            row("Prompt", definition.prompt.clone()),
            row("Default", definition.text.content.clone()),
            row("Insertion", point(definition.text.insertion)),
            row("Height", number(definition.text.height)),
        ],
        Entity::BlockRef(reference) => vec![
            row(
                "Block",
                drawing
                    .blocks()
                    .get(reference.block)
                    .map_or_else(|| reference.block.to_string(), |block| block.name.clone()),
            ),
            row("Insertion", point(reference.insertion)),
            row("Scale", number(reference.scale)),
            row("Rotation", degrees(reference.rotation)),
            row(
                "Mirrored",
                (if reference.mirrored { "Yes" } else { "No" }).to_owned(),
            ),
        ]
        .into_iter()
        .chain(
            drawing
                .blocks()
                .get(reference.block)
                .into_iter()
                .flat_map(|block| block.attribute_definitions().cloned().collect::<Vec<_>>())
                .map(|definition| {
                    let value = reference
                        .attribute(&definition.tag)
                        .unwrap_or(&definition.text.content)
                        .to_owned();
                    (definition.tag.clone(), value)
                }),
        )
        .collect(),
    }
}

#[cfg(test)]
mod tests {
    use cad_document::{ArcEntity, CircleEntity, Color, LineEntity, PolylineEntity};

    use super::*;

    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }

    /// #377: a direction a hair below +X is 0°, not 360°, and a
    /// coordinate a hair below zero is 0.0000, not -0.0000.
    #[test]
    fn a_hair_below_zero_reads_as_zero() {
        assert_eq!(number(-1e-10), "0.0000");
        assert_eq!(number(-0.0), "0.0000");
        assert_eq!(
            number(-0.00005),
            "-0.0001",
            "what rounds to a digit keeps its sign"
        );
        assert_eq!(direction(-1e-10), "0.0000°");
        assert_eq!(direction((359.99996f64).to_radians()), "0.0000°");
        assert_eq!(direction((359.9999f64).to_radians()), "359.9999°");
        assert_eq!(direction(-std::f64::consts::FRAC_PI_2), "270.0000°");
        let drawing = Drawing::new();
        let line = Entity::Line(LineEntity::new(p(0.0, 0.0), p(100.0, -1e-10)));
        // An arc's ends are directions from its centre: one a hair below
        // +X, as ROTATE or MIRROR may leave it, reads 0.
        let arc = Entity::Arc(ArcEntity::new(
            p(0.0, 0.0),
            10.0,
            std::f64::consts::TAU - 1e-12,
            std::f64::consts::FRAC_PI_2,
        ));
        let rows = geometry_of(&arc, LayoutId::MODEL, &drawing);
        let angle = |label: &str| {
            rows.iter()
                .find(|(l, _)| l == label)
                .map(|(_, v)| v.clone())
                .unwrap()
        };
        assert_eq!(angle("Start angle"), "0.0000°");
        assert_eq!(angle("End angle"), "90.0000°");
        assert_eq!(
            geometry_of(&line, LayoutId::MODEL, &drawing),
            vec![
                ("Start".to_owned(), "0.0000, 0.0000".to_owned()),
                ("End".to_owned(), "100.0000, 0.0000".to_owned()),
                ("Length".to_owned(), "100.0000".to_owned()),
                ("Angle".to_owned(), "0.0000°".to_owned()),
            ]
        );
    }

    fn drawing() -> (Drawing, Vec<cad_core::EntityId>) {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let ids = vec![
            tx.insert(LineEntity::new(p(0.0, 0.0), p(30.0, 40.0)))
                .unwrap(),
            tx.insert(LineEntity::new(p(0.0, 0.0), p(-10.0, 0.0)))
                .unwrap(),
            tx.insert(CircleEntity::new(p(1.0, 2.0), 5.0)).unwrap(),
            tx.insert(ArcEntity::new(
                p(0.0, 0.0),
                10.0,
                0.0,
                std::f64::consts::FRAC_PI_2,
            ))
            .unwrap(),
            tx.insert(PolylineEntity::with_bulges(
                vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 4.0), p(0.0, 4.0)],
                vec![0.0, 1.0, 0.0, 1.0],
                true,
            ))
            .unwrap(),
        ];
        tx.commit();
        (drawing, ids)
    }

    #[test]
    fn nothing_selected_is_an_empty_summary() {
        let (drawing, _) = drawing();
        let summary = SelectionSummary::of(&drawing, &Selection::default());
        assert_eq!(summary, SelectionSummary::default());
        assert_eq!(summary.headline(), "No selection");
    }

    #[test]
    fn one_object_shows_its_properties_and_its_geometry() {
        let (drawing, ids) = drawing();
        let mut selection = Selection::default();
        selection.add(ids[0]);
        let summary = SelectionSummary::of(&drawing, &selection);
        assert_eq!(summary.count, 1);
        assert_eq!(summary.kinds, vec![("line".to_owned(), 1)]);
        assert_eq!(summary.headline(), "1 line");
        assert_eq!(summary.layer.as_deref(), Some("0"));
        assert_eq!(summary.color.as_deref(), Some("ByLayer"));
        assert_eq!(summary.linetype.as_deref(), Some("ByLayer"));
        assert_eq!(summary.lineweight.as_deref(), Some("ByLayer"));
        assert_eq!(
            summary.geometry,
            vec![
                ("Start".to_owned(), "0.0000, 0.0000".to_owned()),
                ("End".to_owned(), "30.0000, 40.0000".to_owned()),
                ("Length".to_owned(), "50.0000".to_owned()),
                ("Angle".to_owned(), "53.1301°".to_owned()),
            ]
        );

        selection.replace_with(ids[1]);
        let left = SelectionSummary::of(&drawing, &selection);
        assert_eq!(left.geometry[3].1, "180.0000°", "angles are in [0, 360)");

        selection.replace_with(ids[2]);
        let circle = SelectionSummary::of(&drawing, &selection);
        assert_eq!(circle.headline(), "1 circle");
        assert_eq!(
            circle.geometry[1],
            ("Radius".to_owned(), "5.0000".to_owned())
        );
        assert_eq!(
            circle.geometry[2],
            ("Diameter".to_owned(), "10.0000".to_owned())
        );

        selection.replace_with(ids[3]);
        let arc = SelectionSummary::of(&drawing, &selection);
        assert_eq!(
            arc.geometry[2],
            ("Start angle".to_owned(), "0.0000°".to_owned())
        );
        assert_eq!(
            arc.geometry[3],
            ("End angle".to_owned(), "90.0000°".to_owned())
        );
        assert_eq!(
            arc.geometry[4],
            ("Arc length".to_owned(), "15.7080".to_owned())
        );

        selection.replace_with(ids[4]);
        let slot = SelectionSummary::of(&drawing, &selection);
        assert_eq!(slot.geometry[0], ("Vertices".to_owned(), "4".to_owned()));
        assert_eq!(slot.geometry[1], ("Closed".to_owned(), "Yes".to_owned()));
        // Two sides of 10 and two half circles of radius 2.
        assert_eq!(
            slot.geometry[2],
            ("Length".to_owned(), "32.5664".to_owned())
        );
    }

    #[test]
    fn several_objects_show_what_they_share_and_no_geometry() {
        let (mut drawing, ids) = drawing();
        let mut tx = drawing.transaction();
        tx.set_properties(
            ids[1],
            Properties {
                color: Color::Index(1),
                ..Properties::default()
            },
        )
        .unwrap();
        tx.commit();
        let mut selection = Selection::default();
        for id in &ids {
            selection.add(*id);
        }
        let summary = SelectionSummary::of(&drawing, &selection);
        assert_eq!(summary.count, 5);
        assert_eq!(
            summary.kinds,
            vec![
                ("lines".to_owned(), 2),
                ("circle".to_owned(), 1),
                ("arc".to_owned(), 1),
                ("polyline".to_owned(), 1),
            ]
        );
        assert_eq!(
            summary.headline(),
            "5 objects: 2 lines, 1 circle, 1 arc, 1 polyline"
        );
        assert_eq!(summary.layer.as_deref(), Some("0"), "all on layer 0");
        assert_eq!(summary.color, None, "one is red");
        assert_eq!(summary.linetype.as_deref(), Some("ByLayer"));
        assert!(summary.geometry.is_empty());
    }

    /// The summary is bounded: a selection of many objects is a few counts
    /// and a few strings.
    #[test]
    fn the_summary_does_not_grow_with_the_selection() {
        let lines = (0..10_000)
            .map(|i| Entity::Line(LineEntity::new(p(f64::from(i), 0.0), p(f64::from(i), 1.0))));
        let drawing = Drawing::from_entities(lines);
        let mut selection = Selection::default();
        for (id, _) in drawing.entities() {
            selection.add(id);
        }
        let summary = SelectionSummary::of(&drawing, &selection);
        assert_eq!(summary.count, 10_000);
        assert_eq!(summary.kinds, vec![("lines".to_owned(), 10_000)]);
        assert_eq!(summary.headline(), "10000 lines");
        assert!(summary.geometry.is_empty());
    }
}

/// The most selected objects a request to the AI may describe (ADR-0037):
/// the service refuses more.
pub const AI_CONTEXT_LIMIT: usize = 500;

/// The most vertices of one polyline a request describes.
pub const AI_CONTEXT_VERTICES: usize = 64;

/// What a request to the AI may carry with the user's consent (ADR-0037,
/// #260): the selected objects as the Properties panel describes them,
/// with the IDs an intent refers to them by, the layers by name, and the
/// unit of the space they are in. Shown to the user before it is sent; never kept by the service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiContext {
    pub unit: Option<&'static str>,
    pub layers: Vec<String>,
    pub objects: Vec<AiObject>,
    /// The parameters — dimensional constraints — on the objects listed,
    /// by name: `d1 = 120: horizontal distance, id 1 start to id 1 end`.
    pub parameters: Vec<String>,
    /// Objects selected beyond `AI_CONTEXT_LIMIT`, left out.
    pub left_out: usize,
    /// The groups any listed object belongs to (#325): a floor plan
    /// accepted is one, its description holding the brief it was made
    /// from, so a request can revise it.
    pub groups: Vec<AiGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiGroup {
    pub name: String,
    /// What the drafter — or the command that made it — wrote about it.
    pub description: String,
    /// How many objects it has, listed or not.
    pub members: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiObject {
    pub id: u64,
    pub kind: &'static str,
    /// `start 0,0; end 100,0; length 100; angle 0°`.
    pub geometry: String,
    pub layer: Option<String>,
}

impl AiContext {
    /// The context of `selection` in `drawing`.
    pub fn of(
        drawing: &Drawing,
        selection: &crate::Selection,
        space: cad_document::LayoutId,
    ) -> Self {
        let mut ids: Vec<cad_core::EntityId> = selection.iter().collect();
        ids.sort_unstable();
        let left_out = ids.len().saturating_sub(AI_CONTEXT_LIMIT);
        let objects: Vec<AiObject> = ids
            .into_iter()
            .take(AI_CONTEXT_LIMIT)
            .filter_map(|id| {
                let entity = drawing.entity(id)?;
                let within = drawing.space_of(id)?;
                let mut geometry = geometry_of(entity, within, drawing)
                    .into_iter()
                    .map(|(label, value)| format!("{} {value}", label.to_lowercase()))
                    .collect::<Vec<_>>()
                    .join("; ");
                // The panel counts a polyline's vertices; an edit needs them.
                if let Entity::Polyline(polyline) = entity {
                    let listed: Vec<String> = polyline
                        .vertices
                        .iter()
                        .take(AI_CONTEXT_VERTICES)
                        .enumerate()
                        .map(|(index, vertex)| {
                            let bulge = polyline.bulge(index);
                            if bulge == 0.0 {
                                format!("({})", point(*vertex))
                            } else {
                                format!("({}) bulge {}", point(*vertex), number(bulge))
                            }
                        })
                        .collect();
                    geometry.push_str(&format!("; points {}", listed.join(", ")));
                    if polyline.vertices.len() > AI_CONTEXT_VERTICES {
                        geometry.push_str(&format!(
                            "; and {} more vertices",
                            polyline.vertices.len() - AI_CONTEXT_VERTICES
                        ));
                    }
                }
                let layer = drawing
                    .properties(id)
                    .and_then(|p| drawing.layers().get(p.layer))
                    .map(|layer| layer.name.clone());
                Some(AiObject {
                    id: id.raw(),
                    kind: KINDS[kind_index(entity)].0,
                    geometry,
                    layer,
                })
            })
            .collect();
        let listed: Vec<u64> = objects.iter().map(|object| object.id).collect();
        let mut seen = std::collections::BTreeSet::new();
        let groups: Vec<AiGroup> = listed
            .iter()
            .flat_map(|&id| drawing.groups_of(cad_core::EntityId::from_raw(id)))
            .filter(|(id, _)| seen.insert(*id))
            .map(|(_, group)| AiGroup {
                name: group.name.clone(),
                description: crate::floorplan::for_the_ai(&group.description),
                members: group.members.len(),
            })
            .collect();
        let mut parameters: Vec<(String, String)> = drawing
            .constraints()
            .iter()
            .filter(|(_, c)| c.kind.is_dimensional())
            .filter(|(_, c)| {
                c.references
                    .iter()
                    .any(|r| listed.contains(&r.entity.raw()))
            })
            .map(|(_, c)| (c.name.clone(), parameter(c)))
            .collect();
        parameters.sort();
        Self {
            groups,
            parameters: parameters.into_iter().map(|(_, text)| text).collect(),
            unit: drawing.unit_in(space).map(cad_core::LengthUnit::suffix),
            layers: drawing
                .layers()
                .iter()
                .map(|(_, layer)| layer.name.clone())
                .collect(),
            objects,
            left_out,
        }
    }
}

/// A value to four places, without trailing zeros: `120`, `0.5`.
fn short(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A parameter as the AI is told it: its name and value, what it
/// measures, and between which parts of which objects.
fn parameter(constraint: &cad_document::Constraint) -> String {
    use cad_document::{Axis, Kind, Part};
    let part = |r: &cad_document::Reference| {
        let id = r.entity.raw();
        match r.part {
            Part::Start => format!("id {id} start"),
            Part::End => format!("id {id} end"),
            Part::Center => format!("id {id} centre"),
            Part::Vertex(n) => format!("id {id} vertex {n}"),
            Part::Segment(n) => format!("id {id} segment {n}"),
            Part::Point | Part::Edge => format!("id {id}"),
        }
    };
    let parts: Vec<String> = constraint.references.iter().map(part).collect();
    let (value, what, between) = match constraint.kind {
        Kind::Angle { value } => (
            format!("{}°", short(value.to_degrees().abs())),
            "angle",
            parts.join(" to "),
        ),
        Kind::Radius { value } => (short(value), "radius", format!("of {}", parts.join(""))),
        Kind::Diameter { value } => (short(value), "diameter", format!("of {}", parts.join(""))),
        Kind::Distance { axis, value } => (
            short(value.abs()),
            match axis {
                Axis::Horizontal => "horizontal distance",
                Axis::Vertical => "vertical distance",
                Axis::Aligned => "distance",
            },
            parts.join(" to "),
        ),
        _ => (String::new(), "", String::new()),
    };
    format!("{} = {value}: {what}, {between}", constraint.name)
}
