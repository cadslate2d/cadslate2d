//! HATCH through the session (#167, ADR-0021): a region found from a
//! point, or from selected objects; its refusals; the preview; what the
//! modify commands do with a hatch. The fill itself is tested in
//! `cad-document` and `cad-geometry`.

use std::f64::consts::PI;

use cad_core::Point2;
use cad_document::{
    ArcEntity, CircleEntity, Entity, GripKind, HatchEntity, HatchStyle, LineEntity, PolylineEntity,
};

use crate::OverlayItem;
use crate::testing::Harness;

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn last(h: &Harness) -> String {
    h.log().last().cloned().unwrap_or_default()
}

fn hatches(h: &Harness) -> Vec<HatchEntity> {
    h.entities()
        .into_iter()
        .filter_map(|entity| match entity {
            Entity::Hatch(hatch) => Some(hatch),
            _ => None,
        })
        .collect()
}

fn previewed(h: &Harness) -> Option<HatchEntity> {
    h.session.overlay().into_iter().find_map(|item| match item {
        OverlayItem::PreviewEntity(Entity::Hatch(hatch)) => Some(hatch),
        _ => None,
    })
}

/// A 200 by 100 rectangle about the origin with a circle of radius 20 in it.
fn plate() -> Vec<Entity> {
    vec![
        PolylineEntity::new(
            vec![
                p(-100.0, -50.0),
                p(100.0, -50.0),
                p(100.0, 50.0),
                p(-100.0, 50.0),
            ],
            true,
        )
        .into(),
        CircleEntity::new(p(0.0, 0.0), 20.0).into(),
    ]
}

#[test]
fn debug_loops() {
    let entities = plate();
    let refs: Vec<&Entity> = entities.iter().collect();
    let loops = crate::commands::hatch::loops_of(&refs);
    println!("loops: {}", loops.len());
    for path in &loops {
        let ring = cad_geometry::flatten_path(path, std::f64::consts::TAU / 64.0);
        println!(
            "ring {} points, first {:?}, area {}, contains(-80,0) {}, contains(-20,0) {}",
            ring.len(),
            ring.first(),
            cad_geometry::signed_area(&ring),
            cad_geometry::ring_contains(&ring, p(-80.0, 0.0)),
            cad_geometry::ring_contains(&ring, p(-20.0, 0.0))
        );
    }
}

/// Parcels side by side inside the site that holds them, as an urban
/// sheet drew them (#358): a parcel's hatch is that parcel alone. The site
/// and the parcel beside only share its corners and sides; they are not
/// islands of it. A plot inside the parcel, touching its side, is left
/// out of it.
#[test]
fn a_loop_that_only_shares_a_side_or_a_corner_is_not_an_island() {
    let rectangle = |x0: f64, y0: f64, x1: f64, y1: f64| -> Entity {
        PolylineEntity::new(vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)], true).into()
    };
    let mut h = Harness::with_entities([
        rectangle(0.0, 0.0, 400.0, 300.0),
        rectangle(0.0, 0.0, 38.0, 140.0),
        rectangle(38.0, 0.0, 76.0, 140.0),
        rectangle(0.0, 100.0, 10.0, 120.0),
    ]);
    h.enter_all(&["HATCH", "20,50"]);
    let all = hatches(&h);
    let [hatch] = all.as_slice() else {
        panic!("one hatch: {:?}", h.log());
    };
    // The parcel less the plot inside it — as a hole, or cut from its
    // outline where the plot touches its side: the same region.
    assert!(hatch.contains(p(20.0, 50.0)) && !hatch.contains(p(5.0, 110.0)));
    assert!(
        (hatch.area() - (38.0 * 140.0 - 200.0)).abs() < 1e-6,
        "{}",
        hatch.area()
    );
}

/// A block's outline divided into parcels by lines from its top to its
/// foot, as an urban sheet drew it (#358): each parcel's hatch is that
/// parcel, found among where the lines cross, not the whole block.
#[test]
fn a_hatch_in_a_parcel_divided_by_lines_fills_that_parcel() {
    let mut entities: Vec<Entity> = vec![
        PolylineEntity::new(
            vec![p(0.0, 0.0), p(190.0, 0.0), p(190.0, 140.0), p(0.0, 140.0)],
            true,
        )
        .into(),
    ];
    for x in [38.0, 76.0, 114.0, 152.0] {
        entities.push(LineEntity::new(p(x, 0.0), p(x, 140.0)).into());
    }
    let mut h = Harness::with_entities(entities);
    // A dimension across the parcels does not cut them; nor does the hatch
    // of the parcel beside, its pattern lines and all.
    h.enter_all(&["DIMLINEAR", "0,0", "190,0", "95,70"]);
    for x in [19.0, 57.0, 95.0, 133.0, 171.0] {
        h.enter_all(&["HATCH", "P", "ANSI31", &format!("{x},70")]);
    }
    let all = hatches(&h);
    assert_eq!(all.len(), 5, "{:?}", h.log());
    for (hatch, x) in all.iter().zip([19.0, 57.0, 95.0, 133.0, 171.0]) {
        assert!(
            (hatch.area() - 38.0 * 140.0).abs() < 1e-6,
            "{}",
            hatch.area()
        );
        assert!(hatch.contains(p(x, 70.0)) && !hatch.contains(p(x + 38.0, 70.0)));
    }
}

#[test]
fn a_point_inside_finds_the_smallest_loop_around_it_and_the_loops_within() {
    let mut h = Harness::with_entities(plate());
    h.enter("H");
    assert_eq!(
        h.prompt(),
        "Pick internal point or [Select/Pattern/Angle/SCale]:"
    );
    h.enter("-80,0");
    assert_eq!(h.prompt(), "Command:");
    let all = hatches(&h);
    let [hatch] = all.as_slice() else {
        panic!("one hatch");
    };
    assert_eq!(hatch.loops.len(), 2, "the rectangle and the hole");
    let expected = 20_000.0 - PI * 400.0;
    assert!((hatch.area() - expected).abs() < 5.0, "{}", hatch.area());
    assert!(hatch.contains(p(-80.0, 0.0)) && !hatch.contains(p(0.0, 0.0)));
    assert_eq!(
        h.properties()[2].layer,
        h.session.drawing().settings().current_layer
    );

    // Inside the circle: the circle alone.
    h.enter_all(&["HATCH", "5,5"]);
    let inner = &hatches(&h)[1];
    assert_eq!(inner.loops.len(), 1);
    assert!((inner.area() - PI * 400.0).abs() < 5.0);

    // Outside everything: nothing bounds the point.
    h.enter_all(&["H", "300,0"]);
    assert_eq!(last(&h), "No closed boundary surrounds that point.");
    assert_eq!(
        h.prompt(),
        "Pick internal point or [Select/Pattern/Angle/SCale]:"
    );
    h.escape();

    h.undo();
    h.undo();
    assert!(hatches(&h).is_empty(), "one undo each");
}

#[test]
fn lines_and_arcs_that_meet_end_to_end_bound_a_region() {
    let mut h = Harness::with_entities([
        LineEntity::new(p(0.0, 0.0), p(100.0, 0.0)).into(),
        LineEntity::new(p(100.0, 0.0), p(100.0, 60.0)).into(),
        // A rounded top: an arc from (100, 60) over to (0, 60).
        ArcEntity::new(p(50.0, 60.0), 50.0, 0.0, PI).into(),
        LineEntity::new(p(0.0, 60.0), p(0.0, 0.0)).into(),
        // A chain that does not close, off to the side.
        LineEntity::new(p(200.0, 0.0), p(300.0, 0.0)).into(),
        LineEntity::new(p(300.0, 0.0), p(300.0, 50.0)).into(),
    ]);
    h.enter_all(&["H", "50,30"]);
    let all = hatches(&h);
    let [hatch] = all.as_slice() else {
        panic!("one hatch");
    };
    assert_eq!(hatch.loops.len(), 1);
    let expected = 6000.0 + PI * 2500.0 / 2.0;
    assert!((hatch.area() - expected).abs() < 20.0, "{}", hatch.area());
    assert!(hatch.contains(p(50.0, 100.0)), "under the arc");
    // The open chain bounds nothing.
    h.enter_all(&["H", "250,20"]);
    assert_eq!(last(&h), "No closed boundary surrounds that point.");
    h.escape();
}

#[test]
fn select_takes_every_loop_the_selected_objects_make() {
    let mut h = Harness::with_entities(plate());
    h.enter_all(&["H", "S"]);
    assert_eq!(
        h.prompt(),
        "Select boundary objects or [Fence/WPolygon/CPolygon/Previous/Last/ALL/Remove]:"
    );
    h.select_box(p(-150.0, -80.0), p(150.0, 80.0));
    h.enter("");
    let all = hatches(&h);
    let [hatch] = all.as_slice() else {
        panic!("one hatch");
    };
    assert_eq!(hatch.loops.len(), 2);
    assert!(!hatch.contains(p(0.0, 0.0)), "the circle is a hole");
    assert!(h.session.selection().is_empty());

    // Nothing selected, or a boundary that does not close.
    h.enter_all(&["H", "S", ""]);
    assert_eq!(last(&h), "No objects selected.");
    assert_eq!(h.prompt(), "Command:");
    let mut open = Harness::with_entities([
        LineEntity::new(p(0.0, 0.0), p(100.0, 0.0)).into(),
        LineEntity::new(p(100.0, 0.0), p(100.0, 60.0)).into(),
    ]);
    open.enter_all(&["H", "S"]);
    open.select_box(p(-10.0, -10.0), p(110.0, 70.0));
    open.enter("");
    assert_eq!(last(&open), "The boundary does not close.");
    assert!(hatches(&open).is_empty());
}

#[test]
fn the_preview_is_the_hatch_the_click_makes_and_touches_nothing() {
    let mut h = Harness::with_entities(plate());
    let revision = h.session.drawing().revision();
    h.enter("H");
    h.move_to_world(p(-80.0, 0.0));
    let preview = previewed(&h).expect("the fill at the pointer");
    assert_eq!(preview.loops.len(), 2);
    assert_eq!(h.session.drawing().revision(), revision);
    h.move_to_world(p(300.0, 0.0));
    assert!(previewed(&h).is_none(), "nothing to fill there");
    h.move_to_world(p(-80.0, 0.0));
    h.click_world(p(-80.0, 0.0));
    assert_eq!(hatches(&h), vec![preview]);
    assert_ne!(h.session.drawing().revision(), revision);
}

#[test]
fn a_hatch_is_picked_by_its_fill_moved_whole_and_refused_by_the_curve_commands() {
    let mut h = Harness::with_entities(plate());
    h.enter_all(&["H", "-80,0"]);
    h.click_world(p(-80.0, 0.0));
    assert_eq!(h.session.selection().len(), 1, "by its fill");
    let summary = h.session.selection_summary();
    assert_eq!(summary.kinds, [("hatch".to_owned(), 1)]);
    assert!(
        summary
            .geometry
            .contains(&("Loops".to_owned(), "2".to_owned()))
    );
    let kinds: Vec<GripKind> = h.session.grips().iter().map(|grip| grip.kind).collect();
    assert_eq!(kinds.len(), 6, "four corners and the circle's two vertices");
    assert!(kinds.iter().all(|kind| *kind == GripKind::Vertex));

    h.enter_all(&["M", "0,0", "10,20"]);
    let moved = &hatches(&h)[0];
    assert!(moved.contains(p(-70.0, 20.0)) && !moved.contains(p(10.0, 20.0)));
    h.click_world(p(-70.0, 20.0));
    h.enter_all(&["MI", "0,0", "0,10", ""]);
    assert_eq!(hatches(&h).len(), 2, "a mirrored copy");
    assert!((hatches(&h)[1].area() - hatches(&h)[0].area()).abs() < 1e-6);

    h.enter_all(&["O", "5"]);
    h.click_world(p(-70.0, 20.0));
    h.click_world(p(-70.0, 30.0));
    assert_eq!(last(&h), "A hatch cannot be offset.");
    h.escape();
    h.click_world(p(-70.0, 20.0));
    h.enter("X");
    assert_eq!(last(&h), "A hatch cannot be exploded.");
    assert_eq!(hatches(&h).len(), 2);
}

fn style(hatch: &HatchEntity) -> (String, f64, f64) {
    match &hatch.style {
        HatchStyle::Solid => ("SOLID".to_owned(), 0.0, 1.0),
        HatchStyle::Pattern {
            name, angle, scale, ..
        } => (
            name.clone(),
            (angle.to_degrees() * 1e6).round() / 1e6,
            *scale,
        ),
    }
}

#[test]
fn pattern_angle_and_scale_choose_the_fill_and_are_remembered() {
    let mut h = Harness::with_entities(plate());
    h.enter("H");
    assert_eq!(
        h.prompt(),
        "Pick internal point or [Select/Pattern/Angle/SCale]:"
    );
    h.enter("P");
    assert_eq!(h.prompt(), "Enter a pattern name (? to list) <SOLID>:");
    h.enter("?");
    assert!(
        h.log()
            .iter()
            .any(|line| line == "  ANSI31: ANSI iron, brick, stone masonry")
    );
    assert_eq!(
        h.prompt(),
        "Enter a pattern name (? to list) <SOLID>:",
        "the list keeps the prompt"
    );
    h.enter("NOPE");
    assert_eq!(last(&h), "There is no hatch pattern \"NOPE\".");
    h.enter("ansi31");
    assert_eq!(
        h.prompt(),
        "Pick internal point or [Select/Pattern/Angle/SCale]:"
    );
    h.enter("A");
    assert_eq!(h.prompt(), "Specify angle for pattern <0>:");
    h.enter("30");
    h.enter("SC");
    assert_eq!(h.prompt(), "Specify scale for pattern <1>:");
    h.enter("0");
    assert_eq!(last(&h), "The pattern scale must be greater than zero.");
    h.enter("2mm");
    assert_eq!(
        h.prompt(),
        "Specify scale for pattern <1>:",
        "a scale takes no unit"
    );
    h.enter("2");
    h.enter("-80,0");
    let hatch = &hatches(&h)[0];
    assert_eq!(style(hatch), ("ANSI31".to_owned(), 30.0, 2.0));
    assert!(!hatch.lines().unwrap().is_empty());

    // The next HATCH starts where this one left off.
    h.enter("H");
    h.enter("P");
    assert_eq!(h.prompt(), "Enter a pattern name (? to list) <ANSI31>:");
    h.enter("");
    h.enter("A");
    assert_eq!(h.prompt(), "Specify angle for pattern <30>:");
    h.enter("");
    h.enter("5,5");
    assert_eq!(style(&hatches(&h)[1]).0, "ANSI31");

    // Too fine a scale for the region is refused and the prompt stays.
    h.enter_all(&["H", "SC", "0.0001", "-80,0"]);
    assert_eq!(
        last(&h),
        "The pattern is too dense for this region at this scale."
    );
    assert_eq!(
        h.prompt(),
        "Pick internal point or [Select/Pattern/Angle/SCale]:"
    );
    h.escape();
    assert_eq!(hatches(&h).len(), 2);
}

#[test]
fn the_pattern_preview_is_what_the_click_makes() {
    let mut h = Harness::with_entities(plate());
    h.enter_all(&["H", "P", "ANSI37"]);
    h.move_to_world(p(-80.0, 0.0));
    let preview = previewed(&h).expect("the pattern at the pointer");
    assert_eq!(style(&preview).0, "ANSI37");
    h.click_world(p(-80.0, 0.0));
    assert_eq!(hatches(&h), vec![preview]);
}

#[test]
fn hatchedit_changes_a_hatchs_pattern_angle_and_scale_in_one_undo() {
    let mut h = Harness::with_entities(plate());
    h.enter_all(&["H", "-80,0"]);
    h.enter("HE");
    assert_eq!(h.prompt(), "Select hatch object:");
    h.click_world(p(100.0, 0.0));
    assert_eq!(last(&h), "That is not a hatch.");
    h.click_world(p(-80.0, 0.0));
    assert_eq!(
        h.prompt(),
        "Press Enter to finish or [Pattern/Angle/SCale]:"
    );
    h.enter_all(&["A", "45"]);
    assert_eq!(
        last(&h),
        "A solid fill has no angle or scale: choose a pattern first."
    );
    assert_eq!(style(&hatches(&h)[0]).0, "SOLID");
    h.enter_all(&["P", "NET"]);
    assert_eq!(last(&h), "Hatch filled with NET.");
    h.enter_all(&["A", "45", "SC", "3"]);
    assert_eq!(style(&hatches(&h)[0]), ("NET".to_owned(), 45.0, 3.0));
    h.enter_all(&["SC", "0.00001"]);
    assert_eq!(
        last(&h),
        "The pattern is too dense for this region at this scale."
    );
    assert_eq!(style(&hatches(&h)[0]).2, 3.0, "unchanged");
    h.enter("");
    assert_eq!(h.prompt(), "Command:");
    // Properties stay; the whole edit is one undo.
    assert_eq!(h.properties().len(), 3);
    h.undo();
    assert_eq!(style(&hatches(&h)[0]).0, "SOLID");
    h.redo();
    assert_eq!(style(&hatches(&h)[0]), ("NET".to_owned(), 45.0, 3.0));
    // The panel says how it is filled.
    h.click_world(p(-80.0, 0.0));
    let summary = h.session.selection_summary();
    assert!(
        summary
            .geometry
            .contains(&("Pattern".to_owned(), "NET".to_owned()))
    );
    assert!(
        summary
            .geometry
            .contains(&("Scale".to_owned(), "3.0000".to_owned()))
    );
}

#[test]
fn a_pattern_hatch_comes_apart_into_its_lines() {
    let mut h = Harness::with_entities(plate());
    h.enter_all(&["H", "P", "ANSI31", "SC", "4", "-80,0"]);
    let expected = hatches(&h)[0].lines().unwrap().len();
    h.click_world(p(-80.0, 0.0));
    h.enter("X");
    let lines = h
        .entities()
        .iter()
        .filter(|entity| matches!(entity, Entity::Line(_)))
        .count();
    assert_eq!(lines, expected);
    assert!(hatches(&h).is_empty());
    h.undo();
    assert_eq!(hatches(&h).len(), 1);
}

/// #573: a loop drawn twice bounds what it bounds once, whatever drew it
/// again: another circle, BOUNDARY, or a polyline from another corner, the
/// other way round, with its arcs cut elsewhere. The fill is even-odd, so
/// an island counted twice would be filled.
#[test]
fn an_island_drawn_twice_is_left_out_of_the_hatch() {
    let square = |x0: f64, x1: f64| {
        let corners = vec![p(x0, x0), p(x1, x0), p(x1, x1), p(x0, x1)];
        PolylineEntity::new(corners, true)
    };
    let hatched = |h: &Harness, islands: usize, area: f64| {
        let all = hatches(h);
        let hatch = all.last().expect("a hatch");
        assert_eq!(hatch.loops.len(), 1 + islands, "{:?}", hatch.loops);
        // The fill follows an arc by chords: its area is a hair more.
        assert!((hatch.area() - area).abs() < 1.0, "{}", hatch.area());
        assert!(!hatch.contains(p(50.0, 50.0)));
    };
    let circle = CircleEntity::new(p(50.0, 50.0), 10.0);
    let around = 100.0 * 100.0 - PI * 100.0;

    let quarter = (PI / 8.0).tan();
    let turned = PolylineEntity::with_bulges(
        [0.3_f64, 0.3 + 1.5 * PI, 0.3 + PI, 0.3 + 0.5 * PI]
            .map(|angle| p(50.0 + 10.0 * angle.cos(), 50.0 + 10.0 * angle.sin()))
            .to_vec(),
        vec![-quarter; 4],
        true,
    );
    for again in [Entity::from(circle), turned.into()] {
        let drawn: [Entity; 3] = [square(0.0, 100.0).into(), circle.into(), again];
        let mut h = Harness::with_entities(drawn);
        h.enter("HATCH");
        h.move_to_world(p(5.0, 5.0));
        assert_eq!(previewed(&h).unwrap().loops.len(), 2);
        h.enter("5,5");
        hatched(&h, 1, around);
        // Selected, the loops are the same ones.
        h.undo();
        h.enter_all(&["HATCH", "S", "ALL", ""]);
        hatched(&h, 1, around);
    }

    // As the issue has it: BOUNDARY draws the rectangle and the circle again.
    let mut h = Harness::with_entities([square(0.0, 100.0).into(), circle.into()]);
    h.enter_all(&["BOUNDARY", "5,5", "", "HATCH", "5,5"]);
    assert_eq!(h.entities().len(), 5, "four boundaries and the hatch");
    hatched(&h, 1, around);

    // An island of lines, each drawn twice, as files bring them: one after
    // the other, or side by side and the other way round.
    let corners = [p(40.0, 40.0), p(60.0, 40.0), p(60.0, 60.0), p(40.0, 60.0)];
    let side = |i: usize| LineEntity::new(corners[i % 4], corners[(i + 1) % 4]);
    let back = |i: usize| LineEntity::new(corners[(i + 1) % 4], corners[i % 4]);
    let whole: Vec<Entity> = (0..8).map(|i| side(i).into()).collect();
    let pairs: Vec<Entity> = (0..4)
        .flat_map(|i| [side(i).into(), back(i).into()])
        .collect();
    for lines in [whole, pairs] {
        let mut h = Harness::with_entities([square(0.0, 100.0).into()].into_iter().chain(lines));
        h.enter_all(&["HATCH", "5,5"]);
        hatched(&h, 1, 1e4 - 400.0);
    }

    // A ring drawn twice, about an island: both its edges count, once each.
    let rings = [30.0, 40.0, 30.0, 40.0].map(|x| Entity::from(square(x, 100.0 - x)));
    let mut h = Harness::with_entities([square(0.0, 100.0).into()].into_iter().chain(rings));
    h.enter_all(&["HATCH", "5,5"]);
    let hatch = hatches(&h).pop().unwrap();
    assert_eq!(hatch.loops.len(), 3);
    assert!((hatch.area() - (1e4 - 1600.0 + 400.0)).abs() < 1e-6);
}
