//! What reading a DWG holds in memory at once. In a test binary of its own,
//! with one test: the count is the whole process's.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

mod common;
use common::root;

/// The system's allocator, counting the bytes in use and their peak.
struct Counting;

static IN_USE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system's allocator as it came. The other
// methods are the trait's own, which go through these two.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let in_use = IN_USE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(in_use, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most that is held at once while `work` runs, beyond what was before.
fn peak_of<T>(work: impl FnOnce() -> T) -> usize {
    let before = IN_USE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    drop(work());
    PEAK.load(Ordering::Relaxed) - before
}

/// Extended data the reader has no use for is let go with the object it is
/// on: 100 dimensions with 12 KB each of another application's take next to
/// nothing more to read than the same dimensions without it.
#[test]
fn extended_data_of_no_use_here_is_not_held_while_a_drawing_is_read() {
    use acadrust::xdata::{ExtendedDataRecord, XDataValue};
    use acadrust::{DxfVersion, EntityType};
    const DIMENSIONS: usize = 100;
    const VALUES: usize = 4000;
    let path = root().join("test-data/dxf/valid/ezdxf-r2010-text-fills.dxf");
    let source = acadrust::DxfReader::from_reader(std::io::Cursor::new(fs::read(path).unwrap()))
        .and_then(|reader| reader.read())
        .unwrap();
    let dimension = source
        .entities()
        .find_map(|entity| match entity {
            EntityType::Dimension(dimension) => Some(dimension.clone()),
            _ => None,
        })
        .unwrap();
    let written = |version, values: usize| {
        let mut document = source.clone();
        document.version = version;
        document
            .app_ids
            .add(acadrust::tables::AppId::new("SOMEONE_ELSE"))
            .unwrap();
        for _ in 0..DIMENSIONS {
            let mut dimension = dimension.clone();
            let common = &mut dimension.base_mut().common;
            common.handle = acadrust::types::Handle::NULL;
            if values > 0 {
                let mut record = ExtendedDataRecord::new("SOMEONE_ELSE");
                for _ in 0..values {
                    record.add_value(XDataValue::Integer16(376));
                }
                common.extended_data.add_record(record);
            }
            document
                .add_entity(EntityType::Dimension(dimension))
                .unwrap();
        }
        acadrust::DwgWriter::write_to_vec(&document).unwrap()
    };
    for version in [DxfVersion::AC1015, DxfVersion::AC1021] {
        let [plain, laden] = [0, VALUES].map(|values| {
            let bytes = written(version, values);
            let file = cad_dwg::File::open(&bytes).unwrap();
            let records = cad_dwg::records(&file).unwrap();
            let dimensions = records.iter().filter(|r| r.kind == "DIMENSION").count();
            assert!(dimensions >= DIMENSIONS, "{version:?}: {dimensions}");
            drop(records);
            peak_of(|| cad_dwg::records(&file).unwrap())
        });
        // Three bytes a value: 1.2 MB of it in the file.
        let data = DIMENSIONS * VALUES * 3;
        assert!(
            laden < plain + data / 20,
            "{version:?}: {laden} bytes at once, {plain} without {data} of extended data"
        );
    }
}
