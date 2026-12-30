//! Writes the DWG fixtures (ADR-0036 §3): each DXF fixture named on the
//! command line, through acadrust, in the three versions, into
//! `test-data/dwg/valid/<name>.<version>.dwg`. The source goes through
//! this project's own DXF reader and writer first, so that every row an
//! entity names is defined: a DWG holds rows by handle and has no way to
//! say a name the file never defines, and the writer would drop it. Run
//! deliberately, like the screenshot baselines, and look at what the tests
//! make of the result. Each sheet is saved as another program leaves one
//! that was worked on: every viewport with the status bits a drafter's has,
//! and its last window the active one, not the paper's own (#631):
//!
//! ```text
//! cargo run -p cad-dwg --example fixtures -- minimal-line ezdxf-r2010-mixed-content
//! ```
//!
//! A name beginning with `acadrust-` has no DXF source: it is a sheet made
//! in acadrust and written by it, with no part of this project in between,
//! so that the viewports on it are the ones that library puts there (#631).
//!
//! A name ending in `.autocad` — `ezdxf-r2010-mtext.autocad` — is the same
//! drawing with the values AutoCAD writes and acadrust does not of itself
//! ([`as_autocad`]), from R2004, which is when they came.

use std::io::Cursor;
use std::path::Path;

use acadrust::entities::{
    AttributeDefinition, HorizontalAlignment, Insert, Line, Text, TextHorizontalAlignment,
    TextVerticalAlignment, VerticalAlignment, Viewport,
};
use acadrust::objects::{Layout, ObjectType};
use acadrust::tables::BlockRecord;
use acadrust::types::Vector3;
use acadrust::{CadDocument, Color, DwgWriter, DxfReader, DxfVersion, EntityType};

/// What drawings AutoCAD saved hold that made this crate misread them,
/// none of it anything the drawing shows: class versions above a byte, an
/// entity's and a layer's colour out of a colour book, and a multiline
/// text's background.
fn as_autocad(doc: &mut CadDocument) {
    // A class already there is only counted again, so all are put in anew.
    let classes = std::mem::take(&mut doc.classes);
    for mut class in classes.iter().cloned() {
        class.dwg_version = 33;
        class.maintenance_version = 329;
        doc.classes.add_or_update(class);
    }
    for layer in doc.layers.iter_mut() {
        layer.color_name = Some("DIC 7".to_owned());
        layer.book_name = Some("DIC COLOR GUIDE(R)".to_owned());
    }
    for entity in doc.entities_mut() {
        let common = entity.common_mut();
        if matches!(common.color, Color::Index(_)) {
            // The entity gets the nearest index and the `DBCOLOR` the colour.
            common.color = Color::from_rgb(226, 144, 0);
            common.color_name = Some("DIC COLOR GUIDE(R)$DIC 7".to_owned());
        }
        if let EntityType::MText(text) = entity {
            text.background_fill_flags = 1;
            text.background_scale = 1.25;
            text.background_color = Color::Index(2);
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        eprintln!("usage: fixtures <dxf fixture name without .dxf>...");
        std::process::exit(2);
    }
    for name in names {
        let doc = if name.starts_with("acadrust-") {
            made_in_acadrust(&name)
        } else {
            let plain = name.strip_suffix(".autocad").unwrap_or(&name);
            let source = root
                .join("test-data/dxf/valid")
                .join(format!("{plain}.dxf"));
            read_through_acadrust(&name, &source)
        };
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            let mut doc = doc.clone();
            doc.version = version;
            if name.ends_with(".autocad") {
                if version == DxfVersion::AC1015 {
                    continue;
                }
                as_autocad(&mut doc);
            }
            let bytes = DwgWriter::write_to_vec(&doc)
                .unwrap_or_else(|e| panic!("{name} as {version:?}: {e}"));
            let target = root
                .join("test-data/dwg/valid")
                .join(format!("{name}.{version:?}.dwg"));
            std::fs::write(&target, &bytes).unwrap();
            println!("{}: {} bytes", target.display(), bytes.len());
        }
    }
}

/// The DXF fixture, normalised by this project and read by acadrust.
fn read_through_acadrust(name: &str, source: &Path) -> CadDocument {
    let bytes = std::fs::read(source).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
    let imported = cad_dxf::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let normalised = cad_dxf::export(&imported.drawing);
    let mut doc = DxfReader::from_reader(Cursor::new(normalised.into_bytes()))
        .and_then(|r| r.read())
        .unwrap_or_else(|e| panic!("{name} through acadrust: {e}"));
    work_in_the_last_window(&mut doc);
    doc
}

/// A line in the model and one sheet, made as a program that uses acadrust
/// makes it.
fn made_in_acadrust(name: &str) -> CadDocument {
    let mut doc = CadDocument::new();
    let line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(100.0, 50.0, 0.0));
    doc.add_entity(EntityType::Line(line)).unwrap();
    // As `new` gives it: at the origin, showing the model there at 1:1.
    let window = || EntityType::Viewport(Box::new(Viewport::new()));
    match name {
        // The only window on `Layout1`, put in its block: the LAYOUT names
        // no viewport at all.
        "acadrust-window-unlisted" => {
            doc.add_paper_space_entity(window()).unwrap();
        }
        // The same, put on the layout, whose list it then heads.
        "acadrust-window-alone" => {
            doc.add_entity_to_layout(window(), "Layout1").unwrap();
        }
        // That one, and a second window after it.
        "acadrust-two-windows" => {
            doc.add_entity_to_layout(window(), "Layout1").unwrap();
            doc.add_entity_to_layout(second_window(), "Layout1")
                .unwrap();
        }
        // The only window on a sheet of A3 with no margins, over all of it
        // and showing at 1:1 the part of the model that is as the sheet is.
        "acadrust-window-over-the-sheet" => {
            let mut window = Viewport::new();
            window.center = Vector3::new(210.0, 148.5, 0.0);
            window.view_center = window.center;
            (window.width, window.height) = (420.0, 297.0);
            window.view_height = 297.0;
            let window = EntityType::Viewport(Box::new(window));
            doc.add_entity_to_layout(window, "Layout1").unwrap();
            let layout = sheet(&mut doc, "Layout1");
            (layout.paper_width, layout.paper_height) = (420.0, 297.0);
            layout.plot_paper_units = 1;
            layout.min_limits = (0.0, 0.0);
            layout.max_limits = (420.0, 297.0);
        }
        // A sheet with the viewport `add_layout` gives it, its paper's own,
        // over the paper as a plotting program leaves it; and nothing else.
        "acadrust-paper-alone" => {
            doc.add_layout("Sheet").unwrap();
            lay_the_paper_out(&mut doc);
        }
        // The same with a window, being worked in when it was saved.
        "acadrust-paper-and-window" => {
            doc.add_layout("Sheet").unwrap();
            lay_the_paper_out(&mut doc);
            let window = doc.add_entity_to_layout(second_window(), "Sheet").unwrap();
            sheet(&mut doc, "Sheet").viewport = window;
        }
        // Another drawing attached, and one laid over it, each inserted
        // (#644).
        "acadrust-external-references" => {
            for (name, path, overlaid) in [
                ("site", r"C:\plans\site.dwg", false),
                ("survey", r"..\survey.dwg", true),
            ] {
                let mut block = BlockRecord::new(name);
                block.flags.is_xref = true;
                block.flags.is_xref_overlay = overlaid;
                block.xref_path = path.to_owned();
                doc.block_records.add(block).unwrap();
                let at = Vector3::new(10.0, 20.0, 0.0);
                doc.add_entity(EntityType::Insert(Insert::new(name, at)))
                    .unwrap();
            }
        }
        // A layer that is not plotted, and one that is (#641).
        "acadrust-layers-not-plotted" => {
            for (layer, plotted) in [("GUIDES", false), ("WALLS", true)] {
                let mut row = acadrust::tables::Layer::new(layer);
                row.is_plottable = plotted;
                doc.layers.add(row).unwrap();
            }
        }
        // Each vertical alignment, centred, of a text and, 200 to its
        // right, of an attribute definition; and a definition on its
        // baseline whose field is two long (#635).
        "acadrust-attribute-alignment" => {
            use TextVerticalAlignment as Of;
            use VerticalAlignment as To;
            let rows = [
                (Of::Baseline, To::Baseline),
                (Of::Bottom, To::Bottom),
                (Of::Middle, To::Middle),
                (Of::Top, To::Top),
            ];
            for (row, (of, to)) in rows.into_iter().enumerate() {
                let y = 50.0 + 30.0 * row as f64;
                let mut text = Text::new();
                text.value = "AB".to_owned();
                text.height = 10.0;
                text.insertion_point = Vector3::new(50.0, y, 0.0);
                text.alignment_point = Some(text.insertion_point);
                text.horizontal_alignment = TextHorizontalAlignment::Center;
                text.vertical_alignment = of;
                doc.add_entity(EntityType::Text(text)).unwrap();
                let mut definition = attribute(&format!("T{row}"), 250.0, y);
                definition.horizontal_alignment = HorizontalAlignment::Center;
                definition.vertical_alignment = to;
                doc.add_entity(EntityType::AttributeDefinition(definition))
                    .unwrap();
            }
            let mut long = attribute("LENGTH", 0.0, 0.0);
            long.field_length = 2;
            doc.add_entity(EntityType::AttributeDefinition(long))
                .unwrap();
        }
        _ => panic!("no document {name} is made here"),
    }
    doc
}

/// A definition of the attribute `tag` at a point, 10 high.
fn attribute(tag: &str, x: f64, y: f64) -> AttributeDefinition {
    let mut definition = AttributeDefinition::new(tag.to_owned(), "P".to_owned(), "AB".to_owned());
    definition.height = 10.0;
    definition.insertion_point = Vector3::new(x, y, 0.0);
    definition.alignment_point = definition.insertion_point;
    definition
}

/// A window beside the first on its sheet, showing another part of the model.
fn second_window() -> EntityType {
    let mut window = Viewport::new();
    window.center = Vector3::new(200.0, 150.0, 0.0);
    window.view_center = Vector3::new(50.0, 25.0, 0.0);
    EntityType::Viewport(Box::new(window))
}

/// The layout of a name.
fn sheet<'a>(doc: &'a mut CadDocument, name: &str) -> &'a mut Layout {
    let mut objects = doc.objects.values_mut();
    objects
        .find_map(|object| match object {
            ObjectType::Layout(layout) if layout.name == name => Some(layout),
            _ => None,
        })
        .expect("the layout")
}

/// `Sheet` on A3 with margins of 10, in millimetres, its first viewport over
/// all of it.
fn lay_the_paper_out(doc: &mut CadDocument) {
    let layout = sheet(doc, "Sheet");
    (layout.paper_width, layout.paper_height) = (420.0, 297.0);
    layout.plot_paper_units = 1;
    layout.plot_margin_left = 10.0;
    layout.plot_margin_bottom = 10.0;
    layout.plot_margin_right = 10.0;
    layout.plot_margin_top = 10.0;
    layout.min_limits = (-10.0, -10.0);
    layout.max_limits = (410.0, 287.0);
    let own = layout.viewport;
    for entity in doc.entities_mut() {
        if let EntityType::Viewport(viewport) = entity
            && viewport.common.handle == own
        {
            viewport.center = Vector3::new(200.0, 138.5, 0.0);
            viewport.view_center = viewport.center;
            (viewport.width, viewport.height) = (480.0, 320.0);
            viewport.view_height = 320.0;
        }
    }
}

/// Each layout's active viewport the last on its sheet, and every viewport
/// on, as they are once a drafter has worked in a window and saved.
fn work_in_the_last_window(doc: &mut CadDocument) {
    let mut last = std::collections::HashMap::new();
    for entity in doc.entities_mut() {
        if let EntityType::Viewport(viewport) = entity {
            viewport.status.is_on = true;
            last.insert(viewport.common.owner_handle, viewport.common.handle);
        }
    }
    for object in doc.objects.values_mut() {
        if let ObjectType::Layout(layout) = object
            && let Some(viewport) = last.get(&layout.block_record)
        {
            layout.viewport = *viewport;
        }
    }
}
