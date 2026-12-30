//! DXF export (ADR-0018: ASCII DXF, release 2000).
//!
//! The file has a HEADER with the drawing's settings and extents, an empty
//! CLASSES section, TABLES with the drawing's linetypes, layers, text
//! styles, and block records (and the viewport, view, UCS, application,
//! and dimension-style tables the release expects, empty or with their one
//! standard row), BLOCKS with model space, paper space, and every block
//! definition, ENTITIES with each entity's layer and — when they are not
//! its layer's — its colour, linetype, and lineweight, and OBJECTS with the
//! dictionary and layouts that tie the spaces together. Every record has a
//! handle and names its owner; handles follow entity IDs, so the output is
//! deterministic.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use cad_core::{Aabb, EntityId, LengthUnit, Point2, Vec2};
use cad_document::draw_order::{Painted, paint_key};
use cad_document::{
    ArcEntity, AttributeDefinitionEntity, Axis, BlockId, BlockReferenceEntity, BlockTable,
    CircleEntity, Color, Constraint, DimStyle, DimStyleId, DimensionEntity, Drawing,
    DrawingSettings, EllipseEntity, Entity, EntityRecord, Group, HatchEntity, HatchStyle, ImageDef,
    ImageDefId, ImageEntity, Justification, Kind, Layer, LayerState, Layout, LayoutArea, LayoutId,
    LayoutPlot, LayoutTable, LeaderEntity, LineEntity, Linetype, LinetypeDef, LinetypeTable,
    Lineweight, MLeaderContent, MLeaderEntity, MLeaderStyle, MLeaderStyleId, MTextEntity, Measure,
    Part, PointEntity, PolylineEntity, Properties, Reference, Revision, SplineEntity, TextEntity,
    TextStyle, TextStyleId, TextStyleTable, Touch, ViewportEntity, WipeoutEntity,
};

use crate::import::{Record, Section};
use crate::properties::{
    LAYER_FROZEN, LAYER_LOCKED, LINETYPE_ALIGNMENT_A, LINETYPE_BY_BLOCK, LINETYPE_BY_LAYER,
    color_to_dxf, lineweight_to_dxf, pattern_to_dxf,
};

/// The DXF release written, as stored in `$ACADVER`: R2000, the first
/// release with lineweights and MTEXT, and one every reader takes.
pub(crate) const ACADVER_R2000: &str = "AC1015";
/// The code page an ASCII file declares.
const CODEPAGE: &str = "ANSI_1252";
/// A paragraph's words are written in pieces of at most this many
/// characters (group 3), and the rest in group 1.
const MTEXT_PIECE: usize = 250;
/// The width-to-height ratio of the viewport that opens on the drawing.
const VIEW_ASPECT: f64 = 1.5;
/// The bit of a VIEWPORT's status (90) other programs always set. Ours to
/// 0.4.0 never did, nor wrote a viewport for the paper itself: a first
/// viewport without it is a window, which is how the reader tells the two
/// where there is no number (#631).
pub(crate) const VIEWPORT_ENABLED: i64 = 0x8000;

/// A record's handle: a hexadecimal number unique in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Handle(u64);

impl Handle {
    /// The owner of what has none: the root dictionary and the tables.
    const NONE: Self = Self(0);

    fn text(self) -> String {
        format!("{:X}", self.0)
    }
}

/// Hands out handles in order, so that the output is deterministic.
struct Handles(u64);

impl Handles {
    fn take(&mut self) -> Handle {
        let handle = Handle(self.0);
        self.0 += 1;
        handle
    }

    /// `$HANDSEED`: the first handle a reader may give to something new.
    fn seed(&self) -> Handle {
        Handle(self.0)
    }

    /// The handle taken last: the record being written.
    fn last(&self) -> Handle {
        Handle(self.0 - 1)
    }
}

/// A layout's records in the file being written (#184, #191): its block
/// record, its LAYOUT object, the name of its paper block, and one
/// handle per record kept on it.
struct SheetHandles {
    id: LayoutId,
    record: Handle,
    layout: Handle,
    block_name: String,
    kept: Vec<Handle>,
}

/// Group codes that hold a handle of another record: pointers and
/// owners. A kept record's are mapped to the file being written, or to
/// nothing when what they named was not kept.
fn is_handle_reference(code: i32) -> bool {
    (330..=369).contains(&code)
}

/// The records everything else points at. Allocated first, so their
/// handles do not depend on the drawing.
struct Structure {
    root: Handle,
    groups: Handle,
    layouts: Handle,
    plot_styles: Handle,
    plot_style: Handle,
    model_layout: Handle,
    paper_layout: Handle,
    model_space: Handle,
    paper_space: Handle,
    /// The layouts' records, in tab order; when there are any, they stand
    /// in for the one `Layout1` of a drawing with none.
    sheets: Vec<SheetHandles>,
    /// Handles the file's kept records had, uppercase, to the handles
    /// they have now.
    remap: HashMap<String, Handle>,
}

impl Structure {
    fn allocate(handles: &mut Handles, layouts: &LayoutTable) -> Self {
        let mut structure = Self {
            root: handles.take(),
            groups: handles.take(),
            layouts: handles.take(),
            plot_styles: handles.take(),
            plot_style: handles.take(),
            model_layout: handles.take(),
            paper_layout: handles.take(),
            model_space: handles.take(),
            paper_space: handles.take(),
            sheets: Vec::new(),
            remap: HashMap::new(),
        };
        // A layout's paper block keeps the name the file gave it, unless
        // an earlier layout's has it — a file's two records, or two
        // blocks, named alike. One made here, or one whose name is taken,
        // takes the next name a writer would give it: no two blocks share
        // a name.
        let mut block_names: Vec<String> = Vec::new();
        let keeps_name: Vec<bool> = layouts
            .iter()
            .filter(|(id, _)| *id != LayoutId::MODEL)
            .map(|(_, layout)| {
                let name = layout.block_name.to_uppercase();
                let keeps = !name.is_empty() && !block_names.contains(&name);
                if keeps {
                    block_names.push(name);
                }
                keeps
            })
            .collect();
        let sheets = layouts.iter().filter(|(id, _)| *id != LayoutId::MODEL);
        for (index, ((id, layout), keeps_name)) in sheets.zip(keeps_name).enumerate() {
            // The first layout takes the handles a drawing without any
            // gives its one `Layout1`, so a file of ours read back writes
            // the same bytes again.
            let (record, layout_handle) = if index == 0 {
                (structure.paper_space, structure.paper_layout)
            } else {
                (handles.take(), handles.take())
            };
            let block_name = if keeps_name {
                layout.block_name.clone()
            } else {
                let name = std::iter::once("*Paper_Space".to_owned())
                    .chain((0..).map(|n| format!("*Paper_Space{n}")))
                    .find(|name| !block_names.contains(&name.to_uppercase()))
                    .expect("some name is free");
                block_names.push(name.to_uppercase());
                name
            };
            let kept: Vec<Handle> = layout
                .kept_entities
                .iter()
                .map(|_| handles.take())
                .collect();
            if !layout.block_record_handle.is_empty() {
                structure
                    .remap
                    .insert(layout.block_record_handle.clone(), record);
            }
            if let Some((_, old)) = layout.kept.iter().find(|(code, _)| *code == 5) {
                structure
                    .remap
                    .insert(old.trim().to_uppercase(), layout_handle);
            }
            for (entity, handle) in layout.kept_entities.iter().zip(&kept) {
                if let Some((_, old)) = entity.groups.iter().find(|(code, _)| *code == 5) {
                    structure.remap.insert(old.trim().to_uppercase(), *handle);
                }
            }
            structure.sheets.push(SheetHandles {
                id,
                record,
                layout: layout_handle,
                block_name,
                kept,
            });
        }
        structure
    }
}

/// What a layer state keeps, as the mask of its XRECORD (91): on,
/// frozen, locked, colour, linetype, and lineweight.
const LAYER_STATE_MASK: i64 = 1 | 2 | 4 | 32 | 64 | 128;

/// Whether the drawing needs its multileader styles written (#240): it
/// has a multileader, or a style that is not a new drawing's.
fn has_mleader_styles(drawing: &Drawing) -> bool {
    let styles = drawing.mleader_styles();
    styles.len() > 1
        || styles
            .get(MLeaderStyleId::FIRST)
            .is_some_and(|standard| *standard != MLeaderStyle::named(MLeaderStyle::STANDARD))
        || has_mleaders(drawing)
}

/// Whether the drawing holds a multileader, in a space or a block.
fn has_mleaders(drawing: &Drawing) -> bool {
    drawing
        .every_entity()
        .any(|entity| matches!(entity, Entity::MLeader(_)))
}

/// The `ACAD_MLEADERSTYLE` dictionary's handle and each style's MLEADERSTYLE
/// object's, in table order.
struct MLeaderStyleHandles {
    dictionary: Handle,
    rows: Vec<(MLeaderStyleId, Handle)>,
}

impl MLeaderStyleHandles {
    fn of(&self, id: MLeaderStyleId) -> Handle {
        self.rows
            .iter()
            .find(|(row, _)| *row == id)
            .or_else(|| self.rows.first())
            .map_or(Handle::NONE, |(_, handle)| *handle)
    }
}

/// Whether the drawing holds a wipeout, in any space.
/// Where a drawing's pictures go (ADR-0042 §4): the image dictionary
/// (`ACAD_IMAGE_DICT`), the raster variables (`ACAD_IMAGE_VARS`), the
/// dictionary of our copies (`CADSLATE_IMAGES`), and per definition its
/// IMAGEDEF and its copy's XRECORD; and each image's IMAGEDEF_REACTOR,
/// taken as the image is written, with the image it reacts to.
struct ImageHandles {
    dictionary: Handle,
    variables: Handle,
    copies: Handle,
    defs: Vec<(ImageDefId, Handle, Handle)>,
    reactors: Vec<(ImageDefId, Handle, Handle)>,
}

impl ImageHandles {
    fn of(&self, id: ImageDefId) -> Option<Handle> {
        self.defs
            .iter()
            .find(|(def, ..)| *def == id)
            .map(|(_, handle, _)| *handle)
    }
}

/// Whether the drawing writes raster variables: images to frame, or their
/// frames hidden.
fn has_image_variables(drawing: &Drawing) -> bool {
    !drawing.image_defs().is_empty() || !drawing.settings().image_frame
}

fn has_wipeouts(drawing: &Drawing) -> bool {
    drawing
        .every_entity()
        .any(|entity| matches!(entity, Entity::Wipeout(_)))
}

/// The entities of `space` in the order they are painted (#226,
/// ADR-0032): how a space's records are written. A reader paints the
/// records of a space in the order it reads them, so that order is the
/// drawing order, and the file needs no table of it. A drawing nobody
/// reorders, with no area made after a stroke, is written in ID order.
fn records_in(drawing: &Drawing, space: LayoutId) -> Vec<EntityId> {
    let mut painted_as = drawing.blocks().all_painted();
    let mut painted: Vec<(i16, Painted, EntityId)> = drawing
        .records()
        .filter(|(_, record)| record.space == space)
        .map(|(id, record)| paint_key(id, record.order, painted_as(&record.entity)))
        .collect();
    painted.sort_unstable();
    painted.into_iter().map(|(_, _, id)| id).collect()
}

/// The drawing as the bytes of a DXF file (#358): [`export`]'s text in
/// its code page, Windows-1252, every character the code page has written
/// as itself — `—`, `²`, `×`, `Ø`, `°` — as AutoCAD writes them, and only
/// the others as `\U+XXXX` escapes. A reader that does not decode escapes
/// shows these characters right; one that does reads the same text.
pub fn export_bytes(drawing: &Drawing) -> Vec<u8> {
    code_page(&export(drawing))
}

/// `text`, all ASCII with `\U+XXXX` escapes, as the characters a Unicode
/// string holds — a DWG's of R2007 or later (#428): each escape of a
/// character outside ASCII as that character, and the escape of a
/// backslash that `escaped` writes before a literal `\U+` as it is, so
/// the text reads back as it was.
pub fn unicode(text: &str) -> String {
    crate::import::unescaped(text, |c| !c.is_ascii()).into_owned()
}

/// `text`, all ASCII with `\U+XXXX` escapes, in Windows-1252: each escape
/// of a character the code page has as its byte, the others as written.
pub fn code_page(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'U') && bytes.get(i + 2) == Some(&b'+') {
            let byte = text
                .get(i + 3..i + 7)
                .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|d| u32::from_str_radix(d, 16).ok())
                .and_then(char::from_u32)
                .and_then(to_windows_1252);
            if let Some(byte) = byte {
                out.push(byte);
                i += 7;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// The Windows-1252 byte of a character outside ASCII, if it has one.
fn to_windows_1252(c: char) -> Option<u8> {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    match u32::from(c) {
        0xA0..=0xFF => u8::try_from(u32::from(c)).ok(),
        _ => HIGH
            .iter()
            .position(|h| *h == c)
            // The five bytes the code page leaves undefined stand for nothing.
            .filter(|at| ![0x01, 0x0D, 0x0F, 0x10, 0x1D].contains(at))
            .and_then(|at| u8::try_from(0x80 + at).ok()),
    }
}

/// Serialises the drawing as ASCII DXF.
///
/// Output is deterministic: entities are written in `EntityId` order with
/// handles in that order, and coordinates use the shortest decimal form
/// that reads back to exactly the same `f64`.
pub fn export(drawing: &Drawing) -> String {
    Export::begin(drawing)
        .finish(drawing)
        .expect("a borrowed drawing cannot change")
}

/// The drawing changed while an export in slices was under way: what was
/// written no longer describes it, and the job is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawingChanged;

/// Where an export in slices has got to.
enum Phase {
    /// The next dimension's anonymous block to write, in BLOCKS.
    DimensionBlocks(usize),
    /// The next record to write, in ENTITIES.
    Entities(usize),
    Done,
}

/// An export in slices (#178, ADR-0024): begun at one revision of the
/// drawing, it writes as many records per step as it is given, so an
/// autosave can share the main thread with the frames between steps. A
/// change to the drawing meanwhile ends it. Stepped to the end in one go,
/// it is [`export`].
pub struct Export {
    body: Writer,
    revision: Revision,
    structure: Structure,
    dimensions: Vec<(DimensionEntity, Properties)>,
    dimension_records: Vec<Handle>,
    /// Every entity's ID, in the order their records are written.
    ids: Vec<EntityId>,
    phase: Phase,
}

impl std::fmt::Debug for Export {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (phase, at) = match self.phase {
            Phase::DimensionBlocks(n) => ("dimension blocks", n),
            Phase::Entities(n) => ("entities", n),
            Phase::Done => ("done", 0),
        };
        f.debug_struct("Export")
            .field("revision", &self.revision)
            .field("phase", &phase)
            .field("at", &at)
            .field("written", &self.body.out.len())
            .finish()
    }
}

impl Export {
    /// Writes everything before the first record: the classes, the tables,
    /// and the block definitions.
    pub fn begin(drawing: &Drawing) -> Self {
        Self::begin_with(drawing, false)
    }

    fn begin_with(drawing: &Drawing, collect: bool) -> Self {
        let mut handles = Handles(1);
        let structure = Structure::allocate(&mut handles, drawing.layouts());
        // One block record per definition, in table order; the record is
        // what a definition's entities name as their owner.
        let block_records: Vec<Handle> = drawing
            .blocks()
            .iter()
            .filter(|(id, _)| *id != BlockId::FIRST)
            .map(|_| handles.take())
            .collect();
        // One anonymous block per dimension, holding its geometry as our
        // layout draws it, for a reader that does not lay dimensions out.
        let dimensions = dimensions_in_write_order(drawing);
        let dimension_records: Vec<Handle> = dimensions.iter().map(|_| handles.take()).collect();
        let mleader_styles = has_mleader_styles(drawing).then(|| MLeaderStyleHandles {
            dictionary: handles.take(),
            rows: drawing
                .mleader_styles()
                .iter()
                .map(|(id, _)| (id, handles.take()))
                .collect(),
        });
        // The pictures' objects, before any image names its definition
        // (ADR-0042).
        let images = has_image_variables(drawing).then(|| ImageHandles {
            dictionary: handles.take(),
            variables: handles.take(),
            copies: handles.take(),
            defs: drawing
                .image_defs()
                .iter()
                .map(|(id, _)| (id, handles.take(), handles.take()))
                .collect(),
            reactors: Vec::new(),
        });
        // A handle per group, taken before any entity is written, so a
        // member can name its group among its reactors (#358).
        let group_handles: Vec<Handle> = drawing.groups().iter().map(|_| handles.take()).collect();
        let mut reactors: HashMap<EntityId, Vec<Handle>> = HashMap::new();
        for ((_, group), handle) in drawing.groups().iter().zip(&group_handles) {
            for member in &group.members {
                reactors.entry(*member).or_default().push(*handle);
            }
        }
        let mut body = Writer {
            out: String::new(),
            groups: collect.then(Vec::new),
            handles,
            dimensions_named: 0,
            paper: false,
            viewports_written: 0,
            own_viewports: HashMap::new(),
            grouped: HashSet::new(),
            member_handles: HashMap::new(),
            group_handles,
            reactors,
            pending_reactors: Vec::new(),
            row_handles: HashMap::new(),
            layer_states: None,
            mleader_styles,
            images,
            block_record_handles: drawing
                .blocks()
                .iter()
                .map(|(id, _)| id)
                .filter(|id| *id != BlockId::FIRST)
                .zip(block_records.iter().copied())
                .collect(),
        };
        // Entities a group holds or a constraint refers to: the objects
        // name them by handle (#214, #271).
        body.grouped = drawing
            .groups()
            .iter()
            .flat_map(|(_, group)| group.members.iter().copied())
            .chain(
                drawing
                    .constraints()
                    .iter()
                    .flat_map(|(_, c)| c.references.iter().map(|r| r.entity)),
            )
            .collect();
        body.group(0, "SECTION");
        body.group(2, "CLASSES");
        body.classes(drawing);
        body.group(0, "ENDSEC");
        body.section("TABLES", |w| {
            w.tables(drawing, &structure, &block_records, &dimension_records);
        });
        body.group(0, "SECTION");
        body.group(2, "BLOCKS");
        body.blocks(drawing, &structure, &block_records);
        // The ENTITIES section is the model's; a layout's entities are in
        // its paper block (#191).
        let ids = records_in(drawing, LayoutId::MODEL);
        Self {
            body,
            revision: drawing.revision(),
            structure,
            dimensions,
            dimension_records,
            ids,
            phase: Phase::DimensionBlocks(0),
        }
    }

    /// Writes up to `budget` more records — a dimension's block counts as
    /// one — and says whether the file is complete.
    pub fn step(&mut self, drawing: &Drawing, budget: usize) -> Result<bool, DrawingChanged> {
        if drawing.revision() != self.revision {
            return Err(DrawingChanged);
        }
        let mut left = budget;
        loop {
            match self.phase {
                Phase::DimensionBlocks(n) if n < self.dimensions.len() => {
                    if left == 0 {
                        return Ok(false);
                    }
                    let (dimension, properties) = &self.dimensions[n];
                    self.body.dimension_block(
                        drawing,
                        n,
                        dimension,
                        *properties,
                        self.dimension_records[n],
                    );
                    self.phase = Phase::DimensionBlocks(n + 1);
                    left -= 1;
                }
                Phase::DimensionBlocks(_) => {
                    self.body.group(0, "ENDSEC");
                    self.body.group(0, "SECTION");
                    self.body.group(2, "ENTITIES");
                    self.phase = Phase::Entities(0);
                }
                Phase::Entities(n) if n < self.ids.len() => {
                    if left == 0 {
                        return Ok(false);
                    }
                    if let Some(record) = drawing.record(self.ids[n]) {
                        self.body.record_of(
                            self.ids[n],
                            record,
                            self.structure.model_space,
                            drawing,
                        );
                    }
                    self.phase = Phase::Entities(n + 1);
                    left -= 1;
                }
                Phase::Entities(_) => {
                    self.body.group(0, "ENDSEC");
                    let structure = &self.structure;
                    self.body
                        .section("OBJECTS", |w| w.objects(structure, drawing));
                    self.body.group(0, "EOF");
                    self.phase = Phase::Done;
                }
                Phase::Done => return Ok(true),
            }
        }
    }

    /// Writes whatever is left and returns the file: the header, which
    /// names the first free handle, in front of the body.
    pub fn finish(self, drawing: &Drawing) -> Result<String, DrawingChanged> {
        Ok(self.finish_both(drawing)?.0)
    }

    /// The text and, when they were collected, the groups: the header's
    /// then the body's.
    fn finish_both(
        mut self,
        drawing: &Drawing,
    ) -> Result<(String, Vec<(i32, String)>), DrawingChanged> {
        self.step(drawing, usize::MAX)?;
        let mut header = Writer {
            out: String::new(),
            groups: self.body.groups.is_some().then(Vec::new),
            handles: Handles(0),
            dimensions_named: 0,
            paper: false,
            viewports_written: 0,
            own_viewports: HashMap::new(),
            grouped: HashSet::new(),
            member_handles: HashMap::new(),
            group_handles: Vec::new(),
            reactors: HashMap::new(),
            pending_reactors: Vec::new(),
            row_handles: HashMap::new(),
            layer_states: None,
            mleader_styles: self.body.mleader_styles.take(),
            images: None,
            block_record_handles: HashMap::new(),
        };
        header.section("HEADER", |w| w.header(drawing, self.body.handles.seed()));
        let mut groups = header.groups.take().unwrap_or_default();
        groups.extend(self.body.groups.take().unwrap_or_default());
        Ok((header.out + &self.body.out, groups))
    }
}

/// The export as records (ADR-0036): the very groups `export` writes,
/// cut at each record's start — a `0` group, or a `9` in the HEADER —
/// and placed in their sections, for another writer to encode. The
/// section markers themselves (`SECTION`, `ENDSEC`, `EOF`) are not
/// records; `TABLE`, `ENDTAB`, `BLOCK`, `ENDBLK`, and `CLASS` are.
pub fn export_records(drawing: &Drawing) -> Vec<Record> {
    let (_, groups) = Export::begin_with(drawing, true)
        .finish_both(drawing)
        .expect("a borrowed drawing cannot change");
    records_of(groups)
}

fn records_of(groups: Vec<(i32, String)>) -> Vec<Record> {
    let mut out: Vec<Record> = Vec::new();
    let mut section: Option<Section> = None;
    let mut naming_section = false;
    let mut current: Option<Record> = None;
    for (code, value) in groups {
        if naming_section {
            naming_section = false;
            if code == 2 {
                section = match value.as_str() {
                    "HEADER" => Some(Section::Header),
                    "CLASSES" => Some(Section::Classes),
                    "TABLES" => Some(Section::Tables),
                    "BLOCKS" => Some(Section::Blocks),
                    "ENTITIES" => Some(Section::Entities),
                    "OBJECTS" => Some(Section::Objects),
                    _ => None,
                };
                continue;
            }
        }
        let starts_record = code == 0 || (code == 9 && section == Some(Section::Header));
        if !starts_record {
            if let Some(record) = &mut current {
                record.groups.push((code, value));
            }
            continue;
        }
        out.extend(current.take());
        match (code, value.as_str()) {
            (0, "SECTION") => naming_section = true,
            (0, "ENDSEC") => section = None,
            (0, "EOF") => break,
            _ => {
                if let Some(section) = section {
                    current = Some(Record {
                        section,
                        kind: value,
                        groups: Vec::new(),
                    });
                }
            }
        }
    }
    out.extend(current);
    out
}

struct Writer {
    out: String,
    /// The groups written, kept when the export is wanted as records
    /// (`export_records`) rather than as text.
    groups: Option<Vec<(i32, String)>>,
    handles: Handles,
    /// DIMENSION records written so far: the next one's block is `*D` and
    /// this number plus one, which is the order `dimension_blocks` writes
    /// them in.
    dimensions_named: usize,
    /// Inside a layout's paper block: every entity is flagged as paper (67).
    paper: bool,
    /// VIEWPORT records written in the current paper block: the next
    /// one's number (69).
    viewports_written: usize,
    /// The paper's own viewport written in each paper block, by the
    /// block's record: the one its LAYOUT names as active (331).
    own_viewports: HashMap<Handle, Handle>,
    /// The entities some group holds, and the handles they were written
    /// under, which their GROUP objects name (#214).
    grouped: HashSet<EntityId>,
    member_handles: HashMap<EntityId, Handle>,
    /// Each group's GROUP object's handle, in table order, and the groups
    /// each member is in: a member names them as its persistent reactors,
    /// as AutoCAD writes it, or an audit adds them (#358). The next
    /// entity's, while its record is written.
    group_handles: Vec<Handle>,
    reactors: HashMap<EntityId, Vec<Handle>>,
    pending_reactors: Vec<Handle>,
    /// The handles the LAYER and LTYPE rows were written under, by kind
    /// and upper-case name, which a layer state names them by (#228).
    row_handles: HashMap<(&'static str, String), Handle>,
    /// The LAYER table's handle and its extension dictionary's, when the
    /// drawing has layer states to keep there (#228).
    layer_states: Option<(Handle, Handle)>,
    /// Where the multileader styles go, when the drawing needs them (#240).
    mleader_styles: Option<MLeaderStyleHandles>,
    /// Each block's BLOCK_RECORD, which a multileader's block note and a
    /// style's default block name it by (#241).
    block_record_handles: HashMap<BlockId, Handle>,
    /// Where the pictures go, when the drawing has images or hides their
    /// frames (ADR-0042).
    images: Option<ImageHandles>,
}

/// Every dimension, with its properties, in the order their DIMENSION
/// records are written, so that the n-th DIMENSION written owns the n-th
/// anonymous block: each layout's, in its paper block, in table order;
/// then those inside block definitions, in table order; then the model's,
/// in ENTITIES (#392). [`Writer::blocks`] and the entities' phase are
/// that order.
fn dimensions_in_write_order(drawing: &Drawing) -> Vec<(DimensionEntity, Properties)> {
    let mut out = Vec::new();
    let mut take = |record: &EntityRecord| {
        if let Entity::Dimension(dimension) = &*record.entity {
            out.push((dimension.clone(), record.properties));
        }
    };
    let in_space = |space| {
        records_in(drawing, space)
            .into_iter()
            .filter_map(|id| drawing.record(id))
    };
    for (id, _) in drawing.layouts().iter() {
        if id != LayoutId::MODEL {
            in_space(id).for_each(&mut take);
        }
    }
    for (id, block) in drawing.blocks().iter() {
        if id != BlockId::FIRST {
            block.entities.iter().for_each(&mut take);
        }
    }
    in_space(LayoutId::MODEL).for_each(&mut take);
    out
}

/// A value as an AC1015 file holds it: ASCII as it is, every other
/// character as AutoCAD writes it, `\U+XXXX` — one per UTF-16 unit — since
/// the file declares the Windows-1252 code page and a reader decodes it so
/// (#358). A backslash that would start such an escape is itself one,
/// `\U+005C`, so words that happen to read `\U+0041` are not taken for
/// the character (#394). Read back by the import as the characters they
/// were.
fn escaped(value: &str) -> std::borrow::Cow<'_, str> {
    const ESCAPE: &str = "\\U+";
    if value.is_ascii() && !value.contains(ESCAPE) {
        return std::borrow::Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 8);
    for (at, c) in value.char_indices() {
        if c == '\\' && value[at..].starts_with(ESCAPE) {
            out.push_str("\\U+005C");
        } else if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                write!(out, "\\U+{unit:04X}").expect("writing to a String cannot fail");
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// `value` with each control character but a tab a space, so it stays on
/// its line of the file (#430) and reads back as it is written.
fn control_spaced(value: &str) -> std::borrow::Cow<'_, str> {
    let control = |c: char| c.is_control() && c != '\t';
    if !value.chars().any(control) {
        return std::borrow::Cow::Borrowed(value);
    }
    std::borrow::Cow::Owned(
        value
            .chars()
            .map(|c| if control(c) { ' ' } else { c })
            .collect(),
    )
}

/// `value` as a DXF file holds it: a caret there begins the code of a
/// control character, `^I` for a tab, and one of its own is `^` and a
/// space (#637).
fn careted(value: &str) -> std::borrow::Cow<'_, str> {
    if !value.contains('^') {
        return std::borrow::Cow::Borrowed(value);
    }
    std::borrow::Cow::Owned(value.replace('^', "^ "))
}

/// The name of the n-th dimension's anonymous block, counting from one.
fn dimension_block_name(n: usize) -> String {
    format!("*D{n}")
}

/// The plot settings' groups for `plot` (#208): the rotation (73), the
/// plot type (74), the window's corners (48, 49, 140, 141), the scale
/// (142 over 143), and the flags (70, bit 16) with the standard scale (75)
/// that say a fit — the flags as `groups` had them otherwise.
fn plot_groups(plot: &LayoutPlot, groups: &[(i32, String)]) -> Vec<(i32, String)> {
    let flags = groups
        .iter()
        .find(|(code, _)| *code == 70)
        .and_then(|(_, value)| value.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let (kind, window) = match plot.area {
        LayoutArea::Layout => (5, None),
        LayoutArea::Extents => (1, None),
        LayoutArea::Window(window) => (4, Some(window)),
    };
    let window = window.unwrap_or_else(|| Aabb::from_points(Point2::ORIGIN, Point2::ORIGIN));
    let (flags, standard, paper, drawing) = match plot.scale {
        None => (flags | 16, 0, 1.0, 1.0),
        Some(scale) => (flags & !16, 16, scale, 1.0),
    };
    vec![
        (48, format_real(window.min().x)),
        (49, format_real(window.min().y)),
        (140, format_real(window.max().x)),
        (141, format_real(window.max().y)),
        (142, format_real(paper)),
        (143, format_real(drawing)),
        (70, flags.to_string()),
        (73, plot.turns.to_string()),
        (74, kind.to_string()),
        (75, standard.to_string()),
    ]
}

/// A kept LAYOUT's groups as the layout is now: its name and its tab's
/// place, `order`, in the first groups 1 and 71 after the `AcDbLayout`
/// marker. The place is the layout's in the table, not the file's, which
/// another layout written beside it — a paper block no LAYOUT named, read
/// as a layout of its own — may have taken, so the file read again puts
/// them in the order they were written. Its limits (10, 20, 11, 21) are
/// where the sheet lies, once the paper is another or held another way than
/// the file had it: a reader may take them for the paper, as a plot takes
/// the plot settings (ADR-0044).
fn layout_groups_as_now(
    groups: &[(i32, String)],
    layout: &Layout,
    order: i64,
) -> Vec<(i32, String)> {
    let mut out = groups.to_vec();
    let start = out
        .iter()
        .position(|(code, value)| *code == 100 && value.trim() == "AcDbLayout")
        .unwrap_or(0);
    if let Some(slot) = out[start..].iter_mut().find(|(code, _)| *code == 1) {
        slot.1 = layout.name.clone();
    }
    if let Some(slot) = out[start..].iter_mut().find(|(code, _)| *code == 71) {
        slot.1 = order.to_string();
    }
    // Plot settings set here (#208) replace the file's.
    if let Some(plot) = layout.plot.as_deref() {
        for (code, value) in plot_groups(plot, &out) {
            match out.iter_mut().find(|(c, _)| *c == code) {
                Some(slot) => slot.1 = value,
                None => out.push((code, value)),
            }
        }
    }
    // A sheet set here (#194) replaces the plot settings' paper size.
    if layout.paper_size.is_some() {
        let size = layout.paper();
        for (code, value) in [(44, size.x), (45, size.y)] {
            match out.iter_mut().find(|(c, _)| *c == code) {
                Some(slot) => slot.1 = format_real(value),
                None => out.push((code, format_real(value))),
            }
        }
    }
    let as_read = Layout {
        plot: None,
        paper_size: None,
        ..layout.clone()
    };
    let sheet = layout.sheet();
    if sheet != as_read.sheet() {
        let (min, max) = (sheet.min(), sheet.max());
        for (code, value) in [(10, min.x), (20, min.y), (11, max.x), (21, max.y)] {
            if let Some(slot) = out[start..].iter_mut().find(|(c, _)| *c == code) {
                slot.1 = format_real(value);
            }
        }
    }
    out
}

impl Writer {
    /// One group: the code right-aligned in three columns, then the value.
    fn group(&mut self, code: i32, value: &str) {
        let value = escaped(value);
        // A value is one line of the file: a line break or another control
        // character a DWG's length-counted string may hold (#430) is a
        // space there, as the reader takes one in a text's words, so the
        // file saved again is the file read. The records a DWG is written
        // from keep the character itself, and a caret as it is.
        let spaced = control_spaced(&value);
        let line = careted(&spaced);
        debug_assert!(
            !line.contains(['\n', '\r']),
            "a group value is one line: {line:?}"
        );
        writeln!(self.out, "{code:>3}\n{line}").expect("writing to a String cannot fail");
        if let Some(groups) = &mut self.groups {
            groups.push((code, value.into_owned()));
        }
    }

    fn real(&mut self, code: i32, value: f64) {
        self.group(code, &format_real(value));
    }

    fn int(&mut self, code: i32, value: i64) {
        self.group(code, &value.to_string());
    }

    fn handle(&mut self, code: i32, handle: Handle) {
        self.group(code, &handle.text());
    }

    /// A point in groups `code`, `code + 10`, `code + 20`; the Z is zero.
    fn point(&mut self, code: i32, point: Point2) {
        self.real(code, point.x);
        self.real(code + 10, point.y);
        self.real(code + 20, 0.0);
    }

    fn section(&mut self, name: &str, body: impl FnOnce(&mut Self)) {
        self.group(0, "SECTION");
        self.group(2, name);
        body(self);
        self.group(0, "ENDSEC");
    }

    // ── HEADER ──

    /// `$ACADVER` and the code page; the drawing's unit; the settings for
    /// new objects, when they are not a new drawing's; the extents; and
    /// the first free handle.
    fn header(&mut self, drawing: &Drawing, seed: Handle) {
        let linetypes = drawing.linetypes();
        self.group(9, "$ACADVER");
        self.group(1, ACADVER_R2000);
        self.group(9, "$DWGCODEPAGE");
        self.group(3, CODEPAGE);
        // Attributes are shown as their definitions say (#183).
        self.group(9, "$ATTMODE");
        self.int(70, 1);
        if let Some(unit) = drawing.unit() {
            self.group(9, "$INSUNITS");
            self.int(70, insunits_code(unit));
        }
        let settings = drawing.settings();
        let defaults = DrawingSettings::default();
        if settings.current_layer != defaults.current_layer
            && let Some(layer) = drawing.layers().get(settings.current_layer)
        {
            self.group(9, "$CLAYER");
            self.group(8, &layer.name);
        }
        if settings.current_color != defaults.current_color {
            self.group(9, "$CECOLOR");
            self.int(62, color_to_dxf(settings.current_color));
        }
        if settings.current_linetype != defaults.current_linetype {
            self.group(9, "$CELTYPE");
            self.group(6, &linetype_name(settings.current_linetype, linetypes));
        }
        if settings.current_lineweight != defaults.current_lineweight {
            self.group(9, "$CELWEIGHT");
            self.int(370, lineweight_to_dxf(settings.current_lineweight));
        }
        if settings.current_dim_style != DimStyleId::FIRST
            && let Some(style) = drawing.dim_styles().get(settings.current_dim_style)
        {
            self.group(9, "$DIMSTYLE");
            self.group(2, &style.name);
        }
        if settings.current_text_style != TextStyleId::FIRST
            && let Some(style) = drawing.text_styles().get(settings.current_text_style)
        {
            self.group(9, "$TEXTSTYLE");
            self.group(7, &style.name);
        }
        // The multileader style new ones take, by its MLEADERSTYLE (#240).
        if settings.current_mleader_style != MLeaderStyleId::FIRST
            && let Some(styles) = &self.mleader_styles
        {
            let style = styles.of(settings.current_mleader_style);
            self.group(9, "$CMLEADERSTYLE");
            self.handle(340, style);
        }
        // Exactly the default is left out; any other value is written as it is.
        #[allow(clippy::float_cmp)]
        if settings.ltscale != defaults.ltscale {
            self.group(9, "$LTSCALE");
            self.real(40, settings.ltscale);
        }
        // The point style (#198): the mode and the size, in drawing units.
        if settings.point_style.mode != defaults.point_style.mode {
            self.group(9, "$PDMODE");
            self.int(70, i64::from(settings.point_style.mode));
        }
        // The size always: a file without it is AutoCAD's default, 0 — a
        // size relative to the screen — which ours, 1 in drawing units, is
        // not; a DWG's header would be given that 0 and read so (#432).
        self.group(9, "$PDSIZE");
        self.real(40, settings.point_style.size);
        // A circle's may overflow where its centre and radius do not (#563).
        let finite = |extents: &Aabb| extents.min().is_finite() && extents.max().is_finite();
        if let Some(extents) = drawing.extents().filter(finite) {
            self.group(9, "$EXTMIN");
            self.point(10, extents.min());
            self.group(9, "$EXTMAX");
            self.point(10, extents.max());
        }
        self.group(9, "$HANDSEED");
        self.handle(5, seed);
    }

    // ── TABLES ──

    fn tables(
        &mut self,
        drawing: &Drawing,
        structure: &Structure,
        block_records: &[Handle],
        dimension_records: &[Handle],
    ) {
        let linetypes = drawing.linetypes();
        self.table("VPORT", 1, |w, table| {
            w.row("VPORT", table, "AcDbViewportTableRecord");
            w.viewport(drawing);
        });
        // The ByBlock and ByLayer rows every file of this release carries,
        // then the drawing's own, Continuous first.
        self.table("LTYPE", linetypes.len() + 2, |w, table| {
            for name in ["ByBlock", "ByLayer"] {
                let handle = w.row("LTYPE", table, "AcDbLinetypeTableRecord");
                w.row_handles.insert(("LTYPE", name.to_uppercase()), handle);
                w.linetype(&LinetypeDef {
                    name: name.to_owned(),
                    description: String::new(),
                    pattern: Vec::new(),
                });
            }
            for (_, def) in linetypes.iter() {
                let handle = w.row("LTYPE", table, "AcDbLinetypeTableRecord");
                w.row_handles
                    .insert(("LTYPE", def.name.to_uppercase()), handle);
                w.linetype(def);
            }
        });
        // Layer states live in the LAYER table's extension dictionary.
        let states = (!drawing.layer_states().is_empty()).then(|| self.handles.take());
        self.table_with("LAYER", drawing.layers().len(), states, |w, table| {
            if let Some(dictionary) = states {
                w.layer_states = Some((table, dictionary));
            }
            for (_, layer) in drawing.layers().iter() {
                let handle = w.row("LAYER", table, "AcDbLayerTableRecord");
                w.row_handles
                    .insert(("LAYER", layer.name.to_uppercase()), handle);
                w.layer(layer, linetypes, structure.plot_style);
            }
        });
        self.table("STYLE", drawing.text_styles().len(), |w, table| {
            for (_, style) in drawing.text_styles().iter() {
                let handle = w.row("STYLE", table, "AcDbTextStyleTableRecord");
                w.row_handles
                    .insert(("STYLE", style.name.to_uppercase()), handle);
                w.text_style(style);
            }
        });
        // Named views (#235): a paper-space view is flagged (70, 1).
        self.table("VIEW", drawing.views().len(), |w, table| {
            for (_, view) in drawing.views().iter() {
                w.row("VIEW", table, "AcDbViewTableRecord");
                w.group(2, &view.name);
                w.int(70, i64::from(view.space != LayoutId::MODEL));
                w.real(40, view.height);
                w.real(10, view.center.x);
                w.real(20, view.center.y);
                w.real(41, view.width);
                // Looking down the Z axis.
                w.real(11, 0.0);
                w.real(21, 0.0);
                w.real(31, 1.0);
                w.point(12, Point2::ORIGIN);
                w.real(42, 50.0);
                w.real(43, 0.0);
                w.real(44, 0.0);
                w.real(50, 0.0);
                w.int(71, 0);
            }
        });
        self.table("UCS", 0, |_, _| {});
        self.table("APPID", 1, |w, table| {
            w.row("APPID", table, "AcDbRegAppTableRecord");
            w.group(2, "ACAD");
            w.group(70, "0");
        });
        let dim_styles = drawing.dim_styles();
        self.table("DIMSTYLE", dim_styles.len(), |w, table| {
            w.group(100, "AcDbDimStyleTable");
            w.group(71, "0");
            for (_, style) in dim_styles.iter() {
                w.dim_style(table, style);
            }
        });
        let blocks = drawing.blocks();
        let sheets = &structure.sheets;
        let spaces = if sheets.is_empty() {
            2
        } else {
            1 + sheets.len()
        };
        let rows = blocks.len() - 1 + spaces + dimension_records.len();
        self.table("BLOCK_RECORD", rows, |w, table| {
            w.block_record(
                table,
                structure.model_space,
                "*Model_Space",
                structure.model_layout,
            );
            if sheets.is_empty() {
                w.block_record(
                    table,
                    structure.paper_space,
                    "*Paper_Space",
                    structure.paper_layout,
                );
            }
            for sheet in sheets {
                w.block_record(table, sheet.record, &sheet.block_name, sheet.layout);
            }
            let user = blocks.iter().filter(|(id, _)| *id != BlockId::FIRST);
            for ((_, block), record) in user.zip(block_records) {
                w.block_record(table, *record, &block.name, Handle::NONE);
            }
            for (n, record) in dimension_records.iter().enumerate() {
                w.block_record(table, *record, &dimension_block_name(n + 1), Handle::NONE);
            }
        });
    }

    /// One table: its handle, the number of rows, and the rows.
    fn table(&mut self, name: &str, rows: usize, body: impl FnOnce(&mut Self, Handle)) {
        self.table_with(name, rows, None, body);
    }

    /// A table whose head names an extension dictionary, when it has one.
    fn table_with(
        &mut self,
        name: &str,
        rows: usize,
        dictionary: Option<Handle>,
        body: impl FnOnce(&mut Self, Handle),
    ) {
        let table = self.handles.take();
        self.group(0, "TABLE");
        self.group(2, name);
        self.handle(5, table);
        if let Some(dictionary) = dictionary {
            self.group(102, "{ACAD_XDICTIONARY");
            self.handle(360, dictionary);
            self.group(102, "}");
        }
        self.handle(330, Handle::NONE);
        self.group(100, "AcDbSymbolTable");
        self.int(70, rows as i64);
        body(self, table);
        self.group(0, "ENDTAB");
    }

    /// The groups every table row starts with, up to its own subclass.
    fn row(&mut self, kind: &str, table: Handle, subclass: &str) -> Handle {
        let handle = self.handles.take();
        self.group(0, kind);
        self.handle(5, handle);
        self.handle(330, table);
        self.group(100, "AcDbSymbolTableRecord");
        self.group(100, subclass);
        handle
    }

    /// The one viewport, `*Active`, looking at the whole drawing.
    fn viewport(&mut self, drawing: &Drawing) {
        let fallback = (Point2::ORIGIN, 1000.0);
        let (center, height) = match drawing.extents() {
            Some(extents) => {
                // Halves first: a drawing at the edge of what a number
                // holds must not overflow into a view no reader takes.
                let (min, max) = (extents.min(), extents.max());
                let center = Point2::new(min.x * 0.5 + max.x * 0.5, min.y * 0.5 + max.y * 0.5);
                let width = max.x * 0.5 - min.x * 0.5;
                let height = (max.y * 0.5 - min.y * 0.5).max(width / VIEW_ASPECT) * 2.2;
                if center.x.is_finite() && center.y.is_finite() && height.is_finite() {
                    (center, height.max(1.0))
                } else {
                    fallback
                }
            }
            None => fallback,
        };
        self.group(2, "*Active");
        self.group(70, "0");
        self.real(10, 0.0);
        self.real(20, 0.0);
        self.real(11, 1.0);
        self.real(21, 1.0);
        self.real(12, center.x);
        self.real(22, center.y);
        self.real(13, 0.0);
        self.real(23, 0.0);
        self.real(14, 0.5);
        self.real(24, 0.5);
        self.real(15, 0.5);
        self.real(25, 0.5);
        self.real(16, 0.0);
        self.real(26, 0.0);
        self.real(36, 1.0);
        self.real(17, 0.0);
        self.real(27, 0.0);
        self.real(37, 0.0);
        self.real(40, height);
        self.real(41, VIEW_ASPECT);
        self.real(42, 50.0);
        self.real(43, 0.0);
        self.real(44, 0.0);
        self.real(50, 0.0);
        self.real(51, 0.0);
        self.group(71, "0");
        self.group(72, "1000");
        self.group(73, "1");
        self.group(74, "3");
        self.group(75, "0");
        self.group(76, "0");
        self.group(77, "0");
        self.group(78, "0");
        self.group(281, "0");
        self.group(65, "0");
        self.real(146, 0.0);
    }

    /// An LTYPE row's own groups: flags, description, alignment, then the
    /// pattern as its count, its length, and each element — gaps negative —
    /// with the element type that says it is a plain dash.
    fn linetype(&mut self, def: &LinetypeDef) {
        self.group(2, &def.name);
        self.group(70, "0");
        self.group(3, &def.description);
        self.int(72, LINETYPE_ALIGNMENT_A);
        self.int(73, def.pattern.len() as i64);
        self.real(40, def.period());
        for element in pattern_to_dxf(&def.pattern) {
            self.real(49, element);
            self.group(74, "0");
        }
    }

    /// A LAYER row's own groups: flags — frozen, locked — colour —
    /// negative when the layer is off — linetype, whether it is plotted,
    /// when it is not (#641), lineweight, and the plot style every layer
    /// shares.
    fn layer(&mut self, layer: &Layer, table: &LinetypeTable, plot_style: Handle) {
        self.group(2, &layer.name);
        let frozen = if layer.frozen { LAYER_FROZEN } else { 0 };
        let locked = if layer.locked { LAYER_LOCKED } else { 0 };
        self.int(70, frozen | locked);
        let color = match layer.color {
            Color::Index(index) => i64::from(index),
            // A layer's colour is what ByLayer means: an indirection here is
            // written as the colour a new layer has.
            Color::ByLayer | Color::ByBlock => color_to_dxf(Layer::DEFAULT_COLOR),
        };
        self.int(62, if layer.on { color } else { -color });
        let linetype = match layer.linetype {
            Linetype::Named(_) => layer.linetype,
            Linetype::ByLayer | Linetype::ByBlock => Linetype::CONTINUOUS,
        };
        self.group(6, &linetype_name(linetype, table));
        if !layer.plotted {
            self.int(290, 0);
        }
        // A layer's lineweight is what ByLayer means: an indirection here
        // is the default width.
        let lineweight = match layer.lineweight {
            Lineweight::Hundredths(_) => layer.lineweight,
            Lineweight::ByLayer | Lineweight::ByBlock | Lineweight::Default => Lineweight::Default,
        };
        self.int(370, lineweight_to_dxf(lineweight));
        self.handle(390, plot_style);
    }

    /// A STYLE row's own groups: flags, no fixed height, a width factor of
    /// one, no oblique angle, the last height used, and the stroke font
    /// every style draws with.
    fn text_style(&mut self, style: &TextStyle) {
        self.group(2, &style.name);
        self.group(70, "0");
        self.real(40, style.height);
        self.real(41, style.width_factor);
        self.real(50, style.oblique.to_degrees());
        self.group(71, "0");
        self.real(42, 2.5);
        self.group(3, "txt");
        self.group(4, "");
    }

    /// A DIMSTYLE row — whose handle is group 105, alone among the tables —
    /// with the variables the drawing holds: the suffix as DIMPOST (3), with
    /// `<>` standing for the value; the scale, DIMSCALE (40, #327), when
    /// not 1; the linear factor, DIMLFAC (144), when not 1; arrow
    /// size (41); extension offset (42) and overshoot (44); baseline spacing
    /// (43); text height (140); text gap (147); decimals (271).
    fn dim_style(&mut self, table: Handle, style: &DimStyle) {
        let handle = self.handles.take();
        self.group(0, "DIMSTYLE");
        self.handle(105, handle);
        self.handle(330, table);
        self.group(100, "AcDbSymbolTableRecord");
        self.group(100, "AcDbDimStyleTableRecord");
        self.group(2, &style.name);
        self.group(70, "0");
        if !style.suffix.is_empty() {
            self.group(3, &format!("<>{}", style.suffix));
        }
        // Written when it is not exactly 1, which a reader takes it to be:
        // the default stored, not a value near it.
        if style.scale.to_bits() != 1.0_f64.to_bits() {
            self.real(40, style.scale);
        }
        // DIMLFAC (144), likewise only when not 1 (#352).
        if style.linear_factor.to_bits() != 1.0_f64.to_bits() {
            self.real(144, style.linear_factor);
        }
        self.real(41, style.arrow_size);
        self.real(42, style.extension_offset);
        self.real(43, style.baseline_spacing);
        self.real(44, style.extension_overshoot);
        self.real(140, style.text_height);
        self.real(147, style.text_gap);
        self.int(271, i64::from(style.decimals));
    }

    /// A BLOCK_RECORD row: the block by name, and its layout when it is a
    /// space.
    fn block_record(&mut self, table: Handle, record: Handle, name: &str, layout: Handle) {
        self.group(0, "BLOCK_RECORD");
        self.handle(5, record);
        self.handle(330, table);
        self.group(100, "AcDbSymbolTableRecord");
        self.group(100, "AcDbBlockTableRecord");
        self.group(2, name);
        self.handle(340, layout);
    }

    // ── BLOCKS ──

    /// Model space and paper space, empty, then every definition with its
    /// entities, owned by its block record.
    fn blocks(&mut self, drawing: &Drawing, structure: &Structure, block_records: &[Handle]) {
        self.block(
            "*Model_Space",
            Point2::ORIGIN,
            0,
            structure.model_space,
            |_| {},
        );
        if structure.sheets.is_empty() {
            let (record, layout) = (structure.paper_space, Layout::named("Layout1"));
            self.paper_block("*Paper_Space", record, |w| {
                w.papers_own_viewport(&layout, record, drawing);
            });
        }
        // Each layout's paper block (#191): its entities, flagged as
        // paper (67), then the records kept on it as the file held them.
        for sheet in &structure.sheets {
            let Some(layout) = drawing.layouts().get(sheet.id) else {
                continue;
            };
            self.paper_block(&sheet.block_name, sheet.record, |w| {
                // The paper's own viewport goes before the windows on it,
                // for a reader takes the first, numbered 1, for it (#631);
                // a paper with no windows has one too.
                w.papers_own_viewport(layout, sheet.record, drawing);
                for id in records_in(drawing, sheet.id) {
                    if let Some(record) = drawing.record(id) {
                        w.record_of(id, record, sheet.record, drawing);
                    }
                }
                for (entity, handle) in layout.kept_entities.iter().zip(&sheet.kept) {
                    w.group(0, &entity.kind);
                    w.kept_groups(
                        &entity.groups,
                        *handle,
                        sheet.record,
                        None,
                        &structure.remap,
                    );
                }
            });
        }
        let user = drawing
            .blocks()
            .iter()
            .filter(|(id, _)| *id != BlockId::FIRST);
        for ((_, block), owner) in user.zip(block_records) {
            self.block(&block.name, block.base, 0, *owner, |w| {
                for entity in block.entities.iter() {
                    w.record(entity, *owner, drawing);
                }
            });
        }
    }

    /// The block of a layout's paper, its entities flagged as paper (67).
    fn paper_block(&mut self, name: &str, record: Handle, content: impl FnOnce(&mut Self)) {
        self.paper = true;
        self.viewports_written = 0;
        self.block(name, Point2::ORIGIN, 0, record, content);
        self.paper = false;
    }

    fn block(
        &mut self,
        name: &str,
        base: Point2,
        flags: i64,
        record: Handle,
        body: impl FnOnce(&mut Self),
    ) {
        let begin = self.handles.take();
        self.group(0, "BLOCK");
        self.handle(5, begin);
        self.handle(330, record);
        self.group(100, "AcDbEntity");
        self.group(8, Layer::ZERO);
        self.group(100, "AcDbBlockBegin");
        self.group(2, name);
        self.int(70, flags);
        self.point(10, base);
        self.group(3, name);
        self.group(1, "");
        body(self);
        let end = self.handles.take();
        self.group(0, "ENDBLK");
        self.handle(5, end);
        self.handle(330, record);
        self.group(100, "AcDbEntity");
        self.group(8, Layer::ZERO);
        self.group(100, "AcDbBlockEnd");
    }

    /// The anonymous block (flag 1) of the n-th dimension, in the order
    /// their records are written: it holds what the dimension's style lays
    /// out — lines, arrowhead outlines, the arc, the text — with the
    /// dimension's properties, as EXPLODE would make them (ADR-0020).
    fn dimension_block(
        &mut self,
        drawing: &Drawing,
        n: usize,
        dimension: &DimensionEntity,
        properties: Properties,
        owner: Handle,
    ) {
        let parts = Entity::from(dimension.clone())
            .exploded(properties, drawing.tables())
            .unwrap_or_default();
        self.block(
            &dimension_block_name(n + 1),
            Point2::ORIGIN,
            1,
            owner,
            |w| {
                for (part, properties) in parts {
                    w.record(&EntityRecord::new(part, properties), owner, drawing);
                }
            },
        );
    }

    /// [`record`](Self::record) for an entity of the drawing, noting the
    /// handle it is written under when a group holds it (#214): the first
    /// handle a record takes is its own.
    fn record_of(&mut self, id: EntityId, record: &EntityRecord, owner: Handle, drawing: &Drawing) {
        if self.grouped.contains(&id) {
            self.member_handles.insert(id, Handle(self.handles.0));
        }
        self.pending_reactors = self.reactors.get(&id).cloned().unwrap_or_default();
        self.record(record, owner, drawing);
        self.pending_reactors.clear();
    }

    fn record(&mut self, record: &EntityRecord, owner: Handle, drawing: &Drawing) {
        // An image names its definition and a reactor of its own, so it
        // takes its handle before the reactor's (ADR-0042 §4).
        if let Entity::Image(image) = &*record.entity {
            let layer = drawing
                .layers()
                .get(record.properties.layer)
                .map_or(Layer::ZERO, |layer| layer.name.as_str());
            let handle = self.handles.take();
            self.entity_with(
                handle,
                "IMAGE",
                owner,
                layer,
                &record.properties,
                drawing.linetypes(),
            );
            self.image(image, handle);
            return;
        }
        let layer = drawing
            .layers()
            .get(record.properties.layer)
            .map_or(Layer::ZERO, |layer| layer.name.as_str());
        let kind = match &*record.entity {
            Entity::Line(_) => "LINE",
            Entity::Circle(_) => "CIRCLE",
            Entity::Arc(_) => "ARC",
            Entity::Ellipse(_) => "ELLIPSE",
            Entity::Spline(_) => "SPLINE",
            Entity::AttributeDefinition(_) => "ATTDEF",
            Entity::Polyline(_) => "LWPOLYLINE",
            Entity::Text(_) => "TEXT",
            Entity::MText(_) => "MTEXT",
            Entity::BlockRef(_) => "INSERT",
            Entity::Dimension(_) => "DIMENSION",
            Entity::Hatch(_) => "HATCH",
            Entity::Viewport(_) => "VIEWPORT",
            Entity::Point(_) => "POINT",
            Entity::Leader(_) => "LEADER",
            Entity::XLine(_) => "XLINE",
            Entity::Ray(_) => "RAY",
            Entity::Wipeout(_) => "WIPEOUT",
            Entity::MLeader(_) => "MULTILEADER",
            Entity::Image(_) => "IMAGE",
        };
        self.entity(kind, owner, layer, &record.properties, drawing.linetypes());
        match &*record.entity {
            Entity::Line(line) => self.line(line),
            Entity::Circle(circle) => self.circle(circle),
            Entity::Arc(arc) => self.arc(arc),
            Entity::Ellipse(ellipse) => self.ellipse(ellipse),
            Entity::Spline(spline) => self.spline(spline),
            Entity::Polyline(polyline) => self.polyline(polyline),
            Entity::Text(text) => self.text(text, drawing.text_styles()),
            Entity::MText(text) => self.mtext(text, drawing.text_styles()),
            Entity::BlockRef(reference) => {
                self.insert(reference, drawing.blocks());
                self.attributes(reference, owner, layer, &record.properties, drawing);
            }
            Entity::AttributeDefinition(definition) => {
                self.attribute_definition(definition, drawing.text_styles());
            }
            Entity::Dimension(dimension) => self.dimension(dimension, drawing),
            Entity::Hatch(hatch) => self.hatch(hatch),
            Entity::Viewport(viewport) => self.viewport_entity(viewport),
            Entity::Point(point) => self.point_entity(point),
            Entity::Leader(leader) => {
                self.leader(leader, owner, layer, &record.properties, drawing)
            }
            // An XLINE or a RAY (#206): its base and its unit direction.
            Entity::XLine(line) => {
                self.group(100, "AcDbXline");
                self.point(10, line.base);
                self.point(11, Point2::ORIGIN + line.direction);
            }
            Entity::Ray(ray) => {
                self.group(100, "AcDbRay");
                self.point(10, ray.start);
                self.point(11, Point2::ORIGIN + ray.direction);
            }
            Entity::Wipeout(wipeout) => self.wipeout(wipeout),
            Entity::MLeader(mleader) => self.mleader(mleader, drawing),
            // Returned before: see above.
            Entity::Image(_) => {}
        }
    }

    /// A MULTILEADER (#240, ADR-0033), as a release 2000 reader expects
    /// it. The context data holds the layout: the scale (40), the
    /// dogleg's end (10), the text height (41), the arrowhead size (140),
    /// the landing gap (145), and the note — an MTEXT's words (290, 304),
    /// its style (340), and its top left corner (12). Its one root (302)
    /// holds the landing (10), the dogleg's direction (11) and length
    /// (40), and each leader line (304 to 305) from its tip (10). After
    /// it come the style (340), the leaders' look — straight (170), by
    /// block (91, 341, 171) — the landing and dogleg (290, 291, 41), the
    /// arrowhead size (42), what the note is (172), its text style (343),
    /// which every multileader must name, and the overall scale again (45),
    /// which a DWG holds beside the context data's.
    fn mleader(&mut self, mleader: &MLeaderEntity, drawing: &Drawing) {
        /// A colour by block, as a multileader's 90-something groups give
        /// one.
        const BY_BLOCK: i64 = -1_056_964_608;
        let style = drawing.tables().mleader_style(mleader.style);
        let layout = mleader.layout(style, drawing.tables());
        // What the context data gives is as drawn, at the overall scale (40).
        let drawn = style.scaled();
        let along = Vec2::new(layout.reads, 0.0);
        let dogleg_end = mleader.landing + along * drawn.dogleg_length;
        let text_style = self
            .row_handles
            .get(&("STYLE", TextStyle::STANDARD.to_uppercase()))
            .copied()
            .unwrap_or(Handle::NONE);
        let style_handle = self
            .mleader_styles
            .as_ref()
            .map_or(Handle::NONE, |handles| handles.of(mleader.style));
        let words = match &mleader.content {
            MLeaderContent::Text(words) if !words.trim().is_empty() => Some(words.as_str()),
            _ => None,
        };
        self.group(100, "AcDbMLeader");
        self.int(270, 2);
        self.group(300, "CONTEXT_DATA{");
        self.real(40, style.scale);
        self.point(10, dogleg_end);
        self.real(41, drawn.text_height);
        self.real(140, drawn.arrow_size);
        self.real(145, drawn.landing_gap);
        for (code, value) in [(174, 1), (175, 1), (176, 0), (177, 0)] {
            self.int(code, value);
        }
        self.int(290, i64::from(words.is_some()));
        if let Some(words) = words {
            // The text's top corner on the side the note reads from.
            let corner = layout.note_at + Vec2::new(0.0, drawn.text_height / 2.0);
            self.group(304, &mtext_codes(words));
            // The normal: up the Z axis.
            self.real(11, 0.0);
            self.real(21, 0.0);
            self.real(31, 1.0);
            self.handle(340, text_style);
            self.point(12, corner);
            self.point(13, Point2::new(1.0, 0.0));
            for code in [42, 43, 44] {
                self.real(code, 0.0);
            }
            self.real(45, 1.0);
            self.int(170, 1);
            self.int(90, BY_BLOCK);
            // Left (1) or right (3) aligned, as the note reads.
            self.int(171, if layout.reads > 0.0 { 1 } else { 3 });
            self.int(172, 1);
            self.int(91, -939_524_096);
            self.real(141, 1.5);
            self.int(92, 0);
            for code in [291, 292, 173, 293] {
                self.int(code, 0);
            }
            self.real(142, 0.0);
            self.real(143, 0.0);
            self.int(294, 0);
            self.int(295, 1);
        }
        // A block note (#241): its record, the normal, where the block's
        // base point lands, its scale, no rotation, its colour by block,
        // and the transform as identity, which readers pass over.
        let block = layout.block.as_ref().map(|(reference, _)| {
            let record = self
                .block_record_handles
                .get(&reference.block)
                .copied()
                .unwrap_or(Handle::NONE);
            (record, reference.insertion, reference.scale)
        });
        self.int(296, i64::from(block.is_some()));
        if let Some((record, insertion, scale)) = block {
            self.handle(341, record);
            self.real(14, 0.0);
            self.real(24, 0.0);
            self.real(34, 1.0);
            self.point(15, insertion);
            for code in [16, 26, 36] {
                self.real(code, scale);
            }
            self.real(46, 0.0);
            self.int(93, BY_BLOCK);
            for row in 0..4 {
                for column in 0..4 {
                    self.real(47, if row == column { 1.0 } else { 0.0 });
                }
            }
        }
        self.point(110, Point2::ORIGIN);
        self.point(111, Point2::new(1.0, 0.0));
        self.point(112, Point2::new(0.0, 1.0));
        self.int(297, 0);
        self.group(302, "LEADER{");
        self.int(290, 1);
        self.int(291, 1);
        self.point(10, mleader.landing);
        self.point(11, Point2::ORIGIN + along);
        self.int(90, 0);
        self.real(40, drawn.dogleg_length);
        for (index, leader) in mleader.leaders.iter().enumerate() {
            self.group(304, "LEADER_LINE{");
            for point in leader {
                self.point(10, *point);
            }
            self.int(91, index as i64);
            self.group(305, "}");
        }
        self.group(303, "}");
        self.group(301, "}");
        self.handle(340, style_handle);
        self.int(90, 0);
        self.int(170, 1);
        self.int(91, BY_BLOCK);
        let by_block = self
            .row_handles
            .get(&("LTYPE", "BYBLOCK".to_owned()))
            .copied()
            .unwrap_or(Handle::NONE);
        self.handle(341, by_block);
        self.int(171, -2);
        self.int(290, 1);
        self.int(291, i64::from(style.dogleg_length > 0.0));
        self.real(41, drawn.dogleg_length);
        self.real(42, style.arrow_size);
        // What the note is: words (2), a block (1), or nothing (0).
        let content = match (words, block) {
            (Some(_), _) => 2,
            (None, Some(_)) => 1,
            (None, None) => 0,
        };
        self.int(172, content);
        self.handle(343, text_style);
        for (code, value) in [(173, 1), (95, 1), (174, 1), (175, 0)] {
            self.int(code, value);
        }
        self.int(92, BY_BLOCK);
        self.int(292, 0);
        if let Some((record, ..)) = block {
            self.handle(344, record);
        }
        self.int(93, BY_BLOCK);
        let scale = block.map_or(1.0, |(_, _, scale)| scale);
        for code in [10, 20, 30] {
            self.real(code, scale);
        }
        self.real(43, 0.0);
        self.int(176, 0);
        self.int(293, 0);
        self.real(45, style.scale);
    }

    /// A LEADER (#205): its style (3), whether it has a note (73: 0 for
    /// an MTEXT, 3 for none), its vertices (76, then 10, 20, 30 each),
    /// and the handle of its note (340); then the note as an MTEXT of
    /// its own, laid out by the style, under that handle.
    fn leader(
        &mut self,
        leader: &LeaderEntity,
        owner: Handle,
        layer: &str,
        properties: &Properties,
        drawing: &Drawing,
    ) {
        let style = drawing.tables().dim_style(leader.style);
        let layout = leader.layout(style);
        let note = layout
            .text
            .as_ref()
            .map(|text| (self.handles.take(), text.clone()));
        self.group(100, "AcDbLeader");
        self.group(3, &style.name);
        self.int(71, 1);
        self.int(72, 0);
        self.int(73, if note.is_some() { 0 } else { 3 });
        self.int(74, 0);
        self.int(75, 0);
        self.real(40, style.text_height);
        self.real(41, layout.text.as_ref().map_or(0.0, TextEntity::width));
        self.int(76, leader.vertices.len() as i64);
        for vertex in &leader.vertices {
            self.point(10, *vertex);
        }
        if let Some((handle, text)) = note {
            self.handle(340, handle);
            // The note's top left: the text's insertion is its baseline.
            let top_left = text.start() + Vec2::new(0.0, text.height);
            let paragraph = MTextEntity::new(
                top_left,
                text.width(),
                text.height,
                0.0,
                text.content.clone(),
            );
            self.entity_with(
                handle,
                "MTEXT",
                owner,
                layer,
                properties,
                drawing.linetypes(),
            );
            self.mtext(&paragraph, drawing.text_styles());
        }
    }

    /// A POINT (#198): its place.
    fn point_entity(&mut self, point: &PointEntity) {
        self.group(100, "AcDbPoint");
        self.point(10, point.position);
    }

    /// The viewport through which a layout's paper is itself seen: the
    /// sheet, at one to one, about its own centre.
    fn papers_own_viewport(&mut self, layout: &Layout, owner: Handle, drawing: &Drawing) {
        let sheet = layout.sheet();
        let size = sheet.max() - sheet.min();
        let viewport = ViewportEntity::new(sheet.center(), size.x, size.y, sheet.center(), 1.0);
        self.record(
            &EntityRecord::new(viewport, Properties::default()),
            owner,
            drawing,
        );
        self.own_viewports.insert(owner, self.handles.last());
    }

    /// A VIEWPORT (#192): its frame on paper — centre (10, 20), width
    /// (40), height (41) — on or off (68), its number (69) in the order
    /// written, the model point at its centre (12, 22), and the height of
    /// the model's view (45); the rest as every writer lays it out: a view
    /// straight down, no twist, no lens, no UCS. The first on a paper is
    /// the paper's own, and its status (90) is what tells it in a DWG,
    /// which has no numbers.
    fn viewport_entity(&mut self, viewport: &ViewportEntity) {
        self.viewports_written += 1;
        let own = self.paper && self.viewports_written == 1;
        self.group(100, "AcDbViewport");
        self.point(10, viewport.center);
        self.real(40, viewport.width);
        self.real(41, viewport.height);
        self.int(68, if viewport.on { 1 } else { 0 });
        self.int(69, self.viewports_written as i64);
        // The view's centre, the snap base, and the spacings of the snap and
        // the grid are points of the view's plane, with no Z.
        for (code, point) in [
            (12, viewport.view_center),
            (13, Point2::ORIGIN),
            (14, Point2::new(0.5, 0.5)),
            (15, Point2::new(0.5, 0.5)),
        ] {
            self.real(code, point.x);
            self.real(code + 10, point.y);
        }
        // The view's direction: straight down.
        for (code, value) in [(16, 0.0), (26, 0.0), (36, 1.0)] {
            self.real(code, value);
        }
        self.point(17, Point2::ORIGIN);
        self.real(42, 50.0);
        self.real(43, 0.0);
        self.real(44, 0.0);
        self.real(45, viewport.view_height());
        self.real(50, 0.0);
        self.real(51, 0.0);
        self.int(72, 1000);
        self.int(90, if own { VIEWPORT_ENABLED } else { 0 });
        self.group(1, "");
        self.int(281, 0);
        self.int(71, 1);
        self.int(74, 0);
        self.point(110, Point2::ORIGIN);
        self.point(111, Point2::new(1.0, 0.0));
        self.point(112, Point2::new(0.0, 1.0));
        self.int(79, 0);
        self.real(146, 0.0);
    }

    /// A HATCH (ADR-0021): its pattern's name (2), the solid flag (70),
    /// associativity off (71), its loops as polyline boundary paths (92
    /// flag 2, plus 1 for the outermost) with their bulges (72), closed
    /// (73), and their vertices (93, then 10/20 and 42); the normal-parity
    /// style (75), the predefined pattern kind (76); for a pattern, its
    /// angle (52) and scale (41) and each family as placed — angle (53),
    /// a point a line passes through (43, 44), the offset to the next line
    /// in the drawing (45, 46), and the dashes (79, then 49); no seed
    /// points (98).
    fn hatch(&mut self, hatch: &HatchEntity) {
        self.group(100, "AcDbHatch");
        self.point(10, Point2::ORIGIN);
        self.real(210, 0.0);
        self.real(220, 0.0);
        self.real(230, 1.0);
        self.group(2, hatch.style.name());
        let solid = matches!(hatch.style, HatchStyle::Solid);
        self.int(70, i64::from(solid));
        self.int(71, 0);
        self.int(91, hatch.loops.len() as i64);
        for (index, path) in hatch.loops.iter().enumerate() {
            let flags = 2 | if index == 0 { 1 } else { 16 };
            self.int(92, flags);
            let bulged = path.bulges.iter().any(|bulge| *bulge != 0.0);
            self.int(72, i64::from(bulged));
            self.int(73, 1);
            self.int(93, path.vertices.len() as i64);
            for (vertex, bulge) in path.vertices.iter().zip(&path.bulges) {
                self.real(10, vertex.x);
                self.real(20, vertex.y);
                if bulged {
                    self.real(42, *bulge);
                }
            }
            self.int(97, 0);
        }
        self.int(75, 0);
        self.int(76, 1);
        if let HatchStyle::Pattern { angle, scale, .. } = &hatch.style {
            self.real(52, angle.to_degrees());
            self.real(41, *scale);
            self.int(77, 0);
            let families = hatch.families();
            self.int(78, families.len() as i64);
            for family in families {
                self.real(53, family.angle.to_degrees());
                self.real(43, family.origin.x);
                self.real(44, family.origin.y);
                let step = family.step();
                self.real(45, step.x);
                self.real(46, step.y);
                self.int(79, family.dashes.len() as i64);
                for dash in &family.dashes {
                    self.real(49, *dash);
                }
            }
        }
        self.int(98, 0);
    }

    /// A DIMENSION (ADR-0020): its anonymous block (2), its kind (70), its
    /// definition points, its style (3), its text (1) when it has words of
    /// its own, its text's angle (53) as the turn away from where the text
    /// would read on its own, its measured value (42), and where its text
    /// is (11) — the placement point itself for a radius or diameter, which
    /// is where the text goes. A linear dimension is a rotated one: the
    /// aligned subclass, then the rotation (50).
    fn dimension(&mut self, dimension: &DimensionEntity, drawing: &Drawing) {
        let style = drawing
            .dim_styles()
            .get(dimension.style)
            .map_or(DimStyle::STANDARD, |style| style.name.as_str())
            .to_owned();
        let style_row = drawing.tables().dim_style(dimension.style);
        let layout = dimension.layout(style_row);
        self.dimensions_named += 1;
        self.group(100, "AcDbDimension");
        self.group(2, &dimension_block_name(self.dimensions_named));
        let (text_at, _) = dimension.text_place(style_row);
        let (kind, definition, text_point) = match dimension.measure {
            Measure::Linear { .. } => (0, dimension.line_point, text_at),
            Measure::Aligned { .. } => (1, dimension.line_point, text_at),
            Measure::Angular { .. } => (5, dimension.line_point, text_at),
            Measure::Radius { center, .. } => (4, center, dimension.line_point),
            // The point on the circle opposite the leader.
            Measure::Diameter { .. } => (
                3,
                dimension
                    .circle_points()
                    .map_or(dimension.line_point, |(_, far)| far),
                dimension.line_point,
            ),
            // The datum; 64 marks an X, its absence a Y (#227).
            Measure::Ordinate { origin, x, .. } => (if x { 6 | 64 } else { 6 }, origin, text_at),
        };
        self.point(10, definition);
        self.point(11, text_point);
        // 32: the block is this dimension's own; 128: the text is where the
        // drafter put it.
        self.int(70, kind | 32 | 128);
        self.int(71, 5);
        self.real(42, layout.value);
        if let Some(text) = &dimension.text_override {
            self.group(1, &mtext_codes(text));
        }
        if let Some(angle) = dimension.text_angle {
            let (_, on_its_own) = dimension.clone().turned(None).text_place(style_row);
            self.real(53, (angle - on_its_own).to_degrees());
        }
        self.group(3, &style);
        match dimension.measure {
            // The rotation in AcDbAlignedDimension and AcDbRotatedDimension
            // empty, as AutoCAD writes them: the reference puts 50 in the
            // second, and a reader that follows AutoCAD's files reads none,
            // so a vertical dimension measured nothing there (#358).
            Measure::Linear { a, b, rotation } => {
                self.group(100, "AcDbAlignedDimension");
                self.point(13, a);
                self.point(14, b);
                self.real(50, rotation.to_degrees());
                self.group(100, "AcDbRotatedDimension");
            }
            Measure::Aligned { a, b } => {
                self.group(100, "AcDbAlignedDimension");
                self.point(13, a);
                self.point(14, b);
            }
            Measure::Angular { vertex, a, b } => {
                self.group(100, "AcDb3PointAngularDimension");
                self.point(13, a);
                self.point(14, b);
                self.point(15, vertex);
            }
            Measure::Radius { .. } | Measure::Diameter { .. } => {
                self.group(
                    100,
                    if matches!(dimension.measure, Measure::Radius { .. }) {
                        "AcDbRadialDimension"
                    } else {
                        "AcDbDiametricDimension"
                    },
                );
                if let Some((near, _)) = dimension.circle_points() {
                    self.point(15, near);
                }
                self.real(40, 0.0);
            }
            // The feature, then the leader's end.
            Measure::Ordinate { feature, .. } => {
                self.group(100, "AcDbOrdinateDimension");
                self.point(13, feature);
                self.point(14, dimension.line_point);
            }
        }
    }

    /// The groups every entity starts with: its handle and owner, then —
    /// under `AcDbEntity` — its layer, and its linetype, colour, and
    /// lineweight when they are its own.
    fn entity(
        &mut self,
        kind: &str,
        owner: Handle,
        layer: &str,
        properties: &Properties,
        table: &LinetypeTable,
    ) {
        let handle = self.handles.take();
        self.entity_with(handle, kind, owner, layer, properties, table);
    }

    /// An entity record under a handle taken earlier: a LEADER's note,
    /// which the leader names before the note is written (#205).
    fn entity_with(
        &mut self,
        handle: Handle,
        kind: &str,
        owner: Handle,
        layer: &str,
        properties: &Properties,
        table: &LinetypeTable,
    ) {
        self.group(0, kind);
        self.handle(5, handle);
        let reactors = std::mem::take(&mut self.pending_reactors);
        if !reactors.is_empty() {
            self.group(102, "{ACAD_REACTORS");
            for reactor in reactors {
                self.handle(330, reactor);
            }
            self.group(102, "}");
        }
        self.handle(330, owner);
        self.group(100, "AcDbEntity");
        if self.paper {
            self.group(67, "1");
        }
        self.group(8, layer);
        if properties.linetype != Linetype::ByLayer {
            self.group(6, &linetype_name(properties.linetype, table));
        }
        if properties.color != Color::ByLayer {
            self.int(62, color_to_dxf(properties.color));
        }
        if properties.lineweight != Lineweight::ByLayer {
            self.int(370, lineweight_to_dxf(properties.lineweight));
        }
    }

    /// An IMAGE (ADR-0042 §4): its corner, one pixel's vectors, its size
    /// in pixels, its definition, shown whole and unclipped, its fade, and
    /// its reactor.
    fn image(&mut self, image: &ImageEntity, handle: Handle) {
        let reactor = self.handles.take();
        let def = self
            .images
            .as_mut()
            .map(|images| {
                images.reactors.push((image.def, reactor, handle));
                images.of(image.def).unwrap_or(Handle::NONE)
            })
            .unwrap_or(Handle::NONE);
        let [width, height] = image.pixels.map(f64::from);
        self.group(100, "AcDbRasterImage");
        self.int(90, 0);
        self.point(10, image.insertion);
        self.point(11, Point2::ORIGIN + image.u);
        self.point(12, Point2::ORIGIN + image.v);
        self.real(13, width);
        self.real(23, height);
        self.handle(340, def);
        // Shown, and shown when not aligned with the screen.
        self.int(70, 3);
        self.int(280, 0);
        self.int(281, 50);
        self.int(282, 50);
        self.int(283, i64::from(image.fade));
        self.handle(360, reactor);
        // The whole picture, a rectangle by two corners.
        self.int(71, 1);
        self.int(91, 2);
        self.real(14, -0.5);
        self.real(24, -0.5);
        self.real(14, width - 0.5);
        self.real(24, height - 0.5);
        self.int(290, 0);
    }

    fn line(&mut self, line: &LineEntity) {
        self.group(100, "AcDbLine");
        self.point(10, line.start);
        self.point(11, line.end);
    }

    fn circle(&mut self, circle: &CircleEntity) {
        self.group(100, "AcDbCircle");
        self.point(10, circle.center);
        self.real(40, circle.radius);
    }

    /// An ELLIPSE (#181): the centre, the major axis's end relative to it,
    /// the ratio, and the parameters — 0 and 2π for a whole one.
    fn ellipse(&mut self, ellipse: &EllipseEntity) {
        self.group(100, "AcDbEllipse");
        self.point(10, ellipse.center);
        self.point(11, Point2::ORIGIN + ellipse.major);
        self.real(40, ellipse.ratio);
        let geometry = ellipse.ellipse();
        if geometry.is_full() {
            self.real(41, 0.0);
            self.real(42, std::f64::consts::TAU);
        } else {
            self.real(41, geometry.start);
            self.real(42, geometry.start + geometry.sweep);
        }
    }

    /// A SPLINE (#182): flags (70: planar, and closed when it ends where
    /// it began), the degree (71), the counts (72, 73, 74), the knots (40),
    /// the weights (41) when rational, the control points (10), and the
    /// fit points (11) it was drawn through, when it was.
    fn spline(&mut self, spline: &SplineEntity) {
        self.group(100, "AcDbSpline");
        let flags = 8 | if spline.is_closed() { 1 } else { 0 };
        self.int(70, flags);
        self.int(71, spline.degree as i64);
        self.int(72, spline.knots.len() as i64);
        self.int(73, spline.control.len() as i64);
        self.int(74, spline.fit.len() as i64);
        for knot in &spline.knots {
            self.real(40, *knot);
        }
        for weight in &spline.weights {
            self.real(41, *weight);
        }
        for point in &spline.control {
            self.point(10, *point);
        }
        for point in &spline.fit {
            self.point(11, *point);
        }
    }

    /// DXF arcs run counter-clockwise from the start angle to the end
    /// angle, in degrees — the same convention as the document, in
    /// different units.
    fn arc(&mut self, arc: &ArcEntity) {
        self.group(100, "AcDbCircle");
        self.point(10, arc.center);
        self.real(40, arc.radius);
        self.group(100, "AcDbArc");
        self.real(50, arc.start_angle.to_degrees());
        self.real(51, arc.end_angle.to_degrees());
    }

    /// An LWPOLYLINE: the vertex count, the closed flag, then each vertex
    /// and — when the segment starting there is an arc — its bulge.
    fn polyline(&mut self, polyline: &PolylineEntity) {
        /// Bit 1 of the polyline flags: closed.
        const CLOSED: i64 = 1;
        self.group(100, "AcDbPolyline");
        self.int(90, polyline.vertices.len() as i64);
        self.int(70, if polyline.closed { CLOSED } else { 0 });
        if polyline.width() > 0.0 {
            self.real(43, polyline.width());
        }
        for (vertex, bulge) in polyline.vertices.iter().zip(polyline.bulges()) {
            self.real(10, vertex.x);
            self.real(20, vertex.y);
            if bulge.abs() > 0.0 {
                self.real(42, bulge);
            }
        }
    }

    /// A TEXT: its first point, height, words, rotation, style, and — for
    /// centred and right-justified text — the horizontal justification
    /// (group 72) with the alignment point in 11/21, which is where the
    /// text is justified to. A left-justified text writes neither.
    fn text(&mut self, text: &TextEntity, styles: &TextStyleTable) {
        self.group(100, "AcDbText");
        // For a justified text the first point is the baseline start, as
        // DXF readers expect, and the alignment point is the insertion.
        self.text_groups(text, styles);
        self.group(100, "AcDbText");
    }

    /// The text groups shared by TEXT, ATTDEF, and ATTRIB: placement,
    /// height, words, rotation, style, justification.
    fn text_groups(&mut self, text: &TextEntity, styles: &TextStyleTable) {
        self.point(10, text.start());
        self.real(40, text.height);
        self.group(1, &text_codes(&text.content));
        if text.rotation != 0.0 {
            self.real(50, text.rotation.to_degrees());
        }
        // Its own width factor and slant (#221), when they are not the font's.
        #[allow(clippy::float_cmp)]
        if text.width_factor != 1.0 {
            self.real(41, text.width_factor);
        }
        if text.oblique != 0.0 {
            self.real(51, text.oblique.to_degrees());
        }
        let style = styles
            .get(text.style)
            .map_or(TextStyle::STANDARD, |style| style.name.as_str());
        if style != TextStyle::STANDARD {
            self.group(7, style);
        }
        let justification = match text.justification {
            Justification::Left => None,
            Justification::Center => Some(1),
            Justification::Right => Some(2),
        };
        if let Some(code) = justification {
            self.int(72, code);
            self.point(11, text.insertion);
        }
    }

    /// An ATTDEF (#183): a text whose words are the default, then its
    /// prompt (3), tag (2), and flags (70).
    fn attribute_definition(
        &mut self,
        definition: &AttributeDefinitionEntity,
        styles: &TextStyleTable,
    ) {
        self.group(100, "AcDbText");
        self.text_groups(&definition.text, styles);
        self.group(100, "AcDbAttributeDefinition");
        self.group(3, &definition.prompt);
        self.group(2, &definition.tag);
        self.int(70, if definition.invisible { 1 } else { 0 });
    }

    /// The ATTRIBs of a reference whose block defines attributes (#183),
    /// one per definition in definition order, each placed where the
    /// reference puts it, then the SEQEND that ends them. The INSERT said
    /// `66 1` before.
    fn attributes(
        &mut self,
        reference: &BlockReferenceEntity,
        owner: Handle,
        layer: &str,
        properties: &Properties,
        drawing: &Drawing,
    ) {
        let Some(block) = drawing.blocks().get(reference.block) else {
            return;
        };
        let definitions: Vec<AttributeDefinitionEntity> =
            block.attribute_definitions().cloned().collect();
        if definitions.is_empty() {
            return;
        }
        for definition in &definitions {
            let value = reference
                .attribute(&definition.tag)
                .unwrap_or(&definition.text.content);
            let placed = match reference.place(&Entity::Text(definition.text.clone()), block.base) {
                Entity::Text(text) => text.saying(value),
                _ => unreachable!("a text placed is a text"),
            };
            self.entity("ATTRIB", owner, layer, properties, drawing.linetypes());
            self.group(100, "AcDbText");
            self.text_groups(&placed, drawing.text_styles());
            self.group(100, "AcDbAttribute");
            self.group(2, &definition.tag);
            self.int(70, if definition.invisible { 1 } else { 0 });
        }
        self.entity("SEQEND", owner, layer, properties, drawing.linetypes());
    }

    /// An MTEXT: its top left, height, width, the top-left attachment, its
    /// style, and its words — line breaks as `\P`, the characters DXF
    /// reads as codes escaped — in pieces of 250 characters, the last in
    /// group 1; then its rotation when it has one.
    fn mtext(&mut self, text: &MTextEntity, styles: &TextStyleTable) {
        /// Attachment point 1: the insertion is the top left.
        const TOP_LEFT: &str = "1";
        self.group(100, "AcDbMText");
        self.point(10, text.insertion);
        self.real(40, text.height);
        self.real(41, text.width);
        self.group(71, TOP_LEFT);
        let style = styles
            .get(text.style)
            .map_or(TextStyle::STANDARD, |style| style.name.as_str());
        if style != TextStyle::STANDARD {
            self.group(7, style);
        }
        let coded = mtext_codes(&text.content);
        let pieces: Vec<String> = coded
            .chars()
            .collect::<Vec<char>>()
            .chunks(MTEXT_PIECE)
            .map(|piece| piece.iter().collect())
            .collect();
        let (last, first) = pieces
            .split_last()
            .map_or(("", &[][..]), |(last, first)| (last.as_str(), first));
        for piece in first {
            self.group(3, piece);
        }
        self.group(1, last);
        if text.rotation != 0.0 {
            self.real(50, text.rotation.to_degrees());
        }
    }

    /// An INSERT: the block by name, the insertion point, the scale along
    /// X, Y, and Z when it is not one — a mirrored reference has its Y
    /// scale negated, which is how DXF says it — and the rotation in
    /// degrees when it is not zero.
    fn insert(&mut self, reference: &BlockReferenceEntity, blocks: &BlockTable) {
        self.group(100, "AcDbBlockReference");
        let name = blocks
            .get(reference.block)
            .map_or("", |block| block.name.as_str());
        self.group(2, name);
        if blocks
            .get(reference.block)
            .is_some_and(|block| block.attribute_definitions().next().is_some())
        {
            self.int(66, 1);
        }
        self.point(10, reference.insertion);
        // Exactly one is no scale at all.
        #[allow(clippy::float_cmp)]
        if reference.scale != 1.0 || reference.mirrored {
            let y = if reference.mirrored {
                -reference.scale
            } else {
                reference.scale
            };
            self.real(41, reference.scale);
            self.real(42, y);
            self.real(43, reference.scale);
        }
        if reference.rotation != 0.0 {
            self.real(50, reference.rotation.to_degrees());
        }
    }

    // ── OBJECTS ──

    /// The root dictionary with the groups, layouts, and plot-style
    /// entries the release expects; the two layouts, one per space; and
    /// the one plot style, a placeholder.
    fn objects(&mut self, structure: &Structure, drawing: &Drawing) {
        // Whether wipeouts show their frames, when there is a wipeout for
        // it to matter to or it is not the default (#226).
        let wipeout_variables = (has_wipeouts(drawing) || !drawing.settings().wipeout_frame)
            .then(|| self.handles.take());
        self.dictionary(structure.root, Handle::NONE);
        self.group(3, "ACAD_GROUP");
        self.handle(350, structure.groups);
        self.group(3, "ACAD_LAYOUT");
        self.handle(350, structure.layouts);
        if let Some(styles) = &self.mleader_styles {
            let dictionary = styles.dictionary;
            self.group(3, "ACAD_MLEADERSTYLE");
            self.handle(350, dictionary);
        }
        self.group(3, "ACAD_PLOTSTYLENAME");
        self.handle(350, structure.plot_styles);
        if let Some(images) = &self.images {
            let (dictionary, variables, copies) =
                (images.dictionary, images.variables, images.copies);
            let any = !images.defs.is_empty();
            if any {
                self.group(3, "ACAD_IMAGE_DICT");
                self.handle(350, dictionary);
            }
            self.group(3, "ACAD_IMAGE_VARS");
            self.handle(350, variables);
            // Our copies of the pictures: other readers pass them over.
            if any
                && drawing
                    .image_defs()
                    .iter()
                    .any(|(_, def)| !def.is_missing())
            {
                self.group(3, crate::image::IMAGES_DICTIONARY);
                self.handle(350, copies);
            }
        }
        if let Some(handle) = wipeout_variables {
            self.group(3, "ACAD_WIPEOUT_VARS");
            self.handle(350, handle);
        }
        // The drawing's constraints, ours (#271): other readers keep the
        // geometry and pass over the rest.
        let constraints = (!drawing.constraints().is_empty()).then(|| self.handles.take());
        if let Some(handle) = constraints {
            self.group(3, CONSTRAINTS_DICTIONARY);
            self.handle(350, handle);
        }

        self.dictionary(structure.groups, structure.root);
        // Each group by name, then its GROUP object (#214).
        let groups: Vec<(Handle, &Group)> = self
            .group_handles
            .clone()
            .into_iter()
            .zip(drawing.groups().iter().map(|(_, group)| group))
            .collect();
        for (handle, group) in &groups {
            self.group(3, &group.name);
            self.handle(350, *handle);
        }
        for (handle, group) in &groups {
            self.group_object(*handle, structure.groups, group);
        }

        self.dictionary(structure.layouts, structure.root);
        if structure.sheets.is_empty() {
            self.group(3, "Layout1");
            self.handle(350, structure.paper_layout);
        }
        for sheet in &structure.sheets {
            if let Some(layout) = drawing.layouts().get(sheet.id) {
                self.group(3, &layout.name);
                self.handle(350, sheet.layout);
            }
        }
        self.group(3, "Model");
        self.handle(350, structure.model_layout);

        self.group(0, "ACDBDICTIONARYWDFLT");
        self.handle(5, structure.plot_styles);
        self.handle(330, structure.root);
        self.group(100, "AcDbDictionary");
        self.group(281, "1");
        self.group(3, "Normal");
        self.handle(350, structure.plot_style);
        self.group(100, "AcDbDictionaryWithDefault");
        self.handle(340, structure.plot_style);

        self.group(0, "ACDBPLACEHOLDER");
        self.handle(5, structure.plot_style);
        self.handle(330, structure.plot_styles);

        self.layout(
            structure.model_layout,
            structure.layouts,
            "Model",
            structure.model_space,
            0,
            &Layout::named(Layout::MODEL),
        );
        if structure.sheets.is_empty() {
            self.layout(
                structure.paper_layout,
                structure.layouts,
                "Layout1",
                structure.paper_space,
                1,
                &Layout::named("Layout1"),
            );
        }
        // A layout the file gave its LAYOUT object keeps it, under the
        // name it has now; one made here gets a sheet of its own (#191).
        for (index, sheet) in structure.sheets.iter().enumerate() {
            let Some(layout) = drawing.layouts().get(sheet.id) else {
                continue;
            };
            if layout.kept.is_empty() {
                self.layout(
                    sheet.layout,
                    structure.layouts,
                    &layout.name,
                    sheet.record,
                    index as i64 + 1,
                    layout,
                );
            } else {
                self.group(0, "LAYOUT");
                let groups = layout_groups_as_now(&layout.kept, layout, index as i64 + 1);
                self.kept_groups(
                    &groups,
                    sheet.layout,
                    structure.layouts,
                    Some(sheet.record),
                    &structure.remap,
                );
            }
        }

        self.layer_state_objects(drawing);
        self.mleader_style_objects(structure.root, drawing);
        if let Some(handle) = constraints {
            self.constraint_objects(handle, structure.root, drawing);
        }
        self.image_objects(structure.root, drawing);
        if let Some(handle) = wipeout_variables {
            self.group(0, "WIPEOUTVARIABLES");
            self.handle(5, handle);
            self.handle(330, structure.root);
            self.group(100, "AcDbWipeoutVariables");
            self.int(70, i64::from(drawing.settings().wipeout_frame));
        }
    }

    /// The pictures' objects (ADR-0042 §4): `ACAD_IMAGE_DICT` naming each
    /// IMAGEDEF, which names its file by the picture's name and lists its
    /// reactors; each image's IMAGEDEF_REACTOR; the raster variables
    /// (IMAGEFRAME); and `CADSLATE_IMAGES`, an XRECORD per picture in the
    /// drawing holding a copy of its bytes.
    fn image_objects(&mut self, root: Handle, drawing: &Drawing) {
        let Some(images) = self.images.take() else {
            return;
        };
        let defs: Vec<(Handle, Handle, &ImageDef)> = images
            .defs
            .iter()
            .filter_map(|(id, def, copy)| Some((*def, *copy, drawing.image_defs().get(*id)?)))
            .collect();
        if !defs.is_empty() {
            self.dictionary(images.dictionary, root);
            for (handle, _, def) in &defs {
                self.group(3, &def.name);
                self.handle(350, *handle);
            }
            for (id, handle, _) in &images.defs {
                let Some(def) = drawing.image_defs().get(*id) else {
                    continue;
                };
                self.group(0, "IMAGEDEF");
                self.handle(5, *handle);
                self.group(102, "{ACAD_REACTORS");
                self.handle(330, images.dictionary);
                for (_, reactor, _) in images.reactors.iter().filter(|(of, ..)| of == id) {
                    self.handle(330, *reactor);
                }
                self.group(102, "}");
                self.handle(330, images.dictionary);
                self.group(100, "AcDbRasterImageDef");
                self.int(90, 0);
                self.group(1, &image_file_name(def));
                self.real(10, f64::from(def.width));
                self.real(20, f64::from(def.height));
                self.real(11, 1.0);
                self.real(21, 1.0);
                self.int(280, i64::from(!def.is_missing()));
                self.int(281, 0);
            }
            for (_, reactor, image) in &images.reactors {
                self.group(0, "IMAGEDEF_REACTOR");
                self.handle(5, *reactor);
                self.handle(330, *image);
                self.group(100, "AcDbRasterImageDefReactor");
                self.int(90, 2);
                self.handle(330, *image);
            }
        }
        self.group(0, "RASTERVARIABLES");
        self.handle(5, images.variables);
        self.handle(330, root);
        self.group(100, "AcDbRasterVariables");
        self.int(90, 0);
        self.int(70, i64::from(drawing.settings().image_frame));
        self.int(71, 1);
        self.int(72, 3);
        if defs.iter().any(|(_, _, def)| !def.is_missing()) {
            self.dictionary(images.copies, root);
            // By the picture's name, which no two share.
            for (_, copy, def) in &defs {
                if !def.is_missing() {
                    self.group(3, &def.name);
                    self.handle(350, *copy);
                }
            }
            for (handle, copy, def) in &defs {
                if def.is_missing() {
                    continue;
                }
                self.group(0, "XRECORD");
                self.handle(5, *copy);
                self.handle(330, images.copies);
                self.group(100, "AcDbXrecord");
                self.int(280, 1);
                self.handle(340, *handle);
                self.int(90, def.bytes.len() as i64);
                for chunk in crate::image::chunks(&def.bytes) {
                    self.group(310, &chunk);
                }
            }
        }
    }

    /// The drawing's layer states (#228): the LAYER table's extension
    /// dictionary, holding `ACAD_LAYERSTATES`, which names an XRECORD per
    /// state. A state's record has what it keeps (91: on, frozen,
    /// locked, colour, linetype, lineweight), its description (301), and
    /// per layer the layer — by handle (330), or by name (8) when the
    /// drawing has no layer of that name — its switches (90: 1 off, 2
    /// frozen, 4 locked), colour (62), lineweight (370), and linetype by
    /// handle (331).
    fn layer_state_objects(&mut self, drawing: &Drawing) {
        let Some((table, extension)) = self.layer_states else {
            return;
        };
        let states_dictionary = self.handles.take();
        self.dictionary(extension, table);
        self.group(3, "ACAD_LAYERSTATES");
        self.handle(360, states_dictionary);
        let records: Vec<(Handle, &LayerState)> = drawing
            .layer_states()
            .iter()
            .map(|(_, state)| (self.handles.take(), state))
            .collect();
        self.dictionary(states_dictionary, extension);
        for (handle, state) in &records {
            self.group(3, &state.name);
            self.handle(350, *handle);
        }
        for (handle, state) in records {
            self.group(0, "XRECORD");
            self.handle(5, handle);
            self.handle(330, states_dictionary);
            self.group(100, "AcDbXrecord");
            self.int(280, 1);
            self.int(91, LAYER_STATE_MASK);
            self.group(301, &state.description);
            self.int(290, 0);
            self.group(302, "");
            for saved in &state.layers {
                match self.row_handles.get(&("LAYER", saved.name.to_uppercase())) {
                    Some(layer) => self.handle(330, *layer),
                    None => self.group(8, &saved.name),
                }
                let flags = i64::from(!saved.on)
                    | if saved.frozen { 2 } else { 0 }
                    | if saved.locked { 4 } else { 0 };
                self.int(90, flags);
                self.int(62, color_to_dxf(saved.color));
                self.int(370, lineweight_to_dxf(saved.lineweight));
                if let Some(linetype) = self
                    .row_handles
                    .get(&("LTYPE", saved.linetype.to_uppercase()))
                    .copied()
                {
                    self.handle(331, linetype);
                }
            }
        }
    }

    /// The drawing's multileader styles (#240): the `ACAD_MLEADERSTYLE`
    /// dictionary naming a MLEADERSTYLE object per style. An object holds
    /// the leaders' look and the style's lengths: the landing gap (42),
    /// whether there is a dogleg (291) and its length (43), the arrowhead
    /// size (44), the text style (342), and the text height (45).
    fn mleader_style_objects(&mut self, root: Handle, drawing: &Drawing) {
        /// A colour by block.
        const BY_BLOCK: i64 = -1_056_964_608;
        let Some(styles) = self.mleader_styles.take() else {
            return;
        };
        let text_style = self
            .row_handles
            .get(&("STYLE", TextStyle::STANDARD.to_uppercase()))
            .copied()
            .unwrap_or(Handle::NONE);
        self.dictionary(styles.dictionary, root);
        let rows: Vec<(Handle, &MLeaderStyle)> = styles
            .rows
            .iter()
            .filter_map(|(id, handle)| Some((*handle, drawing.mleader_styles().get(*id)?)))
            .collect();
        for (handle, style) in &rows {
            self.group(3, &style.name);
            self.handle(350, *handle);
        }
        for (handle, style) in rows {
            self.group(0, "MLEADERSTYLE");
            self.handle(5, handle);
            self.handle(330, styles.dictionary);
            self.group(100, "AcDbMLeaderStyle");
            // The block a new note is, when the drawing has one by that
            // name (#241).
            let block = style
                .block
                .as_deref()
                .and_then(|name| drawing.blocks().find(name))
                .and_then(|id| self.block_record_handles.get(&id).copied());
            self.int(179, 2);
            self.int(170, if block.is_some() { 1 } else { 2 });
            for (code, value) in [(171, 1), (172, 0), (90, 2)] {
                self.int(code, value);
            }
            self.real(40, 0.0);
            self.real(41, 0.0);
            self.int(173, 1);
            self.int(91, BY_BLOCK);
            self.int(92, -2);
            self.int(290, 1);
            self.real(42, style.landing_gap);
            self.int(291, i64::from(style.dogleg_length > 0.0));
            self.real(43, style.dogleg_length);
            self.group(3, &style.name);
            self.real(44, style.arrow_size);
            self.group(300, "");
            self.handle(342, text_style);
            for (code, value) in [(174, 1), (175, 1), (176, 0), (178, 1)] {
                self.int(code, value);
            }
            self.int(93, BY_BLOCK);
            self.real(45, style.text_height);
            self.int(292, 0);
            self.int(297, 0);
            self.real(46, 4.0);
            if let Some(record) = block {
                self.handle(343, record);
            }
            self.int(94, BY_BLOCK);
            for code in [47, 49, 140] {
                self.real(code, style.block_scale);
            }
            self.int(294, 1);
            self.real(141, 0.0);
            self.int(177, 0);
            self.real(142, style.scale);
            self.int(295, 0);
            self.int(296, 0);
            self.real(143, 3.75);
        }
        self.mleader_styles = Some(styles);
    }

    /// The CLASSES a file needs for the records of later releases it
    /// holds (#226): a wipeout and its variables.
    fn classes(&mut self, drawing: &Drawing) {
        let wipeouts = has_wipeouts(drawing) || !drawing.settings().wipeout_frame;
        let images = !drawing.image_defs().is_empty();
        let classes = [
            (
                has_image_variables(drawing),
                ["RASTERVARIABLES", "AcDbRasterVariables", "ISM"],
                0,
                false,
            ),
            (images, ["IMAGE", "AcDbRasterImage", "ISM"], 127, true),
            (images, ["IMAGEDEF", "AcDbRasterImageDef", "ISM"], 0, false),
            (
                images,
                ["IMAGEDEF_REACTOR", "AcDbRasterImageDefReactor", "ISM"],
                1,
                false,
            ),
            (
                wipeouts,
                ["WIPEOUTVARIABLES", "AcDbWipeoutVariables", "WipeOut"],
                0,
                false,
            ),
            (
                has_wipeouts(drawing),
                ["WIPEOUT", "AcDbWipeout", "WipeOut"],
                127,
                true,
            ),
            (
                has_mleader_styles(drawing),
                [
                    "MLEADERSTYLE",
                    "AcDbMLeaderStyle",
                    "ACDB_MLEADERSTYLE_CLASS",
                ],
                4095,
                false,
            ),
            (
                has_mleaders(drawing),
                ["MULTILEADER", "AcDbMLeader", "ACDB_MLEADER_CLASS"],
                3071,
                true,
            ),
        ];
        for (needed, [record, class, application], flags, entity) in classes {
            if !needed {
                continue;
            }
            self.group(0, "CLASS");
            self.group(1, record);
            self.group(2, class);
            self.group(3, application);
            self.int(90, flags);
            self.int(280, 0);
            self.int(281, i64::from(entity));
        }
    }

    /// A WIPEOUT (#226): an image of no picture, one pixel square, whose
    /// clipping polygon is the boundary. The image sits on the boundary's
    /// box — its corner (10), its width and height as the pixel's
    /// vectors (11, 12) — and the polygon (71 = 2, 91 corners, the first
    /// again last) is in pixel coordinates, from −½ to ½ with y down.
    fn wipeout(&mut self, wipeout: &WipeoutEntity) {
        let bounds = wipeout.bounds();
        let (low, size) = (bounds.min(), bounds.max() - bounds.min());
        self.group(100, "AcDbWipeout");
        self.int(90, 0);
        self.point(10, low);
        self.point(11, Point2::new(size.x, 0.0));
        self.point(12, Point2::new(0.0, size.y));
        self.real(13, 1.0);
        self.real(23, 1.0);
        self.group(340, "0");
        self.int(70, 7);
        self.int(280, 1);
        self.int(281, 50);
        self.int(282, 50);
        self.int(283, 0);
        self.group(360, "0");
        self.int(71, 2);
        self.int(91, wipeout.vertices.len() as i64 + 1);
        for vertex in wipeout.vertices.iter().chain(wipeout.vertices.first()) {
            self.real(14, (vertex.x - low.x) / size.x - 0.5);
            self.real(24, 0.5 - (vertex.y - low.y) / size.y);
        }
    }

    /// A kept record's groups (#184), as the file held them, with its own
    /// handle (5) and owner (the first 330) made those of this file and
    /// every other handle it names mapped to the record it names here —
    /// or to nothing, when that was not kept. A LAYOUT's block record —
    /// the first 330 of its `AcDbLayout` subclass, where the reader finds
    /// it — is `block_record`, the one written for its sheet, whatever the
    /// file's named: two layouts a file gave one record have one each. Its
    /// active viewport (331) is that sheet's own, whether the file named
    /// one or not.
    fn kept_groups(
        &mut self,
        groups: &[(i32, String)],
        own: Handle,
        owner: Handle,
        block_record: Option<Handle>,
        remap: &HashMap<String, Handle>,
    ) {
        let block_record = block_record.and_then(|record| {
            let start = groups
                .iter()
                .position(|(code, value)| *code == 100 && value.trim() == "AcDbLayout")?;
            let at = groups[start..].iter().position(|(code, _)| *code == 330)?;
            Some((start + at, record))
        });
        let own_viewport =
            block_record.and_then(|(_, record)| self.own_viewports.get(&record).copied());
        let subclass = block_record.map_or(groups.len(), |(at, _)| at);
        let names_one = groups[subclass..].iter().any(|(code, _)| *code == 331);
        let mut owner_written = false;
        for (index, (code, value)) in groups.iter().enumerate() {
            match (*code, block_record) {
                (330, Some((at, record))) if at == index => {
                    self.handle(330, record);
                    if let (Some(own), false) = (own_viewport, names_one) {
                        self.handle(331, own);
                    }
                }
                (5, _) => self.handle(5, own),
                (330, _) if !owner_written => {
                    owner_written = true;
                    self.handle(330, owner);
                }
                (331, Some((at, _))) if at < index && own_viewport.is_some() => {
                    self.handle(331, own_viewport.expect("just checked"));
                }
                (code, _) if is_handle_reference(code) => {
                    match remap.get(&value.trim().to_uppercase()) {
                        Some(handle) => self.handle(code, *handle),
                        None => self.group(code, "0"),
                    }
                }
                (code, _) => self.group(code, value),
            }
        }
    }

    /// A GROUP object: its description (300), whether it is unnamed (70)
    /// and selectable (71), and its members by the handles they were
    /// written under (340).
    fn group_object(&mut self, handle: Handle, owner: Handle, group: &Group) {
        self.group(0, "GROUP");
        self.handle(5, handle);
        self.handle(330, owner);
        self.group(100, "AcDbGroup");
        self.group(300, &group.description);
        self.int(70, i64::from(group.is_unnamed()));
        self.int(71, i64::from(group.selectable));
        for member in &group.members {
            if let Some(member) = self.member_handles.get(member).copied() {
                self.handle(340, member);
            }
        }
    }

    /// The drawing's constraints (#271, ADR-0038): the
    /// `CADSLATE_CONSTRAINTS` dictionary naming an XRECORD per constraint,
    /// `C1`, `C2`, … in the order they were made. A record holds the kind
    /// (1), a dimensional constraint's name (2) and value (40), an axis or
    /// a tangent's touch (70), a fix's place (10, 20), where a dimension
    /// is shown (11, 21), and per reference the entity by handle (340), the
    /// part (71: 0 start, 1 end, 2 centre, 3 vertex, 4 point, 5 edge, 6
    /// segment), and a vertex's or segment's index (91).
    fn constraint_objects(&mut self, dictionary: Handle, root: Handle, drawing: &Drawing) {
        let rows: Vec<(Handle, &Constraint)> = drawing
            .constraints()
            .iter()
            .map(|(_, c)| (self.handles.take(), c))
            .collect();
        self.dictionary(dictionary, root);
        for (index, (handle, _)) in rows.iter().enumerate() {
            self.group(3, &format!("C{}", index + 1));
            self.handle(350, *handle);
        }
        for (handle, constraint) in rows {
            let references: Vec<(Handle, &Reference)> = constraint
                .references
                .iter()
                .filter_map(|r| Some((*self.member_handles.get(&r.entity)?, r)))
                .collect();
            self.group(0, "XRECORD");
            self.handle(5, handle);
            self.handle(330, dictionary);
            self.group(100, "AcDbXrecord");
            self.int(280, 1);
            let (word, code, value) = constraint_kind_to_dxf(&constraint.kind);
            self.group(1, word);
            if !constraint.name.is_empty() {
                self.group(2, &constraint.name);
            }
            if let Some(code) = code {
                self.int(70, code);
            }
            if let Some(value) = value {
                self.real(40, value);
            }
            if let Kind::Fix { at } = constraint.kind {
                self.real(10, at.x);
                self.real(20, at.y);
            }
            if let Some(place) = constraint.place {
                self.real(11, place.x);
                self.real(21, place.y);
            }
            for (entity, reference) in references {
                self.handle(340, entity);
                let (part, index) = part_to_dxf(reference.part);
                self.int(71, part);
                if let Some(index) = index {
                    self.int(91, i64::from(index));
                }
            }
        }
    }

    fn dictionary(&mut self, handle: Handle, owner: Handle) {
        self.group(0, "DICTIONARY");
        self.handle(5, handle);
        self.handle(330, owner);
        self.group(100, "AcDbDictionary");
        // Duplicate record cloning: keep existing.
        self.group(281, "1");
    }

    /// A LAYOUT object of this file's own, for a layout made here: its plot
    /// settings, then the layout proper, which names its block record. It
    /// has no margins, so that the paper's origin is the sheet's corner
    /// for every program (ADR-0044). `order` is the tab's place; 0 is the
    /// model's.
    fn layout(
        &mut self,
        handle: Handle,
        owner: Handle,
        name: &str,
        space: Handle,
        order: i64,
        layout: &Layout,
    ) {
        let paper_mm = layout.paper();
        let sheet = layout.sheet();
        let plot = layout.plot_settings();
        let model = order == 0;
        let groups = plot_groups(&plot, &[(70, if model { "1024" } else { "0" }.to_owned())]);
        let group_of = |code: i32| {
            groups
                .iter()
                .find(|(c, _)| *c == code)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        self.group(0, "LAYOUT");
        self.handle(5, handle);
        self.handle(330, owner);
        self.group(100, "AcDbPlotSettings");
        self.group(1, "");
        let paper = if paper_mm == Vec2::new(420.0, 297.0) {
            "A3".to_owned()
        } else {
            format!(
                "{}_x_{}_mm",
                format_real(paper_mm.x),
                format_real(paper_mm.y)
            )
        };
        self.group(4, &paper);
        self.group(6, "");
        for (code, value) in [
            (40, 0.0),
            (41, 0.0),
            (42, 0.0),
            (43, 0.0),
            (44, paper_mm.x),
            (45, paper_mm.y),
            (46, 0.0),
            (47, 0.0),
        ] {
            self.real(code, value);
        }
        for code in [48, 49, 140, 141, 142, 143] {
            self.group(code, &group_of(code));
        }
        // Plot layout flags: the model layout is "model type".
        self.group(70, &group_of(70));
        self.group(72, "1");
        self.group(73, &group_of(73));
        self.group(74, &group_of(74));
        self.group(7, "");
        self.group(75, &group_of(75));
        self.group(76, "0");
        self.group(77, "2");
        self.group(78, "300");
        self.real(147, 1.0);
        self.real(148, 0.0);
        self.real(149, 0.0);
        self.group(100, "AcDbLayout");
        self.group(1, name);
        self.group(70, "1");
        self.int(71, order);
        // The paper's limits: where the sheet lies.
        self.real(10, sheet.min().x);
        self.real(20, sheet.min().y);
        self.real(11, sheet.max().x);
        self.real(21, sheet.max().y);
        self.point(12, Point2::ORIGIN);
        // Extents not yet computed, as every writer leaves them.
        for code in [14, 24, 34] {
            self.real(code, 1e20);
        }
        for code in [15, 25, 35] {
            self.real(code, -1e20);
        }
        self.real(146, 0.0);
        self.point(13, Point2::ORIGIN);
        self.point(16, Point2::new(1.0, 0.0));
        self.point(17, Point2::new(0.0, 1.0));
        self.group(76, "1");
        self.handle(330, space);
        if let Some(own) = self.own_viewports.get(&space).copied() {
            self.handle(331, own);
        }
    }
}

/// Group 6 for a linetype: `BYLAYER`, `BYBLOCK`, or the row's name.
fn linetype_name(linetype: Linetype, table: &LinetypeTable) -> String {
    match linetype {
        Linetype::ByLayer => LINETYPE_BY_LAYER.to_owned(),
        Linetype::ByBlock => LINETYPE_BY_BLOCK.to_owned(),
        Linetype::Named(id) => table.get(id).map_or_else(
            || LinetypeDef::CONTINUOUS.to_owned(),
            |def| def.name.clone(),
        ),
    }
}

/// A text's words as TEXT codes: two `%` in a row start a `%%` code, so a
/// run of them is written each as `%%%`, the code for itself (a fuzzer
/// finding, #177: a run read back shorter). A `%` alone starts no code and
/// is written as it is — `1.0%`, not `1.0%%%`, which a reader that does not
/// know the code shows (#358).
fn text_codes(content: &str) -> String {
    percents(content, |c, out| out.push(c))
}

/// `content` with each character written by `write`, but a run of two or
/// more `%`, written `%%%` each.
fn percents(content: &str, mut write: impl FnMut(char, &mut String)) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut out = String::with_capacity(content.len());
    for (i, &c) in chars.iter().enumerate() {
        let in_run = c == '%' && (i > 0 && chars[i - 1] == '%' || chars.get(i + 1) == Some(&'%'));
        if in_run {
            out.push_str("%%%");
        } else {
            write(c, &mut out);
        }
    }
    out
}

/// A paragraph's words as MTEXT codes: a line break is `\P`, and the
/// characters MTEXT reads as the start of a code — a backslash, a brace,
/// a `%` — are escaped.
fn mtext_codes(content: &str) -> String {
    percents(content, |c, out| match c {
        '\n' => out.push_str("\\P"),
        '\\' => out.push_str("\\\\"),
        '{' => out.push_str("\\{"),
        '}' => out.push_str("\\}"),
        other => out.push(other),
    })
}

/// The `$INSUNITS` code of a unit.
pub(crate) const fn insunits_code(unit: LengthUnit) -> i64 {
    match unit {
        LengthUnit::Inches => 1,
        LengthUnit::Feet => 2,
        LengthUnit::Millimetres => 4,
        LengthUnit::Centimetres => 5,
        LengthUnit::Metres => 6,
    }
}

/// The shortest decimal that parses back to exactly `value`, always with a
/// decimal point so readers treat it as a real.
fn format_real(value: f64) -> String {
    let mut text = value.to_string();
    if !text.contains('.') {
        text.push_str(".0");
    }
    text
}

/// The named-object dictionary entry our constraints are kept under
/// (#271).
pub const CONSTRAINTS_DICTIONARY: &str = "CADSLATE_CONSTRAINTS";

/// A constraint's kind as its XRECORD writes it: the word (1), an axis or
/// a touch (70), a value (40).
fn constraint_kind_to_dxf(kind: &Kind) -> (&'static str, Option<i64>, Option<f64>) {
    match *kind {
        Kind::Coincident => ("Coincident", None, None),
        Kind::Collinear => ("Collinear", None, None),
        Kind::Concentric => ("Concentric", None, None),
        Kind::Fix { .. } => ("Fix", None, None),
        Kind::Parallel => ("Parallel", None, None),
        Kind::Perpendicular => ("Perpendicular", None, None),
        Kind::Horizontal => ("Horizontal", None, None),
        Kind::Vertical => ("Vertical", None, None),
        Kind::Tangent { touch } => (
            "Tangent",
            Some(match touch {
                Touch::Left => 0,
                Touch::Right => 1,
                Touch::Outside => 2,
                Touch::FirstInside => 3,
                Touch::SecondInside => 4,
            }),
            None,
        ),
        Kind::Symmetric => ("Symmetric", None, None),
        Kind::Equal => ("Equal", None, None),
        Kind::Distance { axis, value } => (
            "Distance",
            Some(match axis {
                Axis::Horizontal => 0,
                Axis::Vertical => 1,
                Axis::Aligned => 2,
            }),
            Some(value),
        ),
        Kind::Angle { value } => ("Angle", None, Some(value)),
        Kind::Radius { value } => ("Radius", None, Some(value)),
        Kind::Diameter { value } => ("Diameter", None, Some(value)),
    }
}

/// A part as a constraint's XRECORD writes it: its kind (71) and index (91).
fn part_to_dxf(part: Part) -> (i64, Option<u32>) {
    match part {
        Part::Start => (0, None),
        Part::End => (1, None),
        Part::Center => (2, None),
        Part::Vertex(n) => (3, Some(n)),
        Part::Point => (4, None),
        Part::Edge => (5, None),
        Part::Segment(n) => (6, Some(n)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use cad_core::Point2;
    use cad_document::{Block, Layer, LayerId, LinetypeId, TextStyleId};
    use proptest::prelude::*;

    use super::*;

    fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Entity {
        Entity::Line(LineEntity::new(Point2::new(x0, y0), Point2::new(x1, y1)))
    }

    // ── reading the output back as groups ──

    type Record<'a> = Vec<(i32, &'a str)>;

    fn groups(text: &str) -> Vec<(i32, &str)> {
        let lines: Vec<&str> = text.lines().collect();
        lines
            .chunks(2)
            .map(|pair| (pair[0].trim().parse().unwrap(), pair[1]))
            .collect()
    }

    /// The records of one type, each from its `0` group to the next.
    fn records<'a>(text: &'a str, kind: &str) -> Vec<Record<'a>> {
        let mut out = Vec::new();
        let mut current: Option<Record<'a>> = None;
        for (code, value) in groups(text) {
            if code == 0 {
                if let Some(record) = current.take() {
                    out.push(record);
                }
                if value == kind {
                    current = Some(Vec::new());
                }
            } else if let Some(record) = &mut current {
                record.push((code, value));
            }
        }
        out.extend(current);
        out
    }

    fn value<'a>(record: &Record<'a>, code: i32) -> Option<&'a str> {
        record.iter().find(|(c, _)| *c == code).map(|(_, v)| *v)
    }

    fn values<'a>(record: &Record<'a>, code: i32) -> Vec<&'a str> {
        record
            .iter()
            .filter(|(c, _)| *c == code)
            .map(|(_, v)| *v)
            .collect()
    }

    /// The text of one section.
    fn section<'a>(text: &'a str, name: &str) -> &'a str {
        let start = text
            .find(&format!("  0\nSECTION\n  2\n{name}\n"))
            .unwrap_or_else(|| panic!("no {name} section"));
        let rest = &text[start..];
        let end = rest.find("  0\nENDSEC\n").unwrap();
        &rest[..end]
    }

    /// The record of `kind` whose group 2 is `name`.
    fn named<'a>(text: &'a str, kind: &str, name: &str) -> Record<'a> {
        records(text, kind)
            .into_iter()
            .find(|record| value(record, 2) == Some(name))
            .unwrap_or_else(|| panic!("no {kind} {name}"))
    }

    /// A vertical dimension's rotation is in AcDbAlignedDimension, the
    /// AcDbRotatedDimension marker after it empty, as AutoCAD and every
    /// independent writer of our fixtures put it; and it reads back (#358).
    #[test]
    fn a_rotated_dimension_writes_its_angle_where_autocad_does() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(DimensionEntity::new(
            Measure::Linear {
                a: Point2::new(0.0, 0.0),
                b: Point2::new(0.0, 300.0),
                rotation: std::f64::consts::FRAC_PI_2,
            },
            Point2::new(-20.0, 150.0),
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        let dimension = &records(&text, "DIMENSION")[0];
        let at = |marker: &str| {
            dimension
                .iter()
                .position(|(c, v)| *c == 100 && *v == marker)
                .unwrap()
        };
        let angle = dimension.iter().position(|(c, _)| *c == 50).unwrap();
        assert!(at("AcDbAlignedDimension") < angle && angle < at("AcDbRotatedDimension"));
        assert_eq!(value(dimension, 50), Some("90.0"));
        let back = crate::import::import(text.as_bytes()).unwrap().drawing;
        let read = back
            .entities()
            .find_map(|(_, e)| match e {
                Entity::Dimension(d) => Some(d.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(read.value(), 300.0);
    }

    /// Each DIMENSION names the anonymous block holding its own geometry
    /// when blocks and layouts both hold dimensions (#392): the layouts'
    /// paper blocks are written before the user's blocks, and the
    /// dimensions are counted in that order.
    #[test]
    fn each_dimension_names_the_block_of_its_own_geometry() {
        use cad_document::{Block, Layout};
        let dimension = |length: f64| {
            DimensionEntity::new(
                Measure::Linear {
                    a: Point2::ORIGIN,
                    b: Point2::new(length, 0.0),
                    rotation: 0.0,
                },
                Point2::new(length / 2.0, 10.0),
            )
        };
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.define_block(Block::new(
            "B",
            Point2::ORIGIN,
            vec![EntityRecord::new(dimension(100.0), Properties::default())],
        ))
        .unwrap();
        let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
        tx.insert_in(sheet, dimension(7.0)).unwrap();
        tx.insert(dimension(30.0)).unwrap();
        tx.commit();
        let text = export(&drawing);

        // What each anonymous block's text says, by the block's name.
        let mut shown: HashMap<&str, String> = HashMap::new();
        let mut block = None;
        let mut kind = "";
        for (code, value) in groups(&text) {
            match (code, value) {
                (0, "ENDBLK") => block = None,
                (0, k) => kind = k,
                (2, name) if kind == "BLOCK" && name.starts_with("*D") => block = Some(name),
                (1, words) if matches!(kind, "TEXT" | "MTEXT") => {
                    if let Some(name) = block {
                        shown.entry(name).or_default().push_str(words);
                    }
                }
                _ => {}
            }
        }
        let named: Vec<(&str, f64)> = records(&text, "DIMENSION")
            .iter()
            .map(|record| {
                let length = value(record, 42).unwrap().parse().unwrap();
                (value(record, 2).unwrap(), length)
            })
            .collect();
        assert_eq!(named.len(), 3);
        for (name, length) in named {
            let words = shown.get(name).map_or("", String::as_str);
            assert!(
                words.contains(&format!("{length:.2}")),
                "{name} measures {length} but its block shows {words:?}"
            );
        }
    }

    #[test]
    fn an_empty_drawing_is_a_complete_file_with_its_permanent_rows() {
        let dxf = export(&Drawing::new());
        let sections: Vec<&str> = groups(&dxf)
            .windows(2)
            .filter(|pair| pair[0] == (0, "SECTION"))
            .map(|pair| pair[1].1)
            .collect();
        assert_eq!(
            sections,
            [
                "HEADER", "CLASSES", "TABLES", "BLOCKS", "ENTITIES", "OBJECTS"
            ]
        );
        assert!(dxf.ends_with("  0\nEOF\n"));
        let header = section(&dxf, "HEADER");
        assert!(header.contains("  9\n$ACADVER\n  1\nAC1015\n"));
        assert!(header.contains("  9\n$HANDSEED\n  5\n"));
        assert!(!header.contains("$EXTMIN"), "nothing to have extents");

        let tables: Vec<&str> = records(&dxf, "TABLE")
            .iter()
            .map(|table| value(table, 2).unwrap())
            .collect();
        assert_eq!(
            tables,
            [
                "VPORT",
                "LTYPE",
                "LAYER",
                "STYLE",
                "VIEW",
                "UCS",
                "APPID",
                "DIMSTYLE",
                "BLOCK_RECORD"
            ]
        );
        let names = |kind: &str| -> Vec<&str> {
            records(&dxf, kind)
                .iter()
                .map(|row| value(row, 2).unwrap())
                .collect()
        };
        assert_eq!(names("LTYPE"), ["ByBlock", "ByLayer", "Continuous"]);
        assert_eq!(names("LAYER"), ["0"]);
        assert_eq!(names("STYLE"), ["Standard"]);
        assert_eq!(names("BLOCK_RECORD"), ["*Model_Space", "*Paper_Space"]);
        assert_eq!(names("BLOCK"), ["*Model_Space", "*Paper_Space"]);
        assert_eq!(value(&named(&dxf, "TABLE", "LTYPE"), 70), Some("3"));
        assert!(section(&dxf, "ENTITIES").ends_with("ENTITIES\n"));

        // Every handle is unique and every owner is a handle, or none. (The
        // header's one group 5 is the seed, not a handle.)
        let all = groups(&dxf[dxf.find("  0\nSECTION\n  2\nCLASSES\n").unwrap()..]);
        let handles: Vec<&str> = all
            .iter()
            .filter(|(code, _)| *code == 5)
            .map(|(_, v)| *v)
            .collect();
        let unique: HashSet<&str> = handles.iter().copied().collect();
        assert_eq!(handles.len(), unique.len());
        for (code, owner) in &all {
            if matches!(code, 330 | 340 | 350 | 390) {
                assert!(*owner == "0" || unique.contains(owner), "owner {owner}");
            }
        }
        let seed = value(&groups(section(&dxf, "HEADER")), 5).unwrap();
        assert!(!unique.contains(seed), "the seed is the first free handle");
        // The root dictionary names the groups, layouts, and plot styles;
        // the layouts dictionary names one layout per space.
        let dictionaries = records(&dxf, "DICTIONARY");
        assert_eq!(
            values(&dictionaries[0], 3),
            ["ACAD_GROUP", "ACAD_LAYOUT", "ACAD_PLOTSTYLENAME"]
        );
        assert_eq!(values(&dictionaries[2], 3), ["Layout1", "Model"]);
        let layouts = records(&dxf, "LAYOUT");
        assert_eq!(
            layouts
                .iter()
                // The first group 1 is the plot settings' style sheet, empty.
                .map(|l| *values(l, 1).last().unwrap())
                .collect::<Vec<_>>(),
            ["Model", "Layout1"]
        );
        let model = named(&dxf, "BLOCK_RECORD", "*Model_Space");
        // A layout's first 330 is its owner, the dictionary; its last names
        // its block record, which points back.
        assert_eq!(values(&layouts[0], 330).last(), value(&model, 5).as_ref());
        assert_eq!(value(&model, 340), value(&layouts[0], 5));
    }

    /// #563: a number a file holds may overflow where those it is worked out
    /// of do not — the height of a viewport's view, an angle in degrees,
    /// where a centred text starts, a hatch's lines, a dimension as it is
    /// laid out. The transaction refuses what makes one, so what is saved
    /// opens again.
    #[test]
    fn what_a_file_could_not_hold_of_an_object_never_reaches_one() {
        use cad_document::{
            ArcEntity, DimensionEntity, HatchEntity, HatchStyle, Justification, Measure, Path,
            TextEntity, ViewportEntity, WipeoutEntity,
        };
        let p = Point2::new;
        let window = |scale| ViewportEntity::new(p(100.0, 50.0), 100.0, 100.0, p(0.0, 0.0), scale);
        let arc = |start| ArcEntity::new(p(0.0, 0.0), 1.0, start, 1.0);
        let label = |height, rotation| {
            let mut text = TextEntity::new(p(0.0, 0.0), height, rotation, "WIDE WORDS");
            text.justification = Justification::Center;
            text
        };
        let triangle = || Path {
            vertices: vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)],
            bulges: vec![0.0; 3],
            closed: true,
        };
        let hatch = |angle, scale| HatchEntity {
            loops: vec![triangle()],
            style: HatchStyle::Pattern {
                name: "ANSI31".to_owned(),
                angle,
                scale,
                origin: p(0.0, 0.0),
            },
        };
        let between = |x: f64| {
            let (a, b) = (p(-x, 0.0), p(x, 0.0));
            DimensionEntity::new(Measure::Aligned { a, b }, p(0.0, 10.0))
        };
        // As a transformation leaves it, which checks no area.
        let cover = |x: f64| WipeoutEntity {
            vertices: vec![p(-x, 0.0), p(x, 0.0), p(x, 1.0)],
        };
        let cases: [(&str, Entity, Entity); 8] = [
            (
                "a view's height",
                window(1e-300).into(),
                window(1e-308).into(),
            ),
            ("an arc's angle", arc(0.5).into(), arc(1e307).into()),
            (
                "a text's angle",
                label(1.0, 0.5).into(),
                label(1.0, 1e307).into(),
            ),
            (
                "a text's start",
                label(1.0, 0.0).into(),
                label(1e308, 0.0).into(),
            ),
            (
                "a hatch's angle",
                hatch(0.5, 1.0).into(),
                hatch(1e307, 1.0).into(),
            ),
            (
                "a hatch's lines",
                hatch(0.0, 1.0).into(),
                hatch(0.0, 1e308).into(),
            ),
            (
                "a dimension's value",
                between(5.0).into(),
                between(1e308).into(),
            ),
            ("a wipeout's size", cover(5.0).into(), cover(1e308).into()),
        ];
        for (what, sound, overflowing) in cases {
            for (entity, refused) in [(sound, false), (overflowing, true)] {
                let mut drawing = Drawing::from_entities([line(0.0, 0.0, 1.0, 0.0)]);
                let mut tx = drawing.transaction();
                let sheet = tx.add_layout(Layout::named("Sheet")).unwrap();
                // A viewport's own check refuses it where it is put in.
                let inserted = tx.insert_in(sheet, entity);
                let report = tx.commit();
                let was = inserted.is_err() || report.refused.is_some();
                assert_eq!(was, refused, "{what}: {inserted:?} {report:?}");
                let text = export(&drawing);
                assert!(
                    !text.contains("\ninf\n") && !text.contains("\n-inf\n"),
                    "{what}"
                );
                let back = crate::import(text.as_bytes()).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!(
                    back.drawing.len(),
                    drawing.len(),
                    "{what}: {:?}",
                    back.report
                );
            }
        }
    }

    /// #563: a wipeout's corners are written as fractions of its size, which
    /// one scaled until they are one point has not. Its edit is refused, on
    /// its own and in a definition, and the file still holds the wipeout.
    #[test]
    fn a_wipeout_scaled_to_nothing_never_reaches_a_file() {
        use cad_document::WipeoutEntity;
        let p = Point2::new;
        let corners = vec![p(1.0, 1.0), p(2.0, 1.0), p(1.0, 2.0)];
        let wipeout = WipeoutEntity::new(corners).unwrap();
        // From one point, to too near for a reader to tell apart, to small.
        for (factor, refused) in [(1e-20, true), (1e-10, true), (1e-6, false)] {
            // As SCALE leaves it, which moves each corner and checks nothing.
            let corners = wipeout.vertices.iter();
            let scaled = WipeoutEntity {
                vertices: corners
                    .map(|corner| p(1.0, 1.0) + (*corner - p(1.0, 1.0)) * factor)
                    .collect(),
            };

            let mut drawing = Drawing::from_entities([wipeout.clone().into()]);
            let (id, _) = drawing.entities().next().unwrap();
            let mut tx = drawing.transaction();
            tx.replace_whole(id, scaled.clone()).unwrap();
            assert_eq!(tx.commit().refused.is_some(), refused, "{factor}");

            let mut defined = Drawing::new();
            let mut tx = defined.transaction();
            let record = EntityRecord::new(scaled, Properties::default());
            tx.define_block(Block::new("COVER", p(0.0, 0.0), vec![record]))
                .unwrap();
            assert_eq!(tx.commit().refused.is_some(), refused, "{factor}");
            assert_eq!(
                defined.blocks().iter().any(|(_, b)| b.name == "COVER"),
                !refused
            );

            for drawing in [&drawing, &defined] {
                let text = export(drawing);
                assert!(!text.contains("NaN"), "{factor}: {text}");
                let back = crate::import(text.as_bytes()).expect("our own file");
                assert_eq!(back.drawing.len(), drawing.len(), "{:?}", back.report);
                assert_eq!(export(&back.drawing), text, "{factor}");
            }
        }
    }

    /// #563: a style is a few sound numbers, and may put what is drawn by it
    /// out of range all the same. An edit of the style alone is refused for a
    /// dimension or a multileader drawn before it, one in a definition too,
    /// and the file is what it was; a style nothing is drawn by is kept.
    #[test]
    fn a_style_that_puts_what_it_draws_out_of_range_is_refused() {
        use cad_document::{
            BlockReferenceEntity, DimStyle, DimStyleId, DimensionEntity, MLeaderContent,
            MLeaderEntity, MLeaderStyle, MLeaderStyleId, Measure,
        };
        let p = Point2::new;
        let (a, b) = (p(0.0, 0.0), p(100.0, 0.0));
        let dimension = || DimensionEntity::new(Measure::Aligned { a, b }, p(0.0, 10.0));
        let note = || MLeaderEntity::new(a, b, MLeaderContent::Text("NOTE".to_owned()));
        let enlarge = |drawing: &mut Drawing| {
            let style = DimStyle {
                scale: 1e308,
                ..drawing.dim_styles().get(DimStyleId::FIRST).unwrap().clone()
            };
            let mut tx = drawing.transaction();
            tx.replace_dim_style(DimStyleId::FIRST, style).unwrap();
            tx.commit().refused
        };
        let holds = |drawing: &Drawing, before: &str| {
            assert_eq!(export(drawing), before, "nothing changed");
            let back = crate::import(before.as_bytes()).expect("our own file");
            assert_eq!(back.drawing.len(), drawing.len());
        };

        let mut drawn = Drawing::from_entities([dimension().into()]);
        let before = export(&drawn);
        assert!(enlarge(&mut drawn).is_some());
        holds(&drawn, &before);

        // Placed by a block, and by none.
        for placed in [true, false] {
            let mut drawing = Drawing::new();
            let mut tx = drawing.transaction();
            let record = EntityRecord::new(dimension(), Properties::default());
            let block = tx
                .define_block(Block::new("PART", a, vec![record]))
                .unwrap();
            if placed {
                let _ = tx.insert(BlockReferenceEntity::new(block, a, 1.0, 0.0));
            }
            tx.commit();
            let before = export(&drawing);
            assert!(enlarge(&mut drawing).is_some(), "placed: {placed}");
            holds(&drawing, &before);
        }

        let mut noted = Drawing::from_entities([note().into()]);
        let before = export(&noted);
        let style = MLeaderStyle {
            text_height: f64::MAX,
            ..noted
                .mleader_styles()
                .get(MLeaderStyleId::FIRST)
                .unwrap()
                .clone()
        };
        let mut tx = noted.transaction();
        tx.replace_mleader_style(MLeaderStyleId::FIRST, style)
            .unwrap();
        assert!(tx.commit().refused.is_some());
        holds(&noted, &before);

        // Nothing is drawn by it yet; what would be is refused, and one
        // whose dimension goes in the same edit is not.
        let mut empty = Drawing::new();
        assert_eq!(enlarge(&mut empty), None);
        let mut tx = empty.transaction();
        let _ = tx.insert(dimension());
        assert!(tx.commit().refused.is_some());
        holds(&empty, &export(&empty));
        let mut leaving = Drawing::from_entities([dimension().into()]);
        let (id, _) = leaving.entities().next().unwrap();
        let style = DimStyle {
            scale: 1e308,
            ..DimStyle::named(DimStyle::STANDARD)
        };
        let mut tx = leaving.transaction();
        tx.remove(id).unwrap();
        tx.replace_dim_style(DimStyleId::FIRST, style).unwrap();
        assert_eq!(tx.commit().refused, None);
    }

    /// #563: a circle may be finite where what it reaches is not.
    #[test]
    fn extents_that_overflow_are_left_out_so_the_file_opens_again() {
        let circle = CircleEntity::new(Point2::new(1.5e308, 0.0), 1e308);
        let text = export(&Drawing::from_entities([circle.into()]));
        assert!(!text.contains("inf"));
        assert_eq!(
            crate::import(text.as_bytes())
                .expect("our own file")
                .drawing
                .len(),
            1
        );
    }

    #[test]
    fn a_line_is_written_with_its_handle_owner_layer_and_coordinates() {
        let dxf = export(&Drawing::from_entities([line(0.0, 0.0, 100.0, 50.5)]));
        let lines = records(&dxf, "LINE");
        assert_eq!(lines.len(), 1);
        let codes: Vec<i32> = lines[0].iter().map(|(code, _)| *code).collect();
        assert_eq!(codes, [5, 330, 100, 8, 100, 10, 20, 30, 11, 21, 31]);
        assert_eq!(value(&lines[0], 8), Some("0"));
        assert_eq!(values(&lines[0], 100), ["AcDbEntity", "AcDbLine"]);
        assert_eq!(
            (
                value(&lines[0], 10),
                value(&lines[0], 20),
                value(&lines[0], 11),
                value(&lines[0], 21)
            ),
            (Some("0.0"), Some("0.0"), Some("100.0"), Some("50.5"))
        );
        // Its owner is model space's block record.
        let model = named(&dxf, "BLOCK_RECORD", "*Model_Space");
        assert_eq!(value(&lines[0], 330), value(&model, 5));
        // And the header has the extents of the one line.
        let header = section(&dxf, "HEADER");
        assert!(header.contains("  9\n$EXTMIN\n 10\n0.0\n 20\n0.0\n 30\n0.0\n"));
        assert!(header.contains("  9\n$EXTMAX\n 10\n100.0\n 20\n50.5\n 30\n0.0\n"));
    }

    #[test]
    fn circles_and_arcs_are_written_with_angles_in_degrees() {
        use std::f64::consts::{FRAC_PI_2, PI};
        let dxf = export(&Drawing::from_entities([
            Entity::Circle(CircleEntity::new(Point2::new(1.0, 2.0), 3.5)),
            Entity::Arc(ArcEntity::new(Point2::new(0.0, 0.0), 10.0, FRAC_PI_2, PI)),
        ]));
        let circle = &records(&dxf, "CIRCLE")[0];
        assert_eq!(
            (value(circle, 10), value(circle, 20), value(circle, 40)),
            (Some("1.0"), Some("2.0"), Some("3.5"))
        );
        let arc = &records(&dxf, "ARC")[0];
        assert_eq!(values(arc, 100), ["AcDbEntity", "AcDbCircle", "AcDbArc"]);
        assert_eq!(
            (value(arc, 40), value(arc, 50), value(arc, 51)),
            (Some("10.0"), Some("90.0"), Some("180.0"))
        );
    }

    /// #115: a bulge is written after the vertex that starts the arc
    /// segment, and nowhere else.
    #[test]
    fn bulges_are_written_as_group_42_after_their_vertices() {
        let slot = PolylineEntity::with_bulges(
            vec![
                Point2::new(0.0, 0.0),
                Point2::new(10.0, 0.0),
                Point2::new(10.0, 4.0),
                Point2::new(0.0, 4.0),
            ],
            vec![0.0, 1.0, 0.0, -0.5],
            true,
        );
        let dxf = export(&Drawing::from_entities([Entity::Polyline(slot)]));
        let polyline = &records(&dxf, "LWPOLYLINE")[0];
        let data: Vec<(i32, &str)> = polyline
            .iter()
            .copied()
            .filter(|(code, _)| matches!(code, 10 | 20 | 42 | 70 | 90))
            .collect();
        assert_eq!(
            data,
            [
                (90, "4"),
                (70, "1"),
                (10, "0.0"),
                (20, "0.0"),
                (10, "10.0"),
                (20, "0.0"),
                (42, "1.0"),
                (10, "10.0"),
                (20, "4.0"),
                (10, "0.0"),
                (20, "4.0"),
                (42, "-0.5"),
            ]
        );
    }

    #[test]
    fn a_polyline_is_written_as_an_lwpolyline() {
        let triangle = PolylineEntity::new(
            vec![
                Point2::new(0.0, 0.0),
                Point2::new(4.0, 0.0),
                Point2::new(4.0, 3.0),
            ],
            false,
        );
        let dxf = export(&Drawing::from_entities([Entity::Polyline(triangle)]));
        assert!(records(&dxf, "POLYLINE").is_empty() && records(&dxf, "VERTEX").is_empty());
        let polyline = &records(&dxf, "LWPOLYLINE")[0];
        assert_eq!(values(polyline, 100), ["AcDbEntity", "AcDbPolyline"]);
        assert_eq!(
            (value(polyline, 90), value(polyline, 70)),
            (Some("3"), Some("0"))
        );
        assert_eq!(values(polyline, 10), ["0.0", "4.0", "4.0"]);
        assert_eq!(values(polyline, 20), ["0.0", "0.0", "3.0"]);
    }

    #[test]
    fn output_is_deterministic_and_ordered_by_entity_id() {
        let mut drawing = Drawing::new();
        let mut ids = Vec::new();
        for x in [1.0, 2.0, 3.0, 4.0] {
            let mut tx = drawing.transaction();
            ids.push(
                tx.insert(LineEntity::new(Point2::new(x, 0.0), Point2::new(x, 1.0)))
                    .unwrap(),
            );
            tx.commit();
        }
        // Removing from the middle reorders dense storage; export must not care.
        let mut tx = drawing.transaction();
        tx.remove(ids[1]).unwrap();
        tx.commit();

        let dxf = export(&drawing);
        let lines = records(section(&dxf, "ENTITIES"), "LINE");
        let xs: Vec<&str> = lines.iter().map(|l| value(l, 10).unwrap()).collect();
        assert_eq!(xs, ["1.0", "3.0", "4.0"]);
        // Handles follow: one more each time.
        let handles: Vec<u64> = lines
            .iter()
            .map(|l| u64::from_str_radix(value(l, 5).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(handles[1], handles[0] + 1);
        assert_eq!(handles[2], handles[0] + 2);
        assert_eq!(export(&drawing), dxf);
    }

    #[test]
    fn reals_always_carry_a_decimal_point() {
        assert_eq!(format_real(100.0), "100.0");
        assert_eq!(format_real(-0.5), "-0.5");
        assert_eq!(format_real(707.1067811865476), "707.1067811865476");
        assert_eq!(format_real(1e21), "1000000000000000000000.0");
    }

    #[test]
    fn the_viewport_looks_at_the_whole_drawing() {
        let dxf = export(&Drawing::from_entities([line(-100.0, 0.0, 100.0, 50.0)]));
        let viewport = named(&dxf, "VPORT", "*Active");
        assert_eq!(
            (value(&viewport, 12), value(&viewport, 22)),
            (Some("0.0"), Some("25.0"))
        );
        // 200 across at an aspect of 1.5 wants 133.3 of height; with margin.
        let height: f64 = value(&viewport, 40).unwrap().parse().unwrap();
        assert!((height - 200.0 / VIEW_ASPECT * 1.1).abs() < 1e-9);
        let empty = export(&Drawing::new());
        assert_eq!(
            value(&named(&empty, "VPORT", "*Active"), 40),
            Some("1000.0")
        );
    }

    // ── layers, colours, linetypes, lineweights (#139, #152) ──

    /// Layers `walls` (dashed, colour 1, locked) and `hidden` (off, a
    /// lineweight), the linetypes Dashed and Dot, and lines with every
    /// kind of property.
    fn styled() -> Drawing {
        let (walls, hidden) = (LayerId::from_raw(1), LayerId::from_raw(2));
        let (dashed, dot) = (LinetypeId::from_raw(1), LinetypeId::from_raw(2));
        let layers = [
            Layer {
                color: Color::Index(1),
                linetype: Linetype::Named(dashed),
                locked: true,
                ..Layer::named("walls")
            },
            Layer {
                on: false,
                lineweight: Lineweight::Hundredths(50),
                ..Layer::named("hidden")
            },
        ];
        let linetypes = [
            LinetypeDef::built_in_named("Dashed").unwrap(),
            LinetypeDef::built_in_named("Dot").unwrap(),
        ];
        let at = |y: f64| Entity::Line(LineEntity::new(Point2::new(0.0, y), Point2::new(10.0, y)));
        let entities = [
            (at(0.0), Properties::default()),
            (at(1.0), Properties::on(walls)),
            (
                at(2.0),
                Properties {
                    color: Color::Index(5),
                    linetype: Linetype::Named(dot),
                    lineweight: Lineweight::Hundredths(35),
                    ..Properties::on(hidden)
                },
            ),
            (
                at(3.0),
                Properties {
                    color: Color::ByBlock,
                    linetype: Linetype::ByBlock,
                    lineweight: Lineweight::ByBlock,
                    ..Properties::default()
                },
            ),
            (
                at(4.0),
                Properties {
                    linetype: Linetype::CONTINUOUS,
                    lineweight: Lineweight::Default,
                    ..Properties::on(walls)
                },
            ),
        ];
        Drawing::from_parts(layers, linetypes, entities)
            .unwrap()
            .with_settings(DrawingSettings {
                current_layer: walls,
                current_color: Color::Index(3),
                current_linetype: Linetype::Named(dot),
                current_lineweight: Lineweight::Hundredths(25),
                current_dim_style: cad_document::DimStyleId::FIRST,
                current_text_style: cad_document::TextStyleId::FIRST,
                ltscale: 20.0,
                unit: None,
                point_style: cad_document::PointStyle::new(35, 2.5),
                wipeout_frame: true,
                image_frame: true,
                current_mleader_style: MLeaderStyleId::FIRST,
            })
            .unwrap()
    }

    #[test]
    fn the_tables_are_written_with_patterns_switches_lineweights_and_linetypes() {
        let dxf = export(&styled());
        let dashed = named(&dxf, "LTYPE", "Dashed");
        assert_eq!(value(&dashed, 3), Some("__ __ __ __ __ __ __"));
        assert_eq!(
            (value(&dashed, 72), value(&dashed, 73)),
            (Some("65"), Some("2"))
        );
        assert_eq!(value(&dashed, 40), Some("0.75"));
        assert_eq!(values(&dashed, 49), ["0.5", "-0.25"]);
        assert_eq!(values(&dashed, 74), ["0", "0"], "a plain dash per element");
        assert_eq!(values(&named(&dxf, "LTYPE", "Dot"), 49), ["0.0", "-0.25"]);
        assert_eq!(value(&named(&dxf, "TABLE", "LTYPE"), 70), Some("5"));

        let walls = named(&dxf, "LAYER", "walls");
        assert_eq!(value(&walls, 70), Some("4"), "locked");
        assert_eq!(value(&walls, 62), Some("1"));
        assert_eq!(value(&walls, 6), Some("Dashed"));
        assert_eq!(value(&walls, 370), Some("-3"), "the default width");
        let hidden = named(&dxf, "LAYER", "hidden");
        assert_eq!(value(&hidden, 62), Some("-7"), "off: a negative colour");
        assert_eq!(value(&hidden, 370), Some("50"));
        let zero = named(&dxf, "LAYER", "0");
        assert_eq!(value(&zero, 6), Some("Continuous"));
        // Every layer shares the one plot style.
        let placeholder = &records(&dxf, "ACDBPLACEHOLDER")[0];
        assert_eq!(value(&walls, 390), value(placeholder, 5));
    }

    #[test]
    fn an_entity_carries_its_layer_and_its_own_colour_linetype_and_lineweight_only() {
        let dxf = export(&styled());
        let own: Vec<Vec<(i32, &str)>> = records(section(&dxf, "ENTITIES"), "LINE")
            .iter()
            .map(|line| {
                line.iter()
                    .copied()
                    .filter(|(code, _)| matches!(code, 8 | 6 | 62 | 370))
                    .collect()
            })
            .collect();
        assert_eq!(
            own,
            vec![
                vec![(8, "0")],
                vec![(8, "walls")],
                vec![(8, "hidden"), (6, "Dot"), (62, "5"), (370, "35")],
                vec![(8, "0"), (6, "BYBLOCK"), (62, "0"), (370, "-2")],
                vec![(8, "walls"), (6, "Continuous"), (370, "-3")],
            ]
        );
    }

    #[test]
    fn the_header_carries_the_settings_that_are_not_a_new_drawings() {
        let header = section(&export(&styled()), "HEADER").to_owned();
        assert!(header.contains("  9\n$CLAYER\n  8\nwalls\n"));
        assert!(header.contains("  9\n$CECOLOR\n 62\n3\n"));
        assert!(header.contains("  9\n$CELTYPE\n  6\nDot\n"));
        assert!(header.contains("  9\n$CELWEIGHT\n370\n25\n"));
        assert!(header.contains("  9\n$LTSCALE\n 40\n20.0\n"));
        assert!(!header.contains("$INSUNITS"));

        let header = section(&export(&Drawing::new()), "HEADER").to_owned();
        for variable in ["$CLAYER", "$CECOLOR", "$CELTYPE", "$CELWEIGHT", "$LTSCALE"] {
            assert!(!header.contains(variable), "{variable}");
        }
    }

    #[test]
    fn everything_the_drawing_holds_survives_export_import_export_byte_for_byte() {
        let first = export(&styled());
        let back = crate::import(first.as_bytes()).unwrap();
        assert_eq!(back.report.layers, 2);
        assert_eq!(back.report.linetypes, 2);
        assert_eq!(
            back.report.created_layers + back.report.created_linetypes,
            0
        );
        assert!(!back.report.has_unsupported_content());
        let drawing = &back.drawing;
        let walls = drawing.layers().find("walls").unwrap();
        let walls_row = drawing.layers().get(walls).unwrap();
        assert!(walls_row.locked && walls_row.color == Color::Index(1));
        let hidden = drawing.layers().find("hidden").unwrap();
        assert_eq!(
            drawing.layers().get(hidden).unwrap().lineweight,
            Lineweight::Hundredths(50),
            "a layer's lineweight is written now"
        );
        let settings = drawing.settings();
        assert_eq!(settings.current_layer, walls);
        assert_eq!(settings.current_color, Color::Index(3));
        assert_eq!(settings.current_lineweight, Lineweight::Hundredths(25));
        assert_eq!(settings.ltscale, 20.0);
        let lineweights: Vec<Lineweight> = {
            let mut records: Vec<_> = drawing.records().collect();
            records.sort_by_key(|(id, _)| *id);
            records
                .iter()
                .map(|(_, record)| record.properties.lineweight)
                .collect()
        };
        assert_eq!(
            lineweights,
            [
                Lineweight::ByLayer,
                Lineweight::ByLayer,
                Lineweight::Hundredths(35),
                Lineweight::ByBlock,
                Lineweight::Default
            ]
        );
        assert_eq!(export(drawing), first);
    }

    #[test]
    fn blocks_are_written_as_records_definitions_and_inserts_and_survive_a_round_trip() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let chair = tx
            .define_block(Block::new(
                "Chair",
                Point2::new(1.0, 2.0),
                vec![EntityRecord::new(
                    LineEntity::new(Point2::ORIGIN, Point2::new(10.0, 0.0)),
                    Properties {
                        color: Color::ByBlock,
                        ..Properties::default()
                    },
                )],
            ))
            .unwrap();
        let pair = tx
            .define_block(Block::new(
                "Pair",
                Point2::ORIGIN,
                vec![
                    EntityRecord::new(
                        BlockReferenceEntity::new(chair, Point2::ORIGIN, 1.0, 0.0),
                        Properties::default(),
                    ),
                    EntityRecord::new(
                        BlockReferenceEntity::new(chair, Point2::new(20.0, 0.0), 1.0, 0.0),
                        Properties::default(),
                    ),
                ],
            ))
            .unwrap();
        tx.insert(BlockReferenceEntity::new(
            pair,
            Point2::new(100.0, 0.0),
            1.0,
            0.0,
        ))
        .unwrap();
        // Mirrored, twice the size, a quarter turn, in red.
        tx.insert_with(
            BlockReferenceEntity {
                mirrored: true,
                ..BlockReferenceEntity::new(
                    chair,
                    Point2::new(0.0, 50.0),
                    2.0,
                    std::f64::consts::FRAC_PI_2,
                )
            },
            Properties {
                color: Color::Index(1),
                ..Properties::default()
            },
        )
        .unwrap();
        tx.commit();

        let first = export(&drawing);
        let names: Vec<&str> = records(&first, "BLOCK_RECORD")
            .iter()
            .map(|row| value(row, 2).unwrap())
            .collect();
        assert_eq!(names, ["*Model_Space", "*Paper_Space", "Chair", "Pair"]);
        let chair_record = named(&first, "BLOCK_RECORD", "Chair");
        let chair_block = named(&first, "BLOCK", "Chair");
        assert_eq!(
            value(&chair_block, 330),
            value(&chair_record, 5),
            "the block names its record"
        );
        assert_eq!(
            (value(&chair_block, 10), value(&chair_block, 20)),
            (Some("1.0"), Some("2.0"))
        );
        // The chair's line is owned by the chair's record; the pair holds two inserts.
        let blocks = section(&first, "BLOCKS");
        let seat = &records(blocks, "LINE")[0];
        assert_eq!(value(seat, 330), value(&chair_record, 5));
        assert_eq!(value(seat, 62), Some("0"));
        let inserts = records(blocks, "INSERT");
        assert_eq!(inserts.len(), 2);
        assert_eq!(value(&inserts[1], 10), Some("20.0"));
        // The mirrored reference in the model: scales, angle, colour.
        let placed = records(section(&first, "ENTITIES"), "INSERT");
        assert_eq!(placed.len(), 2);
        let mirrored = &placed[1];
        assert_eq!(values(mirrored, 100), ["AcDbEntity", "AcDbBlockReference"]);
        assert_eq!(
            (
                value(mirrored, 41),
                value(mirrored, 42),
                value(mirrored, 43),
                value(mirrored, 50)
            ),
            (Some("2.0"), Some("-2.0"), Some("2.0"), Some("90.0"))
        );
        assert_eq!(value(mirrored, 62), Some("1"));
        assert!(
            value(&placed[0], 41).is_none(),
            "a scale of one is not written"
        );

        let back = crate::import(first.as_bytes()).unwrap();
        assert!(!back.report.has_unsupported_content());
        assert_eq!((back.report.blocks, back.report.block_references), (2, 2));
        let mirrored = back
            .drawing
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::BlockRef(reference) if reference.mirrored => Some(reference.clone()),
                _ => None,
            })
            .next()
            .expect("the mirrored chair");
        assert_eq!(mirrored.scale, 2.0);
        assert!((mirrored.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert_eq!(export(&back.drawing), first, "byte-identical");
    }

    #[test]
    fn a_text_is_written_with_its_insertion_height_words_angle_and_justification() {
        let plain = TextEntity::new(Point2::new(1.0, 2.0), 2.5, 0.0, "Hello world");
        let turned = TextEntity::new(
            Point2::new(10.0, 0.0),
            5.0,
            std::f64::consts::FRAC_PI_2,
            "Up",
        )
        .justified(Justification::Center);
        let right = TextEntity::new(Point2::new(50.0, 0.0), 5.0, 0.0, "End")
            .justified(Justification::Right);
        let start = right.start();
        let dxf = export(&Drawing::from_entities([
            Entity::Text(plain),
            Entity::Text(turned.clone()),
            Entity::Text(right),
        ]));
        let texts = records(&dxf, "TEXT");
        assert_eq!(texts.len(), 3);
        assert_eq!(
            values(&texts[0], 100),
            ["AcDbEntity", "AcDbText", "AcDbText"]
        );
        assert_eq!(
            (
                value(&texts[0], 10),
                value(&texts[0], 20),
                value(&texts[0], 40),
                value(&texts[0], 1)
            ),
            (Some("1.0"), Some("2.0"), Some("2.5"), Some("Hello world"))
        );
        assert!(value(&texts[0], 72).is_none() && value(&texts[0], 7).is_none());
        // A centred text: the alignment point is the insertion, group 72 is 1,
        // and the first point is where the baseline starts.
        let centred_start = turned.start();
        assert_eq!(
            value(&texts[1], 10),
            Some(format_real(centred_start.x).as_str())
        );
        assert_eq!(
            value(&texts[1], 20),
            Some(format_real(centred_start.y).as_str())
        );
        assert_eq!(
            (
                value(&texts[1], 50),
                value(&texts[1], 72),
                value(&texts[1], 11),
                value(&texts[1], 21)
            ),
            (Some("90.0"), Some("1"), Some("10.0"), Some("0.0"))
        );
        assert_eq!(value(&texts[2], 10), Some(format_real(start.x).as_str()));
        assert_eq!(
            (value(&texts[2], 72), value(&texts[2], 11)),
            (Some("2"), Some("50.0"))
        );
    }

    /// A fuzzer finding (#177): a `%` written as itself starts a `%%` code
    /// on reading, so a run of them came back shorter and a text ending in
    /// `%%` lost it.
    #[test]
    fn a_percent_sign_in_a_text_or_a_paragraph_survives() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(TextEntity::new(
            Point2::ORIGIN,
            2.5,
            0.0,
            "100% sure, 50%% more, %%%%%%%%%%%",
        ))
        .unwrap();
        tx.insert(MTextEntity::new(
            Point2::new(0.0, 10.0),
            60.0,
            2.5,
            0.0,
            "rate 5%\nends %%".to_owned(),
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        // A `%` alone as it is; a run of them escaped each (#177, #358).
        assert!(text.contains("\n100% sure, 50%%%%%% more, %%%%%%%%%%%%%%%%%%%%%%%%%%%%%%%%%\n"));
        let back = crate::import(text.as_bytes()).unwrap();
        let mut contents: Vec<String> = back
            .drawing
            .entities()
            .map(|(_, entity)| match entity {
                Entity::Text(text) => text.content.clone(),
                Entity::MText(text) => text.content.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        contents.sort();
        assert_eq!(
            contents,
            vec!["100% sure, 50%% more, %%%%%%%%%%%", "rate 5%\nends %%"]
        );
        assert!(!back.report.has_unsupported_content());
        assert_eq!(back.report.formatting_dropped, 0);
        assert_eq!(export(&back.drawing), text);
    }

    /// A character beyond the first 65,536 — an emoji, a mathematical
    /// letter, a CJK Extension B character — goes out as a surrogate pair
    /// of escapes, as AutoCAD writes it, and comes back as itself (#393).
    #[test]
    fn a_character_beyond_the_basic_plane_survives() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(TextEntity::new(Point2::ORIGIN, 2.5, 0.0, "smile 😀 x"))
            .unwrap();
        tx.insert(MTextEntity::new(
            Point2::new(0.0, 10.0),
            60.0,
            2.5,
            0.0,
            "𝑥 = 𠀋\n😀".to_owned(),
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        assert!(text.contains("\nsmile \\U+D83D\\U+DE00 x\n"));
        let back = crate::import(text.as_bytes()).unwrap();
        let mut contents: Vec<String> = back
            .drawing
            .entities()
            .map(|(_, entity)| match entity {
                Entity::Text(text) => text.content.clone(),
                Entity::MText(text) => text.content.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        contents.sort();
        assert_eq!(contents, vec!["smile 😀 x", "𝑥 = 𠀋\n😀"]);
        assert!(!back.report.has_unsupported_content());
        assert_eq!(export(&back.drawing), text);
    }

    /// #430: a line break a DWG's text may hold is a space in the file, as
    /// the reader takes it, so what is read saves again as the same file;
    /// the records a DWG is written from keep the break itself.
    #[test]
    fn a_line_break_in_single_line_text_does_not_split_its_group() {
        use cad_document::{DimensionEntity, Measure};
        let drawing = Drawing::from_entities([Entity::Text(TextEntity::new(
            Point2::ORIGIN,
            1.0,
            0.0,
            "first\nsecond\r",
        ))]);
        let text = export(&drawing);
        assert!(text.contains("\nfirst second \n"), "{text}");
        let back = crate::import(text.as_bytes()).expect("a readable file");
        let (_, Entity::Text(read)) = back.drawing.entities().next().unwrap() else {
            panic!("a text");
        };
        assert_eq!(read.content, "first second ");
        assert_eq!(back.report.with_dropped_properties, 0, "spaces, as written");
        // Read, the drawing is what the file says: saved again and read
        // again, the same file, and its text line the first file's.
        let second = export(&back.drawing);
        assert!(second.contains("\nfirst second \n"));
        let third = export(&crate::import(second.as_bytes()).unwrap().drawing);
        assert_eq!(third, second, "saved again, the same file");
        let records = export_records(&drawing);
        assert!(
            records
                .iter()
                .flat_map(|r| &r.groups)
                .any(|(_, value)| value == "first\nsecond\r"),
            "the records keep the break"
        );

        // An override is MTEXT: its break is `\\P`, read as one line and
        // reported, as before.
        let mut dimension = DimensionEntity::new(
            Measure::Aligned {
                a: Point2::new(0.0, 0.0),
                b: Point2::new(10.0, 0.0),
            },
            Point2::new(5.0, 5.0),
        );
        dimension.text_override = Some("A\nB".to_owned());
        let text = export(&Drawing::from_entities([Entity::Dimension(dimension)]));
        assert!(text.contains("\nA\\PB\n"), "{text}");
        let back = crate::import(text.as_bytes()).expect("a readable file");
        assert_eq!(back.report.formatting_dropped, 1);
    }

    /// #428: what a DWG's Unicode strings are written from — every
    /// character outside ASCII as itself, a pair as the one character it
    /// is, and the escape of a backslash before a literal `\U+` kept, so
    /// the reader's decoding gives the text back.
    #[test]
    fn unicode_writes_the_characters_and_keeps_a_literal_escape() {
        let text = "Gr\\U+00F6\\U+00DFe \\U+2300 \\U+D834\\U+DD1E \\U+005CU+0041";
        assert_eq!(unicode(text), "Größe ⌀ 𝄞 \\U+005CU+0041");
        assert_eq!(unicode("plain"), "plain");
        // The code page has ö and ß, not ⌀: that one stays an escape.
        assert_eq!(
            code_page("Gr\\U+00F6\\U+00DFe \\U+2300"),
            b"Gr\xF6\xDFe \\U+2300"
        );
        // Read back, each is the text it was escaped from.
        let original = "Größe ⌀ 𝄞 \\U+0041";
        assert_eq!(
            crate::import::unescaped(
                &unicode(&escaped(original)),
                crate::import::read_as_character
            ),
            original
        );
    }

    /// #637: a caret is written `^` and a space, since one before another
    /// character is a control character's code, and comes back alone: in a
    /// TEXT, in an MTEXT — at the end of a piece too — and in a name. A
    /// DWG, written from the records, has no such codes.
    #[test]
    fn a_caret_is_written_as_its_code_and_survives() {
        let long = format!("{}^I^ I", "x".repeat(MTEXT_PIECE - 1));
        let words = ["x^2", "^I", "^ I", "^^ ^", "a\tb", &long];
        for words in words {
            let mut drawing = Drawing::new();
            let mut tx = drawing.transaction();
            tx.add_layer(Layer::named("P^I")).unwrap();
            tx.insert(TextEntity::new(Point2::ORIGIN, 2.5, 0.0, words))
                .unwrap();
            let at = Point2::new(0.0, 10.0);
            tx.insert(MTextEntity::new(at, 60.0, 2.5, 0.0, words.to_owned()))
                .unwrap();
            tx.commit();
            let text = export(&drawing);
            let written = words.replace('^', "^ ");
            assert!(text.contains(&format!("\n  1\n{written}\n")), "{text}");
            assert!(text.contains("\nP^ I\n"));
            let back = crate::import(text.as_bytes()).unwrap();
            assert!(back.drawing.layers().find("P^I").is_some());
            assert_eq!(back.report.formatting_dropped, 0, "{words:?}");
            let contents: Vec<&str> = back
                .drawing
                .entities()
                .map(|(_, entity)| match entity {
                    Entity::Text(text) => text.content.as_str(),
                    Entity::MText(text) => text.content.as_str(),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(contents, [words, words]);
            assert_eq!(export(&back.drawing), text);
            let records = export_records(&drawing);
            let text = records.iter().find(|r| r.kind == "TEXT").unwrap();
            assert!(text.groups.contains(&(1, words.to_owned())), "{text:?}");
        }
    }

    /// Words that read like an escape — `\U+0041` in a note about escapes
    /// — are written so that they are not taken for the character: the
    /// backslash as `\U+005C`. They come back as written, in a TEXT and in
    /// an MTEXT, where the next words up to a semicolon used to vanish as
    /// an alignment code (#394).
    #[test]
    fn words_that_read_like_an_escape_survive() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(TextEntity::new(
            Point2::ORIGIN,
            2.5,
            0.0,
            "see \\U+0041 here, \\U+D83D\\U+DE00, \\U+",
        ))
        .unwrap();
        tx.insert(MTextEntity::new(
            Point2::new(0.0, 10.0),
            60.0,
            2.5,
            0.0,
            "see \\U+0041; here".to_owned(),
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        assert!(
            text.contains("\nsee \\U+005CU+0041 here, \\U+005CU+D83D\\U+005CU+DE00, \\U+005CU+\n")
        );
        assert!(text.contains("\nsee \\\\U+005CU+0041; here\n"));
        let back = crate::import(text.as_bytes()).unwrap();
        let mut contents: Vec<String> = back
            .drawing
            .entities()
            .map(|(_, entity)| match entity {
                Entity::Text(text) => text.content.clone(),
                Entity::MText(text) => text.content.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        contents.sort();
        assert_eq!(
            contents,
            vec![
                "see \\U+0041 here, \\U+D83D\\U+DE00, \\U+",
                "see \\U+0041; here"
            ]
        );
        assert!(!back.report.has_unsupported_content());
        assert_eq!(back.report.formatting_dropped, 0);
        assert_eq!(export(&back.drawing), text);
    }

    /// `%%065` in a file's TEXT is `A`, as AutoCAD reads it (#397); and
    /// words of ours that read `%%065` are written so that they come back
    /// as written, each `%` of the run escaped.
    #[test]
    fn a_character_code_reads_as_its_character_and_words_like_one_survive() {
        let file = "  0\nSECTION\n  2\nENTITIES\n  0\nTEXT\n  8\n0\n 10\n0.0\n 20\n0.0\n 40\n1.0\n  1\n%%065BC\n  0\nENDSEC\n  0\nEOF\n";
        let read = crate::import(file.as_bytes()).unwrap();
        let contents = |drawing: &Drawing| -> Vec<String> {
            drawing
                .entities()
                .map(|(_, entity)| match entity {
                    Entity::Text(text) => text.content.clone(),
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(contents(&read.drawing), ["ABC"]);
        assert_eq!(read.report.formatting_dropped, 0);

        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(TextEntity::new(
            Point2::ORIGIN,
            2.5,
            0.0,
            "code %%065, 5%065",
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        assert!(text.contains("\ncode %%%%%%065, 5%065\n"));
        let back = crate::import(text.as_bytes()).unwrap();
        assert_eq!(contents(&back.drawing), ["code %%065, 5%065"]);
        assert_eq!(back.report.formatting_dropped, 0);
        assert_eq!(export(&back.drawing), text);
    }

    /// #181: an ellipse and an arc of one are written as DXF holds them and
    /// read back the same, byte for byte on the second pass.
    #[test]
    fn ellipses_are_written_with_their_axis_ratio_and_parameters_and_survive() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(EllipseEntity::new(
            Point2::new(10.0, 20.0),
            cad_core::Vec2::new(30.0, 40.0),
            0.6,
        ))
        .unwrap();
        tx.insert(EllipseEntity::arc(
            Point2::ORIGIN,
            cad_core::Vec2::new(25.0, 0.0),
            0.4,
            0.5,
            2.0,
        ))
        .unwrap();
        tx.commit();
        let text = export(&drawing);
        let records = records(&text, "ELLIPSE");
        assert_eq!(records.len(), 2);
        assert_eq!(value(&records[0], 11), Some("30.0"));
        assert_eq!(value(&records[0], 21), Some("40.0"));
        assert_eq!(value(&records[0], 40), Some("0.6"));
        assert_eq!(value(&records[0], 41), Some("0.0"));
        assert_eq!(value(&records[0], 42), Some("6.283185307179586"));
        assert_eq!(value(&records[1], 41), Some("0.5"));
        assert_eq!(value(&records[1], 42), Some("2.0"));
        let back = crate::import(text.as_bytes()).unwrap();
        assert_eq!(back.report.ellipses, 2);
        assert_eq!(export(&back.drawing), text);
    }

    /// #182: a spline is written with its degree, counts, knots, weights,
    /// control points, and fit points, and reads back the same.
    #[test]
    fn splines_are_written_whole_and_survive() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let through = cad_document::SplineEntity::through(&[
            Point2::new(0.0, 0.0),
            Point2::new(30.0, 60.0),
            Point2::new(70.0, 60.0),
            Point2::new(100.0, 0.0),
        ])
        .unwrap();
        tx.insert(through).unwrap();
        tx.commit();
        let text = export(&drawing);
        let records = records(&text, "SPLINE");
        assert_eq!(records.len(), 1);
        assert_eq!(value(&records[0], 71), Some("3"));
        assert_eq!(value(&records[0], 72), Some("8"));
        assert_eq!(value(&records[0], 73), Some("4"));
        assert_eq!(value(&records[0], 74), Some("4"));
        let back = crate::import(text.as_bytes()).unwrap();
        assert_eq!(back.report.splines, 1);
        assert_eq!(export(&back.drawing), text);
    }

    #[test]
    fn a_paragraph_is_written_as_mtext_with_breaks_and_codes_escaped_and_survives() {
        let long: String = (0..300)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(MTextEntity::new(
            Point2::new(0.0, 10.0),
            40.0,
            2.5,
            0.3,
            "Site plan\nscale 1:50 {a\\b}",
        ))
        .unwrap();
        tx.insert(MTextEntity::new(
            Point2::ORIGIN,
            400.0,
            2.5,
            0.0,
            long.clone(),
        ))
        .unwrap();
        tx.commit();

        let dxf = export(&drawing);
        let texts = records(&dxf, "MTEXT");
        assert_eq!(texts.len(), 2);
        assert_eq!(values(&texts[0], 100), ["AcDbEntity", "AcDbMText"]);
        assert_eq!(
            (
                value(&texts[0], 10),
                value(&texts[0], 20),
                value(&texts[0], 40),
                value(&texts[0], 41),
                value(&texts[0], 71)
            ),
            (
                Some("0.0"),
                Some("10.0"),
                Some("2.5"),
                Some("40.0"),
                Some("1")
            )
        );
        assert_eq!(
            value(&texts[0], 1),
            Some("Site plan\\Pscale 1:50 \\{a\\\\b\\}")
        );
        assert_eq!(
            value(&texts[0], 50),
            Some(format_real(0.3f64.to_degrees()).as_str())
        );
        // Three hundred characters: 250 in group 3, the rest in group 1.
        assert_eq!(values(&texts[1], 3), [&long[..250]]);
        assert_eq!(value(&texts[1], 1), Some(&long[250..]));
        assert!(value(&texts[1], 50).is_none());

        let back = crate::import(dxf.as_bytes()).unwrap();
        assert!(!back.report.has_unsupported_content());
        assert_eq!(back.report.formatting_dropped, 0);
        let paragraphs: Vec<&MTextEntity> = back
            .drawing
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::MText(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(paragraphs.len(), 2);
        assert!(
            paragraphs
                .iter()
                .any(|text| text.content == "Site plan\nscale 1:50 {a\\b}" && text.width == 40.0)
        );
        assert!(paragraphs.iter().any(|text| text.content == long));
        assert_eq!(export(&back.drawing), dxf, "byte-identical");
    }

    #[test]
    fn a_text_style_other_than_standard_is_named_on_its_texts() {
        let roman = TextStyleId::from_raw(1);
        let drawing = Drawing::from_tables(
            [],
            [],
            [TextStyle::named("Roman")],
            [],
            [],
            [
                (
                    Entity::Text(TextEntity {
                        style: roman,
                        ..TextEntity::new(Point2::ORIGIN, 2.5, 0.0, "Hi")
                    }),
                    Properties::default(),
                ),
                (
                    Entity::MText(MTextEntity {
                        style: roman,
                        ..MTextEntity::new(Point2::ORIGIN, 40.0, 2.5, 0.0, "Para")
                    }),
                    Properties::default(),
                ),
            ],
        )
        .unwrap();
        let dxf = export(&drawing);
        assert_eq!(value(&records(&dxf, "TEXT")[0], 7), Some("Roman"));
        assert_eq!(value(&records(&dxf, "MTEXT")[0], 7), Some("Roman"));
        assert_eq!(value(&named(&dxf, "STYLE", "Roman"), 3), Some("txt"));
    }

    proptest! {
        #[test]
        fn formatted_reals_parse_back_exactly(value in proptest::num::f64::NORMAL | proptest::num::f64::ZERO) {
            prop_assert_eq!(format_real(value).parse::<f64>().unwrap(), value);
        }
    }
}

#[cfg(test)]
mod record_tests {
    use cad_core::Point2;
    use cad_document::{Drawing, LineEntity};

    use super::*;
    use crate::import;

    /// The records are the text's groups, cut at every record and placed
    /// in their sections, and read back they make the same drawing.
    #[test]
    fn export_records_are_the_text_cut_into_records() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        tx.insert(LineEntity::new(Point2::ORIGIN, Point2::new(3.0, 4.0)))
            .unwrap();
        tx.commit();
        let records = export_records(&drawing);
        let text = export(&drawing);
        let kinds: Vec<&str> = records.iter().map(|r| r.kind.as_str()).collect();
        assert!(kinds.contains(&"$ACADVER"), "{kinds:?}");
        assert!(kinds.contains(&"CLASS") || !text.contains("\nCLASS\n"));
        assert!(kinds.contains(&"TABLE"), "{kinds:?}");
        assert!(kinds.contains(&"LAYER"), "{kinds:?}");
        assert!(kinds.contains(&"BLOCK"), "{kinds:?}");
        assert!(kinds.contains(&"ENDBLK"), "{kinds:?}");
        assert!(kinds.contains(&"LINE"), "{kinds:?}");
        assert!(kinds.contains(&"LAYOUT"), "{kinds:?}");
        assert!(!kinds.contains(&"SECTION"));
        assert!(!kinds.contains(&"EOF"));
        let line = records.iter().find(|r| r.kind == "LINE").unwrap();
        assert_eq!(line.section, Section::Entities);
        assert!(
            line.groups.contains(&(11, "3.0".to_owned())),
            "{:?}",
            line.groups
        );
        // Every group of the text is in some record, in order, but the
        // section markers.
        let total: usize = records.iter().map(|r| r.groups.len() + 1).sum();
        let lines = text.lines().count() / 2;
        // SECTION + 2 name per section (6 sections), ENDSEC ×6, EOF.
        assert_eq!(total, lines - 6 * 2 - 6 - 1, "{text}");
        let again = crate::import_records(records, &crate::ImportLimits::default()).unwrap();
        assert_eq!(again.drawing.records().count(), 1);
        assert_eq!(
            again.report.summary(),
            import(text.as_bytes()).unwrap().report.summary()
        );
    }
}

/// The file a picture's IMAGEDEF names (1): its name, with the extension of
/// its format unless the name ends in one.
fn image_file_name(def: &ImageDef) -> String {
    let lower = def.name.to_lowercase();
    let extensions: &[&str] = match def.format {
        cad_document::ImageFormat::Png => &[".png"],
        cad_document::ImageFormat::Jpeg => &[".jpg", ".jpeg"],
    };
    if def.is_missing() || extensions.iter().any(|e| lower.ends_with(e)) {
        def.name.clone()
    } else {
        format!("{}.{}", def.name, def.format.extension())
    }
}
