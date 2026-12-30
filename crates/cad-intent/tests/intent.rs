//! The IR read, refused, and compiled (#253): what a model may write and
//! what the engine is handed.

use cad_intent::{
    Answer, COMMANDS, Intent, IntentError, Operation, Pick, Reason, SelectionWord, Step, Targets,
    Unit, VERSION, compile, limits, parse, schema,
};
use proptest::prelude::*;

fn document(operations: &str) -> String {
    format!(r#"{{"version": {VERSION}, "units": "mm", "operations": [{operations}]}}"#)
}

fn answers(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Select(Targets::Selection(_)) => "select:selection".to_string(),
            Step::Select(Targets::Ids(ids)) => format!("select:{ids:?}"),
            Step::Pick(Pick { id, near }) => format!("pick:{id}:{near:?}"),
            Step::SelectView(id) => format!("view:{id}"),
            Step::SelectMade => "select:made".to_string(),
            Step::Underlay([a, b]) => {
                format!(
                    "underlay:{:?}->{:?},{:?}->{:?}",
                    a.pixel, a.point, b.pixel, b.point
                )
            }
            Step::Answer { answer, when } => {
                let text = match answer {
                    Answer::Point(p) | Answer::OnPlan(p) => format!("{},{}", p.x, p.y),
                    Answer::Length(v) | Answer::Number(v) | Answer::Angle(v) => v.to_string(),
                    Answer::Keyword(k) => (*k).to_string(),
                    Answer::Text(t) => t.clone(),
                    Answer::Enter => String::new(),
                    Answer::InView { view, point } => format!("{view}@{},{}", point.x, point.y),
                    Answer::Staging(view) => format!("staging:{view}"),
                    Answer::Beyond { side, points } => format!("beyond:{side:?}:{}", points.len()),
                };
                match when {
                    Some(prefix) => format!("{text}?{prefix}"),
                    None => text,
                }
            }
        })
        .collect()
}

#[test]
fn a_document_is_read_and_each_operation_compiles_to_its_command_and_answers() {
    let text = document(
        r#"
        {"op": "line", "points": [[0, 0], [100, 0], [100, 50]]},
        {"op": "polyline", "points": [[0, 0], [40, 0], [40, 20]], "closed": true},
        {"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]},
        {"op": "circle", "center": [30, 30], "radius": 8},
        {"op": "arc", "start": [0, 0], "through": [10, 10], "end": [20, 0]},
        {"op": "polygon", "sides": 6, "center": [0, 0], "radius": 10},
        {"op": "text", "at": [0, -20], "text": "Plate A", "height": 5},
        {"op": "move", "targets": "selection", "displacement": [0, 25]},
        {"op": "copy", "targets": [12, 15], "displacement": [50, 0]},
        {"op": "rotate", "targets": "selection", "base": [0, 0], "angle": 90},
        {"op": "scale", "targets": [3], "base": [0, 0], "factor": 2},
        {"op": "mirror", "targets": "selection", "axis": [[50, 0], [50, 10]]},
        {"op": "offset", "target": {"id": 7, "near": [50, 0]}, "distance": 10, "toward": [50, 30]},
        {"op": "trim", "edges": [1], "targets": [{"id": 2, "near": [5, 5]}]},
        {"op": "extend", "targets": [{"id": 2}]},
        {"op": "fillet", "radius": 5, "first": {"id": 1}, "second": {"id": 2}},
        {"op": "chamfer", "first_distance": 3, "second_distance": 4, "first": {"id": 1}, "second": {"id": 2}},
        {"op": "array", "targets": "selection", "rows": 2, "columns": 3, "row_spacing": 20, "column_spacing": 30},
        {"op": "polar_array", "targets": [4], "center": [0, 0], "count": 6},
        {"op": "layer", "name": "PLATE", "current": true},
        {"op": "set_properties", "targets": [4], "layer": "PLATE", "color": "red", "lineweight": "0.5"},
        {"op": "dim_linear", "from": [0, 0], "to": [100, 0], "at": [50, -20], "orientation": "horizontal"},
        {"op": "dim_aligned", "from": [0, 0], "to": [30, 40], "at": [10, 30]},
        {"op": "dim_radius", "target": {"id": 9}, "at": [40, 40]},
        {"op": "dim_diameter", "target": {"id": 9}, "at": [40, 40]},
        {"op": "dim_angular", "vertex": [0, 0], "first": [10, 0], "second": [0, 10], "at": [5, 5]},
        {"op": "stair", "height": 2800, "width": 900, "at": [0, 0]},
        {"op": "stair", "height": 3000, "width": 1200, "kind": "helical", "newel": 100, "view": "section", "at": [50, 0], "direction": 0},
        {"op": "iso_line", "points": [[0, 0, 0], [20, 0, 0], [20, 0, 10]]},
        {"op": "iso_polyline", "points": [[0, 0, 0], [0, 10, 0], [0, 10, 10]], "closed": true},
        {"op": "iso_circle", "center": [0, 0, 0], "radius": 10},
        {"op": "elevation", "plan": "PLAN-1"},
        {"op": "elevation", "plan": "PLAN-1", "side": "left", "roof": "gable", "roof_pitch": 35, "at": [0, -12000]},
        {"op": "building_section", "plan": "PLAN-1", "from": [5000, -1000], "to": [5000, 21000]},
        {"op": "part_views", "part": {"steps": [[40, 30], [20, 10]], "bore": 8}, "projection": "third", "section": true},
        {"op": "title_block", "paper": "A2", "scale": 50, "title": "HOUSE", "drawn_by": "LA"}
        "#,
    );
    let intent = parse(&text).unwrap();
    assert_eq!(intent.units, Some(Unit::Mm));
    let compiled = compile(&intent);
    let got: Vec<(&str, Vec<String>)> = compiled
        .iter()
        .map(|c| (c.command, answers(&c.steps)))
        .collect();
    let expected: Vec<(&str, Vec<&str>)> = vec![
        ("LINE", vec!["0,0", "100,0", "100,50", ""]),
        ("PLINE", vec!["0,0", "40,0", "40,20", "Close"]),
        ("RECTANG", vec!["0,0", "100,60"]),
        ("CIRCLE", vec!["30,30", "8"]),
        ("ARC", vec!["0,0", "10,10", "20,0"]),
        ("POLYGON", vec!["6", "0,0", "Inscribed in circle", "10"]),
        ("TEXT", vec!["0,-20", "5?Specify height", "", "Plate A"]),
        ("MOVE", vec!["select:selection", "0,0", "0,25"]),
        ("COPY", vec!["select:[12, 15]", "0,0", "50,0", ""]),
        ("ROTATE", vec!["select:selection", "0,0", "90"]),
        ("SCALE", vec!["select:[3]", "0,0", "2"]),
        ("MIRROR", vec!["select:selection", "50,0", "50,10", "No"]),
        (
            "OFFSET",
            vec!["10", "pick:7:Some([50.0, 0.0])", "50,30", ""],
        ),
        (
            "TRIM",
            vec!["select:[1]", "", "pick:2:Some([5.0, 5.0])", ""],
        ),
        ("EXTEND", vec!["", "pick:2:None", ""]),
        ("FILLET", vec!["Radius", "5", "pick:1:None", "pick:2:None"]),
        (
            "CHAMFER",
            vec!["Distance", "3", "4", "pick:1:None", "pick:2:None"],
        ),
        (
            "ARRAY",
            vec![
                "select:selection",
                "Rectangular",
                "2",
                "3",
                "20?Specify the distance between rows",
                "30?Specify the distance between columns",
            ],
        ),
        (
            "ARRAY",
            vec!["select:[4]", "Polar", "0,0", "6", "360", "Yes"],
        ),
        ("LAYER", vec!["New", "PLATE", "Set", "PLATE", ""]),
        (
            "CHPROP",
            vec![
                "select:[4]",
                "LAyer",
                "PLATE",
                "Color",
                "red",
                "LWeight",
                "0.5",
                "",
            ],
        ),
        ("DIMLINEAR", vec!["0,0", "100,0", "Horizontal", "50,-20"]),
        ("DIMALIGNED", vec!["0,0", "30,40", "10,30"]),
        ("DIMRADIUS", vec!["pick:9:None", "40,40"]),
        ("DIMDIAMETER", vec!["pick:9:None", "40,40"]),
        ("DIMANGULAR", vec!["", "0,0", "10,0", "0,10", "5,5"]),
        ("STAIR", vec!["2800", "900", "Straight", "Plan", "0,0", ""]),
        (
            "STAIR",
            vec!["3000", "1200", "Helical", "100", "Section", "50,0", "0"],
        ),
        // 20 along x is 17.32 across and 10 up; 10 up z is straight up.
        (
            "LINE",
            vec!["0,0", "17.32050807568877,10", "17.32050807568877,20", ""],
        ),
        (
            "PLINE",
            vec![
                "0,0",
                "-8.660254037844386,5",
                "-8.660254037844386,15",
                "Close",
            ],
        ),
        // The top plane's isocircle: its long axis level, 10·√(3/2) long,
        // its short one 10/√2.
        (
            "ELLIPSE",
            vec!["Center", "0,0", "12.247448713915889,0", "7.071067811865475"],
        ),
        // The brief's roof, its pitch if it asks, under the plan.
        (
            "ELEVATION",
            vec!["Name", "PLAN-1", "Front", "", "?Specify roof pitch", ""],
        ),
        (
            "ELEVATION",
            vec![
                "Name",
                "PLAN-1",
                "Left",
                "Gable",
                "35?Specify roof pitch",
                "0,-12000",
            ],
        ),
        (
            "BSECTION",
            vec!["Name", "PLAN-1", "5000,-1000", "5000,21000", ""],
        ),
        (
            "PARTVIEWS",
            vec![
                "Json",
                r#"{"steps":[[40.0,30.0],[20.0,10.0]],"bore":8.0,"units":"mm"}"#,
                "Third",
                "Yes",
                "0,0",
            ],
        ),
        (
            "TITLEBLOCK",
            vec![
                "A2",
                "Landscape",
                "50?Specify the scale",
                "HOUSE",
                "",
                "LA",
                "",
                "",
                "First",
                // No corner is the origin, as a point the engine can move
                // beside a sheet already drawn (#358).
                "0,0",
            ],
        ),
    ];
    assert_eq!(got.len(), expected.len());
    for ((command, steps), (want_command, want_steps)) in got.iter().zip(&expected) {
        assert_eq!(command, want_command);
        assert_eq!(steps, want_steps, "{command}");
    }
    // Every command compiled to is in the allowlist; the allowlist holds no
    // file, host, or settings command.
    for c in &compiled {
        assert!(COMMANDS.contains(&c.command), "{}", c.command);
    }
    for forbidden in [
        "OPEN", "SAVE", "SAVEAS", "DXFOUT", "NEW", "PLOT", "SETTINGS", "WBLOCK", "INSERT",
    ] {
        assert!(!COMMANDS.contains(&forbidden));
    }
}

#[test]
fn what_is_refused_says_where_and_why() {
    let refused = |operations: &str| parse(&document(operations)).unwrap_err();
    let invalid = |operations: &str, field: &str, reason: Reason| match refused(operations) {
        IntentError::Invalid {
            operation: 0,
            field: f,
            reason: r,
            ..
        } => assert_eq!((f, r), (field, reason), "{operations}"),
        other => panic!("{operations}: {other:?}"),
    };
    invalid(
        r#"{"op": "line", "points": [[0, 0]]}"#,
        "points",
        Reason::TooFew(2),
    );
    invalid(
        r#"{"op": "line", "points": [[0, 0], [0, 0]]}"#,
        "points",
        Reason::Told(
            "0 and 1 are both [0, 0]: two points in a row must differ — leave one out".into(),
        ),
    );
    // #367: far from the origin two points closer than the coordinates'
    // own spacing are one point, as the drawing and the chain see them;
    // and a chain must spread along an axis, not only diagonally.
    invalid(
        r#"{"op": "dim_chain", "side": "below", "points": [[100000000, 0], [100000000.00000005, 0]]}"#,
        "points",
        Reason::Told(
            "0 and 1 are both [100000000, 0]: two points in a row must differ — leave one out"
                .into(),
        ),
    );
    invalid(
        r#"{"op": "dim_chain", "side": "below", "points": [[0, 0], [8e-10, 8e-10]]}"#,
        "points",
        Reason::Said(
            "no two points differ along x or along y: a chain dimensions points spread along one axis",
        ),
    );
    // A dimension scale other than the sheet's set in a view would resize
    // every view's dimensions: the house's sheet had no room (#358). The
    // sheet's own is harmless, and models give it.
    match refused(
        r#"{"op": "title_block", "paper": "A2", "portrait": true, "scale": 50, "title": "X", "at": [0, 0]},
           {"op": "view", "id": "site", "placed": "free", "scale": "1:200", "operations": [
            {"op": "rectangle", "corner": [0, 0], "opposite": [10000, 30000]},
            {"op": "dim_scale", "scale": 200}]}"#,
    ) {
        IntentError::Invalid { field, reason, .. } => {
            assert_eq!(field, "operations");
            assert!(
                reason
                    .to_string()
                    .contains("`dim_scale` 200 (in view `site`, its operation 1) sets the scale of every dimension on the sheet, the other views' too, and a view's own `scale` sizes its dimensions for the sheet already — give one `dim_scale`, the sheet's scale 50, at the top level"),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(
        parse(&document(
            r#"{"op": "title_block", "paper": "A2", "scale": 50, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "plan", "placed": "principal", "operations": [
                   {"op": "dim_scale", "scale": 50},
                   {"op": "rectangle", "corner": [0, 0], "opposite": [7000, 15000]}]}"#
        ))
        .is_ok()
    );
    // A closed outline is counted by its corners: its first point again at
    // the end is not another (#617).
    for (operation, field) in [
        (
            r#"{"op": "polyline", "points": [[0, 0], [5, 5], [0, 0]], "closed": true}"#,
            "points",
        ),
        (
            r#"{"op": "iso_polyline", "points": [[0, 0, 0], [5, 0, 0], [0, 0, 0]], "closed": true}"#,
            "points",
        ),
        (
            r#"{"op": "part_views", "part": {"profile": [[0, 0], [5, 5], [0, 0]], "depth": 5}}"#,
            "part.profile",
        ),
    ] {
        invalid(
            operation,
            field,
            Reason::Told(
                "ends on its first point again, which leaves 2 corners: a closed outline needs at least 3"
                    .into(),
            ),
        );
    }
    // In a view: where among the view's own operations.
    match refused(
        r#"{"op": "view", "id": "front", "placed": "principal", "operations": [
            {"op": "line", "points": [[0, 0], [5, 0]]},
            {"op": "polyline", "points": [[0, 0], [5, 5], [5, 5]]}]}"#,
    ) {
        IntentError::Invalid { reason, .. } => assert!(
            reason
                .to_string()
                .ends_with("1 and 2 are both [5, 5]: two points in a row must differ — leave one out (in view `front`, its operation 1, polyline)."),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    invalid(
        r#"{"op": "circle", "center": [0, 0], "radius": 0}"#,
        "radius",
        Reason::NotPositive,
    );
    // Notes drawn inside a view, as a model wrote an urban sheet: what is
    // placed on the sheet goes after the views.
    for inner in [
        r#"{"op": "notes", "lines": ["Schematic."]}"#,
        r#"{"op": "bill_of_materials", "parts": [{"number": 1, "name": "A", "quantity": 1}]}"#,
        r#"{"op": "balloon", "part": 1, "view": "plan", "at": [0, 0], "to": [5, 5]}"#,
        r#"{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]}"#,
    ] {
        match refused(&format!(
            r#"{{"op": "view", "id": "plan", "placed": "principal", "operations": [
                {{"op": "line", "points": [[0, 0], [10, 0]]}}, {inner}]}}"#
        )) {
            IntentError::Invalid {
                field: "operations",
                reason: reason @ Reason::Said(_),
                ..
            } => assert!(reason.to_string().contains("after the views"), "{inner}"),
            other => panic!("{inner}: {other:?}"),
        }
    }
    // A projected view does not look from the front: the principal does.
    match refused(
        r#"{"op": "view", "id": "f2", "placed": "projected", "of": "front", "looking": "from_front",
            "operations": [{"op": "line", "points": [[0, 0], [10, 0]]}]}"#,
    ) {
        IntentError::Invalid {
            field: "looking",
            reason: reason @ Reason::Said(_),
            ..
        } => assert!(reason.to_string().contains("principal view"), "{reason}"),
        other => panic!("{other:?}"),
    }
    // In a view from behind, a reminder that a width datum is negated.
    match refused(
        r#"{"op": "datum", "name": "w", "axis": "width", "value": 5},
           {"op": "view", "id": "rear", "placed": "free", "looking": "from_behind", "operations": [
            {"op": "polyline", "points": [[-5, 0], [{"datum": "w"}, 0], [0, 5]]}]}"#,
    ) {
        IntentError::Invalid { reason, .. } => assert!(
            reason.to_string().starts_with("0 and 1 are both [-5, 0]")
                && reason.to_string().ends_with(
                    "This view looks from behind: x is minus the width, so a width datum is drawn at minus its value."
                ),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    // A detail's scale as a drafter writes it, read into its ratio (#358):
    // "1:20" a twentieth, "2:1" twice; not with a ratio too, and not
    // what is not two numbers.
    let detail = |scale: &str| {
        format!(
            r#"{{"op": "view", "id": "d", "placed": "free", {scale}, "operations": [{{"op": "line", "points": [[0, 0], [10, 0]]}}]}}"#
        )
    };
    let ratio_of = |text: &str| match &parse(&document(text)).unwrap().operations[0] {
        cad_intent::Operation::View { ratio, scale, .. } => {
            assert_eq!(*scale, None);
            *ratio
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(ratio_of(&detail(r#""scale": "1:20""#)), Some(0.05));
    assert_eq!(ratio_of(&detail(r#""scale": "2:1""#)), Some(2.0));
    for bad in [
        r#""scale": "1:20", "ratio": 0.05"#,
        r#""scale": "five""#,
        r#""scale": "0:1""#,
    ] {
        match refused(&detail(bad)) {
            IntentError::Invalid { field: "scale", .. } => {}
            other => panic!("{bad}: {other:?}"),
        }
    }
    // A section's `of` naming the view its cut crosses is the cut's own,
    // said twice, and taken: three answers of one nightly run were refused
    // for it (#358). One naming another view is told where its parent goes.
    let section = |of: &str| {
        format!(
            r#"{{"op": "view", "id": "aa", "placed": "section", "of": "{of}", "cut": {{"of": "plan", "from": [0, 0], "to": [10, 0], "toward": [5, 5]}},
                "operations": [{{"op": "line", "points": [[0, 0], [10, 0]]}}]}}"#
        )
    };
    assert!(parse(&document(&section("plan"))).is_ok());
    match refused(&section("front")) {
        IntentError::Invalid {
            field: "of",
            reason: reason @ Reason::Said(_),
            ..
        } => assert!(
            reason.to_string().contains("only for a projected view"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    // A hatch's region given twice is told which to keep.
    match refused(r#"{"op": "hatch", "inside": [0, 0], "targets": "selection"}"#) {
        IntentError::Invalid {
            field: "inside",
            reason: reason @ Reason::Said(_),
            ..
        } => assert!(reason.to_string().contains("leave `targets` out")),
        other => panic!("{other:?}"),
    }
    invalid(
        r#"{"op": "circle", "center": [1e300, 0], "radius": 1}"#,
        "center",
        Reason::OutOfRange,
    );
    invalid(
        r#"{"op": "polygon", "sides": 2, "center": [0, 0], "radius": 1}"#,
        "sides",
        Reason::TooFew(3),
    );
    invalid(
        r#"{"op": "text", "at": [0, 0], "text": "   "}"#,
        "text",
        Reason::Empty,
    );
    invalid(
        r#"{"op": "move", "targets": [], "displacement": [1, 1]}"#,
        "targets",
        Reason::TooFew(1),
    );
    invalid(
        r#"{"op": "layer", "name": "A/B"}"#,
        "name",
        Reason::NotInName('/'),
    );
    // A tangent circle: a radius, or a third object — one of them.
    invalid(
        r#"{"op": "tangent_circle", "first": {"id": 1}, "second": {"id": 2}}"#,
        "radius",
        Reason::Missing,
    );
    invalid(
        r#"{"op": "tangent_circle", "first": {"id": 1}, "second": {"id": 2}, "third": {"id": 3}, "radius": 5}"#,
        "radius",
        Reason::Both("third"),
    );
    invalid(
        r#"{"op": "path_array", "targets": [1], "path": {"id": 2}, "count": 1}"#,
        "count",
        Reason::TooFew(2),
    );
    invalid(
        r#"{"op": "path_array", "targets": [1], "path": {"id": 2}, "count": 3, "spacing": 5}"#,
        "spacing",
        Reason::Both("count"),
    );
    invalid(
        r#"{"op": "grid_array", "targets": [1], "inside": [0, 0], "column_spacing": -5}"#,
        "column_spacing",
        Reason::NotPositive,
    );
    // A constraint: one object or two, as the relation takes; a dimension
    // by points or by an object, as its measure takes.
    invalid(
        r#"{"op": "constrain", "relation": "parallel", "first": {"id": 1}}"#,
        "second",
        Reason::Missing,
    );
    invalid(
        r#"{"op": "constrain", "relation": "horizontal", "first": {"id": 1}, "second": {"id": 2}}"#,
        "second",
        Reason::Unwanted,
    );
    invalid(
        r#"{"op": "constrain_dimension", "measure": "aligned", "at": [0, 5]}"#,
        "points",
        Reason::Missing,
    );
    invalid(
        r#"{"op": "constrain_dimension", "measure": "radius", "points": [[0, 0], [1, 0]], "at": [0, 5]}"#,
        "points",
        Reason::Unwanted,
    );
    invalid(
        r#"{"op": "constrain_dimension", "measure": "angular", "of": {"id": 1}, "at": [0, 5]}"#,
        "and",
        Reason::Missing,
    );
    invalid(
        r#"{"op": "set_parameter", "name": "d1", "value": 0}"#,
        "value",
        Reason::NotPositive,
    );
    // A floor plan's brief: rooms named once, side by side only with rooms
    // of the brief, one of three plans.
    invalid(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": [{"name": "a", "area": 10}, {"name": "a", "area": 5}]}}"#,
        "brief.rooms.name",
        Reason::Repeated,
    );
    invalid(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": [{"name": "a", "area": 10}], "adjacent": [["a", "b"]]}}"#,
        "brief.adjacent",
        Reason::Unknown,
    );
    invalid(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": []}}"#,
        "brief.rooms",
        Reason::TooFew(1),
    );
    invalid(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": [{"name": "a", "area": 10}]}, "alternative": 4}"#,
        "alternative",
        Reason::TooMany(3),
    );
    // Isometric points never twice on one place of the page (#336): one
    // step along x and y is one up z.
    invalid(
        r#"{"op": "iso_line", "points": [[1, 1, 0], [0, 0, 1]]}"#,
        "points",
        Reason::Coincident,
    );
    invalid(
        r#"{"op": "iso_circle", "center": [0, 0, 0], "radius": 0}"#,
        "radius",
        Reason::NotPositive,
    );
    // A stair: sized, and a newel only round which a helix turns (#331).
    invalid(
        r#"{"op": "stair", "height": 0, "width": 900, "at": [0, 0]}"#,
        "height",
        Reason::NotPositive,
    );
    invalid(
        r#"{"op": "stair", "height": 2800, "width": 900, "kind": "u", "newel": 100, "at": [0, 0]}"#,
        "newel",
        Reason::Unwanted,
    );
    invalid(
        r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": [{"name": "a", "area": 10, "stair": true}], "storey_height": -3}}"#,
        "brief.storey_height",
        Reason::NotPositive,
    );
    invalid(
        r#"{"op": "set_properties", "targets": [1]}"#,
        "layer",
        Reason::Nothing,
    );
    invalid(
        r#"{"op": "array", "targets": [1], "rows": 1, "columns": 1, "row_spacing": 1, "column_spacing": 1}"#,
        "rows",
        Reason::Nothing,
    );
    invalid(
        r#"{"op": "rectangle", "corner": [0, 0], "opposite": [0, 5]}"#,
        "opposite",
        Reason::Coincident,
    );
    // NaN is not JSON, so it is refused as JSON; the version and the
    // operation count have errors of their own; an unknown op or field is
    // refused by the schema.
    assert!(matches!(
        refused(r#"{"op": "circle", "center": [0, 0], "radius": NaN}"#),
        IntentError::Json { .. }
    ));
    assert!(matches!(
        parse(r#"{"version": 28, "operations": []}"#).unwrap_err(),
        IntentError::Version {
            found: 28,
            expected: VERSION
        }
    ));
    // A document of an earlier version is read as it was meant (#272).
    assert!(
        parse(r#"{"version": 1, "operations": [{"op": "circle", "center": [0, 0], "radius": 5}]}"#)
            .is_ok()
    );
    // A part is version 2's: its checks hold for it.
    assert_eq!(
        refused(
            r#"{"op": "plate", "corner": [0, 0], "width": 10, "height": 5, "hole_diameter": 2}"#
        )
        .to_string(),
        "operation 0 (plate): hole_offset must be given"
    );
    let many = (0..=limits::OPERATIONS)
        .map(|_| r#"{"op": "circle", "center": [0, 0], "radius": 1}"#)
        .collect::<Vec<_>>()
        .join(",");
    assert!(matches!(
        refused(&many),
        IntentError::TooManyOperations { count, .. } if count == limits::OPERATIONS + 1
    ));
    assert!(matches!(
        refused(r#"{"op": "explode", "targets": [1]}"#),
        IntentError::Json { .. }
    ));
    assert!(matches!(
        refused(r#"{"op": "circle", "center": [0, 0], "radius": 1, "colour": "red"}"#),
        IntentError::Json { .. }
    ));
    assert_eq!(
        refused(r#"{"op": "line", "points": [[0, 0]]}"#).to_string(),
        "operation 0 (line): points needs at least 2"
    );
}

/// The schema is what a model is handed: it changes only with the version.
#[test]
fn the_schema_is_the_recorded_one_or_the_version_is_bumped() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/intent/schema-v27.json"
    );
    let generated = serde_json::to_string_pretty(&schema()).unwrap() + "\n";
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(path, &generated).unwrap();
    }
    let recorded = std::fs::read_to_string(path).unwrap_or_default();
    assert_eq!(
        generated, recorded,
        "the schema changed: bump cad_intent::VERSION, re-record with UPDATE_SNAPSHOTS=1, and name the file after the new version"
    );
    assert!(generated.contains(r#""version""#));
    assert_eq!(VERSION, 27);
}

/// #367: a chain with fewer than two points to dimension, compiled
/// without being validated — the engine's own documents are not parsed —
/// makes nothing; it does not panic.
#[test]
fn a_chain_with_nothing_to_dimension_compiles_to_nothing() {
    for points in [
        vec![[100_000_000.0, 0.0], [100_000_000.000_000_05, 0.0]],
        vec![[0.0, 0.0], [8e-10, 8e-10]],
        vec![[5.0, 5.0]],
    ] {
        let intent = Intent {
            version: VERSION,
            units: None,
            operations: vec![cad_intent::Operation::DimChain {
                points,
                side: cad_intent::ChainSide::Below,
            }],
        };
        assert!(compile(&intent).is_empty());
    }
}

proptest! {
    /// Any valid document survives JSON and is read back the same, and
    /// compiles — to one command of the allowlist per operation.
    #[test]
    fn any_valid_document_round_trips_and_compiles(intent in cad_intent::testing::intent(12)) {
        let text = serde_json::to_string(&intent).unwrap();
        let back = parse(&text).unwrap();
        prop_assert_eq!(&back, &intent);
        let compiled = compile(&back);
        // Every operation compiles to one command, but a view: its own
        // operations, and a run of views one VIEWFRAME (#351).
        let mut wanted = 0;
        let mut in_views = false;
        for operation in &intent.operations {
            // A chain of more than two points is its first dimension and
            // DIMCONTINUE.
            let commands = |op: &cad_intent::Operation| match op {
                cad_intent::Operation::DimChain { points, .. } if cad_intent::chain(points).1.len() > 2 => 2,
                cad_intent::Operation::Datum { .. } => 0,
                cad_intent::Operation::Segments { segments } => segments.len(),
                // Attached, faded, sent beneath the rest.
                cad_intent::Operation::Underlay { .. } => 3,
                _ => 1,
            };
            match operation {
                cad_intent::Operation::View { operations, .. } => {
                    wanted += operations.iter().map(commands).sum::<usize>() + usize::from(!in_views);
                    in_views = true;
                }
                other => {
                    wanted += commands(other);
                    in_views = false;
                }
            }
        }
        // A document that composes a sheet ends centred on its paper.
        let composes = intent.operations.iter().any(|op| matches!(
            op,
            cad_intent::Operation::View { .. }
                | cad_intent::Operation::Notes { .. }
                | cad_intent::Operation::BillOfMaterials { .. }
        ));
        let sheet = intent
            .operations
            .iter()
            .any(|op| matches!(op, cad_intent::Operation::TitleBlock { .. }));
        // A composed sheet ends centred, then laid out.
        wanted += 2 * usize::from(composes && sheet);
        prop_assert_eq!(compiled.len(), wanted);
        let mut last = 0;
        for c in &compiled {
            // An underlay is laid after everything, wherever it is given.
            if c.op == "underlay" {
                prop_assert!(["IMAGEATTACH", "IMAGEADJUST", "DRAWORDER"].contains(&c.command));
                continue;
            }
            // VIEWFRAME is its run's first view's, CENTERVIEWS the title
            // block's, and asks nothing.
            prop_assert!(
                c.operation >= last || ["VIEWFRAME", "CENTERVIEWS", "SHEETLAYOUT"].contains(&c.command)
            );
            last = last.max(c.operation);
            prop_assert!(COMMANDS.contains(&c.command));
            prop_assert!(!c.steps.is_empty() || ["CENTERVIEWS", "SHEETLAYOUT"].contains(&c.command));
        }
    }

    /// Any text is read or refused, never a panic.
    #[test]
    fn any_text_is_read_or_refused(text in "\\PC*") {
        let _ = parse(&text);
    }

    /// Any JSON shape, too.
    #[test]
    fn any_json_is_read_or_refused(text in r#"\{"version": [0-9], "operations": \[(\{"op": "[a-z_]{1,12}"(, "[a-z]{1,8}": (-?[0-9]{1,4}|\[-?[0-9]{1,3}, -?[0-9]{1,3}\]|"[a-z]{0,5}"|true|null))*\},?)*\]\}"#) {
        let _ = parse(&text);
    }
}

#[test]
fn the_selection_word_and_an_intent_serialise_as_the_document_says() {
    let intent = Intent {
        version: VERSION,
        units: None,
        operations: vec![Operation::Move {
            targets: Targets::Selection(SelectionWord::Selection),
            displacement: [1.0, 2.0],
        }],
    };
    assert_eq!(
        serde_json::to_string(&intent).unwrap(),
        r#"{"version":27,"operations":[{"op":"move","targets":"selection","displacement":[1.0,2.0]}]}"#
    );
}

/// A model writes `looking` `from_front` on the principal view, which is
/// what the principal view is: read as it means (version 26). Refused, it
/// took the `looking` out of every view, the projected ones too, and put
/// it back, and ran out of asks (#358). Any other `looking` there is
/// refused, saying what the principal view is.
#[test]
fn the_principal_view_may_say_it_looks_from_the_front() {
    let views = |principal_looking: &str| {
        document(&format!(
            r#"{{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]}},
               {{"op": "view", "id": "front", "placed": "principal"{principal_looking}, "operations": [
                 {{"op": "rectangle", "corner": [0, 0], "opposite": [40, 20]}}]}},
               {{"op": "view", "id": "left", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
                 {{"op": "rectangle", "corner": [-10, 0], "opposite": [0, 20]}}]}}"#
        ))
    };
    let said = parse(&views(r#", "looking": "from_front""#)).unwrap();
    let unsaid = parse(&views("")).unwrap();
    assert_eq!(
        format!("{:?}", compile(&said)),
        format!("{:?}", compile(&unsaid)),
        "saying the principal view looks from the front changes nothing"
    );
    match parse(&views(r#", "looking": "from_left""#)).unwrap_err() {
        IntentError::Invalid {
            field: "looking",
            reason: reason @ Reason::Said(_),
            ..
        } => assert!(
            reason
                .to_string()
                .contains("principal view, which is the front"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
}

/// #529: an underlay is attached, faded, and sent beneath the rest, after
/// everything else the document does, wherever it is given.
#[test]
fn an_underlay_is_laid_after_everything_else() {
    let intent = parse(&document(
        r#"{"op": "underlay", "marks": [{"pixel": [3, 40], "point": [0, 0]}, {"pixel": [90, 5], "point": [120, 80]}]},
           {"op": "circle", "center": [0, 0], "radius": 5},
           {"op": "move", "targets": "selection", "displacement": [1, 0]}"#,
    ))
    .unwrap();
    let compiled = compile(&intent);
    let commands: Vec<_> = compiled.iter().map(|c| (c.operation, c.command)).collect();
    assert_eq!(
        commands,
        [
            (1, "CIRCLE"),
            (2, "MOVE"),
            (0, "IMAGEATTACH"),
            (0, "IMAGEADJUST"),
            (0, "DRAWORDER")
        ]
    );
    assert_eq!(
        answers(&compiled[2].steps),
        ["underlay:[3.0, 40.0]->[0.0, 0.0],[90.0, 5.0]->[120.0, 80.0]"]
    );
    assert_eq!(answers(&compiled[3].steps), ["select:made", "50"]);
    assert_eq!(answers(&compiled[4].steps), ["select:made", "Back"]);
}

/// #613: a layer called `WALLS, EXTERIOR` was made as two. Every name of a
/// table's row is held to every character the document refuses, one list,
/// before anything runs, and the refusal says which.
#[test]
fn a_rows_name_holds_no_character_the_document_refuses() {
    let fields = [
        (r#"{"op": "layer", "name": NAME, "current": true}"#, "name"),
        (
            r#"{"op": "layer", "name": "A", "linetype": NAME}"#,
            "linetype",
        ),
        (
            r#"{"op": "set_properties", "targets": [1], "layer": NAME}"#,
            "layer",
        ),
        (
            r#"{"op": "set_properties", "targets": [1], "linetype": NAME}"#,
            "linetype",
        ),
        (
            r#"{"op": "walls", "walls": [{"from": [0, 0], "to": [5000, 0], "thickness": 200}], "door_layer": NAME}"#,
            "door_layer",
        ),
        (
            r#"{"op": "walls", "walls": [{"from": [0, 0], "to": [5000, 0], "thickness": 200}], "window_layer": NAME}"#,
            "window_layer",
        ),
        (r#"{"op": "elevation", "plan": NAME}"#, "plan"),
        (
            r#"{"op": "building_section", "plan": NAME, "from": [0, 0], "to": [1, 0]}"#,
            "plan",
        ),
    ];
    for (operation, field) in fields {
        let named = |name: &str| {
            let name = serde_json::to_string(name).unwrap();
            parse(&format!(
                r#"{{"version": {VERSION}, "operations": [{}]}}"#,
                operation.replace("NAME", &name)
            ))
        };
        assert!(named("WALLS EXTERIOR").is_ok(), "{operation}");
        for c in cad_core::names::FORBIDDEN {
            match named(&format!("WALLS{c} EXTERIOR")) {
                Err(IntentError::Invalid {
                    field: at, reason, ..
                }) => {
                    assert_eq!(
                        (at, &reason),
                        (field, &Reason::NotInName(*c)),
                        "{operation}"
                    );
                    assert_eq!(
                        reason.to_string(),
                        format!("holds \"{c}\", which a name cannot")
                    );
                }
                other => panic!("{operation} with {c}: {other:?}"),
            }
        }
    }
    // A room is not a row of a table: its name may have a comma.
    let brief = r#"{"op": "floor_plan", "brief": {"terrain": {"width": 10, "depth": 20}, "rooms": [{"name": "living, dining", "area": 20}]}}"#;
    assert!(
        parse(&format!(
            r#"{{"version": {VERSION}, "operations": [{brief}]}}"#
        ))
        .is_ok()
    );
}
