//! BSECTION (#338): a section through a drawn plan, the walls it crosses
//! cut and hatched, the stair in section where the cut runs up it, the cut
//! marked on the plan with its letter, one undo; a cut that misses the
//! building refused.

use cad_core::{LengthUnit, Point2};
use cad_document::Entity;

use crate::floorplan::drawn_plan;
use crate::testing::Harness;

const BRIEF: &str = r#"{"terrain": {"width": 15, "depth": 20}, "windows": 1.2,
    "rooms": [{"name": "living", "area": 24, "entrance": true}, {"name": "kitchen", "area": 10},
    {"name": "hall", "area": 12, "stair": true}], "adjacent": [["living", "kitchen"], ["hall", "living"]]}"#;

fn planned() -> Harness {
    let mut h = Harness::new().in_unit(LengthUnit::Metres);
    h.enter_all(&["FLOORPLAN", "B", &BRIEF.replace('\n', " "), "", ""]);
    assert!(
        h.log().last().unwrap().starts_with("Plan 1 drawn"),
        "{:?}",
        h.log()
    );
    h
}

fn on(h: &Harness, layer: &str) -> Vec<Entity> {
    let drawing = h.session.drawing();
    let Some(id) = drawing.layers().find(layer) else {
        return Vec::new();
    };
    drawing
        .entities()
        .filter(|(e, _)| drawing.properties(*e).is_some_and(|p| p.layer == id))
        .map(|(_, e)| e.clone())
        .collect()
}

#[test]
fn a_cut_up_the_stair_shows_it_climbing_the_storey_and_is_marked_on_the_plan() {
    let mut h = planned();
    let plan = drawn_plan(h.session.drawing(), "PLAN-1").unwrap();
    // Where the plan drew its stair, kept with it.
    let placed = plan.stairs.first().expect("the hall holds the stair").1;
    let fp = plan.resolved.layout.footprint;
    // The stair climbs along y or x; the cut runs up it through its foot.
    let cos = placed.turn.cos();
    let along_y = cos.abs() > 0.5;
    let (a, b) = if along_y {
        (
            Point2::new(placed.foot.x, fp.y - 1.0),
            Point2::new(placed.foot.x, fp.top() + 1.0),
        )
    } else {
        (
            Point2::new(fp.x - 1.0, placed.foot.y),
            Point2::new(fp.right() + 1.0, placed.foot.y),
        )
    };
    let before = h.entities().len();
    h.enter("BSECTION");
    h.enter_all(&["N", "PLAN-1"]);
    assert_eq!(h.prompt(), "Specify the cut's first point:");
    h.enter(&format!("{},{}", a.x, a.y));
    h.enter(&format!("{},{}", b.x, b.y));
    assert_eq!(h.prompt(), "Specify the left end of the floor <0,-12>:");
    h.enter("0,-12");
    let said = h.log().last().unwrap().clone();
    assert!(
        said.starts_with("Section A-A of PLAN-1 drawn as SECT-1:"),
        "{said}"
    );
    // The stair's profile and underside, climbing from the floor.
    let stair = on(&h, "SECT-STAIR");
    assert_eq!(stair.len(), 2, "{stair:?}");
    let Entity::Polyline(profile) = &stair[0] else {
        panic!()
    };
    let top = profile
        .vertices
        .iter()
        .map(|v| v.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(top > -12.0 + 1.0, "{top}");
    // Cut walls outlined and hatched alike.
    let hatches = on(&h, "SECT-HATCH");
    assert!(hatches.len() >= 4);
    assert_eq!(
        hatches.len(),
        on(&h, "SECT-CUT")
            .iter()
            .filter(|e| matches!(e, Entity::Polyline(_)))
            .count()
    );
    // On the plan: the line, two arrows, two letters A.
    let marks = on(&h, "SECT-MARK");
    let letters: Vec<String> = marks
        .iter()
        .filter_map(|e| match e {
            Entity::Text(t) => Some(t.content.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(letters, ["A", "A"]);
    h.undo();
    assert_eq!(h.entities().len(), before);
}

/// Where a cut along `along_x` goes through `plan` and is drawn: off
/// every wall, clear of the stair.
fn clear_cut(plan: &crate::floorplan::DrawnPlan, along_x: bool) -> f64 {
    let fp = plan.resolved.layout.footprint;
    let (lo, span) = if along_x { (fp.y, fp.h) } else { (fp.x, fp.w) };
    (1..40)
        .map(|k| lo + span * f64::from(k) / 40.0)
        .find(|&at| {
            let cut = cad_layout::Cut {
                along_x,
                at,
                looking_up: true,
            };
            cad_layout::section(&plan.spec, &plan.resolved, cut).is_ok()
                && !crate::bsection::meets_a_stair_elsewhere(&plan.spec, &plan.stairs, cut)
        })
        .expect("somewhere to cut")
}

/// #616: a section takes the first letter none has: with A-A erased the
/// next was B-B as well as the one there, and the 27th was A-A again.
#[test]
fn a_section_takes_the_first_letter_that_is_free() {
    let mut h = planned();
    let plan = drawn_plan(h.session.drawing(), "PLAN-1").unwrap();
    let fp = plan.resolved.layout.footprint;
    let y = clear_cut(&plan, true);
    let (a, b) = (
        format!("{},{y}", fp.x - 1.0),
        format!("{},{y}", fp.right() + 1.0),
    );
    // The letters its section is titled with, its cut marked with, and the
    // log says.
    let cut = |h: &mut Harness| {
        let before = h.entities().len();
        h.enter_all(&["BSECTION", "N", "PLAN-1", &a, &b, "40,-12"]);
        let texts: Vec<String> = h.entities()[before..]
            .iter()
            .filter_map(|e| match e {
                Entity::Text(t) => Some(t.content.clone()),
                _ => None,
            })
            .collect();
        let [title, one, other] = texts.as_slice() else {
            panic!("{texts:?}")
        };
        assert_eq!(one, other);
        assert_eq!(*title, format!("SECTION {one}-{one}"));
        let said = h.log().last().unwrap().clone();
        assert!(
            said.starts_with(&format!("Section {one}-{one} of")),
            "{said}"
        );
        one.clone()
    };
    let erase = |h: &mut Harness, group: &str| {
        let drawing = h.session.drawing();
        let members = drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == group)
            .map(|(_, g)| g.members.clone())
            .unwrap();
        h.session.select_only(&members);
        h.enter("ERASE");
        let gone = |h: &Harness| {
            h.session
                .drawing()
                .groups()
                .iter()
                .all(|(_, g)| g.name != group)
        };
        assert!(gone(h));
    };
    assert_eq!(cut(&mut h), "A");
    assert_eq!(cut(&mut h), "B");
    erase(&mut h, "SECT-1");
    assert_eq!(cut(&mut h), "A");
    assert_eq!(cut(&mut h), "C");
    // A group by another name holds its section still.
    h.enter_all(&["GROUP", "REN", "SECT-2", "ENTRANCE"]);
    assert!(
        h.session
            .drawing()
            .groups()
            .iter()
            .any(|(_, g)| g.name == "ENTRANCE"),
        "{:?}",
        h.log()
    );
    assert_eq!(cut(&mut h), "D");
    for letter in 'E'..='Z' {
        assert_eq!(cut(&mut h), letter.to_string());
    }
    assert_eq!(cut(&mut h), "AA");
    assert_eq!(cut(&mut h), "AB");
}

#[test]
fn the_second_section_is_b_and_a_cut_that_misses_is_refused() {
    let mut h = planned();
    let plan = drawn_plan(h.session.drawing(), "PLAN-1").unwrap();
    let fp = plan.resolved.layout.footprint;
    let y = clear_cut(&plan, true);
    h.enter_all(&["BSECTION", "N", "PLAN-1"]);
    h.enter(&format!("{},{y}", fp.x - 1.0));
    h.enter(&format!("{},{y}", fp.right() + 1.0));
    h.enter("");
    assert!(
        h.log().last().unwrap().starts_with("Section A-A"),
        "{:?}",
        h.log()
    );
    // Beside the building: refused, and asked again.
    h.enter_all(&["BSECTION", "N", "PLAN-1", "-5,-5", "-5,-1"]);
    assert_eq!(h.log().last().unwrap(), "The cut misses the building.");
    assert_eq!(h.prompt(), "Specify the cut's first point:");
    let x = clear_cut(&plan, false);
    h.enter(&format!("{x},{}", fp.top() + 1.0));
    h.enter(&format!("{x},{}", fp.y - 1.0));
    h.enter("40,-12");
    assert!(
        h.log()
            .last()
            .unwrap()
            .starts_with("Section B-B of PLAN-1 drawn as SECT-2"),
        "{:?}",
        h.log()
    );
}

/// ADR-0040 §4: a cut that would be drawn wrong is refused with the
/// reason — inside a wall, or across the stair where its section is not
/// drawn — and asked again.
#[test]
fn a_cut_inside_a_wall_or_across_the_stair_is_refused() {
    let mut h = planned();
    let plan = drawn_plan(h.session.drawing(), "PLAN-1").unwrap();
    let fp = plan.resolved.layout.footprint;
    let front = plan.resolved.layout.outline.y;
    h.enter_all(&["BSECTION", "N", "PLAN-1"]);
    h.enter(&format!("{},{front}", fp.x - 1.0));
    h.enter(&format!("{},{front}", fp.right() + 1.0));
    assert_eq!(
        h.log().last().unwrap(),
        "The cut runs inside a wall: move it off the wall."
    );
    assert_eq!(h.prompt(), "Specify the cut's first point:");
    // Square to the stair's climb, across its first flight's middle.
    let placed = plan.stairs.first().expect("the hall holds the stair").1;
    let (sin, cos) = placed.turn.sin_cos();
    let climb = cad_core::Vec2::new(-sin, cos);
    let middle = placed.foot + climb * 0.8;
    let (a, b) = if climb.y.abs() > 0.5 {
        (
            Point2::new(fp.x - 1.0, middle.y),
            Point2::new(fp.right() + 1.0, middle.y),
        )
    } else {
        (
            Point2::new(middle.x, fp.y - 1.0),
            Point2::new(middle.x, fp.top() + 1.0),
        )
    };
    h.enter(&format!("{},{}", a.x, a.y));
    h.enter(&format!("{},{}", b.x, b.y));
    assert!(
        h.log()
            .last()
            .unwrap()
            .starts_with("The cut meets the stair other than up its first flight"),
        "{:?}",
        h.log()
    );
    assert!(on(&h, "SECT-CUT").is_empty());
}
