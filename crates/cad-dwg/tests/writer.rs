//! The writer (ADR-0036 §4, #315): every DXF fixture, exported as a DWG
//! of this crate's, reads back as the same drawing, writes the same bytes
//! again, and is read by the independent reader with nothing lost.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use cad_core::{Point2, Vec2};
use cad_document::{
    BlockReferenceEntity, Drawing, Entity, LineEntity, SplineEntity, Transform, WipeoutEntity,
};
use cad_dwg::Version;

mod common;

/// The versions the writer writes.
const VERSIONS: [Version; 3] = [Version::R2000, Version::R2004, Version::R2007];

/// Every source in every version, named by both.
fn cases(sources: &[(String, Drawing)]) -> Vec<(Version, String, &Drawing)> {
    VERSIONS
        .iter()
        .flat_map(|version| {
            sources
                .iter()
                .map(move |(name, drawing)| (*version, format!("{name}.{}", version.id()), drawing))
        })
        .collect()
}
use common::{describe, root};

/// Every DXF fixture this project's reader takes, with its name.
fn sources() -> Vec<(String, Drawing)> {
    let dir = root().join("test-data/dxf/valid");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "dxf"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let bytes = fs::read(&path).unwrap();
            let import = cad_dxf::import(&bytes).ok()?;
            Some((name, import.drawing))
        })
        .collect()
}

/// The drawing as the exporter's walk leaves it: what a DWG is written
/// from, read back through the DXF of the same walk.
fn normalised(drawing: &Drawing) -> Drawing {
    cad_dxf::import(cad_dxf::export(drawing).as_bytes())
        .unwrap()
        .drawing
}

fn diff(a: &[String], b: &[String]) -> String {
    let mut out = String::new();
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            out.push_str(&format!("  line {i}:\n    ours: {x}\n    theirs: {y}\n"));
        }
    }
    if a.len() != b.len() {
        out.push_str(&format!(
            "  ours has {} lines, theirs {}\n",
            a.len(),
            b.len()
        ));
        for x in a.iter().skip(b.len()) {
            out.push_str(&format!("    ours only: {x}\n"));
        }
        for y in b.iter().skip(a.len()) {
            out.push_str(&format!("    theirs only: {y}\n"));
        }
    }
    out
}

/// Export → import → export is byte-identical, and the drawing read back
/// is the drawing written, for every fixture.
#[test]
fn every_fixture_round_trips_through_our_dwg_byte_for_byte() {
    let mut failures = Vec::new();
    let sources = sources();
    for (version, name, drawing) in cases(&sources) {
        let first = cad_dwg::export(drawing, version).unwrap_or_else(|e| panic!("{name}: {e}"));
        if Version::detect(&first) != Ok(version) {
            failures.push(format!("{name}: not a file of its version"));
        }
        let back = match cad_dwg::import(&first) {
            Ok(back) => back,
            Err(e) => {
                failures.push(format!("{name}: not read back: {e}"));
                continue;
            }
        };
        let kept = reported(drawing, version);
        let expected: Vec<String> = describe(&normalised(drawing))
            .into_iter()
            .map(without_fit_points)
            .filter(&kept)
            .collect();
        let got: Vec<String> = describe(&back.drawing)
            .into_iter()
            .map(without_fit_points)
            .filter(&kept)
            .collect();
        if got != expected {
            failures.push(format!(
                "{name}: the drawing read back differs\n{}",
                diff(&got, &expected)
            ));
        }
        let second = cad_dwg::export(&back.drawing, version).unwrap();
        if second != first {
            failures.push(format!(
                "{name}: the second export differs ({} vs {} bytes)",
                second.len(),
                first.len()
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// What an AC1015 file cannot hold: a spline is by its control points or
/// by its fit points (§20.4.40), so one with both keeps its control
/// points, which are its geometry, and its fit points are read back as
/// none. The lines are compared without them.
fn without_fit_points(line: String) -> String {
    match (line.find("fit: ["), line.find("] })")) {
        (Some(from), Some(to)) if from < to => format!("{}fit: [{}", &line[..from], &line[to..]),
        _ => line,
    }
}

/// What the independent reader cannot carry back into a DXF of its own,
/// by fixture and a substring of the lines it changes, dropped from both
/// sides: a difference of its DXF, not of this crate's DWG, each checked
/// against LibreDWG's reading of the same file.
const READER_LOSSES: &[(&str, &str)] = &[
    // acadrust's DXF gives every vertex a width of zero (40, 41), which
    // overrides the constant width (43) it also writes; LibreDWG reads
    // the constant width from our file.
    ("wide-polylines", "Polyline("),
    ("dropped-formatting", "_ARCHTICK"),
    ("multileaders", "_ARCHTICK"),
    ("multileader-scales", "_ARCHTICK"),
    ("ordinate-dimensions", "_ARCHTICK"),
    ("suppressed-dimension-text", "_ARCHTICK"),
    // acadrust's DXF says a viewport is off (68) whatever the status
    // flags (90) of our file say; LibreDWG's DXF says it is on.
    ("layouts", "Viewport("),
    // acadrust's DXF writes a caret bare, which a DXF reader takes with the
    // space after it for a caret alone: the text `^ I`. That acadrust reads
    // it whole from our DWG is `a_caret_is_itself_in_every_version`.
    (
        "caret-codes",
        "Text(TextEntity { insertion: Point2 { x: 0, y: 30 }",
    ),
];

/// Keeps the lines of what `export_losses` does not name for `drawing`: a
/// current multileader style it says is lost (#431) is not compared, nor
/// images it says are not written (ADR-0042 §4), and what it does not say
/// is lost is.
fn reported(drawing: &Drawing, version: Version) -> impl Fn(&String) -> bool {
    let losses = cad_dwg::export_losses(drawing, version);
    let style_lost = losses.iter().any(|loss| loss.contains("multileader style"));
    let images_lost = losses.iter().any(|loss| loss.contains("holds no images"));
    move |line: &String| {
        !(style_lost && line.starts_with("current multileader style"))
            && !(images_lost && line.starts_with("entity Image("))
    }
}

/// Keeps the lines no loss listed for `name` touches.
fn keeper(name: &str, losses: &[(&str, &str)]) -> impl Fn(&String) -> bool {
    let patterns: Vec<&str> = losses
        .iter()
        .filter(|(fixture, _)| name.contains(fixture))
        .map(|(_, pattern)| *pattern)
        .collect();
    move |line: &String| !patterns.iter().any(|pattern| line.contains(pattern))
}

/// `drawing` as our DWG of `version`, read by acadrust, written back by it
/// as a DXF, and read by ours: what an independent reader makes of it.
fn through_acadrust(drawing: &Drawing, version: Version) -> Result<Drawing, String> {
    let dwg = cad_dwg::export(drawing, version).map_err(|e| e.to_string())?;
    let document = acadrust::DwgReader::from_stream(Cursor::new(dwg))
        .read()
        .map_err(|e| format!("acadrust refuses it: {e}"))?;
    let dxf = acadrust::DxfWriter::new(&document)
        .write_to_vec()
        .map_err(|e| format!("acadrust cannot write it back: {e}"))?;
    cad_dxf::import(&dxf)
        .map(|import| by_fit_points(import.drawing))
        .map_err(|e| format!("acadrust's DXF is refused: {e}"))
}

/// Every spline that has fit points, as the spline through them. A DWG
/// spline is by its fit points or by its control points (§20.4.40), so one
/// that comes back with fit points was written by them alone; the control
/// points and knots beside them are acadrust's own interpolation, which its
/// DXF writer adds since 0.6.9, not something read from our file.
fn by_fit_points(mut drawing: Drawing) -> Drawing {
    let through: Vec<_> = drawing
        .entities()
        .filter_map(|(id, entity)| match entity {
            Entity::Spline(spline) if !spline.fit.is_empty() => {
                Some((id, SplineEntity::through(&spline.fit)?))
            }
            _ => None,
        })
        .collect();
    let mut tx = drawing.transaction();
    for (id, spline) in through {
        tx.replace(id, Entity::Spline(spline)).unwrap();
    }
    tx.commit();
    drawing
}

/// The independent reader reads every fixture's DWG, and the DXF it
/// writes of it makes the same drawing: nothing lost.
#[test]
fn acadrust_reads_our_output_with_nothing_lost() {
    let mut failures = Vec::new();
    let sources = sources();
    for (version, name, drawing) in cases(&sources) {
        let theirs = match through_acadrust(drawing, version) {
            Ok(theirs) => theirs,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let keep = keeper(&name, READER_LOSSES);
        let kept = reported(drawing, version);
        let expected: Vec<String> = describe(&normalised(drawing))
            .into_iter()
            .map(without_fit_points)
            .filter(&keep)
            .filter(&kept)
            .collect();
        let got: Vec<String> = describe(&theirs)
            .into_iter()
            .map(without_fit_points)
            .filter(&keep)
            .filter(&kept)
            .collect();
        if got != expected {
            failures.push(format!(
                "{name}: through acadrust differs\n{}",
                diff(&got, &expected)
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// #319: a spline drawn through points — its control data is what a
/// spline through them has — keeps its fit points in every version, and
/// nothing is reported lost; one whose control data is its own loses the
/// fit points it also carries, and the loss is named before the export.
#[test]
fn a_spline_through_points_keeps_them_and_one_with_control_data_of_its_own_is_reported() {
    let points = [
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 5.0),
        Point2::new(20.0, -3.0),
        Point2::new(35.0, 8.0),
    ];
    let through = SplineEntity::through(&points).unwrap();
    let mut own = through.clone();
    own.control[1] = Point2::new(11.0, 6.0);
    for version in VERSIONS {
        let drawing = Drawing::from_entities([Entity::Spline(through.clone())]);
        assert_eq!(
            cad_dwg::export_losses(&drawing, version),
            Vec::<String>::new()
        );
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        let (_, entity) = back.entities().next().expect("the spline");
        match entity {
            Entity::Spline(spline) => {
                assert_eq!(spline.fit, points, "{version:?}");
                assert_eq!(spline.control, through.control, "{version:?}");
            }
            other => panic!("{other:?}"),
        }

        let drawing = Drawing::from_entities([Entity::Spline(own.clone())]);
        let losses = cad_dwg::export_losses(&drawing, version);
        assert_eq!(losses.len(), 1, "{losses:?}");
        assert!(
            losses[0].starts_with("1 spline with control points of their own"),
            "{losses:?}"
        );
        let back = cad_dwg::import(&cad_dwg::export(&drawing, version).unwrap())
            .unwrap()
            .drawing;
        let (_, entity) = back.entities().next().expect("the spline");
        match entity {
            Entity::Spline(spline) => {
                assert!(spline.fit.is_empty(), "{version:?}");
                assert_eq!(spline.control, own.control, "{version:?}");
            }
            other => panic!("{other:?}"),
        }
    }
}

/// #639: a spline through points that has been moved, turned, and scaled
/// still holds its fit points. Its control points and fit points are each
/// transformed on their own, so the spline through the fit points differs
/// from the control points in the last digits; that is the same spline.
#[test]
fn a_moved_turned_and_scaled_spline_keeps_its_fit_points() {
    let points = [
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 5.0),
        Point2::new(20.0, -3.0),
        Point2::new(35.0, 8.0),
    ];
    let mut spline = Entity::Spline(SplineEntity::through(&points).unwrap());
    let steps = [
        Transform::translation(Vec2::new(13.0, 7.0)),
        Transform::rotation(Point2::new(13.0, 7.0), 37.0),
        Transform::scaling(Point2::new(13.0, 7.0), 2.5).unwrap(),
    ];
    for step in &steps {
        spline = spline.transformed(step);
    }
    let Entity::Spline(moved) = &spline else {
        unreachable!()
    };
    assert_eq!(moved.fit.len(), 4);
    for version in VERSIONS {
        let drawing = Drawing::from_entities([spline.clone()]);
        assert_eq!(
            cad_dwg::export_losses(&drawing, version),
            Vec::<String>::new(),
            "{version:?}"
        );
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        let (_, entity) = back.entities().next().expect("the spline");
        match entity {
            Entity::Spline(spline) => assert_eq!(spline.fit.len(), 4, "{version:?}"),
            other => panic!("{other:?}"),
        }
    }
}

/// #431: the writer carries no current multileader style, so one but
/// Standard is named before the save, and the file opens with Standard.
#[test]
fn a_current_multileader_style_a_dwg_cannot_hold_is_named_before_the_save() {
    use cad_document::{MLeaderStyle, MLeaderStyleId};
    let mut drawing = Drawing::new();
    for version in VERSIONS {
        assert!(
            cad_dwg::export_losses(&drawing, version).is_empty(),
            "{version:?}"
        );
    }
    let mut tx = drawing.transaction();
    let notes = tx
        .add_mleader_style(MLeaderStyle::named("Notes ML"))
        .unwrap();
    tx.set_current_mleader_style(notes).unwrap();
    tx.commit();
    for version in VERSIONS {
        let losses = cad_dwg::export_losses(&drawing, version);
        assert_eq!(losses.len(), 1, "{version:?}: {losses:?}");
        assert!(losses[0].contains("\"Notes ML\""), "{losses:?}");
        let back = cad_dwg::import(&cad_dwg::export(&drawing, version).unwrap())
            .unwrap()
            .drawing;
        assert_eq!(
            back.settings().current_mleader_style,
            MLeaderStyleId::FIRST,
            "{version:?}: as said"
        );
    }
}

/// #637: a caret is a caret in a DWG, whose strings have no codes for
/// control characters as a DXF's have: written as it is and read so,
/// whatever follows it.
#[test]
fn a_caret_is_itself_in_every_version() {
    use cad_document::{Entity, MTextEntity, TextEntity};
    let words = "x^2 ^I ^ I ^J ^";
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    tx.insert(TextEntity::new(Point2::ORIGIN, 2.5, 0.0, words))
        .unwrap();
    let at = Point2::new(0.0, 10.0);
    tx.insert(MTextEntity::new(at, 60.0, 2.5, 0.0, words.to_owned()))
        .unwrap();
    tx.commit();
    for version in VERSIONS {
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        let read: Vec<&str> = back
            .entities()
            .map(|(_, entity)| match entity {
                Entity::Text(text) => text.content.as_str(),
                Entity::MText(text) => text.content.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(read, [words, words], "{version:?}");
        let theirs = acadrust::DwgReader::from_stream(Cursor::new(bytes)).read();
        let theirs: Vec<String> = theirs
            .unwrap()
            .entities()
            .filter_map(|entity| match entity {
                acadrust::EntityType::Text(text) => Some(text.value.clone()),
                acadrust::EntityType::MText(text) => Some(text.value.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(theirs, [words, words], "{version:?} by acadrust");
    }
}

/// #428: names and text outside ASCII come back as they were from our own
/// DWG in every version — a layer, a text style, a block, a layout, and a
/// text holding a character Windows-1252 has, one it does not, one beyond
/// the first 65,536, and a literal `\U+` — with nothing reported.
#[test]
fn non_ascii_names_and_text_round_trip_in_every_version() {
    use cad_document::{
        Block, BlockReferenceEntity, Entity, EntityRecord, Layer, Layout, LineEntity, Properties,
        TextEntity, TextStyle,
    };
    let p = Point2::new;
    let content = "Größe ⌀ 5 — 𝄞 \\U+0041";
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let walls = tx.add_layer(Layer::named("Wände")).unwrap();
    let style = tx.add_text_style(TextStyle::named("Ação")).unwrap();
    let door = tx
        .define_block(Block::new(
            "Tür",
            p(0.0, 0.0),
            vec![EntityRecord::new(
                Entity::Line(LineEntity::new(p(0.0, 0.0), p(1.0, 0.0))),
                Properties::default(),
            )],
        ))
        .unwrap();
    tx.add_layout(Layout::named("Sheet A1 ü")).unwrap();
    let on_walls = Properties {
        layer: walls,
        ..Properties::default()
    };
    let mut text = TextEntity::new(p(0.0, 0.0), 2.5, 0.0, content);
    text.style = style;
    tx.insert_with(Entity::Text(text), on_walls).unwrap();
    tx.insert_with(
        Entity::BlockRef(BlockReferenceEntity::new(door, p(10.0, 0.0), 1.0, 0.0)),
        on_walls,
    )
    .unwrap();
    tx.commit();

    // What a reader holds: the names in four tables, and the one text.
    let held = |back: &Drawing, by: &str, content: &str| {
        let layers: Vec<&str> = back.layers().iter().map(|(_, l)| l.name.as_str()).collect();
        assert!(layers.contains(&"Wände"), "{by}: {layers:?}");
        assert!(back.text_styles().find("Ação").is_some(), "{by}");
        assert!(back.blocks().find("Tür").is_some(), "{by}");
        assert!(
            back.layouts().iter().any(|(_, l)| l.name == "Sheet A1 ü"),
            "{by}"
        );
        let texts: Vec<&str> = back
            .entities()
            .filter_map(|(_, e)| match e {
                Entity::Text(t) => Some(t.content.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, [content], "{by}");
    };
    for version in VERSIONS {
        assert_eq!(
            cad_dwg::export_losses(&drawing, version),
            Vec::<String>::new(),
            "{version:?}"
        );
        // An independent reader reads the same names and text (#428).
        let theirs = through_acadrust(&drawing, version).unwrap_or_else(|e| panic!("{e}"));
        // acadrust's DXF writes a literal `\U+` as it is, which a DXF
        // reader then decodes: the text is compared up to it.
        let before_the_literal = content.trim_end_matches("\\U+0041");
        let theirs_text = theirs
            .entities()
            .find_map(|(_, e)| match e {
                Entity::Text(t) => Some(t.content.clone()),
                _ => None,
            })
            .expect("the text");
        assert!(
            theirs_text.starts_with(before_the_literal),
            "{version:?} through acadrust: {theirs_text:?}"
        );
        held(
            &theirs,
            &format!("{version:?} through acadrust"),
            &theirs_text,
        );
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let import = cad_dwg::import(&bytes).unwrap();
        let back = &import.drawing;
        held(back, &format!("{version:?}"), content);
        let names = |rows: Vec<&str>| rows.into_iter().map(str::to_owned).collect::<Vec<_>>();
        assert!(
            names(back.layers().iter().map(|(_, l)| l.name.as_str()).collect())
                .contains(&"Wände".to_owned()),
            "{version:?}: {:?}",
            import.report
        );
        assert!(back.text_styles().find("Ação").is_some(), "{version:?}");
        assert!(back.blocks().find("Tür").is_some(), "{version:?}");
        assert!(
            back.layouts().iter().any(|(_, l)| l.name == "Sheet A1 ü"),
            "{version:?}"
        );
        let texts: Vec<&TextEntity> = back
            .entities()
            .filter_map(|(_, e)| match e {
                Entity::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1, "{version:?}");
        assert_eq!(texts[0].content, content, "{version:?}");
        assert_eq!(
            back.entities()
                .filter(|(_, e)| matches!(e, Entity::BlockRef(_)))
                .count(),
            1,
            "{version:?}: the reference to Tür"
        );
        let said = import.report.summary();
        assert!(
            !said
                .iter()
                .any(|line| line.contains("Not imported") || line.contains("dropped")),
            "{version:?}: {said:?}"
        );
    }
}

/// #432: points with the default style reopen from our DWG without a word
/// about a size relative to the screen, which the drawing never had: the
/// size is written whatever it is, and the header does not fall back to
/// the format's 0.
#[test]
fn points_with_the_default_style_reopen_without_a_false_warning() {
    use cad_document::{Entity, PointEntity, PointStyle};
    let drawing = Drawing::from_entities([Entity::Point(PointEntity::new(Point2::new(1.0, 2.0)))]);
    assert_eq!(drawing.settings().point_style, PointStyle::default());
    for version in VERSIONS {
        let import = cad_dwg::import(&cad_dwg::export(&drawing, version).unwrap()).unwrap();
        let said = import.report.summary();
        assert!(
            !said
                .iter()
                .any(|line| line.contains("relative to the screen")),
            "{version:?}: {said:?}"
        );
        assert_eq!(
            import.drawing.settings().point_style,
            PointStyle::default(),
            "{version:?}"
        );
    }
}

/// #430: a line break a DWG's length-counted text holds is read as a space,
/// as a DXF's is, and reported; the DXF saved from the drawing it opens
/// reads, and saves again as it was.
#[test]
fn a_line_break_in_dwg_text_keeps_the_dxf_saved_from_it_readable() {
    use cad_document::{Entity, TextEntity};
    let drawing = Drawing::from_entities([Entity::Text(TextEntity::new(
        Point2::new(0.0, 0.0),
        1.0,
        0.0,
        "first\nsecond",
    ))]);
    let content = |drawing: &Drawing| {
        drawing
            .entities()
            .find_map(|(_, e)| match e {
                Entity::Text(t) => Some(t.content.clone()),
                _ => None,
            })
            .expect("the text")
    };
    for version in VERSIONS {
        let opened = cad_dwg::import(&cad_dwg::export(&drawing, version).unwrap()).unwrap();
        assert_eq!(content(&opened.drawing), "first second", "{version:?}");
        assert_eq!(opened.report.with_dropped_properties, 1, "{version:?}");
        let saved = cad_dxf::export_bytes(&opened.drawing);
        let reopened = cad_dxf::import(&saved)
            .unwrap_or_else(|e| panic!("{version:?}: the DXF saved from it is refused: {e}"));
        assert_eq!(content(&reopened.drawing), "first second", "{version:?}");
        assert_eq!(
            cad_dxf::export_bytes(&reopened.drawing),
            saved,
            "{version:?}: saved again, the same file"
        );
    }
}

/// #429: a multileader read from a DWG keeps its colour and lineweight,
/// stays in its group, and leaves its space's draw order as it was — its
/// common groups go before its subclass marker, where a file has them.
#[test]
fn a_multileader_keeps_its_properties_group_and_space_s_draw_order() {
    use cad_document::{
        Color, Entity, Group, LineEntity, Lineweight, MLeaderContent, MLeaderEntity, Properties,
        WipeoutEntity,
    };
    let p = Point2::new;
    let mut drawing = Drawing::new();
    let mut tx = drawing.transaction();
    let line = tx
        .insert(LineEntity::new(p(0.0, 0.0), p(100.0, 0.0)))
        .unwrap();
    let red = Properties {
        color: Color::Index(1),
        lineweight: Lineweight::Hundredths(50),
        ..Properties::default()
    };
    let leader = tx
        .insert_with(
            Entity::MLeader(MLeaderEntity::new(
                p(10.0, 0.0),
                p(30.0, 20.0),
                MLeaderContent::Text("Note".into()),
            )),
            red,
        )
        .unwrap();
    tx.insert_on_top(WipeoutEntity::new(vec![p(40.0, -5.0), p(60.0, -5.0), p(50.0, 5.0)]).unwrap())
        .unwrap();
    tx.add_group(Group::named("G", vec![line, leader])).unwrap();
    tx.commit();

    // Each entity's kind, tier, colour, and lineweight; the group's kinds.
    let described = |drawing: &Drawing| {
        let entities: Vec<(String, i16, Color, Lineweight)> = drawing
            .records()
            .map(|(_, r)| {
                (
                    r.entity.kind_name().to_owned(),
                    r.order,
                    r.properties.color,
                    r.properties.lineweight,
                )
            })
            .collect();
        let groups: Vec<(String, Vec<String>)> = drawing
            .groups()
            .iter()
            .map(|(_, g)| {
                let mut kinds: Vec<String> = g
                    .members
                    .iter()
                    .filter_map(|id| drawing.entity(*id))
                    .map(|e| e.kind_name().to_owned())
                    .collect();
                kinds.sort();
                (g.name.clone(), kinds)
            })
            .collect();
        (entities, groups)
    };
    let expected = described(&drawing);
    assert_eq!(expected.0[1].2, Color::Index(1), "{expected:?}");
    assert_eq!(expected.0[2].1, 1, "the wipeout on top");
    for version in VERSIONS {
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        assert_eq!(described(&back), expected, "{version:?}");
    }
}

/// #631: a DWG has no viewport numbers, and a file of ours says all the same
/// which is the paper's own. The window after it is kept, even one that lies
/// over the whole sheet and shows the model at itself, as `SHEETLAYOUT` makes
/// at 1:1.
#[test]
fn a_window_that_shows_the_model_at_itself_is_kept_in_every_version() {
    use cad_core::Point2;
    use cad_document::{Layout, LineEntity, ViewportEntity};
    let mut drawing = Drawing::from_entities([Entity::Line(LineEntity::new(
        Point2::new(0.0, 0.0),
        Point2::new(100.0, 0.0),
    ))]);
    let center = Point2::new(210.0, 148.5);
    let window = ViewportEntity::new(center, 420.0, 297.0, center, 1.0);
    let mut tx = drawing.transaction();
    let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
    tx.insert_in(sheet, window).unwrap();
    tx.commit();
    for version in VERSIONS {
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        let (id, _) = back
            .layouts()
            .iter()
            .find(|(_, row)| row.name == "Sheet")
            .unwrap();
        let shown: Vec<&Entity> = back.shown_in(id).map(|(_, entity)| entity).collect();
        assert_eq!(shown, [&Entity::Viewport(window)], "{version:?}");
    }
}

/// #631: an R2000 file says which viewport is the paper's own as AutoCAD's
/// does, in the viewport entity headers of the paper last on screen: one of
/// no viewport, then the paper's own, named 1, then the windows, named
/// nothing. A drawing with no layout has a paper's own there too, and another
/// sheet, whose first viewport is its own and looks it, is not there.
#[test]
fn an_r2000_file_names_its_papers_own_viewport() {
    use cad_core::Point2;
    use cad_document::{Layout, ViewportEntity};
    use cad_dwg::objects::types;
    let headers = |drawing: &Drawing| -> Vec<String> {
        let bytes = cad_dwg::export(drawing, Version::R2000).unwrap();
        let file = cad_dwg::File::open(&bytes).unwrap();
        let mut names = Vec::new();
        for object in file.objects().map(Result::unwrap) {
            if object.type_code == types::VIEWPORT_ENTITY_HEADER {
                let (_, mut streams) = file.open_object(&object).unwrap();
                file.object_common(&mut streams, &object).unwrap();
                names.push(streams.text(file.limits()).unwrap());
            }
        }
        names
    };
    let mut drawing = Drawing::default();
    assert_eq!(headers(&drawing), ["", "1"]);
    let mut tx = drawing.transaction();
    let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
    for x in [100.0, 200.0] {
        let center = Point2::new(x, 100.0);
        let window = ViewportEntity::new(center, 80.0, 60.0, Point2::ORIGIN, 1.0);
        tx.insert_in(sheet, window).unwrap();
    }
    tx.commit();
    assert_eq!(headers(&drawing), ["", "1", "", ""]);
    let mut tx = drawing.transaction();
    let other = tx.add_layout(Layout::named("Other")).unwrap();
    let window = ViewportEntity::new(Point2::ORIGIN, 80.0, 60.0, Point2::ORIGIN, 1.0);
    tx.insert_in(other, window).unwrap();
    tx.commit();
    assert_eq!(headers(&drawing), ["", "1", "", ""]);
}

/// #631: the table of an R2000 file's viewport headers says how many it lists
/// in sixteen bits. As many as fit are all there to another reader, which
/// goes by that table; one more is refused rather than counted wrong.
#[test]
fn an_r2000_file_lists_as_many_viewport_headers_as_it_can_count_and_no_more() {
    use cad_core::Point2;
    use cad_document::{Layout, ViewportEntity};
    let mut drawing = Drawing::default();
    let mut tx = drawing.transaction();
    let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
    let window = ViewportEntity::new(Point2::ORIGIN, 80.0, 60.0, Point2::ORIGIN, 1.0);
    tx.insert_in(sheet, window).unwrap();
    tx.commit();
    let mut records = cad_dxf::export_records(&drawing);
    let window = records.iter().rposition(|r| r.kind == "VIEWPORT").unwrap();
    // The table lists a header of no viewport, the paper's own, and this one.
    let more: Vec<_> = (3..32_767)
        .map(|n| with_handle(&records[window], 0xF_0000 + n))
        .collect();
    records.splice(window..window, more);
    let bytes = cad_dwg::write_records(&records, Version::R2000).unwrap();
    let read = acadrust::DwgReader::from_stream(Cursor::new(bytes))
        .read()
        .unwrap();
    let listed = &read.vx_control_entries;
    assert_eq!(listed.len(), 32_767);
    let first = listed[0].value();
    let mut in_order = (first..).zip(listed);
    assert!(in_order.all(|(at, header)| header.value() == at));

    records.insert(window, with_handle(&records[window], 0xF_FFFF));
    let error = cad_dwg::write_records(&records, Version::R2000).unwrap_err();
    assert_eq!(error.kind, "VIEWPORT", "{error}");
}

/// A record like another, under a handle of its own.
fn with_handle(record: &cad_dxf::Record, handle: i64) -> cad_dxf::Record {
    let mut record = record.clone();
    let own = record.groups.iter_mut().find(|(code, _)| *code == 5);
    own.unwrap().1 = format!("{handle:X}");
    record
}

/// A page of objects that repeats, far back, more than nine bytes of itself
/// is decompressed by acadrust to the bytes this crate's reader makes of it:
/// 299 linetypes more than a new drawing has fill pages with such runs. An
/// R2004 match is coded otherwise than §4.7 says, and a reader and a writer
/// that share a mistake agree with each other.
#[test]
fn acadrust_decompresses_a_large_r2004_objects_section_to_the_same_bytes() {
    let mut records = cad_dxf::export_records(&Drawing::default());
    let last = records.iter().rposition(|r| r.kind == "LTYPE").unwrap();
    let more: Vec<_> = (0..299)
        .map(|n| {
            let mut row = with_handle(&records[last], 0xF_0000 + n);
            let name = row.groups.iter_mut().find(|(code, _)| *code == 2);
            name.unwrap().1 = format!("ROW{n}");
            row
        })
        .collect();
    records.splice(last + 1..last + 1, more);
    let bytes = cad_dwg::write_records(&records, Version::R2004).unwrap();

    let file = cad_dwg::File::open(&bytes).unwrap();
    let ours = file.object_bytes();
    assert!(ours.len() > 0x7400, "more than a page of objects");
    assert!(file.objects().all(|object| object.unwrap().crc_matches));

    let mut reader = acadrust::DwgReader::from_stream(Cursor::new(&bytes));
    let info = reader.read_file_header().unwrap();
    let theirs = reader
        .get_section_buffer("AcDb:AcDbObjects", &info)
        .unwrap();
    let differs = ours.iter().zip(&theirs).position(|(a, b)| a != b);
    assert_eq!(differs, None, "the first byte read differently");
    assert!(theirs.len() >= ours.len());
}

/// ADR-0042 §4: this writer does not carry images yet. A drawing with one
/// is written without it — the file still opens — and the loss is named
/// before the export.
#[test]
fn an_image_is_named_lost_and_left_out_of_a_dwg() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/dxf/valid/image-embedded.dxf"
    );
    let drawing = cad_dxf::import(&std::fs::read(path).unwrap())
        .unwrap()
        .drawing;
    let losses = cad_dwg::export_losses(&drawing, Version::R2000);
    assert!(
        losses
            .iter()
            .any(|loss| loss.starts_with("1 image is not written")),
        "{losses:?}"
    );
    let dwg = cad_dwg::export(&drawing, Version::R2000).unwrap();
    let back = cad_dwg::import(&dwg).unwrap().drawing;
    assert!(back.image_defs().is_empty());
    assert!(
        !back
            .entities()
            .any(|(_, e)| matches!(e, cad_document::Entity::Image(_)))
    );
    assert_eq!(back.len(), drawing.len() - 1, "everything but the image");
}

/// The drawing with everything it holds put in a block `B` instead, placed
/// once.
fn in_a_block(mut drawing: Drawing) -> Drawing {
    let (ids, records): (Vec<_>, Vec<_>) = drawing
        .records()
        .map(|(id, record)| (id, record.clone()))
        .unzip();
    let mut tx = drawing.transaction();
    let block = tx
        .define_block(cad_document::Block::new("B", Point2::ORIGIN, records))
        .unwrap();
    for id in ids {
        tx.remove(id).unwrap();
    }
    tx.insert(BlockReferenceEntity::new(block, Point2::ORIGIN, 1.0, 0.0))
        .unwrap();
    tx.commit();
    drawing
}

fn block_kinds(drawing: &Drawing) -> Vec<&'static str> {
    let (_, block) = drawing
        .blocks()
        .iter()
        .find(|(_, b)| b.name == "B")
        .unwrap();
    block
        .entities
        .iter()
        .map(|record| record.entity.kind_name())
        .collect()
}

/// #626: the class a wipeout needs is written for one in a block too.
#[test]
fn a_wipeout_in_a_block_is_written_in_every_version() {
    let corners = [(2.0, 0.0), (8.0, 0.0), (8.0, 10.0), (2.0, 10.0)];
    let corners = corners.map(|(x, y)| Point2::new(x, y)).to_vec();
    let drawing = in_a_block(Drawing::from_entities([
        Entity::Line(LineEntity::new(
            Point2::new(0.0, 5.0),
            Point2::new(10.0, 5.0),
        )),
        Entity::Wipeout(WipeoutEntity::new(corners).unwrap()),
    ]));
    let expected = block_kinds(&drawing);
    let dxf = cad_dxf::export(&drawing);
    assert!(dxf.contains("  0\nCLASS\n  1\nWIPEOUT\n"));
    assert!(dxf.contains("  0\nWIPEOUTVARIABLES\n"));
    assert_eq!(block_kinds(&normalised(&drawing)), expected);
    for version in VERSIONS {
        assert!(cad_dwg::export_losses(&drawing, version).is_empty());
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        assert_eq!(block_kinds(&back), expected, "{version:?}");
        let theirs = through_acadrust(&drawing, version).unwrap();
        assert_eq!(block_kinds(&theirs), expected, "{version:?}");
    }
}

/// #627: what a DWG loses of a block is named before the save, as what it
/// loses of the model is.
#[test]
fn an_image_and_a_fitted_spline_in_a_block_are_named_lost() {
    let path = root().join("test-data/dxf/valid/image-embedded.dxf");
    let mut drawing = cad_dxf::import(&fs::read(path).unwrap()).unwrap().drawing;
    let mut spline = SplineEntity::through(&[
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 5.0),
        Point2::new(20.0, -3.0),
    ])
    .unwrap();
    spline.control[1] = Point2::new(11.0, 6.0);
    let mut tx = drawing.transaction();
    tx.insert(Entity::Spline(spline)).unwrap();
    tx.commit();
    let drawing = in_a_block(drawing);
    for version in VERSIONS {
        let losses = cad_dwg::export_losses(&drawing, version);
        for named in [
            "1 spline with control points of their own",
            "1 image is not written",
        ] {
            assert!(
                losses.iter().any(|loss| loss.starts_with(named)),
                "{losses:?}"
            );
        }
        let bytes = cad_dwg::export(&drawing, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        assert!(!block_kinds(&back).contains(&"Image"), "{version:?}");
    }
}

/// The handles the control object under `control` lists in a file, read by
/// acadrust from the object itself. `DwgReader::read` proves nothing of it:
/// it finds the rows of these tables by their type.
fn listed_by_control(dwg: Vec<u8>, version: Version, control: u64) -> Vec<u64> {
    use acadrust::io::dwg::dwg_stream_readers::handle_reader::read_handles;
    use acadrust::io::dwg::dwg_stream_readers::object_reader::{DwgObjectReader, tables};
    let mut file = acadrust::DwgReader::from_stream(Cursor::new(dwg));
    let info = file.read_file_header().unwrap();
    let map = read_handles(&file.get_section_buffer("AcDb:Handles", &info).unwrap()).unwrap();
    let objects = file.get_section_buffer("AcDb:AcDbObjects", &info).unwrap();
    let version = acadrust::DxfVersion::parse(version.id()).unwrap();
    let reader = DwgObjectReader::new(objects, version, Default::default()).unwrap();
    // R2000's offsets are the file's, not the section's.
    let at = usize::try_from(map[&control] - info.objects_base_offset).unwrap();
    let (type_code, mut record) = reader.read_record_at(at).unwrap();
    reader.read_common_non_entity_data(&mut record, type_code);
    let read = tables::read_table_control(&mut record);
    assert_eq!(read.entry_count as usize, read.entry_handles.len());
    read.entry_handles
}

/// A table of more than 255 rows is listed whole by its control object, in
/// every version: its count is a bit long, and a bit short is coded otherwise
/// from 256 on. The rows go in as records, under names and handles of their
/// own.
#[test]
fn a_table_of_more_than_255_rows_is_listed_whole_in_every_version() {
    let drawn = cad_dxf::export_records(&Drawing::default());
    let handle_of = |record: &cad_dxf::Record| {
        let own = record.groups.iter().find(|(c, _)| matches!(c, 5 | 105));
        u64::from_str_radix(&own.unwrap().1, 16).unwrap()
    };
    // The linetype control counts ByBlock and ByLayer apart.
    let counted = |record: &cad_dxf::Record| {
        !record
            .groups
            .iter()
            .any(|(c, name)| *c == 2 && ["BYBLOCK", "BYLAYER"].contains(&&*name.to_uppercase()))
    };
    for table in ["LTYPE", "VPORT", "APPID", "DIMSTYLE"] {
        let head = |r: &&cad_dxf::Record| r.kind == "TABLE" && r.groups[0].1 == table;
        let control = handle_of(drawn.iter().find(head).unwrap());
        for count in [255, 256, 300] {
            let mut records = drawn.clone();
            let last = records.iter().rposition(|r| r.kind == table).unwrap();
            let own = records.iter().filter(|r| r.kind == table && counted(r));
            let more: Vec<_> = (own.count()..count)
                .map(|n| {
                    let mut row = drawn[last].clone();
                    for (code, value) in &mut row.groups {
                        match code {
                            2 => *value = format!("ROW{n}"),
                            5 | 105 => *value = format!("{:X}", 0xF_0000 + n),
                            _ => {}
                        }
                    }
                    row
                })
                .collect();
            records.splice(last + 1..last + 1, more);
            let rows: Vec<u64> = records
                .iter()
                .filter(|r| r.kind == table && counted(r))
                .map(handle_of)
                .collect();
            assert_eq!(rows.len(), count);
            for version in VERSIONS {
                let bytes = cad_dwg::write_records(&records, version).unwrap();
                let listed = listed_by_control(bytes, version, control);
                assert!(
                    listed == rows,
                    "{version:?} {table}: {count} rows, {} listed",
                    listed.len()
                );
            }
        }
    }
}
