//! The intent IR run through the session (#253): each operation of the
//! catalogue makes the drawing a user typing the same would make; what
//! cannot run is refused typed; any valid document runs without a panic.

use cad_core::{EntityId, LengthUnit, Point2, Vec2};
use cad_document::{
    CircleEntity, EllipseEntity, Entity, LineEntity, Part, PointEntity, PolylineEntity, Reference,
};
use cad_intent::{COMMANDS, Intent, VERSION, parse};
use proptest::prelude::*;

use crate::intent::RunError;
use crate::testing::Harness;

fn document(operations: &str) -> Intent {
    parse(&format!(
        r#"{{"version": {VERSION}, "operations": [{operations}]}}"#
    ))
    .unwrap()
}

/// Runs `operations` on a fresh drawing and gives the harness back.
fn run(operations: &str) -> Harness {
    run_in(Harness::new(), operations)
}

/// A new drawing in metres.
fn metres() -> Harness {
    Harness::new().in_unit(LengthUnit::Metres)
}

/// Runs `operations` on `h`'s drawing.
fn run_in(mut h: Harness, operations: &str) -> Harness {
    h.session.run_intent(&document(operations)).unwrap();
    assert_eq!(h.prompt(), "Command:");
    h
}

fn kinds(h: &Harness) -> Vec<&'static str> {
    h.entities()
        .iter()
        .map(|entity| match entity {
            Entity::Line(_) => "line",
            Entity::Circle(_) => "circle",
            Entity::Arc(_) => "arc",
            Entity::Polyline(_) => "polyline",
            Entity::Text(_) => "text",
            Entity::Dimension(_) => "dimension",
            _ => "other",
        })
        .collect()
}

#[test]
fn the_draw_operations_make_what_typing_them_makes() {
    let h = run(r#"
        {"op": "line", "points": [[0, 0], [100, 0], [100, 50]]},
        {"op": "polyline", "points": [[0, 100], [40, 100], [40, 120]], "closed": true},
        {"op": "rectangle", "corner": [200, 0], "opposite": [300, 60]},
        {"op": "circle", "center": [30, 30], "radius": 8},
        {"op": "arc", "start": [0, -50], "through": [10, -40], "end": [20, -50]},
        {"op": "polygon", "sides": 6, "center": [-100, 0], "radius": 10},
        {"op": "text", "at": [0, -100], "text": "Plate A", "height": 5, "rotation": 30}
    "#);
    assert_eq!(
        kinds(&h),
        [
            "line", "line", "polyline", "polyline", "circle", "arc", "polyline", "text"
        ]
    );
    let lines = h.lines();
    assert_eq!(
        lines[0],
        LineEntity::new(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0))
    );
    assert_eq!(
        lines[1],
        LineEntity::new(Point2::new(100.0, 0.0), Point2::new(100.0, 50.0))
    );
    let entities = h.entities();
    match &entities[2] {
        Entity::Polyline(p) => assert!(p.closed && p.vertices.len() == 3),
        other => panic!("{other:?}"),
    }
    match &entities[3] {
        Entity::Polyline(p) => assert!(p.closed && p.vertices.len() == 4),
        other => panic!("{other:?}"),
    }
    match &entities[4] {
        Entity::Circle(c) => assert_eq!(*c, CircleEntity::new(Point2::new(30.0, 30.0), 8.0)),
        other => panic!("{other:?}"),
    }
    match &entities[6] {
        Entity::Polyline(p) => assert_eq!(p.vertices.len(), 6),
        other => panic!("{other:?}"),
    }
    match &entities[7] {
        Entity::Text(t) => {
            assert_eq!(t.content, "Plate A");
            assert_eq!(t.height, 5.0);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_modify_operations_act_on_the_selection_or_on_ids() {
    // A line and a circle; the line is what the first operation made, so
    // "selection" means it; the circle is named by ID.
    let h = run(r#"
        {"op": "circle", "center": [0, 0], "radius": 10},
        {"op": "line", "points": [[0, 50], [100, 50]]},
        {"op": "move", "targets": "selection", "displacement": [0, 10]},
        {"op": "copy", "targets": [1], "displacement": [200, 0]},
        {"op": "rotate", "targets": [2], "base": [0, 60], "angle": 90},
        {"op": "scale", "targets": [3], "base": [200, 0], "factor": 2},
        {"op": "mirror", "targets": [2], "axis": [[0, 0], [0, 1]]}
    "#);
    let entities = h.entities();
    // The circle, the line moved then rotated about its start, the copied
    // circle scaled, and the line's mirror image.
    assert_eq!(kinds(&h), ["circle", "line", "circle", "line"]);
    assert_eq!(
        entities[1],
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 60.0),
            Point2::new(0.0, 160.0)
        ))
    );
    match &entities[2] {
        Entity::Circle(c) => assert_eq!(*c, CircleEntity::new(Point2::new(200.0, 0.0), 20.0)),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        entities[3],
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 60.0),
            Point2::new(0.0, 160.0)
        ))
    );
    assert_eq!(h.session.drawing().len(), 4);
}

#[test]
fn offset_trim_extend_fillet_and_chamfer_pick_the_objects_named() {
    let h = run(r#"
        {"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "offset", "target": {"id": 1, "near": [50, 0]}, "distance": 10, "toward": [50, 30]},
        {"op": "line", "points": [[50, -20], [50, 40]]},
        {"op": "trim", "edges": [1], "targets": [{"id": 3, "near": [50, -15]}]},
        {"op": "line", "points": [[200, 0], [250, 0]]},
        {"op": "line", "points": [[300, -50], [300, 50]]},
        {"op": "extend", "edges": [5], "targets": [{"id": 4, "near": [245, 0]}]},
        {"op": "line", "points": [[400, 0], [500, 0]]},
        {"op": "line", "points": [[500, 0], [500, 100]]},
        {"op": "fillet", "radius": 10, "first": {"id": 6, "near": [450, 0]}, "second": {"id": 7, "near": [500, 50]}},
        {"op": "line", "points": [[600, 0], [700, 0]]},
        {"op": "line", "points": [[700, 0], [700, 100]]},
        {"op": "chamfer", "first_distance": 5, "second_distance": 5, "first": {"id": 9, "near": [650, 0]}, "second": {"id": 10, "near": [700, 50]}}
    "#);
    let lines = h.lines();
    // The offset copy lies above the line.
    assert!(
        lines
            .iter()
            .any(|l| l.start == Point2::new(0.0, 10.0) && l.end == Point2::new(100.0, 10.0))
    );
    // The vertical line lost its part below the first line.
    assert!(
        lines
            .iter()
            .any(|l| l.start == Point2::new(50.0, 0.0) && l.end == Point2::new(50.0, 40.0))
    );
    // The short line reaches the boundary.
    assert!(
        lines
            .iter()
            .any(|l| l.start == Point2::new(200.0, 0.0) && l.end == Point2::new(300.0, 0.0))
    );
    // The fillet's arc, and the lines shortened to it.
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Arc(a) if (a.radius - 10.0).abs() < 1e-9))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.start == Point2::new(400.0, 0.0) && l.end == Point2::new(490.0, 0.0))
    );
    // The chamfer's bevel.
    assert!(
        lines
            .iter()
            .any(|l| l.start == Point2::new(695.0, 0.0) && l.end == Point2::new(700.0, 5.0))
    );
}

#[test]
fn arrays_layers_properties_and_dimensions() {
    let h = run(r#"
        {"op": "circle", "center": [0, 0], "radius": 5},
        {"op": "array", "targets": "selection", "rows": 2, "columns": 3, "row_spacing": 20, "column_spacing": 30},
        {"op": "circle", "center": [500, 500], "radius": 2},
        {"op": "polar_array", "targets": "selection", "center": [500, 600], "count": 4},
        {"op": "layer", "name": "PLATE A", "current": true},
        {"op": "line", "points": [[0, 200], [100, 200]]},
        {"op": "set_properties", "targets": [1], "layer": "PLATE A", "color": "red"},
        {"op": "dim_linear", "from": [0, 300], "to": [100, 300], "at": [50, 280], "orientation": "horizontal"},
        {"op": "dim_aligned", "from": [0, 400], "to": [30, 440], "at": [10, 430]},
        {"op": "dim_radius", "target": {"id": 1}, "at": [40, 40]},
        {"op": "dim_diameter", "target": {"id": 1}, "at": [-40, -40]},
        {"op": "dim_angular", "vertex": [0, 500], "first": [10, 500], "second": [0, 510], "at": [5, 505]}
    "#);
    let kinds = kinds(&h);
    assert_eq!(
        kinds.iter().filter(|k| **k == "circle").count(),
        1 + 5 + 1 + 3
    );
    assert_eq!(kinds.iter().filter(|k| **k == "dimension").count(), 5);
    let drawing = h.session.drawing();
    let plate = drawing
        .layers()
        .iter()
        .find(|(_, layer)| layer.name == "PLATE A")
        .map(|(id, _)| id)
        .expect("the layer");
    assert_eq!(drawing.current_layer(), plate);
    let properties = h.properties();
    assert_eq!(properties[0].layer, plate);
    assert_ne!(properties[0].color, cad_document::Color::ByLayer);
    // The line drawn after the layer was made current is on it.
    let line = h
        .ids()
        .into_iter()
        .find(|id| matches!(drawing.entity(*id), Some(Entity::Line(_))))
        .unwrap();
    assert_eq!(drawing.properties(line).unwrap().layer, plate);
}

#[test]
fn what_cannot_run_is_refused_typed_and_leaves_the_session_idle() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "10,0", ""]);
    let before = h.session.drawing().revision();

    let unknown = document(r#"{"op": "move", "targets": [99], "displacement": [1, 1]}"#);
    assert_eq!(
        h.session.run_intent(&unknown),
        Err(RunError::UnknownEntity {
            operation: 0,
            id: 99
        })
    );
    let nothing = document(r#"{"op": "move", "targets": "selection", "displacement": [1, 1]}"#);
    assert_eq!(
        h.session.run_intent(&nothing),
        Err(RunError::NothingSelected { operation: 0 })
    );
    // A linetype that is not loaded is refused by CHPROP, which asks for
    // it again: the run stops there, the command is cancelled, and the log
    // says what was refused.
    let refused = document(r#"{"op": "set_properties", "targets": [1], "linetype": "Hidden"}"#);
    match h.session.run_intent(&refused) {
        Err(RunError::Refused {
            operation: 0,
            command: "CHPROP",
            reason,
        }) => assert_eq!(
            reason,
            "Linetype \"Hidden\" is not loaded: load it with LINETYPE first."
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(h.prompt(), "Command:");
    assert!(h.log().iter().any(|line| line.contains("is not loaded")));
    assert_eq!(h.session.drawing().revision(), before);
    // An operation that ran says whether the drawing changed.
    let same = document(r#"{"op": "move", "targets": [1], "displacement": [0, 0]}"#);
    let ran = h.session.run_intent(&same).unwrap();
    assert_eq!(ran[0].command, "MOVE");

    // Two lines that never meet: FILLET refuses and asks for the first
    // object again; the operation is refused with FILLET's reason, and the
    // command cancelled.
    h.enter_all(&["L", "0,50", "10,50", ""]);
    let incomplete =
        document(r#"{"op": "fillet", "radius": 10, "first": {"id": 1}, "second": {"id": 2}}"#);
    match h.session.run_intent(&incomplete) {
        Err(RunError::Refused {
            operation: 0,
            command: "FILLET",
            reason,
        }) => assert!(reason.ends_with('.'), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(h.session.drawing().len(), 2);

    // The first operations run; the report says what ran.
    let partly = document(
        r#"
        {"op": "circle", "center": [0, 0], "radius": 1},
        {"op": "move", "targets": [99], "displacement": [1, 1]}
    "#,
    );
    assert!(matches!(
        h.session.run_intent(&partly),
        Err(RunError::UnknownEntity {
            operation: 1,
            id: 99
        })
    ));
    assert_eq!(
        h.session.drawing().len(),
        3,
        "the circle was made before the stop"
    );

    // A session without the command.
    let mut bare = crate::Session::with_registry(
        cad_document::Drawing::new(),
        crate::CommandRegistry::empty(),
    );
    assert_eq!(
        bare.run_intent(&document(
            r#"{"op": "circle", "center": [0, 0], "radius": 1}"#
        )),
        Err(RunError::NotRegistered {
            operation: 0,
            command: "CIRCLE"
        })
    );
}

#[test]
fn every_command_of_the_catalogue_is_registered_and_the_report_holds_the_log() {
    let h = Harness::new();
    for command in COMMANDS {
        assert!(h.session.is_registered(command), "{command}");
    }
    let mut h = Harness::new();
    let ran = h
        .session
        .run_intent(&document(
            r#"{"op": "circle", "center": [0, 0], "radius": 1}"#,
        ))
        .unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].command, "CIRCLE");
    assert_eq!(ran[0].log[0], "Command: CIRCLE");
}

#[test]
fn the_documents_units_are_converted_to_the_drawings() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let intent = parse(&format!(
        r#"{{"version": {VERSION}, "units": "m", "operations": [{{"op": "line", "points": [[0, 0], [1.5, 0]]}}]}}"#
    ))
    .unwrap();
    h.session.run_intent(&intent).unwrap();
    assert_eq!(h.lines()[0].end, Point2::new(1500.0, 0.0));
}

/// #593: an object picked by its ID is that one, and not another through
/// the same point: a corner two lines share, where two circles touch.
#[test]
fn a_pick_is_the_object_named_where_another_shares_its_point() {
    let p = Point2::new;
    let corner = || {
        Harness::with_entities([
            Entity::Line(LineEntity::new(p(0.0, 0.0), p(100.0, 0.0))),
            Entity::Line(LineEntity::new(p(0.0, 0.0), p(0.0, 50.0))),
        ])
    };
    for (id, made) in [
        (1, LineEntity::new(p(0.0, 10.0), p(100.0, 10.0))),
        (2, LineEntity::new(p(10.0, 0.0), p(10.0, 50.0))),
    ] {
        let mut h = corner();
        h.session
            .run_intent(&document(&format!(
                r#"{{"op": "offset", "target": {{"id": {id}}}, "distance": 10, "toward": [50, 30]}}"#
            )))
            .unwrap();
        assert_eq!(h.lines()[2], made, "line {id}");
    }
    let mut h = corner();
    h.session
        .run_intent(&document(
            r#"{"op": "constrain", "relation": "vertical", "first": {"id": 2}}"#,
        ))
        .unwrap();
    let held: Vec<EntityId> = h
        .session
        .drawing()
        .constraints()
        .iter()
        .flat_map(|(_, row)| row.references.iter().map(|r| r.entity))
        .collect();
    assert_eq!(held, [EntityId::from_raw(2)]);

    // Two circles tangent at the origin, the point of either nearest it.
    let mut h = Harness::with_entities([
        Entity::Circle(CircleEntity::new(p(-30.0, 0.0), 30.0)),
        Entity::Circle(CircleEntity::new(p(20.0, 0.0), 20.0)),
    ]);
    h.session
        .run_intent(&document(
            r#"{"op": "offset", "target": {"id": 2}, "distance": 5, "toward": [100, 0]},
               {"op": "dim_radius", "target": {"id": 2}, "at": [40, 40]}"#,
        ))
        .unwrap();
    let drawing = h.session.drawing();
    let made: Vec<&Entity> = drawing.entities().skip(2).map(|(_, e)| e).collect();
    assert_eq!(
        *made[0],
        Entity::Circle(CircleEntity::new(p(20.0, 0.0), 25.0))
    );
    let Entity::Dimension(dimension) = made[1] else {
        panic!("{:?}", made[1]);
    };
    assert_eq!(dimension.measure.points()[0], p(20.0, 0.0), "its centre");
}

/// #593: a constraint on a point holds the point of the object named, and
/// not of another that ends there too.
#[test]
fn a_constraint_on_a_point_holds_the_object_named() {
    let p = Point2::new;
    let corner = || {
        Harness::with_entities([
            Entity::Line(LineEntity::new(p(0.0, 0.0), p(100.0, 0.0))),
            Entity::Line(LineEntity::new(p(0.0, 0.0), p(0.0, 50.0))),
        ])
    };
    let held = |h: &Harness| -> Vec<Reference> {
        let constraints = h.session.drawing().constraints().iter();
        constraints
            .flat_map(|(_, row)| row.references.clone())
            .collect()
    };
    let part = |id, part| Reference::new(EntityId::from_raw(id), part);
    for (operation, references) in [
        (
            r#"{"op": "constrain", "relation": "fix", "first": {"id": 1, "near": [0, 0]}}"#,
            vec![part(1, Part::Start)],
        ),
        (
            r#"{"op": "constrain", "relation": "fix", "first": {"id": 2, "near": [0, 0]}}"#,
            vec![part(2, Part::Start)],
        ),
        (
            r#"{"op": "constrain", "relation": "coincident",
                "first": {"id": 2, "near": [0, 0]}, "second": {"id": 1, "near": [0, 0]}}"#,
            vec![part(2, Part::Start), part(1, Part::Start)],
        ),
    ] {
        let mut h = corner();
        h.session.run_intent(&document(operation)).unwrap();
        assert_eq!(held(&h), references, "{operation}");
    }

    // The part is the object's own, whatever the zoom: a point, which has no
    // curve; the centre of a circle far wider than the pick box, by itself
    // or by a point nowhere near it; the nearest vertex, and the first.
    let parts = [
        (Entity::from(PointEntity::new(p(7.0, 9.0))), "", Part::Point),
        (PointEntity::new(p(7.0, 9.0)).into(), "[7, 9]", Part::Point),
        (CircleEntity::new(p(0.0, 0.0), 5e3).into(), "", Part::Center),
        (
            CircleEntity::new(p(0.0, 0.0), 5e3).into(),
            "[5000, 0]",
            Part::Center,
        ),
        (
            LineEntity::new(p(0.0, 0.0), p(100.0, 0.0)).into(),
            "",
            Part::Start,
        ),
        (
            LineEntity::new(p(0.0, 0.0), p(100.0, 0.0)).into(),
            "[70, 0]",
            Part::End,
        ),
        (
            PolylineEntity::new(vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 80.0)], false).into(),
            "[90, 60]",
            Part::Vertex(2),
        ),
        (
            PolylineEntity::new(vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 80.0)], false).into(),
            "",
            Part::Vertex(0),
        ),
    ];
    for (entity, near, expected) in parts {
        let near = if near.is_empty() {
            String::new()
        } else {
            format!(r#", "near": {near}"#)
        };
        let mut h = Harness::with_entities([entity.clone()]);
        h.session
            .run_intent(&document(&format!(
                r#"{{"op": "constrain", "relation": "fix", "first": {{"id": 1{near}}}}}"#
            )))
            .unwrap_or_else(|e| panic!("{entity:?}{near}: {e:?}"));
        assert_eq!(held(&h), [part(1, expected)], "{entity:?}{near}");
    }

    // A point joined to a circle's centre, neither with `near`.
    let mut h = Harness::with_entities([
        Entity::from(PointEntity::new(p(500.0, 0.0))),
        CircleEntity::new(p(0.0, 0.0), 300.0).into(),
    ]);
    h.session
        .run_intent(&document(
            r#"{"op": "constrain", "relation": "coincident", "first": {"id": 1}, "second": {"id": 2}}"#,
        ))
        .unwrap();
    assert_eq!(held(&h), [part(1, Part::Point), part(2, Part::Center)]);

    // One with no such part says so.
    let mut h =
        Harness::with_entities([EllipseEntity::new(p(0.0, 0.0), Vec2::new(40.0, 0.0), 0.5).into()]);
    let outcome = h.session.run_intent(&document(
        r#"{"op": "constrain", "relation": "fix", "first": {"id": 1}}"#,
    ));
    assert!(
        matches!(outcome, Err(RunError::Refused { operation: 0, .. })),
        "{outcome:?}"
    );

    // The object named is on a layer that is locked, or off: refused, and
    // the one that is there is not taken in its place.
    for state in ["LO", "OFF"] {
        let mut h = Harness::new();
        h.enter_all(&["LINE", "0,0", "100,0", ""]);
        h.enter_all(&["LAYER", "N", "OTHER", "S", "OTHER", ""]);
        h.enter_all(&["LINE", "0,0", "0,50", ""]);
        h.enter_all(&["LAYER", "S", "0", state, "OTHER", ""]);
        let ids = h.ids();
        let id = ids[1].raw();
        let outcome = h.session.run_intent(&document(&format!(
            r#"{{"op": "constrain", "relation": "fix", "first": {{"id": {id}, "near": [0, 0]}}}}"#
        )));
        assert!(
            matches!(outcome, Err(RunError::Refused { operation: 0, .. })),
            "{state}: {outcome:?}"
        );
        assert_eq!(held(&h), [], "{state}");
    }
}

/// A grid of a construction line is refused with ARRAYGRID's reason, though
/// the command ends before the answers the intent has for it.
#[test]
fn a_grid_of_a_construction_line_is_refused_with_its_reason() {
    let mut h = Harness::new();
    h.enter_all(&["RECTANG", "0,0", "100,60", "CIRCLE", "10,10", "3"]);
    h.enter_all(&["XLINE", "V", "10,40", ""]);
    let ids = h.ids();
    let before = h.session.drawing().revision();
    let outcome = h.session.run_intent(&document(&format!(
        r#"{{"op": "grid_array", "targets": [{}, {}], "inside": [50, 30], "column_spacing": 20}}"#,
        ids[1].raw(),
        ids[2].raw()
    )));
    assert_eq!(
        outcome,
        Err(RunError::Refused {
            operation: 0,
            command: "ARRAYGRID",
            reason: "A construction line has no end, so no copy of it fits inside a boundary."
                .to_owned(),
        })
    );
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(h.session.drawing().revision(), before);
}

/// #593: what a click would not find — on a layer that is off — an ID does
/// not reach either.
#[test]
fn a_pick_of_an_object_on_a_layer_that_is_off_is_refused() {
    let mut h = Harness::new();
    h.enter_all(&["LINE", "0,0", "100,0", ""]);
    let id = h.ids()[0].raw();
    h.enter_all(&["LAYER", "N", "OTHER", "S", "OTHER", "OFF", "0", ""]);
    assert_eq!(h.session.drawing().shown().count(), 0, "{:?}", h.log());
    let outcome = h.session.run_intent(&document(&format!(
        r#"{{"op": "offset", "target": {{"id": {id}}}, "distance": 10, "toward": [50, 30]}}"#
    )));
    assert!(
        matches!(outcome, Err(RunError::Refused { operation: 0, .. })),
        "{outcome:?}"
    );
    assert_eq!(h.session.drawing().len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any valid document runs on a drawing with a few objects without a
    /// panic: every operation runs, or stops the run with a typed refusal,
    /// and the session is idle after.
    #[test]
    fn any_valid_document_runs_or_is_refused_typed(intent in cad_intent::testing::intent(5)) {
        let mut h = Harness::with_entities([
            Entity::Line(LineEntity::new(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0))),
            Entity::Line(LineEntity::new(Point2::new(50.0, -50.0), Point2::new(50.0, 50.0))),
            Entity::Circle(CircleEntity::new(Point2::new(0.0, 0.0), 30.0)),
        ]);
        let ids = h.ids();
        prop_assert!(ids.contains(&EntityId::from_raw(1)));
        let _ = h.session.run_intent(&intent);
        prop_assert_eq!(h.prompt(), "Command:");
    }
}

/// #261: TRIM and EXTEND choose their edges from nothing as they start;
/// the edges an operation names are chosen at their prompt all the same.
#[test]
fn trim_and_extend_take_the_edges_named_not_every_object() {
    let h = run(r#"
        {"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "line", "points": [[0, 20], [100, 20]]},
        {"op": "line", "points": [[50, -10], [50, 40]]},
        {"op": "trim", "edges": [1], "targets": [{"id": 3, "near": [50, 30]}]}
    "#);
    // Cut at the first line alone: every object an edge would have cut
    // only the piece above the second.
    assert!(
        h.lines()
            .iter()
            .any(|l| l.start == Point2::new(50.0, -10.0) && l.end == Point2::new(50.0, 0.0)),
        "{:?}",
        h.lines()
    );
}

/// #261: a command that goes on after refusing — OFFSET asks for the next
/// object — ends having changed nothing; the operation is refused with
/// the command's words, for the reply to explain.
#[test]
fn an_edit_that_changes_nothing_is_refused_with_the_reason() {
    let mut h = Harness::new();
    h.enter_all(&["C", "0,0", "10"]);
    let before = h.session.drawing().revision();
    let inward =
        document(r#"{"op": "offset", "target": {"id": 1}, "distance": 20, "toward": [0, 0]}"#);
    assert_eq!(
        h.session.run_intent(&inward),
        Err(RunError::Refused {
            operation: 0,
            command: "OFFSET",
            reason: "The offset would leave nothing.".to_owned()
        })
    );
    assert_eq!(h.session.drawing().revision(), before);
    assert_eq!(h.prompt(), "Command:");
}

/// The reason a document of one operation is refused with, on a drawing in
/// metres of a line and a circle.
fn refusal(operation: &str) -> String {
    let mut h = Harness::with_entities([
        LineEntity::new(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0)).into(),
        CircleEntity::new(Point2::new(0.0, 80.0), 10.0).into(),
    ])
    .in_unit(LengthUnit::Metres);
    let revision = h.session.drawing().revision();
    let outcome = h.session.run_intent(&document(operation));
    assert_eq!(h.prompt(), "Command:", "{operation}");
    assert_eq!(h.session.drawing().revision(), revision, "{operation}");
    match outcome {
        Err(RunError::Refused { reason, .. }) => reason,
        other => panic!("{operation}: {other:?}"),
    }
}

/// #597: the reason is what the command said of the answer it did not take,
/// not of the answers after it, typed where they answer nothing: a brief
/// refused was asked for again, and given the plan's corner to read.
#[test]
fn a_refusal_gives_the_reason_of_the_answer_that_was_refused() {
    let plan = |more: &str, room: &str| {
        refusal(&format!(
            r#"{{"op": "floor_plan", "at": [0, 0], "brief": {{"terrain": {{"width": 12, "depth": 12}}, {more}
                "rooms": [{{"name": "living", "area": 20, "entrance": true}}, {{"name": "bedroom", "area": 12{room}}}]}}}}"#
        ))
    };
    for (more, room, reason) in [
        (
            r#""building": {"roof_pitch": 80},"#,
            "",
            "The roof's pitch must be between 0 and 75 degrees.",
        ),
        (
            r#""building": {"sill": 2.5},"#,
            "",
            "A window's sill must be below its head.",
        ),
        (
            r#""max_circulation": 1.5,"#,
            "",
            "The circulation's share must be between 0 and 1.",
        ),
        (
            "",
            r#", "max_aspect": 0.8"#,
            "The bedroom's aspect ratio must be 1 or more.",
        ),
        (
            "",
            r#", "entrance": true"#,
            "Only one room can be the entrance.",
        ),
    ] {
        assert_eq!(plan(more, room), reason);
    }

    // STAIR asks for the height again, or for a helix the width: not the
    // prompt it was at.
    let stair = |sizes: &str| refusal(&format!(r#"{{"op": "stair", "at": [0, 0], {sizes}}}"#));
    // Millimetres in a drawing of metres.
    assert_eq!(
        stair(r#""height": 2800, "width": 1000"#),
        "No riser and tread keep Blondel's rule with these limits."
    );
    let reason = stair(r#""height": 2.8, "width": 0.6, "kind": "helical", "newel": 0.1"#);
    assert!(
        reason.starts_with("A full turn climbs only") && reason.ends_with("Make the stair wider."),
        "{reason}"
    );

    // An object not taken, and then the side to put it on.
    let reason = refusal(r#"{"op": "dim_radius", "target": {"id": 1}, "at": [50, 20]}"#);
    assert_eq!(
        reason,
        "A line has no radius to dimension: pick an arc or a circle."
    );
    // Said as the command began, of the selection it was given.
    let reason = refusal(r#"{"op": "members", "groups": [{"targets": [2], "width": 5}]}"#);
    assert_eq!(
        reason,
        "Only lines are made members: 1 other object left out."
    );
    // A second group with nothing for the command in it: its width went to
    // a prompt for objects, and the members were made without it.
    let reason = refusal(
        r#"{"op": "members", "groups": [{"targets": [1], "width": 5}, {"targets": [2], "width": 8}]}"#,
    );
    assert_eq!(
        reason,
        "Only lines are made members: 1 other object left out."
    );
}

/// #597: a command that says something and comes back to a prompt it has
/// been at has not refused what it goes on from.
#[test]
fn a_command_that_speaks_and_goes_on_is_not_refused() {
    // A second group with a circle among its lines, left out, and a width.
    let h = run(r#"{"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "line", "points": [[0, 50], [100, 50]]},
        {"op": "circle", "center": [0, 90], "radius": 5},
        {"op": "members", "groups": [{"targets": [1], "width": 5}, {"targets": [2, 3], "width": 8}]}"#);
    assert!(
        h.log()
            .iter()
            .any(|l| l == "Only lines are made members: 1 other object left out.")
    );
    assert_eq!(h.log().last().unwrap(), "2 members made from 2 lines.");
    // The third plan of a brief with one or two: round past the last.
    let h = run(
        r#"{"op": "floor_plan", "at": [0, 0], "alternative": 3, "brief": {"terrain": {"width": 23, "depth": 37}, "rooms": [{"name": "room", "area": 9}]}}"#,
    );
    let said = h.log().last().unwrap().clone();
    assert!(said.contains(" drawn: 1 rooms"), "{said}");
}

fn parameters(h: &Harness) -> Vec<String> {
    let mut names: Vec<String> = h
        .session
        .drawing()
        .constraints()
        .iter()
        .filter_map(|(_, c)| c.kind.value().map(|v| format!("{} = {v}", c.name)))
        .collect();
    names.sort();
    names
}

/// #325: `erase` takes the selection or named objects away; a plan drawn
/// is a group whose description holds its brief, which the context the
/// AI is sent carries, so the plan is drawn again revised — erased, then
/// planned anew with windows, at the same place.
#[test]
fn erase_removes_objects_and_a_drawn_plan_is_revised_from_its_groups_brief() {
    let mut h = run(r#"
        {"op": "circle", "center": [0, 0], "radius": 10},
        {"op": "line", "points": [[0, 50], [100, 50]]},
        {"op": "erase", "targets": "selection"},
        {"op": "circle", "center": [50, 0], "radius": 5},
        {"op": "erase", "targets": [1]}
    "#);
    assert_eq!(kinds(&h), ["circle"]);
    let brief = r#"{"terrain": {"width": 12, "depth": 20}, "setbacks": {"front": 5},
        "rooms": [{"name": "living room", "area": 25, "entrance": true}, {"name": "kitchen", "area": 10},
                  {"name": "bedroom 1", "area": 12}, {"name": "bedroom 2", "area": 10}, {"name": "bathroom", "area": 5}],
        "adjacent": [["kitchen", "living room"]]}"#;
    h.session
        .run_intent(&document(&format!(
            r#"{{"op": "floor_plan", "brief": {brief}, "at": [100, 100]}}"#
        )))
        .unwrap();
    let drawn = h.session.drawing().len();
    assert!(drawn > 50);
    // Selected whole, the plan's group and its brief go with the request.
    let all: Vec<cad_core::EntityId> = h.session.drawing().entities().map(|(id, _)| id).collect();
    h.session.select_only(&all);
    let context = h.session.ai_context();
    assert_eq!(context.groups.len(), 1);
    let group = &context.groups[0];
    assert_eq!(group.name, "PLAN-1");
    assert_eq!(
        group.members,
        drawn - 1,
        "the plan's objects; the circle is not in it"
    );
    assert!(
        group.description.starts_with(r#"{"brief":{"#),
        "{}",
        group.description
    );
    assert!(
        group.description.contains(r#""at":[100,100]"#)
            && group.description.contains(r#""alternative":1"#)
    );
    // Revised as the AI would: erased, then planned again with windows.
    let revised = brief.trim_end_matches('}').to_owned() + r#", "windows": 1.5}"#;
    h.session
        .run_intent(&document(&format!(
            r#"{{"op": "erase", "targets": "selection"}}, {{"op": "floor_plan", "brief": {revised}, "at": [100, 100]}}"#
        )))
        .unwrap();
    let windows = h
        .session
        .drawing()
        .layers()
        .find("WINDOW")
        .expect("windows drawn");
    let drawing = h.session.drawing();
    let glass = drawing
        .entities()
        .filter(|(id, _)| drawing.properties(*id).is_some_and(|p| p.layer == windows))
        .count();
    assert!(glass >= 6, "{glass}");
    // The old plan's group went with its objects, so the name is free again.
    let groups: Vec<String> = drawing
        .groups()
        .iter()
        .map(|(_, g)| g.name.clone())
        .collect();
    assert_eq!(groups, ["PLAN-1"]);
    assert!(
        drawing
            .groups()
            .iter()
            .all(|(_, g)| g.description.contains(r#""windows":1.5"#))
    );
    assert!(!kinds(&h).contains(&"circle"), "the selection was erased");
}

/// #327: `dim_scale` sets the current style's scale, so the dimension that
/// follows is legible at a drawing 1200 units across: text 10, value 1200.
#[test]
fn dim_scale_draws_the_dimensions_that_follow_legibly() {
    let h = run(r#"
        {"op": "dim_scale", "scale": 4},
        {"op": "line", "points": [[0, 0], [1200, 0]]},
        {"op": "dim_linear", "from": [0, 0], "to": [1200, 0], "at": [600, -60]}
    "#);
    let drawing = h.session.drawing();
    assert_eq!(
        drawing
            .tables()
            .dim_style(drawing.current_dim_style())
            .scale,
        4.0
    );
    let dimension = drawing
        .entities()
        .find_map(|(_, e)| match e {
            Entity::Dimension(d) => Some(d),
            _ => None,
        })
        .unwrap();
    let layout = dimension.layout(drawing.tables().dim_style(dimension.style));
    assert_eq!(layout.text.as_ref().unwrap().height, 10.0);
    assert!((layout.value - 1200.0).abs() < 1e-9);
}

/// #329: `members` makes a truss's centrelines into members, chords 10
/// wide and webs 5, as the command does; the centrelines go.
#[test]
fn members_make_a_truss_of_its_centrelines() {
    let h = run(r#"
        {"op": "line", "points": [[0, 0], [1200, 0]]},
        {"op": "line", "points": [[0, 0], [600, 200]]},
        {"op": "line", "points": [[600, 200], [1200, 0]]},
        {"op": "line", "points": [[150, 50], [300, 0]]},
        {"op": "line", "points": [[300, 0], [450, 150]]},
        {"op": "line", "points": [[450, 150], [600, 0]]},
        {"op": "line", "points": [[600, 0], [750, 150]]},
        {"op": "line", "points": [[750, 150], [900, 0]]},
        {"op": "line", "points": [[900, 0], [1050, 50]]},
        {"op": "members", "groups": [
            {"targets": [1, 2, 3], "width": 10},
            {"targets": [4, 5, 6, 7, 8, 9], "width": 5}
        ]}
    "#);
    assert_eq!(kinds(&h), ["polyline"; 9]);
    assert!(
        h.entities()
            .iter()
            .all(|e| matches!(e, Entity::Polyline(p) if p.closed))
    );
}

/// #336: an isometric box's edges and a hole in its top, by points on the
/// isometric axes; the hole is the top plane's isocircle, as ELLIPSE
/// Isocircle draws it.
#[test]
fn isometric_operations_draw_on_the_axes() {
    let h = run(r#"
        {"op": "iso_polyline", "points": [[0, 0, 0], [40, 0, 0], [40, 30, 0], [0, 30, 0]], "closed": true},
        {"op": "iso_line", "points": [[40, 0, 0], [40, 0, 20]]},
        {"op": "iso_circle", "center": [20, 15, 20], "radius": 8}
    "#);
    assert_eq!(kinds(&h), ["polyline", "line", "other"]);
    let edge = h.lines()[0];
    let corner = cad_core::iso::map(40.0, 0.0, 0.0);
    assert!(edge.start.distance_to(corner) < 1e-9);
    assert!((edge.end - edge.start - cad_core::Vec2::new(0.0, 20.0)).length() < 1e-9);
    let Entity::Ellipse(hole) = h.entities()[2].clone() else {
        panic!()
    };
    let mut typed = Harness::new();
    typed.enter_all(&["SNAP", "S", "I", "10", "ELLIPSE", "I", "0,0", "8"]);
    let Entity::Ellipse(by_hand) = typed.entities()[0].clone() else {
        panic!()
    };
    assert!(
        hole.center
            .distance_to(cad_core::iso::map(20.0, 15.0, 20.0))
            < 1e-9
    );
    assert!((hole.major - by_hand.major).length() < 1e-9);
    assert!((hole.ratio - by_hand.ratio).abs() < 1e-9);
}

/// #337: a plan and its façade in one document — the plan's group named
/// as the first free — the same drawing as typing them; the brief's
/// building gives the roof when the elevation does not.
#[test]
fn an_elevation_of_the_plan_just_drawn_is_the_one_typed() {
    let brief = r#"{"terrain": {"width": 15, "depth": 20}, "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10}], "windows": 1.2, "building": {"roof": "hip", "roof_pitch": 25}}"#;
    let by_intent = run(&format!(
        r#"{{"op": "floor_plan", "brief": {brief}}}, {{"op": "elevation", "plan": "PLAN-1", "side": "right", "at": [30, 0]}}"#
    ));
    let mut by_hand = Harness::new();
    by_hand.enter_all(&["FLOORPLAN", "B", brief, "", ""]);
    by_hand.enter_all(&["ELEVATION", "N", "PLAN-1", "R", "", "", "30,0"]);
    assert!(
        by_hand
            .log()
            .iter()
            .any(|l| l.starts_with("Right elevation of PLAN-1")),
        "{:?}",
        by_hand.log()
    );
    assert_eq!(by_intent.entities(), by_hand.entities());
    // The hip roof of the brief, its pitch the brief's.
    let drawing = by_intent.session.drawing();
    let roof = drawing.layers().find("ELEV-ROOF").expect("a roof drawn");
    assert!(
        drawing
            .entities()
            .any(|(id, _)| drawing.properties(id).is_some_and(|p| p.layer == roof))
    );
}

/// #614: 200 walls that cross froze the page for over a minute, and as long
/// again to show them as a proposal and to accept it: the faces, the group
/// that holds them, and the selection that grows to it each looked at every
/// line for every line. The bound is generous, for an unoptimised build on
/// a machine busy with something else: it took minutes.
#[test]
fn a_plan_of_many_walls_is_proposed_and_accepted_at_once() {
    let walls: Vec<String> = (0..100)
        .flat_map(|i| {
            let c = i * 4000 + 2000;
            [
                format!(r#"{{"from": [0, {c}], "to": [400000, {c}], "thickness": 200}}"#),
                format!(r#"{{"from": [{c}, 0], "to": [{c}, 400000], "thickness": 200}}"#),
            ]
        })
        .collect();
    let intent = document(&format!(
        r#"{{"op": "walls", "walls": [{}]}}"#,
        walls.join(", ")
    ));
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let started = std::time::Instant::now();
    h.session.propose(intent);
    h.session.accept_proposal();
    let summary = h.session.selection_summary();
    assert_eq!(h.entities().len(), 40_800);
    assert_eq!(summary.count, 40_800);
    assert_eq!(summary.groups, ["WALLS-1"]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

/// #338: a section through a plan drawn by the same document is the one
/// typed.
#[test]
fn a_building_section_is_the_one_typed() {
    let brief = r#"{"terrain": {"width": 15, "depth": 20}, "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10}], "windows": 1.2}"#;
    let by_intent = run_in(
        metres(),
        &format!(
            r#"{{"op": "floor_plan", "brief": {brief}}}, {{"op": "building_section", "plan": "PLAN-1", "from": [0, 2], "to": [15, 2], "at": [0, -12]}}"#
        ),
    );
    let mut by_hand = metres();
    by_hand.enter_all(&["FLOORPLAN", "B", brief, "", ""]);
    by_hand.enter_all(&["BSECTION", "N", "PLAN-1", "0,2", "15,2", "0,-12"]);
    assert!(
        by_hand
            .log()
            .iter()
            .any(|l| l.starts_with("Section A-A of PLAN-1")),
        "{:?}",
        by_hand.log()
    );
    assert_eq!(by_intent.entities(), by_hand.entities());
}

/// #610: views of one document with no `at` each take a place of their own,
/// the ones Enter takes; they lay on each other.
#[test]
fn views_without_a_place_do_not_lie_on_each_other() {
    let brief = r#"{"terrain": {"width": 15, "depth": 20}, "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10}], "windows": 1.2}"#;
    let metres = || {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "m"]);
        h
    };
    let intent = document(&format!(
        r#"{{"op": "floor_plan", "brief": {brief}}}, {{"op": "elevation", "plan": "PLAN-1", "side": "front"}}, {{"op": "elevation", "plan": "PLAN-1", "side": "left"}}, {{"op": "building_section", "plan": "PLAN-1", "from": [0, 2], "to": [15, 2]}}"#
    ));
    let mut by_intent = metres();
    by_intent.session.run_intent(&intent).unwrap();
    let mut by_hand = metres();
    by_hand.enter_all(&["FLOORPLAN", "B", brief, "", ""]);
    by_hand.enter_all(&["ELEVATION", "N", "PLAN-1", "F", "", ""]);
    by_hand.enter_all(&["ELEVATION", "N", "PLAN-1", "L", "", ""]);
    by_hand.enter_all(&["BSECTION", "N", "PLAN-1", "0,2", "15,2", ""]);
    assert_eq!(by_intent.entities(), by_hand.entities());
    let drawing = by_intent.session.drawing();
    let mark = drawing.layers().find("SECT-MARK");
    let boxes = ["ELEV-1", "ELEV-2", "SECT-1"].map(|name| {
        let (_, group) = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == name)
            .unwrap();
        group
            .members
            .iter()
            .filter(|id| drawing.properties(**id).map(|p| p.layer) != mark)
            .map(|id| drawing.entity(*id).unwrap().bounds(drawing.tables()))
            .reduce(|a, b| a.union(&b))
            .unwrap()
    });
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            assert!(!a.intersects(b), "{a:?} {b:?}");
        }
    }
}

/// #339: a part's views by intent are the ones typed.
#[test]
fn part_views_are_the_ones_typed() {
    let part = r#"{"profile": [[0, 0], [100, 0], [100, 20], [30, 20], [30, 60], [0, 60]], "depth": 40, "holes": [{"axis": "z", "at": [70, 20], "diameter": 10}]}"#;
    let by_intent = run(&format!(
        r#"{{"op": "part_views", "part": {part}, "section": true, "at": [10, 10]}}"#
    ));
    let mut by_hand = Harness::new();
    by_hand.enter_all(&["PARTVIEWS", "J", part, "F", "Y", "10,10"]);
    assert!(
        by_hand
            .log()
            .iter()
            .any(|l| l.starts_with("Part views drawn as PART-1")),
        "{:?}",
        by_hand.log()
    );
    assert_eq!(by_intent.entities(), by_hand.entities());
}

/// #594: a part is in its document's units, as everything else in it is.
#[test]
fn a_parts_views_are_in_the_documents_units() {
    let units = ["mm", "cm", "m", "in", "ft"];
    for (document, drawing) in units
        .iter()
        .flat_map(|from| units.iter().map(move |to| (from, to)))
    {
        let run = |operation: &str| {
            let mut h = Harness::new();
            h.enter_all(&["UNITS", drawing]);
            let intent = parse(&format!(
                r#"{{"version": {VERSION}, "units": "{document}", "operations": [{operation}]}}"#
            ))
            .unwrap();
            h.session.run_intent(&intent).unwrap();
            h
        };
        let rectangle = run(r#"{"op": "rectangle", "corner": [2, 3], "opposite": [102, 53]}"#)
            .session
            .drawing()
            .extents()
            .unwrap();
        let views = run(
            r#"{"op": "part_views", "part": {"profile": [[0, 0], [100, 0], [100, 50], [0, 50]],
                "depth": 20, "holes": [{"axis": "y", "at": [50, 25], "diameter": 10}]}, "at": [2, 3]}"#,
        );
        // The front view's corner is `at`, and it is as wide and as high as
        // the rectangle: its edges are among the visible ones.
        let drawn = views.session.drawing();
        let edges: Vec<_> = drawn
            .entities()
            .filter(|(id, _)| {
                let layer = drawn.properties(*id).unwrap().layer;
                drawn.layers().get(layer).unwrap().name == "PART-VISIBLE"
            })
            .map(|(_, entity)| entity.bounds(drawn.tables()))
            .collect();
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * rectangle.max().x;
        assert!(
            edges.iter().any(|e| near(e.min().x, rectangle.min().x)
                && near(e.max().x, rectangle.max().x)
                && near(e.min().y, rectangle.min().y)),
            "{document} in {drawing}: {edges:?}"
        );
        assert!(
            edges.iter().any(|e| near(e.max().y, rectangle.max().y)),
            "{document} in {drawing}: {edges:?}"
        );
    }
}

/// #617: a closed outline that ends on its first point again is the one
/// that does not, with no side of no length.
#[test]
fn a_closed_outline_may_say_its_first_point_again() {
    let same = |repeated: &str, plain: &str| {
        let (repeated, plain) = (run(repeated), run(plain));
        assert!(!plain.entities().is_empty());
        assert_eq!(repeated.entities(), plain.entities());
        repeated
    };
    let mut h = same(
        r#"{"op": "polyline", "points": [[0, 0], [100, 0], [100, 50], [0, 0]], "closed": true}"#,
        r#"{"op": "polyline", "points": [[0, 0], [100, 0], [100, 50]], "closed": true}"#,
    );
    let [Entity::Polyline(triangle)] = &h.entities()[..] else {
        panic!("{:?}", h.entities())
    };
    assert_eq!((triangle.vertices.len(), triangle.closed), (3, true));
    h.enter_all(&["EXPLODE", "ALL", ""]);
    let sides = h.lines();
    assert_eq!(sides.len(), 3);
    assert!(sides.iter().all(|s| s.start.distance_to(s.end) > 1.0));

    // Near enough to be the same point is the same.
    same(
        r#"{"op": "polyline", "points": [[0.3, 0], [100, 0], [100, 50], [0.30000000000000004, 0]], "closed": true}"#,
        r#"{"op": "polyline", "points": [[0.3, 0], [100, 0], [100, 50]], "closed": true}"#,
    );
    same(
        r#"{"op": "iso_polyline", "points": [[0, 0, 0], [40, 0, 0], [40, 30, 0], [0, 0, 0]], "closed": true}"#,
        r#"{"op": "iso_polyline", "points": [[0, 0, 0], [40, 0, 0], [40, 30, 0]], "closed": true}"#,
    );
    same(
        r#"{"op": "part_views", "part": {"profile": [[0, 0], [100, 0], [100, 50], [0, 0]], "depth": 20}}"#,
        r#"{"op": "part_views", "part": {"profile": [[0, 0], [100, 0], [100, 50]], "depth": 20}}"#,
    );

    // An open one that comes back to where it began keeps its last point:
    // that is its last side.
    let open =
        run(r#"{"op": "polyline", "points": [[0, 0], [100, 0], [100, 50], [0, 0]]}"#).entities();
    let [Entity::Polyline(open)] = &open[..] else {
        panic!("{open:?}")
    };
    assert_eq!((open.vertices.len(), open.closed), (4, false));
}

/// #340: a title block by intent is the one typed.
#[test]
fn a_title_block_is_the_one_typed() {
    let by_intent = run(
        r#"{"op": "title_block", "paper": "A3", "scale": 20, "title": "BRACKET", "number": "M-7", "projection": "third", "at": [-50, -50]}"#,
    );
    let mut by_hand = Harness::new();
    by_hand.enter_all(&[
        "TITLEBLOCK",
        "A3",
        "L",
        "20",
        "BRACKET",
        "M-7",
        "",
        "",
        "",
        "T",
        "-50,-50",
    ]);
    assert!(
        by_hand
            .log()
            .last()
            .unwrap()
            .starts_with("A3 landscape sheet drawn as TITLE-1"),
        "{:?}",
        by_hand.log()
    );
    assert_eq!(by_intent.entities(), by_hand.entities());
}

/// #331: `stair` draws what STAIR typed draws, in plan and in section; a
/// brief's stair room has its stair drawn in it, for its storey.
#[test]
fn a_stair_is_the_one_typed_and_a_briefs_stair_room_holds_one() {
    for (operation, typed) in [
        (
            r#"{"op": "stair", "height": 2.8, "width": 0.9, "kind": "u", "at": [1, 2]}"#,
            vec!["STAIR", "2.8", "0.9", "U", "Plan", "1,2", ""],
        ),
        (
            r#"{"op": "stair", "height": 3, "width": 1.2, "kind": "helical", "newel": 0.1, "view": "section", "at": [0, 0], "direction": 0}"#,
            vec!["STAIR", "3", "1.2", "Helical", "0.1", "Section", "0,0", "0"],
        ),
    ] {
        let by_intent = run_in(metres(), operation);
        let mut by_hand = metres();
        by_hand.enter_all(&typed);
        assert!(!by_intent.entities().is_empty());
        assert_eq!(by_intent.entities(), by_hand.entities(), "{operation}");
    }
    let h = run(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 15, "depth": 20}, "rooms": [
            {"name": "living", "area": 24, "entrance": true},
            {"name": "kitchen", "area": 10},
            {"name": "hall", "area": 12, "stair": true}
        ], "adjacent": [["living", "kitchen"], ["living", "hall"]], "storey_height": 3}}"#,
    );
    let texts: Vec<String> = h
        .entities()
        .into_iter()
        .filter_map(|e| match e {
            Entity::Text(t) => Some(t.content),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"18 R × 16.7 / T 29.7".to_owned()),
        "{texts:?}"
    );
    assert!(h.session.drawing().layers().find("STAIR").is_some());
}

/// #274: a plate made, its parameters in the context the AI is sent, then
/// widened by its width parameter with its holes keeping their places from
/// the edges; a parameter that is not there refused with the reason.
#[test]
fn a_part_is_widened_by_its_parameter_and_its_holes_follow() {
    let mut h = run(
        r#"{"op": "plate", "corner": [0, 0], "width": 120, "height": 80, "hole_diameter": 8, "hole_offset": 10}"#,
    );
    let context = h.session.ai_context();
    assert_eq!(context.objects.len(), 8, "the plate is the selection");
    assert!(
        context
            .parameters
            .iter()
            .any(|p| p.starts_with("d1 = 120: horizontal distance, id ")),
        "{:?}",
        context.parameters
    );
    assert!(
        context
            .parameters
            .iter()
            .any(|p| p.starts_with("dia1 = 8: diameter, of id ")),
        "{:?}",
        context.parameters
    );
    h.session
        .run_intent(&document(
            r#"{"op": "set_parameter", "name": "d1", "value": 140}"#,
        ))
        .unwrap();
    assert!(h.session.drawing().unsatisfied_constraints().is_empty());
    let xs: Vec<f64> = h
        .entities()
        .iter()
        .filter_map(|e| match e {
            Entity::Line(l) => Some([l.start.x, l.end.x]),
            _ => None,
        })
        .flatten()
        .collect();
    let (left, right) = (
        xs.iter().copied().fold(f64::INFINITY, f64::min),
        xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    assert!((right - left - 140.0).abs() < 1e-6, "{left} {right}");
    for hole in h.entities().iter().filter_map(|e| match e {
        Entity::Circle(c) => Some(*c),
        _ => None,
    }) {
        let from_edge = (hole.center.x - left).min(right - hole.center.x);
        assert!((from_edge - 10.0).abs() < 1e-6, "{hole:?}");
    }
    assert!(parameters(&h).contains(&"d1 = 140".to_owned()));

    let error = h
        .session
        .run_intent(&document(
            r#"{"op": "set_parameter", "name": "d99", "value": 5}"#,
        ))
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused { reason, .. } if reason == "No parameter called \"d99\"."),
        "{error:?}"
    );
}

/// An edit the constraints cannot take is refused with the solver's
/// reason, and the drawing is as it was: six holes a chord of 50 apart
/// do not go round a circle 40 across.
#[test]
fn a_parameter_the_constraints_cannot_take_is_refused_with_the_reason() {
    let mut h = run(
        r#"{"op": "bolt_circle", "center": [0, 0], "pitch_diameter": 100, "count": 6, "hole_diameter": 10}"#,
    );
    let context = h.session.ai_context();
    let pitch = context
        .parameters
        .iter()
        .find(|p| p.contains("= 100: diameter"))
        .and_then(|p| p.split(' ').next())
        .unwrap_or_else(|| panic!("{:?}", context.parameters))
        .to_owned();
    let revision = h.session.drawing().revision();
    let error = h
        .session
        .run_intent(&document(&format!(
            r#"{{"op": "set_parameter", "name": "{pitch}", "value": 40}}"#
        )))
        .unwrap_err();
    match &error {
        RunError::Refused {
            command, reason, ..
        } => {
            assert_eq!(*command, "-PARAMETERS");
            assert!(reason.starts_with("The edit would break"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(h.session.drawing().revision(), revision);

    // Two lines kept parallel cannot be made perpendicular.
    let mut h = run(r#"{"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "line", "points": [[0, 20], [100, 20]]},
        {"op": "constrain", "relation": "parallel", "first": {"id": 1}, "second": {"id": 2}}"#);
    let error = h
        .session
        .run_intent(&document(
            r#"{"op": "constrain", "relation": "perpendicular", "first": {"id": 1}, "second": {"id": 2}}"#,
        ))
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused { reason, .. } if reason == "It contradicts the other constraints."),
        "{error:?}"
    );
}

#[test]
fn geometric_and_dimensional_constraints_by_intent() {
    // Two lines made parallel: the second turns to the first.
    let h = run(r#"{"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "line", "points": [[0, 20], [100, 35]]},
        {"op": "constrain", "relation": "parallel", "first": {"id": 1}, "second": {"id": 2}}"#);
    let second = *h
        .session
        .drawing()
        .entity(EntityId::from_raw(2))
        .and_then(Entity::as_line)
        .unwrap();
    assert!((second.end.y - second.start.y).abs() < 1e-7, "{second:?}");
    assert!(h.session.drawing().unsatisfied_constraints().is_empty());

    // A line made horizontal, its length dimensioned and set; a circle's
    // diameter; the angle between two lines.
    let h = run(r#"{"op": "line", "points": [[0, 0], [100, 10]]},
        {"op": "constrain", "relation": "horizontal", "first": {"id": 1}},
        {"op": "constrain_dimension", "measure": "aligned", "of": {"id": 1}, "at": [50, -20], "value": 80},
        {"op": "circle", "center": [200, 0], "radius": 10},
        {"op": "constrain_dimension", "measure": "diameter", "of": {"id": 2}, "at": [220, 20], "value": 30},
        {"op": "line", "points": [[300, 0], [400, 0]]},
        {"op": "line", "points": [[300, 0], [350, 60]]},
        {"op": "constrain", "relation": "coincident", "first": {"id": 3, "near": [300, 0]}, "second": {"id": 4, "near": [300, 0]}},
        {"op": "constrain_dimension", "measure": "angular", "of": {"id": 3, "near": [350, 0]}, "and": {"id": 4, "near": [325, 30]}, "at": [330, 15], "value": 45}"#);
    assert_eq!(
        parameters(&h)[..2],
        ["ang1 = 0.7853981633974483".to_owned(), "d1 = 80".to_owned()]
    );
    let line = *h
        .session
        .drawing()
        .entity(EntityId::from_raw(1))
        .and_then(Entity::as_line)
        .unwrap();
    assert!((line.start.distance_to(line.end) - 80.0).abs() < 1e-6);
    assert!((line.end.y - line.start.y).abs() < 1e-7);
    match h.session.drawing().entity(EntityId::from_raw(2)) {
        Some(Entity::Circle(c)) => assert!((c.radius - 15.0).abs() < 1e-7),
        other => panic!("{other:?}"),
    }
    assert!(h.session.drawing().unsatisfied_constraints().is_empty());
}

/// A dimensional constraint between two points, and a fix at a point.
#[test]
fn constraints_at_points_take_the_point_named() {
    let h = run(r#"{"op": "line", "points": [[0, 0], [100, 0]]},
        {"op": "line", "points": [[100, 0], [100, 50]]},
        {"op": "constrain", "relation": "fix", "first": {"id": 1, "near": [0, 0]}},
        {"op": "constrain_dimension", "measure": "vertical", "points": [[0, 0], [100, 50]], "at": [120, 25], "value": 70}"#);
    let second = *h
        .session
        .drawing()
        .entity(EntityId::from_raw(2))
        .and_then(Entity::as_line)
        .unwrap();
    assert!((second.end.y - 70.0).abs() < 1e-6, "{second:?}");
    let first = *h
        .session
        .drawing()
        .entity(EntityId::from_raw(1))
        .and_then(Entity::as_line)
        .unwrap();
    assert!(first.start.distance_to(Point2::ORIGIN) < 1e-9, "{first:?}");
    assert!(
        first.end.distance_to(Point2::new(100.0, 0.0)) < 1e-9,
        "{first:?}"
    );
    assert_eq!(h.session.drawing().constraints().len(), 2);
}

/// #282: a floor plan by intent — its brief, where it goes, which of the
/// plans — is the drawing FLOORPLAN makes from the same brief; one that
/// cannot be built is refused with the generator's reason.
#[test]
fn a_floor_plan_by_intent_is_the_one_floorplan_draws() {
    let brief = r#"{"terrain": {"width": 15, "depth": 20}, "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10}, {"name": "bedroom", "area": 12}, {"name": "bath", "area": 4.5}], "adjacent": [["living", "kitchen"]]}"#;
    let by_intent = run(&format!(
        r#"{{"op": "floor_plan", "brief": {brief}, "at": [10, 5], "alternative": 2}}"#
    ));
    let mut by_command = Harness::new();
    by_command.enter_all(&["FLOORPLAN", "B", brief, "10,5", "N", ""]);
    assert!(
        by_command.log().last().unwrap().starts_with("Plan 2 drawn"),
        "{:?}",
        by_command.log()
    );
    assert_eq!(by_intent.entities(), by_command.entities());
    assert!(by_intent.entities().len() > 20);
    // The first plan is another drawing.
    let first = run(&format!(
        r#"{{"op": "floor_plan", "brief": {brief}, "at": [10, 5]}}"#
    ));
    assert_ne!(first.entities(), by_intent.entities());

    let mut h = Harness::new();
    let error = h
        .session
        .run_intent(&document(
            r#"{"op": "floor_plan", "brief": {"terrain": {"width": 8, "depth": 8}, "rooms": [{"name": "living", "area": 40}, {"name": "bedroom", "area": 30}]}}"#,
        ))
        .unwrap_err();
    assert!(
        matches!(&error, RunError::Refused { command: "FLOORPLAN", reason, .. }
            if reason.starts_with("This cannot be built: The rooms need at least 66.5 m²")),
        "{error:?}"
    );
    assert!(h.entities().is_empty());
}

/// A spline passes through every point it is given, in order (#345): the
/// ogee of a spillway's crest, drawn through its surveyed points.
#[test]
fn a_spline_passes_through_its_points() {
    let h = run(
        r#"{"op": "spline", "points": [[0, 110], [2, 109.5], [5, 107.5], [8, 104.5], [12, 100], [16, 96], [20, 92]]}"#,
    );
    let entities = h.entities();
    let [Entity::Spline(spline)] = entities.as_slice() else {
        panic!("{entities:?}");
    };
    let wanted = [
        (0.0, 110.0),
        (2.0, 109.5),
        (5.0, 107.5),
        (8.0, 104.5),
        (12.0, 100.0),
        (16.0, 96.0),
        (20.0, 92.0),
    ];
    assert_eq!(spline.fit, wanted.map(|(x, y)| Point2::new(x, y)).to_vec());
    // The curve itself goes through each, at the parameter it was fitted
    // at: the spline interpolates, it does not approximate.
    let curve = spline.spline();
    let parameters = cad_geometry::spline::fit_parameters(&spline.fit);
    for (at, t) in spline.fit.iter().zip(parameters) {
        let on = curve.point_at(t);
        assert!(on.distance_to(*at) < 1e-9, "{at:?}: the curve is at {on:?}");
    }
}

/// A hatch fills the loop around a point, or the loops of its targets,
/// with the pattern, angle, and scale asked for (#345); a pattern the
/// table does not have is refused, and nothing is drawn.
#[test]
fn a_hatch_fills_its_boundary_with_its_pattern() {
    let h = run(r#"
        {"op": "rectangle", "corner": [0, 0], "opposite": [100, 50]},
        {"op": "hatch", "inside": [50, 25], "pattern": "ANSI31", "angle": 15, "scale": 2}
    "#);
    let entities = h.entities();
    let Entity::Hatch(hatch) = &entities[1] else {
        panic!("{entities:?}");
    };
    assert_eq!(hatch.loops.len(), 1);
    match &hatch.style {
        cad_document::HatchStyle::Pattern {
            name, angle, scale, ..
        } => {
            assert_eq!(name, "ANSI31");
            assert!((angle - 15f64.to_radians()).abs() < 1e-12);
            assert_eq!(*scale, 2.0);
        }
        other => panic!("{other:?}"),
    }

    // What was just drawn, as the targets: solid by default.
    let h = run(r#"
        {"op": "polyline", "points": [[0, 0], [40, 0], [40, 30], [0, 30]], "closed": true},
        {"op": "hatch", "targets": "selection"}
    "#);
    let entities = h.entities();
    let Entity::Hatch(hatch) = &entities[1] else {
        panic!("{entities:?}");
    };
    assert_eq!(hatch.style, cad_document::HatchStyle::Solid);

    let mut h = Harness::new();
    let refused = document(
        r#"
        {"op": "rectangle", "corner": [0, 0], "opposite": [100, 50]},
        {"op": "hatch", "inside": [50, 25], "pattern": "AR-CONC"}
    "#,
    );
    match h.session.run_intent(&refused) {
        Err(RunError::Refused {
            operation: 1,
            command: "HATCH",
            reason,
        }) => assert!(reason.contains("AR-CONC"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(h.prompt(), "Command:");
}

/// A composed sheet by intent (#351, ADR-0041): each view's operations
/// drawn in its own coordinates, then placed together — the same sheet as
/// typing them and VIEWFRAME makes.
#[test]
fn views_of_a_sheet_are_drawn_in_their_own_coordinates_and_placed_together() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "BLOCK", "projection": "third", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}]},
        {"op": "view", "id": "left", "title": "LEFT SIDE", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
            {"op": "rectangle", "corner": [-40, 0], "opposite": [0, 60]}]},
        {"op": "view", "id": "top", "placed": "projected", "of": "front", "looking": "from_above", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 40]}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let sheet = crate::compose::sheet_of(h.session.drawing()).unwrap();
    let views = crate::compose::views_on(h.session.drawing(), &sheet.group);
    let at = |id: &str| views.iter().find(|v| v.id == id).unwrap().origin;
    assert_eq!(views.len(), 3);
    assert_eq!(at("left").y, at("front").y);
    assert_eq!(at("top").x, at("front").x);
    assert!(at("left").x < at("front").x && at("top").y > at("front").y);

    // Typed: the same.
    let mut t = Harness::new();
    t.enter_all(&[
        "UNITS",
        "mm",
        "TITLEBLOCK",
        "A3",
        "Landscape",
        "1",
        "BLOCK",
        "",
        "",
        "",
        "",
        "Third",
        "0,0",
    ]);
    t.enter_all(&["RECTANG", "0,0", "100,60"]);
    let front = *t.ids().last().unwrap();
    t.enter_all(&["RECTANG", "-40,0", "0,60"]);
    let left = *t.ids().last().unwrap();
    t.enter_all(&["RECTANG", "0,0", "100,40"]);
    let top = *t.ids().last().unwrap();
    t.session.select_only(&[front]);
    t.enter_all(&["VIEWFRAME", "0,0", "front", "", "Principal", "Yes"]);
    t.session.select_only(&[left]);
    t.enter_all(&[
        "",
        "0,0",
        "left",
        "LEFT SIDE",
        "PRojected",
        "front",
        "Left",
        "Yes",
    ]);
    t.session.select_only(&[top]);
    t.enter_all(&["", "0,0", "top", "", "PRojected", "front", "Above", "No"]);
    let typed = crate::compose::views_on(t.session.drawing(), "TITLE-1");
    for view in &views {
        let same = typed.iter().find(|v| v.id == view.id).unwrap();
        assert_eq!(same.origin, view.origin, "{}", view.id);
    }
}

/// A detail at its own scale by intent (#352): drawn true size, enlarged
/// by the program, its dimension reading true.
#[test]
fn a_detail_view_by_intent_is_drawn_at_its_ratio() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 3, "title": "SHAFT", "projection": "third", "at": [0, 0]},
        {"op": "view", "id": "detail", "title": "DETAIL A", "placed": "free", "ratio": 2, "operations": [
            {"op": "line", "points": [[0, 0], [10, 0]]},
            {"op": "dim_linear", "from": [0, 0], "to": [10, 0], "at": [5, -5]}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    let members = drawing
        .groups()
        .iter()
        .find(|(_, g)| g.name == "VIEW-detail")
        .map(|(_, g)| g.members.clone())
        .unwrap();
    let line = members.iter().find_map(|id| match drawing.entity(*id) {
        Some(Entity::Line(l)) => Some(l.start.distance_to(l.end)),
        _ => None,
    });
    assert!((line.unwrap() - 60.0).abs() < 1e-9);
    let shown = drawing.entities().find_map(|(_, e)| match e {
        Entity::Dimension(d) => d
            .layout(drawing.tables().dim_style(d.style))
            .text
            .map(|text| text.content),
        _ => None,
    });
    assert!(shown.unwrap().starts_with("10.00"));
}

/// A sheet at 1:1 with a view of `operations` placed as `how` says.
fn sheet_with_a_part(how: &str, operations: &str) -> Harness {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(&format!(
            r#"
        {{"op": "title_block", "paper": "A2", "scale": 1, "title": "PART", "at": [0, 0]}},
        {{"op": "view", "id": "part", {how}, "operations": [{operations}]}}
    "#
        )))
        .unwrap_or_else(|e| panic!("{operations}: {e:?}: {:?}", h.log()));
    h
}

/// The drawing's constraints: how many are geometric, and the names and
/// values of the dimensional ones.
fn constraints_of(h: &Harness) -> (usize, Vec<(String, f64)>) {
    let rows = h.session.drawing().constraints();
    let dimensional: Vec<(String, f64)> = rows
        .iter()
        .filter_map(|(_, c)| Some((c.name.clone(), c.kind.value()?)))
        .collect();
    (rows.iter().count() - dimensional.len(), dimensional)
}

/// The box of what the view draws but its text and dimensions, its size.
fn drawn_size(h: &Harness) -> Vec2 {
    let drawing = h.session.drawing();
    let (_, group) = drawing
        .groups()
        .iter()
        .find(|(_, g)| g.name == "VIEW-part")
        .unwrap();
    let b = group
        .members
        .iter()
        .filter_map(|id| drawing.entity(*id))
        .filter(|e| !matches!(e, Entity::Text(_) | Entity::Dimension(_)))
        .map(|e| e.bounds(drawing.tables()))
        .reduce(|a, b| a.union(&b))
        .unwrap();
    b.max() - b.min()
}

/// #596: a view at its own scale holds any part the generators make. It is
/// a picture of the part, so its lengths and radii are no longer held to
/// the true ones, which refused it; what shapes the part still holds.
#[test]
fn a_view_at_its_own_scale_holds_every_generated_part() {
    let free = r#""placed": "free""#;
    for part in [
        r#"{"op": "plate", "corner": [0, 0], "width": 40, "height": 30}"#,
        r#"{"op": "plate", "corner": [0, 0], "width": 40, "height": 30, "fillet": 5, "hole_diameter": 4, "hole_offset": 6}"#,
        r#"{"op": "plate", "corner": [0, 0], "width": 40, "height": 30, "chamfer": 3}"#,
        r#"{"op": "slot", "center": [0, 0], "length": 30, "width": 10, "angle": 20}"#,
        r#"{"op": "hole_pattern", "first": [0, 0], "diameter": 5, "rows": 2, "columns": 3, "row_spacing": 12, "column_spacing": 15}"#,
        r#"{"op": "bolt_circle", "center": [0, 0], "pitch_diameter": 50, "count": 6, "hole_diameter": 6, "start_angle": 15}"#,
        r#"{"op": "round_flange", "center": [0, 0], "outer_diameter": 80, "bore_diameter": 25, "pitch_diameter": 55, "count": 6, "hole_diameter": 8}"#,
        r#"{"op": "rectangular_flange", "center": [0, 0], "width": 60, "height": 50, "bore_diameter": 20, "hole_diameter": 6, "hole_offset": 8}"#,
    ] {
        let at_sheet = sheet_with_a_part(free, part);
        let (relations, sizes) = constraints_of(&at_sheet);
        assert!(!sizes.is_empty(), "{part}");
        for (scale, k) in [("2:1", 2.0), ("1:2", 0.5)] {
            let scaled = sheet_with_a_part(&format!(r#"{free}, "scale": "{scale}""#), part);
            let (kept, left) = constraints_of(&scaled);
            assert_eq!(kept, relations, "{scale} {part}");
            // A pattern's angle may stay: it is one at any scale.
            assert!(
                left.iter().all(|(name, _)| name.starts_with("ang")),
                "{scale} {part}: {left:?}"
            );
            let (was, is) = (drawn_size(&at_sheet), drawn_size(&scaled));
            assert!(
                (is.x - k * was.x).abs() < 1e-6 && (is.y - k * was.y).abs() < 1e-6,
                "{scale} {part}: {was:?} became {is:?}"
            );
        }
    }
}

/// #596: only what the scale makes untrue is taken out — of the view that
/// is scaled. An angle holds at any scale, and its dimension line goes with
/// it; the lengths of a view at the sheet's scale stay, said or not.
#[test]
fn a_scaled_view_keeps_its_angles_and_other_views_their_lengths() {
    let framed = |scale: &str| {
        let mut h = run(r#"{"op": "line", "points": [[0, 0], [40, 0]]},
            {"op": "line", "points": [[0, 0], [30, 30]]},
            {"op": "constrain_dimension", "measure": "angular", "of": {"id": 1, "near": [35, 0]}, "and": {"id": 2, "near": [25, 25]}, "at": [20, 8]},
            {"op": "constrain_dimension", "measure": "aligned", "of": {"id": 1}, "at": [20, -8]},
            {"op": "dim_linear", "from": [0, 0], "to": [40, 0], "at": [20, -20]}"#);
        let wedge = h.ids();
        h.session
            .run_intent(&document(
                r#"{"op": "title_block", "paper": "A2", "scale": 1, "title": "PART", "at": [0, 0]}"#,
            ))
            .unwrap();
        h.session.select_only(&wedge);
        h.enter_all(&["VIEWFRAME", "0,0", "part", "", "Free", scale, "No"]);
        assert!(
            h.log().last().unwrap().starts_with("1 view placed"),
            "{scale}: {:?}",
            h.log()
        );
        h
    };
    for scale in ["", "1:1"] {
        let (_, sizes) = constraints_of(&framed(scale));
        let names: Vec<&str> = sizes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["ang1", "d1"], "{scale:?}");
    }
    let mut h = framed("2:1");
    // One undo brings the length back with the lines it is of.
    h.undo();
    assert_eq!(constraints_of(&h).1.len(), 2);
    h.redo();
    let (_, sizes) = constraints_of(&h);
    assert_eq!(sizes.len(), 1, "{sizes:?}");
    assert!(sizes[0].0 == "ang1" && (sizes[0].1 - 45f64.to_radians()).abs() < 1e-9);
    let drawing = h.session.drawing();
    let sheet = crate::compose::sheet_of(drawing).unwrap();
    let origin = crate::compose::views_on(drawing, &sheet.group)[0].origin;
    let (_, angle) = drawing.constraints().iter().next().unwrap();
    let place = angle.place.unwrap();
    assert!(
        place.distance_to(origin + Vec2::new(40.0, 16.0)) < 1e-6,
        "{place:?} from {origin:?}"
    );
    // The dimension drawn still reads the true length.
    let shown = drawing.entities().find_map(|(_, e)| match e {
        Entity::Dimension(d) => d
            .layout(drawing.tables().dim_style(d.style))
            .text
            .map(|text| text.content),
        _ => None,
    });
    assert!(shown.unwrap().starts_with("40.00"));
    // A part beside it, at the sheet's scale, keeps its own.
    h.session
        .run_intent(&document(
            r#"{"op": "view", "id": "whole", "placed": "free", "operations": [
                {"op": "slot", "center": [0, 0], "length": 30, "width": 10}]}"#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let (_, sizes) = constraints_of(&h);
    assert!(
        sizes
            .iter()
            .filter(|(name, _)| !name.starts_with("ang"))
            .count()
            >= 2,
        "{sizes:?}"
    );
}

/// A detail at its own scale is that scale in any unit: a 2:1 detail on
/// a 1:3 sheet is drawn six times true size in centimetres and inches as
/// in millimetres. It was enlarged by the drawing units to the paper
/// millimetre instead, right only in millimetres: a print check at 1:1 on
/// a 1:5 sheet in centimetres came out 5 mm long rather than 50.
#[test]
fn a_detail_view_is_at_its_ratio_in_any_unit() {
    for (unit, length, mm_per_unit) in [("mm", 10.0, 1.0), ("cm", 1.0, 10.0), ("in", 0.5, 25.4)] {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", unit]);
        let operations = format!(
            r#"
        {{"op": "title_block", "paper": "A3", "scale": 3, "title": "SHAFT", "projection": "third", "at": [0, 0]}},
        {{"op": "view", "id": "detail", "title": "DETAIL A", "placed": "free", "scale": "2:1", "operations": [
            {{"op": "line", "points": [[0, 0], [{length}, 0]]}},
            {{"op": "dim_linear", "from": [0, 0], "to": [{length}, 0], "at": [{half}, -{half}]}}]}}
    "#,
            half = length / 2.0
        );
        h.session
            .run_intent(&document(&operations))
            .unwrap_or_else(|e| panic!("{unit}: {e:?}: {:?}", h.log()));
        let drawing = h.session.drawing();
        let sheet = crate::compose::sheet_of(drawing).unwrap();
        assert!((sheet.frame.scale() - 3.0).abs() < 1e-9, "{unit}");
        let members = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == "VIEW-detail")
            .map(|(_, g)| g.members.clone())
            .unwrap();
        let line = members
            .iter()
            .find_map(|id| match drawing.entity(*id) {
                Some(Entity::Line(l)) => Some(l.start.distance_to(l.end)),
                _ => None,
            })
            .unwrap();
        assert!((line - 6.0 * length).abs() < 1e-9, "{unit}: {line}");
        // On paper, twice its true length in millimetres.
        let mm = length * mm_per_unit;
        assert!(
            (line / sheet.frame.units_per_mm - 2.0 * mm).abs() < 1e-9,
            "{unit}: {} mm on paper",
            line / sheet.frame.units_per_mm
        );
        let shown = drawing
            .entities()
            .find_map(|(_, e)| match e {
                Entity::Dimension(d) => d
                    .layout(drawing.tables().dim_style(d.style))
                    .text
                    .map(|text| text.content),
                _ => None,
            })
            .unwrap();
        assert!(
            shown.starts_with(&format!("{length:.2}")),
            "{unit}: {shown}"
        );
    }
}

/// A section by intent (#353): its cut in the front view's own
/// coordinates, marked there once both are placed, the section titled.
#[test]
fn a_section_view_by_intent_is_marked_across_its_parent() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "BLOCK", "projection": "third", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}]},
        {"op": "view", "id": "aa", "placed": "section", "cut": {"of": "front", "from": [50, -10], "to": [50, 70], "toward": [100, 30]}, "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [60, 60]},
            {"op": "hatch", "inside": [30, 30], "pattern": "ANSI31"}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    assert!(drawing.groups().iter().any(|(_, g)| g.name == "SECTION-A"));
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "SECTION A-A"))
    );
}

/// A bill of materials and a balloon by intent (#354): the balloon's
/// leader starts where the front view put the point on the part, given in
/// the view's own coordinates; a part not in the bill is refused.
#[test]
fn a_bill_of_materials_and_a_balloon_by_intent() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "BLOCK", "projection": "third", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}]},
        {"op": "bill_of_materials", "parts": [{"number": 1, "name": "Block", "quantity": 1, "material": "Steel"}]},
        {"op": "balloon", "part": 1, "view": "front", "at": [100, 60], "to": [130, 80]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let front = crate::compose::views_on(h.session.drawing(), "TITLE-1")
        .into_iter()
        .find(|v| v.id == "front")
        .unwrap();
    let drawing = h.session.drawing();
    let leader = drawing
        .groups()
        .iter()
        .find(|(_, g)| g.name == "BALLOON-1-1")
        .and_then(|(_, g)| drawing.entity(g.members[0]))
        .unwrap();
    let Entity::Line(leader) = leader else {
        panic!("{leader:?}")
    };
    assert_eq!(
        leader.start,
        front.origin + cad_core::Vec2::new(100.0, 60.0)
    );

    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let refused = h.session.run_intent(&document(
        r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "BLOCK", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}]},
        {"op": "bill_of_materials", "parts": [{"number": 1, "name": "Block", "quantity": 1}]},
        {"op": "balloon", "part": 2, "view": "front", "at": [0, 0], "to": [10, 10]}
    "#,
    ));
    assert!(
        matches!(
            refused,
            Err(RunError::Refused {
                command: "BALLOON",
                ..
            })
        ),
        "{refused:?}"
    );
}

/// A chain of dimensions by intent (#355): DIMLINEAR then DIMCONTINUE, the
/// dimension line beyond the view's geometry on the side asked; a second
/// chain on that side beyond the first. And notes, placed as a view.
#[test]
fn a_dimension_chain_stands_beyond_the_geometry_and_the_chains_before() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "PLATE", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]},
            {"op": "dim_chain", "points": [[0, 0], [40, 0], [100, 0]], "side": "below"},
            {"op": "dim_chain", "points": [[0, 0], [100, 0]], "side": "below"}]},
        {"op": "notes", "lines": ["All dimensions in mm."], "width": 60}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    let mut dims: Vec<&cad_document::DimensionEntity> = drawing
        .entities()
        .filter_map(|(_, e)| match e {
            Entity::Dimension(d) => Some(d),
            _ => None,
        })
        .collect();
    assert_eq!(dims.len(), 3);
    let mut values: Vec<f64> = dims.iter().map(|d| d.value()).collect();
    values.sort_by(f64::total_cmp);
    assert_eq!(values, [40.0, 60.0, 100.0]);
    let front = crate::compose::views_on(drawing, "TITLE-1")
        .into_iter()
        .find(|v| v.id == "front")
        .unwrap();
    // The chain's two dimensions on one line, 10 below the plate; the
    // overall one further out.
    dims.sort_by(|a, b| a.value().total_cmp(&b.value()));
    let below = |d: &cad_document::DimensionEntity| front.origin.y - d.line_point.y;
    assert!((below(dims[0]) - below(dims[1])).abs() < 1e-9);
    assert!(below(dims[0]) >= 10.0 - 1e-9);
    assert!(
        below(dims[2]) > below(dims[0]) + 5.0,
        "{} {}",
        below(dims[2]),
        below(dims[0])
    );
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::MText(m) if m.content == "All dimensions in mm."))
    );
}

/// A chain measures along the axis its points spread along, said to
/// DIMLINEAR rather than left to where its line falls (#358): a point at
/// the same place along it as the one before makes no dimension, and the
/// chain draws the rest; a first dimension short beside the rest stays
/// horizontal; a horizontal chain said to the right still measures across.
#[test]
fn a_chain_point_that_measures_nothing_is_left_out() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A1", "scale": 50, "title": "PLATE", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]},
            {"op": "dim_chain", "points": [[0, 0], [40, 0], [40, 60], [100, 0]], "side": "below"}]},
        {"op": "view", "id": "road", "placed": "free", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [20000, 300]},
            {"op": "dim_chain", "points": [[0, 0], [3000, 0], [17000, 0], [20000, 0]], "side": "below"}]},
        {"op": "view", "id": "reactor", "placed": "free", "operations": [
            {"op": "circle", "center": [0, 0], "radius": 65},
            {"op": "dim_chain", "points": [[-65, 0], [65, 0]], "side": "right"}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let mut values: Vec<f64> = h
        .entities()
        .iter()
        .filter_map(|e| match e {
            Entity::Dimension(d) => Some(d.value()),
            _ => None,
        })
        .collect();
    values.sort_by(f64::total_cmp);
    // And a road's chain, its first dimension short beside a long one: as
    // an urban section's was, horizontal throughout.
    // A diameter's chain said to the right still measures across it. To a
    // hundredth: the sheet is moved to the middle of its paper after.
    let wanted = [40.0, 60.0, 130.0, 3000.0, 3000.0, 14000.0];
    assert_eq!(values.len(), wanted.len(), "{values:?}");
    for (value, wanted) in values.iter().zip(wanted) {
        assert!((value - wanted).abs() < 0.01, "{values:?}");
    }
}

/// An operation that makes nothing — a layer — leaves the selection as it
/// was (#358): a centre line drawn, its layer made, then the line moved onto
/// it by "the selection", as a pump sheet's side view did.
#[test]
fn a_layer_made_between_keeps_what_the_line_before_it_made_selected() {
    let h = run(r#"{"op": "line", "points": [[0, 0], [100, 0]]},
           {"op": "layer", "name": "CENTER", "linetype": "CENTER"},
           {"op": "set_properties", "targets": "selection", "layer": "CENTER"}"#);
    let drawing = h.session.drawing();
    let center = drawing.layers().find("CENTER").unwrap();
    assert!(
        drawing
            .entities()
            .all(|(id, _)| drawing.record(id).unwrap().properties.layer == center)
    );
}

/// A layer's lineweight by intent (version 23, #358): outlines at 0.5 mm,
/// set as LAYER's LWeight does; and the sheet's own layers drawn with the
/// weights their lines take — section marks heavier than a table's rules.
#[test]
fn a_layer_is_given_its_lineweight_and_the_sheet_layers_theirs() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"{"op": "layer", "name": "OUTLINE", "lineweight": "0.5", "current": true},
               {"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "front", "placed": "principal", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [60, 40]}]},
               {"op": "view", "id": "aa", "placed": "section", "cut": {"of": "front", "from": [30, -5], "to": [30, 45], "toward": [40, 20]},
                "operations": [{"op": "rectangle", "corner": [0, 0], "opposite": [20, 40]}]},
               {"op": "notes", "lines": ["Schematic."]}"#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    let weight = |name: &str| {
        drawing
            .layers()
            .get(drawing.layers().find(name).unwrap())
            .unwrap()
            .lineweight
    };
    use cad_document::Lineweight::Hundredths;
    assert_eq!(weight("OUTLINE"), Hundredths(50));
    assert_eq!(weight("SECTION-MARKS"), Hundredths(50));
    assert_eq!(weight("VIEW-TITLES"), Hundredths(35));
    assert_eq!(weight("NOTES"), Hundredths(25));
}

/// A view is staged clear of the sheet (#358): an A0 sheet at 1:1000 is
/// over a million millimetres wide, and its border and title block reached
/// into a view staged a million units away, cutting the hatch of a parcel
/// there into a strip.
#[test]
fn a_view_on_a_large_sheet_is_drawn_clear_of_the_sheet_itself() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"{"op": "title_block", "paper": "A0", "scale": 1000, "title": "U01", "at": [0, 0]},
               {"op": "view", "id": "plan", "placed": "free", "looking": "from_above", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [190000, 140000]},
                   {"op": "segments", "segments": [[[38000, 0], [38000, 140000]], [[152000, 0], [152000, 140000]]]},
                   {"op": "hatch", "inside": [171000, 20000], "pattern": "ANSI31", "scale": 1000}]}"#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let hatch = h
        .entities()
        .into_iter()
        .find_map(|e| match e {
            Entity::Hatch(hatch) => Some(hatch),
            _ => None,
        })
        .unwrap();
    assert!(
        (hatch.area() - 38000.0 * 140000.0).abs() < 1.0,
        "{}",
        hatch.area()
    );
}

/// Separate segments (version 23, #358): a row of parcel boundaries drawn
/// as pairs, each a line of its own — no line from one boundary's top to
/// the next one's foot, which a `line` through the same points draws.
#[test]
fn segments_are_lines_joined_to_nothing() {
    let h = run(
        r#"{"op": "segments", "segments": [[[38, 0], [38, 140]], [[76, 0], [76, 140]], [[114, 0], [114, 140]]]}"#,
    );
    let lines: Vec<(Point2, Point2)> = h
        .entities()
        .iter()
        .filter_map(|e| match e {
            Entity::Line(l) => Some((l.start, l.end)),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(
        lines.iter().all(|(a, b)| a.x == b.x),
        "all vertical: {lines:?}"
    );
    // The same points as one `line`: a chain, its diagonals among it.
    let chain = run(r#"{"op": "line", "points": [[38, 0], [38, 140], [76, 0], [76, 140]]}"#);
    assert_eq!(chain.entities().len(), 3);
}

/// A layer with a colour and a linetype by intent (#356): CENTER, loaded
/// from the program's own, and gold, the nearest index colour.
#[test]
fn a_layer_is_made_with_a_colour_and_a_linetype_loaded_for_it() {
    let h = run(
        r#"{"op": "layer", "name": "CENTRE-LINES", "color": "gold", "linetype": "CENTER", "current": true}"#,
    );
    let drawing = h.session.drawing();
    let layer = drawing
        .layers()
        .get(drawing.layers().find("CENTRE-LINES").unwrap())
        .unwrap();
    assert_eq!(layer.color, cad_document::Color::parse("gold").unwrap());
    let cad_document::Linetype::Named(id) = layer.linetype else {
        panic!("{:?}", layer.linetype)
    };
    assert_eq!(
        drawing.linetypes().get(id).unwrap().name.to_uppercase(),
        "CENTER"
    );
    assert_eq!(
        drawing.current_layer(),
        drawing.layers().find("CENTRE-LINES").unwrap()
    );
}

/// Datums across views (#361, ADR-0041 §3): the shoulder drawn at one
/// datum in the front and the side view is at one height on the sheet.
#[test]
fn a_feature_drawn_at_a_datum_in_two_views_agrees_on_the_sheet() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A1", "scale": 5, "title": "ARMOUR", "projection": "third", "at": [0, 0]},
        {"op": "datum", "name": "shoulder", "axis": "height", "value": 1450, "views": ["front", "side"]},
        {"op": "datum", "name": "chest", "axis": "depth", "value": 340},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [560, 1950]},
            {"op": "line", "points": [[-100, {"datum": "shoulder"}], [660, {"datum": "shoulder"}]]}]},
        {"op": "view", "id": "side", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
            {"op": "rectangle", "corner": [{"datum": "chest"}, 0], "opposite": [0, 1950]},
            {"op": "line", "points": [[-400, {"datum": "shoulder"}], [60, {"datum": "shoulder"}]]}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    let shoulder_in = |view: &str| {
        let members = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == format!("VIEW-{view}"))
            .map(|(_, g)| g.members.clone())
            .unwrap();
        members
            .iter()
            .find_map(|id| match drawing.entity(*id) {
                Some(Entity::Line(l)) => Some(l.start.y),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(shoulder_in("front"), shoulder_in("side"));
}

/// Each view is drawn in a place of its own before it is placed (#358):
/// two views' rectangles at the same local coordinates, each hatched from
/// a point inside, each hatch filling its own — not meeting the other's.
#[test]
fn each_view_is_drawn_clear_of_the_others_before_it_is_placed() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A3", "scale": 1, "title": "SECTIONS", "at": [0, 0]},
        {"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]},
            {"op": "rectangle", "corner": [20, 20], "opposite": [40, 40]}]},
        {"op": "view", "id": "aa", "placed": "section", "cut": {"of": "front", "from": [50, -10], "to": [50, 70], "toward": [100, 30]}, "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [60, 60]},
            {"op": "hatch", "inside": [30, 30], "pattern": "ANSI31"}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let drawing = h.session.drawing();
    let hatch = drawing
        .entities()
        .find_map(|(_, e)| match e {
            Entity::Hatch(hatch) => Some(hatch.clone()),
            _ => None,
        })
        .unwrap();
    // One loop, the section's own 60 × 60: not the front's hole.
    assert_eq!(hatch.loops.len(), 1);
    let b = Entity::Hatch(hatch).bounds(drawing.tables());
    assert!((b.max().x - b.min().x - 60.0).abs() < 1e-6);
}

/// A second sheet in a drawing that has one (#358): the maintainer's
/// house, its ground floor accepted, then its upper floor — the same view
/// ids, a section, notes, and its title block named at the origin as the
/// first's was. It is drawn to the right of the first, said in the log;
/// its views, section mark, and notes are its own, inside its border; and
/// nothing of the first sheet moves.
#[test]
fn a_second_sheet_is_drawn_beside_the_first_with_views_named_as_its_own() {
    let floor = |title: &str| {
        document(&format!(
            r#"
        {{"op": "title_block", "paper": "A2", "portrait": true, "scale": 50, "title": "{title}", "at": [0, 0]}},
        {{"op": "dim_scale", "scale": 50}},
        {{"op": "view", "id": "plan", "placed": "principal", "operations": [
            {{"op": "rectangle", "corner": [1500, 5000], "opposite": [8500, 20000]}}]}},
        {{"op": "view", "id": "aa", "placed": "section", "cut": {{"of": "plan", "from": [5000, 4000], "to": [5000, 21000], "toward": [6000, 12000]}}, "operations": [
            {{"op": "rectangle", "corner": [0, 0], "opposite": [15000, 3000]}}]}},
        {{"op": "notes", "title": "NOTES", "lines": ["Schematic."]}}
    "#
        ))
    };
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&floor("GROUND FLOOR"))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let first = h.entities();
    let ran = h
        .session
        .run_intent(&floor("UPPER FLOOR"))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    assert!(
        ran[0]
            .log
            .iter()
            .any(|l| l == "The sheet is drawn to the right of what the drawing held, clear of it."),
        "{:?}",
        ran[0].log
    );
    // The first sheet as it was.
    let now = h.entities();
    for entity in &first {
        assert!(now.contains(entity), "{entity:?} moved");
    }
    let drawing = h.session.drawing();
    let frame = |name: &str| {
        let group = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == name)
            .unwrap()
            .1;
        crate::titleblock::SheetFrame::read(&group.description)
            .unwrap()
            .border
    };
    let (one, two) = (frame("TITLE-1"), frame("TITLE-2"));
    assert!(!one.intersects(&two), "{one:?} {two:?}");
    // Each sheet's views in its own groups, inside its own border.
    for (sheet, border) in [("TITLE-1", one), ("TITLE-2", two)] {
        for name in ["plan", "aa", "notes"] {
            let group = crate::compose::view_group(sheet, name);
            let members = &drawing
                .groups()
                .iter()
                .find(|(_, g)| g.name == group)
                .unwrap_or_else(|| panic!("no {group}"))
                .1
                .members;
            for id in members {
                let b = drawing.entity(*id).unwrap().bounds(drawing.tables());
                assert!(
                    border.contains_point(b.min()) && border.contains_point(b.max()),
                    "{group}: {b:?} outside {border:?}"
                );
            }
        }
        let mark = crate::compose::section_group(sheet, 'A');
        assert!(
            drawing.groups().iter().any(|(_, g)| g.name == mark),
            "no {mark}"
        );
    }
    assert_eq!(crate::compose::view_group("TITLE-2", "plan"), "VIEW-plan$2");
}

/// A drawing holding one line, from the origin to (100, 100).
fn holding_a_line() -> Harness {
    Harness::with_entities([cad_document::LineEntity::new(
        Point2::ORIGIN,
        Point2::new(100.0, 100.0),
    )
    .into()])
}

/// Every object's kind and box in the model, but the first `held`: the
/// viewport that shows a sheet on its layout is on the paper.
fn boxes(h: &Harness, held: usize) -> Vec<(&'static str, cad_core::Aabb)> {
    let drawing = h.session.drawing();
    kinds(h)
        .into_iter()
        .zip(drawing.entities())
        .filter(|(_, (id, _))| drawing.is_shown_in(*id, cad_document::LayoutId::MODEL))
        .map(|(kind, (_, e))| (kind, e.bounds(drawing.tables())))
        .skip(held)
        .collect()
}

/// #602: a sheet drawn beside what the drawing held takes with it what the
/// document draws on it outside its views. In an empty drawing and in one
/// that is not, the same document differs by a translation only.
#[test]
fn a_sheet_drawn_aside_takes_what_is_drawn_on_it_along() {
    let sheet = r#"{"op": "title_block", "paper": "A3", "scale": 1, "title": "P", "number": "7", "at": [0, 0]}"#;
    for on_it in [
        r#"{"op": "rectangle", "corner": [50, 120], "opposite": [150, 220]},
           {"op": "text", "at": [50, 230], "height": 5, "text": "PLATE"}"#,
        // What acts on what was made: about a point, and by a displacement.
        r#"{"op": "rectangle", "corner": [50, 120], "opposite": [70, 140]},
           {"op": "hatch", "inside": [60, 130], "pattern": "ANSI31"},
           {"op": "circle", "center": [100, 100], "radius": 10},
           {"op": "rotate", "targets": "selection", "base": [120, 100], "angle": 90},
           {"op": "rectangle", "corner": [200, 200], "opposite": [220, 210]},
           {"op": "move", "targets": "selection", "displacement": [5, 10]},
           {"op": "circle", "center": [170, 150], "radius": 5},
           {"op": "polar_array", "targets": "selection", "center": [150, 150], "count": 4}"#,
        r#"{"op": "walls", "walls": [{"from": [50, 60], "to": [150, 60], "thickness": 6}], "openings": []},
           {"op": "dim_chain", "points": [[50, 60], [90, 60], [150, 60]], "side": "below"}"#,
        // A place left out is the origin, which is the sheet's too.
        r#"{"op": "part_views", "part": {"profile": [[0, 0], [40, 0], [40, 30], [0, 30]], "depth": 20}}"#,
        // Views, one a section whose cut is in its parent's coordinates,
        // and what is drawn after them.
        r#"{"op": "view", "id": "front", "placed": "principal", "operations": [
               {"op": "rectangle", "corner": [0, 0], "opposite": [60, 40]}]},
           {"op": "view", "id": "aa", "placed": "section", "cut": {"of": "front", "from": [30, -5], "to": [30, 45], "toward": [40, 20]}, "operations": [
               {"op": "rectangle", "corner": [0, 0], "opposite": [20, 40]}]},
           {"op": "circle", "center": [300, 100], "radius": 10}"#,
    ] {
        // The sheet first or last: the document is one.
        for operations in [format!("{sheet}, {on_it}"), format!("{on_it}, {sheet}")] {
            let mut beside = holding_a_line();
            let ran = beside.session.run_intent(&document(&operations));
            let ran = match (ran, operations.starts_with(sheet)) {
                (Ok(ran), _) => ran,
                // Views are placed on a sheet already there.
                (Err(_), false) if on_it.contains("view") => continue,
                (Err(e), _) => panic!("{e:?}: {operations}"),
            };
            let moved = |ran: &crate::intent::Ran| {
                ran.log.iter().any(|l| {
                    l == "The sheet is drawn to the right of what the drawing held, clear of it."
                })
            };
            assert_eq!(ran.iter().filter(|r| moved(r)).count(), 1, "{ran:?}");
            let alone = run(&operations);
            let (now, then) = (boxes(&beside, 1), boxes(&alone, 0));
            assert_eq!(now.len(), then.len(), "{operations}");
            // The line's right end, and 50 mm of paper.
            let by = Vec2::new(150.0, 0.0);
            for ((kind, now), (was, then)) in now.iter().zip(&then) {
                assert_eq!(kind, was);
                assert!(
                    now.min().distance_to(then.min() + by) < 1e-6
                        && now.max().distance_to(then.max() + by) < 1e-6,
                    "{kind}: {now:?}, and {then:?} alone: {operations}"
                );
            }
        }
    }
}

/// #602: what a document does to an object the drawing held, or to what it
/// made of one, is in the drawing's coordinates, where that object is: a
/// sheet moved aside does not take it along.
#[test]
fn a_sheet_drawn_aside_leaves_what_is_about_the_drawing_where_it_is() {
    let edits = r#"
        {"op": "rotate", "targets": [1], "base": [100, 0], "angle": 90},
        {"op": "copy", "targets": [1], "displacement": [0, 200]},
        {"op": "mirror", "targets": "selection", "axis": [[0, 0], [0, 10]]}
    "#;
    let mut alone = holding_a_line();
    alone.session.run_intent(&document(edits)).unwrap();
    let mut with_sheet = holding_a_line();
    with_sheet
        .session
        .run_intent(&document(&format!(
            r#"{edits}, {{"op": "title_block", "paper": "A3", "title": "P", "at": [0, 0]}},
               {{"op": "circle", "center": [100, 100], "radius": 10}}"#
        )))
        .unwrap();
    let edited = boxes(&alone, 0);
    assert_eq!(boxes(&with_sheet, 0)[..edited.len()], edited[..]);
    // And the circle is on the sheet.
    let (kind, circle) = boxes(&with_sheet, 0).pop().unwrap();
    assert_eq!(kind, "circle");
    assert!((circle.min().x - 240.0).abs() < 1e-9, "{circle:?}");
}

/// #602: a section cuts a plan drawn before where the plan is, and goes on
/// the sheet where the document puts it, as an elevation of it does.
#[test]
fn a_section_of_a_plan_drawn_before_goes_on_the_sheet_drawn_aside() {
    let brief = r#"{"terrain": {"width": 15, "depth": 20}, "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10}], "windows": 1.2}"#;
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "M"]);
    h.session
        .run_intent(&document(&format!(
            r#"{{"op": "floor_plan", "brief": {brief}}}"#
        )))
        .unwrap();
    let views = |at: &str| {
        document(&format!(
            r#"{at}
               {{"op": "elevation", "plan": "PLAN-1", "side": "front", "at": [20, 15]}},
               {{"op": "building_section", "plan": "PLAN-1", "from": [7, 0], "to": [7, 20], "at": [20, 5]}}"#
        ))
    };
    let of = |h: &Harness, name: &str| {
        let drawing = h.session.drawing();
        let (_, group) = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == name)
            .unwrap_or_else(|| panic!("no {name}: {:?}", h.log()));
        group
            .members
            .iter()
            .map(|id| drawing.entity(*id).unwrap().bounds(drawing.tables()))
            .reduce(|a, b| a.union(&b))
            .unwrap()
    };
    let mut alone = Harness::with_drawing(h.session.drawing().clone());
    alone.session.run_intent(&views("")).unwrap();
    let held = h.session.drawing().extents().unwrap().max().x;
    h.session
        .run_intent(&views(
            r#"{"op": "title_block", "paper": "A3", "scale": 100, "title": "P", "at": [0, 0]},"#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    // Past the plan, and 50 mm of paper at 1:100.
    let by = held + 5.0;
    assert!((of(&h, "TITLE-1").min().x - by).abs() < 1e-6);
    let drawn = |h: &Harness, layer: &str| {
        let drawing = h.session.drawing();
        let layer = drawing.layers().find(layer).unwrap();
        drawing
            .entities()
            .filter(|(id, _)| drawing.properties(*id).unwrap().layer == layer)
            .map(|(_, e)| e.bounds(drawing.tables()))
            .reduce(|a, b| a.union(&b))
            .unwrap()
    };
    for layer in ["ELEV-WALL", "SECT-CUT"] {
        let (now, then) = (drawn(&h, layer), drawn(&alone, layer));
        assert!((now.min().x - then.min().x - by).abs() < 1e-6, "{layer}");
        assert!((now.min().y - then.min().y).abs() < 1e-6, "{layer}");
    }
    // The cut is marked on the plan, where it was.
    assert_eq!(drawn(&h, "SECT-MARK"), drawn(&alone, "SECT-MARK"));
}

/// #602: what is given by points alone is about what they are on: a region
/// or ends the drawing held, where the document draws none of its own.
#[test]
fn what_is_attached_by_points_to_what_the_drawing_held_stays_on_it() {
    let sheet = r#"{"op": "title_block", "paper": "A3", "title": "P", "at": [0, 0]}"#;
    let holding = || {
        run(
            r#"{"op": "rectangle", "corner": [0, 0], "opposite": [100, 100]},
               {"op": "line", "points": [[0, 120], [100, 120]]}"#,
        )
    };
    let held = holding().entities().len();
    for (what, made) in [
        (
            r#"{"op": "hatch", "inside": [50, 50], "pattern": "ANSI31"}"#,
            1,
        ),
        (
            r#"{"op": "dim_linear", "from": [0, 0], "to": [100, 0], "at": [50, -10]}"#,
            1,
        ),
        (
            r#"{"op": "dim_aligned", "from": [0, 0], "to": [100, 100], "at": [40, 60]}"#,
            1,
        ),
        (
            r#"{"op": "dim_angular", "vertex": [0, 0], "first": [100, 0], "second": [0, 100], "at": [20, 20]}"#,
            1,
        ),
        // Along two sides of it, the middle of one.
        (
            r#"{"op": "dim_chain", "points": [[0, 0], [50, 0], [100, 0]], "side": "below"}"#,
            2,
        ),
        (
            r#"{"op": "constrain_dimension", "measure": "horizontal", "points": [[0, 120], [100, 120]], "at": [50, 130]}"#,
            0,
        ),
    ] {
        let mut alone = holding();
        alone.session.run_intent(&document(what)).unwrap();
        for operations in [format!("{sheet}, {what}"), format!("{what}, {sheet}")] {
            let mut h = holding();
            h.session
                .run_intent(&document(&operations))
                .unwrap_or_else(|e| panic!("{e:?}: {operations}: {:?}", h.log()));
            let now = h.entities();
            let there = alone.entities();
            assert_eq!(there.len(), held + made, "{what}");
            for entity in &there[held..] {
                assert!(
                    now.contains(entity),
                    "{operations}: {entity:?} is not there"
                );
            }
            assert_eq!(
                h.session.drawing().constraints().len(),
                alone.session.drawing().constraints().len()
            );
        }
        // The same over the document's own at the same place is the
        // document's, and goes with it.
        let own = format!(
            r#"{sheet}, {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 100]}},
               {{"op": "line", "points": [[0, 120], [100, 120]]}}, {what}"#
        );
        let mut h = holding();
        h.session.run_intent(&document(&own)).unwrap();
        for entity in &alone.entities()[held..] {
            assert!(!h.entities().contains(entity), "{own}");
        }
    }
    // Copies of what the document drew, inside what the drawing held.
    let desk = r#"{"op": "rectangle", "corner": [20, 20], "opposite": [30, 30]},
                  {"op": "grid_array", "targets": "selection", "inside": [25, 25], "column_spacing": 30}"#;
    let mut h = holding();
    let ran = h
        .session
        .run_intent(&document(&format!("{desk}, {sheet}")))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    assert!(!ran[1].made.is_empty());
}

/// #602: the sheets of one document lie to each other as it says, whichever
/// of them would have been drawn on what was there.
#[test]
fn the_sheets_of_a_document_are_moved_together() {
    let sheets = r#"
        {"op": "title_block", "paper": "A4", "title": "One", "at": [0, 0]},
        {"op": "title_block", "paper": "A4", "title": "Two", "at": [-400, 0]}
    "#;
    let mut beside = holding_a_line();
    beside.session.run_intent(&document(sheets)).unwrap();
    let alone = run(sheets);
    let by = Vec2::new(550.0, 0.0);
    for ((_, now), (_, then)) in boxes(&beside, 1).iter().zip(&boxes(&alone, 0)) {
        assert!(
            now.min().distance_to(then.min() + by) < 1e-6,
            "{now:?} {then:?}"
        );
        assert!(now.min().x > 100.0, "{now:?} is on what was there");
    }
}

/// #619: a stair cut across past its end is refused with the reason, and
/// nothing is drawn.
#[test]
fn a_stair_cut_beyond_its_climb_is_refused() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let refused = h.session.run_intent(&document(
        r#"{"op": "stair", "height": 2800, "width": 900, "view": "across", "cut": 99000, "at": [0, 0]}"#,
    ));
    match refused {
        Err(RunError::Refused {
            operation: 0,
            reason,
            ..
        }) => assert_eq!(
            reason,
            "The stair is only 4.2 m long along its climb: cut it across within that."
        ),
        other => panic!("{other:?}"),
    }
    assert!(h.entities().is_empty());
}

/// One stair in every view (#358): the house's plans and sections drew
/// four different stairs. One `id`, one height, width, and kind: the plan's
/// run along the climb is the section's, and the cut across is as wide as
/// the plan's two flights; another height for the same id is refused.
#[test]
fn one_stair_by_its_id_agrees_in_plan_along_and_across() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "stair", "id": "S1", "height": 3200, "width": 1200, "kind": "u", "view": "plan", "at": [0, 0]},
        {"op": "stair", "id": "S1", "height": 3200, "width": 1200, "kind": "u", "view": "section", "at": [20000, 0]},
        {"op": "stair", "id": "S1", "height": 3200, "width": 1200, "kind": "u", "view": "across", "cut": 1800, "at": [40000, 0]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    let extent = |lo: f64, hi: f64| {
        let boxes: Vec<cad_core::Aabb> = h
            .entities()
            .iter()
            .filter(|e| matches!(e, Entity::Polyline(_)))
            .map(|e| e.bounds(h.session.drawing().tables()))
            .filter(|b| b.min().x >= lo && b.max().x < hi)
            .collect();
        boxes.into_iter().reduce(|a, b| a.union(&b)).unwrap()
    };
    let plan = extent(-10000.0, 10000.0);
    let section = extent(15000.0, 30000.0);
    let across = extent(35000.0, 50000.0);
    // The plan climbs along +y; the section runs along +x, its cut from
    // the foot to the landing's far side, and its floors a metre beyond.
    let along = plan.max().y - plan.min().y;
    let cut = h
        .entities()
        .iter()
        .filter_map(|e| match e {
            Entity::Polyline(p)
                if p.closed
                    && p.vertices
                        .first()
                        .is_some_and(|v| (19000.0..30000.0).contains(&v.x)) =>
            {
                Some(e.bounds(h.session.drawing().tables()))
            }
            _ => None,
        })
        .reduce(|a, b| a.union(&b))
        .unwrap();
    assert!(
        (cut.max().x - cut.min().x - along).abs() < 1e-6,
        "{cut:?} {plan:?}"
    );
    assert!(section.max().y > 3199.0);
    // Across: both flights, side by side, as wide as the plan.
    let wide = plan.max().x - plan.min().x;
    assert!(
        (across.max().x - across.min().x - wide - 600.0).abs() < 1e-6,
        "{across:?} {plan:?}"
    );

    // The same id with another height is another stair: refused.
    let refused = parse(&format!(
        r#"{{"version": {VERSION}, "operations": [
        {{"op": "stair", "id": "S1", "height": 3200, "width": 1200, "kind": "u", "at": [0, 0]}},
        {{"op": "view", "id": "bb", "placed": "free", "operations": [
            {{"op": "stair", "id": "S1", "height": 3000, "width": 1200, "kind": "u", "view": "across", "at": [0, 0]}}]}}]}}"#
    ))
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("names stair `S1`, drawn by operation 0 with height 3200"),
        "{refused}"
    );
}

/// A composed sheet is laid out on its paper too (#358): two reviews
/// asked for a paper-space layout with its viewport at the sheet's scale,
/// to plot from. A sheet numbered H-03 on A2 portrait at 1:50 gets layout
/// H-03, 420 × 594, one viewport over it showing the sheet at 1:50; a
/// second time, it is said to be there.
#[test]
fn a_composed_sheet_is_laid_out_with_a_viewport_at_its_scale() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session
        .run_intent(&document(
            r#"
        {"op": "title_block", "paper": "A2", "portrait": true, "scale": 50, "title": "SECTIONS", "number": "H-03", "at": [0, 0]},
        {"op": "view", "id": "aa", "placed": "principal", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [7000, 6000]}]}
    "#,
        ))
        .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
    assert!(
        h.log()
            .iter()
            .any(|l| l == "Layout H-03: A2 portrait, the sheet through one viewport at 1:50."),
        "{:?}",
        h.log()
    );
    let drawing = h.session.drawing();
    let layout = drawing.layouts().find("H-03").expect("the sheet's layout");
    let row = drawing.layouts().get(layout).unwrap();
    assert_eq!(row.paper_size, Some(cad_core::Vec2::new(420.0, 594.0)));
    let viewports: Vec<cad_document::ViewportEntity> = drawing
        .entities()
        .filter(|(id, _)| drawing.record(*id).is_some_and(|r| r.space == layout))
        .filter_map(|(_, e)| match e {
            Entity::Viewport(v) => Some(*v),
            _ => None,
        })
        .collect();
    assert_eq!(viewports.len(), 1);
    let v = &viewports[0];
    assert!((v.scale - 0.02).abs() < 1e-12);
    assert_eq!((v.width, v.height), (420.0, 594.0));
    assert_eq!(v.center, Point2::new(210.0, 297.0));
    // The sheet's middle: its title block's corner at the origin, 1:50.
    assert_eq!(v.view_center, Point2::new(10500.0, 14850.0));
    // The model's sheet is as composed: nothing moved into the layout.
    assert!(
        drawing
            .entities()
            .filter(|(id, _)| drawing.record(*id).is_some_and(|r| r.space == layout))
            .count()
            == 1
    );
    h.enter("SHEETLAYOUT");
    assert_eq!(
        h.log().last().unwrap(),
        "The sheet is laid out already, on layout H-03."
    );
}

/// #624: a drawing's number is free text and a layout's name is not, so a
/// sheet numbered `A/01`, as another is, or `Model` was refused at its last
/// step, and not reviewed.
#[test]
fn a_composed_sheet_is_laid_out_whatever_its_number() {
    let sheet = |number: &str| {
        document(&format!(
            r#"
        {{"op": "title_block", "paper": "A3", "scale": 50, "title": "PLAN", "number": "{number}", "at": [0, 0]}},
        {{"op": "view", "id": "a", "placed": "principal", "operations": [
            {{"op": "rectangle", "corner": [0, 0], "opposite": [7000, 6000]}}]}}"#
        ))
    };
    let plain = crate::review::review_document(&sheet("H02"), Some("mm"));
    assert!(plain.is_some());
    for (number, name) in [
        ("A/01", "A-01"),
        ("DWG-01/03", "DWG-01-03"),
        ("REV:A", "REV-A"),
        ("Model", "Model (2)"),
    ] {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "mm"]);
        h.session
            .run_intent(&sheet(number))
            .unwrap_or_else(|e| panic!("{number}: {e:?}"));
        let drawing = h.session.drawing();
        assert!(drawing.layouts().find(name).is_some(), "{number}");
        // The title block says the number as it was given.
        assert!(
            h.entities()
                .iter()
                .any(|e| matches!(e, Entity::Text(text) if text.content == number)),
            "{number}"
        );
        assert_eq!(
            crate::review::review_document(&sheet(number), Some("mm")),
            plain,
            "{number}"
        );
    }
    // The same document again: another sheet, on a layout of its own.
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    for name in ["H02", "H02 (2)", "H02 (3)"] {
        h.session
            .run_intent(&sheet("H02"))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(h.session.drawing().layouts().find(name).is_some(), "{name}");
    }
    // A sheet erased and drawn again is on the layout that shows it: no
    // refusal, and no layout beside it.
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session.run_intent(&sheet("H02")).unwrap();
    h.enter_all(&["ERASE", "ALL", ""]);
    h.session
        .run_intent(&sheet("H02"))
        .unwrap_or_else(|e| panic!("drawn again: {e:?}"));
    assert_eq!(
        h.log().last().unwrap(),
        "The sheet is laid out already, on layout H02."
    );
    assert_eq!(h.session.drawing().layouts().iter().count(), 2);
}

// ── The request's picture, laid under the drawing (#529, ADR-0042 §7) ──

/// 16 × 12 pixels.
const QUARTERS: &[u8] = include_bytes!("../../../../test-data/images/quarters.png");

fn sketch() -> cad_document::ImageDef {
    cad_document::ImageDef::from_file("my sketch.png", QUARTERS.to_vec()).unwrap()
}

/// The drawing's one image, and its tier of the drawing order.
fn underlaid(h: &Harness) -> (cad_document::ImageEntity, i16) {
    let mut found = h
        .session
        .drawing()
        .records()
        .filter_map(|(_, record)| match &*record.entity {
            Entity::Image(image) => Some((image.clone(), record.order)),
            _ => None,
        });
    let image = found.next().expect("an image");
    assert!(found.next().is_none(), "one image");
    image
}

/// Where `image` shows its pixel `x`, `y`, counted from its top left.
fn shown_at(image: &cad_document::ImageEntity, x: f64, y: f64) -> Point2 {
    image.insertion + image.u * x + image.v * (f64::from(image.pixels[1]) - y)
}

#[test]
fn an_underlay_lays_each_marks_pixel_on_its_point_beneath_the_drawing() {
    // Upright; turned and off the picture's corners; turned past half way.
    for marks in [
        [([0.0, 12.0], [10.0, 20.0]), ([16.0, 0.0], [170.0, 140.0])],
        [([2.0, 3.0], [-40.0, 7.5]), ([13.0, 9.5], [33.0, 90.0])],
        [([1.0, 1.0], [500.0, 0.0]), ([15.0, 1.0], [0.0, -3.0])],
    ] {
        let [(p, a), (q, b)] = marks;
        let mut h = Harness::new();
        // Given first, before what it goes beneath: a hatch, which an image
        // of its own tier would cover.
        let intent = document(&format!(
            r#"{{"op": "underlay", "marks": [{{"pixel": {p:?}, "point": {a:?}}}, {{"pixel": {q:?}, "point": {b:?}}}], "fade": 40}},
               {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 50]}},
               {{"op": "hatch", "targets": "selection"}}"#
        ));
        let ran = h
            .session
            .run_intent_with(&intent, Some(&sketch()))
            .unwrap_or_else(|e| panic!("{marks:?}: {e}: {:?}", h.log()));
        assert_eq!(h.prompt(), "Command:");
        assert_eq!(h.session.take_host_request(), None, "no file is asked for");
        let (image, order) = underlaid(&h);
        for (pixel, point) in marks {
            let at = shown_at(&image, pixel[0], pixel[1]);
            let point = Point2::new(point[0], point[1]);
            assert!(
                at.distance_to(point) < 1e-9,
                "{marks:?}: {at:?} for {point:?}"
            );
        }
        assert!(
            (image.u.length() - image.v.length()).abs() < 1e-9,
            "square pixels"
        );
        assert!(image.u.dot(image.v).abs() < 1e-9);
        assert_eq!(image.fade, 40);
        let def = h.session.drawing().image_defs().get(image.def).unwrap();
        assert_eq!(def.name, "my sketch");
        let others = h
            .session
            .drawing()
            .records()
            .filter(|(_, r)| !matches!(&*r.entity, Entity::Image(_)))
            .map(|(_, r)| r.order)
            .collect::<Vec<_>>();
        assert_eq!(others.len(), 2);
        assert!(others.iter().all(|o| *o > order), "{others:?} over {order}");
        assert_eq!(
            ran.iter().map(|r| r.command).collect::<Vec<_>>(),
            [
                "RECTANG",
                "HATCH",
                "IMAGEATTACH",
                "IMAGEADJUST",
                "DRAWORDER"
            ]
        );
    }
}

/// Its points are in the document's unit as every point is; alone in the
/// drawing, unfaded, there is nothing to fade and nothing to go beneath,
/// and it is laid all the same.
#[test]
fn an_underlay_alone_is_laid_in_the_documents_units() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let intent = parse(&format!(
        r#"{{"version": {VERSION}, "units": "m", "operations": [{{"op": "underlay", "marks": [
            {{"pixel": [0, 12], "point": [0, 0]}}, {{"pixel": [16, 12], "point": [8, 0]}}], "fade": 0}}]}}"#
    ))
    .unwrap();
    h.session
        .run_intent_with(&intent, Some(&sketch()))
        .unwrap_or_else(|e| panic!("{e}: {:?}", h.log()));
    let (image, _) = underlaid(&h);
    assert!((image.across().length() - 8000.0).abs() < 1e-6);
    assert_eq!(image.fade, 0);
}

#[test]
fn an_underlay_without_a_picture_or_with_marks_that_coincide_is_refused() {
    let underlay = |p: &str, a: &str, q: &str, b: &str, rest: &str| {
        format!(
            r#"{{"op": "underlay", "marks": [{{"pixel": {p}, "point": {a}}}, {{"pixel": {q}, "point": {b}}}]{rest}}}"#
        )
    };
    let good = underlay("[0, 0]", "[0, 0]", "[16, 12]", "[10, 9]", "");
    // Half faded unless it says otherwise.
    let mut h = Harness::new();
    h.session
        .run_intent_with(&document(&good), Some(&sketch()))
        .unwrap();
    assert_eq!(underlaid(&h).0.fade, 50);

    let mut h = Harness::new();
    let error = h.session.run_intent(&document(&good)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "operation 0: IMAGEATTACH refused: The request came with no picture to lay under the drawing"
    );
    assert_eq!(h.prompt(), "Command:");
    assert!(h.session.drawing().is_empty());
    assert_eq!(h.session.take_host_request(), None);

    let refused = |operations: &str| {
        parse(&format!(
            r#"{{"version": {VERSION}, "operations": [{operations}]}}"#
        ))
        .unwrap_err()
        .to_string()
    };
    for coincident in [
        underlay("[4, 4]", "[0, 0]", "[4, 4]", "[10, 9]", ""),
        underlay("[0, 0]", "[5, 5]", "[16, 12]", "[5, 5]", ""),
    ] {
        assert_eq!(
            refused(&coincident),
            "operation 0 (underlay): marks repeats a point that must differ"
        );
    }
    assert_eq!(
        refused(&underlay(
            "[0, 0]",
            "[0, 0]",
            "[16, 12]",
            "[10, 9]",
            r#", "fade": 101"#
        )),
        "operation 0 (underlay): fade takes at most 100"
    );
    let in_view = format!(
        r#"{{"op": "view", "id": "front", "placed": "principal", "operations": [{good}]}}"#
    );
    assert!(refused(&in_view).contains("`underlay` are placed on the sheet itself"));
}

/// The service reviews, compares, and checks an answer on an empty drawing
/// without the picture: an underlay does not leave the answer unchecked.
#[test]
fn an_answer_with_an_underlay_is_still_reviewed_compared_and_checked() {
    let sheet = |radius: f64, underlay: bool| {
        let mut operations = format!(
            r#"{{"op": "title_block", "paper": "A4", "title": "PLATE", "at": [0, 0]}},
               {{"op": "view", "id": "front", "title": "FRONT", "placed": "principal", "operations": [
                 {{"op": "circle", "center": [0, 0], "radius": {radius}}}]}}"#
        );
        if underlay {
            operations = format!(
                r#"{{"op": "underlay", "marks": [{{"pixel": [0, 0], "point": [0, 0]}}, {{"pixel": [16, 12], "point": [10, 9]}}]}}, {operations}"#
            );
        }
        document(&operations)
    };
    let plain = crate::review::review_document(&sheet(20.0, false), Some("mm"));
    assert!(plain.is_some());
    assert_eq!(
        crate::review::review_document(&sheet(20.0, true), Some("mm")),
        plain
    );
    let changes = |underlay: bool| {
        crate::compare::compare(&sheet(20.0, false), &sheet(30.0, underlay), Some("mm"))
    };
    assert!(changes(false).is_some_and(|c| !c.is_empty()));
    assert_eq!(changes(true), changes(false));
    assert!(crate::requirements::check_document(&sheet(20.0, true), &[], Some("mm")).is_some());
}

/// #601: a document in metres draws in a unitless drawing what it draws in
/// one in millimetres, whatever the command: its lengths, a part's, and the
/// walls' are converted by the one rule the commands size things by.
#[test]
fn a_document_in_metres_is_drawn_in_millimetres_in_a_unitless_drawing() {
    for operations in [
        r#"{"op": "line", "points": [[0, 0], [2.5, 0]]}"#,
        r#"{"op": "stair", "height": 2.8, "width": 0.9, "kind": "u", "at": [1, 2]}"#,
        r#"{"op": "walls", "walls": [{"from": [0, 0], "to": [5, 0], "thickness": 0.2}],
            "openings": [{"wall": 0, "at": 2, "width": 0.9, "kind": "door"}]}"#,
        r#"{"op": "part_views", "part": {"profile": [[0, 0], [0.1, 0], [0.1, 0.06], [0, 0.06]], "depth": 0.04}, "at": [0, 0]}"#,
        r#"{"op": "title_block", "paper": "A3", "scale": 50, "title": "Plan", "at": [0, 0]}"#,
    ] {
        let intent = parse(&format!(
            r#"{{"version": {VERSION}, "units": "m", "operations": [{operations}]}}"#
        ))
        .unwrap();
        let drawn = |mut h: Harness| {
            h.session.run_intent(&intent).unwrap();
            h.entities()
        };
        let unitless = drawn(Harness::new());
        assert!(!unitless.is_empty(), "{operations}");
        assert_eq!(
            unitless,
            drawn(Harness::new().in_unit(LengthUnit::Millimetres)),
            "{operations}"
        );
    }
    let mut h = Harness::new();
    let line = parse(&format!(
        r#"{{"version": {VERSION}, "units": "m", "operations": [{{"op": "line", "points": [[0, 0], [2.5, 0]]}}]}}"#
    ));
    h.session.run_intent(&line.unwrap()).unwrap();
    let bounds = h.session.drawing().extents().unwrap();
    assert!((bounds.max().x - 2500.0).abs() < 1e-9, "{bounds:?}");
}
