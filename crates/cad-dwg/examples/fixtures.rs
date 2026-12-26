//! Writes the DWG fixtures (ADR-0036 §3): each DXF fixture named on the
//! command line, through acadrust, in the three versions, into
//! `test-data/dwg/valid/<name>.<version>.dwg`. The source goes through
//! this project's own DXF reader and writer first, so that every row an
//! entity names is defined: a DWG holds rows by handle and has no way to
//! say a name the file never defines, and the writer would drop it. Run
//! deliberately, like the screenshot baselines, and look at what the tests
//! make of the result:
//!
//! ```text
//! cargo run -p cad-dwg --example fixtures -- minimal-line ezdxf-r2010-mixed-content
//! ```
//!
//! A name ending in `.autocad` — `ezdxf-r2010-mtext.autocad` — is the same
//! drawing with the values AutoCAD writes and acadrust does not of itself
//! ([`as_autocad`]), from R2004, which is when they came.

use std::io::Cursor;
use std::path::Path;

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
        let plain = name.strip_suffix(".autocad");
        let source = root
            .join("test-data/dxf/valid")
            .join(format!("{}.dxf", plain.unwrap_or(&name)));
        let bytes = std::fs::read(&source).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
        let imported = cad_dxf::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let normalised = cad_dxf::export(&imported.drawing);
        let doc = DxfReader::from_reader(Cursor::new(normalised.into_bytes()))
            .and_then(|r| r.read())
            .unwrap_or_else(|e| panic!("{name} through acadrust: {e}"));
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            let mut doc = doc.clone();
            doc.version = version;
            if plain.is_some() {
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
