//! DRAWORDER, TEXTTOFRONT, and WIPEOUT through the session (#226): each
//! option, the tiers they leave, one undo each, and what they refuse.

use cad_core::{EntityId, Point2};
use cad_document::{Entity, WipeoutEntity};

use crate::OverlayItem;
use crate::testing::Harness;

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn said(h: &Harness, message: &str) -> bool {
    h.log().iter().any(|line| line == message)
}

fn order(h: &Harness, id: EntityId) -> i16 {
    h.session
        .drawing()
        .record(id)
        .map(|record| record.order)
        .unwrap()
}

fn orders(h: &Harness) -> Vec<i16> {
    h.ids().into_iter().map(|id| order(h, id)).collect()
}

/// Three horizontal lines, at y = 0, 20, and 40.
fn three_lines() -> Harness {
    let mut h = Harness::new();
    for y in [0, 20, 40] {
        h.enter_all(&["L", &format!("0,{y}"), &format!("100,{y}"), ""]);
    }
    h
}

#[test]
fn front_and_back_move_the_selection_past_everything_and_undo_as_one() {
    let mut h = three_lines();
    h.click_world(p(50.0, 0.0));
    h.click_world(p(50.0, 20.0));
    h.enter("DR");
    assert_eq!(
        h.prompt(),
        "Enter object ordering option or [Above objects/Under objects/Front/Back] <Back>:"
    );
    h.enter("F");
    assert!(said(&h, "2 objects brought to the front."));
    assert_eq!(orders(&h), [1, 1, 0]);
    // Already there: nothing changes, and nothing is recorded.
    h.click_world(p(50.0, 0.0));
    h.click_world(p(50.0, 20.0));
    h.enter_all(&["DRAWORDER", "F"]);
    assert!(said(&h, "The objects are already in front."));
    h.undo();
    assert_eq!(orders(&h), [0, 0, 0], "one undo");

    // Back, by default, with the objects asked for.
    h.enter("DRAWORDER");
    assert!(h.prompt().starts_with("Select objects or ["));
    h.click_world(p(50.0, 40.0));
    h.enter_all(&["", ""]);
    assert!(said(&h, "1 object sent to the back."));
    assert_eq!(orders(&h), [0, 0, -1]);
    // A new object goes on top.
    h.enter_all(&["L", "0,60", "100,60", ""]);
    assert_eq!(orders(&h), [0, 0, -1, 0]);
}

#[test]
fn above_and_under_go_next_to_the_reference_objects() {
    let mut h = three_lines();
    let ids = h.ids();
    h.click_world(p(50.0, 40.0));
    h.enter_all(&["DR", "F"]);
    h.click_world(p(50.0, 20.0));
    h.enter_all(&["DR", "F"]);
    assert_eq!(orders(&h), [0, 2, 1]);
    // The first line just above the third, beneath the second.
    h.click_world(p(50.0, 0.0));
    h.enter_all(&["DR", "A"]);
    assert!(h.prompt().starts_with("Select reference objects or ["));
    h.click_world(p(50.0, 40.0));
    h.enter("");
    assert!(said(&h, "1 object brought above."));
    assert_eq!(order(&h, ids[0]), 2);
    assert_eq!(order(&h, ids[2]), 1);
    assert_eq!(
        order(&h, ids[1]),
        3,
        "what was over the reference made room"
    );
    // Under the third.
    h.click_world(p(50.0, 20.0));
    h.enter_all(&["DR", "U"]);
    h.click_world(p(50.0, 40.0));
    h.enter("");
    assert!(order(&h, ids[1]) < order(&h, ids[2]));
    // No reference: nothing moves.
    h.click_world(p(50.0, 20.0));
    h.enter_all(&["DR", "U", ""]);
    assert!(said(&h, "No reference objects selected."));
}

#[test]
fn texttofront_brings_every_text_or_dimension_in_front() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "100,0", ""]);
    h.enter_all(&["TEXT", "10,10", "5", "0", "Note"]);
    h.enter_all(&["DIMLINEAR", "0,0", "100,0", "50,-20"]);
    h.enter_all(&["L", "0,50", "100,50", ""]);
    let ids = h.ids();
    h.enter("TEXTTOFRONT");
    assert_eq!(
        h.prompt(),
        "Bring to front or [Text/Dimensions/Leaders/All] <All>:"
    );
    h.enter("T");
    assert!(said(&h, "1 object brought to the front."));
    assert_eq!(order(&h, ids[1]), 1);
    assert_eq!(order(&h, ids[2]), 0);
    // Both kinds, each keeping its place against the other.
    h.enter_all(&["TEXTTOFRONT", ""]);
    assert!(said(&h, "2 objects brought to the front."));
    assert_eq!((order(&h, ids[2]), order(&h, ids[1])), (1, 2));
    h.enter_all(&["TEXTTOFRONT", "L"]);
    assert!(said(
        &h,
        "There is nothing of that kind to bring to the front."
    ));
    h.undo();
    assert_eq!(order(&h, ids[2]), 0);
}

/// #569: a multileader is a leader here as a leader is, by `Leaders` and by
/// `All`, and is no text or dimension.
#[test]
fn texttofront_brings_multileaders_with_the_leaders() {
    for (option, moves) in [("L", true), ("", true), ("T", false), ("D", false)] {
        let mut h = Harness::new();
        h.enter_all(&["MLEADER", "0,0", "10,10", "NOTE"]);
        h.enter_all(&["L", "0,5", "20,5", ""]);
        h.click_world(p(18.0, 5.0));
        h.enter_all(&["DRAWORDER", "F"]);
        assert_eq!(orders(&h), [0, 1], "{:?}", h.log());
        h.enter_all(&["TEXTTOFRONT", option]);
        if moves {
            assert_eq!(
                h.log().last().unwrap(),
                "1 object brought to the front.",
                "{option:?}"
            );
            assert_eq!(orders(&h), [2, 1], "{option:?}");
            h.undo();
        }
        assert_eq!(orders(&h), [0, 1], "{option:?}");
    }
}

/// #570: what is on a locked layer keeps its place, and is counted as the
/// selection counts it.
#[test]
fn texttofront_leaves_what_is_on_a_locked_layer() {
    let mut h = Harness::new();
    h.enter_all(&["TEXT", "0,10", "5", "0", "one"]);
    h.enter_all(&["LAYER", "New", "A", "Set", "A", "Lock", "0", ""]);
    h.enter_all(&["LINE", "0,0", "50,0", ""]);
    h.click_world(p(12.0, 0.0));
    h.enter_all(&["DRAWORDER", "F"]);
    assert_eq!(orders(&h), [0, 1], "{:?}", h.log());

    // Nothing but the locked text: nothing changes.
    let revision = h.session.drawing().revision();
    h.enter_all(&["TEXTTOFRONT", ""]);
    assert_eq!(h.log().last().unwrap(), "1 was on a locked layer.");
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(h.session.drawing().revision(), revision);

    // One on another layer goes, and is the only one counted.
    h.enter_all(&["TEXT", "0,30", "5", "0", "two"]);
    h.enter_all(&["TEXTTOFRONT", "Text"]);
    let log = h.log();
    assert_eq!(
        log[log.len() - 2..],
        ["1 was on a locked layer.", "1 object brought to the front."]
    );
    assert_eq!(orders(&h), [0, 1, 2]);

    // The locks the other way round: the first goes, the second stays.
    h.enter_all(&["LAYER", "Unlock", "0", ""]);
    h.enter_all(&["LAYER", "Lock", "A", ""]);
    h.enter_all(&["TEXTTOFRONT", ""]);
    assert_eq!(h.log().last().unwrap(), "1 object brought to the front.");
    assert_eq!(orders(&h), [3, 1, 2]);
}

fn wipeouts(h: &Harness) -> Vec<WipeoutEntity> {
    h.entities()
        .into_iter()
        .filter_map(|entity| match entity {
            Entity::Wipeout(wipeout) => Some(wipeout),
            _ => None,
        })
        .collect()
}

#[test]
fn a_wipeout_is_made_over_everything_and_what_follows_lies_over_it() {
    let mut h = three_lines();
    h.enter("WIPEOUT");
    assert_eq!(
        h.prompt(),
        "Specify first point or [Frames/Polyline] <Polyline>:"
    );
    h.enter_all(&["10,-10", "60,-10"]);
    h.enter("");
    assert!(said(&h, "A wipeout needs three points at least."));
    // The preview closes the ring at the pointer.
    h.move_to_world(p(60.0, 30.0));
    let closing = h.session.overlay().into_iter().any(|item| {
        matches!(item, OverlayItem::PreviewSegment { start, end }
            if start == p(60.0, 30.0) && end == p(10.0, -10.0))
    });
    assert!(closing, "the ring closes at the pointer");
    h.enter_all(&["60,30", "10,30", ""]);
    let [wipeout] = wipeouts(&h).try_into().unwrap();
    assert_eq!(wipeout.vertices.len(), 4);
    assert_eq!(orders(&h), [0, 0, 0, 1], "over the lines");
    h.enter_all(&["TEXT", "20,5", "5", "0", "Note"]);
    assert_eq!(
        *orders(&h).last().unwrap(),
        1,
        "the note in the wipeout's tier, over it"
    );
    h.undo();
    h.undo();
    assert!(wipeouts(&h).is_empty(), "one undo");
}

#[test]
fn a_wipeout_from_a_closed_polyline_and_frames_switched() {
    let mut h = Harness::new();
    h.enter_all(&["PLINE", "0,0", "40,0", "40,20", "C"]);
    h.enter_all(&["PLINE", "0,50", "40,50", ""]);
    h.enter_all(&["WIPEOUT", ""]);
    assert_eq!(h.prompt(), "Select a closed polyline:");
    h.click_world(p(20.0, 50.0));
    assert!(said(
        &h,
        "The polyline is open: a wipeout needs a closed one."
    ));
    h.click_world(p(20.0, 0.0));
    assert_eq!(h.prompt(), "Erase polyline? [Yes/No] <No>:");
    h.enter("Y");
    assert_eq!(wipeouts(&h).len(), 1);
    assert_eq!(h.entities().len(), 2, "the closed polyline is gone");

    assert!(h.session.drawing().settings().wipeout_frame);
    h.enter_all(&["WIPEOUT", "F", "OFF"]);
    assert!(said(&h, "Wipeout frames are hidden."));
    assert!(!h.session.drawing().settings().wipeout_frame);
    h.undo();
    assert!(h.session.drawing().settings().wipeout_frame, "one undo");
}

#[test]
fn a_wipeout_snaps_at_its_corners_and_the_middles_of_its_edges() {
    use crate::snap::{SnapMode, entity_snap_points};
    let wipeout = Entity::Wipeout(
        WipeoutEntity::new(vec![p(0.0, 0.0), p(40.0, 0.0), p(40.0, 20.0)]).unwrap(),
    );
    let tables = cad_document::Tables::none();
    let mut corners = entity_snap_points(&wipeout, SnapMode::Endpoint, tables);
    corners.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    corners.dedup();
    assert_eq!(corners, [p(0.0, 0.0), p(40.0, 0.0), p(40.0, 20.0)]);
    let middles = entity_snap_points(&wipeout, SnapMode::Midpoint, tables);
    assert_eq!(middles, [p(20.0, 0.0), p(40.0, 10.0), p(20.0, 10.0)]);
}

#[test]
fn explode_keeps_the_pieces_in_the_exploded_objects_tier() {
    // #427: a polyline sent to the back comes apart into lines that stay
    // at the back, under the lines crossing it, as a copy keeps its
    // source's tier.
    let mut h = Harness::new();
    h.enter_all(&["PLINE", "0,10", "100,10", "100,40", ""]);
    h.enter_all(&["L", "20,0", "20,50", ""]);
    h.enter_all(&["L", "60,0", "60,50", ""]);
    h.click_world(p(50.0, 10.0));
    h.enter_all(&["DRAWORDER", "B"]);
    assert_eq!(orders(&h), [-1, 0, 0], "{:?}", h.log());
    h.click_world(p(50.0, 10.0));
    h.enter("EXPLODE");
    assert!(
        said(&h, "1 polyline exploded into 2 objects."),
        "{:?}",
        h.log()
    );
    let pieces: Vec<i16> = h
        .ids()
        .into_iter()
        .filter(|id| id.raw() > 3)
        .map(|id| order(&h, id))
        .collect();
    assert_eq!(pieces, [-1, -1]);
    assert_eq!(orders(&h), [0, 0, -1, -1]);
    h.undo();
    assert_eq!(orders(&h), [-1, 0, 0], "one undo");
}

/// A line at y = 5 with a wipeout over its middle: tiers 0 and 1.
fn masked_line() -> Harness {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,5", "20,5", ""]);
    h.enter_all(&["WIPEOUT", "5,0", "15,0", "15,10", "5,10", ""]);
    assert_eq!(orders(&h), [0, 1]);
    h
}

/// #568: a copy pasted is painted as the original is, over what is there.
#[test]
fn a_paste_keeps_the_order_of_what_was_copied_over_what_is_there() {
    let mut h = masked_line();
    h.enter_all(&["COPYCLIP", "ALL", "", "PASTECLIP", "50,50"]);
    assert_eq!(orders(&h), [0, 1, 1, 2], "the wipeout over the line");
    h.enter_all(&["PASTECLIP", "50,80"]);
    assert_eq!(orders(&h)[4..], [2, 3]);
    h.undo();
    h.undo();
    assert_eq!(orders(&h), [0, 1], "one undo each");
    // In another drawing, whose tiers are its own.
    h.session.new_drawing();
    h.enter_all(&["PASTECLIP", "0,0"]);
    assert_eq!(orders(&h), [0, 1]);
    assert_eq!(wipeouts(&h).len(), 1);
}

/// #568: what `DRAWORDER` put in order comes out in it, its tiers one apart
/// whatever they were.
#[test]
fn a_paste_keeps_an_order_given_with_draworder() {
    let mut h = three_lines();
    // The first line in front, the last at the back: 1, 0, and -1.
    h.click_world(p(50.0, 0.0));
    h.enter_all(&["DRAWORDER", "F"]);
    h.click_world(p(50.0, 40.0));
    h.enter_all(&["DRAWORDER", "B"]);
    assert_eq!(orders(&h), [1, 0, -1]);
    h.click_world(p(50.0, 0.0));
    h.click_world(p(50.0, 40.0));
    h.enter_all(&["COPYCLIP", "PASTECLIP", "0,100"]);
    assert_eq!(orders(&h)[3..], [2, 1]);
}

/// The definition of `name`: each object's kind, in its order.
fn defined(h: &Harness, name: &str) -> Vec<&'static str> {
    let blocks = h.session.drawing().blocks();
    let block = blocks.get(blocks.find(name).unwrap()).unwrap();
    block
        .entities
        .iter()
        .map(|r| r.entity.kind_name())
        .collect()
}

/// #632: BLOCK keeps the order its objects were painted in, whatever their
/// IDs, and its reference goes where the topmost was; EXPLODE gives each
/// part a tier that keeps it, moving what is over them up to make room.
#[test]
fn block_and_explode_keep_the_order_of_the_objects() {
    let mut h = masked_line();
    h.enter_all(&["TEXT", "7,4", "2", "0", "D"]);
    // A line made last and sent to the back; a line over it all.
    h.enter_all(&["L", "0,7", "20,7", ""]);
    let back = *h.ids().last().unwrap();
    h.click_world(p(2.0, 7.0));
    h.enter_all(&["DRAWORDER", "B"]);
    assert_eq!(orders(&h), [0, 1, 1, -1]);
    h.enter_all(&["BLOCK", "TAG", "0,0", "ALL", ""]);
    assert_eq!(defined(&h, "tag"), ["line", "line", "wipeout", "text"]);
    let block = h.session.drawing().blocks().find("tag").unwrap();
    let first = h.session.drawing().blocks().get(block).unwrap().entities[0].clone();
    assert!(
        matches!(&*first.entity, Entity::Line(line) if line.start == p(0.0, 7.0)),
        "the line at the back first, though made last ({back:?})"
    );
    assert_eq!(orders(&h), [1], "where the topmost was");
    h.enter_all(&["L", "0,2", "20,2", ""]);
    assert_eq!(orders(&h), [1, 1]);

    h.click_world(p(0.5, 5.0));
    assert_eq!(h.session.selection().len(), 1);
    h.enter("EXPLODE");
    assert!(
        said(&h, "1 block reference exploded into 4 objects."),
        "{:?}",
        h.log()
    );
    // The line over the block moved up with the wipeout's tier.
    assert_eq!(orders(&h), [2, 1, 1, 2, 2]);
    h.undo();
    assert_eq!(orders(&h), [1, 1], "one undo");
}

/// #632: what lies over a block of its own tier, though it was made before
/// it, comes first in no definition: a text over a tag, and a line over a
/// symbol with a solid fill.
#[test]
fn a_block_made_after_what_lies_over_it_is_defined_beneath_it() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,50", "200,50", ""]);
    h.enter_all(&["WIPEOUT", "50,0", "150,0", "150,100", "50,100", ""]);
    h.enter_all(&["TEXT", "80,45", "10", "0", "D"]);
    // The line and the wipeout, not the text.
    let text = *h.ids().last().unwrap();
    h.click_world(p(25.0, 50.0));
    h.click_world(p(75.0, 0.0));
    assert_eq!(h.session.selection().len(), 2);
    h.enter_all(&["BLOCK", "MASK", "0,0"]);
    assert_eq!(orders(&h), [1, 1]);
    assert_eq!(h.ids()[0], text);
    h.enter_all(&["BLOCK", "TAG", "0,0", "ALL", ""]);
    assert_eq!(defined(&h, "TAG"), ["block reference", "text"]);

    let mut h = Harness::new();
    h.enter_all(&["PLINE", "0,0", "100,0", "100,100", "0,100", "C"]);
    h.enter_all(&["HATCH", "50,50"]);
    let fill = *h.ids().last().unwrap();
    assert!(h.session.drawing().entity(fill).unwrap().is_fill());
    h.click_world(p(30.0, 30.0));
    h.enter_all(&["BLOCK", "FILL", "0,0"]);
    h.enter_all(&["BLOCK", "SYMBOL", "0,0", "ALL", ""]);
    assert_eq!(defined(&h, "SYMBOL"), ["block reference", "polyline"]);
}

/// #632: a block that hides what is beneath it is placed over everything, as
/// a wipeout is made; any other in the top tier. So is one pasted alone.
#[test]
fn a_block_that_covers_goes_over_everything() {
    let mut h = masked_line();
    h.enter_all(&["BLOCK", "TAG", "0,0", "ALL", ""]);
    h.enter_all(&["ERASE", "ALL", "", "L", "0,5", "200,5", ""]);
    assert_eq!(orders(&h), [0], "a wall");
    h.enter_all(&["INSERT", "TAG", "50,0", "", ""]);
    assert_eq!(orders(&h), [0, 1]);
    h.click_world(p(55.0, 2.0));
    assert_eq!(h.session.selection().len(), 1);
    h.enter_all(&["CUTCLIP", "PASTECLIP", "100,0"]);
    assert_eq!(orders(&h), [0, 1]);

    h.enter_all(&["L", "0,50", "20,50", ""]);
    let line = *h.ids().last().unwrap();
    h.click_world(p(10.0, 50.0));
    h.enter_all(&["BLOCK", "PLAIN", "0,50"]);
    assert!(!h.ids().contains(&line), "{:?}", h.log());
    h.enter_all(&["INSERT", "PLAIN", "50,80", "", ""]);
    assert_eq!(orders(&h), [0, 1, 1, 1], "nothing to hide: in the top tier");
}

/// #632: a file inserted as a block, and a block written out as a file, are
/// painted as they were.
#[test]
fn a_block_keeps_its_order_from_a_file_and_to_one() {
    let mut source = masked_line();
    // The line made after the wipeout, and sent beneath it.
    source.enter_all(&["L", "0,7", "20,7", ""]);
    source.click_world(p(2.0, 7.0));
    source.enter_all(&["DRAWORDER", "B"]);
    assert_eq!(orders(&source), [0, 1, -1]);

    let mut h = Harness::new();
    h.enter_all(&["INSERT", "~"]);
    h.session
        .insert_drawing(source.session.drawing().clone(), "tag.dxf", vec![]);
    h.enter_all(&["0,0", "", ""]);
    assert_eq!(defined(&h, "tag"), ["line", "line", "wipeout"]);

    h.enter_all(&["WBLOCK", "TAG", ""]);
    let (_, file) = h.session.take_block_file().expect("a file to write");
    let written: Vec<(i16, bool)> = file
        .records()
        .map(|(_, record)| (record.order, record.entity.is_fill()))
        .collect();
    assert_eq!(written, [(0, false), (0, false), (1, true)]);
}

/// #568: a wipeout cut and pasted by itself still hides what it is put on:
/// it goes over the top tier, as one newly made does.
#[test]
fn a_wipeout_pasted_alone_goes_over_everything() {
    let mut h = masked_line();
    let line = h.ids()[0];
    h.click_world(p(5.0, 2.0));
    assert_eq!(h.session.selection().len(), 1);
    h.enter("CUTCLIP");
    assert_eq!(h.ids(), [line]);
    h.enter_all(&["PASTECLIP", "5,0"]);
    assert_eq!(orders(&h), [0, 1]);
    assert_eq!(wipeouts(&h).len(), 1);
}

/// #568: the file WBLOCK writes is painted as the objects were.
#[test]
fn wblock_writes_the_order_of_its_objects() {
    let mut h = masked_line();
    h.enter_all(&["WBLOCK", "", "ALL", "", "0,0", "tag"]);
    let (_, file) = h.session.take_block_file().expect("a file to write");
    let written: Vec<(i16, bool)> = file
        .records()
        .map(|(_, record)| (record.order, record.entity.is_fill()))
        .collect();
    assert_eq!(written, [(0, false), (1, true)]);
}
