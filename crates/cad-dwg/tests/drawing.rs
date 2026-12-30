//! The drawing a DWG fixture makes is the drawing its DXF source makes
//! (ADR-0036 §2, #313): entity by entity, property by property, table row
//! by table row, in all three versions.

use std::fs;

use cad_document::{Drawing, Entity};

mod common;
use common::{describe, pairs, root};

/// What the independent writer cannot carry into a version, by fixture
/// and a substring of the lines it changes, dropped from both sides: a
/// loss of the fixture's making, not of this crate's reading.
const WRITER_LOSSES: &[(&str, &str)] = &[
    // AC1015 holds no true colour: the writer picks its own nearest index.
    ("ezdxf-r2010-true-colour.AC1015", "Index(13"),
    // AC1015 predates multileaders: the writer defines no MLEADERSTYLE
    // class there, so every style is lost — a drawing's `Standard` comes
    // back with the defaults — and a multileader falls back to it.
    (".AC1015", "multileader style"),
    ("ezdxf-r2010-multileaders.AC1015", "MLeader("),
    ("ezdxf-r2010-multileaders.AC1015", "With 2 layers,"),
    // The writer does not say which viewport is a paper's own (#631), so
    // each paper keeps it:
    // `a_sheet_saved_with_a_window_active_opens_with_its_windows_alone`.
    ("ezdxf-r2010-layouts", "entity Viewport("),
    ("ezdxf-r2010-layouts", " viewport"),
    // The writer leaves a style's block scale at 1 (LibreDWG reads the
    // same), so the Balloon style's 1.5 is the DXF's alone.
    ("ezdxf-r2010-multileaders", "name: \"Balloon\""),
    // A DWG holds no current multileader style (#431): "Callout" is the
    // DXF's alone.
    ("ezdxf-r2010-multileaders", "current multileader style"),
    // The backgrounds the generator gives these texts, which their source
    // has none of, are reported.
    ("ezdxf-r2010-mtext.autocad", "(MTEXT background)"),
    // So is the colour book colour it gives the line that is green there:
    // `a_colour_book_colour_is_its_own_and_reported` holds what it opens as.
    (
        "ezdxf-r2010-mixed-content.autocad",
        "end: Point2 { x: 6, y: 6 }",
    ),
    (
        "ezdxf-r2010-mixed-content.autocad",
        "Properties the drawing cannot hold were dropped from 1 entity.",
    ),
    // The generator hands the writer the source as this project reads it,
    // and before #641 it read every layer as plotted: ezdxf's Defpoints,
    // which is not, is in the fixtures of that time.
    // `a_layer_that_is_not_plotted_is_read_in_every_version`.
    ("ezdxf-", "layer Defpoints "),
];

#[test]
fn every_fixture_makes_the_drawing_its_dxf_source_makes() {
    let mut failures = Vec::new();
    for (name, dwg, dxf) in pairs() {
        let from_dwg = cad_dwg::import(&dwg).unwrap_or_else(|e| panic!("{name}: {e}"));
        // The drawing the fixture was written from: the source as this
        // project reads it, written back and read again, which is what
        // the generator handed the independent writer (see
        // `examples/fixtures.rs`).
        let source = cad_dxf::import(&dxf).unwrap();
        let normalised = cad_dxf::export(&source.drawing);
        let from_dxf = cad_dxf::import(normalised.as_bytes()).unwrap();
        let losses: Vec<&str> = WRITER_LOSSES
            .iter()
            .filter(|(fixture, _)| name.contains(fixture))
            .map(|(_, pattern)| *pattern)
            .collect();
        let keep = |line: &String| !losses.iter().any(|pattern| line.contains(pattern));
        let a: Vec<String> = describe(&from_dwg.drawing)
            .into_iter()
            .filter(keep)
            .collect();
        let b: Vec<String> = describe(&from_dxf.drawing)
            .into_iter()
            .filter(keep)
            .collect();
        if a != b {
            let mut diff = String::new();
            for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                if x != y {
                    diff.push_str(&format!("  line {i}:\n    dwg: {x}\n    dxf: {y}\n"));
                }
            }
            if a.len() != b.len() {
                diff.push_str(&format!("  dwg has {} lines, dxf {}\n", a.len(), b.len()));
                for x in a.iter().skip(b.len()) {
                    diff.push_str(&format!("    dwg only: {x}\n"));
                }
                for y in b.iter().skip(a.len()) {
                    diff.push_str(&format!("    dxf only: {y}\n"));
                }
            }
            failures.push(format!("{name}:\n{diff}"));
        }
        let report_a: Vec<String> = from_dwg.report.summary().into_iter().filter(keep).collect();
        let report_b: Vec<String> = from_dxf.report.summary().into_iter().filter(keep).collect();
        if report_a != report_b {
            failures.push(format!(
                "{name}: report differs\n    dwg: {report_a:?}\n    dxf: {report_b:?}\n"
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// #631: version 0.4.0 wrote no viewport for the paper itself, and a DWG
/// has no numbers to say so. A sheet it read from another program's file,
/// saved with one window that shows the model at itself, at 1:1, opens with
/// that window: nothing in the file says it is the paper's own.
#[test]
fn a_window_an_earlier_version_wrote_at_itself_is_still_a_window() {
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("cadslate-0.4.0-window-at-itself.{version}.dwg");
        let bytes = fs::read(root().join("test-data/dwg/valid").join(&name)).unwrap();
        let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(import.report.viewports, 1, "{name}");
        let drawing = import.drawing;
        let (sheet, _) = drawing
            .layouts()
            .iter()
            .find(|(_, row)| row.name == "Bordered")
            .unwrap();
        let windows: Vec<_> = drawing
            .shown_in(sheet)
            .filter_map(|(_, entity)| match entity {
                Entity::Viewport(window) => Some(*window),
                _ => None,
            })
            .collect();
        let center = cad_core::Point2::new(200.0, 138.5);
        let window = cad_document::ViewportEntity::new(center, 300.0, 200.0, center, 1.0);
        assert_eq!(windows, [window], "{name}");
        // Saved by this version it is there still, behind the paper's own.
        let saved = cad_dwg::export(&drawing, cad_dwg::Version::R2000).unwrap();
        let back = cad_dwg::import(&saved).unwrap();
        assert_eq!(back.report.viewports, 1, "{name}");
    }
}

/// The records of a DXF text: its groups cut at every record and header
/// variable, without the markers of its sections.
fn records_of(text: &str) -> Vec<cad_dxf::Record> {
    use cad_dxf::{Record, Section};
    let lines: Vec<&str> = text.lines().collect();
    let (pairs, _) = lines.as_chunks::<2>();
    let mut section = None;
    let mut records: Vec<Record> = Vec::new();
    for (at, [code, value]) in pairs.iter().enumerate() {
        let code: i32 = code.trim().parse().unwrap();
        match (code, *value) {
            (0, "SECTION") => {
                section = match pairs[at + 1][1] {
                    "HEADER" => Some(Section::Header),
                    "CLASSES" => Some(Section::Classes),
                    "TABLES" => Some(Section::Tables),
                    "BLOCKS" => Some(Section::Blocks),
                    "ENTITIES" => Some(Section::Entities),
                    "OBJECTS" => Some(Section::Objects),
                    _ => None,
                }
            }
            (0, "ENDSEC" | "EOF") => {}
            (2, _) if at > 0 && pairs[at - 1][1] == "SECTION" => {}
            (0 | 9, kind) if code == 0 || section == Some(Section::Header) => {
                records.push(Record {
                    section: section.unwrap(),
                    kind: kind.to_owned(),
                    groups: Vec::new(),
                });
            }
            (_, value) => {
                let record = records.last_mut().unwrap();
                record.groups.push((code, value.to_owned()));
            }
        }
    }
    records
}

/// #631: the records of a file version 0.4.0 saved, written as a DWG. It
/// numbered windows from 1 and wrote no viewport for the paper, so the
/// number does not say that the only one is the paper's own: the DWG opens
/// with the window the DXF opens with. Signed by another program, the same
/// number does say it, in both.
#[test]
fn a_window_an_earlier_version_numbered_1_is_a_window_in_a_dwg_of_its_records() {
    use cad_dwg::Version;
    let source = root().join("test-data/dxf/valid/cadslate-0.4.0-layouts.dxf");
    let text = fs::read_to_string(source).unwrap();
    let records = records_of(&text);
    let numbered = records.iter().filter(|record| {
        let has = |code, value: &str| record.groups.contains(&(code, value.to_owned()));
        record.kind == "VIEWPORT" && has(69, "1") && has(90, "0")
    });
    assert_eq!(numbered.count(), 1);
    let mut signed = records.clone();
    signed.insert(0, another_programs());
    for (records, windows) in [(records, 1), (signed, 0)] {
        let limits = cad_dxf::ImportLimits::default();
        let dxf = cad_dxf::import_records(records.clone(), &limits).unwrap();
        let expected = all_windows(&dxf.drawing);
        assert_eq!(expected.len(), windows);
        for version in [Version::R2000, Version::R2004, Version::R2007] {
            let bytes = cad_dwg::write_records(&records, version).unwrap();
            let dwg = cad_dwg::import(&bytes).unwrap();
            assert_eq!(all_windows(&dwg.drawing), expected, "{version:?}");
            assert_eq!(dwg.report.viewports, windows, "{version:?}");
        }
    }
}

/// #631: the records of a file of another program, which numbers the paper on
/// screen's own 1 and the viewports of the other sheets 0. A DWG of them opens
/// with the windows the DXF opens with, sheet by sheet: which of those is its
/// paper's own is found by how it lies, or is not to be found, and the DWG,
/// which has no numbers, says it all the same.
#[test]
fn a_dwg_of_another_programs_records_opens_with_the_windows_its_dxf_does() {
    use cad_dwg::Version;
    let source = root().join("test-data/dxf/valid/ezdxf-r2010-layouts.dxf");
    let source = fs::read_to_string(source).unwrap();
    // `Landscape` was on screen.
    let (others, on_screen) = source.rsplit_once("\n 69\n1\n").unwrap();
    let others = others
        .replace("\n 69\n1\n", "\n 69\n0\n")
        .replace("\n 69\n3\n", "\n 69\n0\n");
    let unnumbered = format!("{others}\n 69\n1\n{on_screen}");
    let changed = |from: &str, to: &str| {
        let changed = unnumbered.replace(from, to);
        assert_ne!(changed, unnumbered);
        changed
    };
    let windows_of = |drawing: &Drawing| {
        ["Landscape", "Letter", "Bordered"].map(|sheet| {
            let mut layouts = drawing.layouts().iter();
            let (id, _) = layouts.find(|(_, layout)| layout.name == sheet).unwrap();
            let on_it = drawing.entities_in(id);
            on_it
                .filter_map(|(_, entity)| match entity {
                    Entity::Viewport(window) => Some(*window),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    for (name, text, counts) in [
        ("numbered", source.clone(), [0, 0, 1]),
        ("unnumbered", unnumbered.clone(), [0, 0, 1]),
        (
            "none numbered",
            changed("\n 69\n1\n", "\n 69\n0\n"),
            [1, 1, 2],
        ),
        // `Bordered`'s own shows another part of the model.
        (
            "elsewhere",
            changed("\n 12\n200.0\n", "\n 12\n150.0\n"),
            [0, 0, 2],
        ),
        (
            "without status",
            changed("\n 90\n557088\n", "\n 90\n0\n"),
            [0, 1, 2],
        ),
    ] {
        let expected = windows_of(&cad_dxf::import(text.as_bytes()).unwrap().drawing);
        assert_eq!(expected.each_ref().map(Vec::len), counts, "{name}");
        // But the objects the writer has no form for, which no sheet needs.
        let mut records = records_of(&text);
        records.retain(|record| {
            let unwritten = ["MATERIAL", "MLINESTYLE", "DICTIONARYVAR"];
            !unwritten.contains(&record.kind.as_str())
        });
        for version in [Version::R2000, Version::R2004, Version::R2007] {
            let bytes = cad_dwg::write_records(&records, version).unwrap();
            let dwg = cad_dwg::import(&bytes).unwrap().drawing;
            assert_eq!(windows_of(&dwg), expected, "{name}, {version:?}");
        }
    }
}

/// #631: the viewport a LAYOUT names (331) is the last one worked in, not
/// the paper's own. A file saved with a model window active, by a program
/// that says which viewport is the paper's — in R2000 by its name in the
/// viewport table, later by the list of its LAYOUT — opens with that window,
/// and with nothing over the sheet. The same sheets from acadrust, which says
/// neither, keep every viewport.
#[test]
fn a_sheet_saved_with_a_window_active_opens_with_its_windows_alone() {
    use cad_dwg::Version;
    let source = fs::read(root().join("test-data/dxf/valid/ezdxf-r2010-layouts.dxf")).unwrap();
    let mut worked_in = cad_dxf::export_records(&cad_dxf::import(&source).unwrap().drawing);
    let handles: Vec<(bool, String)> = worked_in
        .iter()
        .filter(|record| record.kind == "VIEWPORT")
        .map(|record| {
            let group = |code| &record.groups.iter().find(|(c, _)| *c == code).unwrap().1;
            (group(69).trim() == "1", group(5).clone())
        })
        .collect();
    // The window comes after its paper's own, which its LAYOUT names.
    let window = handles.iter().position(|(own, _)| !own).unwrap();
    let [(_, own), (_, window)] = &handles[window - 1..=window] else {
        unreachable!()
    };
    let mut layouts = worked_in
        .iter_mut()
        .filter(|record| record.kind == "LAYOUT");
    let active = layouts
        .find_map(|record| {
            record
                .groups
                .iter_mut()
                .find(|(c, v)| *c == 331 && v == own)
        })
        .unwrap();
    active.1.clone_from(window);

    let versions = [
        ("AC1015", Version::R2000),
        ("AC1018", Version::R2004),
        ("AC1021", Version::R2007),
    ];
    for (name, version) in versions {
        let bytes = cad_dwg::write_records(&worked_in, version).unwrap();
        // As it was saved: two viewports, and the second active.
        let records = cad_dwg::records(&cad_dwg::File::open(&bytes).unwrap()).unwrap();
        let all = |record: &cad_dxf::Record, code: i32| -> Vec<String> {
            let of_code = record.groups.iter().filter(|(c, _)| *c == code);
            of_code.map(|(_, value)| value.clone()).collect()
        };
        let sheet = records
            .iter()
            .find(|r| r.kind == "LAYOUT" && all(r, 1).iter().any(|name| name == "Bordered"))
            .unwrap();
        let paper = all(sheet, 330).pop().unwrap();
        let viewports: Vec<String> = records
            .iter()
            .skip_while(|r| r.kind != "BLOCK" || !all(r, 5).contains(&paper))
            .take_while(|r| r.kind != "ENDBLK")
            .filter(|r| r.kind == "VIEWPORT")
            .map(|r| all(r, 5).remove(0))
            .collect();
        assert_eq!(viewports.len(), 2, "{name}");
        assert_eq!(all(sheet, 331), [viewports[1].clone()], "{name}");

        let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(import.report.viewports, 1, "{name}");
        let windows = |space: &str| -> Vec<cad_document::ViewportEntity> {
            let mut layouts = import.drawing.layouts().iter();
            let (id, _) = layouts.find(|(_, layout)| layout.name == space).unwrap();
            let entities = import.drawing.entities_in(id);
            entities
                .filter_map(|(_, entity)| match entity {
                    Entity::Viewport(window) => Some(*window),
                    _ => None,
                })
                .collect()
        };
        assert!(windows("Landscape").is_empty(), "{name}");
        assert!(windows("Letter").is_empty(), "{name}");
        let [window] = windows("Bordered")[..] else {
            panic!("{name}: one window");
        };
        // The same sheets from a writer that says nothing.
        let theirs = format!("ezdxf-r2010-layouts.{name}.dwg");
        let theirs = fs::read(root().join("test-data/dwg/valid").join(theirs)).unwrap();
        let theirs = cad_dwg::import(&theirs).unwrap().drawing;
        assert_eq!(all_windows(&theirs).len(), 4, "{name}");
        assert!(all_windows(&theirs).contains(&window), "{name}");
        assert_eq!((window.width, window.height), (300.0, 200.0), "{name}");
        assert_eq!(
            window.view_center,
            cad_core::Point2::new(500.0, 250.0),
            "{name}"
        );
    }
}

/// The header variable by which records are another program's: no version of
/// ours writes it.
fn another_programs() -> cad_dxf::Record {
    cad_dxf::Record {
        section: cad_dxf::Section::Header,
        kind: "$ACADMAINTVER".to_owned(),
        groups: vec![(70, "6".to_owned())],
    }
}

/// #631: a file of ours names the paper's own viewport — in R2000 by its
/// header, on any sheet whose paper's own does not look it, from R2004 on in
/// each LAYOUT's list — and that says it whatever it shows: a paper zoomed in
/// on, moved half off the screen, or at rest on a corner of the sheet, before
/// a window or alone, on screen or not. The DWG opens with the windows the
/// records do. They are signed as another program's: ours have no paper
/// zoomed in on, and a number is not enough there.
#[test]
fn a_paper_zoomed_in_on_is_no_window_where_the_file_names_its_own_viewport() {
    use cad_core::Point2;
    use cad_document::{Layout, ViewportEntity};
    use cad_dwg::Version;
    let mut drawing = Drawing::default();
    let window = ViewportEntity::new(Point2::new(100.0, 100.0), 80.0, 60.0, Point2::ORIGIN, 0.5);
    let mut tx = drawing.transaction();
    let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
    tx.insert_in(sheet, window).unwrap();
    tx.add_layout(Layout::named("Off screen")).unwrap();
    tx.commit();
    let written = |sheet: usize, change: &dyn Fn(i32, f64) -> f64, version: Version| {
        let mut records = cad_dxf::export_records(&drawing);
        records.insert(0, another_programs());
        let own = |record: &&mut cad_dxf::Record| {
            record.kind == "VIEWPORT" && record.groups.iter().any(|(c, v)| *c == 69 && v == "1")
        };
        let own = records.iter_mut().filter(own).nth(sheet).unwrap();
        for (code, value) in &mut own.groups {
            if matches!(*code, 10 | 20 | 12 | 22 | 40 | 41 | 45) {
                *value = format!("{:?}", change(*code, value.trim().parse().unwrap()));
            }
        }
        let bytes = cad_dwg::write_records(&records, version).unwrap();
        let limits = cad_dxf::ImportLimits::default();
        let source = cad_dxf::import_records(records, &limits).unwrap();
        (source, cad_dwg::import(&bytes).unwrap())
    };
    let as_it_was = |_, value: f64| value;
    // The view twice as high as its frame.
    let zoomed_out = |code, value: f64| if code == 45 { value * 2.0 } else { value };
    // The frame and the view a quarter of the sheet.
    let zoomed_in = |code, value: f64| match code {
        40 | 41 | 45 => value / 4.0,
        _ => value,
    };
    let elsewhere = |code, value: f64| match code {
        10 | 12 | 20 | 22 => value - 1000.0,
        _ => value,
    };
    let changes: [&dyn Fn(i32, f64) -> f64; 4] = [&as_it_was, &zoomed_out, &zoomed_in, &elsewhere];
    for (at, change) in changes.into_iter().enumerate() {
        for version in [Version::R2000, Version::R2004, Version::R2007] {
            for sheet in [0, 1] {
                let (source, import) = written(sheet, change, version);
                let context = format!("{version:?}, {sheet}, {at}");
                assert_eq!(all_windows(&source.drawing), [window], "{context}");
                assert_eq!(all_windows(&import.drawing), [window], "{context}");
                assert_eq!(import.report.viewports, 1, "{context}");
            }
        }
    }
}

/// #631: the records written as a DWG may be another program's, and a sheet
/// of theirs may have a window and no viewport of its own. That window is
/// kept, though it is the only viewport on the sheet, lies over all of it and
/// shows at 1:1 the part of the model that is as the sheet is — which the
/// name of the writer, ours, says nothing of — whichever sheet it is on, and
/// whatever the other sheets have. So is one that comes before its paper's
/// own, and one numbered 1 without the status of a paper's own, as ours to
/// 0.4.0 numbered windows; and one with that status and another number.
#[test]
fn a_window_on_a_sheet_written_without_its_own_viewport_is_kept() {
    use cad_core::Point2;
    use cad_document::{Layout, ViewportEntity};
    use cad_dwg::Version;
    let center = Point2::new(210.0, 148.5);
    let window = ViewportEntity::new(center, 420.0, 297.0, center, 1.0);
    let mut drawing = Drawing::default();
    let mut tx = drawing.transaction();
    for name in ["First", "Second"] {
        let sheet = tx.add_layout(Layout::named(name)).unwrap();
        tx.insert_in(sheet, window).unwrap();
    }
    tx.commit();
    let has = |record: &cad_dxf::Record, code: i32, value: &str| {
        let mut groups = record.groups.iter();
        groups.any(|(c, v)| *c == code && v.trim() == value)
    };
    let value = |record: &cad_dxf::Record, code: i32| {
        let of_code = |(c, _): &&(i32, String)| *c == code;
        record.groups.iter().rfind(of_code).unwrap().1.clone()
    };
    let source = cad_dxf::export_records(&drawing);
    let papers_own: Vec<usize> = (0..source.len())
        .filter(|&at| source[at].kind == "VIEWPORT" && has(&source[at], 69, "1"))
        .collect();
    assert_eq!(papers_own.len(), 2);
    let read = |records: &[cad_dxf::Record], version| {
        let bytes = cad_dwg::write_records(records, version).unwrap();
        let import = cad_dwg::import(&bytes).unwrap();
        let sheet = |name: &str| -> Vec<ViewportEntity> {
            let mut layouts = import.drawing.layouts().iter();
            let (id, _) = layouts.find(|(_, layout)| layout.name == name).unwrap();
            let on_it = import.drawing.entities_in(id);
            on_it
                .filter_map(|(_, entity)| match entity {
                    Entity::Viewport(window) => Some(*window),
                    _ => None,
                })
                .collect()
        };
        [sheet("First"), sheet("Second")]
    };
    for version in [Version::R2000, Version::R2004, Version::R2007] {
        assert_eq!(read(&source, version), [[window]; 2], "{version:?}");
        let without = [&[0][..], &[1], &[0, 1]];
        let numbers = [("2", "0"), ("1", "0"), ("2", "32768")];
        let cases = without.iter().flat_map(|w| numbers.map(|n| (*w, n)));
        for (without, (number, status)) in cases {
            let mut records = source.clone();
            for &sheet in without.iter().rev() {
                let own = records.remove(papers_own[sheet]);
                let left = &mut records[papers_own[sheet]];
                assert!(left.kind == "VIEWPORT" && has(left, 69, "2") && has(left, 90, "0"));
                for (code, value) in [(69, number), (90, status)] {
                    let group = left.groups.iter_mut().find(|(c, _)| *c == code);
                    group.unwrap().1 = value.to_owned();
                }
                let left = value(left, 5);
                let own = value(&own, 5);
                let layout = records
                    .iter_mut()
                    .find(|r| r.kind == "LAYOUT" && has(r, 331, &own))
                    .unwrap();
                layout
                    .groups
                    .iter_mut()
                    .rfind(|(c, _)| *c == 331)
                    .unwrap()
                    .1 = left;
            }
            let sheets = read(&records, version);
            for (at, sheet) in sheets.iter().enumerate() {
                let context =
                    format!("{version:?}, {number}, {status}, without {without:?}, sheet {at}");
                assert_eq!(sheet, &[window], "{context}");
            }
        }
        // The window before the paper's own.
        for &at in &papers_own {
            let mut records = source.clone();
            records.swap(at, at + 1);
            for sheet in read(&records, version) {
                assert_eq!(sheet, [window], "{version:?}, {at}");
            }
        }
    }
}

/// #631: a DWG says which viewport is a paper's own by its LAYOUT, or by a
/// header a LAYOUT leads to. Records with one on a paper that has none are
/// refused rather than written with it as a window.
#[test]
fn a_papers_own_viewport_with_no_layout_to_say_it_is_refused() {
    use cad_dwg::Version;
    let mut records = cad_dxf::export_records(&Drawing::default());
    let limits = cad_dxf::ImportLimits::default();
    records.retain(|record| {
        let is_model = |(code, value): &(i32, String)| *code == 1 && value == "Model";
        record.kind != "LAYOUT" || record.groups.iter().any(is_model)
    });
    let source = cad_dxf::import_records(records.clone(), &limits).unwrap();
    assert!(all_windows(&source.drawing).is_empty());
    for version in [Version::R2000, Version::R2004, Version::R2007] {
        let error = cad_dwg::write_records(&records, version).unwrap_err();
        assert_eq!(error.kind, "VIEWPORT", "{version:?}: {error}");
    }
}

/// The windows on every layout of a drawing.
fn all_windows(drawing: &Drawing) -> Vec<cad_document::ViewportEntity> {
    let layouts = drawing.layouts().iter();
    layouts
        .flat_map(|(id, _)| drawing.entities_in(id))
        .filter_map(|(_, entity)| match entity {
            Entity::Viewport(window) => Some(*window),
            _ => None,
        })
        .collect()
}
/// #644: a DWG names the drawings it shows and does not hold, attached or
/// laid over, as a DXF does. From R2004 on such a block says nothing of
/// what it owns, where every other says how much.
#[test]
fn an_external_reference_is_reported_by_its_path_in_every_version() {
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("acadrust-external-references.{version}.dwg");
        let bytes = fs::read(root().join("test-data/dwg/valid").join(&name)).unwrap();
        let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let reported: Vec<(&str, usize)> = import
            .report
            .unsupported
            .iter()
            .map(|(key, count)| (key.as_str(), *count))
            .collect();
        assert_eq!(
            reported,
            [
                (r"(external reference to ..\survey.dwg)", 1),
                (r"(external reference to C:\plans\site.dwg)", 1),
            ],
            "{name}"
        );
        assert_eq!(import.drawing.len(), 1, "{name}: the line alone");
        assert_eq!(import.report.blocks, 0, "{name}");
    }
}

/// The texts of a drawing's `TEXT`s, and its attribute definitions.
fn texts_and_definitions(
    drawing: &Drawing,
) -> (
    Vec<cad_document::TextEntity>,
    Vec<cad_document::AttributeDefinitionEntity>,
) {
    let mut found = (Vec::new(), Vec::new());
    for (_, entity) in drawing.entities() {
        match entity {
            Entity::Text(text) => found.0.push(text.clone()),
            Entity::AttributeDefinition(definition) => found.1.push(definition.clone()),
            _ => {}
        }
    }
    found
}

/// #635: a DWG says an attribute's vertical alignment and the length of its
/// field apart, as a DXF does (74 and 73): a definition lies as a text of
/// the same alignment, 200 to its left, and one with a field length alone on
/// its baseline.
#[test]
fn an_attribute_definition_is_aligned_as_a_text_is_in_every_version() {
    use cad_core::{Point2, Vec2};
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("acadrust-attribute-alignment.{version}.dwg");
        let bytes = fs::read(root().join("test-data/dwg/valid").join(&name)).unwrap();
        let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (texts, definitions) = texts_and_definitions(&import.drawing);
        assert_eq!((texts.len(), definitions.len()), (4, 5), "{name}");
        for (text, definition) in texts.iter().zip(&definitions) {
            assert_eq!(
                definition.text.insertion,
                text.insertion + Vec2::new(200.0, 0.0),
                "{name}: {}",
                definition.tag
            );
        }
        assert_eq!(definitions[2].text.insertion, Point2::new(250.0, 105.0));
        assert_eq!(definitions[4].text.insertion, Point2::ORIGIN, "{name}");
    }
}

/// #635: and the writer puts each where the reader takes it from. Our own
/// records have neither, an alignment being a baseline moved, so they are
/// put in here.
#[test]
fn an_attributes_alignment_and_field_length_are_written_apart() {
    use cad_core::Point2;
    use cad_dwg::Version;
    let path = root().join("test-data/dxf/valid/ezdxf-r2010-attribute-alignment.dxf");
    let source = cad_dxf::import(&fs::read(path).unwrap()).unwrap().drawing;
    let mut records = cad_dxf::export_records(&source);
    let mut found = 0;
    for record in &mut records {
        if record.kind == "ATTDEF" && record.groups.contains(&(2, "LENGTH".to_owned())) {
            // Centred on its middle at (50, 50), its field seven long.
            let own = [(72, "1"), (11, "50"), (21, "50"), (73, "7"), (74, "2")];
            let own = own.map(|(code, value)| (code, value.to_owned()));
            record.groups.extend(own);
            found += 1;
        }
    }
    assert_eq!(found, 1);
    for version in [Version::R2000, Version::R2004, Version::R2007] {
        let bytes = cad_dwg::write_records(&records, version).unwrap();
        let back = cad_dwg::import(&bytes).unwrap().drawing;
        let (_, definitions) = texts_and_definitions(&back);
        let long = definitions.iter().find(|d| d.tag == "LENGTH").unwrap();
        assert_eq!(long.text.insertion, Point2::new(50.0, 45.0), "{version:?}");
    }
}

/// #641: whether a layer is plotted is a bit of its own in a DWG.
#[test]
fn a_layer_that_is_not_plotted_is_read_in_every_version() {
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("acadrust-layers-not-plotted.{version}.dwg");
        let bytes = fs::read(root().join("test-data/dwg/valid").join(&name)).unwrap();
        let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let rows = import.drawing.layers().iter();
        let plotted: Vec<_> = rows.map(|(_, l)| (l.name.as_str(), l.plotted)).collect();
        assert_eq!(
            plotted,
            [("0", true), ("GUIDES", false), ("WALLS", true)],
            "{name}"
        );
    }
}

/// #631: sheets made in acadrust and written by it, nothing of ours in
/// between. Its files do not say which viewport is a paper's own, so every
/// one is kept: a window as that library makes one — at the origin, showing
/// the model there at 1:1 — whether or not its `LAYOUT` lists it, and whether
/// it is the only one or the first of two; one over the whole of its sheet,
/// where it looks in all things as a paper's own does; and a paper's own,
/// which nothing tells from that one. What is kept stays, saved by us and
/// opened again.
#[test]
fn every_viewport_of_a_writer_that_does_not_say_which_is_the_papers_is_kept() {
    use cad_core::Point2;
    use cad_document::ViewportEntity;
    use cad_dwg::Version;
    let window =
        |x, y, seen: Point2| ViewportEntity::new(Point2::new(x, y), 297.0, 210.0, seen, 1.0);
    let default = window(0.0, 0.0, Point2::ORIGIN);
    let second = window(200.0, 150.0, Point2::new(50.0, 25.0));
    let itself = |x, y, width, height| {
        ViewportEntity::new(Point2::new(x, y), width, height, Point2::new(x, y), 1.0)
    };
    let over_the_sheet = itself(210.0, 148.5, 420.0, 297.0);
    let papers_own = itself(200.0, 138.5, 480.0, 320.0);
    let sheets = [
        ("acadrust-window-unlisted", vec![default]),
        ("acadrust-window-alone", vec![default]),
        ("acadrust-two-windows", vec![default, second]),
        ("acadrust-window-over-the-sheet", vec![over_the_sheet]),
        ("acadrust-paper-alone", vec![papers_own]),
        ("acadrust-paper-and-window", vec![papers_own, second]),
    ];
    for (name, windows) in sheets {
        for version in ["AC1015", "AC1018", "AC1021"] {
            let name = format!("{name}.{version}.dwg");
            let bytes = fs::read(root().join("test-data/dwg/valid").join(&name)).unwrap();
            let import = cad_dwg::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(all_windows(&import.drawing), windows, "{name}");
            assert_eq!(import.report.viewports, windows.len(), "{name}");
            for version in [Version::R2000, Version::R2004, Version::R2007] {
                let saved = cad_dwg::export(&import.drawing, version).unwrap();
                let back = cad_dwg::import(&saved).unwrap().drawing;
                assert_eq!(all_windows(&back), windows, "{name} as {version:?}");
            }
            let text = cad_dxf::export(&import.drawing);
            let back = cad_dxf::import(text.as_bytes()).unwrap().drawing;
            assert_eq!(all_windows(&back), windows, "{name} as DXF");
        }
    }
}

/// #631: the viewport `add_layout` gives a sheet in acadrust, left as it is
/// made, and the only window put on one say the same of themselves, and so
/// do their layouts: a file cannot tell the two apart, and both are kept.
#[test]
fn a_viewport_nothing_tells_from_a_window_is_kept() {
    use acadrust::entities::{EntityType, Viewport};
    use acadrust::{CadDocument, DwgWriter, DxfVersion};
    let mut windowed = CadDocument::new();
    let window = EntityType::Viewport(Box::new(Viewport::new()));
    windowed.add_entity_to_layout(window, "Layout1").unwrap();
    let mut bare = CadDocument::new();
    bare.add_layout("Sheet").unwrap();
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
        // What the file says of the sheet with a viewport on it, but for
        // the names and the handles.
        let [windowed, bare] = [(&windowed, "Layout1"), (&bare, "Sheet")].map(|(doc, sheet)| {
            let mut doc = doc.clone();
            doc.version = version;
            let bytes = DwgWriter::write_to_vec(&doc).unwrap();
            let records = cad_dwg::records(&cad_dwg::File::open(&bytes).unwrap()).unwrap();
            let said = |kind: &str| -> Vec<(i32, String)> {
                let of_sheet = |record: &&cad_dxf::Record| {
                    record.kind == kind
                        && (kind != "LAYOUT" || record.groups.iter().any(|(_, v)| v == sheet))
                };
                let record = records.iter().find(of_sheet).expect("the record");
                let mut groups = record.groups.clone();
                // Whether the sheet is the one last on screen, too (67).
                groups.retain(|(code, _)| *code != 67);
                for (code, value) in &mut groups {
                    if matches!(*code, 1 | 5 | 71 | 330 | 331) {
                        value.clear();
                    }
                }
                groups
            };
            assert_eq!(
                all_windows(&cad_dwg::import(&bytes).unwrap().drawing).len(),
                1
            );
            (said("LAYOUT"), said("VIEWPORT"))
        });
        assert_eq!(windowed, bare, "{version:?}");
    }
}

/// A drawing with two layouts and a viewport (#314): every version opens
/// to the same spaces, each with what the source put on it, and the
/// viewport on the first layout's paper with its view.
#[test]
fn two_layouts_and_a_viewport_open_to_the_same_spaces_in_every_version() {
    let dir = root().join("test-data/dwg/valid");
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("layouts.{version}.dwg");
        let import = cad_dwg::import(&fs::read(dir.join(&name)).unwrap()).unwrap();
        let drawing = &import.drawing;
        let layouts: Vec<(cad_document::LayoutId, &str)> = drawing
            .layouts()
            .iter()
            .map(|(id, layout)| (id, layout.name.as_str()))
            .collect();
        let names: Vec<&str> = layouts.iter().map(|(_, name)| *name).collect();
        assert_eq!(names, ["Model", "Layout1", "Layout2"], "{name}");
        let count = |space| drawing.entities_in(space).count();
        assert_eq!(count(layouts[0].0), 1, "{name}: the model's line");
        assert_eq!(
            count(layouts[1].0),
            2,
            "{name}: Layout1's line and viewport"
        );
        assert_eq!(count(layouts[2].0), 1, "{name}: Layout2's line");
        let viewport = drawing
            .entities_in(layouts[1].0)
            .find_map(|(_, entity)| match entity {
                Entity::Viewport(viewport) => Some(*viewport),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name}: a viewport on Layout1"));
        assert_eq!(
            viewport.center,
            cad_core::Point2::new(148.5, 105.0),
            "{name}"
        );
        assert_eq!((viewport.width, viewport.height), (277.0, 190.0), "{name}");
        assert_eq!(
            viewport.view_center,
            cad_core::Point2::new(50.0, 25.0),
            "{name}"
        );
        assert!((viewport.scale - 190.0 / 200.0).abs() < 1e-9, "{name}");
        assert!(viewport.on, "{name}");
        assert_eq!(
            import.report.summary()[0],
            "Imported 3 lines, 1 viewport.",
            "{name}"
        );
    }
}

/// The draw order a `SORTENTSTABLE` gives (#314): the fixture's records
/// come in the tiers its source puts them in — the normalised source, as
/// the fixtures are written from (`examples/fixtures.rs`), whose records
/// are in paint order — in every version.
#[test]
fn the_draw_order_of_a_sortentstable_fixture_matches_its_source() {
    let dir = root().join("test-data/dwg/valid");
    let raw = cad_dxf::import(
        &fs::read(root().join("test-data/dxf/valid/ezdxf-r2010-draw-order.dxf")).unwrap(),
    )
    .unwrap();
    let source = cad_dxf::import(cad_dxf::export(&raw.drawing).as_bytes()).unwrap();
    let tiers = |drawing: &Drawing| -> Vec<(String, i16)> {
        drawing
            .records()
            .map(|(_, record)| {
                let kind = match &*record.entity {
                    Entity::Line(_) => "line",
                    Entity::Text(_) => "text",
                    Entity::Hatch(_) => "hatch",
                    Entity::Wipeout(_) => "wipeout",
                    other => panic!("{other:?}"),
                };
                (kind.to_owned(), record.order)
            })
            .collect()
    };
    let expected = tiers(&source.drawing);
    let orders: std::collections::HashSet<i16> = expected.iter().map(|(_, o)| *o).collect();
    assert!(orders.len() > 1, "the source has tiers: {expected:?}");
    for version in ["AC1015", "AC1018", "AC1021"] {
        let name = format!("ezdxf-r2010-draw-order.{version}.dwg");
        let import = cad_dwg::import(&fs::read(dir.join(&name)).unwrap()).unwrap();
        assert_eq!(tiers(&import.drawing), expected, "{name}");
    }
}

/// What this crate does not decode is reported by its kind, never guessed
/// at: a proxy entity, an entity of a fixed type it does not read (an
/// MLINE), and an object of a class the drawing never defined (fixtures
/// crafted from the draw-order one by rewriting an entity's type and its
/// CRC).
#[test]
fn a_proxy_entity_and_an_unknown_class_are_reported_not_guessed() {
    let dir = root().join("test-data/dwg/valid");
    let read = |name: &str| cad_dwg::import(&fs::read(dir.join(name)).unwrap()).unwrap();
    let mline = read("crafted-mline-entity.AC1015.dwg");
    let lines = mline.report.summary().join("\n");
    assert!(lines.contains("1 MLINE"), "{lines}");
    assert!(
        lines.contains("Imported 2 lines, 2 texts, 1 hatch."),
        "{lines}"
    );
    let proxy = read("crafted-proxy-entity.AC1015.dwg");
    let lines = proxy.report.summary().join("\n");
    assert!(lines.contains("1 ACAD_PROXY_ENTITY"), "{lines}");
    assert!(
        lines.contains("Imported 2 lines, 2 texts, 1 hatch."),
        "{lines}"
    );
    let unknown = read("crafted-unknown-class.AC1015.dwg");
    let lines = unknown.report.summary().join("\n");
    assert!(lines.contains("1 (UNKNOWN-CLASS-999)"), "{lines}");
    assert!(
        lines.contains("Imported 2 lines, 2 texts, 1 hatch."),
        "{lines}"
    );
    // The fixture they were crafted from holds the wipeout they lost.
    let original = read("ezdxf-r2010-draw-order.AC1015.dwg");
    let lines = original.report.summary().join("\n");
    assert!(lines.contains("1 wipeout"), "{lines}");
}

/// A DWG before R2007 holds its strings in the code page its header names
/// (#399). One in ANSI 1252, as AutoCAD writes it in the West, is read as
/// written — a layer "Elétrica", a text "Ø20 30°" — as the same drawing
/// saved as DXF is; one in a code page this reader has no table for says
/// so when any character beyond ASCII came from it. R2007 strings are
/// UTF-16 and need no table. The drawings are written by the independent
/// writer, as the fixtures are, from a DXF naming the code page.
///
/// The DXF holds its strings as bytes of that code page, as AutoCAD writes
/// one before R2007, not as `\U+` escapes: since acadrust 0.6.8 an escape
/// stays an escape through to the DWG, which every code page reads alike,
/// and would leave the code page untested.
#[test]
fn strings_are_read_in_the_drawing_s_code_page() {
    use std::io::Cursor;

    use acadrust::{DwgWriter, DxfReader, DxfVersion};

    let written = |code_page: &str, layer: &[u8], words: &[u8], version: DxfVersion| {
        let dxf = [
            format!(
                "  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1015\n  9\n$DWGCODEPAGE\n  3\n{code_page}\n  0\nENDSEC\n  0\nSECTION\n  2\nTABLES\n  0\nTABLE\n  2\nLAYER\n 70\n1\n  0\nLAYER\n  2\n"
            )
            .as_bytes(),
            layer,
            b"\n 70\n0\n 62\n7\n  6\nCONTINUOUS\n  0\nENDTAB\n  0\nENDSEC\n  0\nSECTION\n  2\nENTITIES\n  0\nTEXT\n  8\n",
            layer,
            b"\n 10\n0\n 20\n0\n 40\n1\n  1\n",
            words,
            b"\n  0\nENDSEC\n  0\nEOF\n",
        ]
        .concat();
        let mut document = DxfReader::from_reader(Cursor::new(dxf))
            .and_then(|reader| reader.read())
            .unwrap();
        document.version = version;
        let bytes = DwgWriter::write_to_vec(&document).unwrap();
        cad_dwg::import(&bytes).unwrap()
    };
    let layers = |import: &cad_dwg::Import| -> Vec<String> {
        import
            .drawing
            .layers()
            .iter()
            .map(|(_, layer)| layer.name.clone())
            .collect()
    };
    let texts = |import: &cad_dwg::Import| -> Vec<String> {
        import
            .drawing
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::Text(text) => Some(text.content.clone()),
                _ => None,
            })
            .collect()
    };
    for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
        let western = written("ANSI_1252", b"El\xE9trica", b"\xD820 30\xB0", version);
        assert_eq!(layers(&western), ["0", "Elétrica"], "{version:?}");
        assert_eq!(texts(&western), ["Ø20 30°"], "{version:?}");
        assert!(
            western.report.unsupported.is_empty(),
            "{version:?}: {:?}",
            western.report.unsupported
        );

        // Cyrillic, in ANSI 1251: no table here, so before R2007 the
        // report says the characters may not be the ones written.
        let cyrillic = written("ANSI_1251", b"\xC6ena", b"Zena", version);
        let said = cyrillic.report.unsupported.get("(DWG-CODE-PAGE)").copied();
        if version == DxfVersion::AC1021 {
            assert_eq!(layers(&cyrillic), ["0", "Жena"]);
            assert_eq!(said, None, "{version:?}");
        } else {
            assert_eq!(
                said,
                Some(1),
                "{version:?}: {:?}",
                cyrillic.report.unsupported
            );
        }
        // ASCII is the same in every code page: nothing to say.
        let plain = written("ANSI_1251", b"Plain", b"Words", version);
        assert_eq!(
            plain.report.unsupported.get("(DWG-CODE-PAGE)"),
            None,
            "{version:?}"
        );
    }
}

/// A drawing with formatting this project's DXF writer has none of to write —
/// a fill behind a text, a transparency — read by the independent writer
/// from a fixture of ezdxf's and written by it as a DWG of `version`.
fn as_formatted(source: &str, version: acadrust::DxfVersion) -> Vec<u8> {
    let path = root().join("test-data/dxf/valid").join(source);
    let mut document =
        acadrust::DxfReader::from_reader(std::io::Cursor::new(fs::read(path).unwrap()))
            .and_then(|reader| reader.read())
            .unwrap();
    document.version = version;
    acadrust::DwgWriter::write_to_vec(&document).unwrap()
}

/// A fill behind a dimension's or a multileader's text is reported from a
/// DWG as from a DXF (§24.2): the style's DIMTFILL, which R2007 has, a
/// dimension's own override, in its extended data, and the note's flag.
#[test]
fn a_fill_behind_a_dimensions_or_a_multileaders_text_is_reported() {
    use acadrust::DxfVersion::{AC1015, AC1018, AC1021};
    for version in [AC1015, AC1018, AC1021] {
        let bytes = as_formatted("ezdxf-r2010-text-fills.dxf", version);
        let report = cad_dwg::import(&bytes).unwrap().report;
        assert_eq!((report.dimensions, report.mleaders), (4, 3), "{version:?}");
        // The writer gives a style's fill to R2007 alone.
        let styles = (version == AC1021).then_some(2);
        for (key, count) in [
            ("(DIMENSION text background)", Some(1)),
            ("(DIMSTYLE text background)", styles),
            ("(MULTILEADER text background)", Some(2)),
        ] {
            let reported = report.unsupported.get(key).copied();
            assert_eq!(reported, count, "{version:?}: {key}");
            let named = report.losses().iter().any(|line| line.contains(key));
            assert_eq!(named, count.is_some(), "{version:?}: {key}");
        }
    }
}

/// #646: a DWG has the rest of what the drawing does not hold too, each in a
/// place of its own: a transparency in the colour, from R2004 on, and a
/// dimension's overrides in its extended data.
#[test]
fn formatting_the_drawing_does_not_hold_is_reported() {
    use acadrust::DxfVersion::{AC1015, AC1018, AC1021};
    for version in [AC1015, AC1018, AC1021] {
        let bytes = as_formatted("ezdxf-r2010-dropped-formatting.dxf", version);
        let report = cad_dwg::import(&bytes).unwrap().report;
        assert_eq!((report.dimensions, report.texts), (5, 3), "{version:?}");
        for key in [
            "(DIMENSION text background)",
            "(DIMENSION with oblique extension lines)",
            "(DIMENSION with style overrides)",
            "(MTEXT line spacing)",
        ] {
            let count = report.unsupported.get(key);
            assert_eq!(count, Some(&1), "{version:?}: {key}");
        }
        let transparent = usize::from(version != AC1015);
        assert_eq!(report.with_dropped_properties, transparent, "{version:?}");
    }
}

/// Any application may leave any amount of extended data on a dimension.
/// What the reader has no use for is no part of its record, so a budget of
/// groups that admits the dimension without it admits it with it, and the
/// fill among it is still found.
#[test]
fn extended_data_of_no_use_here_costs_a_dimension_nothing() {
    use acadrust::xdata::{ExtendedDataRecord, XDataValue};
    use acadrust::{DxfVersion, EntityType};
    let path = root().join("test-data/dxf/valid/ezdxf-r2010-text-fills.dxf");
    let plain = acadrust::DxfReader::from_reader(std::io::Cursor::new(fs::read(path).unwrap()))
        .and_then(|reader| reader.read())
        .unwrap();
    for version in [DxfVersion::AC1015, DxfVersion::AC1021] {
        let mut plain = plain.clone();
        plain.version = version;
        plain
            .app_ids
            .add(acadrust::tables::AppId::new("SOMEONE_ELSE"))
            .unwrap();
        let mut laden = plain.clone();
        let mut dimensions = 0;
        for entity in laden.entities_mut() {
            if let EntityType::Dimension(dimension) = entity {
                dimensions += 1;
                let data = &mut dimension.base_mut().common.extended_data;
                for name in ["SOMEONE_ELSE", "ACAD_DSTYLE_DIMTEXT_FILL"] {
                    let mut record = ExtendedDataRecord::new(name);
                    for n in 0..5000 {
                        record.add_value(XDataValue::Integer16(n));
                    }
                    data.add_record(record);
                }
            }
        }
        assert_eq!(dimensions, 4);
        let plain = acadrust::DwgWriter::write_to_vec(&plain).unwrap();
        let laden = acadrust::DwgWriter::write_to_vec(&laden).unwrap();
        let read = |bytes: &[u8], max_record_groups| {
            cad_dwg::import_with_limits(
                bytes,
                &cad_dwg::ImportLimits::default(),
                &cad_dxf::ImportLimits {
                    max_record_groups,
                    ..cad_dxf::ImportLimits::default()
                },
            )
        };
        // The tightest budget the drawing opens under without the data.
        let budget = (1..1000)
            .find(|&groups| read(&plain, groups).is_ok())
            .expect("a budget that admits it");
        let report = read(&laden, budget).unwrap().report;
        assert_eq!(report.dimensions, 4, "{version:?}");
        let fills = report.unsupported.get("(DIMENSION text background)");
        assert_eq!(fills, Some(&1), "{version:?}");
    }
}

/// Before R2007 a DWG has no field for DIMTFILL: AutoCAD keeps it as
/// extended data of the style and of the dimension.
#[test]
fn a_fill_kept_as_extended_data_is_reported() {
    use acadrust::DxfVersion::{AC1015, AC1018};
    for version in [AC1015, AC1018] {
        let bytes = as_formatted("ezdxf-r2000-text-fills.dxf", version);
        let report = cad_dwg::import(&bytes).unwrap().report;
        assert_eq!(report.dimensions, 3, "{version:?}");
        for key in ["(DIMENSION text background)", "(DIMSTYLE text background)"] {
            assert_eq!(report.unsupported.get(key), Some(&1), "{version:?}: {key}");
        }
    }
}
