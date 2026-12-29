//! WINDOW and DOOR (#325): an opening through a wall already drawn — two
//! lines a drafter drew, or a floor plan's — cut through both faces,
//! closed by jambs, with the glass or the leaf and swing, as one undo;
//! and what is refused.

use cad_core::{LengthUnit, Point2};
use cad_document::{Entity, LineEntity, PolylineEntity};
use cad_layout::{Room, Setbacks, Spec, Terrain};

use crate::floorplan::{DOORS, EXTERIOR_WALLS, WINDOWS};
use crate::testing::Harness;

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

/// A wall 0.2 thick along the x axis from 0 to 10: its two faces.
fn wall() -> Harness {
    Harness::with_entities([
        LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into(),
        LineEntity::new(p(10.0, 0.2), p(0.0, 0.2)).into(),
    ])
    .in_unit(LengthUnit::Metres)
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

fn lines_on_layer_zero(h: &Harness) -> Vec<LineEntity> {
    on(h, "0")
        .into_iter()
        .filter_map(|e| match e {
            Entity::Line(line) => Some(line),
            _ => None,
        })
        .collect()
}

#[test]
fn a_window_cuts_both_faces_closes_them_with_jambs_and_draws_its_glass_as_one_undo() {
    let mut h = wall();
    h.enter("WINDOW");
    assert_eq!(h.prompt(), "Select a face of the wall:");
    h.click_world(p(4.0, 0.0));
    assert_eq!(h.prompt(), "Specify the window's centre on the wall:");
    h.enter("4,0.1");
    assert_eq!(h.prompt(), "Specify window width <1.2>:");
    let revision = h.session.drawing().revision();
    h.enter("1.5");
    assert_eq!(h.prompt(), "Command:");
    assert_ne!(h.session.drawing().revision(), revision);

    // Each face in two pieces, and a jamb at each end, on the wall's layer.
    let lines = lines_on_layer_zero(&h);
    assert_eq!(lines.len(), 6);
    let xs = |line: &LineEntity| (line.start.x.min(line.end.x), line.start.x.max(line.end.x));
    let mut pieces: Vec<(f64, f64)> = lines
        .iter()
        .filter(|l| (l.start.y - l.end.y).abs() < 1e-9)
        .map(xs)
        .collect();
    pieces.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(pieces.len(), 4);
    assert!((pieces[0].1 - 3.25).abs() < 1e-9 && (pieces[2].0 - 4.75).abs() < 1e-9);
    let jambs: Vec<&LineEntity> = lines
        .iter()
        .filter(|l| (l.start.x - l.end.x).abs() < 1e-9)
        .collect();
    assert_eq!(jambs.len(), 2);
    assert!(
        jambs
            .iter()
            .all(|j| (j.start.y - j.end.y).abs() - 0.2 < 1e-9)
    );
    // The glass: two lines along the opening on WINDOW.
    let glass = on(&h, WINDOWS);
    assert_eq!(glass.len(), 2);
    for entity in &glass {
        let line = entity.as_line().unwrap();
        assert!((line.start.distance_to(line.end) - 1.5).abs() < 1e-9);
        assert!(line.start.y > 0.0 && line.start.y < 0.2);
    }
    // One undo: the two faces whole again.
    h.undo();
    assert_eq!(lines_on_layer_zero(&h).len(), 2);
    assert!(on(&h, WINDOWS).is_empty());
}

#[test]
fn a_door_asks_its_side_and_draws_a_leaf_and_a_swing() {
    let mut h = wall();
    h.enter("DOOR");
    h.click_world(p(4.0, 0.2));
    h.enter("4,0.1");
    assert_eq!(h.prompt(), "Specify door width <0.9>:");
    h.enter("");
    assert_eq!(
        h.prompt(),
        "Specify a point on the side the door opens into:"
    );
    h.enter("3,2");
    assert_eq!(h.prompt(), "Command:");
    let door = on(&h, DOORS);
    assert_eq!(door.len(), 2);
    let leaf = door
        .iter()
        .find_map(|e| match e {
            Entity::Polyline(polyline) => Some(polyline),
            _ => None,
        })
        .expect("a leaf");
    assert!(leaf.closed && leaf.vertices.len() == 4);
    // Hinged at the end nearer 3,2 — the left — on the upper face, standing
    // into the room above, 5 cm thick.
    assert!((leaf.vertices[0].x - 3.55).abs() < 1e-9 && (leaf.vertices[0].y - 0.2).abs() < 1e-9);
    assert!((leaf.vertices[1].y - 1.1).abs() < 1e-9);
    assert!((leaf.vertices[2].x - 3.5).abs() < 1e-9);
    let arc = door
        .iter()
        .find_map(|e| match e {
            Entity::Arc(arc) => Some(arc),
            _ => None,
        })
        .expect("a swing");
    assert!((arc.radius - 0.9).abs() < 1e-9 && arc.center.distance_to(leaf.vertices[0]) < 1e-9);
    assert_eq!(lines_on_layer_zero(&h).len(), 6);
    h.undo();
    assert!(on(&h, DOORS).is_empty());
    assert_eq!(lines_on_layer_zero(&h).len(), 2);
}

#[test]
fn what_is_not_a_wall_and_an_opening_that_does_not_fit_are_refused() {
    // A lone line has no face across from it.
    let mut h = Harness::with_entities([LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into()])
        .in_unit(LengthUnit::Metres);
    h.enter("WINDOW");
    h.click_world(p(5.0, 0.0));
    assert_eq!(
        h.log().last().unwrap(),
        "No face lies across from that one: a wall is two parallel faces."
    );
    assert_eq!(h.prompt(), "Select a face of the wall:");
    h.session.key(crate::KeyAction::Escape);

    let mut h = wall();
    h.enter("WINDOW");
    h.click_world(p(4.0, 0.0));
    // Off the wall: asked again.
    h.enter("4,3");
    assert_eq!(
        h.log().last().unwrap(),
        "Put the window's centre on the wall."
    );
    assert_eq!(h.prompt(), "Specify the window's centre on the wall:");
    // Too near the end for the width: asked again, told what fits.
    h.enter("0.5,0.1");
    h.enter("1.5");
    assert_eq!(
        h.log().last().unwrap(),
        "Only 1 fits there: move the window away from the wall's end, or make it narrower."
    );
    assert_eq!(h.prompt(), "Specify window width <1.2>:");
    h.enter("0.8");
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(on(&h, WINDOWS).len(), 2);
    // A circle is not a face.
    let mut h = Harness::with_entities([cad_document::CircleEntity::new(p(0.0, 0.0), 5.0).into()])
        .in_unit(LengthUnit::Metres);
    h.enter("DOOR");
    h.click_world(p(5.0, 0.0));
    assert!(
        h.log()
            .last()
            .unwrap()
            .starts_with("Select a straight face of a wall")
    );
}

/// #566: the face across is found by the command, not picked, and what is on
/// a locked layer is not changed: the wall is refused, saying so. A farther
/// face, which would be another wall's, is not taken in its place.
#[test]
fn a_wall_whose_face_across_is_on_a_locked_layer_is_refused() {
    for command in ["WINDOW", "DOOR"] {
        let mut h = Harness::with_entities([
            LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into(),
            LineEntity::new(p(0.0, 0.6), p(10.0, 0.6)).into(),
        ])
        .in_unit(LengthUnit::Metres);
        h.enter_all(&["LAYER", "New", "A", "Set", "A", ""]);
        h.enter_all(&["LINE", "0,0.2", "10,0.2", ""]);
        h.enter_all(&["LAYER", "Set", "0", "Lock", "A", ""]);
        let before = h.entities();
        let revision = h.session.drawing().revision();
        h.enter(command);
        h.click_world(p(4.0, 0.0));
        assert_eq!(
            h.log().last().unwrap(),
            "The face across from that one is on the locked layer \"A\"."
        );
        assert_eq!(h.prompt(), "Select a face of the wall:");
        assert_eq!(h.session.drawing().revision(), revision);
        assert_eq!(h.entities(), before);
        h.escape();
        // Unlocked, it is the wall it was: both its faces are cut.
        h.enter_all(&["LAYER", "Unlock", "A", ""]);
        h.enter(command);
        h.click_world(p(4.0, 0.0));
        h.enter_all(&["4,0.1", "1"]);
        if command == "DOOR" {
            h.enter("4,-1");
        }
        assert_eq!(h.prompt(), "Command:");
        assert_eq!(on(&h, "A").len(), 2, "{command}: the face across in two");
        // The picked face in two, the farther line whole, and two jambs.
        assert_eq!(lines_on_layer_zero(&h).len(), 5, "{command}");
    }
}

/// A plan's exterior wall is a polyline (its outer face) and a line (the
/// room's side): a window cuts the polyline into pieces as it does lines.
#[test]
fn a_window_goes_through_a_generated_plans_exterior_wall() {
    let spec = Spec {
        terrain: Terrain {
            width: 12.0,
            depth: 20.0,
        },
        setbacks: Setbacks::default(),
        rooms: vec![
            Room::new("living", 25.0),
            Room::new("kitchen", 10.0),
            Room::new("bedroom", 12.0),
        ],
        adjacent: Vec::new(),
        exterior_wall: 0.25,
        interior_wall: 0.15,
        door: 0.9,
        max_circulation: 0.15,
        windows: None,
        storey_height: 2.8,
        building: cad_layout::Building::default(),
        seed: 0,
    };
    let layout = cad_layout::solve(&spec).unwrap();
    let mut h = Harness::new().in_unit(LengthUnit::Metres);
    h.enter_all(&["FLOORPLAN", "B", &spec.to_json(), "", ""]);
    assert!(h.log().last().unwrap().starts_with("Plan 1 drawn"));
    let outer_before = on(&h, EXTERIOR_WALLS).len();
    // The middle of the bedroom's longest outside wall, on the outer face.
    let room = &layout.rooms[2];
    let tolerance = cad_core::tolerance::LinearTolerance::DEFAULT.at_magnitude(20.0);
    let sides = room.rect.outside_sides(&layout.outline, tolerance);
    let (face, centre) = if sides[2] > 0.0 {
        let x = room.inner.x + room.inner.w / 2.0;
        (p(x, layout.footprint.y), p(x, room.rect.y))
    } else if sides[3] > 0.0 {
        let x = room.inner.x + room.inner.w / 2.0;
        (p(x, layout.footprint.top()), p(x, room.rect.top()))
    } else if sides[0] > 0.0 {
        let y = room.inner.y + room.inner.h / 2.0;
        (p(layout.footprint.x, y), p(room.rect.x, y))
    } else {
        let y = room.inner.y + room.inner.h / 2.0;
        (p(layout.footprint.right(), y), p(room.rect.right(), y))
    };
    h.enter("WINDOW");
    h.click_world(face);
    assert_eq!(h.prompt(), "Specify the window's centre on the wall:");
    h.enter(&format!("{},{}", centre.x, centre.y));
    h.enter("");
    assert_eq!(h.prompt(), "Command:");
    assert_eq!(on(&h, WINDOWS).len(), 2);
    // The outer face gained a piece, the room's side was cut in two, and
    // two jambs were added: four more on WALL-EXT.
    assert_eq!(on(&h, EXTERIOR_WALLS).len(), outer_before + 4);
    h.undo();
    assert_eq!(on(&h, EXTERIOR_WALLS).len(), outer_before);
}

/// A door through a plan's interior wall: its faces are two rooms' sides,
/// on WALL-INT; the leaf stands into the room the point is in.
#[test]
fn a_door_goes_through_a_generated_plans_interior_wall() {
    let spec = Spec {
        terrain: Terrain {
            width: 12.0,
            depth: 20.0,
        },
        setbacks: Setbacks::default(),
        rooms: vec![
            Room::new("living", 25.0),
            Room::new("kitchen", 10.0),
            Room::new("bedroom", 12.0),
        ],
        adjacent: Vec::new(),
        exterior_wall: 0.25,
        interior_wall: 0.15,
        door: 0.9,
        max_circulation: 0.15,
        windows: None,
        storey_height: 2.8,
        building: cad_layout::Building::default(),
        seed: 0,
    };
    let layout = cad_layout::solve(&spec).unwrap();
    let walls = cad_layout::walls(&spec, &layout);
    // The longest interior face: its middle is clear of the plan's doors
    // on one side or the other, and the face across is the next room's.
    let face = walls
        .interior
        .iter()
        .max_by(|a, b| {
            a.start
                .distance_to(a.end)
                .total_cmp(&b.start.distance_to(b.end))
        })
        .unwrap();
    assert!(face.start.distance_to(face.end) > 1.5);
    let middle = Point2::new(
        (face.start.x + face.end.x) / 2.0,
        (face.start.y + face.end.y) / 2.0,
    );
    let room = layout.rooms[face.room].inner;
    let inside = Point2::new(room.x + room.w / 2.0, room.y + room.h / 2.0);
    let mut h = Harness::new().in_unit(LengthUnit::Metres);
    h.enter_all(&["FLOORPLAN", "B", &spec.to_json(), "", ""]);
    let interior_before = on(&h, crate::floorplan::INTERIOR_WALLS).len();
    let doors_before = on(&h, DOORS).len();
    h.enter("DOOR");
    h.click_world(middle);
    assert_eq!(
        h.prompt(),
        "Specify the door's centre on the wall:",
        "{:?}",
        h.log()
    );
    h.enter(&format!("{},{}", middle.x, middle.y));
    h.enter("0.8");
    h.enter(&format!("{},{}", inside.x, inside.y));
    assert_eq!(h.prompt(), "Command:", "{:?}", h.log());
    assert_eq!(on(&h, DOORS).len(), doors_before + 2);
    // Both faces cut in two, and two jambs: four more on WALL-INT.
    assert_eq!(
        on(&h, crate::floorplan::INTERIOR_WALLS).len(),
        interior_before + 4
    );
    // The leaf stands into the room the point is in.
    let leaf = on(&h, DOORS)
        .into_iter()
        .filter_map(|e| match e {
            Entity::Polyline(p) => Some(p),
            _ => None,
        })
        .next_back()
        .unwrap();
    let tip = leaf.vertices[1];
    assert!(
        tip.x >= room.x - 1e-9
            && tip.x <= room.right() + 1e-9
            && tip.y >= room.y - 1e-9
            && tip.y <= room.top() + 1e-9,
        "{tip:?} in {room:?}"
    );
    h.undo();
    assert_eq!(on(&h, DOORS).len(), doors_before);
}

/// #385: a wall whose other face is a closed polyline running against the
/// picked face loses only the opening from it, as from a line: the
/// rectangle keeps 38.8 of its 40, not 1.2. And so for a DOOR, and for the
/// rectangle picked as the face.
#[test]
fn a_closed_face_running_the_other_way_loses_only_the_opening() {
    // The wall's own polylines, on its layer: a door draws its own.
    let polyline_length = |h: &Harness| -> f64 {
        on(h, "0")
            .iter()
            .filter_map(|entity| match entity {
                Entity::Polyline(polyline) => Some(polyline.path().length()),
                _ => None,
            })
            .sum()
    };
    let walls = || {
        Harness::with_entities([
            PolylineEntity::new(
                vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)],
                true,
            )
            .into(),
            LineEntity::new(p(9.0, 0.25), p(1.0, 0.25)).into(),
        ])
        .in_unit(LengthUnit::Metres)
    };
    // The opening's width is its default: 1.2 for a window, 0.9 for a door,
    // which also asks the side it opens into.
    for (command, pick, then, kept) in [
        ("WINDOW", p(5.0, 0.25), &["5,0.125", ""][..], 40.0 - 1.2),
        (
            "DOOR",
            p(5.0, 0.25),
            &["5,0.125", "", "5,5"][..],
            40.0 - 0.9,
        ),
        ("WINDOW", p(5.0, 0.0), &["5,0.125", ""][..], 40.0 - 1.2),
    ] {
        let mut h = walls();
        h.enter_all(&["ZOOM", "E", command]);
        h.click_world(pick);
        h.enter_all(then);
        let left = polyline_length(&h);
        assert!(
            (left - kept).abs() < 1e-9,
            "{command} picked at {pick:?}: the rectangle kept {left}, not {kept}: {:?}",
            h.log().last()
        );
    }
}

#[test]
fn an_opening_hands_a_cut_faces_constraints_to_the_pieces_that_have_them() {
    // #421: the face's far end is the far piece's now, so the return
    // wall coincident with it stays; the face's level stays on its first
    // piece.
    let mut h = Harness::with_entities([
        LineEntity::new(p(0.0, 0.0), p(10.0, 0.0)).into(),
        LineEntity::new(p(10.0, 0.2), p(0.0, 0.2)).into(),
        LineEntity::new(p(10.0, 0.0), p(10.0, -5.0)).into(),
    ])
    .in_unit(LengthUnit::Metres);
    h.enter_all(&["GCCOINCIDENT", "10,0", "10,0"]);
    h.enter("GCHORIZONTAL");
    h.click_world(p(2.0, 0.0));
    assert_eq!(h.session.drawing().constraints().len(), 2, "{:?}", h.log());
    h.enter("WINDOW");
    h.click_world(p(4.0, 0.0));
    h.enter_all(&["4,0.1", "1.5"]);
    let drawing = h.session.drawing();
    let face = |n: u64| {
        *drawing
            .entity(cad_core::EntityId::from_raw(n))
            .unwrap()
            .as_line()
            .unwrap()
    };
    assert_eq!(
        face(3),
        LineEntity::new(p(10.0, 0.0), p(10.0, -5.0)),
        "{:?}",
        h.log()
    );
    assert!((face(1).end.x - 3.25).abs() < 1e-9, "{:?}", face(1));
    let far = drawing
        .entities()
        .find_map(|(id, e)| {
            e.as_line()
                .is_some_and(|l| l.end == p(10.0, 0.0))
                .then_some(id)
        })
        .expect("the far piece of the face");
    let rows: Vec<_> = drawing
        .constraints()
        .iter()
        .map(|(_, c)| c.clone())
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].refers_to(far) && rows[0].refers_to(cad_core::EntityId::from_raw(3)));
    assert!(rows[1].refers_to(cad_core::EntityId::from_raw(1)));
    assert!(drawing.unsatisfied_constraints().is_empty());
}

/// #601: a wall drawn by WALLS takes a door whatever the drawing's unit,
/// and in none, where both take the numbers for millimetres.
#[test]
fn a_door_goes_in_a_wall_drawn_by_walls_in_every_unit_and_in_none() {
    for unit in std::iter::once(None).chain(LengthUnit::ALL.map(Some)) {
        let mut h = Harness::new();
        if let Some(unit) = unit {
            h = h.in_unit(unit);
        }
        // Units to the metre: a unitless drawing is in millimetres.
        let metre = LengthUnit::Metres.convert(1.0, unit.unwrap_or(LengthUnit::Millimetres));
        let at = |x: f64, y: f64| format!("{},{}", x * metre, y * metre);
        h.enter_all(&["WALLS", "", "0,0", &at(5.0, 0.0), "", "ZOOM", "E", "DOOR"]);
        h.click_world(p(2.0 * metre, 0.1 * metre));
        h.enter_all(&[&at(2.0, 0.0), "", &at(2.0, 1.0)]);
        assert_eq!(h.prompt(), "Command:", "{unit:?}: {:?}", h.log());
        let swing = on(&h, DOORS)
            .into_iter()
            .find_map(|e| match e {
                Entity::Arc(arc) => Some(arc.radius),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{unit:?}: no door: {:?}", h.log()));
        assert!((swing / metre - 0.9).abs() < 1e-9, "{unit:?}: {swing}");
    }
}
