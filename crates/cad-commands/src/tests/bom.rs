//! BOMTABLE and BALLOON (ADR-0041 §5, #354): the parts drawn as a table and
//! placed as a view; balloons by part number, clear of each other, refused
//! for a part no bill has.

use cad_core::Point2;
use cad_document::Entity;

use crate::bom::BALLOON_GROUP;
use crate::compose::{parts_on, sheet_of, views_on};
use crate::testing::Harness;

fn sheet() -> Harness {
    let mut h = Harness::new();
    h.enter_all(&[
        "UNITS",
        "mm",
        "TITLEBLOCK",
        "A3",
        "Landscape",
        "1",
        "ARMOUR",
        "",
        "",
        "",
        "",
        "Third",
        "0,0",
    ]);
    h
}

#[test]
fn a_bill_of_materials_is_a_table_placed_as_a_view_with_its_parts() {
    let mut h = sheet();
    h.enter_all(&[
        "BOMTABLE",
        "1, Shell, 2, Titanium alloy",
        "2, Frame, 1",
        "1, Again, 1",
    ]);
    assert_eq!(
        h.log().last().unwrap(),
        "Part 1 is in a bill of materials already."
    );
    h.enter_all(&["", ""]);
    assert_eq!(
        h.log().last().unwrap(),
        "A bill of materials of 2 parts placed on TITLE-1 as bom."
    );
    let parts = parts_on(h.session.drawing(), "TITLE-1");
    assert_eq!(parts.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(parts[0].material, "Titanium alloy");
    let view = views_on(h.session.drawing(), "TITLE-1")
        .into_iter()
        .find(|v| v.id == "bom")
        .unwrap();
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "BILL OF MATERIALS"))
    );
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "Titanium alloy"))
    );
    // One undo takes the table and its view.
    h.enter("U");
    assert!(views_on(h.session.drawing(), "TITLE-1").is_empty());
    assert!(
        !h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "Titanium alloy"))
    );
    let _ = view;
}

#[test]
fn a_balloon_names_a_part_of_the_bill_and_stays_clear_of_another() {
    let mut h = sheet();
    h.enter_all(&["BOMTABLE", "1, Shell, 2", "", ""]);
    h.enter_all(&["BALLOON", "3"]);
    assert_eq!(
        h.log().last().unwrap(),
        "No bill of materials on the sheet has part 3."
    );
    h.enter_all(&["1", "100,100", "130,130", "1", "105,100", "130,130", ""]);
    let drawing = h.session.drawing();
    let balloons: Vec<_> = drawing
        .groups()
        .iter()
        .filter(|(_, g)| g.name.starts_with(BALLOON_GROUP))
        .map(|(_, g)| g.clone())
        .collect();
    assert_eq!(balloons.len(), 2);
    let circles = crate::bom::balloon_circles(drawing);
    assert_eq!(circles[0].center, Point2::new(130.0, 130.0));
    assert!(
        circles[0].center.distance_to(circles[1].center) >= 11.0 - 1e-9,
        "moved clear"
    );
    // A leader, a dot, the circle, the number.
    let first: Vec<&Entity> = balloons[0]
        .members
        .iter()
        .map(|id| drawing.entity(*id).unwrap())
        .collect();
    assert!(matches!(first[0], Entity::Line(_)));
    assert!(
        first
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "1"))
    );
}

/// #598: a drawing of two sheets, each with a balloon of its own. The
/// second is laid out as the first is, whose balloon is not among what it
/// centres — the box round both sheets fits on neither — and stays where it
/// is; nor is it held against the second's bill, which has other parts.
#[test]
fn a_second_sheet_is_centred_and_reviewed_without_the_firsts_balloons() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    let mut run = |part: u32| {
        let intent = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
                {{"op": "title_block", "paper": "A3", "scale": 1, "title": "BLOCK", "projection": "third", "at": [0, 0]}},
                {{"op": "view", "id": "front", "placed": "principal", "operations": [
                    {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}}]}},
                {{"op": "bill_of_materials", "parts": [{{"number": {part}, "name": "Block", "quantity": 1}}]}},
                {{"op": "balloon", "part": {part}, "view": "front", "at": [100, 60], "to": [130, 80]}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        h.session
            .run_intent(&intent)
            .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
        let drawing = h.session.drawing();
        let sheet = sheet_of(drawing).unwrap();
        // Where the front view is and the balloon's circle, from the
        // border's corner; and every balloon's circle as it is.
        let corner = sheet.frame.border.min();
        let front = views_on(drawing, &sheet.group)
            .into_iter()
            .find(|v| v.id == "front")
            .unwrap();
        let circles: Vec<Point2> = drawing
            .groups()
            .iter()
            .filter(|(_, g)| g.name.starts_with(BALLOON_GROUP))
            .flat_map(|(_, g)| g.members.iter().filter_map(|id| drawing.entity(*id)))
            .filter_map(|e| match e {
                Entity::Circle(c) if c.radius > 4.0 => Some(c.center),
                _ => None,
            })
            .collect();
        (
            sheet.group,
            front.origin - corner,
            *circles.last().unwrap() - corner,
            circles,
            crate::review::review(drawing),
        )
    };
    let (first, view, balloon, before, _) = run(1);
    let (second, view_again, balloon_again, after, findings) = run(7);
    assert_ne!(first, second);
    assert!(
        (view_again - view).length() < 1e-9,
        "{view:?} and {view_again:?}"
    );
    assert!(
        (balloon_again - balloon).length() < 1e-9,
        "{balloon:?} and {balloon_again:?}"
    );
    assert_eq!((before.len(), after.len()), (1, 2));
    assert_eq!(after[0], before[0], "the first sheet's stays");
    assert!(
        findings.iter().all(|f| !f.contains("A balloon names part")),
        "{findings:?}"
    );
}

#[test]
fn without_a_sheet_or_a_bill_nothing_is_made() {
    let mut h = Harness::new();
    h.enter("BOMTABLE");
    assert_eq!(
        h.log().last().unwrap(),
        "There is no sheet to place a bill of materials on: draw one with TITLEBLOCK first."
    );
    let mut h = sheet();
    h.enter("BALLOON");
    assert_eq!(
        h.log().last().unwrap(),
        "The sheet has no bill of materials: make one with BOMTABLE first."
    );
}

/// NOTES (#355): the lines wrapped to the width in paper millimetres, 3.5
/// high, titled, placed as a view.
#[test]
fn notes_are_a_wrapped_block_placed_as_a_view() {
    let mut h = sheet();
    h.enter_all(&[
        "NOTES",
        "Shell 4 mm titanium alloy.",
        "Joint clearance 15 mm.",
        "",
        "80",
        "",
    ]);
    assert_eq!(h.log().last().unwrap(), "Notes placed on TITLE-1 as notes.");
    let notes = h
        .entities()
        .into_iter()
        .find_map(|e| match e {
            Entity::MText(m) => Some(m),
            _ => None,
        })
        .unwrap();
    assert_eq!(notes.width, 80.0);
    assert_eq!(notes.height, 3.5);
    assert_eq!(
        notes.content,
        "Shell 4 mm titanium alloy.\nJoint clearance 15 mm."
    );
    assert!(
        h.entities()
            .iter()
            .any(|e| matches!(e, Entity::Text(t) if t.content == "NOTES"))
    );
}

/// #599: a balloon stays clear of those there where they are now, not
/// where they were put: moved with the sheet's views, or by hand.
#[test]
fn a_balloon_stays_clear_of_one_that_was_moved() {
    let centres = |h: &Harness| -> Vec<Point2> {
        crate::bom::balloon_circles(h.session.drawing())
            .iter()
            .map(|c| c.center)
            .collect()
    };
    let typed = |p: Point2| format!("{},{}", p.x, p.y);
    let on = |at: Point2| typed(at - cad_core::Vec2::new(30.0, 30.0));

    let mut h = sheet();
    h.enter_all(&["BOMTABLE", "1, Shell, 2", "2, Frame, 1", "", ""]);
    h.enter_all(&["BALLOON", "1", "100,100", "130,130", ""]);
    let put = centres(&h)[0];
    h.enter("CENTERVIEWS");
    let moved = centres(&h)[0];
    assert!(put.distance_to(moved) > 11.0, "{put:?} to {moved:?}");
    // On it, as it is now: out along the leader.
    h.enter_all(&["BALLOON", "2", &on(moved), &typed(moved), ""]);
    let [first, second] = centres(&h)[..] else {
        panic!("{:?}", h.log())
    };
    assert_eq!(first, moved);
    assert!(
        first.distance_to(second) >= 11.0 - 1e-9,
        "{first:?} and {second:?}"
    );
    // Where it was is free.
    h.enter_all(&["BALLOON", "2", &on(put), &typed(put), ""]);
    assert!(centres(&h)[2].distance_to(put) < 1e-9, "{:?}", centres(&h));

    // Moved by hand.
    let mut h = sheet();
    h.enter_all(&["BOMTABLE", "1, Shell, 2", "", ""]);
    h.enter_all(&["BALLOON", "1", "100,100", "130,130", ""]);
    let members = h
        .session
        .drawing()
        .groups()
        .iter()
        .find(|(_, g)| g.name.starts_with(BALLOON_GROUP))
        .map(|(_, g)| g.members.clone())
        .unwrap();
    h.session.select_only(&members);
    h.enter_all(&["MOVE", "0,0", "50,0"]);
    h.enter_all(&["BALLOON", "1", "150,100", "180,130", ""]);
    let [first, second] = centres(&h)[..] else {
        panic!("{:?}", h.log())
    };
    assert_eq!(first, Point2::new(180.0, 130.0));
    assert!(
        first.distance_to(second) >= 11.0 - 1e-9,
        "{first:?} and {second:?}"
    );
}
