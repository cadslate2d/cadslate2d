//! The spaces of the drawing in the session (#193): LAYOUT, MODEL,
//! PSPACE, MSPACE; a view per space; what a command makes is in the
//! space the session is on; the model worked through a viewport.

use cad_core::{LengthUnit, Point2};
use cad_document::{Drawing, Entity, Layout, LayoutId, ViewportEntity};

use crate::testing::Harness;
use crate::{Dirty, OverlayItem};

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn last(h: &Harness) -> String {
    h.log().last().cloned().unwrap_or_default()
}

fn viewport(h: &Harness, space: LayoutId) -> ViewportEntity {
    h.session
        .drawing()
        .shown_in(space)
        .find_map(|(_, entity)| match entity {
            Entity::Viewport(viewport) => Some(*viewport),
            _ => None,
        })
        .expect("a viewport")
}

#[test]
fn layout_new_makes_a_layout_and_goes_to_it_and_what_is_drawn_there_is_its() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "100,0", ""]);
    h.enter("LAYOUT");
    assert_eq!(
        h.prompt(),
        "Enter layout option or [?/New/Rename/Delete/Set] <Set>:"
    );
    h.enter("N");
    assert_eq!(h.prompt(), "Enter name for the new layout:");
    let dirty = h.enter("Sheet one");
    assert!(dirty.contains(Dirty::SCENE | Dirty::VIEW | Dirty::UI));
    assert_eq!(last(&h), "Layout \"Sheet one\" made.");
    let sheet = h.session.space();
    assert_ne!(sheet, LayoutId::MODEL);
    let state = h.session.ui_state();
    assert_eq!(state.space, "Sheet one");
    assert!(state.paper);
    assert_eq!(state.layouts, vec!["Sheet one"]);
    // A line drawn here is the layout's, not the model's.
    h.enter_all(&["L", "10,10", "50,10", ""]);
    assert_eq!(h.session.drawing().shown_in(sheet).count(), 1);
    assert_eq!(
        h.session.drawing().shown().count(),
        1,
        "the model's line alone"
    );
    // The layout's view is its sheet: A3 landscape, 420 by 297.
    let view = h.session.view();
    assert!((view.center().x - 210.0).abs() < 1e-9 && (view.center().y - 148.5).abs() < 1e-9);
    h.enter_all(&["LAYOUT", "?"]);
    assert_eq!(last(&h), "Layouts: Model, Sheet one (current).");
}

#[test]
fn each_space_keeps_its_view_and_model_goes_back() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "100,0", ""]);
    h.enter_all(&["ZOOM", "C", "50,0", "20"]);
    let model_view = h.session.view().clone();
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    assert_ne!(h.session.view().center(), model_view.center());
    h.enter_all(&["ZOOM", "C", "100,100", "50"]);
    let sheet_view = h.session.view().clone();
    let dirty = h.enter("MODEL");
    assert!(dirty.contains(Dirty::VIEW));
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert_eq!(h.session.view().center(), model_view.center());
    assert_eq!(h.session.view().scale(), model_view.scale());
    assert!(!h.session.ui_state().paper);
    h.enter_all(&["LAYOUT", "S", "sheet"]);
    assert_eq!(h.session.view().center(), sheet_view.center());
    assert_eq!(h.session.ui_state().space, "Sheet");
    h.enter_all(&["LAYOUT", "S", "sheet"]);
    assert_eq!(last(&h), "Already on Sheet.");
    h.enter_all(&["LAYOUT", "S", "nowhere"]);
    assert_eq!(last(&h), "No layout named \"nowhere\".");
    h.escape();
    // ZOOM Extents on a layout is the sheet.
    h.enter_all(&["ZOOM", "E"]);
    assert!((h.session.view().center().x - 210.0).abs() < 1e-9);
}

#[test]
fn layout_rename_and_delete_and_the_model_refuses_both() {
    let mut h = Harness::new();
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["L", "10,10", "50,10", ""]);
    h.enter_all(&["LAYOUT", "R", "", "Details"]);
    assert_eq!(last(&h), "Layout renamed to \"Details\".");
    assert_eq!(h.session.ui_state().space, "Details");
    h.enter_all(&["LAYOUT", "R", "Model"]);
    assert_eq!(last(&h), "The model keeps its name.");
    h.escape();
    h.enter_all(&["LAYOUT", "D", "Model"]);
    assert_eq!(last(&h), "The model cannot be deleted.");
    h.escape();
    h.enter_all(&["LAYOUT", "D", ""]);
    assert_eq!(
        last(&h),
        "Layout \"Details\" deleted with the 1 object on it."
    );
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(!h.session.drawing().layouts().contains(sheet));
    assert_eq!(h.session.ui_state().layouts, Vec::<String>::new());
    // One undo brings the layout and its line back.
    h.undo();
    assert!(h.session.drawing().layouts().contains(sheet));
    assert_eq!(h.session.drawing().entities_in(sheet).count(), 1);
}

#[test]
fn mspace_works_the_model_through_a_viewport_and_pspace_hands_the_view_back() {
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    let window = viewport(&h, sheet);
    assert!((window.scale - 0.2).abs() < 1e-12);
    let paper_view = h.session.view().clone();
    h.enter("MSPACE");
    assert_eq!(
        h.session.space(),
        LayoutId::MODEL,
        "the model, through the viewport"
    );
    let state = h.session.ui_state();
    assert!(state.through && !state.paper);
    assert_eq!(state.space, "Sheet", "the layout the viewport is on");
    // The viewport's frame on screen shows the same model points.
    let frame_centre = paper_view.world_to_screen(window.center);
    let seen = h.session.view().screen_to_world(frame_centre);
    assert!(seen.distance_to(window.view_center) < 1e-6, "{seen:?}");
    assert!((h.session.view().scale() - paper_view.scale() * window.scale).abs() < 1e-9);
    // The frame is outlined in the model's coordinates.
    h.move_to(400.0, 300.0);
    let corners = h
        .session
        .overlay()
        .into_iter()
        .find_map(|item| match item {
            OverlayItem::ViewportFrame { corners } => Some(corners),
            _ => None,
        })
        .expect("the viewport's frame");
    assert!(corners[0].distance_to(window.model_point(window.corners()[0])) < 1e-9);
    // A line drawn here is the model's, at the viewport's scale: typed
    // coordinates are model coordinates.
    h.enter_all(&["L", "0,600", "100,600", ""]);
    assert_eq!(h.session.drawing().shown().count(), 2);
    assert_eq!(
        h.session.drawing().shown_in(sheet).count(),
        1,
        "the viewport alone"
    );
    // Zoomed in the model, PSPACE gives the viewport the view: its scale
    // is the model's pixels per unit over the paper's, and its centre
    // the model point its frame's centre showed.
    h.enter_all(&["ZOOM", "C", "500,250", "250"]);
    let model_view = h.session.view().clone();
    let expected_scale = model_view.scale() / paper_view.scale();
    let expected_center = model_view.screen_to_world(paper_view.world_to_screen(window.center));
    let dirty = h.enter("PSPACE");
    assert!(dirty.contains(Dirty::VIEW));
    assert_eq!(h.session.space(), sheet);
    assert_eq!(h.session.view().center(), paper_view.center());
    let updated = viewport(&h, sheet);
    assert!(
        (updated.scale - expected_scale).abs() < 1e-9 && updated.scale > window.scale,
        "closer in: {}",
        updated.scale
    );
    assert!(updated.view_center.distance_to(expected_center) < 1e-6);
    assert_eq!(last(&h), "The viewport shows the model as you left it.");
    assert!(!h.session.ui_state().through);
    // Undone as one step, and PSPACE without MSPACE says so.
    h.undo();
    assert!((viewport(&h, sheet).scale - 0.2).abs() < 1e-12);
    h.enter("PSPACE");
    assert_eq!(last(&h), "Not in a viewport: PSPACE needs MSPACE first.");
}

#[test]
fn mspace_needs_a_layout_with_a_viewport_and_picks_among_several() {
    let mut h = Harness::new();
    h.enter("MSPACE");
    assert_eq!(
        last(&h),
        "MSPACE works through a viewport of a layout: go to a layout first."
    );
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    h.enter("MS");
    assert_eq!(last(&h), "This layout has no viewport: MVIEW makes one.");
    h.enter_all(&["MVIEW", "10,10", "110,60"]);
    h.enter_all(&["MVIEW", "200,10", "300,60"]);
    h.enter("MSPACE");
    assert_eq!(h.prompt(), "Select viewport:");
    h.click_world(p(250.0, 60.0));
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(h.session.viewport_through().is_some());
    // MODEL from the model through a viewport: the viewport takes the
    // view, and the session stays in the model with it.
    h.enter_all(&["ZOOM", "C", "500,250", "100"]);
    h.enter("MODEL");
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(h.session.viewport_through().is_none());
    assert_eq!(last(&h), "The viewport shows the model as you left it.");
}

/// #373: deleting the layout the model is worked through leaves the
/// session in the model, not in a layout that is gone; PSPACE has nothing
/// to go back to, and what is drawn next is drawn in the model.
#[test]
fn deleting_the_layout_worked_through_leaves_the_session_in_the_model() {
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    h.enter("MSPACE");
    assert!(h.session.viewport_through().is_some());
    h.enter_all(&["LAYOUT", "D", "Sheet"]);
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(h.session.viewport_through().is_none());
    assert!(!h.session.ui_state().through);
    assert!(!h.session.ui_state().paper);
    h.enter("PSPACE");
    assert_eq!(last(&h), "Not in a viewport: PSPACE needs MSPACE first.");
    assert_eq!(h.session.space(), LayoutId::MODEL);
    h.enter_all(&["L", "0,0", "100,0", ""]);
    let line = *h.ids().last().unwrap();
    assert_eq!(h.session.drawing().space_of(line), Some(LayoutId::MODEL));
}

/// #373: U that takes away the layout the session is on, or the viewport
/// it works the model through, leaves the session where the drawing still
/// is: the model, or the viewport's paper.
#[test]
fn undo_that_takes_away_the_space_leaves_for_one_that_is_there() {
    let mut h = Harness::new();
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    assert_ne!(sheet, LayoutId::MODEL);
    h.undo();
    assert!(!h.session.drawing().layouts().contains(sheet));
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert_eq!(last(&h), "The layout is gone: in the model.");
    h.enter_all(&["L", "0,0", "100,0", ""]);
    assert_eq!(h.session.drawing().len(), 1);

    // The viewport worked through, undone: back on its paper.
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    h.enter("MSPACE");
    h.undo();
    assert!(h.session.viewport_through().is_none());
    assert_eq!(h.session.space(), sheet);
    assert_eq!(
        last(&h),
        "The viewport worked through is gone: back on the paper."
    );
    h.enter_all(&["L", "0,0", "100,0", ""]);
    let line = *h.ids().last().unwrap();
    assert_eq!(h.session.drawing().space_of(line), Some(sheet));
}

/// #373: REDO that deletes a layout again while the session is on it, or
/// works the model through one of its viewports, leaves for the model.
#[test]
fn redo_that_takes_away_the_space_leaves_for_the_model() {
    let mut h = Harness::new();
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["LAYOUT", "D", "Sheet"]);
    assert_eq!(h.session.space(), LayoutId::MODEL);
    h.undo();
    assert!(h.session.drawing().layouts().contains(sheet));
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    assert_eq!(h.session.space(), sheet);
    h.redo();
    assert!(!h.session.drawing().layouts().contains(sheet), "redone");
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert_eq!(last(&h), "The layout is gone: in the model.");

    // And while the session works the model through one of its viewports.
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    h.enter_all(&["LAYOUT", "D", "Sheet"]);
    h.undo();
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    h.enter("MSPACE");
    assert!(h.session.viewport_through().is_some());
    h.redo();
    assert!(!h.session.drawing().layouts().contains(sheet), "redone");
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(h.session.viewport_through().is_none());
    assert_eq!(last(&h), "The layout worked through is gone: in the model.");
}

/// #374: the canvas resized while the model is worked through a viewport
/// leaves the viewport showing what it showed — nothing committed — and
/// PSPACE comes back to the paper at the canvas's size.
#[test]
fn a_resize_in_mspace_leaves_the_viewport_and_the_paper_at_the_canvas_size() {
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    let before = viewport(&h, sheet);
    h.enter("MSPACE");
    let revision = h.session.drawing().revision();
    h.session.resize(1200.0, 900.0);
    h.enter("PSPACE");
    assert_eq!(h.session.space(), sheet);
    let after = viewport(&h, sheet);
    assert!(
        (after.view_center - before.view_center).length() < 1e-9,
        "{:?} moved to {:?}",
        before.view_center,
        after.view_center
    );
    assert!((after.scale - before.scale).abs() < 1e-12);
    assert_eq!(
        h.session.drawing().revision(),
        revision,
        "nothing to commit"
    );
    assert_eq!(
        (h.session.view().width(), h.session.view().height()),
        (1200.0, 900.0)
    );
}

/// #375: MSPACE and back with no pan or zoom between is no edit: the
/// viewport is as it was, nothing is committed, nothing to undo, nothing
/// unsaved.
#[test]
fn mspace_then_pspace_with_no_change_commits_nothing() {
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    let before = viewport(&h, sheet);
    let revision = h.session.drawing().revision();
    // Saved: MSPACE and back must not make it unsaved.
    h.mark_exported(None, crate::FileFormat::Dxf);
    assert!(!h.session.ui_state().unsaved_changes);
    let log_length = h.log().len();
    h.enter("MSPACE");
    h.enter("PSPACE");
    assert_eq!(h.session.drawing().revision(), revision);
    assert_eq!(viewport(&h, sheet), before);
    assert!(!h.session.ui_state().unsaved_changes);
    assert!(
        !h.log()[log_length..]
            .iter()
            .any(|line| line == "The viewport shows the model as you left it."),
        "{:?}",
        &h.log()[log_length..]
    );
    // U takes back the viewport itself, not a view edit.
    h.undo();
    assert!(
        !h.session
            .drawing()
            .shown_in(sheet)
            .any(|(_, e)| matches!(e, Entity::Viewport(_)))
    );
}

/// #376: LAYOUT Set or MODEL from the model worked through a viewport
/// leaves each space's view as it was left: the paper's as it was before
/// MSPACE, the model's own — not the viewport's.
#[test]
fn leaving_a_viewport_for_another_space_keeps_each_spaces_view() {
    let view_of = |h: &Harness| (h.session.view().center(), h.session.view().scale());
    let mut h = Harness::new();
    h.enter_all(&["REC", "0,0", "1000,500"]);
    let model = view_of(&h);
    h.enter_all(&["LAYOUT", "N", "Sheet"]);
    let sheet = h.session.space();
    h.enter_all(&["MVIEW", "10,10", "210,110"]);
    h.enter_all(&["ZOOM", "C", "110,60", "50"]);
    let paper = view_of(&h);
    h.enter("MSPACE");
    assert_ne!(view_of(&h), paper, "the viewport's view");

    // The same layout: back on its paper as it was.
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    assert_eq!(h.session.space(), sheet);
    assert!(h.session.viewport_through().is_none());
    assert_eq!(view_of(&h), paper);
    h.enter("MODEL");
    assert_eq!(
        view_of(&h),
        model,
        "the model's own view, not the viewport's"
    );

    // MODEL straight from MSPACE stays in the model, the viewport having
    // taken the view; the paper keeps its own.
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    h.enter("MSPACE");
    let through = view_of(&h);
    h.enter("MODEL");
    assert_eq!(h.session.space(), LayoutId::MODEL);
    assert!(h.session.viewport_through().is_none());
    assert_eq!(view_of(&h), through);
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    assert_eq!(view_of(&h), paper);

    // Another layout from MSPACE: Sheet keeps its paper's view, the model
    // its own, and the other layout opens at its sheet.
    h.enter_all(&["LAYOUT", "N", "Sheet2"]);
    let sheet2 = h.session.space();
    let fresh = view_of(&h);
    h.enter("MODEL");
    h.enter_all(&["ZOOM", "C", "0,0", "300"]);
    let model_now = view_of(&h);
    assert_ne!(
        model_now, through,
        "a view of the model's own, not the viewport's"
    );
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    h.enter("MSPACE");
    h.enter_all(&["LAYOUT", "S", "Sheet2"]);
    assert_eq!(h.session.space(), sheet2);
    assert!(h.session.viewport_through().is_none());
    assert_eq!(view_of(&h), fresh);
    h.enter_all(&["LAYOUT", "S", "Sheet"]);
    assert_eq!(view_of(&h), paper);
    h.enter("MODEL");
    assert_eq!(view_of(&h), model_now);
}

/// A drawing in `unit` with a sheet whose plot settings are in inches, a
/// letter's: the session on it.
fn on_an_inch_sheet(unit: Option<LengthUnit>) -> Harness {
    let mut drawing = Drawing::new().with_unit(unit);
    let groups = [
        (40, "0"),
        (41, "0"),
        (42, "0"),
        (43, "0"),
        (44, "215.9"),
        (45, "279.4"),
        (72, "0"),
    ];
    let mut tx = drawing.transaction();
    let sheet = tx
        .add_layout(Layout {
            kept: groups
                .map(|(code, value)| (code, value.to_owned()))
                .to_vec(),
            ..Layout::named("Letter")
        })
        .unwrap();
    tx.commit();
    let mut h = Harness::with_drawing(drawing);
    h.enter_all(&["L", "0,0", "1000,500", ""]);
    h.session.set_space(sheet);
    h
}

/// #630: a paper in inches has units of its own, whatever the model is in.
#[test]
fn a_length_typed_on_a_sheet_is_in_the_papers_unit() {
    let ends = |h: &Harness| {
        let space = h.session.space();
        let drawing = h.session.drawing();
        let lines = drawing
            .shown_in(space)
            .filter_map(|(_, entity)| match entity {
                Entity::Line(line) => Some(line.end),
                _ => None,
            });
        lines.last().expect("a line")
    };
    for unit in [
        Some(LengthUnit::Millimetres),
        Some(LengthUnit::Metres),
        Some(LengthUnit::Inches),
        None,
    ] {
        let mut h = on_an_inch_sheet(unit);
        h.enter_all(&["L", "0,0", "1in,50.8mm", ""]);
        let end = ends(&h);
        assert!(
            end.distance_to(Point2::new(1.0, 2.0)) < 1e-12,
            "{unit:?}: {end:?}"
        );
        h.enter_all(&["DIST", "0,0", "3,0"]);
        assert!(
            h.log().last().unwrap().contains("= 3.0000 in"),
            "{:?}",
            h.log()
        );

        // Through a viewport the model is worked in, and in its own unit.
        h.enter_all(&["MVIEW", "1,1", "5,5", "MSPACE"]);
        assert_eq!(h.session.space(), LayoutId::MODEL);
        if let Some(unit) = unit {
            h.enter_all(&["L", "0,0", "1in,0", ""]);
            let inch = LengthUnit::Inches.convert(1.0, unit);
            assert!(
                (ends(&h).x - inch).abs() < 1e-12,
                "{unit:?}: {:?}",
                ends(&h)
            );
        }
        h.enter_all(&["PSPACE", "L", "0,0", "2in,0", ""]);
        assert!((ends(&h).x - 2.0).abs() < 1e-12, "{unit:?}");
    }

    // A sheet in millimetres, of a model in inches.
    let mut h = Harness::with_drawing(Drawing::new().with_unit(Some(LengthUnit::Inches)));
    h.enter_all(&["LAYOUT", "N", "Sheet1", "L", "0,0", "1in,0", ""]);
    assert!((ends(&h).x - 25.4).abs() < 1e-12);
}

/// What a command knows in millimetres or metres of its own — a sheet's
/// border, a stair's width — is drawn in the paper's unit too.
#[test]
fn a_title_block_on_a_sheet_in_inches_is_its_size_in_inches() {
    let mut h = on_an_inch_sheet(Some(LengthUnit::Millimetres));
    h.enter_all(&["TITLEBLOCK", "A4", "P", "BRACKET", "", "", "", "", "T", ""]);
    let space = h.session.space();
    let drawing = h.session.drawing();
    let extents = drawing.extents_in(space).unwrap();
    let size = extents.max() - extents.min();
    assert!((size.x - 210.0 / 25.4).abs() < 1e-9 && (size.y - 297.0 / 25.4).abs() < 1e-9);
    let (_, group) = drawing.groups().iter().next().unwrap();
    let frame = crate::titleblock::SheetFrame::read(&group.description).unwrap();
    assert!((frame.scale() - 1.0).abs() < 1e-12);
}

/// #600: a title block by intent is put where it is asked for on a layout,
/// the paper's corner. In the model it goes beside what is drawn there;
/// a layout holds none of that, and has no room beside its paper.
#[test]
fn a_title_block_by_intent_on_a_layout_is_at_the_papers_corner() {
    let sheet = cad_intent::parse(&format!(
        r#"{{"version": {}, "operations": [
            {{"op": "title_block", "paper": "A3", "title": "X", "at": [0, 0]}},
            {{"op": "view", "id": "front", "placed": "principal", "operations": [
                {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}}]}}]}}"#,
        cad_intent::VERSION
    ))
    .unwrap();
    let run = |h: &mut Harness| {
        let ran = h.session.run_intent(&sheet);
        let ran = ran.unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
        let moved = ran[0].log.iter().any(|line| line.contains("clear of it"));
        let drawing = h.session.drawing();
        let border = crate::compose::sheet_of(drawing).unwrap().frame.border;
        (border, moved)
    };
    let mut alone = Harness::new();
    let (at_the_corner, moved) = run(&mut alone);
    assert!(!moved);

    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "1000,500", ""]);
    h.enter_all(&["LAYOUT", "New", "P1", "LAYOUT", "Set", "P1"]);
    let space = h.session.space();
    assert_ne!(space, LayoutId::MODEL);
    assert_eq!(run(&mut h), (at_the_corner, false));
    // All of it on the paper, the view too.
    let extents = h.session.drawing().extents_in(space).unwrap();
    assert!(
        extents.min().distance_to(p(0.0, 0.0)) < 1e-9 && extents.max().x < 421.0,
        "{extents:?}"
    );

    // Something on the layout already does not send it off the paper.
    let mut h = Harness::new();
    h.enter_all(&["LAYOUT", "New", "P1", "LAYOUT", "Set", "P1"]);
    h.enter_all(&["L", "10,10", "50,10", ""]);
    assert_eq!(run(&mut h), (at_the_corner, false));

    // In the model, it is still drawn clear of the line.
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "1000,500", ""]);
    let (border, moved) = run(&mut h);
    assert!(moved && border.min().x > 1000.0, "{border:?}");
}

/// A part that says its units (#594) is drawn in the paper's.
#[test]
fn a_part_in_millimetres_on_a_sheet_in_inches_is_its_size_in_inches() {
    let mut h = on_an_inch_sheet(Some(LengthUnit::Millimetres));
    let part =
        r#"{"units": "mm", "profile": [[0,0],[50.8,0],[50.8,25.4],[0,25.4]], "depth": 25.4}"#;
    h.enter_all(&["PARTVIEWS", "", part, "T", "N", "0,0"]);
    assert_eq!(h.prompt(), "Command:", "{:?}", h.log());
    let drawing = h.session.drawing();
    let extents = drawing.extents_in(h.session.space()).expect("the views");
    let front = drawing
        .shown_in(h.session.space())
        .filter(|(_, entity)| !matches!(entity, Entity::Text(_)))
        .map(|(_, entity)| entity.bounds(drawing.tables()))
        .find(|bounds| (bounds.max().x - bounds.min().x - 2.0).abs() < 1e-9);
    assert!(front.is_some(), "no edge 2 in long in {extents:?}");
}

/// An intent's part is drawn on a sheet at the size of its rectangle: both
/// in the document's unit, on a paper whose unit is not the model's.
#[test]
fn a_parts_views_by_intent_on_a_sheet_in_inches_are_the_rectangles_size() {
    let on_the_sheet = |operation: &str| {
        let mut h = on_an_inch_sheet(Some(LengthUnit::Millimetres));
        let intent = cad_intent::parse(&format!(
            r#"{{"version": {}, "units": "mm", "operations": [{operation}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        h.session.run_intent(&intent).unwrap();
        h
    };
    let rectangle =
        on_the_sheet(r#"{"op": "rectangle", "corner": [0, 0], "opposite": [25.4, 12.7]}"#);
    let views = on_the_sheet(
        r#"{"op": "part_views", "at": [0, 0], "part":
            {"profile": [[0, 0], [25.4, 0], [25.4, 12.7], [0, 12.7]], "depth": 50.8}}"#,
    );
    let sheet = rectangle.session.space();
    let extents = rectangle.session.drawing().extents_in(sheet).unwrap();
    assert!(
        (extents.max() - p(1.0, 0.5)).length() < 1e-12,
        "{extents:?}"
    );
    // The front view stands at `at`, its edges those of the rectangle.
    let drawing = views.session.drawing();
    let front: Vec<_> = drawing
        .shown_in(sheet)
        .filter(|(_, entity)| !matches!(entity, Entity::Text(_)))
        .map(|(_, entity)| entity.bounds(drawing.tables()))
        .filter(|edge| {
            let slack = extents.expanded(1e-9);
            slack.contains_point(edge.min()) && slack.contains_point(edge.max())
        })
        .collect();
    let covered = front.iter().copied().reduce(|a, b| a.union(&b));
    let covered = covered.expect("the front view's edges");
    assert!(
        (covered.max() - extents.max()).length() < 1e-9
            && (covered.min() - extents.min()).length() < 1e-9,
        "{covered:?} is not {extents:?}"
    );
}
