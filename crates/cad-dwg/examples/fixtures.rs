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

use std::io::Cursor;
use std::path::Path;

use acadrust::entities::EntityType;
use acadrust::objects::ObjectType;
use acadrust::{CadDocument, DwgWriter, DxfReader, DxfVersion};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        eprintln!("usage: fixtures <dxf fixture name without .dxf>...");
        std::process::exit(2);
    }
    for name in names {
        let source = root.join("test-data/dxf/valid").join(format!("{name}.dxf"));
        let bytes = std::fs::read(&source).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
        let imported = cad_dxf::import(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let normalised = cad_dxf::export(&imported.drawing);
        let mut doc = DxfReader::from_reader(Cursor::new(normalised.into_bytes()))
            .and_then(|r| r.read())
            .unwrap_or_else(|e| panic!("{name} through acadrust: {e}"));
        work_in_the_last_window(&mut doc);
        for version in [DxfVersion::AC1015, DxfVersion::AC1018, DxfVersion::AC1021] {
            let mut doc = doc.clone();
            doc.version = version;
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
