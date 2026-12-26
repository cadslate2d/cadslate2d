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

/// A drawing with fills behind its dimensions' and multileaders' text, read
/// by the independent writer from a fixture of ezdxf's and written by it as
/// a DWG of `version`. It goes past this project's DXF writer, which has no
/// fill to write.
fn with_text_fills(source: &str, version: acadrust::DxfVersion) -> Vec<u8> {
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
        let bytes = with_text_fills("ezdxf-r2010-text-fills.dxf", version);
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
        let bytes = with_text_fills("ezdxf-r2000-text-fills.dxf", version);
        let report = cad_dwg::import(&bytes).unwrap().report;
        assert_eq!(report.dimensions, 3, "{version:?}");
        for key in ["(DIMENSION text background)", "(DIMSTYLE text background)"] {
            assert_eq!(report.unsupported.get(key), Some(&1), "{version:?}: {key}");
        }
    }
}
