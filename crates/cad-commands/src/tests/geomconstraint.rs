//! GEOMCONSTRAINT and DELCONSTRAINT through the session (#267): each kind
//! on each kind of entity it takes, the constrained geometry settled in
//! the same undo, the first object staying and the second coming to it,
//! and the refusals.

use cad_core::{EntityId, Point2};
use cad_document::{
    ArcEntity, CircleEntity, Entity, Kind, LineEntity, Part, PolylineEntity, Reference,
};

use crate::testing::Harness;

fn near(a: Point2, b: Point2) -> bool {
    a.distance_to(b) < 1e-6
}

fn line(h: &Harness, id: EntityId) -> LineEntity {
    *h.session
        .drawing()
        .entity(id)
        .and_then(Entity::as_line)
        .expect("a line")
}

fn circle(h: &Harness, id: EntityId) -> CircleEntity {
    match h.session.drawing().entity(id) {
        Some(Entity::Circle(c)) => *c,
        other => panic!("{other:?}"),
    }
}

fn kinds(h: &Harness) -> Vec<Kind> {
    h.session
        .drawing()
        .constraints()
        .iter()
        .map(|(_, c)| c.kind.clone())
        .collect()
}

fn id(n: u64) -> EntityId {
    EntityId::from_raw(n)
}

/// A line by its ends' coordinates.
type Ends = ((f64, f64), (f64, f64));

/// Lines from point pairs; their IDs are 1, 2, … in order.
fn lines(pairs: &[Ends]) -> Harness {
    Harness::with_entities(pairs.iter().map(|&((x0, y0), (x1, y1))| {
        Entity::Line(LineEntity::new(Point2::new(x0, y0), Point2::new(x1, y1)))
    }))
}

#[test]
fn horizontal_and_vertical_level_a_line_a_segment_or_two_points_in_one_undo() {
    let mut h = lines(&[((0.0, 0.0), (100.0, 10.0)), ((200.0, 0.0), (205.0, 80.0))]);
    h.enter("GCHORIZONTAL");
    assert_eq!(h.prompt(), "Select an object or [2Points] <2Points>:");
    h.click_world(Point2::new(50.0, 5.0));
    assert_eq!(h.prompt(), "Command:");
    let level = line(&h, id(1));
    assert!((level.start.y - level.end.y).abs() < 1e-9, "{level:?}");
    assert_eq!(kinds(&h), [Kind::Horizontal]);
    // One undo takes back the constraint and the move together.
    h.undo();
    assert_eq!(line(&h, id(1)).end, Point2::new(100.0, 10.0));
    assert!(kinds(&h).is_empty());

    // Two points: the second line's ends made plumb.
    h.enter_all(&["GCVERTICAL", "2P", "200,0", "205,80"]);
    let plumb = line(&h, id(2));
    assert!((plumb.start.x - plumb.end.x).abs() < 1e-9, "{plumb:?}");

    // A polyline's straight segment.
    let mut h = Harness::with_entities([Entity::Polyline(PolylineEntity::new(
        vec![
            Point2::new(0.0, 0.0),
            Point2::new(50.0, 3.0),
            Point2::new(60.0, 40.0),
        ],
        false,
    ))]);
    h.enter("GEOMCONSTRAINT");
    assert_eq!(
        h.prompt(),
        "Enter constraint type or [Horizontal/Vertical/Perpendicular/PArallel/Tangent/SMooth/Coincident/CONcentric/COLlinear/Symmetric/Equal/Fix] <Coincident>:"
    );
    h.enter("H");
    h.click_world(Point2::new(25.0, 1.5));
    let Some(Entity::Polyline(p)) = h.session.drawing().entity(id(1)) else {
        panic!()
    };
    assert!((p.vertices[0].y - p.vertices[1].y).abs() < 1e-9);
    assert_eq!(
        h.session
            .drawing()
            .constraints()
            .iter()
            .next()
            .unwrap()
            .1
            .references,
        [Reference::new(id(1), Part::Segment(0))]
    );
}

#[test]
fn parallel_perpendicular_and_collinear_turn_the_second_line_to_the_first() {
    let mut h = lines(&[
        ((0.0, 0.0), (100.0, 0.0)),
        ((0.0, 20.0), (100.0, 30.0)),
        ((0.0, 50.0), (10.0, 90.0)),
        ((150.0, 3.0), (250.0, 3.0)),
    ]);
    h.enter("GCPARALLEL");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(50.0, 25.0));
    assert_eq!(
        line(&h, id(1)).end,
        Point2::new(100.0, 0.0),
        "the first stays"
    );
    let second = line(&h, id(2));
    assert!((second.start.y - second.end.y).abs() < 1e-9, "{second:?}");

    h.enter("GCPERPENDICULAR");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(5.0, 70.0));
    let third = line(&h, id(3));
    assert!((third.start.x - third.end.x).abs() < 1e-9, "{third:?}");

    h.enter("GCCOLLINEAR");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(200.0, 3.0));
    let fourth = line(&h, id(4));
    assert!(
        fourth.start.y.abs() < 1e-9 && fourth.end.y.abs() < 1e-9,
        "{fourth:?}"
    );
    assert_eq!(
        kinds(&h),
        [Kind::Parallel, Kind::Perpendicular, Kind::Collinear]
    );
}

#[test]
fn coincident_brings_the_second_point_to_the_first_or_a_point_onto_an_object() {
    let mut h = lines(&[((0.0, 0.0), (100.0, 0.0)), ((104.0, 3.0), (104.0, 60.0))]);
    h.enter("GCCOINCIDENT");
    assert_eq!(h.prompt(), "Select first point or [Object] <Object>:");
    h.enter_all(&["100,0", "104,3"]);
    assert!(near(line(&h, id(2)).start, Point2::new(100.0, 0.0)));
    assert_eq!(line(&h, id(2)).end, Point2::new(104.0, 60.0));
    assert_eq!(line(&h, id(1)).end, Point2::new(100.0, 0.0));

    // A point onto a circle: the Object option.
    let mut h = Harness::with_entities([
        Entity::Circle(CircleEntity::new(Point2::ORIGIN, 20.0)),
        Entity::Line(LineEntity::new(
            Point2::new(30.0, 0.0),
            Point2::new(60.0, 0.0),
        )),
    ]);
    h.enter_all(&["GCCOINCIDENT", "O"]);
    assert_eq!(h.prompt(), "Select first object:");
    h.click_world(Point2::new(0.0, 20.0));
    h.enter("30,0");
    let moved = line(&h, id(2));
    assert!(
        (moved.start.distance_to(Point2::ORIGIN) - 20.0).abs() < 1e-7,
        "{moved:?}"
    );
    assert_eq!(circle(&h, id(1)).radius, 20.0);

    // Nothing there to take.
    h.enter_all(&["GCCOINCIDENT", "500,500"]);
    assert!(
        h.log()
            .iter()
            .any(|l| l == "No end, centre, or vertex there.")
    );
}

#[test]
fn concentric_equal_and_tangent_on_circles_and_arcs() {
    let mut h = Harness::with_entities([
        Entity::Circle(CircleEntity::new(Point2::ORIGIN, 10.0)),
        Entity::Circle(CircleEntity::new(Point2::new(3.0, 4.0), 25.0)),
        Entity::Arc(ArcEntity::new(Point2::new(100.0, 0.0), 8.0, 0.0, 3.0)),
        Entity::Line(LineEntity::new(
            Point2::new(-50.0, -30.0),
            Point2::new(50.0, -30.0),
        )),
    ]);
    h.enter("GCCONCENTRIC");
    h.click_world(Point2::new(10.0, 0.0));
    h.click_world(Point2::new(28.0, 4.0));
    assert!(near(circle(&h, id(2)).center, Point2::ORIGIN));
    assert!(
        near(circle(&h, id(1)).center, Point2::ORIGIN),
        "the first stays"
    );

    // Equal radii: the arc takes the first circle's.
    h.enter("GCEQUAL");
    h.click_world(Point2::new(10.0, 0.0));
    h.click_world(Point2::new(108.0, 0.0));
    let Some(Entity::Arc(arc)) = h.session.drawing().entity(id(3)) else {
        panic!()
    };
    assert!((arc.radius - 10.0).abs() < 1e-7, "{arc:?}");

    // Tangent: the line, below the circle, comes up to touch it.
    h.enter("GCTANGENT");
    h.click_world(Point2::new(0.0, 10.0));
    h.click_world(Point2::new(0.0, -30.0));
    let touching = line(&h, id(4));
    assert!((touching.start.y + 10.0).abs() < 1e-6, "{touching:?}");
    assert!(
        h.session
            .drawing()
            .constraints()
            .iter()
            .any(|(_, c)| matches!(
                c.kind,
                Kind::Tangent {
                    touch: cad_document::Touch::Right | cad_document::Touch::Left
                }
            ))
    );
}

#[test]
fn symmetric_mirrors_two_points_in_a_line_and_fix_keeps_one() {
    let mut h = lines(&[
        ((-20.0, 10.0), (-20.0, 40.0)),
        ((25.0, 12.0), (25.0, 50.0)),
        ((0.0, -10.0), (0.0, 100.0)),
    ]);
    h.enter("GCSYMMETRIC");
    h.enter_all(&["-20,10", "25,12"]);
    assert_eq!(h.prompt(), "Select symmetry line:");
    h.click_world(Point2::new(0.0, 50.0));
    let (a, b) = (line(&h, id(1)).start, line(&h, id(2)).start);
    assert!(
        (a.x + b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6,
        "{a:?} {b:?}"
    );

    // Fixed where it is: an edit that would move it is refused.
    h.enter_all(&["GCFIX", "0,-10"]);
    assert!(matches!(
        kinds(&h).last(),
        Some(Kind::Fix { at }) if *at == Point2::new(0.0, -10.0)
    ));
    let before = h.session.drawing().revision();
    h.enter("MOVE");
    h.click_world(Point2::new(0.0, 50.0));
    h.enter_all(&["", "0,0", "10,0"]);
    assert_eq!(h.session.drawing().revision(), before, "{:?}", h.log());
    assert!(
        h.log()
            .iter()
            .any(|l| l.starts_with("The edit would break") && l.contains("fix")),
        "{:?}",
        h.log()
    );
}

#[test]
fn arcs_ends_and_point_objects_are_points_to_constrain() {
    let mut h = Harness::with_entities([
        Entity::Arc(ArcEntity::new(
            Point2::ORIGIN,
            10.0,
            0.0,
            std::f64::consts::FRAC_PI_2,
        )),
        Entity::Line(LineEntity::new(
            Point2::new(12.0, 1.0),
            Point2::new(40.0, 1.0),
        )),
        Entity::Point(cad_document::PointEntity::new(Point2::new(70.0, 70.0))),
    ]);
    // The line's start to the arc's start, at (10, 0).
    h.enter_all(&["GCCOINCIDENT", "10,0", "12,1"]);
    assert!(near(line(&h, id(2)).start, Point2::new(10.0, 0.0)));
    assert_eq!(
        h.session
            .drawing()
            .constraints()
            .iter()
            .next()
            .unwrap()
            .1
            .references,
        [
            Reference::new(id(1), Part::Start),
            Reference::new(id(2), Part::Start)
        ]
    );
    // A point object fixed.
    h.enter_all(&["GCFIX", "70,70"]);
    assert!(matches!(
        kinds(&h).last(),
        Some(Kind::Fix { at }) if *at == Point2::new(70.0, 70.0)
    ));
}

#[test]
fn what_cannot_be_constrained_is_refused_and_says_why() {
    let mut h = Harness::with_entities([
        Entity::Line(LineEntity::new(Point2::ORIGIN, Point2::new(100.0, 0.0))),
        Entity::Circle(CircleEntity::new(Point2::new(0.0, 50.0), 10.0)),
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 100.0),
            Point2::new(100.0, 100.0),
        )),
    ]);
    // A circle is not a straight edge.
    h.enter("GCPARALLEL");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(10.0, 50.0));
    assert!(h.session.drawing().constraints().is_empty());
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("Those are not the parts this constraint relates.")
    );
    // Smooth is for splines.
    h.enter_all(&["GEOMCONSTRAINT", "SM"]);
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("Smooth joins splines, which are not constrained.")
    );
    // Level twice: the second over-constrains.
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(50.0, 0.0));
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(50.0, 0.0));
    assert_eq!(h.session.drawing().constraints().len(), 1);
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("The other constraints already imply it: it would over-constrain the geometry.")
    );
    // Parallel, then perpendicular, between the same two lines: a
    // contradiction.
    h.enter("GCPARALLEL");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(50.0, 100.0));
    h.enter("GCPERPENDICULAR");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(50.0, 100.0));
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("It contradicts the other constraints.")
    );
    assert_eq!(kinds(&h), [Kind::Horizontal, Kind::Parallel]);
}

#[test]
fn delconstraint_removes_every_constraint_of_the_selected_objects() {
    let mut h = lines(&[((0.0, 0.0), (100.0, 0.0)), ((100.0, 0.0), (100.0, 50.0))]);
    h.enter_all(&["GCCOINCIDENT", "100,0", "100,0"]);
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(50.0, 0.0));
    h.enter("GCVERTICAL");
    h.click_world(Point2::new(100.0, 25.0));
    assert_eq!(h.session.drawing().constraints().len(), 3);
    let geometry = h.entities();

    // The vertical line: its coincidence and its plumb.
    h.enter("DELCON");
    h.click_world(Point2::new(100.0, 25.0));
    h.enter("");
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("2 constraints removed.")
    );
    assert_eq!(kinds(&h), [Kind::Horizontal]);
    assert_eq!(h.entities(), geometry, "the geometry stays");
    h.undo();
    assert_eq!(h.session.drawing().constraints().len(), 3);

    // Selected first, and with none on it.
    let mut h = lines(&[((0.0, 0.0), (1.0, 1.0))]);
    h.enter("ALL");
    h.enter("");
    h.enter("DELCONSTRAINT");
    assert_eq!(
        h.log().last().map(String::as_str),
        Some("The selected objects have no constraints.")
    );
}

/// #269: each constrained object has a bar of its geometric constraints'
/// glyphs; a placed dimensional constraint shows as a dimension labelled
/// with its name and value; CONSTRAINTBAR and DCDISPLAY hide them, and the
/// UI state says so.
#[test]
fn the_overlay_shows_bars_and_constraint_dimensions_until_hidden() {
    use crate::OverlayItem;
    use crate::constraint_display::Glyph;
    let mut h = lines(&[((0.0, 0.0), (100.0, 0.0)), ((100.0, 0.0), (100.0, 50.0))]);
    h.enter_all(&["GCCOINCIDENT", "100,0", "100,0"]);
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(50.0, 0.0));
    h.enter_all(&["DCVERTICAL", "100,0", "100,50", "120,25", ""]);
    let bars = |h: &Harness| -> Vec<Vec<Glyph>> {
        h.session
            .overlay()
            .into_iter()
            .filter_map(|item| match item {
                OverlayItem::ConstraintBar { glyphs, .. } => Some(glyphs),
                _ => None,
            })
            .collect()
    };
    let dimensions = |h: &Harness| -> Vec<Option<String>> {
        h.session
            .overlay()
            .into_iter()
            .filter_map(|item| match item {
                OverlayItem::ConstraintDimension(Entity::Dimension(d)) => Some(d.text_override),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        bars(&h),
        [
            vec![Glyph::Coincident, Glyph::Horizontal],
            vec![Glyph::Coincident]
        ]
    );
    assert_eq!(dimensions(&h), [Some("d1=50".to_owned())]);
    assert!(h.session.ui_state().constraint_bars);

    h.enter_all(&["CBAR", "H"]);
    assert!(bars(&h).is_empty());
    assert!(!h.session.ui_state().constraint_bars);
    assert_eq!(dimensions(&h).len(), 1);
    h.enter_all(&["DCDISPLAY", "H"]);
    assert!(dimensions(&h).is_empty());
    h.enter_all(&["CBAR", "", "DCDISPLAY", "S"]);
    assert_eq!(bars(&h).len(), 2);
    assert_eq!(dimensions(&h).len(), 1);
}

/// A square, its bottom side at (25, 0), its left at (0, 25).
fn square() -> Entity {
    let p = Point2::new;
    PolylineEntity::new(
        vec![p(0.0, 0.0), p(50.0, 0.0), p(50.0, 50.0), p(0.0, 50.0)],
        true,
    )
    .into()
}

const NO_LINE: &str = "The edit would leave a line with no length.";
const NO_SEGMENT: &str = "The edit would leave a polyline segment with no length.";

/// Runs `command`, clicking `clicks` and typing `typed`, and holds that it
/// is refused with `why`: the drawing and its constraints as they were.
#[track_caller]
fn refuses(h: &mut Harness, command: &str, clicks: &[(f64, f64)], typed: &[&str], why: &str) {
    let (before, constraints) = (h.entities(), kinds(h));
    let revision = h.session.drawing().revision();
    h.enter(command);
    for &(x, y) in clicks {
        h.click_world(Point2::new(x, y));
    }
    h.enter_all(typed);
    assert!(h.log().iter().any(|line| line == why), "{:?}", h.log());
    assert_eq!(h.entities(), before);
    assert_eq!(kinds(h), constraints);
    assert_eq!(h.session.drawing().revision(), revision);
    assert_eq!(h.prompt(), "Command:");
}

#[test]
fn a_side_is_never_shrunk_to_nothing_to_meet_a_constraint() {
    // #559: level and plumb at once are met only by a side with no length.
    let mut h = Harness::with_entities([square()]);
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(25.0, 0.0));
    refuses(&mut h, "GCVERTICAL", &[(25.0, 0.0)], &[], NO_SEGMENT);
    // The side that closes it is a side too.
    refuses(&mut h, "GCHORIZONTAL", &[(0.0, 25.0)], &[], NO_SEGMENT);
    // Nor do two neighbouring corners meet.
    refuses(
        &mut h,
        "GCCOINCIDENT",
        &[(0.0, 0.0), (0.0, 50.0)],
        &[],
        NO_SEGMENT,
    );

    // A corner on the line of a side it is not of: the solver stops where
    // the two corners between them are 1e-5 apart.
    h.enter("GCCOINCIDENT");
    refuses(&mut h, "O", &[(0.0, 25.0)], &["50,50"], NO_SEGMENT);

    // A line, level and then plumb; or exactly plumb and made level.
    let mut h = lines(&[((0.0, 0.0), (50.0, 0.0)), ((100.0, 0.0), (100.0, 50.0))]);
    h.enter("GCHORIZONTAL");
    h.click_world(Point2::new(20.0, 0.0));
    refuses(&mut h, "GCVERTICAL", &[(20.0, 0.0)], &[], NO_LINE);
    refuses(&mut h, "GCHORIZONTAL", &[(100.0, 20.0)], &[], NO_LINE);
    refuses(
        &mut h,
        "GCCOINCIDENT",
        &[(1.0, 0.0), (49.0, 0.0)],
        &[],
        NO_LINE,
    );
    for command in ["DCLINEAR", "DCALIGNED"] {
        let clicks = [(0.0, 0.0), (50.0, 0.0), (25.0, 10.0)];
        refuses(&mut h, command, &clicks, &["0"], NO_LINE);
    }

    // A line's ends, symmetric about a line it lies along.
    let mut h = lines(&[((0.0, 0.0), (50.0, 0.0)), ((-10.0, 0.0), (90.0, 0.0))]);
    refuses(
        &mut h,
        "GCSYMMETRIC",
        &[(0.0, 0.0), (50.0, 0.0), (80.0, 0.0)],
        &[],
        NO_LINE,
    );
}

#[test]
fn an_arcs_ends_are_never_brought_together() {
    // #559: an arc whose ends meet is read as a full turn, so a short arc
    // became a circle.
    let arc = ArcEntity::new(Point2::ORIGIN, 10.0, 0.0, std::f64::consts::FRAC_PI_2);
    let mut h = Harness::with_entities([arc.into()]);
    refuses(
        &mut h,
        "GCCOINCIDENT",
        &[(10.0, 0.0), (0.0, 10.0)],
        &[],
        "The edit would bring the two ends of an arc together.",
    );
}

#[test]
fn ends_of_different_objects_still_meet_and_an_open_polyline_still_closes() {
    // #559 refuses a side with no length, not points that meet: two lines'
    // ends, a zero distance between two objects, and an open polyline's
    // two ends, between which there is no side.
    let mut h = lines(&[((0.0, 0.0), (50.0, 0.0)), ((60.0, 5.0), (60.0, 50.0))]);
    h.enter("GCCOINCIDENT");
    h.click_world(Point2::new(50.0, 0.0));
    h.click_world(Point2::new(60.0, 5.0));
    assert!(near(line(&h, id(2)).start, Point2::new(50.0, 0.0)));

    let mut h = lines(&[((0.0, 0.0), (50.0, 0.0)), ((60.0, 5.0), (60.0, 50.0))]);
    h.enter("DCLINEAR");
    for (x, y) in [(50.0, 0.0), (60.0, 5.0), (55.0, -10.0)] {
        h.click_world(Point2::new(x, y));
    }
    h.enter("0");
    let apart = line(&h, id(1)).end.x - line(&h, id(2)).start.x;
    assert!(apart.abs() < 1e-7, "{apart} {:?}", h.log());

    let p = Point2::new;
    let open = PolylineEntity::new(
        vec![p(0.0, 0.0), p(50.0, 0.0), p(50.0, 50.0), p(5.0, 10.0)],
        false,
    );
    let mut h = Harness::with_entities([open.into()]);
    h.enter("GCCOINCIDENT");
    h.click_world(p(0.0, 0.0));
    h.click_world(p(5.0, 10.0));
    assert_eq!(kinds(&h), [Kind::Coincident], "{:?}", h.log());
}
