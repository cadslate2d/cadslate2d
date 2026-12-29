//! ARRAY (#199): rectangular and polar copies of every kind, previewed
//! from the same transforms the commit uses, one transaction, one undo.

use std::f64::consts::{FRAC_PI_2, PI};

use cad_core::{EntityId, Point2, Vec2};
use cad_document::{
    ArcEntity, Block, BlockReferenceEntity, CircleEntity, DimensionEntity, Drawing, EllipseEntity,
    Entity, EntityRecord, HatchEntity, LineEntity, MTextEntity, Measure, Path, PointEntity,
    PolylineEntity, Properties, SplineEntity, TextEntity,
};
use cad_geometry::Transform;
use proptest::prelude::*;

use crate::commands::{Polar, Rectangular};
use crate::testing::Harness;
use crate::{Dirty, OverlayItem};

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn last(h: &Harness) -> String {
    h.log().last().cloned().unwrap_or_default()
}

/// One of every kind, within (0, 0) to (120, 120).
fn everything() -> Drawing {
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let part = tx
        .define_block(Block::new(
            "Part",
            Point2::ORIGIN,
            vec![EntityRecord::new(
                Entity::Line(LineEntity::new(p(0.0, 0.0), p(5.0, 5.0))),
                Properties::default(),
            )],
        ))
        .unwrap();
    let entities: [Entity; 12] = [
        LineEntity::new(p(0.0, 0.0), p(30.0, 0.0)).into(),
        CircleEntity::new(p(50.0, 10.0), 8.0).into(),
        ArcEntity::new(p(80.0, 10.0), 8.0, 0.0, PI).into(),
        PolylineEntity::with_bulges(
            vec![p(100.0, 0.0), p(115.0, 0.0), p(115.0, 15.0)],
            vec![0.0, 1.0, 0.0],
            true,
        )
        .into(),
        TextEntity::new(p(0.0, 40.0), 5.0, 0.0, "Ab").into(),
        MTextEntity::new(p(40.0, 40.0), 30.0, 4.0, 0.0, "Two\nlines").into(),
        BlockReferenceEntity::new(part, p(90.0, 40.0), 2.0, FRAC_PI_2).into(),
        DimensionEntity::new(
            Measure::Aligned {
                a: p(0.0, 70.0),
                b: p(30.0, 70.0),
            },
            p(15.0, 80.0),
        )
        .into(),
        HatchEntity::solid(vec![Path {
            vertices: vec![p(50.0, 70.0), p(70.0, 70.0), p(70.0, 90.0), p(50.0, 90.0)],
            bulges: vec![],
            closed: true,
        }])
        .into(),
        EllipseEntity::new(p(100.0, 80.0), Vec2::new(10.0, 0.0), 0.5).into(),
        SplineEntity::through(&[p(0.0, 100.0), p(20.0, 115.0), p(40.0, 100.0)])
            .unwrap()
            .into(),
        PointEntity::new(p(60.0, 110.0)).into(),
    ];
    for entity in entities {
        tx.insert(entity).unwrap();
    }
    tx.commit();
    drawing
}

/// The entities beyond `sources`, in ID order, as `(id, entity)`.
fn copies(h: &Harness, sources: &[EntityId]) -> Vec<(EntityId, Entity)> {
    let mut all: Vec<(EntityId, Entity)> = h
        .session
        .drawing()
        .shown()
        .filter(|(id, _)| !sources.contains(id))
        .map(|(id, entity)| (id, entity.clone()))
        .collect();
    all.sort_by_key(|(id, _)| *id);
    all
}

/// Every source under every transform, in the order the commit makes them.
fn expected_copies(h: &Harness, sources: &[EntityId], transforms: &[Transform]) -> Vec<Entity> {
    transforms
        .iter()
        .flat_map(|transform| {
            sources.iter().map(move |id| {
                h.session
                    .drawing()
                    .entity(*id)
                    .unwrap()
                    .transformed(transform)
            })
        })
        .collect()
}

fn select_everything(h: &mut Harness) -> Vec<EntityId> {
    h.enter_all(&["ZOOM", "E"]);
    h.select_box(p(-10.0, -10.0), p(130.0, 130.0));
    let sources = h.ids();
    assert_eq!(h.session.selection().len(), sources.len());
    sources
}

#[test]
fn a_rectangular_array_copies_every_kind_with_its_properties_in_one_undo() {
    let mut h = Harness::with_drawing(everything());
    let sources = select_everything(&mut h);
    assert_eq!(sources.len(), 12);
    h.enter("ARRAY");
    assert_eq!(
        h.prompt(),
        "Enter the type of array or [Rectangular/Polar] <Rectangular>:"
    );
    h.enter("");
    assert_eq!(h.prompt(), "Enter the number of rows (---) <1>:");
    h.enter("2");
    assert_eq!(h.prompt(), "Enter the number of columns (|||) <1>:");
    h.enter("3");
    assert_eq!(h.prompt(), "Specify the distance between rows:");
    h.enter("200");
    assert_eq!(h.prompt(), "Specify the distance between columns:");
    let dirty = h.enter("-150");
    assert!(dirty.contains(Dirty::SCENE));
    assert_eq!(last(&h), "2 rows by 3 columns: 60 copies made.");
    assert_eq!(h.prompt(), "Command:");
    assert!(h.session.selection().is_empty());
    let grid = Rectangular {
        rows: 2,
        columns: 3,
        row_spacing: 200.0,
        column_spacing: -150.0,
    };
    let made = copies(&h, &sources);
    let expected = expected_copies(&h, &sources, &grid.transforms());
    assert_eq!(made.len(), expected.len());
    for ((id, made), expected) in made.iter().zip(&expected) {
        assert_eq!(made, expected, "copy {id}");
    }
    // Each copy has its source's properties: the block reference's layer.
    let properties = h.session.drawing().properties(made[6].0).unwrap();
    assert_eq!(
        properties,
        h.session.drawing().properties(sources[6]).unwrap()
    );
    h.undo();
    assert_eq!(
        h.session.drawing().shown().count(),
        12,
        "one undo takes every copy"
    );
    h.redo();
    assert_eq!(
        h.session.drawing().shown().count(),
        72,
        "and one redo brings them back"
    );
}

#[test]
fn a_polar_array_turns_every_kind_round_the_centre_or_keeps_it_upright() {
    let mut h = Harness::with_drawing(everything());
    let sources = select_everything(&mut h);
    h.enter_all(&["AR", "P"]);
    assert_eq!(h.prompt(), "Specify center point of array:");
    h.enter("200,200");
    assert_eq!(h.prompt(), "Enter the number of items in the array:");
    h.enter("5");
    assert_eq!(h.prompt(), "Specify the angle to fill (+=ccw, -=cw) <360>:");
    h.enter("");
    assert_eq!(h.prompt(), "Rotate arrayed objects? [Yes/No] <Yes>:");
    h.enter("");
    assert_eq!(
        last(&h),
        "5 items round 200,200, over 360°: 48 copies made."
    );
    let round = Polar {
        center: p(200.0, 200.0),
        count: 5,
        fill_degrees: 360.0,
        rotate_items: true,
        reference: Point2::ORIGIN,
    };
    let made = copies(&h, &sources);
    let expected = expected_copies(&h, &sources, &round.transforms());
    for ((id, made), expected) in made.iter().zip(&expected) {
        assert_eq!(made, expected, "copy {id}");
    }
    h.undo();

    // Not rotated: moved round, the same way up — the text's rotation,
    // the block's, and the arc's angles as they were.
    let sources = select_everything(&mut h);
    h.enter_all(&["AR", "P", "200,200", "4", "180", "N"]);
    assert_eq!(
        last(&h),
        "4 items round 200,200, over 180°: 36 copies made."
    );
    let made = copies(&h, &sources);
    for (_, entity) in &made {
        match entity {
            Entity::Text(text) => assert_eq!(text.rotation, 0.0),
            Entity::BlockRef(reference) => assert_eq!(reference.rotation, FRAC_PI_2),
            Entity::Arc(arc) => assert_eq!((arc.start_angle, arc.end_angle), (0.0, PI)),
            _ => {}
        }
    }
    // Three steps of 60° over the half turn: the circle's copies on a
    // circle about the centre, 60° apart.
    let centres: Vec<Point2> = made
        .iter()
        .filter_map(|(_, e)| match e {
            Entity::Circle(c) => Some(c.center),
            _ => None,
        })
        .collect();
    assert_eq!(centres.len(), 3);
    let reference = h
        .session
        .drawing()
        .entity(sources[1])
        .map(|e| match e {
            Entity::Circle(c) => c.center,
            _ => unreachable!(),
        })
        .unwrap();
    // The selection's bounds' centre is the reference every item is
    // placed by, so the circle's centre moves as that point does.
    let bounds_centre = sources
        .iter()
        .map(|id| {
            let drawing = h.session.drawing();
            drawing.bounds_of(drawing.entity(*id).unwrap())
        })
        .reduce(|a, b| a.union(&b))
        .unwrap()
        .center();
    for (i, centre) in centres.iter().enumerate() {
        let turn = Transform::rotation(p(200.0, 200.0), 60.0 * (i + 1) as f64);
        let want = reference + (turn.apply(bounds_centre) - bounds_centre);
        assert!(
            centre.distance_to(want) < 1e-9,
            "{centre:?} is not {want:?}"
        );
    }
}

#[test]
fn the_preview_is_the_array_the_commit_makes_and_touches_nothing() {
    let mut h = Harness::with_entities([CircleEntity::new(p(10.0, 10.0), 5.0).into()]);
    let id = h.ids()[0];
    h.click_world(p(15.0, 10.0));
    h.enter_all(&["ARRAY", "R", "2", "2", "40"]);
    assert_eq!(h.prompt(), "Specify the distance between columns:");
    let revision = h.session.drawing().revision();
    // The pointer 60 to the right of the selection's corner (5, 5).
    for x in 10..60 {
        let dirty = h.move_to_world(p(5.0 + f64::from(x), 5.0));
        assert!(!dirty.contains(Dirty::SCENE));
    }
    h.move_to_world(p(65.0, 5.0));
    let previewed: Vec<Transform> = h
        .session
        .overlay()
        .into_iter()
        .filter_map(|item| match item {
            OverlayItem::PreviewTransformed { ids, transform } if ids == vec![id] => {
                Some(transform)
            }
            _ => None,
        })
        .collect();
    assert_eq!(previewed.len(), 3);
    assert_eq!(h.session.drawing().revision(), revision);
    h.enter("60");
    let made = copies(&h, &[id]);
    assert_eq!(made.len(), 3);
    for ((_, copy), transform) in made.iter().zip(&previewed) {
        let source = h.session.drawing().entity(id).unwrap();
        assert_eq!(copy, &source.transformed(transform), "as previewed");
    }
    // Polar: the fill from the pointer's angle about the centre.
    h.undo();
    h.click_world(p(15.0, 10.0));
    h.enter_all(&["ARRAY", "P", "0,0", "3"]);
    h.move_to_world(p(0.0, 50.0));
    let previewed: Vec<Transform> = h
        .session
        .overlay()
        .into_iter()
        .filter_map(|item| match item {
            OverlayItem::PreviewTransformed { transform, .. } => Some(transform),
            _ => None,
        })
        .collect();
    assert_eq!(
        previewed,
        Polar {
            center: Point2::ORIGIN,
            count: 3,
            fill_degrees: 90.0,
            rotate_items: true,
            reference: p(10.0, 10.0),
        }
        .transforms()
    );
    h.enter_all(&["90", ""]);
    let made = copies(&h, &[id]);
    assert_eq!(made.len(), 2);
    assert_eq!(
        made[1].1,
        h.session
            .drawing()
            .entity(id)
            .unwrap()
            .transformed(&previewed[1])
    );
}

/// The transforms the overlay previews the selection under.
fn previewed(h: &Harness) -> Vec<Transform> {
    h.session
        .overlay()
        .into_iter()
        .filter_map(|item| match item {
            OverlayItem::PreviewTransformed { transform, .. } => Some(transform),
            _ => None,
        })
        .collect()
}

/// #561: a spacing given with the pointer is the one previewed — the
/// pointer's offset from the selection's corner along the rows or the
/// columns, negative below and to the left — not how far away it is.
#[test]
fn a_spacing_clicked_is_the_one_previewed_below_and_to_the_left_too() {
    let circle = || CircleEntity::new(p(0.0, 0.0), 10.0).into();
    // The issue's steps: the corner is (-10, -10), the pointer 50 below it.
    let mut h = Harness::with_entities([circle()]);
    let id = h.ids()[0];
    h.click_world(p(10.0, 0.0));
    h.enter_all(&["ARRAY", "R", "2", "1"]);
    h.move_to_world(p(20.0, -60.0));
    let preview = previewed(&h);
    h.click_world(p(20.0, -60.0));
    assert_eq!(last(&h), "2 rows by 1 columns: 1 copies made.");
    let source = h.session.drawing().entity(id).unwrap().clone();
    let made = copies(&h, &[id]);
    assert_eq!(made[0].1, source.transformed(&preview[0]));
    let Entity::Circle(copy) = &made[0].1 else {
        panic!("a circle's copy is a circle");
    };
    assert!(copy.center.distance_to(p(0.0, -50.0)) < 1e-9);

    // Both spacings clicked, each off its axis, in every direction.
    for (x, y) in [(-70.0, -60.0), (50.0, -60.0), (-70.0, 40.0), (50.0, 40.0)] {
        let mut h = Harness::with_entities([circle()]);
        h.click_world(p(10.0, 0.0));
        h.enter_all(&["ARRAY", "R", "2", "3"]);
        h.click_world(p(33.0, y));
        assert_eq!(h.prompt(), "Specify the distance between columns:");
        h.move_to_world(p(x, 27.0));
        let preview = previewed(&h);
        h.click_world(p(x, 27.0));
        let made = copies(&h, &[id]);
        assert_eq!(made.len(), 5);
        for ((_, copy), transform) in made.iter().zip(&preview) {
            assert_eq!(copy, &source.transformed(transform), "to ({x}, {y})");
        }
        let Entity::Circle(copy) = &made[4].1 else {
            panic!("a circle's copy is a circle");
        };
        let want = p(2.0 * (x + 10.0), y + 10.0);
        assert!(copy.center.distance_to(want) < 1e-9, "to ({x}, {y})");
    }
}

/// #561: a pointer level with the selection's corner gives no distance
/// between rows, and is refused as a typed zero is.
#[test]
fn a_spacing_clicked_level_with_the_corner_is_asked_for_again() {
    let mut h = Harness::with_entities([LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into()]);
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "R", "2", "1"]);
    h.move_to_world(p(40.0, 0.0));
    assert!(previewed(&h).is_empty(), "nothing the click would refuse");
    h.click_world(p(40.0, 0.0));
    assert_eq!(last(&h), "The distance between rows cannot be zero.");
    assert_eq!(h.prompt(), "Specify the distance between rows:");
    h.enter("40,-25");
    assert_eq!(last(&h), "2 rows by 1 columns: 1 copies made.");
    let made = copies(&h, &h.ids()[..1]);
    assert_eq!(
        made[0].1,
        LineEntity::new(p(0.0, -25.0), p(10.0, -25.0)).into()
    );
}

/// #561: the fill read off a pointer level with the centre, to its right,
/// is zero, which the click refuses; no whole turn is previewed there.
#[test]
fn a_fill_clicked_at_no_angle_is_refused_and_not_previewed() {
    let mut h = Harness::with_entities([CircleEntity::new(p(40.0, 0.0), 5.0).into()]);
    let id = h.ids()[0];
    h.click_world(p(45.0, 0.0));
    h.enter_all(&["ARRAY", "P", "0,0", "4"]);
    h.move_to_world(p(80.0, 0.0));
    assert!(previewed(&h).is_empty(), "nothing the click would refuse");
    h.click_world(p(80.0, 0.0));
    assert_eq!(last(&h), "The angle to fill is up to 360°, and not zero.");
    // A quarter turn is previewed, and is what the click fills.
    h.move_to_world(p(0.0, 80.0));
    let preview = previewed(&h);
    assert_eq!(preview.len(), 3);
    h.click_world(p(0.0, 80.0));
    h.enter("Y");
    let source = h.session.drawing().entity(id).unwrap();
    let made = copies(&h, &[id]);
    assert_eq!(made.len(), 3);
    for ((_, copy), transform) in made.iter().zip(&preview) {
        assert_eq!(copy, &source.transformed(transform), "as previewed");
    }
}

/// An xline and a ray, neither with its base point level with what the tests
/// draw beside it, and that base point.
const CONSTRUCTION: [(&str, [&str; 3], Point2); 2] = [
    ("XLINE", ["V", "5,40", ""], Point2::new(5.0, 40.0)),
    ("RAY", ["5,40", "5,90", ""], Point2::new(5.0, 40.0)),
];

/// The copies ARRAY makes of everything drawn, each the one previewed at
/// `at`, where the last number asked for is clicked.
fn arrayed_as_previewed(h: &mut Harness, inputs: &[&str], at: Point2) -> Vec<Entity> {
    let sources = h.ids();
    h.enter_all(&["ARRAY", "ALL", ""]);
    h.enter_all(inputs);
    h.move_to_world(at);
    let preview = previewed(h);
    h.click_world(at);
    assert_eq!(h.prompt(), "Command:");
    let made: Vec<Entity> = copies(h, &sources).into_iter().map(|(_, e)| e).collect();
    assert_eq!(made, expected_copies(h, &sources, &preview), "as previewed");
    made
}

/// A construction line has no bounds, so it is no part of the corner the
/// spacings are measured from: that is the rest of the selection's.
#[test]
fn a_spacing_clicked_with_a_construction_line_is_measured_from_the_rest() {
    for (command, line, _) in CONSTRUCTION {
        let mut h = Harness::new();
        h.enter_all(&["L", "0,0", "10,0", "", command]);
        h.enter_all(&line);
        let drawn = h.entities();
        let moved = |by: Vec2| drawn.iter().map(|e| e.translated(by)).collect::<Vec<_>>();
        let made = arrayed_as_previewed(&mut h, &["R", "2", "1"], p(0.0, 20.0));
        assert_eq!(made, moved(Vec2::new(0.0, 20.0)), "{command}: rows");
        h.undo();
        let made = arrayed_as_previewed(&mut h, &["R", "1", "2"], p(-30.0, 20.0));
        assert_eq!(made, moved(Vec2::new(-30.0, 0.0)), "{command}: columns");
    }
}

/// Construction lines alone go by their base points: the lower left of
/// several's.
#[test]
fn a_spacing_clicked_for_construction_lines_alone_is_measured_from_their_base_points() {
    for (command, line, base) in CONSTRUCTION {
        let mut h = Harness::new();
        h.enter(command);
        h.enter_all(&line);
        let drawn = h.entities()[0].clone();
        let up = Vec2::new(0.0, -25.0);
        let made = arrayed_as_previewed(&mut h, &["R", "2", "1"], base + up);
        assert_eq!(made, vec![drawn.translated(up)], "{command}: rows");
        h.undo();
        let across = Vec2::new(30.0, 0.0);
        let made = arrayed_as_previewed(&mut h, &["R", "1", "2"], base + across);
        assert_eq!(made, vec![drawn.translated(across)], "{command}: columns");
    }
    let mut h = Harness::new();
    h.enter_all(&["XLINE", "V", "5,40", "", "RAY", "20,10", "30,10", ""]);
    let drawn = h.entities();
    let made = arrayed_as_previewed(&mut h, &["R", "2", "1"], p(5.0, 60.0));
    let up = Vec2::new(0.0, 50.0);
    assert_eq!(
        made,
        drawn.iter().map(|e| e.translated(up)).collect::<Vec<_>>()
    );
}

/// An array kept upright is placed by the centre of what has bounds, or of
/// the base points where nothing has.
#[test]
fn an_upright_polar_array_of_construction_lines_is_placed_by_the_rest_or_their_base_points() {
    for (command, line, base) in CONSTRUCTION {
        for alone in [false, true] {
            let mut h = Harness::new();
            if !alone {
                h.enter_all(&["L", "0,0", "10,0", ""]);
            }
            h.enter(command);
            h.enter_all(&line);
            let drawn = h.entities();
            let reference = if alone { base } else { p(5.0, 0.0) };
            // Two items a quarter turn apart about (-45, 0).
            let center = p(-45.0, 0.0);
            let sources = h.ids();
            h.enter_all(&["ARRAY", "ALL", "", "P", "-45,0", "2", "90", "N"]);
            let made: Vec<Entity> = copies(&h, &sources).into_iter().map(|(_, e)| e).collect();
            let by = Transform::rotation(center, 90.0).apply(reference) - reference;
            assert_eq!(made.len(), drawn.len());
            for (made, source) in made.iter().zip(&drawn) {
                assert_eq!(made, &source.translated(by), "{command}, alone: {alone}");
            }
        }
    }
}

#[test]
fn counts_spacings_and_fills_are_checked_and_an_array_of_one_is_nothing() {
    let mut h = Harness::with_entities([LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into()]);
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "", "0"]);
    assert_eq!(last(&h), "Enter a whole number of rows, 1 to 10000.");
    h.enter("1.5");
    assert_eq!(last(&h), "Enter a whole number of rows, 1 to 10000.");
    h.enter_all(&["2", "0"]);
    assert_eq!(last(&h), "Enter a whole number of columns, 1 to 10000.");
    h.enter_all(&["1", "0"]);
    assert_eq!(last(&h), "The distance between rows cannot be zero.");
    h.enter("25");
    assert_eq!(last(&h), "2 rows by 1 columns: 1 copies made.");
    assert_eq!(h.session.drawing().shown().count(), 2);
    h.undo();
    // One row, one column: nothing to make.
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "", "", ""]);
    assert_eq!(last(&h), "An array of one is the selection as it is.");
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(h.session.drawing().shown().count(), 1);
    // Polar refusals.
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "P", "0,0", "1"]);
    assert_eq!(last(&h), "Enter a whole number of items, 2 to 10000.");
    h.enter_all(&["3", "0"]);
    assert_eq!(last(&h), "The angle to fill is up to 360°, and not zero.");
    h.enter("400");
    assert_eq!(last(&h), "The angle to fill is up to 360°, and not zero.");
    h.enter_all(&["-90", "Y"]);
    assert_eq!(last(&h), "3 items round 0,0, over -90°: 2 copies made.");
    // Nothing selected: asked, and Enter with nothing finishes.
    h.enter_all(&["ARRAY", ""]);
    assert_eq!(last(&h), "No objects selected.");
}

/// #386: rows by columns is held to the same total as a polar count, so
/// neither the preview nor the commit makes 10⁸ copies. A product over the
/// limit is refused at the columns, which are asked again; the limit itself
/// is accepted.
#[test]
fn rows_by_columns_and_the_polar_count_are_held_to_the_most_items_an_array_makes() {
    let mut h = Harness::with_entities([LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into()]);
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "R", "10001"]);
    assert_eq!(last(&h), "Enter a whole number of rows, 1 to 10000.");
    h.enter_all(&["2000", "2000"]);
    assert_eq!(
        last(&h),
        "2000 rows by 2000 columns would be more than 10000 items."
    );
    assert_eq!(h.prompt(), "Enter the number of columns (|||) <1>:");
    h.enter("10001");
    assert_eq!(last(&h), "Enter a whole number of columns, 1 to 10000.");
    // At the limit, the original counted: 2000 by 5 goes on to the spacing,
    // and a pointer move previews the 9 999 copies, no more.
    h.enter("5");
    assert_eq!(h.prompt(), "Specify the distance between rows:");
    h.move_to(450.0, 250.0);
    let previewed = h
        .session
        .overlay()
        .into_iter()
        .filter(|item| matches!(item, OverlayItem::PreviewTransformed { .. }))
        .count();
    assert_eq!(previewed, 9_999);
    h.escape();
    h.escape();
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "R", "100", "100"]);
    h.move_to(450.0, 250.0);
    h.enter_all(&["20", "20"]);
    assert_eq!(last(&h), "100 rows by 100 columns: 9999 copies made.");
    assert_eq!(h.session.drawing().shown().count(), 10_000);
    h.undo();
    // A polar count is the same total.
    h.click_world(p(5.0, 0.0));
    h.enter_all(&["ARRAY", "P", "0,0", "10001"]);
    assert_eq!(last(&h), "Enter a whole number of items, 2 to 10000.");
}

proptest! {
    /// #199: a polar array of n items about a centre has every item at
    /// the same distance from it and n equal angles between neighbours.
    #[test]
    fn a_polar_array_is_n_items_at_one_distance_and_equal_angles(
        cx in -100.0..100.0_f64,
        cy in -100.0..100.0_f64,
        count in 2..13usize,
        fill in prop_oneof![Just(360.0), Just(-360.0), -350.0..-10.0_f64, 10.0..350.0_f64],
        rotate in any::<bool>(),
    ) {
        let center = p(cx, cy);
        let mut h = Harness::with_entities([CircleEntity::new(p(150.0, 20.0), 5.0).into()]);
        h.enter_all(&["ZOOM", "E"]);
        h.click_world(p(155.0, 20.0));
        h.enter_all(&["ARRAY", "P", &format!("{cx},{cy}"), &count.to_string(), &format!("{fill}"), if rotate { "Y" } else { "N" }]);
        let mut centres: Vec<Point2> = h
            .session
            .drawing()
            .shown()
            .filter_map(|(_, e)| match e {
                Entity::Circle(c) => Some(c.center),
                _ => None,
            })
            .collect();
        prop_assert_eq!(centres.len(), count);
        let distance = p(150.0, 20.0).distance_to(center);
        for c in &centres {
            prop_assert!((c.distance_to(center) - distance).abs() < 1e-6, "{c:?}");
        }
        // The angles about the centre, in the order made, step evenly.
        let step = if fill.abs() == 360.0 { fill / count as f64 } else { fill / (count as f64 - 1.0) };
        let first = centres.remove(0);
        let angle_of = |c: Point2| (c.y - center.y).atan2(c.x - center.x).to_degrees();
        let base = angle_of(first);
        for (i, c) in centres.iter().enumerate() {
            let want = (base + step * (i + 1) as f64).rem_euclid(360.0);
            let got = angle_of(*c).rem_euclid(360.0);
            let apart = (got - want).abs();
            prop_assert!(apart < 1e-6 || (360.0 - apart) < 1e-6, "{got} is not {want}");
        }
    }
}
