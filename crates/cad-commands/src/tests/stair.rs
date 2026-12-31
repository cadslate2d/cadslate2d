//! STAIR (#331) through the session: sized by Blondel's rule and said so,
//! drawn on STAIR in plan or section, scaled to the drawing's unit, turned
//! to the direction it climbs; one undo; a helix without headroom refused.

use cad_core::{LengthUnit, Point2};
use cad_document::Entity;

use crate::stair::STAIRS;
use crate::testing::Harness;

fn on_stair(h: &Harness) -> Vec<Entity> {
    let drawing = h.session.drawing();
    let Some(id) = drawing.layers().find(STAIRS) else {
        return Vec::new();
    };
    drawing
        .entities()
        .filter(|(e, _)| drawing.properties(*e).is_some_and(|p| p.layer == id))
        .map(|(_, e)| e.clone())
        .collect()
}

#[test]
fn a_straight_stair_in_plan_is_sized_said_and_drawn_as_one_undo() {
    let mut h = Harness::new().in_unit(LengthUnit::Metres);
    h.enter("STAIR");
    assert_eq!(h.prompt(), "Specify floor-to-floor height <2.8>:");
    h.enter_all(&["", ""]);
    assert_eq!(
        h.prompt(),
        "What kind of stair? [Straight/L/U/Helical] <Straight>:"
    );
    h.enter("");
    assert_eq!(h.prompt(), "Which view? [Plan/Section/Across] <Plan>:");
    h.enter_all(&["", "", ""]);
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(
        h.log().last().unwrap(),
        "16 risers of 17.5 cm and 15 treads of 28.0 cm: two risers and a tread, 63.0 cm."
    );
    let drawn = on_stair(&h);
    // The outline, 14 lines between treads, the walking line and its arrow,
    // the cut line, the label.
    assert_eq!(drawn.len(), 19);
    let lines = drawn
        .iter()
        .filter(|e| matches!(e, Entity::Line(_)))
        .count();
    assert_eq!(lines, 15, "14 treads' lines and the walking line");
    h.undo();
    assert!(on_stair(&h).is_empty());

    // Climbing east, its label reads along it: the stair's frame turned a
    // quarter clockwise, in radians.
    h.enter_all(&["STAIR", "", "", "", "", "", "0"]);
    let label = on_stair(&h)
        .into_iter()
        .find_map(|e| match e {
            Entity::Text(t) => Some(t),
            _ => None,
        })
        .unwrap();
    assert!((label.rotation + std::f64::consts::FRAC_PI_2).abs() < 1e-12);
}

#[test]
fn a_u_stair_in_section_in_centimetres_turned_climbs_its_height() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "CM", "STAIR"]);
    assert_eq!(h.prompt(), "Specify floor-to-floor height <280>:");
    h.enter_all(&["300", "100", "U", "S", "100,50", "0"]);
    assert_eq!(h.prompt(), "Command:");
    let message = h.log().last().unwrap().clone();
    assert!(message.contains("risers of"), "{message}");
    // Cut along its flights (#358): the first flight and the landing one
    // closed outline from the foot at 100,50, along +x; the second flight
    // beyond reaching the floor above, 300 cm higher, inside the same run.
    let drawn = on_stair(&h);
    let cut = drawn
        .iter()
        .find_map(|e| match e {
            Entity::Polyline(p) if p.closed && p.vertices.len() > 20 => Some(p),
            _ => None,
        })
        .expect("the first flight and landing, cut");
    let run = cut
        .vertices
        .iter()
        .map(|v| v.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(cut.vertices.iter().all(|v| v.x >= 100.0 - 1e-6));
    let beyond = drawn
        .iter()
        .find_map(|e| match e {
            Entity::Polyline(p)
                if !p.closed
                    && p.vertices.len() > 4
                    && p.vertices.iter().any(|v| (v.y - 350.0).abs() < 1e-6) =>
            {
                Some(p)
            }
            _ => None,
        })
        .expect("the second flight beyond");
    assert!(
        beyond
            .vertices
            .iter()
            .all(|v| v.x >= 100.0 - 1e-6 && v.x <= run + 1e-6)
    );
    let _ = Point2::ORIGIN;
}

/// #620: a stair of two risers, to a sunken room, was drawn with sides of
/// no length: objects that can be selected and not seen.
#[test]
fn a_stair_of_two_risers_has_no_side_of_no_length() {
    for kind in ["S", "L", "U"] {
        for view in ["P", "S"] {
            let mut h = Harness::new();
            h.enter_all(&["UNITS", "mm", "STAIR", "300", "900", kind, view, "0,0", ""]);
            assert!(h.log().last().unwrap().starts_with("2 risers of 15.0 cm"));
            let drawn = on_stair(&h);
            assert!(!drawn.is_empty());
            let tables = h.session.drawing().tables();
            for entity in &drawn {
                for primitive in entity.primitives(tables) {
                    assert!(
                        primitive.length() > 1.0,
                        "{kind} {view}: {primitive:?} of {entity:?}"
                    );
                }
            }
        }
    }
}

/// #744: a plan cuts a stair 1.2 m above the floor. One a metre high ends
/// below that, and had the zigzag of the cut drawn past its end.
#[test]
fn a_stair_the_plan_passes_above_is_drawn_without_a_cut_line() {
    let zigzags = |height: &str, kind: &[&str]| {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "mm", "STAIR", height, "900"]);
        h.enter_all(kind);
        h.enter_all(&["Plan", "0,0", ""]);
        assert_eq!(h.prompt(), "Command:");
        assert!(h.log().last().unwrap().contains(" risers of "));
        on_stair(&h)
            .iter()
            .filter(|e| matches!(e, Entity::Polyline(p) if !p.closed && p.vertices.len() == 4))
            .count()
    };
    for kind in [&["Straight"][..], &["Helical", "100"]] {
        assert_eq!(zigzags("1000", kind), 0, "{kind:?}");
        assert_eq!(zigzags("2800", kind), 1, "{kind:?}");
    }
}

/// A U cut across its flights (#358): each flight a block at its height
/// where the cut meets it, side by side, the first to the right.
#[test]
fn a_u_stair_cut_across_is_two_flights_side_by_side() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "M", "STAIR", "3.2", "1.2", "U", "A"]);
    assert!(
        h.prompt()
            .starts_with("Specify how far along the climb to cut <"),
        "{}",
        h.prompt()
    );
    // Well up the first flight, where the second flight is cut too.
    h.enter_all(&["1.8", "0,0", ""]);
    assert_eq!(h.prompt(), "Command:");
    let blocks: Vec<Vec<Point2>> = on_stair(&h)
        .into_iter()
        .filter_map(|e| match e {
            Entity::Polyline(p) if p.closed && p.vertices.len() == 4 => Some(p.vertices),
            _ => None,
        })
        .collect();
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    let top = |b: &[Point2]| b.iter().map(|v| v.y).fold(f64::NEG_INFINITY, f64::max);
    let right = |b: &[Point2]| b.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    let (first, second) = if right(&blocks[0]) > 0.0 {
        (&blocks[0], &blocks[1])
    } else {
        (&blocks[1], &blocks[0])
    };
    assert!((right(first) - 0.6).abs() < 1e-9 && (right(second) + 0.6).abs() < 1e-9);
    // The second flight, coming back over the first, is the higher there.
    assert!(top(second) > top(first) && top(second) < 3.2);
}

/// #619: a cut past the end of the climb drew a floor and a label. It is
/// refused with the length there is, asked again, and that length is a cut.
#[test]
fn a_cut_across_beyond_the_climb_is_refused_and_asked_again() {
    for (kind, height, length) in [
        ("S", "2800", "4.2"),
        ("U", "2800", "2.86"),
        // Nine treads of 0.29316 and the landing, 3.53842, said to the
        // millimetre below: still on the stair.
        ("U", "3200", "3.538"),
    ] {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "mm", "STAIR", height, "900", kind, "A"]);
        let asked = h.prompt();
        h.enter("99000");
        assert_eq!(
            h.log().last().unwrap(),
            &format!(
                "The stair is only {length} m long along its climb: cut it across within that."
            )
        );
        assert_eq!(h.prompt(), asked);
        assert!(on_stair(&h).is_empty());
        h.enter_all(&[&format!("{length}m"), "0,0", ""]);
        assert_eq!(h.prompt(), "Command:");
        assert!(
            on_stair(&h)
                .iter()
                .any(|e| matches!(e, Entity::Polyline(p) if p.closed)),
            "{kind} {height}: {:?}",
            h.log()
        );
    }
}

#[test]
fn a_helix_without_headroom_is_refused_and_asked_again() {
    let mut h = Harness::new().in_unit(LengthUnit::Metres);
    h.enter_all(&["STAIR", "", "0.6", "H", "0.1"]);
    assert!(
        h.log()
            .last()
            .unwrap()
            .starts_with("A full turn climbs only"),
        "{:?}",
        h.log()
    );
    assert_eq!(h.prompt(), "Specify stair width <0.6>:");
    h.enter_all(&["1", "H", "0.15", "", "", ""]);
    assert_eq!(h.prompt(), "Command:");
    assert!(
        on_stair(&h).iter().any(|e| matches!(e, Entity::Circle(_))),
        "the newel"
    );
}

/// #601: a unitless drawing is taken in millimetres, as WALLS and a title
/// block take it, not one unit to the metre.
#[test]
fn a_stair_in_a_unitless_drawing_is_the_one_in_millimetres() {
    let mut unitless = Harness::new();
    unitless.enter("STAIR");
    assert_eq!(unitless.prompt(), "Specify floor-to-floor height <2800>:");
    unitless.enter_all(&["2800", "", "", "", "0,0", ""]);
    let mut millimetres = Harness::new().in_unit(LengthUnit::Millimetres);
    millimetres.enter_all(&["STAIR", "2800", "", "", "", "0,0", ""]);
    assert_eq!(on_stair(&unitless).len(), 19, "{:?}", unitless.log());
    assert_eq!(unitless.entities(), millimetres.entities());
}
