//! Proposals (#254): an intent run against a copy, shown by the overlay,
//! applied on Accept as one undo, dropped on Reject without a trace.

use std::collections::BTreeSet;

use cad_core::Point2;
use cad_document::{CircleEntity, Entity, LayoutId, LineEntity};
use cad_intent::{Intent, VERSION, parse};

use crate::difference::{Difference, Tally};
use crate::testing::Harness;
use crate::{Dirty, OverlayItem};

fn document(operations: &str) -> Intent {
    parse(&format!(
        r#"{{"version": {VERSION}, "operations": [{operations}]}}"#
    ))
    .unwrap()
}

fn with_a_line() -> Harness {
    Harness::with_entities([Entity::Line(LineEntity::new(
        Point2::new(0.0, 0.0),
        Point2::new(100.0, 0.0),
    ))])
}

fn proposal_items(h: &Harness) -> (usize, usize) {
    let items = h.session.overlay();
    let added = items
        .iter()
        .filter(|item| matches!(item, OverlayItem::ProposalAdded(_)))
        .count();
    let removed = items
        .iter()
        .filter(|item| matches!(item, OverlayItem::ProposalRemoved(_)))
        .count();
    (added, removed)
}

#[test]
fn a_proposal_leaves_the_drawing_and_its_revision_untouched() {
    let mut h = with_a_line();
    let revision = h.session.drawing().revision();
    let dirty = h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10},
           {"op": "move", "targets": [1], "displacement": [0, 20]}"#,
    ));
    assert!(dirty.contains(Dirty::OVERLAY));
    assert!(!dirty.contains(Dirty::SCENE));
    assert_eq!(h.session.drawing().revision(), revision);
    assert_eq!(h.session.drawing().len(), 1);
    assert!(!h.session.drawing().can_undo());

    let proposal = h.session.proposal().expect("a proposal");
    assert_eq!(proposal.added.len(), 1);
    assert_eq!(proposal.changed.len(), 1);
    assert!(proposal.removed.is_empty());
    assert!(matches!(
        &proposal.added[0].1,
        Entity::Circle(c) if *c == CircleEntity::new(Point2::new(50.0, 50.0), 10.0)
    ));
    let summary = proposal.summary();
    assert_eq!(summary.headline, "Adds 1 object, changes 1 object");
    assert_eq!(summary.error, None);
    assert_eq!(summary.operations.len(), 2);
    // The circle and the moved line in the proposal's style; the line as
    // it is now in the removal's.
    assert_eq!(proposal_items(&h), (2, 1));
    // The pointer moves; the proposal stays, and the drawing too.
    h.move_to(10.0, 10.0);
    assert_eq!(proposal_items(&h), (2, 1));
    assert_eq!(h.session.drawing().revision(), revision);
}

/// A proposal is brought into view when it is not (#358): an A3 sheet far
/// larger than the screen is fitted, and ZOOM Previous goes back; a small
/// one already in view moves nothing.
#[test]
fn a_proposal_out_of_view_is_brought_into_it_and_one_in_view_is_not() {
    let mut h = with_a_line();
    // Most of the view is about the line: the circle near it is in view.
    let before = h.session.view().clone();
    let dirty = h.session.propose(document(
        r#"{"op": "circle", "center": [50, 0], "radius": 5}"#,
    ));
    assert!(!dirty.contains(Dirty::VIEW));
    assert_eq!(*h.session.view(), before);
    h.session.reject_proposal();
    // A large rectangle far off: fitted, whole.
    let dirty = h.session.propose(document(
        r#"{"op": "rectangle", "corner": [100000, 100000], "opposite": [520000, 397000]}"#,
    ));
    assert!(dirty.contains(Dirty::VIEW));
    let visible = h.session.view().visible_bounds();
    assert!(visible.min().x <= 100000.0 && visible.max().x >= 520000.0);
    assert!(visible.min().y <= 100000.0 && visible.max().y >= 397000.0);
    // The drawing is as it was; ZOOM Previous returns to the view left.
    assert_eq!(h.session.drawing().len(), 1);
    h.session.reject_proposal();
    h.enter_all(&["ZOOM", "P"]);
    assert_eq!(*h.session.view(), before);
}

#[test]
fn accept_is_one_undo_and_makes_what_was_shown() {
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10},
           {"op": "copy", "targets": [1], "displacement": [0, 30]},
           {"op": "move", "targets": [1], "displacement": [0, 20]}"#,
    ));
    let shown: Vec<Entity> = {
        let proposal = h.session.proposal().unwrap();
        proposal
            .added
            .iter()
            .map(|(_, e)| e.clone())
            .chain(proposal.changed.iter().map(|(_, _, after)| after.clone()))
            .collect()
    };
    let accepted = h.session.accept_proposal();
    assert_eq!(accepted.refused, None);
    let dirty = accepted.dirty;
    assert!(dirty.contains(Dirty::SCENE));
    assert!(h.session.proposal().is_none());
    assert_eq!(proposal_items(&h), (0, 0));
    assert_eq!(h.session.drawing().len(), 3);
    for entity in &shown {
        assert!(h.entities().contains(entity), "{entity:?}");
    }
    assert_eq!(h.log().last().unwrap(), "Proposal accepted.");

    // One undo takes all three operations back.
    h.undo();
    assert_eq!(h.session.drawing().len(), 1);
    assert_eq!(
        h.lines()[0],
        LineEntity::new(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0))
    );
    assert!(!h.session.drawing().can_undo());
    h.redo();
    assert_eq!(h.session.drawing().len(), 3);
}

/// #371: Accept while a command is still asking ends the command first,
/// outside the proposal's undo step: one U takes back the proposal alone,
/// and the next the work the command did before.
#[test]
fn accept_during_a_command_leaves_its_work_out_of_the_proposals_undo() {
    let mut h = Harness::new();
    h.enter_all(&["LINE", "0,0", "10,0"]);
    assert_eq!(
        h.session.drawing().len(),
        1,
        "one segment, LINE still asking"
    );
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 5}"#,
    ));
    h.session.accept_proposal();
    assert_eq!(h.session.drawing().len(), 2);
    assert_eq!(h.prompt(), "Command:");
    h.undo();
    let left: Vec<Entity> = h
        .session
        .drawing()
        .entities()
        .map(|(_, e)| e.clone())
        .collect();
    assert_eq!(
        left,
        vec![Entity::Line(LineEntity::new(
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0)
        ))]
    );
    h.undo();
    assert_eq!(h.session.drawing().len(), 0);

    // One Escape would only close a fence being drawn, and leave the
    // command asking: Accept ends the command itself, whatever it is in
    // the middle of, before the proposal's group opens.
    let mut h = Harness::new();
    h.enter_all(&["LINE", "0,0", "10,0", ""]);
    h.enter_all(&["ERASE", "F", "20,20"]);
    assert_eq!(h.prompt(), "Next fence point or [Undo]:");
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 5}"#,
    ));
    h.session.accept_proposal();
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(h.session.drawing().len(), 2);
    h.undo();
    assert_eq!(h.session.drawing().len(), 1, "the circle alone taken back");
    assert!(matches!(
        h.session
            .drawing()
            .entities()
            .next()
            .map(|(_, e)| e.clone()),
        Some(Entity::Line(_))
    ));
}

#[test]
fn reject_leaves_no_trace_and_a_new_proposal_replaces_the_old() {
    let mut h = with_a_line();
    let revision = h.session.drawing().revision();
    h.session.propose(document(
        r#"{"op": "circle", "center": [0, 0], "radius": 5}"#,
    ));
    h.session
        .propose(document(r#"{"op": "line", "points": [[0, 10], [10, 10]]}"#));
    assert_eq!(h.session.proposal().unwrap().added.len(), 1);
    assert!(matches!(
        h.session.proposal().unwrap().added[0].1,
        Entity::Line(_)
    ));
    let dirty = h.session.reject_proposal();
    assert!(dirty.contains(Dirty::OVERLAY));
    assert!(h.session.proposal().is_none());
    assert_eq!(proposal_items(&h), (0, 0));
    assert_eq!(h.session.drawing().revision(), revision);
    assert!(!h.session.drawing().can_undo());
    assert_eq!(h.session.reject_proposal(), Dirty::NONE);
    let accepted = h.session.accept_proposal();
    assert_eq!(accepted.dirty, Dirty::NONE);
    assert_eq!(
        accepted.refused.as_deref(),
        Some("There is no proposal to accept.")
    );
}

#[test]
fn a_proposal_that_stops_says_why_and_shows_what_ran_before() {
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "circle", "center": [0, 0], "radius": 5},
           {"op": "move", "targets": [99], "displacement": [1, 1]}"#,
    ));
    let summary = h.session.proposal().unwrap().summary();
    assert_eq!(summary.added, 1);
    assert_eq!(
        summary.error.as_deref(),
        Some("operation 1: no object 99 in the drawing")
    );
    // Removing is shown too.
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "line", "points": [[50, -20], [50, 20]]},
           {"op": "trim", "edges": [1], "targets": [{"id": 2, "near": [50, -15]}]}"#,
    ));
    let proposal = h.session.proposal().unwrap();
    assert_eq!(proposal.added.len(), 1, "the trimmed line, as it ends up");
    assert_eq!(proposal.summary().headline, "Adds 1 object");
}

/// A document that could not be read is a proposal stopped before anything
/// ran (#588): it takes the place of the one before, says why in its
/// summary and in the log, draws nothing, and Accept applies nothing.
#[test]
fn a_document_that_is_not_valid_is_a_stopped_proposal_that_says_why() {
    let mut h = with_a_line();
    let revision = h.session.drawing().revision();
    h.session.propose(document(
        r#"{"op": "circle", "center": [0, 0], "radius": 5}"#,
    ));
    let dirty = h
        .session
        .refuse_proposal("version 9999 is not read; this is version 27");
    assert!(dirty.contains(Dirty::OVERLAY | Dirty::UI));
    let summary = h.session.proposal().unwrap().summary();
    assert_eq!(
        summary.error.as_deref(),
        Some("the proposal is not valid: version 9999 is not read; this is version 27")
    );
    assert_eq!((summary.added, summary.changed, summary.removed), (0, 0, 0));
    assert_eq!(proposal_items(&h), (0, 0));
    let last = |h: &Harness| h.session.log_since(0).last().cloned().unwrap_or_default();
    assert_eq!(
        last(&h),
        "The proposal is not valid: version 9999 is not read; this is version 27."
    );

    let accepted = h.session.accept_proposal();
    assert_eq!(accepted.refused, Some(last(&h)), "and it says so");
    assert!(h.session.proposal().is_none());
    assert_eq!(h.session.drawing().revision(), revision);
    assert!(!h.session.drawing().can_undo());
    assert!(
        last(&h).starts_with("Proposal not applied, nothing changed: "),
        "{}",
        last(&h)
    );
}

/// A hatch in a sheet's view with no closed outline around its point is
/// skipped, not the end of the proposal (#358): the summary says which,
/// the rest is drawn, and Accept applies it as one undo. Only in a view:
/// the same hatch on its own still stops the proposal.
#[test]
fn a_hatch_in_a_view_with_no_outline_is_skipped_and_said() {
    let sheet = r#"{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]},
           {"op": "view", "id": "front", "placed": "principal", "operations": [
               {"op": "rectangle", "corner": [0, 0], "opposite": [60, 40]},
               {"op": "hatch", "pattern": "ANSI31", "inside": [30, 20]},
               {"op": "line", "points": [[100, 0], [150, 0], [150, 30]]},
               {"op": "hatch", "pattern": "ANSI31", "inside": [125, 10]}]}"#;
    let hatches = |entities: &[Entity]| {
        entities
            .iter()
            .filter(|e| matches!(e, Entity::Hatch(_)))
            .count()
    };
    let mut h = Harness::new();
    h.session.propose(document(sheet));
    let summary = h.session.proposal().unwrap().summary();
    assert_eq!(summary.error, None);
    assert!(
        summary.headline.ends_with("; 1 hatch skipped"),
        "{}",
        summary.headline
    );
    assert!(
        summary
            .operations
            .iter()
            .any(|o| o
                == "HATCH: skipped, a hatch in view front: no closed outline surrounds its point"),
        "{:?}",
        summary.operations
    );
    h.session.accept_proposal();
    assert_eq!(hatches(&h.entities()), 1);
    h.undo();
    assert_eq!(h.session.drawing().len(), 0);

    let mut h = Harness::new();
    h.session.propose(document(
        r#"{"op": "line", "points": [[100, 0], [150, 0], [150, 30]]},
           {"op": "hatch", "pattern": "ANSI31", "inside": [125, 10]}"#,
    ));
    let summary = h.session.proposal().unwrap().summary();
    assert!(
        summary
            .error
            .as_deref()
            .is_some_and(|e| e.contains("HATCH")),
        "{summary:?}"
    );
    assert!(!summary.headline.contains("skipped"));
}

#[test]
fn opening_another_drawing_drops_the_proposal() {
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "circle", "center": [0, 0], "radius": 5}"#,
    ));
    h.session.new_drawing();
    assert!(h.session.proposal().is_none());
}

/// #260: what a request may carry is the selection as the Properties panel
/// describes it, with the IDs an intent refers to, and the layers.
#[test]
fn the_ai_context_describes_the_selection_with_its_ids_and_the_layers() {
    let mut h = with_a_line();
    h.enter_all(&["LAYER", "N", "HOLES", ""]);
    h.enter_all(&["C", "30,30", "8"]);
    let context = h.session.ai_context();
    assert!(context.objects.is_empty(), "nothing is selected");
    assert_eq!(context.layers, ["0", "HOLES"]);
    h.enter("ALL");
    let context = h.session.ai_context();
    assert_eq!(context.objects.len(), 2);
    assert_eq!(context.objects[0].id, 1);
    assert_eq!(context.objects[0].kind, "line");
    assert!(
        context.objects[0]
            .geometry
            .starts_with("start 0.0000, 0.0000; end 100.0000, 0.0000"),
        "{}",
        context.objects[0].geometry
    );
    assert_eq!(context.objects[0].layer.as_deref(), Some("0"));
    assert_eq!(context.objects[1].kind, "circle");
    assert!(
        context.objects[1].geometry.contains("radius 8.0000"),
        "{}",
        context.objects[1].geometry
    );
    assert_eq!(context.left_out, 0);

    // A polyline's vertices, where an edit needs them, and its bulges.
    h.escape();
    h.escape();
    h.enter_all(&["PLINE", "0,50", "40,50", "A", "40,90", ""]);
    h.enter("SELECT");
    h.enter_all(&["L", ""]);
    let context = h.session.ai_context();
    assert_eq!(context.objects[0].kind, "polyline");
    assert!(
        context.objects[0].geometry.ends_with(
            "points (0.0000, 50.0000), (40.0000, 50.0000) bulge 1.0000, (40.0000, 90.0000)"
        ),
        "{}",
        context.objects[0].geometry
    );
}

/// The headline of `operations` proposed to `h`, and rejected.
fn headline(h: &mut Harness, operations: &str) -> String {
    h.session.propose(document(operations));
    let summary = h.session.proposal().unwrap().summary();
    assert_eq!(summary.error, None, "{operations}");
    h.session.reject_proposal();
    summary.headline
}

/// #618: a proposal that changes a layer, a style, or a constraint and no
/// object says so, and "Changes nothing" is said of one that does.
#[test]
fn the_headline_says_what_changes_besides_the_objects() {
    let mut h = with_a_line();
    for (operations, said) in [
        (
            r#"{"op": "layer", "name": "0", "color": 1}"#,
            "Changes 1 layer",
        ),
        (
            r#"{"op": "dim_scale", "scale": 50}"#,
            "Changes 1 dimension style",
        ),
        (r#"{"op": "layer", "name": "NEW"}"#, "Adds 1 layer"),
        (
            r#"{"op": "constrain", "relation": "horizontal", "first": {"id": 1}}"#,
            "Adds 1 constraint",
        ),
        (
            r#"{"op": "layer", "name": "NEW", "current": true}"#,
            "Adds 1 layer, changes the current layer",
        ),
        // The scale it has already: nothing at all.
        (r#"{"op": "dim_scale", "scale": 1}"#, "Changes nothing"),
        (
            r#"{"op": "layer", "name": "NEW", "linetype": "HIDDEN"},
               {"op": "layer", "name": "0", "color": 1},
               {"op": "circle", "center": [50, 50], "radius": 10},
               {"op": "dim_scale", "scale": 50}"#,
            "Adds 1 object, 1 layer, and 1 linetype, changes 1 layer and 1 dimension style",
        ),
    ] {
        assert_eq!(headline(&mut h, operations), said, "{operations}");
    }

    // What goes with an object is said with it.
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "constrain", "relation": "horizontal", "first": {"id": 1}}"#,
    ));
    h.session.accept_proposal();
    assert_eq!(h.session.drawing().constraints().len(), 1, "{:?}", h.log());
    assert_eq!(
        headline(&mut h, r#"{"op": "erase", "targets": [1]}"#),
        "Removes 1 object and 1 constraint"
    );
}

/// #618: a new scale resizes the dimensions there are, which are not
/// changed themselves: the headline says how many, those placed in a block
/// too, and not one that the proposal draws itself.
#[test]
fn the_headline_says_how_many_objects_a_style_redraws() {
    let mut h = with_a_line();
    let scale = r#"{"op": "dim_scale", "scale": 50}"#;
    h.enter_all(&["DIMLINEAR", "0,0", "100,0", "50,20"]);
    assert_eq!(
        headline(&mut h, scale),
        "Changes 1 dimension style; redraws 1 object"
    );
    h.enter_all(&["DIMLINEAR", "0,0", "100,0", "50,40"]);
    let with_one_more = format!(
        r#"{scale}, {{"op": "dim_linear", "from": [0, 0], "to": [100, 0], "at": [50, 60]}}"#
    );
    assert_eq!(
        headline(&mut h, scale),
        "Changes 1 dimension style; redraws 2 objects"
    );
    assert_eq!(
        headline(&mut h, &with_one_more),
        "Adds 1 object, changes 1 dimension style; redraws 2 objects"
    );
}

/// #618: a layout made is not nothing, though no object is on the canvas
/// shown.
#[test]
fn a_proposal_that_only_makes_a_layout_does_not_change_nothing() {
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10}"#,
    ));
    let mut proposal = h.session.proposal().unwrap().clone();
    proposal.added.clear();
    assert_eq!(proposal.summary().headline, "Changes nothing");
    proposal.layouts = vec!["H-03".to_owned()];
    assert_eq!(proposal.summary().headline, "Lays it out as H-03");
}

/// #618: an object of a space not shown, which the overlay does not draw,
/// is said to be there.
#[test]
fn the_objects_of_another_space_are_counted_apart() {
    let mut h = with_a_line();
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let before = h.session.drawing().clone();
    let sheet = before.layouts().find("Sheet").expect("a layout");
    let mut after = before.clone();
    let mut transaction = after.transaction();
    transaction.remove(cad_core::EntityId::from_raw(1)).unwrap();
    transaction.commit();
    let seen_from = |space| Difference::between(&before, &after, space, &BTreeSet::new()).tallies;
    assert_eq!(
        seen_from(sheet),
        [Tally {
            names: ["object in another space", "objects in another space"],
            added: 0,
            changed: 0,
            removed: 1,
        }]
    );
    // From the model it is an object shown, which the proposal counts.
    assert_eq!(seen_from(LayoutId::MODEL), []);
}

/// A composed sheet's layout is said, not drawn over the model (#358):
/// its viewport is on the layout's paper, which the canvas shown is not.
#[test]
fn a_sheets_layout_is_said_in_the_proposal_and_not_drawn_over_the_model() {
    let mut h = Harness::new();
    h.enter_all(&["UNITS", "mm"]);
    h.session.propose(document(
        r#"{"op": "title_block", "paper": "A2", "portrait": true, "scale": 50, "title": "SECTIONS", "number": "H-03", "at": [0, 0]},
           {"op": "view", "id": "aa", "placed": "principal", "operations": [
               {"op": "rectangle", "corner": [0, 0], "opposite": [7000, 6000]}]}"#,
    ));
    let proposal = h.session.proposal().unwrap();
    assert_eq!(proposal.layouts, vec!["H-03".to_owned()]);
    assert!(
        !proposal
            .added
            .iter()
            .any(|(_, e)| matches!(e, Entity::Viewport(_)))
    );
    let summary = proposal.summary();
    assert!(
        summary.headline.ends_with("; lays it out as H-03"),
        "{}",
        summary.headline
    );
    h.session.accept_proposal();
    assert!(h.session.drawing().layouts().find("H-03").is_some());
}

#[test]
fn a_proposal_the_drawing_has_moved_on_from_is_not_offered_or_run() {
    // #433: a circle and a move of line 1, then U takes the line back.
    let both = || {
        document(
            r#"{"op": "circle", "center": [50, 50], "radius": 10},
               {"op": "move", "targets": [1], "displacement": [0, 20]}"#,
        )
    };
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "100,0", ""]);
    h.session.propose(both());
    assert!(h.session.proposal().is_some());
    h.undo();
    assert!(h.session.proposal().is_none(), "not offered");
    assert_eq!(proposal_items(&h), (0, 0), "not drawn");
    let revision = h.session.drawing().revision();
    let accepted = h.session.accept_proposal();
    assert_eq!(accepted.refused.as_ref(), h.log().last(), "and it says so");
    assert_eq!(h.session.drawing().revision(), revision, "nothing run");
    assert_eq!(h.session.drawing().len(), 0);
    assert_eq!(
        h.log().last().unwrap(),
        "The drawing or the space has changed since the proposal: ask again."
    );

    // Any edit does the same: a line drawn while it waits.
    let mut h = with_a_line();
    h.session.propose(both());
    h.enter_all(&["L", "0,50", "10,50", ""]);
    assert!(h.session.proposal().is_none());
    assert_eq!(proposal_items(&h), (0, 0));
    h.session.accept_proposal();
    assert_eq!(h.session.drawing().len(), 2, "no circle");
}

#[test]
fn a_stop_the_proposal_did_not_show_commits_nothing() {
    // #433: run again, an operation fails that the preview ran: what ran
    // before it is taken back, and the drawing is as it was.
    let mut h = with_a_line();
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10},
           {"op": "move", "targets": [1], "displacement": [0, 20]}"#,
    ));
    let mut stored = h.session.proposal().cloned().expect("a proposal");
    assert!(stored.outcome.is_ok());
    // The same proposal, its intent now naming an object that is not there.
    stored.intent = document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10},
           {"op": "move", "targets": [99], "displacement": [0, 20]}"#,
    );
    h.session.set_proposal(Some(stored));
    let revision = h.session.drawing().revision();
    let accepted = h.session.accept_proposal();
    assert_eq!(accepted.refused.as_ref(), h.log().last(), "and it says so");
    assert_eq!(h.session.drawing().len(), 1, "no circle left behind");
    assert!(
        h.log()
            .last()
            .unwrap()
            .starts_with("Proposal not applied, nothing changed:"),
        "{:?}",
        h.log()
    );
    assert!(!h.session.drawing().can_redo());
    assert!(!h.session.drawing().can_undo(), "no step of nothing");
    assert_ne!(h.session.drawing().revision(), revision);
}

#[test]
fn a_proposal_is_for_the_space_it_was_computed_in() {
    // #433: a circle proposed in the model is not drawn over a sheet, nor
    // made on its paper, when the session moves to a layout before Accept.
    use cad_document::{Drawing, Layout, LayoutId};
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
    tx.commit();
    let mut h = Harness::with_drawing(drawing);
    h.session.propose(document(
        r#"{"op": "circle", "center": [50, 50], "radius": 10}"#,
    ));
    assert!(h.session.proposal().is_some());
    h.session.set_space(sheet);
    assert!(h.session.proposal().is_none(), "not offered on the sheet");
    assert_eq!(proposal_items(&h), (0, 0), "not drawn over it");
    h.session.accept_proposal();
    assert_eq!(h.session.drawing().len(), 0, "made nowhere");
    // Back in the model, it is still another session's moment: not offered.
    h.session.set_space(LayoutId::MODEL);
    assert!(h.session.proposal().is_none());
}

#[test]
fn accept_runs_with_the_selection_and_view_the_proposal_was_shown_with() {
    // #433: "the selection" is what was selected when it was proposed —
    // line 1 — though the user selected line 2 and zoomed out since.
    let mut h = Harness::with_entities([
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 0.0),
            Point2::new(100.0, 0.0),
        )),
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 50.0),
            Point2::new(100.0, 50.0),
        )),
    ]);
    h.click_world(Point2::new(50.0, 0.0));
    h.session.propose(document(
        r#"{"op": "move", "targets": "selection", "displacement": [0, 20]}"#,
    ));
    let shown = h.session.proposal().cloned().expect("a proposal");
    assert_eq!(shown.changed.len(), 1);
    assert_eq!(shown.changed[0].0, cad_core::EntityId::from_raw(1));
    h.escape();
    h.click_world(Point2::new(50.0, 50.0));
    h.enter_all(&["ZOOM", "S", "0.01"]);
    let view = h.session.view().clone();
    assert!(
        h.session.proposal().is_some(),
        "selecting and zooming change no drawing"
    );
    h.session.accept_proposal();
    let line = |n: u64| match h.session.drawing().entity(cad_core::EntityId::from_raw(n)) {
        Some(Entity::Line(line)) => *line,
        other => panic!("{other:?}"),
    };
    assert_eq!(line(1).start, Point2::new(0.0, 20.0), "line 1, as shown");
    assert_eq!(line(2).start, Point2::new(0.0, 50.0), "line 2 left alone");
    assert_eq!(h.session.view(), &view, "the user's view given back");
}

/// #529: a proposal with an underlay shows the request's picture before the
/// drawing holds it; Accept commits the picture, its image, and what was
/// drawn as one undo, and Reject leaves nothing of any.
#[test]
fn a_proposal_with_an_underlay_shows_its_picture_and_accepts_as_one_undo() {
    let picture = cad_document::ImageDef::from_file(
        "sketch.png",
        include_bytes!("../../../../test-data/images/quarters.png").to_vec(),
    )
    .unwrap();
    let intent = || {
        document(
            r#"{"op": "rectangle", "corner": [0, 0], "opposite": [160, 120]},
               {"op": "underlay", "marks": [{"pixel": [0, 12], "point": [0, 0]}, {"pixel": [16, 0], "point": [160, 120]}]}"#,
        )
    };
    let mut h = Harness::new();
    assert_eq!(h.session.pictures().count(), 0);
    h.session.propose_with(intent(), Some(picture.clone()));
    let shown = h
        .session
        .overlay()
        .into_iter()
        .find_map(|item| match item {
            OverlayItem::ProposalAdded(Entity::Image(image)) => Some(image),
            _ => None,
        })
        .expect("the picture in the overlay");
    // The picture it shows is there to draw, though the drawing has none.
    assert!(h.session.drawing().image_defs().is_empty());
    let pictures: Vec<_> = h
        .session
        .pictures()
        .map(|(id, def)| (id, def.digest))
        .collect();
    assert_eq!(pictures, [(shown.def, picture.digest)]);
    let summary = h.session.proposal().unwrap().summary();
    assert_eq!(summary.headline, "Adds 2 objects");
    assert!(summary.underlay);
    assert_eq!(summary.error, None);

    // Rejected: nothing of it stays.
    h.session.reject_proposal();
    assert_eq!(h.session.pictures().count(), 0);
    assert!(h.session.drawing().is_empty());
    assert!(!h.session.drawing().can_undo());

    // Accepted: laid as shown, one undo.
    h.session.propose_with(intent(), Some(picture));
    h.session.accept_proposal();
    assert_eq!(h.log().last().unwrap(), "Proposal accepted.");
    assert_eq!(h.session.take_host_request(), None);
    assert!(h.entities().contains(&Entity::Image(shown)));
    assert_eq!(h.session.drawing().image_defs().len(), 1);
    assert_eq!(h.session.pictures().count(), 1);
    h.undo();
    assert!(h.session.drawing().is_empty());
    assert!(h.session.drawing().image_defs().is_empty());
    assert!(!h.session.drawing().can_undo());

    // Without the picture it is stopped, and says so.
    h.session.propose(intent());
    let error = h.session.proposal().unwrap().summary().error.unwrap();
    assert!(error.contains("came with no picture"), "{error}");
}
