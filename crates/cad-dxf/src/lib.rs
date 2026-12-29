//! DXF import and export for the semantic drawing (DESIGN §24, ADR-0005).
//!
//! DXF is an interchange format here, not the document model: group codes
//! never leave this crate and `cad-document` knows nothing about DXF.
//!
//! Imported files are untrusted (§43). The reader is iterative, allocates in
//! proportion to what it actually imports, enforces size limits, and returns
//! a structured error — it never panics on any input.
//!
//! Unsupported content is counted and reported, never silently dropped
//! (§24.2, LOCKED). Round-tripping is *not* lossless when the report says
//! content was skipped.

#![cfg_attr(test, allow(clippy::float_cmp))]

mod dim_fill;
mod error;
mod export;
mod hatch;
mod image;
mod import;
mod mleader;
mod properties;
mod report;
mod spline;
mod text_codes;
mod wipeout;

pub use dim_fill::{dimension_groups, keeps_dimension_data};
pub use error::DxfError;
pub use export::{
    DrawingChanged, Export, code_page, export, export_bytes, export_records, unicode,
};
pub use import::{
    FIRST_VIEWPORT, Import, ImportLimits, OWN_VIEWPORT, Record, Section, from_code_page, import,
    import_records, import_with_limits, papers_own_viewports,
};
pub use report::ImportReport;
