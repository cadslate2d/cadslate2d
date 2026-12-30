//! DXF import: a tolerant, defensive ASCII reader.
//!
//! The reader accepts any DXF release, because it only looks at the HEADER,
//! TABLES, BLOCKS, and ENTITIES sections, and there at the LAYER, LTYPE,
//! and STYLE tables, at block definitions, and at LINE, CIRCLE, ARC,
//! polyline, TEXT, MTEXT, and INSERT records. Everything else is counted
//! and reported.
//!
//! Tables may come after the entities that use them, in theory, a block
//! may place one defined after it, and a file may name a layer or
//! linetype it never defines; so entities are read with their properties
//! as names, and the names are resolved — rows made for the undefined
//! ones, and reported — once the whole file has been read.

use std::collections::{HashMap, HashSet};

use cad_core::tolerance::{LinearTolerance, ParametricTolerance};
use cad_core::{Aabb, EntityId, LengthUnit, Point2, Vec2};
use cad_document::draw_order::{Painted, tiers_of};
use cad_document::{
    ArcEntity, AttributeDefinitionEntity, Axis, Block, BlockId, BlockReferenceEntity, BlockTable,
    CircleEntity, Color, Constraint, DimStyle, DimStyleId, DimensionEntity, Drawing, DrawingParts,
    DrawingSettings, EllipseEntity, Entity, EntityRecord, HatchEntity, HatchStyle, Justification,
    Kind, Layer, LayerId, LayerState, Layout, LayoutId, LeaderEntity, LineEntity, Linetype,
    LinetypeDef, LinetypeId, Lineweight, MLeaderContent, MLeaderStyle, MLeaderStyleId, MTextEntity,
    Measure, Part, PointEntity, PointStyle, PolylineEntity, Properties, RawEntity, RawGroup,
    RayEntity, Reference, SavedLayer, TextEntity, TextStyle, TextStyleId, Touch, ViewportEntity,
    XLineEntity, check_name, nearest_index, same_name,
};

use crate::dim_fill;
use crate::export::{VIEWPORT_ENABLED, insunits_code};
use crate::properties::{
    LAYER_FROZEN, LAYER_LOCKED, LINETYPE_BY_BLOCK, LINETYPE_BY_LAYER, color_from_dxf,
    lineweight_from_dxf, pattern_from_dxf,
};
use crate::text_codes::{plain_line, plain_mtext};
use crate::{DxfError, ImportReport};

/// Start of every binary DXF file.
const BINARY_SENTINEL: &[u8] = b"AutoCAD Binary DXF";
/// The UTF-8 byte order mark some writers put before the first line —
/// ezdxf's `utf-8-sig`, Notepad — which says nothing a reader needs.
const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";
/// Records that belong to the entity before them (POLYLINE vertices, INSERT
/// attributes) and are not counted on their own.
/// Records that follow another and are read with it: none, now that
/// ATTRIB is read for its INSERT (#183).
const SUBORDINATE_RECORDS: [&str; 0] = [];
/// The group an embedded object begins with, up to the record's end.
const EMBEDDED_OBJECT: i32 = 101;
/// POLYLINE flag bits for 3D polylines, meshes, and polyface meshes.
const POLYLINE_NOT_2D: i64 = 8 | 16 | 32 | 64;
/// Polyline flag bit: closed.
const POLYLINE_CLOSED: i64 = 1;
/// POLYLINE flag bits for a polyline PEDIT has fitted, by arcs (2) or by a
/// spline (4).
const POLYLINE_FITTED: i64 = 2 | 4;
/// VERTEX flag bit: a control point of a spline-fit polyline's frame,
/// which is not drawn.
const VERTEX_SPLINE_FRAME: i64 = 16;
/// Report key for a fitted POLYLINE (#395): kept as it is drawn — the
/// fitted vertices, with their bulges — and its fit dropped: a spline's
/// frame, a curve's tangents, so it can no longer be decurved.
pub(crate) const FITTED_POLYLINE: &str = "(fitted POLYLINE kept as drawn)";
/// Report key for supported entity types with geometry the drawing cannot hold.
pub(crate) const INVALID: &str = "(invalid geometry)";
/// Report keys for what a VIEWPORT carries that a window cannot hold yet
/// (#642): a twist (51), a view target (17, 27), frozen layers (331), a
/// clipping boundary (340). The window is imported without them, and said.
const VIEWPORT_TWISTED: &str = "(VIEWPORT twisted)";
const VIEWPORT_TARGET: &str = "(VIEWPORT target)";
const VIEWPORT_FROZEN_LAYERS: &str = "(VIEWPORT frozen layers)";
const VIEWPORT_CLIPPED: &str = "(VIEWPORT clipped)";
/// Report keys for table rows the drawing cannot hold as written.
const BAD_LAYER_NAME: &str = "(layer name)";
const BAD_LINETYPE_NAME: &str = "(linetype name)";
const BAD_LINETYPE_PATTERN: &str = "(linetype pattern)";
const BAD_TEXT_STYLE_NAME: &str = "(text style name)";
/// A text style value no text can be drawn by (#221).
const BAD_TEXT_STYLE: &str = "(text style values)";
const BAD_DIM_STYLE_NAME: &str = "(dimension style name)";
/// Report key for a dimension style with a value a dimension cannot be
/// drawn by: the row is kept with the default for that value.
const BAD_DIM_STYLE: &str = "(dimension style values)";
/// Report key for a layer state the drawing cannot hold: its name taken
/// or not allowed (#228).
const BAD_LAYER_STATE: &str = "(layer state)";
/// Report key for a named view the drawing cannot hold: its name taken
/// or not allowed, or no size (#235).
const BAD_VIEW: &str = "(view)";
/// A multileader style with no name, a name taken, or values no
/// multileader can be drawn by (#240).
const BAD_MLEADER_STYLE: &str = "(multileader style)";
/// Report key for a pattern too fine for its region at its scale: filled solid.
const TOO_DENSE: &str = "(HATCH pattern too dense)";
/// Report key for a DIMENSION of a kind the drawing has no measure for.
const UNKNOWN_DIMENSION: &str = "(DIMENSION of an unknown kind)";
const BAD_BLOCK_NAME: &str = "(block name)";
/// A GROUP the drawing cannot have: a name taken or not allowed (#214).
const BAD_GROUP: &str = "(group)";
/// A GROUP none of whose objects the drawing holds (#214).
const EMPTY_GROUP: &str = "(group without objects)";
/// One of our constraints the drawing cannot hold: an object it refers
/// to is not there, or not the part it names (#271).
const BAD_CONSTRAINT: &str = "(constraint)";
/// AutoCAD's constraints, an associative network the drawing does not
/// read (#271): the geometry is read, the constraints are not.
const ASSOC_CONSTRAINTS: &str = "ACDBASSOC2DCONSTRAINTGROUP";
/// Report key for a layer whose colour is a true colour: the drawing holds
/// the index palette, so the layer takes the nearest index (ADR-0018).
const LAYER_TRUE_COLOUR: &str = "(layer true colour)";
/// Report key for blocks nested deeper than the model follows: what lies
/// below that depth is not drawn.
const NESTING_TOO_DEEP: &str = "(blocks nested too deep)";
/// Report keys for what an INSERT carries that a reference cannot hold:
/// the reference is imported as far as the model holds, the rest said.
const INSERT_NON_UNIFORM: &str = "(INSERT with a non-uniform scale)";
/// An object stored in a coordinate system tilted out of the drawing's
/// plane (#391): its normal (210, 220, 230) is neither up nor down. It is
/// kept as read, in its own coordinates.
const EXTRUSION_TILTED: &str = "(extrusion out of the plane)";
/// A text AutoCAD draws backwards — by its generation flag (71, 2), or by
/// a normal pointing down (#391), but not both, which cancel (#398). It is
/// placed where it stands, and read the right way round.
const TEXT_BACKWARDS: &str = "(text drawn backwards)";
/// A text AutoCAD draws upside down, by its generation flag (71, 4): read
/// the right way up (#398).
const TEXT_UPSIDE_DOWN: &str = "(text drawn upside down)";
const INSERT_ARRAY: &str = "(INSERT array)";
/// Report key for an MTEXT set in more columns than one, which release
/// 2018 says in its embedded object (#625): its words are kept, in one.
const MTEXT_COLUMNS: &str = "(MTEXT in columns)";
/// A multiline text with its lines nearer or farther apart than the
/// drawing's are (#646).
const MTEXT_SPACING: &str = "(MTEXT line spacing)";
/// A linear dimension whose extension lines slant; they are drawn square
/// (#646).
const DIMENSION_OBLIQUE: &str = "(DIMENSION with oblique extension lines)";
/// Report key for an MTEXT with a background (90, bits 1 and 2): its words
/// are kept, and what the background hid behind them shows.
const MTEXT_BACKGROUND: &str = "(MTEXT background)";
/// Report key for an MTEXT with a frame drawn round it (90, bit 16), which
/// release 2018 has.
const MTEXT_FRAME: &str = "(MTEXT frame)";
/// Report key for an attribute, or its definition, whose words are a
/// paragraph in its embedded object (#625): the ones of its own, a line at
/// most, are kept.
const ATTRIBUTE_PARAGRAPH: &str = "(attribute of several lines)";
/// Report key for an XLINE or a RAY in a block's definition: a block
/// cannot hold one, so it is left out (#415).
const CONSTRUCTION_IN_BLOCK: &str = "(XLINE or RAY in a block)";
/// Most of a path the report gives, counted from its end: a file name is no
/// longer.
const MAX_PATH_SHOWN: usize = 255;
/// Report key for an INSERT of a block the file never defines: not imported.
const INSERT_UNDEFINED: &str = "(INSERT of an undefined block)";
/// Report key for the text and shapes of a complex linetype: the dashes
/// are kept, the rest is not.
const LINETYPE_SHAPES: &str = "(linetype shapes)";
/// Longest type name kept in the report.
const MAX_KIND_LENGTH: usize = 32;

/// Bounds on what an import may consume (DESIGN §43). Imported files are
/// untrusted: every quantity a file can grow is bounded here, and reaching
/// a bound is a structured error or a report line, never an allocation in
/// proportion to a claimed count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportLimits {
    /// Bytes of file.
    pub max_bytes: usize,
    /// Entities, in the drawing and in block definitions together.
    pub max_entities: usize,
    /// Rows of each table — layers, linetypes, text styles, blocks —
    /// those the file defines and those made for names it uses but never
    /// defines. Past the limit, a defined row is an error and a name that
    /// would make one is treated as a name no row can have.
    pub max_table_rows: usize,
    /// Groups in one record: a polyline's vertices, a paragraph's pieces.
    pub max_record_groups: usize,
    /// Bytes in one group value.
    pub max_value_bytes: usize,
    /// Levels of block nesting the drawing follows; deeper is reported.
    pub max_nesting: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            max_bytes: 256 * 1024 * 1024,
            max_entities: 2_000_000,
            max_table_rows: 100_000,
            max_record_groups: 1_000_000,
            max_value_bytes: 64 * 1024,
            max_nesting: BlockTable::MAX_NESTING,
        }
    }
}

/// A successfully imported drawing and the account of what was skipped.
#[derive(Debug)]
pub struct Import {
    pub drawing: Drawing,
    pub report: ImportReport,
}

/// Imports an ASCII DXF file with the default limits.
pub fn import(bytes: &[u8]) -> Result<Import, DxfError> {
    import_with_limits(bytes, &ImportLimits::default())
}

/// The section a record of another front end belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// A header variable: the record's kind is its name (`$INSUNITS`).
    Header,
    Classes,
    Tables,
    Blocks,
    Entities,
    Objects,
}

/// A record as another front end hands it over (ADR-0036): the DWG reader
/// decodes an object and gives its fields here under the DXF group codes
/// the specification lists beside them, so what a record means is written
/// once, in this reader. Values are text, as a file would carry them: a
/// number in the shortest form that reads back exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub section: Section,
    /// The record's kind (`LINE`, `LAYER`, `BLOCK`), or a header
    /// variable's name.
    pub kind: String,
    pub groups: Vec<(i32, String)>,
}

/// Imports records from another front end into a fresh drawing, as
/// `import_with_limits` reads a file: the header variables first, then
/// the tables, the blocks, the entities, and the objects, in the order
/// given. A record of a kind this reader does not know is counted and
/// reported, as it is in a file.
pub fn import_records(
    records: impl IntoIterator<Item = Record>,
    limits: &ImportLimits,
) -> Result<Import, DxfError> {
    let mut reader = Reader::new(Groups::new("", limits.max_value_bytes), limits);
    for record in records {
        reader.hand_over(record)?;
    }
    reader.finish()
}

/// The viewports among `records` that are their papers' own and no windows,
/// by handle: those this reader leaves out of the drawing it makes of them,
/// found by reading the sheets and no more. A writer of another format, which
/// has to say in that format's way which they are, asks here rather than by a
/// rule of its own: the number 1 is not enough to say it, nor is another
/// number to deny it (#631).
///
/// A record that cannot be read says nothing.
pub fn papers_own_viewports(records: &[Record]) -> HashSet<u64> {
    let limits = ImportLimits::default();
    let mut reader = Reader::new(Groups::new("", limits.max_value_bytes), &limits);
    let of_a_sheet = |record: &&Record| match record.section {
        Section::Header => record.kind == ANOTHER_PROGRAMS,
        Section::Classes => false,
        Section::Tables => record.kind == "BLOCK_RECORD",
        Section::Blocks => matches!(record.kind.as_str(), "BLOCK" | "VIEWPORT" | "ENDBLK"),
        Section::Entities => record.kind == "VIEWPORT",
        Section::Objects => record.kind == "LAYOUT",
    };
    for record in records.iter().filter(of_a_sheet) {
        let _ = reader.hand_over(record.clone());
    }
    reader.layouts();
    let handles = reader.papers_own.iter();
    handles
        .filter_map(|handle| u64::from_str_radix(handle, 16).ok())
        .collect()
}

/// Imports an ASCII DXF file into a fresh drawing with an empty history.
pub fn import_with_limits(bytes: &[u8], limits: &ImportLimits) -> Result<Import, DxfError> {
    if bytes.len() > limits.max_bytes {
        return Err(DxfError::FileTooLarge {
            bytes: bytes.len(),
            limit: limits.max_bytes,
        });
    }
    if bytes.starts_with(BINARY_SENTINEL) {
        return Err(DxfError::BinaryDxf);
    }
    // A byte order mark is not part of the first group code (#396).
    let bytes = bytes.strip_prefix(BYTE_ORDER_MARK).unwrap_or(bytes);
    let text = decoded(bytes);

    let mut reader = Reader::new(Groups::new(&text, limits.max_value_bytes), limits);
    reader.read_file()?;
    reader.finish()
}

/// The file's text. A file of 2007 or later is UTF-8; an earlier one is in
/// its code page — Windows-1252 in practice — with every other character
/// written `\U+XXXX` (#358). Bytes that are not UTF-8 are read as
/// Windows-1252, and each escape as the character it stands for, as
/// [`read_as_character`] says, after the caret codes, which are written
/// last (#637).
fn decoded(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => std::borrow::Cow::Owned(bytes.iter().map(|&b| windows_1252(b)).collect()),
    };
    let text = match text {
        std::borrow::Cow::Borrowed(text) => uncareted(text),
        std::borrow::Cow::Owned(text) => std::borrow::Cow::Owned(uncareted(&text).into_owned()),
    };
    match text {
        std::borrow::Cow::Borrowed(text) => unescaped(text, read_as_character),
        std::borrow::Cow::Owned(text) => {
            std::borrow::Cow::Owned(unescaped(&text, read_as_character).into_owned())
        }
    }
}

/// What stands in the text for the line feed a `^J` is, which would split
/// the line it is on: a vertical tab, which breaks a paragraph as well
/// ([`plain_mtext`]) and is a space in a line, as a line feed is.
pub(crate) const LINE_FEED_IN_A_LINE: char = '\u{B}';

/// A DXF file's `text`, two lines to a group, with its caret codes read
/// (#637): `^` and a space is a caret, and in words `^I` is a tab, `^J` a
/// line feed, and `^M` a carriage return. A caret before anything else is
/// left as it is: the other control characters say nothing in words, while
/// a file of a program that writes a caret bare, as ours to 0.4.0 did,
/// means `A^B` by `A^B`. So does a name by `REV^Main`, which can hold no
/// control character, and would be lost with what is under it. A DWG's
/// strings have no such codes, and never come here.
fn uncareted(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('^') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n');
    let mut kind = "";
    while let Some(code_line) = lines.next() {
        out.push_str(code_line);
        let value = lines.next().unwrap_or("");
        let code = code_line.trim().parse::<i32>().ok();
        if code == Some(0) {
            kind = trimmed(value);
        }
        let words = code.is_some_and(|code| holds_words(kind, code));
        let mut chars = value.chars().peekable();
        while let Some(c) = chars.next() {
            let code = match (c, chars.peek()) {
                ('^', Some(' ')) => Some('^'),
                ('^', Some('I')) if words => Some('\t'),
                ('^', Some('J')) if words => Some(LINE_FEED_IN_A_LINE),
                ('^', Some('M')) if words => Some('\r'),
                _ => None,
            };
            if code.is_some() {
                chars.next();
            }
            out.push(code.unwrap_or(c));
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Whether group `code` of a record of `kind` is words a drawing shows, not
/// a name: a text's, a paragraph's with its pieces — an attribute's is in an
/// embedded object, under the same codes — and an attribute's prompt, a
/// dimension's own text, a multileader's.
fn holds_words(kind: &str, code: i32) -> bool {
    match kind {
        "TEXT" | "DIMENSION" => code == 1,
        "MTEXT" | "ATTRIB" | "ATTDEF" => matches!(code, 1 | 3),
        "MULTILEADER" => code == 304,
        _ => false,
    }
}

/// Whether a `\U+XXXX` escape of `c` is read as `c`: all but an ASCII
/// control character, which is left as written so no line is split — the
/// writer never escapes one, writing a space (#430). A C1 control, 0x80
/// to 0x9F, splits no line: the writer escapes it, as it does every
/// character outside ASCII, and a byte of the code page reads as one, so
/// it is read as itself, or a file would save again with its escape
/// escaped.
pub(crate) fn read_as_character(c: char) -> bool {
    !c.is_ascii_control()
}

/// A group's value without what pads it: whitespace, and an ASCII control
/// character at either end, which the writer writes as a space (#430) — a
/// value read with a NUL at its start would be written with a space
/// there, and read again without it.
fn trimmed(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c.is_ascii_control())
}

/// `text` with each `\U+XXXX` escape of a character `decode` takes written
/// as that character, and the others as they are. A character beyond the
/// first 65,536 is two escapes, a surrogate pair, as AutoCAD and our
/// export write it (#393). Shared by the file's text, the records of
/// another front end (#428), and the DWG writer's Unicode strings.
pub(crate) fn unescaped(text: &str, decode: impl Fn(char) -> bool) -> std::borrow::Cow<'_, str> {
    if !text.contains("\\U+") {
        return std::borrow::Cow::Borrowed(text);
    }
    // The UTF-16 unit an escape at the start of `text` names.
    fn unit(text: &str) -> Option<u16> {
        text.strip_prefix("\\U+")
            .and_then(|rest| rest.get(..4))
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|d| u16::from_str_radix(d, 16).ok())
    }
    let mut out = String::with_capacity(text.len());
    let mut rest: &str = text;
    while let Some(at) = rest.find("\\U+") {
        out.push_str(&rest[..at]);
        let first = unit(&rest[at..]);
        let second = rest.get(at + 7..).and_then(unit);
        let (c, length) = match (first, second) {
            (Some(high @ 0xD800..=0xDBFF), Some(low @ 0xDC00..=0xDFFF)) => (
                char::decode_utf16([high, low]).next().and_then(Result::ok),
                14,
            ),
            (unit, _) => (unit.and_then(|u| char::from_u32(u32::from(u))), 7),
        };
        match c.filter(|c| decode(*c)) {
            Some(c) => {
                out.push(c);
                rest = &rest[at + length..];
            }
            None => {
                out.push_str("\\U+");
                rest = &rest[at + 3..];
            }
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// Bytes in Windows-1252 — the code page of a file before 2007, and of a
/// DWG's strings before R2007 (#399) — as the characters they are: the
/// inverse of [`code_page`](crate::code_page) for every byte.
pub fn from_code_page(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| windows_1252(b)).collect()
}

/// A Windows-1252 byte as its character: ASCII and Latin-1 as they are,
/// and the twenty-seven printable characters of 0x80 to 0x9F where that
/// code page puts them (the five it leaves undefined as Latin-1's).
pub(crate) fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// One DXF group: a code and its value, with the line the code was on.
#[derive(Clone, Copy, Debug)]
struct Group<'a> {
    code: i32,
    /// The value with the spaces around it removed: what a number, a name,
    /// or a flag is read from, padded or not.
    value: &'a str,
    /// The value as written, less the line ending: what words are read
    /// from, since the spaces at the ends of a text are its own (#177).
    raw: &'a str,
    line: usize,
}

impl Group<'_> {
    fn is(&self, code: i32, value: &str) -> bool {
        self.code == code && self.value == value
    }
}

/// Iterates over the groups of a file, two lines at a time.
struct Groups<'a> {
    lines: std::str::Lines<'a>,
    line: usize,
    max_value_bytes: usize,
}

impl<'a> Groups<'a> {
    fn new(text: &'a str, max_value_bytes: usize) -> Self {
        Self {
            lines: text.lines(),
            line: 0,
            max_value_bytes,
        }
    }

    /// The next group, or `None` at a clean end of input.
    fn next(&mut self) -> Result<Option<Group<'a>>, DxfError> {
        let Some(code_text) = self.lines.next() else {
            return Ok(None);
        };
        self.line += 1;
        let line = self.line;
        let code = code_text
            .trim()
            .parse::<i32>()
            .map_err(|_| DxfError::InvalidGroupCode { line })?;
        let value = self.lines.next().ok_or(DxfError::UnexpectedEnd { line })?;
        self.line += 1;
        if value.len() > self.max_value_bytes {
            return Err(DxfError::ValueTooLong {
                line: self.line,
                limit: self.max_value_bytes,
            });
        }
        Ok(Some(Group {
            code,
            value: trimmed(value),
            raw: value.strip_suffix('\r').unwrap_or(value),
            line,
        }))
    }

    /// The next group; the file must not end here.
    fn expect(&mut self) -> Result<Group<'a>, DxfError> {
        self.next()?.ok_or(DxfError::UnexpectedEnd {
            line: self.line + 1,
        })
    }
}

/// A linetype as an entity, a layer, or the header names it, before the
/// table is known.
#[derive(Clone, Debug, PartialEq)]
enum LinetypeRef {
    ByLayer,
    ByBlock,
    Named(String),
}

impl LinetypeRef {
    fn from_dxf(name: &str) -> Self {
        if name.eq_ignore_ascii_case(LINETYPE_BY_LAYER) {
            Self::ByLayer
        } else if name.eq_ignore_ascii_case(LINETYPE_BY_BLOCK) {
            Self::ByBlock
        } else {
            Self::Named(name.to_owned())
        }
    }
}

/// An entity's properties as the file states them: resolved against the
/// tables once the whole file is read.
#[derive(Clone, Debug)]
struct Pending {
    layer: String,
    color: Color,
    linetype: LinetypeRef,
    lineweight: Lineweight,
    /// A text's style, by name.
    style: Option<String>,
    /// A dimension's style, by name.
    dim_style: Option<String>,
    /// A reference's block, by name.
    block: Option<String>,
    /// A multileader's style, by the handle of its MLEADERSTYLE (#240).
    mleader_style: Option<String>,
    /// The sizes a multileader is drawn at, its style's or its own (#640).
    mleader_sizes: crate::mleader::Sizes,
    /// It carried something the drawing cannot hold.
    dropped: bool,
    /// Group 67: the entity is in paper space (#191).
    paper: bool,
    /// Group 69: a viewport's number, 1 for the paper's own (#631).
    viewport_number: Option<i64>,
    /// Group 90: a viewport's status, bit by bit.
    viewport_flags: Option<i64>,
    /// Group 5: the record's own handle, by which a leader names its
    /// note (#205).
    handle: Option<String>,
    /// Group 340 of a LEADER: the handle of its MTEXT note.
    annotation: Option<String>,
    /// Group 340 of an IMAGE: the handle of its IMAGEDEF (ADR-0042).
    image_def: Option<String>,
    /// What a viewport carries that it does not hold (#642), reported once
    /// the viewport is kept in its layout.
    losses: Vec<&'static str>,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            layer: Layer::ZERO.to_owned(),
            color: Color::ByLayer,
            linetype: LinetypeRef::ByLayer,
            lineweight: Lineweight::ByLayer,
            style: None,
            dim_style: None,
            block: None,
            mleader_style: None,
            mleader_sizes: crate::mleader::Sizes::default(),
            dropped: false,
            paper: false,
            viewport_number: None,
            viewport_flags: None,
            handle: None,
            annotation: None,
            image_def: None,
            losses: Vec::new(),
        }
    }
}

/// The header variables the drawing has settings for.
#[derive(Debug, Default)]
struct Header {
    /// `$ACADMAINTVER` is there, which every program that writes layouts
    /// writes but ours: a viewport numbered 1 is the paper's own (#631).
    of_another_program: bool,
    current_layer: Option<String>,
    current_dim_style: Option<String>,
    /// `$TEXTSTYLE`: the style new texts take, by name (#221).
    current_text_style: Option<String>,
    current_color: Option<Color>,
    current_linetype: Option<LinetypeRef>,
    current_lineweight: Option<Lineweight>,
    ltscale: Option<f64>,
    /// The point style (#198): `$PDMODE` and `$PDSIZE`.
    point_mode: Option<i64>,
    point_size: Option<f64>,
    /// `$CMLEADERSTYLE`: the style new multileaders take, by the handle of
    /// its MLEADERSTYLE (#240).
    current_mleader_style: Option<String>,
}

/// The tables as they are built up: the file's rows, then the rows made
/// for names the file used but never defined.
///
/// A row named like the permanent one — `0`, `Continuous`, `Standard` —
/// restyles it and takes no ID; every other row's ID is its place among
/// the rest, from 1, which is what `Drawing::from_tables` will give it.
/// Each table is indexed by lower-case name, so a file with many rows is
/// read in time proportional to its size.
#[derive(Debug, Default)]
struct Tables {
    /// Each layer with the name of its linetype, resolved at the end.
    layers: Vec<(Layer, LinetypeRef)>,
    linetypes: Vec<LinetypeDef>,
    text_styles: Vec<TextStyle>,
    dim_styles: Vec<DimStyle>,
    /// The file's block definitions, in order; their IDs follow from 1.
    blocks: Vec<BlockBuilder>,
    /// Lower-case name → the ID the row will have, or none for a row that
    /// restyles the permanent one.
    layer_ids: HashMap<String, Option<LayerId>>,
    linetype_ids: HashMap<String, Option<LinetypeId>>,
    text_style_ids: HashMap<String, Option<TextStyleId>>,
    dim_style_ids: HashMap<String, Option<DimStyleId>>,
    block_ids: HashMap<String, BlockId>,
    /// The external references, by the same keys.
    external: HashSet<String>,
    created_layers: usize,
    created_linetypes: usize,
    created_text_styles: usize,
    created_dim_styles: usize,
    /// Rows a table may have.
    max_rows: usize,
}

/// A block definition as it is read: its entities with their properties
/// as names, like the drawing's own.
#[derive(Debug)]
struct BlockBuilder {
    name: String,
    base: Point2,
    entities: Vec<(Entity, Pending)>,
}

/// A layout's entities as read, before their names are resolved.
type PaperEntities = Vec<(Entity, Pending)>;

/// The code under which a LAYOUT record of another reader's gives the
/// viewport the file names as the paper's own, by its handle: a DWG of
/// release 2000 names it, a DXF gives it the number 1 (69), and has no code
/// here (#631). No file has a negative code, and this one never reaches a
/// drawing.
pub const OWN_VIEWPORT: i32 = -331;

/// The header variable every program that writes layouts gives but this one.
const ANOTHER_PROGRAMS: &str = "$ACADMAINTVER";

/// The same for the first viewport on a paper, where the file does not name
/// the paper's own but the program that wrote it puts it first. It is the
/// paper's own when it looks it.
pub const FIRST_VIEWPORT: i32 = -332;

/// A paper-space block (#191): the entities of a layout, read like the
/// drawing's own, and the records the drawing has no entity for, kept as
/// the file held them (ADR-0025, narrowed).
#[derive(Debug, Default)]
struct PaperBlock {
    name: String,
    entities: Vec<(Entity, Pending)>,
    kept: Vec<RawEntity>,
}

/// The block definition the reader is inside, in the BLOCKS section.
#[derive(Debug)]
enum OpenBlock {
    /// A definition the drawing will hold.
    User(BlockBuilder),
    /// A paper-space block: a layout's entities (#191).
    Paper(PaperBlock),
    /// Model space, paper space, an anonymous block, one with a name no
    /// block can have, or a second definition of a name: its entities are
    /// not user content and are skipped.
    Skipped,
}

/// Where the reference read last is: at the end of the list that took it.
#[derive(Clone, Copy, Debug)]
enum OpenReference {
    /// The model's list, or that of the block being read.
    Here,
    /// The active layout's: an INSERT in the ENTITIES section flagged as
    /// paper (67).
    ActivePaper,
}

/// The table is full: one more row is one too many.
struct TableFull;

impl Tables {
    fn new(max_rows: usize) -> Self {
        Self {
            max_rows,
            ..Self::default()
        }
    }

    fn key(name: &str) -> String {
        name.to_lowercase()
    }

    fn has_block(&self, name: &str) -> bool {
        self.block_ids.contains_key(&Self::key(name))
    }

    /// Whether the block of that name is another drawing's (#644).
    fn is_external(&self, name: &str) -> bool {
        self.external.contains(&Self::key(name))
    }

    /// The ID the block of that name will have, if the file defined it.
    fn block(&self, name: &str) -> Option<BlockId> {
        self.block_ids.get(&Self::key(name)).copied()
    }

    /// Keeps a definition the file made; its ID is its place, from 1.
    fn add_block(&mut self, block: BlockBuilder) -> Result<(), TableFull> {
        if self.blocks.len() >= self.max_rows {
            return Err(TableFull);
        }
        let id = BlockId::from_raw(self.blocks.len() as u32 + 1);
        self.block_ids.insert(Self::key(&block.name), id);
        self.blocks.push(block);
        Ok(())
    }

    fn has_text_style(&self, name: &str) -> bool {
        self.text_style_ids.contains_key(&Self::key(name))
    }

    /// Keeps a text style the file defined.
    fn add_text_style(&mut self, style: TextStyle) -> Result<(), TableFull> {
        if self.text_styles.len() >= self.max_rows {
            return Err(TableFull);
        }
        let id = (!same_name(&style.name, TextStyle::STANDARD)).then(|| {
            let with_ids = self
                .text_style_ids
                .values()
                .filter(|id| id.is_some())
                .count();
            TextStyleId::from_raw(with_ids as u32 + 1)
        });
        self.text_style_ids.insert(Self::key(&style.name), id);
        self.text_styles.push(style);
        Ok(())
    }

    /// The ID the text style of that name will have, making it if the file
    /// did not define it. `None` for a name no style can have — or for one
    /// there is no room left to make.
    fn text_style(&mut self, name: &str) -> Option<TextStyleId> {
        if same_name(name, TextStyle::STANDARD) {
            return Some(TextStyleId::FIRST);
        }
        if !self.has_text_style(name) {
            check_name(name).ok()?;
            self.add_text_style(TextStyle::named(name)).ok()?;
            self.created_text_styles += 1;
        }
        self.text_style_ids.get(&Self::key(name)).copied().flatten()
    }

    fn has_dim_style(&self, name: &str) -> bool {
        self.dim_style_ids.contains_key(&Self::key(name))
    }

    /// The ID the dimension style of that name will have, making it with
    /// the defaults if the file did not define it. `None` for a name no
    /// style can have, or one there is no room left to make.
    fn dim_style(&mut self, name: &str) -> Option<DimStyleId> {
        if same_name(name, DimStyle::STANDARD) {
            return Some(DimStyleId::FIRST);
        }
        if !self.has_dim_style(name) {
            check_name(name).ok()?;
            self.add_dim_style(DimStyle::named(name)).ok()?;
            self.created_dim_styles += 1;
        }
        self.dim_style_ids.get(&Self::key(name)).copied().flatten()
    }

    /// Keeps a dimension style the file defined.
    fn add_dim_style(&mut self, style: DimStyle) -> Result<(), TableFull> {
        if self.dim_styles.len() >= self.max_rows {
            return Err(TableFull);
        }
        let id = (!same_name(&style.name, DimStyle::STANDARD)).then(|| {
            let with_ids = self
                .dim_style_ids
                .values()
                .filter(|id| id.is_some())
                .count();
            DimStyleId::from_raw(with_ids as u32 + 1)
        });
        self.dim_style_ids.insert(Self::key(&style.name), id);
        self.dim_styles.push(style);
        Ok(())
    }

    fn has_layer(&self, name: &str) -> bool {
        self.layer_ids.contains_key(&Self::key(name))
    }

    /// Keeps a layer the file defined, with the name of its linetype.
    fn add_layer(&mut self, layer: Layer, linetype: LinetypeRef) -> Result<(), TableFull> {
        if self.layers.len() >= self.max_rows {
            return Err(TableFull);
        }
        let id = (!same_name(&layer.name, Layer::ZERO)).then(|| {
            let with_ids = self.layer_ids.values().filter(|id| id.is_some()).count();
            LayerId::from_raw(with_ids as u32 + 1)
        });
        self.layer_ids.insert(Self::key(&layer.name), id);
        self.layers.push((layer, linetype));
        Ok(())
    }

    /// The ID the layer of that name will have, making the layer with a
    /// new layer's settings if the file did not define it. `None` for a
    /// name no layer can have — or for one there is no room left to make.
    fn layer(&mut self, name: &str) -> Option<LayerId> {
        if same_name(name, Layer::ZERO) {
            return Some(LayerId::FIRST);
        }
        if !self.has_layer(name) {
            check_name(name).ok()?;
            self.add_layer(
                Layer::named(name),
                LinetypeRef::Named(LinetypeDef::CONTINUOUS.to_owned()),
            )
            .ok()?;
            self.created_layers += 1;
        }
        self.layer_ids.get(&Self::key(name)).copied().flatten()
    }

    fn has_linetype(&self, name: &str) -> bool {
        self.linetype_ids.contains_key(&Self::key(name))
    }

    /// Keeps a linetype the file defined.
    fn add_linetype(&mut self, def: LinetypeDef) -> Result<(), TableFull> {
        if self.linetypes.len() >= self.max_rows {
            return Err(TableFull);
        }
        let id = (!same_name(&def.name, LinetypeDef::CONTINUOUS)).then(|| {
            let with_ids = self.linetype_ids.values().filter(|id| id.is_some()).count();
            LinetypeId::from_raw(with_ids as u32 + 1)
        });
        self.linetype_ids.insert(Self::key(&def.name), id);
        self.linetypes.push(def);
        Ok(())
    }

    /// The linetype a reference means, making a continuous linetype of the
    /// name if the file did not define it. `None` for a name no linetype
    /// can have — or for one there is no room left to make.
    fn linetype(&mut self, reference: &LinetypeRef) -> Option<Linetype> {
        let name = match reference {
            LinetypeRef::ByLayer => return Some(Linetype::ByLayer),
            LinetypeRef::ByBlock => return Some(Linetype::ByBlock),
            LinetypeRef::Named(name) => name,
        };
        if same_name(name, LinetypeDef::CONTINUOUS) {
            return Some(Linetype::CONTINUOUS);
        }
        if !self.has_linetype(name) {
            check_name(name).ok()?;
            self.add_linetype(LinetypeDef {
                name: name.clone(),
                description: String::new(),
                pattern: Vec::new(),
            })
            .ok()?;
            self.created_linetypes += 1;
        }
        self.linetype_ids
            .get(&Self::key(name))
            .copied()
            .flatten()
            .map(Linetype::Named)
    }
}

struct Reader<'a> {
    groups: Groups<'a>,
    limits: &'a ImportLimits,
    entities: Vec<(Entity, Pending)>,
    tables: Tables,
    header: Header,
    report: ImportReport,
    /// An R12-style POLYLINE whose VERTEX records are still being read.
    open_polyline: Option<PolylineBuilder>,
    /// The reference the ATTRIBs being read are of, until its SEQEND: none
    /// when its INSERT was not kept (#638).
    open_reference: Option<OpenReference>,
    /// The block definition being read, in the BLOCKS section.
    open_block: Option<OpenBlock>,
    /// Entities read so far, in the drawing and in its blocks together,
    /// against the limit.
    total: usize,
    /// Paper-space blocks: each layout's entities (#191). The one named
    /// `*Paper_Space` also takes what the ENTITIES section flags as paper
    /// (67), as R12 and some writers put the active layout there.
    paper_blocks: Vec<PaperBlock>,
    /// The handles of the viewports left out as their papers' own.
    papers_own: Vec<String>,
    /// LAYOUT objects as the file held them.
    layouts: Vec<Vec<RawGroup>>,
    /// Block record handles to their names, to pair a layout with its block.
    block_record_names: HashMap<String, String>,
    /// GROUP objects as the file held them (#214).
    group_records: Vec<Vec<RawGroup>>,
    /// What every DICTIONARY entry names, by the handle it points at: a
    /// group's name is its entry in `ACAD_GROUP` (#214).
    entry_names: HashMap<String, String>,
    /// SORTENTSTABLE objects as the file held them (#226).
    sort_tables: Vec<Vec<RawGroup>>,
    /// Whether wipeouts show their frames, when the file says
    /// (`WIPEOUTVARIABLES`, 70; #226).
    wipeout_frame: Option<bool>,
    /// IMAGEFRAME, from the raster variables (ADR-0042).
    image_frame: Option<bool>,
    /// XRECORD objects as the file held them: a layer state is one (#228).
    xrecords: Vec<Vec<RawGroup>>,
    /// The file's IMAGEDEF objects, in file order (ADR-0042).
    image_def_records: Vec<Vec<RawGroup>>,
    /// Each IMAGEDEF's handle to the definition it became.
    image_def_ids: HashMap<String, cad_document::ImageDefId>,
    /// Each definition's size in pixels, for the images that show it.
    image_def_sizes: HashMap<cad_document::ImageDefId, [u32; 2]>,
    /// LAYER and LTYPE rows' names by their handles, upper case, which a
    /// layer state names them by (#228).
    row_names: HashMap<String, String>,
    /// VIEW rows as the file held them (#235).
    views: Vec<Vec<RawGroup>>,
    /// MLEADERSTYLE objects as the file held them (#240).
    mleader_style_records: Vec<Vec<RawGroup>>,
    /// Each multileader style's handle, upper case, to the ID it takes.
    mleader_style_ids: HashMap<String, MLeaderStyleId>,
    /// The multileader styles by ID, `Standard` first; and each one's ID by
    /// its name, upper case.
    mleader_styles: Vec<MLeaderStyle>,
    mleader_style_names: HashMap<String, MLeaderStyleId>,
}

/// An angle in degrees brought into (−180, 180]: a slant of 345° is one of
/// −15°.
fn signed_degrees(degrees: f64) -> f64 {
    let turned = degrees.rem_euclid(360.0);
    if turned > 180.0 {
        turned - 360.0
    } else {
        turned
    }
}

/// Gives every leader its note (#205): the MTEXT the leader names by
/// handle, among the same entities, becomes the leader's words and is no
/// longer an entity of its own. A leader naming no MTEXT here keeps none.
/// Returns the list and how many notes were taken, which the report
/// counted as texts.
fn attach_leader_notes(mut list: Vec<(Entity, Pending)>) -> (Vec<(Entity, Pending)>, usize) {
    let notes: HashMap<String, usize> = list
        .iter()
        .enumerate()
        .filter_map(|(index, (entity, pending))| match entity {
            Entity::MText(_) => pending.handle.clone().map(|handle| (handle, index)),
            _ => None,
        })
        .collect();
    let mut taken = vec![false; list.len()];
    for index in 0..list.len() {
        let Some(note) = list[index]
            .1
            .annotation
            .as_ref()
            .and_then(|handle| notes.get(handle))
            .copied()
        else {
            continue;
        };
        if note == index || taken[note] {
            continue;
        }
        let words = match &list[note].0 {
            Entity::MText(text) => text.content.clone(),
            _ => continue,
        };
        if let Entity::Leader(leader) = &mut list[index].0 {
            *leader = leader.clone().saying(Some(words));
            taken[note] = true;
        }
    }
    let notes_taken = taken.iter().filter(|taken| **taken).count();
    (
        list.into_iter()
            .zip(taken)
            .filter_map(|(item, taken)| (!taken).then_some(item))
            .collect(),
        notes_taken,
    )
}

/// The start and end widths a vertex gives (40, 41) of the segment that
/// starts there.
type Widths = [Option<f64>; 2];

/// The one width of a polyline whose segments start and end as wide as
/// `widths` says (#204), and whether something was dropped to get it: a
/// width that varies along the polyline is not held, and neither is a
/// negative one. A vertex that gives no width has the polyline's `own`
/// (#636).
fn polyline_width(own: [f64; 2], widths: &[Widths]) -> (f64, bool) {
    let mut all = widths.iter().flat_map(|[start, end]| {
        let [own_start, own_end] = own;
        [start.unwrap_or(own_start), end.unwrap_or(own_end)]
    });
    let first = all.next().unwrap_or(0.0);
    #[allow(clippy::float_cmp)] // The very same number, not one near it.
    let varies = all.any(|width| width != first);
    if varies || !first.is_finite() || first < 0.0 {
        return (0.0, true);
    }
    (first, false)
}

/// Which way an object's coordinate system faces (#391), from its normal
/// (210, 220, 230). AutoCAD writes a mirrored arc, circle, text, polyline,
/// or reference with its normal pointing down, its X axis then running the
/// other way: the object is the reflection, across the Y axis, of what its
/// coordinates say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Facing {
    /// Up, (0, 0, 1), or not given: the coordinates are the world's.
    #[default]
    Up,
    /// Down, (0, 0, -1): the world's X is the negative of the object's.
    Down,
    /// Out of the plane: no reflection or turn in the plane makes it.
    Tilted,
}

/// Collects a polyline that may span several records.
#[derive(Debug, Default)]
struct PolylineBuilder {
    vertices: Vec<Point2>,
    /// One per vertex: the bulge of the segment that starts there.
    bulges: Vec<f64>,
    closed: bool,
    /// The widths the file gave (#204): the polyline's own — a constant
    /// width (43), or the start and end (40, 41) a POLYLINE has for its
    /// vertices, zero where it says none — and one pair per vertex. One
    /// width when they all agree; anything else is dropped and counted.
    own_widths: [f64; 2],
    /// The constant width (43) an LWPOLYLINE gave, which the widths of its
    /// vertices override: counted as dropped when it is not the width read.
    constant_width: Option<f64>,
    widths: Vec<Widths>,
    /// Not a 2D polyline at all (mesh, 3D polyline): already reported; its
    /// vertices are swallowed.
    unsupported: bool,
    /// Which way the polyline's coordinate system faces (#391).
    facing: Facing,
    properties: Pending,
}

impl<'a> Reader<'a> {
    fn new(groups: Groups<'a>, limits: &'a ImportLimits) -> Self {
        Self {
            groups,
            limits,
            entities: Vec::new(),
            tables: Tables::new(limits.max_table_rows),
            header: Header::default(),
            report: ImportReport::default(),
            open_polyline: None,
            open_reference: None,
            open_block: None,
            total: 0,
            paper_blocks: Vec::new(),
            papers_own: Vec::new(),
            layouts: Vec::new(),
            block_record_names: HashMap::new(),
            group_records: Vec::new(),
            entry_names: HashMap::new(),
            sort_tables: Vec::new(),
            wipeout_frame: None,
            image_frame: None,
            xrecords: Vec::new(),
            image_def_records: Vec::new(),
            image_def_ids: HashMap::new(),
            image_def_sizes: HashMap::new(),
            row_names: HashMap::new(),
            views: Vec::new(),
            mleader_style_records: Vec::new(),
            mleader_style_ids: HashMap::new(),
            mleader_styles: Vec::new(),
            mleader_style_names: HashMap::new(),
        }
    }

    fn read_file(&mut self) -> Result<(), DxfError> {
        loop {
            let group = self.groups.expect()?;
            if group.is(0, "EOF") {
                return Ok(());
            }
            if group.is(0, "SECTION") {
                let name = self.groups.expect()?;
                match name.value {
                    "HEADER" if name.code == 2 => self.read_header()?,
                    "TABLES" if name.code == 2 => self.read_records(RecordContext::Tables)?,
                    "ENTITIES" if name.code == 2 => self.read_records(RecordContext::Entities)?,
                    "BLOCKS" if name.code == 2 => self.read_records(RecordContext::Blocks)?,
                    "OBJECTS" if name.code == 2 => self.read_records(RecordContext::Objects)?,
                    _ => self.skip_section()?,
                }
            }
            // Anything else between sections (comments, stray groups) is ignored.
        }
    }

    /// Reads the header variables the drawing has settings for: its unit,
    /// `$INSUNITS`; the current layer, colour, linetype, and lineweight;
    /// and `$LTSCALE`. Every other variable is skipped.
    fn read_header(&mut self) -> Result<(), DxfError> {
        let mut variable = String::new();
        loop {
            let group = self.groups.expect()?;
            if group.is(0, "ENDSEC") {
                return Ok(());
            }
            if group.code == 9 {
                variable = group.value.to_owned();
                continue;
            }
            if self.header_variable(&variable, group) {
                variable.clear();
            }
        }
    }

    /// One group of a header variable: true when it was one the drawing
    /// has a setting for, and the variable is complete.
    fn header_variable(&mut self, variable: &str, group: Group<'_>) -> bool {
        {
            let number = group.value.trim().parse::<i64>().ok();
            match (variable, group.code) {
                // Not a whole number: no unit is declared, as if absent.
                ("$INSUNITS", 70) => {
                    if let Some(code) = number {
                        self.declare_unit(code);
                    }
                }
                (ANOTHER_PROGRAMS, _) => self.header.of_another_program = true,
                ("$CLAYER", 8) => self.header.current_layer = Some(group.value.to_owned()),
                ("$DIMSTYLE", 2) => self.header.current_dim_style = Some(group.value.to_owned()),
                ("$TEXTSTYLE", 7) => {
                    self.header.current_text_style = Some(group.value.to_owned());
                }
                ("$CECOLOR", 62) => self.header.current_color = number.and_then(color_from_dxf),
                ("$CELTYPE", 6) => {
                    self.header.current_linetype = Some(LinetypeRef::from_dxf(group.value));
                }
                ("$CELWEIGHT", 370) => {
                    self.header.current_lineweight = number.and_then(lineweight_from_dxf);
                }
                ("$LTSCALE", 40) => self.header.ltscale = group.value.parse::<f64>().ok(),
                ("$PDMODE", 70) => self.header.point_mode = number,
                ("$PDSIZE", 40) => self.header.point_size = group.value.parse::<f64>().ok(),
                ("$CMLEADERSTYLE", 340) => {
                    self.header.current_mleader_style = Some(group.value.to_uppercase());
                }
                _ => return false,
            }
        }
        true
    }

    /// Takes the file's `$INSUNITS` code: a unit the drawing can be in, no
    /// unit, or one it cannot be in — reported, and the drawing unitless.
    /// The point style the header gave (#198): a mode the drawing can
    /// draw, or the default; a size in drawing units, or the default when
    /// the file's is relative to the screen (zero or negative), which the
    /// drawing does not hold and the report says so.
    fn point_style(&mut self) -> PointStyle {
        let default = PointStyle::default();
        let mode = self
            .header
            .point_mode
            .and_then(|mode| u8::try_from(mode).ok())
            .filter(|mode| PointStyle::new(*mode, 1.0).check().is_ok())
            .unwrap_or(default.mode);
        let size = match self.header.point_size {
            Some(size) if size.is_finite() && size > 0.0 => size,
            Some(size) if size.is_finite() => {
                self.report.point_size_relative = true;
                default.size
            }
            _ => default.size,
        };
        PointStyle::new(mode, size)
    }

    fn declare_unit(&mut self, code: i64) {
        let unit = LengthUnit::ALL
            .into_iter()
            .find(|unit| insunits_code(*unit) == code);
        self.report.unit = unit;
        self.report.unsupported_unit = (unit.is_none() && code != 0).then_some(code);
    }

    fn skip_section(&mut self) -> Result<(), DxfError> {
        while !self.groups.expect()?.is(0, "ENDSEC") {}
        Ok(())
    }

    /// Reads the `0`-delimited records of a section up to its `ENDSEC`.
    fn read_records(&mut self, context: RecordContext) -> Result<(), DxfError> {
        // The file's groups, taken so that a record can pull from them
        // while the reader is borrowed.
        let mut source = std::mem::replace(&mut self.groups, Groups::new("", 0));
        let result = (|| {
            let mut record = source.expect()?;
            loop {
                if record.code != 0 {
                    // Groups before the first record of the section: ignore.
                    record = source.expect()?;
                    continue;
                }
                if record.value == "ENDSEC" {
                    return Ok(());
                }
                let mut next = None;
                self.take_record(context, record, || {
                    let group = source.expect()?;
                    if group.code == 0 {
                        next = Some(group);
                        return Ok(None);
                    }
                    Ok(Some(group))
                })?;
                record = next.ok_or(DxfError::UnexpectedEnd {
                    line: source.line + 1,
                })?;
            }
        })();
        self.groups = source;
        result
    }

    /// One record: its groups, pulled from `next` until it gives none,
    /// absorbed and finished.
    fn take_record<'g>(
        &mut self,
        context: RecordContext,
        record: Group<'g>,
        mut next: impl FnMut() -> Result<Option<Group<'g>>, DxfError>,
    ) -> Result<(), DxfError> {
        {
            let mut body = RecordBody::default();
            // Records read by walking their groups, and everything a
            // layout keeps (#184, #191): a paper-space block's records the
            // drawing has no entity for, LAYOUT objects, and BLOCK_RECORD
            // rows, whose handles name the layouts' blocks.
            let keep_raw = matches!(
                record.value,
                "HATCH"
                    | "SPLINE"
                    | "WIPEOUT"
                    | "IMAGE"
                    | "LAYOUT"
                    | "BLOCK_RECORD"
                    | "VIEW"
                    | "MULTILEADER"
            ) || matches!(self.open_block, Some(OpenBlock::Paper(_)))
                || (matches!(context, RecordContext::Objects)
                    && matches!(
                        record.value,
                        "DICTIONARY"
                            | "GROUP"
                            | "SORTENTSTABLE"
                            | "WIPEOUTVARIABLES"
                            | "IMAGEDEF"
                            | "RASTERVARIABLES"
                            | "XRECORD"
                            | "MLEADERSTYLE"
                    ));
            if keep_raw {
                body.raw = Some(Vec::new());
            }
            let mut groups = 0;
            // A MULTILEADER's own groups (#240) carry normals and Z
            // coordinates of their own, which are not the entity's
            // elevation: they are read from the raw groups alone.
            let mut own = false;
            // An embedded object (101), which release 2018 puts after an
            // MTEXT's, an ATTRIB's, or an ATTDEF's own groups, has the
            // same codes with meanings of its own (#625).
            let mut embedded = false;
            // After an attribute's own marker, 71 says whether it has more
            // lines than one and 72 is unknown: neither is the text's
            // mirroring or justification, which come before it.
            let mut attribute = false;
            let attributes = matches!(record.value, "ATTDEF" | "ATTRIB");
            while let Some(group) = next()? {
                groups += 1;
                if groups > self.limits.max_record_groups {
                    return Err(DxfError::RecordTooLarge {
                        line: group.line,
                        limit: self.limits.max_record_groups,
                    });
                }
                if let Some(raw) = &mut body.raw {
                    // A multileader's words (304) keep the spaces at their
                    // ends, as a text's do (#177).
                    let value = if own && group.code == 304 {
                        group.raw
                    } else {
                        group.value
                    };
                    raw.push((group.code, value.to_owned()));
                }
                own |= record.value == "MULTILEADER" && group.is(100, "AcDbMLeader");
                embedded |= group.code == EMBEDDED_OBJECT;
                attribute |= group.is(100, "AcDbAttributeDefinition");
                let of_the_attribute = attribute && matches!(group.code, 71 | 72);
                // Extended data, which says what a dimension overrides of
                // its style: read by `crate::dim_fill`.
                if group.code >= 1000 && matches!(record.value, "DIMENSION" | "DIMSTYLE") {
                    body.extended.push((group.code, group.value.to_owned()));
                }
                if embedded {
                    let value = match group.code {
                        1 | 3 => group.raw,
                        _ => group.value,
                    };
                    body.embedded.push((group.code, value.to_owned()));
                } else if record.value == "MTEXT" && group.code == 90 {
                    body.background = group.value.parse().unwrap_or(0);
                } else if attributes && matches!(group.code, 73 | 74) {
                    // Its vertical justification is 74, for 73, which is a
                    // TEXT's, is the length of its field (#635).
                    if group.code == 74 {
                        body.valign = group.value.parse().ok();
                    }
                } else if !own && !of_the_attribute {
                    body.absorb(group)?;
                }
            }
            self.finish_record(context, record, &body)?;
        }
        Ok(())
    }

    fn finish_record(
        &mut self,
        context: RecordContext,
        record: Group<'_>,
        body: &RecordBody,
    ) -> Result<(), DxfError> {
        // In the BLOCKS section, a user definition's entities and a
        // paper-space block's count (#191); a skipped block's do not.
        if matches!(context, RecordContext::Blocks) {
            match record.value {
                "BLOCK" => {
                    self.open_block(body);
                    return Ok(());
                }
                "ENDBLK" => return self.close_block(),
                _ if !matches!(
                    self.open_block,
                    Some(OpenBlock::User(_) | OpenBlock::Paper(_))
                ) =>
                {
                    return Ok(());
                }
                _ => {}
            }
        }
        if matches!(context, RecordContext::Objects) {
            match (record.value, &body.raw) {
                ("LAYOUT", Some(raw)) => self.layouts.push(raw.clone()),
                ("GROUP", Some(raw)) => self.group_records.push(raw.clone()),
                ("SORTENTSTABLE", Some(raw)) => self.sort_tables.push(raw.clone()),
                ("XRECORD", Some(raw)) => self.xrecords.push(raw.clone()),
                (ASSOC_CONSTRAINTS, _) => self.report.count_unsupported(ASSOC_CONSTRAINTS),
                ("MLEADERSTYLE", Some(raw)) => self.mleader_style_records.push(raw.clone()),
                ("WIPEOUTVARIABLES", Some(raw)) => {
                    self.wipeout_frame = crate::spline::Groups(raw).int(70).map(|frame| frame != 0);
                }
                // IMAGEFRAME (ADR-0042): 0 hidden, 1 shown, 2 shown but
                // not plotted, which is shown here.
                ("RASTERVARIABLES", Some(raw)) => {
                    self.image_frame = crate::spline::Groups(raw).int(70).map(|frame| frame != 0);
                }
                ("IMAGEDEF", Some(raw)) => self.image_def_records.push(raw.clone()),
                // Each entry: its name (3), then the handle it names (350,
                // or 360 for one the dictionary owns).
                ("DICTIONARY", Some(raw)) => {
                    let mut name = None;
                    for (code, value) in raw {
                        match code {
                            3 => name = Some(value.clone()),
                            350 | 360 => {
                                if let Some(name) = name.take() {
                                    self.entry_names.insert(value.trim().to_uppercase(), name);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if matches!(context, RecordContext::Tables)
            && record.value == "VIEW"
            && let Some(raw) = &body.raw
        {
            self.views.push(raw.clone());
        }
        if matches!(context, RecordContext::Tables)
            && matches!(record.value, "LAYER" | "LTYPE")
            && let (Some(handle), Some(name)) = (&body.handle, &body.name)
        {
            self.row_names
                .insert(handle.trim().to_uppercase(), name.clone());
        }
        if matches!(context, RecordContext::Tables)
            && record.value == "BLOCK_RECORD"
            && let (Some(raw), Some(name)) = (&body.raw, &body.name)
            && let Some((_, handle)) = raw.iter().find(|(code, _)| *code == 5)
        {
            self.block_record_names
                .insert(handle.trim().to_uppercase(), name.clone());
        }
        let entities = matches!(context, RecordContext::Entities | RecordContext::Blocks);
        if record.value != "ATTRIB" {
            self.open_reference = None;
        }
        match (context, record.value) {
            (_, "LINE") if entities => {
                let line = body.line(record.line)?;
                self.import(Entity::Line(line), body)?;
            }
            (_, "POINT") if entities => {
                let point = body.point(record.line)?;
                self.import(Entity::Point(point), body)?;
            }
            (_, "CIRCLE") if entities => match body.circle(record.line)? {
                Some(circle) => {
                    let circle = self.in_world(Entity::Circle(circle), body.facing());
                    self.import(circle, body)?;
                }
                None => self.report.count_unsupported(INVALID),
            },
            (_, "ARC") if entities => match body.arc(record.line)? {
                Some(arc) => {
                    let arc = self.in_world(Entity::Arc(arc), body.facing());
                    self.import(arc, body)?;
                }
                None => self.report.count_unsupported(INVALID),
            },
            (_, "ELLIPSE") if entities => match body.ellipse(record.line)? {
                Some(ellipse) => {
                    let ellipse = self.ellipse_in_world(ellipse, body.facing());
                    self.import(Entity::Ellipse(ellipse), body)?;
                }
                None => self.report.count_unsupported(INVALID),
            },
            (_, "TEXT") if entities => {
                let Some((text, anchor, dropped)) = body.text(record.line)? else {
                    self.report.count_unsupported(INVALID);
                    return Ok(());
                };
                let mut pending = body.pending();
                pending.dropped |= dropped;
                let rotation = text.rotation;
                let text = self.text_in_world(Entity::Text(text), anchor, rotation, body);
                self.push(text, pending)?;
            }
            // An attribute definition (#183): a text with a tag (2), a
            // prompt (3), and flags (70); its words are the default.
            (_, "ATTDEF") if entities => {
                let Some((text, anchor, dropped)) = body.text(record.line)? else {
                    self.report.count_unsupported(INVALID);
                    return Ok(());
                };
                let rotation = text.rotation;
                let mut pending = body.pending();
                pending.dropped |= dropped;
                let mut definition = AttributeDefinitionEntity::new(
                    body.name.clone().unwrap_or_default(),
                    body.description.clone().unwrap_or_default(),
                    text,
                );
                definition.invisible = body.flags & 1 != 0;
                self.report_attribute_paragraph(body);
                let definition = self.text_in_world(
                    Entity::AttributeDefinition(definition),
                    anchor,
                    rotation,
                    body,
                );
                self.push(definition, pending)?;
            }
            // An attribute (#183): the value (1) its tag (2) has on the
            // INSERT just read, which it follows until SEQEND.
            (_, "ATTRIB") if entities => {
                let tag = body.name.clone().unwrap_or_default();
                let (value, _) = plain_line(body.text.as_deref().unwrap_or(""));
                self.attach_attribute(&tag, &value);
                self.report_attribute_paragraph(body);
            }
            (_, "MTEXT") if entities => {
                let Some((text, formatting)) = body.mtext(record.line)? else {
                    self.report.count_unsupported(INVALID);
                    return Ok(());
                };
                // Its insertion and any direction (11, 21) are the world's;
                // a rotation alone is turned in `mtext` (#391). Facing down,
                // AutoCAD draws it backwards.
                match body.facing() {
                    Facing::Up => {}
                    Facing::Down => self.report.count_unsupported(TEXT_BACKWARDS),
                    Facing::Tilted => self.report.count_unsupported(EXTRUSION_TILTED),
                }
                if formatting {
                    self.report.formatting_dropped += 1;
                }
                if body.embedded_columns() {
                    self.report.count_unsupported(MTEXT_COLUMNS);
                }
                // The factor (44), of the distance between lines.
                let spacing = body.dim_overshoot.unwrap_or(1.0);
                if spacing > 0.0 && (spacing - 1.0).abs() > 1e-9 {
                    self.report.count_unsupported(MTEXT_SPACING);
                }
                if body.background & 3 != 0 {
                    self.report.count_unsupported(MTEXT_BACKGROUND);
                }
                if body.background & 16 != 0 {
                    self.report.count_unsupported(MTEXT_FRAME);
                }
                self.push(Entity::MText(text), body.pending())?;
            }
            (_, "INSERT") if entities => self.insert(record, body)?,
            (_, "DIMENSION") if entities => self.dimension(body)?,
            // An XLINE or a RAY (#206): its base (10, 20) and its
            // direction (11, 21), made a unit vector; none is invalid.
            (_, kind @ ("XLINE" | "RAY")) if entities => {
                let name: &'static str = if kind == "XLINE" { "XLINE" } else { "RAY" };
                let need = |value, group| required(value, record.line, name, group);
                let base = Point2::new(need(body.x0, 10)?, need(body.y0, 20)?);
                let direction = Vec2::new(need(body.x1, 11)?, need(body.y1, 21)?);
                let entity = if name == "XLINE" {
                    XLineEntity::new(base, direction).map(Entity::XLine)
                } else {
                    RayEntity::new(base, direction).map(Entity::Ray)
                };
                match entity {
                    // A block is placed as geometry with bounds, which a
                    // construction line has not (#415).
                    Some(_) if matches!(self.open_block, Some(OpenBlock::User(_))) => {
                        self.report.count_unsupported(CONSTRUCTION_IN_BLOCK);
                    }
                    Some(entity) => self.import(entity, body)?,
                    None => self.report.count_unsupported(INVALID),
                }
            }
            // A LEADER (#205): its vertices (10, 20 repeated), its style
            // (3), and the handle of its MTEXT note (340), attached once
            // every record is read. A spline path (72) is read straight.
            (_, "LEADER") if entities => {
                let vertices = body.points(record.line, "LEADER")?;
                if vertices.len() < 2 {
                    self.report.count_unsupported(INVALID);
                } else {
                    let mut pending = body.pending();
                    pending.dim_style = body.description.clone();
                    self.push(Entity::Leader(LeaderEntity::new(vertices)), pending)?;
                }
            }
            (_, "MULTILEADER") if entities => self.mleader(body)?,
            (_, "HATCH") if entities => self.hatch(body)?,
            // An image (ADR-0042), its definition resolved once the
            // objects are read.
            (_, "IMAGE") if entities => match body.raw.as_deref().map(crate::image::read) {
                Some(Ok(read)) => {
                    for key in read.dropped {
                        self.report.count_unsupported(key);
                    }
                    let mut pending = body.pending();
                    pending.image_def = Some(read.def);
                    self.push(Entity::Image(read.image), pending)?;
                }
                Some(Err(key)) => self.report.count_unsupported(key),
                None => self.report.count_unsupported(INVALID),
            },
            (_, "WIPEOUT") if entities => match body.raw.as_deref().map(crate::wipeout::read) {
                Some(Ok(wipeout)) => self.import(Entity::Wipeout(wipeout), body)?,
                Some(Err(key)) => self.report.count_unsupported(key),
                None => self.report.count_unsupported(INVALID),
            },
            (_, "SPLINE") if entities => match body.raw.as_deref().and_then(crate::spline::read) {
                Some(spline) => self.import(Entity::Spline(spline), body)?,
                None => self.report.count_unsupported(INVALID),
            },
            (RecordContext::Tables, "STYLE") => self.table_text_style(body)?,
            (RecordContext::Tables, "DIMSTYLE") => self.table_dim_style(body)?,
            (_, "LWPOLYLINE") if entities => {
                let builder = PolylineBuilder {
                    vertices: body.points(record.line, "LWPOLYLINE")?,
                    closed: body.flags & POLYLINE_CLOSED != 0,
                    bulges: body.bulges.clone(),
                    unsupported: false,
                    properties: body.pending(),
                    own_widths: [body.constant_width.unwrap_or(0.0); 2],
                    constant_width: body.constant_width,
                    widths: body.widths.clone(),
                    facing: body.facing(),
                };
                self.finish_polyline(builder)?;
            }
            (_, "POLYLINE") if entities => {
                let unsupported = body.flags & POLYLINE_NOT_2D != 0;
                if unsupported {
                    self.report.count_unsupported("POLYLINE");
                } else if body.flags & POLYLINE_FITTED != 0 {
                    self.report.count_unsupported(FITTED_POLYLINE);
                }
                // A POLYLINE's own 40 and 41 are the default widths of
                // its vertices.
                self.open_polyline = Some(PolylineBuilder {
                    closed: body.flags & POLYLINE_CLOSED != 0,
                    unsupported,
                    facing: body.facing(),
                    properties: body.pending(),
                    own_widths: [body.radius, body.width].map(|width| width.unwrap_or(0.0)),
                    ..Default::default()
                });
            }
            (_, "VERTEX") if entities => {
                // A spline frame's control point is not on the curve
                // drawn; the vertices that are come with it (#395).
                let open = self
                    .open_polyline
                    .as_mut()
                    .filter(|polyline| !polyline.unsupported)
                    .filter(|_| body.flags & VERTEX_SPLINE_FRAME == 0);
                if let Some(polyline) = open {
                    polyline
                        .vertices
                        .extend(body.points(record.line, "VERTEX")?);
                    polyline.bulges.extend(&body.bulges);
                    polyline.widths.extend(&body.widths);
                }
            }
            (_, "SEQEND") if entities => {
                let finished = self
                    .open_polyline
                    .take()
                    .filter(|polyline| !polyline.unsupported);
                if let Some(polyline) = finished {
                    self.finish_polyline(polyline)?;
                }
            }
            // A VIEWPORT (#192) is an entity of a layout; one in model
            // space — a tiled viewport of an old file — the drawing has
            // no place for.
            (_, "VIEWPORT") if entities => {
                let on_paper = matches!(self.open_block, Some(OpenBlock::Paper(_))) || body.paper;
                match body.viewport(record.line)? {
                    Some(viewport) if on_paper => {
                        // Reported once it is kept: the paper's own one is
                        // left out of the layout and reports nothing (#642).
                        let pending = Pending {
                            losses: body.viewport_losses(),
                            ..body.pending()
                        };
                        self.push(Entity::Viewport(viewport), pending)?;
                    }
                    Some(_) => self.report.count_unsupported("VIEWPORT"),
                    None => self.report.count_unsupported(INVALID),
                }
            }
            // A record of a layout's paper the drawing has no entity for
            // is kept as it is, to be written back (#191).
            (_, kind) if entities && !SUBORDINATE_RECORDS.contains(&kind) => {
                match (&mut self.open_block, &body.raw) {
                    (Some(OpenBlock::Paper(paper)), Some(raw)) => paper.kept.push(RawEntity {
                        kind: kind.to_owned(),
                        groups: raw.clone(),
                    }),
                    _ => self.report.count_unsupported(&kind_name(kind)),
                }
            }
            (RecordContext::Tables, "LAYER") => self.table_layer(body)?,
            (RecordContext::Tables, "LTYPE") => self.table_linetype(body)?,
            _ => {}
        }
        Ok(())
    }

    /// A BLOCK record: the start of a definition. The model- and
    /// paper-space containers every complete file has, anonymous blocks,
    /// and names no block can have are skipped with their contents, as is
    /// a second definition of a name; the first counts. An external
    /// reference — flag 4 (70), or 8 when it is laid over — is another
    /// drawing's content by its path (1), which no file holds: it is
    /// reported by that path (#644), and the inserts of it go with it.
    fn open_block(&mut self, body: &RecordBody) {
        let name = body.name.as_deref().unwrap_or("");
        if is_paper_space(name) {
            self.open_block = Some(OpenBlock::Paper(PaperBlock {
                name: name.to_owned(),
                ..PaperBlock::default()
            }));
            return;
        }
        if body.name_is_reserved {
            self.open_block = Some(OpenBlock::Skipped);
            return;
        }
        let known = self.tables.has_block(name) || self.tables.is_external(name);
        let external = !known && body.flags & (4 | 8) != 0;
        if external {
            let path = body.text.as_deref().map(str::trim).unwrap_or_default();
            let path = if path.is_empty() { name } else { path };
            // Its end says which drawing it is; its folders give way.
            let cut = path.char_indices().rev().nth(MAX_PATH_SHOWN - 1);
            let path = match cut {
                Some((start, _)) if start > 0 => format!("…{}", &path[start..]),
                _ => path.to_owned(),
            };
            self.report
                .count_unsupported(&format!("(external reference to {path})"));
            self.tables.external.insert(Tables::key(name));
        }
        if check_name(name).is_err() {
            if !external {
                self.report.count_unsupported(BAD_BLOCK_NAME);
            }
            self.open_block = Some(OpenBlock::Skipped);
            return;
        }
        if known {
            self.open_block = Some(OpenBlock::Skipped);
            return;
        }
        let base = Point2::new(body.x0.unwrap_or(0.0), body.y0.unwrap_or(0.0));
        self.open_block = Some(OpenBlock::User(BlockBuilder {
            name: name.to_owned(),
            base,
            entities: Vec::new(),
        }));
    }

    /// An ENDBLK record: the definition is complete. A polyline left open
    /// inside it is finished with it. An external reference is kept only
    /// where the file has something of it.
    fn close_block(&mut self) -> Result<(), DxfError> {
        self.open_polyline = None;
        if let Some(OpenBlock::Paper(_)) = &self.open_block
            && let Some(OpenBlock::Paper(paper)) = self.open_block.take()
        {
            self.paper_blocks.push(paper);
            return Ok(());
        }
        if let Some(OpenBlock::User(block)) = self.open_block.take()
            && !(block.entities.is_empty() && self.tables.is_external(&block.name))
        {
            self.tables
                .add_block(block)
                .map_err(|TableFull| self.too_many_rows("BLOCK"))?;
        }
        Ok(())
    }

    /// An INSERT: a reference to a block by name, placed. DXF scales a
    /// reference along X and Y separately; the drawing holds one scale and
    /// a mirror. Equal magnitudes with one sign flipped are a mirror —
    /// across X directly, across Y as a mirror and a half turn — and
    /// unequal ones are imported at the X magnitude and reported. Arrays
    /// (column or row counts above one) are reported and the one reference
    /// imported. The ATTRIBs that follow it are its own (#183).
    fn insert(&mut self, record: Group<'_>, body: &RecordBody) -> Result<(), DxfError> {
        let Some(name) = body.name.clone() else {
            self.report.count_unsupported(INVALID);
            return Ok(());
        };
        let need = |value, group| required(value, record.line, "INSERT", group);
        let insertion = Point2::new(need(body.x0, 10)?, need(body.y0, 20)?);
        let (sx, sy) = (body.width.unwrap_or(1.0), body.scale_y.unwrap_or(1.0));
        if sx == 0.0 || sy == 0.0 {
            self.report.count_unsupported(INVALID);
            return Ok(());
        }
        // Exactly equal magnitudes are one scale; anything else is two.
        #[allow(clippy::float_cmp)]
        if sx.abs() != sy.abs() {
            self.report.count_unsupported(INSERT_NON_UNIFORM);
        }
        if body.flags > 1 || body.attachment.unwrap_or(1) > 1 {
            self.report.count_unsupported(INSERT_ARRAY);
        }
        let mut rotation = body.start_degrees.unwrap_or(0.0).to_radians();
        if sx < 0.0 {
            rotation += std::f64::consts::PI;
        }
        let reference = BlockReferenceEntity {
            block: BlockId::FIRST,
            insertion,
            scale: sx.abs(),
            rotation,
            mirrored: (sx < 0.0) != (sy < 0.0),
            attributes: Vec::new(),
        };
        let mut pending = body.pending();
        pending.block = Some(name);
        let on_active_paper = pending.paper && self.open_block.is_none();
        let reference = self.in_world(Entity::BlockRef(reference), body.facing());
        self.push(reference, pending)?;
        self.open_reference = Some(if on_active_paper {
            OpenReference::ActivePaper
        } else {
            OpenReference::Here
        });
        Ok(())
    }

    /// A row of the LAYER table. Its name must be one a layer can have; the
    /// first row of a name counts. A negative colour is a layer that is
    /// off; the frozen flag, one that is frozen (#213); a 290 of 0, one
    /// that is not plotted (#641).
    fn table_layer(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(name) = body.name.as_deref().filter(|name| check_name(name).is_ok()) else {
            self.report.count_unsupported(BAD_LAYER_NAME);
            return Ok(());
        };
        if self.tables.has_layer(name) {
            return Ok(());
        }
        let mut layer = Layer::named(name);
        if let Some(code) = body.color {
            layer.on = code >= 0;
        }
        let (color, true_colour_dropped) = body.colour();
        if let Some(Color::Index(index)) = color {
            layer.color = Color::Index(index);
        }
        if true_colour_dropped {
            self.report.count_unsupported(LAYER_TRUE_COLOUR);
        }
        layer.frozen = body.flags & LAYER_FROZEN != 0;
        layer.locked = body.flags & LAYER_LOCKED != 0;
        layer.plotted = body.plotted != Some(0);
        if let Some(Lineweight::Hundredths(hundredths)) =
            body.lineweight.and_then(lineweight_from_dxf)
        {
            layer.lineweight = Lineweight::Hundredths(hundredths);
        }
        let linetype = body.linetype.as_deref().map_or(
            LinetypeRef::Named(LinetypeDef::CONTINUOUS.to_owned()),
            |name| {
                match LinetypeRef::from_dxf(name) {
                    // A layer's linetype is what ByLayer means.
                    LinetypeRef::ByLayer | LinetypeRef::ByBlock => {
                        LinetypeRef::Named(LinetypeDef::CONTINUOUS.to_owned())
                    }
                    named => named,
                }
            },
        );
        self.tables
            .add_layer(layer, linetype)
            .map_err(|TableFull| self.too_many_rows("LAYER"))
    }

    fn too_many_rows(&self, table: &'static str) -> DxfError {
        DxfError::TooManyRows {
            table,
            limit: self.limits.max_table_rows,
        }
    }

    /// A row of the LTYPE table. The dashes of a complex linetype are kept
    /// and its shapes reported; a pattern the drawing cannot hold is
    /// reported and the linetype is continuous. The `ByLayer` and
    /// `ByBlock` rows newer files carry are not linetypes.
    fn table_linetype(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(name) = body.name.as_deref().filter(|name| check_name(name).is_ok()) else {
            self.report.count_unsupported(BAD_LINETYPE_NAME);
            return Ok(());
        };
        if !matches!(LinetypeRef::from_dxf(name), LinetypeRef::Named(_))
            || self.tables.has_linetype(name)
        {
            return Ok(());
        }
        let mut pattern = pattern_from_dxf(&body.elements).unwrap_or_else(|| {
            self.report.count_unsupported(BAD_LINETYPE_PATTERN);
            Vec::new()
        });
        if body.has_shapes {
            self.report.count_unsupported(LINETYPE_SHAPES);
        }
        let description = body.description.clone().unwrap_or_default();
        let name = if same_name(name, LinetypeDef::CONTINUOUS) {
            // Continuous is continuous, whatever a file says of it.
            pattern.clear();
            LinetypeDef::CONTINUOUS.to_owned()
        } else {
            name.to_owned()
        };
        self.tables
            .add_linetype(LinetypeDef {
                name,
                description,
                pattern,
            })
            .map_err(|TableFull| self.too_many_rows("LTYPE"))
    }

    /// A row of the STYLE table: a name is all the drawing keeps of it.
    /// A DIMENSION: its kind from the low bits of 70 — rotated (0) and
    /// aligned (1) from their two points (13, 14) and the dimension line's
    /// (10), rotated with its angle (50); the angle between two lines (2)
    /// from the lines' points (13–14 and 15–10) and the arc's (16); a
    /// diameter (3) from the two points on the circle (10, 15); a radius
    /// (4) from the centre (10) and the point on the circle (15); the
    /// angle at a vertex (5) from the vertex (15), the points (13, 14), and
    /// the arc's (10). Where the text is (11) places a radius or diameter.
    /// The text (1) is the drafter's unless empty or `<>`, its codes
    /// decoded as an MTEXT's and its lines — `\X` puts some under the
    /// dimension line — run into one, `<>` in it standing for the value
    /// (#418); the text's angle
    /// (53) is a turn away from where it would read on its own. The style
    /// is named (3) and made if the file did not define it; the anonymous
    /// block is not read, the layout engine drawing the dimension afresh
    /// (ADR-0020). An ordinate dimension (6), one of a kind unknown, and
    /// one that cannot be laid out are reported; so is a fill behind the
    /// text that the dimension's overrides give it (`crate::dim_fill`).
    fn dimension(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        // #648: only the text (11) and two-line arc (16) are in the
        // object's coordinates. Definition points are already in the world.
        let facing = body.facing();
        if facing == Facing::Tilted {
            self.report.count_unsupported(EXTRUSION_TILTED);
        }
        let down = facing == Facing::Down;
        let point = |x: Option<f64>, y: Option<f64>| Some(Point2::new(x?, y?));
        let local = |x: Option<f64>, y| point(if down { x.map(|v| -v) } else { x }, y);
        let (p10, p11) = (point(body.x0, body.y0), local(body.x1, body.y1));
        let (p13, p14) = (point(body.x13, body.y13), point(body.x14, body.y14));
        let (p15, p16) = (point(body.x15, body.y15), local(body.x16, body.y16));
        let built = match body.flags & 15 {
            kind @ (0 | 1) => (|| {
                let (a, b, place) = (p13?, p14?, p10?);
                let measure = if kind == 0 {
                    let rotation = body.start_degrees.unwrap_or(0.0).to_radians();
                    let rotation = if down {
                        std::f64::consts::PI - rotation
                    } else {
                        rotation
                    };
                    Measure::Linear { a, b, rotation }
                } else {
                    Measure::Aligned { a, b }
                };
                Some(DimensionEntity::new(measure, place))
            })(),
            2 => (|| {
                let place = p16?;
                let measure = Measure::between_line_segments([p13?, p14?], [p15?, p10?], place)?;
                Some(DimensionEntity::new(measure, place))
            })(),
            3 => (|| {
                let (far, near) = (p10?, p15?);
                let center = far + (near - far) * 0.5;
                let measure = Measure::Diameter {
                    center,
                    radius: center.distance_to(near),
                };
                Some(DimensionEntity::new(measure, p11.unwrap_or(near)))
            })(),
            4 => (|| {
                let (center, near) = (p10?, p15?);
                let measure = Measure::Radius {
                    center,
                    radius: center.distance_to(near),
                };
                Some(DimensionEntity::new(measure, p11.unwrap_or(near)))
            })(),
            5 => (|| {
                let (vertex, a, b, place) = (p15?, p13?, p14?, p10?);
                Some(DimensionEntity::new(
                    Measure::Angular { vertex, a, b },
                    place,
                ))
            })(),
            // An ordinate (#227): the datum (10), the feature (13), the
            // leader's end (14), and whether it measures the X (70, 64).
            6 => (|| {
                let measure = Measure::Ordinate {
                    origin: p10.unwrap_or(Point2::ORIGIN),
                    feature: p13?,
                    x: body.flags & 64 != 0,
                };
                Some(DimensionEntity::new(measure, p14?))
            })(),
            _ => {
                self.report.count_unsupported(UNKNOWN_DIMENSION);
                return Ok(());
            }
        };
        let Some(mut dimension) = built else {
            self.report.count_unsupported(INVALID);
            return Ok(());
        };
        let text = body.text.as_deref().unwrap_or("");
        let (words, dropped) = plain_mtext(text);
        let lines: Vec<&str> = words
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        // Words under the dimension line, or on a line of their own, are
        // run into the one line: a layout the drawing does not hold.
        let split = lines.len() > 1;
        let words = lines.join(" ");
        if dropped || split {
            self.report.formatting_dropped += 1;
        }
        // No text of its own is the value's; one of nothing but spaces is
        // no text, written so to take the value out (#643).
        if words.is_empty() && !text.is_empty() {
            dimension.text_override = Some(DimensionEntity::NO_TEXT.to_owned());
        } else if !words.is_empty() && words != "<>" {
            dimension.text_override = Some(words);
        }
        if let Some(turn) = body.text_rotation
            && turn != 0.0
        {
            let (_, on_its_own) = dimension.text_place(&DimStyle::named(DimStyle::STANDARD));
            // Group 53 is a relative turn, not an absolute direction.
            let turn = if down { -turn } else { turn };
            dimension.text_angle = Some(on_its_own + turn.to_radians());
        }
        if dimension.check().is_err() {
            self.report.count_unsupported(INVALID);
            return Ok(());
        }
        // A fill its style has is the style's, reported there.
        if dim_fill::in_extended_data(&body.extended).is_some_and(dim_fill::fills) {
            self.report.count_unsupported(dim_fill::DIMENSION);
        }
        if dim_fill::overrides_style(&body.extended) {
            self.report.count_unsupported(dim_fill::OWN_STYLE);
        }
        // From the dimension line: 90 is square, and 0 is none given.
        if body.oblique.is_some_and(|degrees| degrees % 90.0 != 0.0) {
            self.report.count_unsupported(DIMENSION_OBLIQUE);
        }
        let mut pending = body.pending();
        pending.dim_style = body.description.clone();
        self.push(Entity::Dimension(dimension), pending)
    }

    /// A HATCH (ADR-0021), read from its groups in order by
    /// `crate::hatch`: its polyline and edge boundary paths — lines and
    /// arcs; a path with an ellipse or a spline is reported and left out —
    /// and its fill, solid or a pattern from the table with its angle,
    /// scale, and origin. A pattern the table lacks is filled solid and
    /// reported; so is a gradient. A hatch with no boundary left, or one
    /// that bounds no region, is reported.
    fn hatch(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(read) = body.raw.as_deref().and_then(crate::hatch::read) else {
            self.report.count_unsupported(INVALID);
            return Ok(());
        };
        for key in &read.dropped {
            self.report.count_unsupported(key);
        }
        let hatch = HatchEntity::solid(read.loops).styled(read.style.unwrap_or(HatchStyle::Solid));
        // Its boundary is in its coordinate system (#391); its pattern's
        // angle and origin turn with it.
        let Entity::Hatch(hatch) = self.in_world(Entity::Hatch(hatch), body.facing()) else {
            unreachable!("a hatch stays a hatch")
        };
        match hatch.check() {
            Ok(()) => self.push(Entity::Hatch(hatch), body.pending()),
            // A pattern too fine to draw is filled solid instead.
            Err(cad_document::HatchError::TooDense) => {
                self.report.count_unsupported(TOO_DENSE);
                self.push(
                    Entity::Hatch(hatch.styled(HatchStyle::Solid)),
                    body.pending(),
                )
            }
            Err(_) => {
                if read.dropped.is_empty() {
                    self.report.count_unsupported(INVALID);
                }
                Ok(())
            }
        }
    }

    /// A row of the DIMSTYLE table: the name and the variables the drawing
    /// holds — the scale, DIMSCALE (40, #327), text height (140), arrow
    /// size (41), text gap (147), extension offset (42) and overshoot (44),
    /// decimals (271), and the suffix
    /// (DIMPOST, 3, where `<>` stands for the value). A value a dimension
    /// cannot be drawn by is reported and the default stands; so is a fill
    /// behind the text (DIMTFILL, 69), which the drawing does not hold.
    fn table_dim_style(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(name) = body.name.as_deref().filter(|name| check_name(name).is_ok()) else {
            self.report.count_unsupported(BAD_DIM_STYLE_NAME);
            return Ok(());
        };
        if self.tables.has_dim_style(name) {
            return Ok(());
        }
        let name = if same_name(name, DimStyle::STANDARD) {
            DimStyle::STANDARD
        } else {
            name
        };
        let mut style = DimStyle::named(name);
        let defaults = style.clone();
        let mut dropped = false;
        let mut take = |slot: &mut f64, value: Option<f64>, default: f64, positive: bool| {
            if let Some(value) = value {
                if value.is_finite() && (value > 0.0 || (!positive && value == 0.0)) {
                    *slot = value;
                } else {
                    *slot = default;
                    dropped = true;
                }
            }
        };
        take(
            &mut style.text_height,
            body.dim_text_height,
            defaults.text_height,
            true,
        );
        take(&mut style.arrow_size, body.width, defaults.arrow_size, true);
        // DIMSCALE: group 40, which an entity's record reads as a radius.
        take(&mut style.scale, body.radius, defaults.scale, true);
        take(&mut style.text_gap, body.dim_gap, defaults.text_gap, false);
        take(
            &mut style.linear_factor,
            body.dim_linear_factor,
            defaults.linear_factor,
            true,
        );
        take(
            &mut style.extension_offset,
            body.scale_y,
            defaults.extension_offset,
            false,
        );
        take(
            &mut style.extension_overshoot,
            body.dim_overshoot,
            defaults.extension_overshoot,
            false,
        );
        // DIMDLI: group 43, which an entity's record reads as a width.
        take(
            &mut style.baseline_spacing,
            body.constant_width,
            defaults.baseline_spacing,
            false,
        );
        if let Some(decimals) = body.dim_decimals {
            match u8::try_from(decimals) {
                Ok(decimals) if decimals <= DimStyle::MAX_DECIMALS => style.decimals = decimals,
                _ => dropped = true,
            }
        }
        if let Some(post) = body.description.as_deref() {
            style.suffix = post
                .split_once("<>")
                .map_or(post, |(_, after)| after)
                .to_owned();
        }
        if dropped {
            self.report.count_unsupported(BAD_DIM_STYLE);
        }
        let fill = body
            .dim_text_fill
            .or_else(|| dim_fill::in_extended_data(&body.extended));
        if fill.is_some_and(dim_fill::fills) {
            self.report.count_unsupported(dim_fill::STYLE);
        }
        self.tables
            .add_dim_style(style)
            .map_err(|TableFull| self.too_many_rows("DIMSTYLE"))
    }

    fn table_text_style(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(name) = body.name.as_deref().filter(|name| check_name(name).is_ok()) else {
            self.report.count_unsupported(BAD_TEXT_STYLE_NAME);
            return Ok(());
        };
        if self.tables.has_text_style(name) {
            return Ok(());
        }
        let name = if same_name(name, TextStyle::STANDARD) {
            TextStyle::STANDARD
        } else {
            name
        };
        // Its fixed height (40), width factor (41), and oblique angle (50,
        // degrees), when a text can be drawn by them (#221); otherwise the
        // default, reported.
        let mut style = TextStyle::named(name);
        let mut dropped = false;
        if let Some(height) = body.radius {
            style.height = height;
        }
        if let Some(width) = body.width {
            style.width_factor = width;
        }
        if let Some(degrees) = body.start_degrees {
            style.oblique = signed_degrees(degrees).to_radians();
        }
        if let Err(error) = style.check() {
            dropped = true;
            let defaults = TextStyle::named(name);
            match error {
                cad_document::TextStyleError::Height => style.height = defaults.height,
                cad_document::TextStyleError::WidthFactor => {
                    style.width_factor = defaults.width_factor;
                }
                cad_document::TextStyleError::Oblique => style.oblique = defaults.oblique,
            }
            if style.check().is_err() {
                style = defaults;
            }
        }
        if dropped {
            self.report.count_unsupported(BAD_TEXT_STYLE);
        }
        self.tables
            .add_text_style(style)
            .map_err(|TableFull| self.too_many_rows("STYLE"))
    }

    /// A MULTILEADER (#240, ADR-0033), from its raw groups: its style
    /// by handle, resolved once the MLEADERSTYLE objects are read. What it
    /// holds that the drawing does not is reported.
    fn mleader(&mut self, body: &RecordBody) -> Result<(), DxfError> {
        let Some(read) = body.raw.as_deref().and_then(crate::mleader::read) else {
            self.report.count_unsupported(INVALID);
            return Ok(());
        };
        for key in read.dropped {
            self.report.count_unsupported(key);
        }
        if read.formatting_dropped {
            self.report.formatting_dropped += 1;
        }
        let mut pending = body.pending();
        pending.mleader_style = read.style;
        pending.mleader_sizes = read.sizes;
        // A block note's block, by name, found as a reference's is.
        pending.block = match read.block {
            Some(handle) => match self.block_record_names.get(&handle) {
                Some(name) => Some(name.clone()),
                None => {
                    self.report
                        .count_unsupported(crate::mleader::UNDEFINED_BLOCK);
                    None
                }
            },
            None => None,
        };
        let mut mleader = read.mleader;
        if pending.block.is_none() && matches!(mleader.content, MLeaderContent::Block { .. }) {
            mleader.content = MLeaderContent::None;
        }
        self.push(Entity::MLeader(mleader), pending)
    }

    /// The file's multileader styles, in the order read, each named by its
    /// entry in `ACAD_MLEADERSTYLE`; and each one's handle to the ID it
    /// will take — `Standard`'s is the first, the others 1, 2, … in that
    /// order. One with no name, values no multileader can be drawn by, or
    /// a name taken already is reported and its multileaders drawn by
    /// `Standard`.
    fn read_mleader_styles(&mut self) -> Result<(), DxfError> {
        let standard = MLeaderStyle::named(MLeaderStyle::STANDARD);
        self.mleader_styles = vec![standard];
        let mut restyled = false;
        for raw in std::mem::take(&mut self.mleader_style_records) {
            if self.mleader_styles.len() > self.limits.max_table_rows {
                return Err(self.too_many_rows("MLEADERSTYLE"));
            }
            let Some(handle) = raw
                .iter()
                .find(|(code, _)| *code == 5)
                .map(|(_, handle)| handle.trim().to_uppercase())
            else {
                continue;
            };
            let style = self
                .entry_names
                .get(&handle)
                .filter(|name| check_name(name).is_ok())
                .and_then(|name| crate::mleader::read_style(&raw, name, &self.block_record_names));
            let Some(style) = style else {
                self.report.count_unsupported(BAD_MLEADER_STYLE);
                continue;
            };
            if same_name(&style.name, MLeaderStyle::STANDARD) {
                self.mleader_style_ids.insert(handle, MLeaderStyleId::FIRST);
                if !std::mem::replace(&mut restyled, true) {
                    self.mleader_styles[0] = style;
                }
                continue;
            }
            match self.add_mleader_style(style) {
                Some(id) => {
                    self.mleader_style_ids.insert(handle, id);
                }
                None => self.report.count_unsupported(BAD_MLEADER_STYLE),
            }
        }
        Ok(())
    }

    /// Another multileader style, by the ID it takes; none when its name is
    /// taken.
    fn add_mleader_style(&mut self, style: MLeaderStyle) -> Option<MLeaderStyleId> {
        let id = MLeaderStyleId::from_raw(self.mleader_styles.len() as u32);
        let name = style.name.to_uppercase();
        if self.mleader_style_names.contains_key(&name) {
            return None;
        }
        self.mleader_style_names.insert(name, id);
        self.mleader_styles.push(style);
        Some(id)
    }

    /// The style a multileader of `style` is drawn by at the sizes it has
    /// (#640): that one, or where its own overall scale or text height is
    /// another, a style made for it — one for all of the same sizes, a file
    /// written here naming it. One no style can be made for is drawn by the
    /// style it names, and reported.
    fn mleader_style_at(
        &mut self,
        style: MLeaderStyleId,
        sizes: crate::mleader::Sizes,
    ) -> MLeaderStyleId {
        let Some(own) = sizes.own_style(&self.mleader_styles[style.raw() as usize]) else {
            return style;
        };
        if let Some(made) = self.mleader_style_names.get(&own.name.to_uppercase()) {
            let row = &self.mleader_styles[made.raw() as usize];
            if row.scaled().renamed("") == own.scaled().renamed("") {
                return *made;
            }
        } else if self.mleader_styles.len() <= self.limits.max_table_rows
            && check_name(&own.name).is_ok()
            && own.check().is_ok()
            && let Some(made) = self.add_mleader_style(own)
        {
            return made;
        }
        self.report.count_unsupported(crate::mleader::OWN_SIZES);
        style
    }

    /// An entity read in its object's coordinate system, in the world's
    /// (#391): as it is when the system faces up, reflected across the Y
    /// axis when it faces down — a mirrored arc's ends trade places, a
    /// reference is mirrored — and kept as read, reported, when it is
    /// tilted out of the plane. A text facing down is drawn backwards by
    /// AutoCAD; it is placed so and read the right way round, reported.
    fn in_world(&mut self, entity: Entity, facing: Facing) -> Entity {
        match facing {
            Facing::Up => entity,
            Facing::Tilted => {
                self.report.count_unsupported(EXTRUSION_TILTED);
                entity
            }
            Facing::Down => {
                let across_y =
                    cad_document::Transform::mirror(Point2::ORIGIN, Point2::new(0.0, 1.0))
                        .expect("the Y axis is a line");
                entity.transformed(&across_y)
            }
        }
    }

    /// A TEXT or an ATTDEF where AutoCAD draws it (#398): mirrored by its
    /// generation flag about its anchor — the point its justification
    /// places, the alignment point when it has one — backwards (71, 2)
    /// about the line up through it, upside down (4) about the line along
    /// the text through it, as MIRROR with MIRRTEXT on leaves the
    /// alignment point and sets the flag; and by a normal facing down
    /// (#391) across the Y axis. An even number of mirrors is
    /// a turn or a move, which a text holds exactly: the backwards flag
    /// and a normal facing down cancel, and backwards and upside down is
    /// a half turn. An odd number leaves it a mirror image, which a text
    /// cannot be: it is placed where AutoCAD shows it, read the right way
    /// round, and reported — as upside down when that flag is the only
    /// mirror, and as backwards otherwise.
    fn text_in_world(
        &mut self,
        entity: Entity,
        anchor: Point2,
        rotation: f64,
        body: &RecordBody,
    ) -> Entity {
        let facing = body.facing();
        let generation = body.attachment.unwrap_or(0);
        if facing == Facing::Tilted {
            if generation & 2 != 0 {
                self.report.count_unsupported(TEXT_BACKWARDS);
            }
            if generation & 4 != 0 {
                self.report.count_unsupported(TEXT_UPSIDE_DOWN);
            }
            return self.in_world(entity, facing);
        }
        let along = cad_core::Vec2::new(rotation.cos(), rotation.sin());
        let up = cad_core::Vec2::new(-along.y, along.x);
        let mut mirrors = Vec::new();
        if generation & 2 != 0 {
            mirrors.extend(cad_document::Transform::mirror(anchor, anchor + up));
        }
        if generation & 4 != 0 {
            mirrors.extend(cad_document::Transform::mirror(anchor, anchor + along));
        }
        if facing == Facing::Down {
            mirrors.extend(cad_document::Transform::mirror(
                Point2::ORIGIN,
                Point2::new(0.0, 1.0),
            ));
        }
        if mirrors.is_empty() {
            return entity;
        }
        if mirrors.len() % 2 == 0 {
            let image = |p: Point2| mirrors.iter().fold(p, |p, mirror| mirror.apply(p));
            let ahead = anchor + along;
            return match cad_document::Transform::aligning(
                anchor,
                ahead,
                image(anchor),
                image(ahead),
                false,
            ) {
                Some(rigid) => entity.transformed(&rigid),
                None => entity,
            };
        }
        let upside_down = mirrors.len() == 1 && generation & 4 != 0;
        self.report.count_unsupported(if upside_down {
            TEXT_UPSIDE_DOWN
        } else {
            TEXT_BACKWARDS
        });
        mirrors
            .iter()
            .fold(entity, |entity, mirror| entity.transformed(mirror))
    }

    /// An ellipse whose normal faces some way (#391). Its centre and axis
    /// are the world's whatever the normal, but its parameters run
    /// counter-clockwise about the normal: facing down, the arc from `s` to
    /// `e` is, seen from above, the arc from `-e` to `-s`. Tilted, it is
    /// kept as read and reported.
    fn ellipse_in_world(&mut self, ellipse: EllipseEntity, facing: Facing) -> EllipseEntity {
        match facing {
            Facing::Up => ellipse,
            Facing::Tilted => {
                self.report.count_unsupported(EXTRUSION_TILTED);
                ellipse
            }
            Facing::Down => {
                let whole = (ellipse.end_parameter - ellipse.start_parameter)
                    .rem_euclid(std::f64::consts::TAU)
                    == 0.0;
                if whole {
                    return ellipse;
                }
                let turn = |parameter: f64| (-parameter).rem_euclid(std::f64::consts::TAU);
                EllipseEntity {
                    start_parameter: turn(ellipse.end_parameter),
                    end_parameter: turn(ellipse.start_parameter),
                    ..ellipse
                }
            }
        }
    }

    fn import(&mut self, entity: Entity, body: &RecordBody) -> Result<(), DxfError> {
        self.push(entity, body.pending())
    }

    /// Gives the reference being read the value of one of its attributes
    /// (#183). An ATTRIB of one that was not kept goes with it, and never to
    /// the reference before (#638); one after anything else is dropped.
    fn attach_attribute(&mut self, tag: &str, value: &str) {
        let Some(place) = self.open_reference else {
            return;
        };
        let last = match (&mut self.open_block, place) {
            (Some(OpenBlock::User(block)), _) => block.entities.last_mut(),
            (Some(OpenBlock::Paper(paper)), _) => paper.entities.last_mut(),
            (Some(OpenBlock::Skipped), _) => None,
            (None, OpenReference::Here) => self.entities.last_mut(),
            (None, OpenReference::ActivePaper) => self.active_paper().entities.last_mut(),
        };
        if let Some((Entity::BlockRef(reference), _)) = last {
            *reference = reference.clone().with_attribute(tag, value);
        }
    }

    /// Reports what an attribute's paragraph holds that its own words, which
    /// are what is kept, do not (#625).
    fn report_attribute_paragraph(&mut self, body: &RecordBody) {
        let (paragraph, formatting) = plain_mtext(&body.embedded_words());
        let (kept, _) = plain_line(body.text.as_deref().unwrap_or(""));
        if !paragraph.is_empty() && paragraph != kept {
            self.report.count_unsupported(ATTRIBUTE_PARAGRAPH);
        }
        if formatting {
            self.report.formatting_dropped += 1;
        }
    }

    /// Keeps an entity for the drawing, or for the block definition being
    /// read. The limit counts both; the report counts what reaches the
    /// drawing itself — a definition's entities are part of their block.
    fn push(&mut self, entity: Entity, properties: Pending) -> Result<(), DxfError> {
        if self.total >= self.limits.max_entities {
            return Err(DxfError::TooManyEntities {
                limit: self.limits.max_entities,
            });
        }
        self.total += 1;
        match &mut self.open_block {
            Some(OpenBlock::User(block)) => block.entities.push((entity, properties)),
            Some(OpenBlock::Skipped) => {}
            // A layout's entities count as the drawing's: they are (#191).
            Some(OpenBlock::Paper(_)) | None => {
                match &entity {
                    Entity::Line(_) => self.report.lines += 1,
                    Entity::Circle(_) => self.report.circles += 1,
                    Entity::Arc(_) => self.report.arcs += 1,
                    Entity::Ellipse(_) => self.report.ellipses += 1,
                    Entity::Spline(_) => self.report.splines += 1,
                    Entity::AttributeDefinition(_) => self.report.attribute_definitions += 1,
                    Entity::Polyline(_) => self.report.polylines += 1,
                    Entity::Text(_) | Entity::MText(_) => self.report.texts += 1,
                    // Counted once its block is found.
                    Entity::BlockRef(_) => {}
                    Entity::Dimension(_) => self.report.dimensions += 1,
                    Entity::Hatch(_) => self.report.hatches += 1,
                    Entity::Viewport(_) => self.report.viewports += 1,
                    Entity::Point(_) => self.report.points += 1,
                    Entity::Leader(_) => self.report.leaders += 1,
                    Entity::XLine(_) | Entity::Ray(_) => self.report.construction_lines += 1,
                    Entity::Wipeout(_) => self.report.wipeouts += 1,
                    Entity::Image(_) => self.report.images += 1,
                    Entity::MLeader(_) => self.report.mleaders += 1,
                }
                match &mut self.open_block {
                    Some(OpenBlock::Paper(paper)) => paper.entities.push((entity, properties)),
                    // Flagged as paper (67) in the ENTITIES section: the
                    // active layout's, whose block is `*Paper_Space`.
                    _ if properties.paper => {
                        self.active_paper().entities.push((entity, properties))
                    }
                    _ => self.entities.push((entity, properties)),
                }
            }
        }
        Ok(())
    }

    /// The paper block of the active layout, for what the ENTITIES
    /// section flags as paper: `*Paper_Space`, made if the file has none.
    fn active_paper(&mut self) -> &mut PaperBlock {
        let at = self
            .paper_blocks
            .iter()
            .position(|block| is_active_paper_space(&block.name));
        let at = at.unwrap_or_else(|| {
            self.paper_blocks.push(PaperBlock {
                name: "*Paper_Space".to_owned(),
                ..PaperBlock::default()
            });
            self.paper_blocks.len() - 1
        });
        &mut self.paper_blocks[at]
    }

    fn finish_polyline(&mut self, polyline: PolylineBuilder) -> Result<(), DxfError> {
        if polyline.vertices.len() < 2 {
            self.report.count_unsupported(INVALID);
        } else {
            // No segment starts at the last vertex of an open polyline.
            let segments = polyline.vertices.len() - usize::from(!polyline.closed);
            let widths = polyline.widths.get(..segments).unwrap_or(&polyline.widths);
            let (width, dropped) = polyline_width(polyline.own_widths, widths);
            // A constant width of zero is none, and none is lost with it.
            #[allow(clippy::float_cmp)] // The very same number, not one near it.
            let overridden = polyline
                .constant_width
                .is_some_and(|given| given != 0.0 && given != width);
            let mut properties = polyline.properties;
            properties.dropped |= dropped || overridden;
            let entity = Entity::Polyline(
                PolylineEntity::with_bulges(polyline.vertices, polyline.bulges, polyline.closed)
                    .with_width(width),
            );
            let entity = self.in_world(entity, polyline.facing);
            self.push(entity, properties)?;
        }
        Ok(())
    }

    /// An entity with its properties resolved against the tables: rows
    /// made for the layer, linetype, and text style it names and the file
    /// did not define. A reference to a block the file did not define is
    /// reported and not kept.
    fn resolve(&mut self, mut entity: Entity, pending: Pending) -> Option<(Entity, Properties)> {
        let mut dropped = pending.dropped;
        // A text's style: the file's, or Standard when it names none
        // or one no style can be called.
        let style = pending
            .style
            .as_deref()
            .and_then(|name| self.tables.text_style(name))
            .unwrap_or(TextStyleId::FIRST);
        match &mut entity {
            Entity::Text(text) => text.style = style,
            Entity::MText(text) => text.style = style,
            // A dimension's style likewise: the file's, or Standard.
            Entity::Dimension(dimension) => {
                dimension.style = pending
                    .dim_style
                    .as_deref()
                    .and_then(|name| self.tables.dim_style(name))
                    .unwrap_or(DimStyleId::FIRST);
            }
            Entity::Leader(leader) => {
                leader.style = pending
                    .dim_style
                    .as_deref()
                    .and_then(|name| self.tables.dim_style(name))
                    .unwrap_or(DimStyleId::FIRST);
            }
            // A multileader's: the file's, or Standard (#240); and its
            // block note's block (#241), or no note when the file defines
            // none of that name.
            Entity::MLeader(mleader) => {
                mleader.style = pending
                    .mleader_style
                    .as_ref()
                    .and_then(|handle| self.mleader_style_ids.get(handle))
                    .copied()
                    .unwrap_or(MLeaderStyleId::FIRST);
                mleader.style = self.mleader_style_at(mleader.style, pending.mleader_sizes);
                if let MLeaderContent::Block { block, .. } = &mut mleader.content {
                    match pending
                        .block
                        .as_deref()
                        .and_then(|name| self.tables.block(name))
                    {
                        Some(found) => *block = found,
                        None => {
                            self.report
                                .count_unsupported(crate::mleader::UNDEFINED_BLOCK);
                            mleader.content = MLeaderContent::None;
                        }
                    }
                }
            }
            // An image's definition, by the handle of its IMAGEDEF; its
            // pixel size made the definition's (ADR-0042).
            Entity::Image(image) => {
                let def = pending
                    .image_def
                    .as_deref()
                    .and_then(|handle| self.image_def_ids.get(handle).copied());
                let Some(def) = def else {
                    self.report.count_unsupported(crate::image::UNDEFINED);
                    return None;
                };
                let size = self
                    .image_def_sizes
                    .get(&def)
                    .copied()
                    .unwrap_or(image.pixels);
                *image = image.refitted([size[0], size[1]]);
                image.def = def;
            }
            Entity::BlockRef(reference) => {
                let block = pending
                    .block
                    .as_deref()
                    .and_then(|name| self.tables.block(name));
                match block {
                    Some(block) => reference.block = block,
                    // Reported where it is defined.
                    None if (pending.block.as_deref())
                        .is_some_and(|name| self.tables.is_external(name)) =>
                    {
                        return None;
                    }
                    None => {
                        self.report.count_unsupported(INSERT_UNDEFINED);
                        return None;
                    }
                }
            }
            _ => {}
        }
        let layer = self.tables.layer(&pending.layer).unwrap_or_else(|| {
            dropped = true;
            LayerId::FIRST
        });
        let linetype = self.tables.linetype(&pending.linetype).unwrap_or_else(|| {
            dropped = true;
            Linetype::ByLayer
        });
        if dropped {
            self.report.with_dropped_properties += 1;
        }
        Some((
            entity,
            Properties {
                layer,
                color: pending.color,
                linetype,
                lineweight: pending.lineweight,
            },
        ))
    }

    /// The layouts the file carried, other than the model's, in tab order
    /// (#184, #191): each LAYOUT object with the paper-space block its
    /// record names, paired by the record's handle — the block's entities
    /// as the layout's, its other records kept — and a layout for a paper
    /// block with something in it that no LAYOUT object names.
    fn layouts(&mut self) -> Vec<(Layout, PaperEntities)> {
        let mut kept: Vec<(i64, Layout, PaperEntities)> = Vec::new();
        let mut paper_blocks = std::mem::take(&mut self.paper_blocks);
        // Whether the file numbers the viewport of a paper itself 1, as
        // another program does the one on screen.
        let numbers_them = self.header.of_another_program
            && paper_blocks
                .iter()
                .flat_map(|block| &block.entities)
                .any(|(_, pending)| pending.viewport_number == Some(1));
        for mut groups in std::mem::take(&mut self.layouts) {
            // The AcDbLayout subclass holds the name (1), the tab order
            // (71), and the block record (330); the plot settings before
            // it hold a 1 of their own.
            let start = groups
                .iter()
                .position(|(code, value)| *code == 100 && value.trim() == "AcDbLayout")
                .unwrap_or(0);
            let after = |code: i32| {
                groups[start..]
                    .iter()
                    .find(|(c, _)| *c == code)
                    .map(|(_, value)| value.trim().to_owned())
            };
            let name = after(1).unwrap_or_default();
            if name.is_empty() || name.eq_ignore_ascii_case("Model") {
                continue;
            }
            if kept
                .iter()
                .any(|(_, layout, _)| same_name(&layout.name, &name))
                || check_name(&name).is_err()
            {
                continue;
            }
            let mut block_record_handle = after(330).unwrap_or_default().to_uppercase();
            // A block record is one layout's. A LAYOUT naming the one an
            // earlier LAYOUT named — in a file pieced together from others
            // — has none, and is written with a paper block of its own
            // rather than a second block of the same name.
            if kept
                .iter()
                .any(|(_, layout, _)| layout.block_record_handle == block_record_handle)
            {
                block_record_handle.clear();
            }
            // A layout's paper block is named like one. A record named
            // like a block of the drawing's names none of the layout's,
            // and the layout is written with a paper block of its own
            // rather than a second block of that name.
            let block_name = self
                .block_record_names
                .get(&block_record_handle)
                .filter(|name| is_paper_space(name))
                .cloned()
                .unwrap_or_default();
            let at = paper_blocks
                .iter()
                .position(|block| block.name.eq_ignore_ascii_case(&block_name));
            let mut block = at.map(|at| paper_blocks.remove(at)).unwrap_or_default();
            let order = after(71).and_then(|v| v.parse().ok()).unwrap_or(0);
            let own = after(OWN_VIEWPORT).map(|handle| handle.to_uppercase());
            let first = after(FIRST_VIEWPORT).map(|handle| handle.to_uppercase());
            let active = after(331).map(|handle| handle.to_uppercase());
            groups.retain(|(code, _)| !matches!(*code, OWN_VIEWPORT | FIRST_VIEWPORT));
            let layout = Layout {
                name,
                paper_size: None,
                plot: None,
                kept: placed_by_its_origin(groups),
                block_record_handle,
                block_name,
                kept_entities: block.kept,
            };
            let paper = PaperView {
                own,
                first,
                active: active.filter(|_| numbers_them),
                sheet: layout.sheet(),
                printed: layout.printable_area(),
            };
            self.leave_out_the_papers_own_viewport(&mut block.entities, Some(&paper));
            kept.push((order, layout, block.entities));
        }
        kept.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
        let mut layouts: Vec<(Layout, PaperEntities)> = kept
            .into_iter()
            .map(|(_, layout, entities)| (layout, entities))
            .collect();
        // A paper block no LAYOUT object names — an R12 file's, or a
        // file without an OBJECTS section — is a layout of its own when
        // something is on it, named like a writer would name it.
        for mut block in paper_blocks {
            self.leave_out_the_papers_own_viewport(&mut block.entities, None);
            if block.entities.is_empty() && block.kept.is_empty() {
                continue;
            }
            let name = (1..)
                .map(|n| format!("Layout{n}"))
                .find(|candidate| {
                    !layouts
                        .iter()
                        .any(|(layout, _)| same_name(&layout.name, candidate))
                })
                .expect("some number is free");
            layouts.push((
                Layout {
                    name,
                    paper_size: None,
                    plot: None,
                    kept: Vec::new(),
                    block_record_handle: String::new(),
                    block_name: block.name,
                    kept_entities: block.kept,
                },
                block.entities,
            ));
        }
        layouts
    }

    /// Takes out the viewport through which a paper is itself seen, which
    /// programs write first and number 1 (69), and which is no window on
    /// it (#631).
    ///
    /// One the file names so, by that number or in a DWG's way
    /// ([`OWN_VIEWPORT`]), is so whatever it shows: the paper may have been
    /// zoomed in on, or left half off the screen.
    ///
    /// Not every file names it: a DWG has no numbers, a DXF may number the
    /// viewports of a sheet not on screen 0, and one of ours to 0.4.0 wrote
    /// no such viewport and numbered its windows from 1. One numbered 1
    /// there, or one whose place says it is the paper's
    /// ([`PaperView::is_where_its_own_is`]), is so when it shows the paper at
    /// itself — the point at its centre its own, at one to one — and has the
    /// status every viewport has ([`VIEWPORT_ENABLED`]) but those of our
    /// versions that wrote none for the paper. One that lacks either, and
    /// one nothing in the file says is the paper's, is a window, and kept.
    fn leave_out_the_papers_own_viewport(
        &mut self,
        entities: &mut PaperEntities,
        paper: Option<&PaperView>,
    ) {
        let viewports: Vec<OnPaper> = entities
            .iter()
            .enumerate()
            .filter_map(|(at, (entity, pending))| match entity {
                Entity::Viewport(viewport) => Some((at, *viewport, pending)),
                _ => None,
            })
            .collect();
        let numbered = viewports
            .iter()
            .find(|(.., pending)| pending.viewport_number == Some(1));
        let looks_it =
            |(_, viewport, pending): &&OnPaper| looks_its_own(viewport, pending.viewport_flags);
        let numbered_so =
            numbered.filter(|on_paper| self.header.of_another_program || looks_it(on_paper));
        let named = paper.and_then(|paper| of_handle(&viewports, paper.own.as_deref()?));
        let own = numbered_so.or(named).or_else(|| {
            let placed = paper.filter(|_| numbered.is_none());
            placed
                .and_then(|paper| paper.is_where_its_own_is(&viewports))
                .filter(looks_it)
        });
        if let Some(at) = own.map(|(at, ..)| *at) {
            let (_, pending) = entities.remove(at);
            self.papers_own.extend(pending.handle);
            self.report.viewports -= 1;
        }
    }

    /// A GROUP object as a group (#214): its name from its dictionary
    /// entry — none, or `*A` and a number, is an unnamed group — its
    /// description (300) and whether it is selectable (71), and its members
    /// (340) among the drawing's entities. `None` when none of its
    /// members is one: an object in a block, or one the drawing cannot
    /// hold.
    fn group_of(
        &self,
        raw: &[RawGroup],
        ids: &HashMap<String, EntityId>,
    ) -> Option<cad_document::Group> {
        let value = |code: i32| {
            raw.iter()
                .find(|(c, _)| *c == code)
                .map(|(_, value)| value.trim())
        };
        let mut members: Vec<EntityId> = Vec::new();
        for (_, handle) in raw.iter().filter(|(code, _)| *code == 340) {
            if let Some(id) = ids.get(&handle.trim().to_uppercase())
                && !members.contains(id)
            {
                members.push(*id);
            }
        }
        if members.is_empty() {
            return None;
        }
        let unnamed = value(70)
            .and_then(|flags| flags.parse::<i64>().ok())
            .unwrap_or(0)
            & 1
            != 0;
        let name = value(5)
            .and_then(|handle| self.entry_names.get(&handle.to_uppercase()))
            .filter(|name| !unnamed || name.starts_with(cad_document::Group::UNNAMED_PREFIX));
        let mut group = match name {
            Some(name) => cad_document::Group::named(name.clone(), members),
            None => cad_document::Group::unnamed(members),
        };
        group.description = value(300).unwrap_or_default().to_owned();
        group.selectable = value(71).is_none_or(|selectable| selectable != "0");
        Some(group)
    }

    /// Puts the drawing's entities in the tiers that paint each space as
    /// the file does (#226, ADR-0032): by the sort handle its
    /// SORTENTSTABLE gives an entity, or by the entity's own handle, which
    /// is the order a reader without one paints in. A space with an entity
    /// that has no handle is painted in the order of its records.
    /// Our constraints (#271): each XRECORD of the `CADSLATE_CONSTRAINTS`
    /// dictionary, in the file's order — as the writer puts them — read
    /// back to a constraint (`export::constraint_objects` says the groups);
    /// `None` for one naming an entity the drawing does not hold, or a
    /// kind or part it does not know.
    fn constraints(&self, ids_by_handle: &HashMap<String, EntityId>) -> Vec<Option<Constraint>> {
        let Some(dictionary) = self
            .entry_names
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(crate::export::CONSTRAINTS_DICTIONARY))
            .map(|(handle, _)| handle.clone())
        else {
            return Vec::new();
        };
        self.xrecords
            .iter()
            .filter(|raw| {
                raw.iter()
                    .find(|(code, _)| *code == 330)
                    .is_some_and(|(_, owner)| owner.trim().eq_ignore_ascii_case(&dictionary))
            })
            .map(|raw| constraint_of(raw, ids_by_handle))
            .collect()
    }

    /// The file's pictures (ADR-0042 §4), in the order of their IMAGEDEF
    /// objects: each named by its entry in `ACAD_IMAGE_DICT`, or by its
    /// file's name; its bytes our copy in `CADSLATE_IMAGES`, or none — a
    /// picture another program names by its file, which is reported
    /// missing. Each IMAGEDEF's handle is kept, for the images to find it.
    fn image_defs(&mut self) -> Vec<cad_document::ImageDef> {
        use cad_document::ImageDef;
        let copies = self
            .entry_names
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(crate::image::IMAGES_DICTIONARY))
            .map(|(handle, _)| handle.clone());
        let mut defs: Vec<ImageDef> = Vec::new();
        for raw in std::mem::take(&mut self.image_def_records) {
            let groups = crate::spline::Groups(&raw);
            let value = |code: i32| {
                raw.iter()
                    .find(|(c, _)| *c == code)
                    .map(|(_, v)| v.trim().to_owned())
            };
            let Some(handle) = value(5).map(|h| h.to_uppercase()) else {
                continue;
            };
            let size = groups.points(10).first().copied();
            let pixel = |v: f64| {
                (v.is_finite() && v >= 1.0 && v <= f64::from(u32::MAX)).then(|| v.round() as u32)
            };
            let Some([width, height]) = size.and_then(|s| Some([pixel(s.x)?, pixel(s.y)?])) else {
                self.report.count_unsupported(crate::image::UNREADABLE);
                continue;
            };
            let file = value(1).unwrap_or_default();
            let named = self.entry_names.get(&handle).cloned();
            let base = named
                .filter(|name| cad_document::check_name(name).is_ok())
                .unwrap_or_else(|| crate::image::file_name(&file).to_owned());
            let base = if cad_document::check_name(&base).is_ok() {
                base
            } else {
                "image".to_owned()
            };
            // A name another picture has: the next free one.
            let mut name = base.clone();
            let mut n = 1;
            while defs.iter().any(|d| same_name(&d.name, &name)) {
                n += 1;
                name = format!("{base} ({n})");
            }
            let copy = copies.as_ref().and_then(|dictionary| {
                self.xrecords.iter().find(|x| {
                    let of = |code: i32| {
                        x.iter()
                            .find(|(c, _)| *c == code)
                            .map(|(_, v)| v.trim().to_uppercase())
                    };
                    of(330).as_deref() == Some(dictionary.as_str())
                        && of(340).as_deref() == Some(handle.as_str())
                })
            });
            // Our copy, read; else the picture is missing, and said so.
            let copied = copy.map(|x| crate::image::copied_bytes(x, cad_document::MOST_BYTES));
            let had_copy = copied.is_some();
            let read = match copied {
                Some(Some(bytes)) => ImageDef::new(name.clone(), bytes).ok(),
                _ => None,
            };
            let def = match read {
                Some(def) => def,
                None => {
                    if had_copy {
                        self.report.count_unsupported(crate::image::UNREADABLE);
                    } else {
                        self.report.missing_pictures += 1;
                    }
                    match ImageDef::missing(name, width, height) {
                        Ok(def) => def,
                        Err(_) => continue,
                    }
                }
            };
            let id = cad_document::ImageDefId::from_raw(defs.len() as u32 + 1);
            self.image_def_sizes.insert(id, [def.width, def.height]);
            self.image_def_ids.insert(handle, id);
            defs.push(def);
        }
        defs
    }

    /// The layer states the file keeps (#228): each XRECORD of the
    /// `ACAD_LAYERSTATES` dictionary, named by its entry there. A state's
    /// layers are named by handle (330) or by name (8), each followed by
    /// its switches (90: 1 off, 2 frozen, 4 locked), colour (62),
    /// lineweight (370), and linetype, by handle (331) or name (6); its
    /// description is 301. A layer named by a handle the file has no row
    /// for is passed over.
    fn layer_states(&mut self) -> Vec<LayerState> {
        let Some(dictionary) = self
            .entry_names
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case("ACAD_LAYERSTATES"))
            .map(|(handle, _)| handle.clone())
        else {
            return Vec::new();
        };
        let mut states = Vec::new();
        for raw in std::mem::take(&mut self.xrecords) {
            let value = |code: i32| {
                raw.iter()
                    .find(|(c, _)| *c == code)
                    .map(|(_, value)| value.trim().to_uppercase())
            };
            if value(330).as_deref() != Some(dictionary.as_str()) {
                continue;
            }
            let Some(name) = value(5).and_then(|handle| self.entry_names.get(&handle)) else {
                continue;
            };
            let start = raw
                .iter()
                .position(|(code, value)| *code == 100 && value.trim() == "AcDbXrecord")
                .unwrap_or(raw.len());
            let mut state = LayerState::new(name.clone(), Vec::new());
            let mut layer: Option<SavedLayer> = None;
            let number = |value: &str| value.trim().parse::<i64>().ok();
            for (code, value) in &raw[start..] {
                let named = match code {
                    330 => Some(self.row_names.get(&value.trim().to_uppercase()).cloned()),
                    8 => Some(Some(value.clone())),
                    _ => None,
                };
                if let Some(named) = named {
                    state.layers.extend(layer.take());
                    layer = named.map(|name| SavedLayer {
                        name,
                        on: true,
                        frozen: false,
                        locked: false,
                        color: Layer::DEFAULT_COLOR,
                        // No linetype until the record names one (331, or 6):
                        // a restore then leaves the layer's own. `Continuous`
                        // here would turn an unknown linetype into one after
                        // a round trip, since the writer leaves 331 out for
                        // a name no row has (a fuzzer finding, 2026-10-19).
                        linetype: String::new(),
                        lineweight: Lineweight::Default,
                    });
                    continue;
                }
                let before_layers = state.layers.is_empty() && layer.is_none();
                match (code, layer.as_mut()) {
                    (301, _) if before_layers => state.description = value.clone(),
                    (90, Some(saved)) => {
                        let flags = number(value).unwrap_or(0);
                        saved.on = flags & 1 == 0;
                        saved.frozen = flags & 2 != 0;
                        saved.locked = flags & 4 != 0;
                    }
                    (62, Some(saved)) => {
                        if let Some(color) = number(value).and_then(color_from_dxf) {
                            saved.color = color;
                        }
                    }
                    (370, Some(saved)) => {
                        if let Some(weight) = number(value).and_then(lineweight_from_dxf) {
                            saved.lineweight = weight;
                        }
                    }
                    (331, Some(saved)) => {
                        if let Some(name) = self.row_names.get(&value.trim().to_uppercase()) {
                            saved.linetype = name.clone();
                        }
                    }
                    (6, Some(saved)) => saved.linetype = value.trim().to_owned(),
                    _ => {}
                }
            }
            state.layers.extend(layer);
            states.push(state);
        }
        states
    }

    fn draw_order(&mut self, drawing: &mut Drawing, ids_by_handle: &HashMap<String, EntityId>) {
        let hex = |handle: &str| u64::from_str_radix(handle.trim(), 16).ok();
        // The drawing's IDs are 1, 2, … in the order the file listed them.
        let mut handle_of: Vec<Option<u64>> = vec![None; drawing.id_bound() as usize + 1];
        for (handle, id) in ids_by_handle {
            if let Some(slot) = handle_of.get_mut(id.raw() as usize) {
                *slot = hex(handle);
            }
        }
        // Each table's space, by the block record it names after its
        // subclass marker, and its entities' sort handles.
        let spaces: HashMap<String, LayoutId> = drawing
            .layouts()
            .iter()
            .map(|(id, layout)| {
                let name = if id == LayoutId::MODEL {
                    "*MODEL_SPACE".to_owned()
                } else {
                    layout.block_name.to_uppercase()
                };
                (name, id)
            })
            .collect();
        // Sort handles by the handle of the entity they are for; a handle
        // names one entity in the file, whatever its space.
        let mut sort_handles: HashMap<u64, u64> = HashMap::new();
        let mut sorted_spaces: Vec<LayoutId> = Vec::new();
        for raw in std::mem::take(&mut self.sort_tables) {
            let start = raw
                .iter()
                .position(|(code, value)| *code == 100 && value.trim() == "AcDbSortentsTable")
                .unwrap_or(0);
            let mut groups = raw[start..].iter();
            let space = groups
                .find(|(code, _)| *code == 330)
                .and_then(|(_, record)| self.block_record_names.get(&record.trim().to_uppercase()))
                .and_then(|name| spaces.get(&name.to_uppercase()).copied());
            let Some(space) = space else {
                // A block's own order, or one naming nothing: not held.
                self.report.count_unsupported("SORTENTSTABLE");
                continue;
            };
            sorted_spaces.push(space);
            let mut entity = None;
            for (code, value) in groups {
                match code {
                    331 => entity = hex(value),
                    5 => {
                        if let (Some(handle), Some(sort)) = (entity.take(), hex(value)) {
                            sort_handles.insert(handle, sort);
                        }
                    }
                    _ => {}
                }
            }
        }
        // Each space's entities by their sort key, read once; a space with
        // an entity that has no handle keeps the order of its records.
        // A drawing has a few spaces: they are found by looking.
        // Each entry: a sort key, the entity, and what it is painted as.
        type Sequence = Vec<(u64, EntityId, Painted)>;
        let mut painted_as = drawing.blocks().all_painted();
        let mut painted: Vec<(LayoutId, Sequence)> = Vec::new();
        let mut unkeyed: Vec<LayoutId> = Vec::new();
        for (id, record) in drawing.records() {
            let space = record.space;
            let Some(handle) = handle_of.get(id.raw() as usize).copied().flatten() else {
                if !unkeyed.contains(&space) {
                    unkeyed.push(space);
                }
                continue;
            };
            let key = if sorted_spaces.contains(&space) {
                sort_handles.get(&handle).copied().unwrap_or(handle)
            } else {
                handle
            };
            let at = match painted.iter().position(|(listed, _)| *listed == space) {
                Some(at) => at,
                None => {
                    painted.push((space, Vec::new()));
                    painted.len() - 1
                }
            };
            painted[at].1.push((key, id, painted_as(&record.entity)));
        }
        drop(painted_as);
        let mut orders: Vec<(EntityId, i16)> = Vec::new();
        for (space, mut sequence) in painted {
            if unkeyed.contains(&space) {
                continue;
            }
            // Most files paint in the order they list: nothing to sort.
            if !sequence.is_sorted_by_key(|(key, id, _)| (*key, *id)) {
                sequence.sort_unstable_by_key(|(key, id, _)| (*key, *id));
            }
            let ids: Vec<(EntityId, Painted)> =
                sequence.iter().map(|(_, id, kind)| (*id, *kind)).collect();
            let tiers = tiers_of(&ids);
            orders.extend(
                ids.into_iter()
                    .map(|(id, _)| id)
                    .zip(tiers)
                    .filter(|(_, tier)| *tier != 0),
            );
        }
        drawing.import_orders(orders);
    }

    /// Takes a record of another front end's.
    fn hand_over(&mut self, mut record: Record) -> Result<(), DxfError> {
        // A value carries what a file does: an escape for each character
        // its code page lacks — a DWG before R2007 writes them, as AutoCAD
        // does — read as the character, as the file's text is (#428).
        for (_, value) in &mut record.groups {
            if let std::borrow::Cow::Owned(decoded) = unescaped(value, read_as_character) {
                *value = decoded;
            }
        }
        match record.section {
            Section::Header => {
                for (code, value) in &record.groups {
                    self.header_variable(
                        &record.kind,
                        Group {
                            code: *code,
                            value: trimmed(value),
                            raw: value,
                            line: 0,
                        },
                    );
                }
            }
            // A class definition says nothing a drawing holds.
            Section::Classes => {}
            section => {
                let context = match section {
                    Section::Tables => RecordContext::Tables,
                    Section::Blocks => RecordContext::Blocks,
                    Section::Entities => RecordContext::Entities,
                    _ => RecordContext::Objects,
                };
                let kind = Group {
                    code: 0,
                    value: &record.kind,
                    raw: &record.kind,
                    line: 0,
                };
                let mut groups = record.groups.iter().map(|(code, value)| Group {
                    code: *code,
                    value: trimmed(value),
                    raw: value,
                    line: 0,
                });
                self.take_record(context, kind, || Ok(groups.next()))?;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Import, DxfError> {
        // The multileader styles first: the multileaders name them.
        self.read_mleader_styles()?;
        // The pictures before the blocks and entities whose images show
        // them (ADR-0042).
        let image_defs = self.image_defs();
        // The file's layers first: their linetypes may make rows that
        // entities then use.
        let mut layers: Vec<Layer> = Vec::with_capacity(self.tables.layers.len());
        for index in 0..self.tables.layers.len() {
            let (layer, reference) = self.tables.layers[index].clone();
            let linetype = self
                .tables
                .linetype(&reference)
                .unwrap_or(Linetype::CONTINUOUS);
            layers.push(Layer { linetype, ..layer });
        }

        // Block definitions first: a reference inside one resolves like
        // one in the drawing, against every block the file defined — so
        // the names stay in the table while each is built.
        let mut blocks: Vec<Block> = Vec::with_capacity(self.tables.blocks.len());
        for index in 0..self.tables.blocks.len() {
            let (entities, _) =
                attach_leader_notes(std::mem::take(&mut self.tables.blocks[index].entities));
            let records = entities
                .into_iter()
                .filter_map(|(entity, pending)| self.resolve(entity, pending))
                .map(|(entity, properties)| EntityRecord::new(entity, properties))
                .collect();
            let builder = &self.tables.blocks[index];
            blocks.push(Block::new(builder.name.clone(), builder.base, records));
        }

        let mut entities: Vec<(Entity, Properties, LayoutId)> =
            Vec::with_capacity(self.entities.len());
        // Each entity's handle to the ID it will have: the drawing gives
        // them 1, 2, … in the order they are listed, which a group's
        // members are named by (#214).
        let mut ids_by_handle: HashMap<String, EntityId> = HashMap::new();
        let (model, notes) = attach_leader_notes(std::mem::take(&mut self.entities));
        self.report.texts -= notes;
        for (entity, pending) in model {
            let handle = pending.handle.clone();
            if let Some((entity, properties)) = self.resolve(entity, pending) {
                if let Some(handle) = handle {
                    ids_by_handle.insert(handle, EntityId::from_raw(entities.len() as u64 + 1));
                }
                if matches!(entity, Entity::BlockRef(_)) {
                    self.report.block_references += 1;
                }
                entities.push((entity, properties, LayoutId::MODEL));
            }
        }
        // The layouts after the model, in tab order, take the IDs 1, 2, …;
        // each one's entities resolve like the model's (#191).
        let mut layouts = Vec::new();
        for (index, (layout, paper)) in self.layouts().into_iter().enumerate() {
            let space = LayoutId::from_raw(index as u32 + 1);
            let mut on_it = 0;
            let (paper, notes) = attach_leader_notes(paper);
            self.report.texts -= notes;
            for (entity, mut pending) in paper {
                let handle = pending.handle.clone();
                let losses = std::mem::take(&mut pending.losses);
                if let Some((entity, properties)) = self.resolve(entity, pending) {
                    for key in losses {
                        self.report.count_unsupported(key);
                    }
                    if let Some(handle) = handle {
                        ids_by_handle.insert(handle, EntityId::from_raw(entities.len() as u64 + 1));
                    }
                    if matches!(entity, Entity::BlockRef(_)) {
                        self.report.block_references += 1;
                    }
                    entities.push((entity, properties, space));
                    on_it += 1;
                }
            }
            if on_it > 0 || !layout.kept_entities.is_empty() {
                self.report.layouts.push(layout.name.clone());
            }
            layouts.push(layout);
        }
        // Layers made for entities come after the file's own.
        layers.extend(
            self.tables
                .layers
                .drain(layers.len()..)
                .map(|(layer, _)| Layer {
                    linetype: Linetype::CONTINUOUS,
                    ..layer
                }),
        );
        let linetypes = std::mem::take(&mut self.tables.linetypes);
        let text_styles = std::mem::take(&mut self.tables.text_styles);
        let dim_styles = std::mem::take(&mut self.tables.dim_styles);
        let mleader_styles = std::mem::take(&mut self.mleader_styles);

        let mut drawing = Drawing::assemble(DrawingParts {
            layers,
            linetypes,
            text_styles,
            dim_styles,
            mleader_styles,
            blocks,
            layouts,
            image_defs,
            entities,
        })
        .map_err(|error| DxfError::Tables(error.to_string()))?;
        for raw in std::mem::take(&mut self.group_records) {
            let group = self.group_of(&raw, &ids_by_handle);
            match group.map(|group| drawing.import_group(group)) {
                Some(Ok(_)) => self.report.groups += 1,
                Some(Err(_)) => self.report.count_unsupported(BAD_GROUP),
                None => self.report.count_unsupported(EMPTY_GROUP),
            }
        }
        let read = self.constraints(&ids_by_handle);
        let written = read.len();
        let added = drawing.import_constraints(read.into_iter().flatten());
        let kept = added.iter().filter(|added| added.is_ok()).count();
        self.report.constraints += kept;
        for _ in kept..written {
            self.report.count_unsupported(BAD_CONSTRAINT);
        }
        self.draw_order(&mut drawing, &ids_by_handle);
        // Named views (#235): the model's, or — flagged as paper (70, 1)
        // — the first layout's, the file not saying which.
        let paper = drawing
            .layouts()
            .iter()
            .map(|(id, _)| id)
            .find(|id| *id != LayoutId::MODEL)
            .unwrap_or(LayoutId::MODEL);
        for raw in std::mem::take(&mut self.views) {
            let groups = crate::spline::Groups(&raw);
            let real = |code: i32| {
                raw.iter()
                    .find(|(c, _)| *c == code)
                    .and_then(|(_, value)| value.trim().parse::<f64>().ok())
            };
            let name = raw
                .iter()
                .find(|(code, _)| *code == 2)
                .map(|(_, name)| name.trim().to_owned())
                .unwrap_or_default();
            let space = if groups.int(70).unwrap_or(0) & 1 != 0 {
                paper
            } else {
                LayoutId::MODEL
            };
            let view = cad_document::NamedView {
                name,
                space,
                center: Point2::new(real(10).unwrap_or(0.0), real(20).unwrap_or(0.0)),
                width: real(41).unwrap_or(0.0),
                height: real(40).unwrap_or(0.0),
            };
            match drawing.import_view(view) {
                Ok(_) => self.report.views += 1,
                Err(_) => self.report.count_unsupported(BAD_VIEW),
            }
        }
        for state in self.layer_states() {
            match drawing.import_layer_state(state) {
                Ok(_) => self.report.layer_states += 1,
                Err(_) => self.report.count_unsupported(BAD_LAYER_STATE),
            }
        }
        self.report.layers = drawing.layers().len() - 1;
        self.report.linetypes = drawing.linetypes().len() - 1;
        self.report.text_styles = drawing.text_styles().len() - 1;
        self.report.dim_styles = drawing.dim_styles().len() - 1;
        self.report.mleader_styles = drawing.mleader_styles().len() - 1;
        self.report.blocks = drawing.blocks().len() - 1;
        let deepest = drawing
            .blocks()
            .iter()
            .map(|(id, _)| drawing.blocks().nesting_depth(id))
            .max()
            .unwrap_or(0);
        if deepest > self.limits.max_nesting {
            self.report.count_unsupported(NESTING_TOO_DEEP);
        }
        self.report.created_layers = self.tables.created_layers;
        self.report.created_linetypes = self.tables.created_linetypes;
        self.report.created_text_styles = self.tables.created_text_styles;
        self.report.created_dim_styles = self.tables.created_dim_styles;

        // Settings the header names something for; what it names must be
        // usable, or the default stands.
        let current_layer = self
            .header
            .current_layer
            .as_deref()
            .and_then(|name| drawing.layers().find(name))
            .filter(|id| drawing.layers().get(*id).is_some_and(Layer::is_shown))
            .unwrap_or(LayerId::FIRST);
        let current_linetype = match &self.header.current_linetype {
            Some(LinetypeRef::ByBlock) => Linetype::ByBlock,
            Some(LinetypeRef::Named(name)) => drawing
                .linetypes()
                .find(name)
                .map_or(Linetype::ByLayer, Linetype::Named),
            Some(LinetypeRef::ByLayer) | None => Linetype::ByLayer,
        };
        let settings = DrawingSettings {
            current_layer,
            current_color: self.header.current_color.unwrap_or(Color::ByLayer),
            current_linetype,
            current_dim_style: self
                .header
                .current_dim_style
                .as_deref()
                .and_then(|name| drawing.dim_styles().find(name))
                .unwrap_or(DimStyleId::FIRST),
            current_text_style: self
                .header
                .current_text_style
                .as_deref()
                .and_then(|name| drawing.text_styles().find(name))
                .unwrap_or(TextStyleId::FIRST),
            current_lineweight: self
                .header
                .current_lineweight
                .unwrap_or(Lineweight::ByLayer),
            ltscale: self
                .header
                .ltscale
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .unwrap_or(DrawingSettings::DEFAULT_LTSCALE),
            unit: self.report.unit,
            point_style: self.point_style(),
            wipeout_frame: self.wipeout_frame.unwrap_or(true),
            image_frame: self.image_frame.unwrap_or(true),
            current_mleader_style: self
                .header
                .current_mleader_style
                .as_ref()
                .and_then(|handle| self.mleader_style_ids.get(handle))
                .copied()
                .unwrap_or(MLeaderStyleId::FIRST),
        };
        let drawing = drawing
            .with_settings(settings)
            .map_err(|error| DxfError::Tables(error.to_string()))?;
        Ok(Import {
            drawing,
            report: self.report,
        })
    }
}

/// What a LAYOUT says of the viewports on its paper, where none has a
/// number to say it (#631).
struct PaperView {
    /// The one the file names as the paper's own ([`OWN_VIEWPORT`]).
    own: Option<String>,
    /// The first, where its writer puts the paper's own ([`FIRST_VIEWPORT`]).
    first: Option<String>,
    /// The active one (331), in a DXF that numbers another sheet's own 1:
    /// the last worked in, a window as likely as the paper's own.
    active: Option<String>,
    /// The whole sheet, and its printable area.
    sheet: Aabb,
    printed: Aabb,
}

/// A viewport on a paper: its place among the paper's entities, itself, and
/// what its record says.
type OnPaper<'a> = (usize, ViewportEntity, &'a Pending);

/// The viewport of a handle.
fn of_handle<'a>(viewports: &'a [OnPaper<'a>], handle: &str) -> Option<&'a OnPaper<'a>> {
    viewports
        .iter()
        .find(|(.., pending)| pending.handle.as_deref() == Some(handle))
}

impl PaperView {
    /// Which of the viewports on the paper is where the paper's own is, no
    /// name saying it: the first, where the file's writer puts it there or,
    /// in a DXF that numbers one 1 on another sheet, where they are numbered
    /// 0, as on a sheet not on screen, and the layout names one of them as
    /// active. Where the file says neither, none is: a window may be the
    /// first on its sheet, and lie and look exactly as the paper's own does.
    ///
    /// It is so only when it lies over all of the paper, as the paper's own
    /// does.
    fn is_where_its_own_is<'a>(&self, viewports: &'a [OnPaper<'a>]) -> Option<&'a OnPaper<'a>> {
        let own = match (&self.first, &self.active) {
            (Some(first), _) => of_handle(viewports, first),
            (None, Some(active)) => of_handle(viewports, active)
                .and(viewports.first())
                .filter(|(.., pending)| pending.viewport_number == Some(0)),
            (None, None) => None,
        }?;
        self.covers_the_sheet(&own.1).then_some(own)
    }

    /// Whether a viewport covers the sheet: its centre where the paper is
    /// printed on, and its frame around the whole sheet, margins and all.
    /// Some writers lay their paper's own as the plotter holds the paper,
    /// not as the sheet is seen.
    fn covers_the_sheet(&self, viewport: &ViewportEntity) -> bool {
        let (sheet, printed) = (self.sheet, self.printed);
        let slack = LinearTolerance::DEFAULT.around(&sheet.corners()).value();
        let (low, centre, high) = (printed.min(), viewport.center, printed.max());
        let within = |low: f64, at: f64, high: f64| low + slack < at && at < high - slack;
        let centred = within(low.x, centre.x, high.x) && within(low.y, centre.y, high.y);
        let size = sheet.max() - sheet.min();
        let turned = sheet.min() + Vec2::new(size.y, size.x);
        let frame = viewport.frame().expanded(slack);
        centred
            && [sheet.max(), turned]
                .iter()
                .any(|corner| frame.contains(&Aabb::from_points(sheet.min(), *corner)))
    }
}

/// Whether a viewport looks as a paper's own does: it shows the paper at
/// itself, and has the status bit ours of windows alone have not.
fn looks_its_own(viewport: &ViewportEntity, status: Option<i64>) -> bool {
    shows_the_paper_at_itself(viewport) && status.is_some_and(|flags| flags & VIEWPORT_ENABLED != 0)
}

/// Whether a viewport shows the paper it is on where it is: the point at
/// its centre its own, at one to one.
fn shows_the_paper_at_itself(viewport: &ViewportEntity) -> bool {
    LinearTolerance::DEFAULT
        .around(&[viewport.center, viewport.view_center])
        .coincident(viewport.center, viewport.view_center)
        && ParametricTolerance::DEFAULT.eq(viewport.scale, 1.0)
}

/// Whether a LAYOUT is one a version of this program to 0.4.0 wrote for a
/// layout made in it: no plotter's name (2), margins of 7.5 and 20, and
/// limits from the origin, which no other program puts together.
fn an_earlier_versions_own(groups: &[RawGroup]) -> bool {
    const WROTE: [(i32, f64); 6] = [
        (40, 7.5),
        (41, 20.0),
        (42, 7.5),
        (43, 20.0),
        (10, 0.0),
        (20, 0.0),
    ];
    let first = |code: i32| {
        groups
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, value)| value.trim())
    };
    // As the writer put them, to the digit.
    first(2).is_none_or(str::is_empty)
        && WROTE
            .iter()
            .all(|(code, wrote)| first(*code).and_then(|v| v.parse().ok()) == Some(*wrote))
}

/// The groups of a LAYOUT with its paper where every program puts it
/// (ADR-0044): its origin at the printable area's corner. Our earlier
/// versions took the sheet's corner for it, and the rotation (73) for a
/// turn of the finished page. With no margins and no turn, the same sheet
/// lies where it did, and nothing on it moves.
fn placed_by_its_origin(mut groups: Vec<RawGroup>) -> Vec<RawGroup> {
    if an_earlier_versions_own(&groups) {
        for (code, value) in [
            (40, "0.0"),
            (41, "0.0"),
            (42, "0.0"),
            (43, "0.0"),
            (73, "0"),
        ] {
            if let Some(slot) = groups.iter_mut().find(|(c, _)| *c == code) {
                slot.1 = value.to_owned();
            }
        }
    }
    groups
}

#[derive(Clone, Copy, Debug)]
enum RecordContext {
    Entities,
    Blocks,
    Tables,
    /// The OBJECTS section: layouts to keep (#184).
    Objects,
}

/// The groups of one record that matter to this reader.
#[derive(Debug, Default)]
struct RecordBody {
    /// The groups of the object embedded in the record (101, #625), whose
    /// codes have meanings of their own.
    embedded: Vec<(i32, String)>,
    /// A DIMENSION's or a DIMSTYLE's extended data (1000 and up), in order.
    extended: Vec<(i32, String)>,
    /// Group 90 of an MTEXT: what is drawn behind it and round it, bit by
    /// bit.
    background: i64,
    /// Every group in order, kept only for a record whose groups mean
    /// different things where they stand: a HATCH (`crate::hatch`).
    raw: Option<Vec<(i32, String)>>,
    /// Every group 10 and 20 of the record, in order: one point for most
    /// entities, one per vertex for an LWPOLYLINE.
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Group 70: entity or table-row flags.
    flags: i64,
    /// Groups 210, 220, 230: the normal of the object's coordinate system
    /// (#391), when the file gives one.
    normal: [Option<f64>; 3],
    /// Group 42 of each vertex, in step with `xs`: the bulge of the polyline
    /// segment that starts there. Zero where the vertex has none.
    bulges: Vec<f64>,
    x0: Option<f64>,
    y0: Option<f64>,
    x1: Option<f64>,
    y1: Option<f64>,
    radius: Option<f64>,
    start_degrees: Option<f64>,
    end_degrees: Option<f64>,
    /// Group 2: the name of a table row or a block.
    name: Option<String>,
    name_is_reserved: bool,
    /// Group 3: a linetype's description.
    description: Option<String>,
    /// Group 8: the layer.
    layer: Option<String>,
    /// Group 62, as written: a layer's sign says whether it is off.
    color: Option<i64>,
    /// Group 420: a true colour, as `0x00RRGGBB`.
    true_color: Option<i64>,
    /// Group 6: the linetype, by name.
    linetype: Option<String>,
    /// Group 370, as written.
    lineweight: Option<i64>,
    /// Group 290 of a LAYER: 0 when what is on it is not plotted (#641).
    plotted: Option<i64>,
    /// Groups 49 of a linetype: dash, gap, dot lengths.
    elements: Vec<f64>,
    /// Any group 74 that is not zero: the linetype has text or shapes in it.
    has_shapes: bool,
    /// Group 1: a text's words, or the last piece of a paragraph's.
    text: Option<String>,
    /// Groups 3 of a paragraph: its words, 250 characters at a time.
    chunks: Vec<String>,
    /// Group 7: a text's style, by name.
    style: Option<String>,
    /// Group 41: a paragraph's width, or a reference's X scale.
    width: Option<f64>,
    /// Group 42 of a record with one point: a reference's Y scale, or a
    /// dimension style's extension-line offset.
    scale_y: Option<f64>,
    /// Groups 13–16 (and 23–26) of a dimension: its further points.
    x13: Option<f64>,
    y13: Option<f64>,
    x14: Option<f64>,
    y14: Option<f64>,
    x15: Option<f64>,
    y15: Option<f64>,
    x16: Option<f64>,
    y16: Option<f64>,
    /// Group 53 of a dimension: its text's turn, in degrees.
    text_rotation: Option<f64>,
    /// Groups 44, 140, 147, 271 of a dimension style: extension overshoot,
    /// text height, text gap, decimals.
    dim_overshoot: Option<f64>,
    dim_text_height: Option<f64>,
    dim_gap: Option<f64>,
    dim_linear_factor: Option<f64>,
    dim_decimals: Option<i64>,
    /// Group 69 of a dimension style: the fill behind its text, DIMTFILL.
    dim_text_fill: Option<i64>,
    /// Group 43: an LWPOLYLINE's constant width, which is dropped; a
    /// reference's Z scale, which a plane does without.
    /// Group 5 and group 340 (#205): the record's handle, and a LEADER's
    /// note.
    handle: Option<String>,
    annotation: Option<String>,
    constant_width: Option<f64>,
    /// Groups 40 and 41 of each vertex (#204), in step with `xs`: the
    /// widths the segment that starts there has at its start and its end.
    widths: Vec<Widths>,
    /// Group 66: vertices follow a POLYLINE, attributes an INSERT.
    follow: bool,
    /// Groups 71, 72, 73: attachment, and horizontal and vertical
    /// justification, which is an attribute's 74 (#635).
    attachment: Option<i64>,
    halign: Option<i64>,
    valign: Option<i64>,
    has_dropped_properties: bool,
    /// Group 52 of a DIMENSION: the angle of its extension lines from the
    /// dimension line, degrees.
    oblique: Option<f64>,
    /// Group 67: the record is in paper space (#191).
    paper: bool,
    /// A VIEWPORT's view (#192): the model point at its centre (12, 22),
    /// the height of its view (45), and whether it is on (68).
    view_center_x: Option<f64>,
    view_center_y: Option<f64>,
    view_height: Option<f64>,
    /// A VIEWPORT's view target (17, 27), and whether it has frozen layers (331).
    view_target_x: Option<f64>,
    view_target_y: Option<f64>,
    frozen_layers: bool,
    status: Option<i64>,
    viewport_number: Option<i64>,
    viewport_flags: Option<i64>,
}

impl RecordBody {
    /// Which way the object's coordinate system faces (#391): up when its
    /// normal is not given, or has no length to point any way.
    fn facing(&self) -> Facing {
        let [x, y, z] = self.normal.map(|value| value.unwrap_or(0.0));
        let z = if self.normal.iter().all(Option::is_none) {
            1.0
        } else {
            z
        };
        let length = (x * x + y * y + z * z).sqrt();
        if !length.is_finite() || length == 0.0 {
            return Facing::Up;
        }
        // In the plane's own terms: a normal whose slope out of the vertical
        // is within the angular tolerance is vertical.
        let tilted = !cad_core::tolerance::AngularTolerance::DEFAULT.is_zero(x.hypot(y) / length);
        match (tilted, z > 0.0) {
            (true, _) => Facing::Tilted,
            (false, true) => Facing::Up,
            (false, false) => Facing::Down,
        }
    }

    /// A VIEWPORT (#192): its frame — centre (10, 20), width (40), height
    /// (41) — the model point at its centre (12, 22), the height of its
    /// view (45), and whether it is on (68, positive). `None` for a frame
    /// or a view with no height.
    fn viewport(&self, at: usize) -> Result<Option<ViewportEntity>, DxfError> {
        let need = |value, group| required(value, at, "VIEWPORT", group);
        let center = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let width = need(self.radius, 40)?;
        let height = need(self.width, 41)?;
        let view_center = Point2::new(
            self.view_center_x.unwrap_or(0.0),
            self.view_center_y.unwrap_or(0.0),
        );
        let view_height = self.view_height.unwrap_or(height);
        let mut viewport =
            ViewportEntity::new(center, width, height, view_center, height / view_height);
        viewport.on = self.status.is_none_or(|status| status > 0);
        Ok(
            (width > 0.0 && height > 0.0 && view_height > 0.0 && viewport.check().is_ok())
                .then_some(viewport),
        )
    }

    /// What a VIEWPORT carries that the window does not hold (#642): each
    /// is reported under its own key. Zero — the default — loses nothing.
    fn viewport_losses(&self) -> Vec<&'static str> {
        let mut lost = Vec::new();
        if self.end_degrees.is_some_and(|twist| twist != 0.0) {
            lost.push(VIEWPORT_TWISTED);
        }
        if [self.view_target_x, self.view_target_y]
            .iter()
            .any(|target| target.is_some_and(|value| value != 0.0))
        {
            lost.push(VIEWPORT_TARGET);
        }
        if self.frozen_layers {
            lost.push(VIEWPORT_FROZEN_LAYERS);
        }
        // In a VIEWPORT, group 340 is the clipping boundary and nothing else.
        // A handle of 0 refers to nothing: no clipping, no frozen layer.
        let clipped = self
            .annotation
            .as_deref()
            .is_some_and(|handle| handle != "0");
        if clipped {
            lost.push(VIEWPORT_CLIPPED);
        }
        lost
    }

    fn absorb(&mut self, group: Group<'_>) -> Result<(), DxfError> {
        match group.code {
            10 => {
                let x = real(group)?;
                self.x0.get_or_insert(x);
                self.xs.push(x);
                self.bulges.push(0.0);
                self.widths.push([None, None]);
            }
            20 => {
                let y = real(group)?;
                self.y0.get_or_insert(y);
                self.ys.push(y);
            }
            // A bulge belongs to the vertex whose coordinates precede it.
            42 => {
                let bulge = real(group)?;
                self.scale_y = Some(bulge);
                if let Some(last) = self.bulges.last_mut() {
                    *last = bulge;
                }
            }
            43 => self.constant_width = Some(real(group)?),
            44 => self.dim_overshoot = Some(real(group)?),
            140 => self.dim_text_height = Some(real(group)?),
            147 => self.dim_gap = Some(real(group)?),
            144 => self.dim_linear_factor = Some(real(group)?),
            271 => self.dim_decimals = group.value.parse().ok(),
            66 => self.follow = group.value.trim() != "0",
            70 => self.flags = group.value.parse().unwrap_or(0),
            210 => self.normal[0] = Some(real(group)?),
            220 => self.normal[1] = Some(real(group)?),
            230 => self.normal[2] = Some(real(group)?),
            11 => self.x1 = Some(real(group)?),
            21 => self.y1 = Some(real(group)?),
            13 => self.x13 = Some(real(group)?),
            23 => self.y13 = Some(real(group)?),
            14 => self.x14 = Some(real(group)?),
            24 => self.y14 = Some(real(group)?),
            15 => self.x15 = Some(real(group)?),
            25 => self.y15 = Some(real(group)?),
            16 => self.x16 = Some(real(group)?),
            26 => self.y16 = Some(real(group)?),
            52 => self.oblique = group.value.parse().ok(),
            53 => self.text_rotation = Some(real(group)?),
            40 => {
                let value = real(group)?;
                self.radius = Some(value);
                if let Some([start, _]) = self.widths.last_mut() {
                    *start = Some(value);
                }
            }
            50 => self.start_degrees = Some(real(group)?),
            51 => self.end_degrees = Some(real(group)?),
            2 => {
                self.name = Some(group.value.to_owned());
                self.name_is_reserved = is_structural_block(group.value);
            }
            3 => {
                self.description = Some(group.value.to_owned());
                self.chunks.push(group.raw.to_owned());
            }
            1 => self.text = Some(group.raw.to_owned()),
            7 => self.style = Some(group.value.to_owned()),
            41 => {
                let value = real(group)?;
                self.width = Some(value);
                if let Some([_, end]) = self.widths.last_mut() {
                    *end = Some(value);
                }
            }
            71 => self.attachment = group.value.parse().ok(),
            72 => self.halign = group.value.parse().ok(),
            73 => self.valign = group.value.parse().ok(),
            8 => self.layer = Some(group.value.to_owned()),
            6 => self.linetype = Some(group.value.to_owned()),
            // A colour or lineweight that is not one is dropped.
            62 => match group.value.parse::<i64>() {
                Ok(code) if color_from_dxf(code).is_some() => self.color = Some(code),
                _ => self.has_dropped_properties = true,
            },
            370 => match group.value.parse::<i64>() {
                Ok(code) if lineweight_from_dxf(code).is_some() => self.lineweight = Some(code),
                _ => self.has_dropped_properties = true,
            },
            67 => self.paper = group.value.trim() == "1",
            5 => self.handle = Some(group.value.trim().to_uppercase()),
            340 => self.annotation = Some(group.value.trim().to_uppercase()),
            12 => self.view_center_x = Some(real(group)?),
            22 => self.view_center_y = Some(real(group)?),
            45 => self.view_height = Some(real(group)?),
            17 => self.view_target_x = Some(real(group)?),
            27 => self.view_target_y = Some(real(group)?),
            331 => self.frozen_layers |= group.value.trim() != "0",
            290 => self.plotted = group.value.parse().ok(),
            68 => self.status = group.value.trim().parse().ok(),
            // DIMTFILL in a DIMSTYLE, a VIEWPORT's number in one.
            69 => {
                self.viewport_number = group.value.trim().parse().ok();
                self.dim_text_fill = self.viewport_number;
            }
            90 => self.viewport_flags = group.value.trim().parse().ok(),
            420 => self.true_color = group.value.parse::<i64>().ok(),
            49 => self.elements.push(real(group)?),
            74 => self.has_shapes |= group.value.parse::<i64>().unwrap_or(0) != 0,
            // A linetype scale of the entity's own: dropped. Exactly one is
            // no scale at all.
            #[allow(clippy::float_cmp)]
            48 => self.has_dropped_properties |= real(group)? != 1.0,
            // Thickness, and elevation — a lightweight polyline's too (38,
            // #398): a 2D drawing keeps neither. Zero is the default and
            // loses nothing.
            30 | 31 | 38 | 39 => self.has_dropped_properties |= real(group)? != 0.0,
            // Its transparency (#646): the high byte says whose — 0 the
            // layer's, 1 the reference's it is in, 2 or 3 its own — and the
            // low one how much covers, 255 being all.
            440 => {
                let value: i64 = group.value.parse().unwrap_or(0);
                self.has_dropped_properties |= value >> 24 >= 2 && value & 0xff != 255;
            }
            // Invisible (60, #398): the drawing shows what it holds, so an
            // invisible object comes in visible, and the file is lossy.
            60 => self.has_dropped_properties |= group.value.trim() != "0",
            _ => {}
        }
        Ok(())
    }

    /// The colour the record states, and whether a true colour was dropped
    /// for it: the drawing holds the index palette, so a true colour
    /// becomes the nearest index. The group 62 beside a true colour is not
    /// trusted: some writers put the nearest index there, others a default.
    fn colour(&self) -> (Option<Color>, bool) {
        match self.true_color {
            None => (self.color.and_then(color_from_dxf), false),
            Some(rgb) => {
                let [_, r, g, b] = (rgb as u32).to_be_bytes();
                (Some(Color::Index(nearest_index([r, g, b]))), true)
            }
        }
    }

    /// The entity's properties, as names where the tables are needed.
    fn pending(&self) -> Pending {
        let (color, true_colour_dropped) = self.colour();
        Pending {
            handle: self.handle.clone(),
            annotation: self.annotation.clone(),
            viewport_number: self.viewport_number,
            viewport_flags: self.viewport_flags,
            image_def: None,
            layer: self.layer.clone().unwrap_or_else(|| Layer::ZERO.to_owned()),
            color: color.unwrap_or(Color::ByLayer),
            linetype: self
                .linetype
                .as_deref()
                .map_or(LinetypeRef::ByLayer, LinetypeRef::from_dxf),
            lineweight: self
                .lineweight
                .and_then(lineweight_from_dxf)
                .unwrap_or(Lineweight::ByLayer),
            style: self.style.clone(),
            dim_style: None,
            block: None,
            mleader_style: None,
            mleader_sizes: crate::mleader::Sizes::default(),
            dropped: self.has_dropped_properties || true_colour_dropped,
            paper: self.paper,
            losses: Vec::new(),
        }
    }

    /// A TEXT: its words at its height. Left, centre, and right
    /// justification along the baseline are what the drawing holds; the
    /// vertical justifications are placed by moving the baseline, so the
    /// words land where they were; aligned and fit text — stretched to a
    /// second point — is read as left text at its first point, and the
    /// stretch is dropped. Whether anything was dropped is the second value.
    fn text(&self, at: usize) -> Result<Option<(TextEntity, Point2, bool)>, DxfError> {
        let need = |value, group| required(value, at, "TEXT", group);
        let first = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let height = need(self.radius, 40)?;
        // A text's height is positive (#419): none is invalid.
        if !height.is_finite() || height <= 0.0 {
            return Ok(None);
        }
        let (content, mut dropped) = plain_line(self.text.as_deref().unwrap_or(""));
        let rotation = self.start_degrees.unwrap_or(0.0).to_radians();
        let (halign, valign) = (self.halign.unwrap_or(0), self.valign.unwrap_or(0));
        let alignment = match (self.x1, self.y1) {
            (Some(x), Some(y)) => Point2::new(x, y),
            _ => first,
        };
        // Middle (4) is centred both ways. Aligned (3) and fit (5) stretch
        // the text between the two points: not held.
        let justification = match halign {
            1 | 4 => Justification::Center,
            2 => Justification::Right,
            3 | 5 => {
                dropped = true;
                Justification::Left
            }
            _ => Justification::Left,
        };
        // Fit and aligned text is read at its first point; the rest at the
        // alignment point when there is one.
        let placed = (halign != 0 || valign != 0) && !matches!(halign, 3 | 5);
        let anchor = if placed { alignment } else { first };
        let up = cad_core::Vec2::new(-rotation.sin(), rotation.cos());
        // The vertical justification says where the anchor is on the text:
        // the baseline moves so that it is.
        let drop = match (halign, valign) {
            (4, _) | (_, 2) => 0.5 * height,
            (_, 3) => height,
            // Bottom: the anchor is the descent below the baseline.
            (_, 1) => -TextEntity::new(first, height, rotation, "").frame().descent,
            _ => 0.0,
        };
        let insertion = anchor - up * drop;
        let mut text =
            TextEntity::new(insertion, height, rotation, content).justified(justification);
        // Its own width factor (41) and oblique angle (51, degrees), when
        // a text can be drawn by them (#221).
        if let Some(width) = self.width {
            if width.is_finite() && (0.01..=100.0).contains(&width) {
                text.width_factor = width;
            } else {
                dropped = true;
            }
        }
        if let Some(degrees) = self.end_degrees {
            let oblique = signed_degrees(degrees).to_radians();
            if oblique.is_finite() && oblique.abs() <= TextStyle::MAX_OBLIQUE {
                text.oblique = oblique;
            } else {
                dropped = true;
            }
        }
        Ok(Some((text, anchor, dropped)))
    }

    /// An MTEXT: its words, in pieces, with the formatting taken out; its
    /// top left worked out from whichever of the nine attachment points the
    /// insertion is. The second value says whether formatting was dropped.
    fn mtext(&self, at: usize) -> Result<Option<(MTextEntity, bool)>, DxfError> {
        let need = |value, group| required(value, at, "MTEXT", group);
        let insertion = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let height = need(self.radius, 40)?;
        // A text's height is positive (#419): none is invalid.
        if !height.is_finite() || height <= 0.0 {
            return Ok(None);
        }
        let mut raw = self.chunks.concat();
        raw.push_str(self.text.as_deref().unwrap_or(""));
        let (content, dropped) = plain_mtext(&raw);
        // The direction may be given as a vector (11, 21) instead of an angle.
        let rotation = match (self.start_degrees, self.x1, self.y1) {
            // A rotation is about the object's own X axis, which runs the
            // other way when its system faces down (#391).
            (Some(degrees), ..) if self.facing() == Facing::Down => {
                std::f64::consts::PI - degrees.to_radians()
            }
            (Some(degrees), ..) => degrees.to_radians(),
            (None, Some(x), Some(y)) if x != 0.0 || y != 0.0 => y.atan2(x),
            _ => 0.0,
        };
        let width = self.width.unwrap_or(0.0).max(0.0);
        let mut text = MTextEntity::new(insertion, width, height, rotation, content);
        // Attachment points: 1 2 3 across the top, 4 5 6 the middle, 7 8 9
        // the bottom; the insertion is that point of the box.
        let attachment = self.attachment.unwrap_or(1).clamp(1, 9);
        let frame = text.frame();
        let cap_depth = (text.insertion - frame.start).dot(frame.up);
        let across = match (attachment - 1) % 3 {
            1 => 0.5 * frame.width,
            2 => frame.width,
            _ => 0.0,
        };
        let down = match (attachment - 1) / 3 {
            1 => 0.5 * cap_depth,
            2 => cap_depth,
            _ => 0.0,
        };
        text.insertion = insertion - frame.along * across + frame.up * down;
        Ok(Some((text, dropped)))
    }

    /// Whether an MTEXT's embedded object sets it in more columns than one:
    /// a kind of columns (71), and their number (72) — or, where that is 0,
    /// as it is for columns that find their own height, a width of them
    /// all (42) with room for a second beside the first and the gap (44, 45).
    fn embedded_columns(&self) -> bool {
        let groups = crate::spline::Groups(&self.embedded);
        let number = |code| groups.real(code).unwrap_or(0.0);
        match (groups.int(71).unwrap_or(0), groups.int(72).unwrap_or(0)) {
            (0, _) => false,
            (_, 0) => number(42) > number(44) + number(45),
            (_, count) => count > 1,
        }
    }

    /// The words of an attribute's embedded paragraph, with their codes: in
    /// pieces (3, then 1), as an MTEXT's own.
    fn embedded_words(&self) -> String {
        let pieces = self
            .embedded
            .iter()
            .filter(|(code, _)| matches!(code, 1 | 3));
        pieces.map(|(_, piece)| piece.as_str()).collect()
    }

    /// A POINT (#198): its place (10, 20).
    fn point(&self, at: usize) -> Result<PointEntity, DxfError> {
        let need = |value, group| required(value, at, "POINT", group);
        Ok(PointEntity::new(Point2::new(
            need(self.x0, 10)?,
            need(self.y0, 20)?,
        )))
    }

    fn line(&self, at: usize) -> Result<LineEntity, DxfError> {
        let need = |value, group| required(value, at, "LINE", group);
        Ok(LineEntity::new(
            Point2::new(need(self.x0, 10)?, need(self.y0, 20)?),
            Point2::new(need(self.x1, 11)?, need(self.y1, 21)?),
        ))
    }

    /// Every point of the record. Each X must have its Y.
    fn points(&self, at: usize, entity: &'static str) -> Result<Vec<Point2>, DxfError> {
        if self.ys.len() < self.xs.len() {
            return Err(DxfError::MissingCoordinate {
                line: at,
                entity,
                group: 20,
            });
        }
        if self.xs.len() < self.ys.len() {
            return Err(DxfError::MissingCoordinate {
                line: at,
                entity,
                group: 10,
            });
        }
        Ok(self
            .xs
            .iter()
            .zip(&self.ys)
            .map(|(x, y)| Point2::new(*x, *y))
            .collect())
    }

    /// `None` for a circle the drawing cannot hold: a radius that is not positive.
    fn circle(&self, at: usize) -> Result<Option<CircleEntity>, DxfError> {
        let need = |value, group| required(value, at, "CIRCLE", group);
        let center = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let radius = need(self.radius, 40)?;
        Ok((radius > 0.0).then(|| CircleEntity::new(center, radius)))
    }

    /// An ELLIPSE (#181): centre (10, 20), the major axis's end relative
    /// to it (11, 21), the minor axis as a ratio (40), and the start and
    /// end parameters (41, 42), radians, 0 and 2π for a whole one. One
    /// with no axis, or a ratio outside (0, 1], is not an ellipse.
    fn ellipse(&self, at: usize) -> Result<Option<EllipseEntity>, DxfError> {
        let need = |value, group| required(value, at, "ELLIPSE", group);
        let center = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let major = Vec2::new(need(self.x1, 11)?, need(self.y1, 21)?);
        let ratio = need(self.radius, 40)?;
        let start = self.width.unwrap_or(0.0);
        let end = self.scale_y.unwrap_or(std::f64::consts::TAU);
        let ellipse = EllipseEntity::arc(center, major, ratio, start, end);
        Ok(ellipse.ellipse().is_valid().then_some(ellipse))
    }

    /// DXF arcs run counter-clockwise from group 50 to group 51, in degrees.
    fn arc(&self, at: usize) -> Result<Option<ArcEntity>, DxfError> {
        let need = |value, group| required(value, at, "ARC", group);
        let center = Point2::new(need(self.x0, 10)?, need(self.y0, 20)?);
        let radius = need(self.radius, 40)?;
        let start = need(self.start_degrees, 50)?.to_radians();
        let end = need(self.end_degrees, 51)?.to_radians();
        Ok((radius > 0.0).then(|| ArcEntity::new(center, radius, start, end)))
    }
}

fn required(
    value: Option<f64>,
    line: usize,
    entity: &'static str,
    group: i32,
) -> Result<f64, DxfError> {
    value.ok_or(DxfError::MissingCoordinate {
        line,
        entity,
        group,
    })
}

/// A paper-space block: `*Paper_Space`, `*Paper_Space0`, … or the R12
/// spelling `$PAPER_SPACE`.
fn is_paper_space(name: &str) -> bool {
    let upper = name.to_uppercase();
    upper.starts_with("*PAPER_SPACE") || upper == "$PAPER_SPACE"
}

/// The paper block of the active layout, where an entity flagged as paper
/// in the ENTITIES section belongs: `*Paper_Space` itself, not the
/// numbered ones.
fn is_active_paper_space(name: &str) -> bool {
    let upper = name.to_uppercase();
    upper == "*PAPER_SPACE" || upper == "$PAPER_SPACE"
}

/// Block names that are part of the file's structure rather than user
/// content: `*Model_Space`, `*Paper_Space`, anonymous `*…` blocks, and the
/// `$MODEL_SPACE` / `$PAPER_SPACE` spelling used by R12 writers.
fn is_structural_block(name: &str) -> bool {
    name.starts_with('*')
        || name.eq_ignore_ascii_case("$MODEL_SPACE")
        || name.eq_ignore_ascii_case("$PAPER_SPACE")
}

fn real(group: Group<'_>) -> Result<f64, DxfError> {
    match group.value.parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err(DxfError::InvalidNumber {
            line: group.line + 1,
            group: group.code,
        }),
    }
}

/// A report-safe type name: bounded length, printable ASCII only.
fn kind_name(kind: &str) -> String {
    let clean: String = kind
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(MAX_KIND_LENGTH)
        .collect();
    if clean.is_empty() {
        "(unnamed)".to_owned()
    } else {
        clean.to_ascii_uppercase()
    }
}

/// One of our constraints from its XRECORD's groups (#271).
fn constraint_of(
    raw: &[RawGroup],
    ids_by_handle: &HashMap<String, EntityId>,
) -> Option<Constraint> {
    let start = raw
        .iter()
        .position(|(code, value)| *code == 100 && value.trim() == "AcDbXrecord")
        .map_or(raw.len(), |at| at + 1);
    let mut word = None;
    let mut name = String::new();
    let mut code70 = None;
    let mut value = None;
    let (mut fix_x, mut fix_y, mut place_x, mut place_y) = (None, None, None, None);
    let mut references: Vec<Reference> = Vec::new();
    let mut entity: Option<EntityId> = None;
    let mut part_kind: Option<i64> = None;
    let real = |text: &str| text.trim().parse::<f64>().ok();
    let int = |text: &str| text.trim().parse::<i64>().ok();
    // A reference is complete at its part (71) and, for a vertex or a
    // segment, its index (91).
    let mut finish = |entity: &mut Option<EntityId>, kind: &mut Option<i64>, index: Option<i64>| {
        let (Some(id), Some(k)) = (entity.take(), kind.take()) else {
            return false;
        };
        let index = index.and_then(|i| u32::try_from(i).ok());
        let part = match (k, index) {
            (0, _) => Part::Start,
            (1, _) => Part::End,
            (2, _) => Part::Center,
            (3, Some(n)) => Part::Vertex(n),
            (4, _) => Part::Point,
            (5, _) => Part::Edge,
            (6, Some(n)) => Part::Segment(n),
            _ => return false,
        };
        references.push(Reference::new(id, part));
        true
    };
    for (code, text) in &raw[start..] {
        match code {
            1 => word = Some(text.trim().to_owned()),
            2 => name = text.trim().to_owned(),
            70 => code70 = int(text),
            40 => value = real(text),
            10 => fix_x = real(text),
            20 => fix_y = real(text),
            11 => place_x = real(text),
            21 => place_y = real(text),
            // A new reference while the last is unfinished: malformed.
            340 if entity.is_some() || part_kind.is_some() => return None,
            340 => entity = Some(*ids_by_handle.get(&text.trim().to_uppercase())?),
            71 => {
                part_kind = int(text);
                // A part with no index ends its reference here.
                if !matches!(part_kind, Some(3 | 6)) && !finish(&mut entity, &mut part_kind, None) {
                    return None;
                }
            }
            91 if !finish(&mut entity, &mut part_kind, int(text)) => return None,
            _ => {}
        }
    }
    if entity.is_some() || part_kind.is_some() {
        return None;
    }
    let touch = |code: Option<i64>| match code {
        Some(1) => Some(Touch::Right),
        Some(2) => Some(Touch::Outside),
        Some(3) => Some(Touch::FirstInside),
        Some(4) => Some(Touch::SecondInside),
        Some(0) => Some(Touch::Left),
        _ => None,
    };
    let kind = match word?.as_str() {
        "Coincident" => Kind::Coincident,
        "Collinear" => Kind::Collinear,
        "Concentric" => Kind::Concentric,
        "Fix" => Kind::Fix {
            at: Point2::new(fix_x?, fix_y?),
        },
        "Parallel" => Kind::Parallel,
        "Perpendicular" => Kind::Perpendicular,
        "Horizontal" => Kind::Horizontal,
        "Vertical" => Kind::Vertical,
        "Tangent" => Kind::Tangent {
            touch: touch(code70)?,
        },
        "Symmetric" => Kind::Symmetric,
        "Equal" => Kind::Equal,
        "Distance" => Kind::Distance {
            axis: match code70? {
                0 => Axis::Horizontal,
                1 => Axis::Vertical,
                2 => Axis::Aligned,
                _ => return None,
            },
            value: value?,
        },
        "Angle" => Kind::Angle { value: value? },
        "Radius" => Kind::Radius { value: value? },
        "Diameter" => Kind::Diameter { value: value? },
        _ => return None,
    };
    let mut constraint = Constraint {
        kind,
        references,
        name,
        place: None,
    };
    if let (Some(x), Some(y)) = (place_x, place_y) {
        constraint = constraint.placed(Point2::new(x, y));
    }
    Some(constraint)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::export;

    /// Builds a file from `code value` pairs, one group per pair.
    fn dxf(groups: &[(i32, &str)]) -> String {
        groups
            .iter()
            .map(|(code, value)| format!("{code:>3}\n{value}\n"))
            .collect()
    }

    fn entities(body: &[(i32, &str)]) -> String {
        let mut groups = vec![(0, "SECTION"), (2, "ENTITIES")];
        groups.extend_from_slice(body);
        groups.extend_from_slice(&[(0, "ENDSEC"), (0, "EOF")]);
        dxf(&groups)
    }

    /// #419: a text's height is positive. A TEXT, an ATTDEF, or an MTEXT
    /// whose height (40) is zero or less is invalid geometry, as a circle
    /// with no radius is: not imported, and counted.
    #[test]
    fn a_text_with_no_height_is_invalid() {
        for height in ["-2.5", "0"] {
            let text = entities(&[
                (0, "TEXT"),
                (8, "0"),
                (10, "0"),
                (20, "0"),
                (40, height),
                (1, "words"),
                (0, "ATTDEF"),
                (8, "0"),
                (10, "0"),
                (20, "0"),
                (40, height),
                (1, "default"),
                (2, "TAG"),
                (0, "MTEXT"),
                (8, "0"),
                (10, "0"),
                (20, "0"),
                (40, height),
                (1, "paragraph"),
                (0, "TEXT"),
                (8, "0"),
                (10, "0"),
                (20, "0"),
                (40, "2.5"),
                (1, "kept"),
            ]);
            let imported = import(text.as_bytes()).unwrap();
            assert_eq!(
                imported.report.unsupported.get(INVALID),
                Some(&3),
                "{height}"
            );
            let kept: Vec<&Entity> = imported.drawing.entities().map(|(_, e)| e).collect();
            assert!(
                matches!(kept.as_slice(), [Entity::Text(text)] if text.content == "kept"),
                "{kept:?}"
            );
            assert_eq!(imported.report.with_dropped_properties, 0);
        }
    }

    /// #418: a drafter's dimension text is decoded — `<>` the measured
    /// value as the style shows it, `%%c` the diameter sign, `\X` the
    /// break under the dimension line run into one line — and written
    /// back as it was read.
    #[test]
    fn a_dimension_text_override_is_decoded_and_its_value_stands_in_for_angle_brackets() {
        let shown = |words: &str| {
            let text = entities(&[
                (0, "DIMENSION"),
                (8, "0"),
                (10, "0"),
                (20, "10"),
                (70, "0"),
                (1, words),
                (13, "0"),
                (23, "0"),
                (14, "100"),
                (24, "0"),
                (50, "0"),
            ]);
            let imported = import(text.as_bytes()).unwrap();
            let drawing = &imported.drawing;
            let (_, entity) = drawing.entities().next().expect("a dimension");
            let Entity::Dimension(dimension) = entity else {
                panic!("{entity:?}");
            };
            let style = drawing.dim_styles().get(dimension.style).unwrap();
            let again = import(export(drawing).as_bytes()).unwrap();
            let (_, back) = again.drawing.entities().next().unwrap();
            assert_eq!(back, entity, "{words} is written back as read");
            (dimension.content(style), imported.report.formatting_dropped)
        };
        assert_eq!(shown("2X <> TYP"), ("2X 100.00 TYP".to_owned(), 0));
        assert_eq!(shown("%%c<>"), ("Ø100.00".to_owned(), 0));
        assert_eq!(shown("<>\\XTYP"), ("100.00 TYP".to_owned(), 1));
        assert_eq!(shown("{\\H2;BIG} <>"), ("BIG 100.00".to_owned(), 1));
        assert_eq!(shown("a \\\\ b"), ("a \\ b".to_owned(), 0));
        assert_eq!(shown("<>"), ("100.00".to_owned(), 0));
        // #643: nothing but spaces is no text; nothing at all is the value.
        assert_eq!(shown(" "), (String::new(), 0));
        assert_eq!(shown("   "), (String::new(), 0));
        assert_eq!(shown(""), ("100.00".to_owned(), 0));
    }

    const LINE_0_0_TO_10_5: [(i32, &str); 6] = [
        (0, "LINE"),
        (8, "0"),
        (10, "0.0"),
        (20, "0.0"),
        (11, "10.0"),
        (21, "5.0"),
    ];

    fn lines_of(import: &Import) -> Vec<LineEntity> {
        import
            .drawing
            .entities()
            .filter_map(|(_, entity)| entity.as_line().copied())
            .collect()
    }

    /// Every imported entity, in file order.
    fn entities_of(import: &Import) -> Vec<Entity> {
        let mut entities: Vec<_> = import
            .drawing
            .entities()
            .map(|(id, entity)| (id, entity.clone()))
            .collect();
        entities.sort_by_key(|(id, _)| *id);
        entities.into_iter().map(|(_, entity)| entity).collect()
    }

    fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> LineEntity {
        LineEntity::new(Point2::new(x0, y0), Point2::new(x1, y1))
    }

    #[test]
    fn imports_a_line() {
        let import = import(entities(&LINE_0_0_TO_10_5).as_bytes()).unwrap();
        assert_eq!(lines_of(&import), vec![line(0.0, 0.0, 10.0, 5.0)]);
        assert_eq!(
            import.report,
            ImportReport {
                lines: 1,
                ..Default::default()
            }
        );
        assert!(!import.report.has_unsupported_content());
    }

    #[test]
    fn import_starts_a_fresh_drawing_with_no_history() {
        let import = import(entities(&LINE_0_0_TO_10_5).as_bytes()).unwrap();
        assert!(!import.drawing.can_undo());
        assert_eq!(import.drawing.len(), 1);
    }

    #[test]
    fn tolerates_crlf_padding_exponents_and_missing_sections() {
        let text = "  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n 10\r\n  1.0E+1\r\n 20\r\n-2.5e0\r\n 11\r\n 3\r\n 21\r\n.5\r\n  0\r\nENDSEC\r\n  0\r\nEOF\r\n";
        let import = import(text.as_bytes()).unwrap();
        assert_eq!(lines_of(&import), vec![line(10.0, -2.5, 3.0, 0.5)]);
    }

    #[test]
    fn a_file_with_no_entities_section_is_an_empty_drawing() {
        let import = import(
            dxf(&[
                (0, "SECTION"),
                (2, "HEADER"),
                (9, "$ACADVER"),
                (1, "AC1027"),
                (0, "ENDSEC"),
                (0, "EOF"),
            ])
            .as_bytes(),
        )
        .unwrap();
        assert!(import.drawing.is_empty());
    }

    // ── the drawing unit (#113) ──

    fn with_header(header: &[(i32, &str)]) -> String {
        let mut groups = vec![(0, "SECTION"), (2, "HEADER")];
        groups.extend_from_slice(header);
        groups.extend_from_slice(&[
            (0, "ENDSEC"),
            (0, "SECTION"),
            (2, "ENTITIES"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "25"),
            (21, "0"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]);
        dxf(&groups)
    }

    #[test]
    fn the_drawing_unit_is_read_from_the_header() {
        use LengthUnit::{Centimetres, Feet, Inches, Metres, Millimetres};
        for (code, unit) in [
            ("1", Inches),
            ("2", Feet),
            ("4", Millimetres),
            ("5", Centimetres),
            ("     6", Metres),
        ] {
            let text = with_header(&[(9, "$ACADVER"), (1, "AC1015"), (9, "$INSUNITS"), (70, code)]);
            let import = import(text.as_bytes()).unwrap();
            assert_eq!(import.drawing.unit(), Some(unit), "code {code}");
            assert_eq!(import.report.unit, Some(unit));
            assert!(!import.report.has_unsupported_content());
            assert_eq!(
                import.report.summary(),
                vec![
                    "Imported 1 line.".to_owned(),
                    format!("Drawing unit: {}.", unit.name())
                ]
            );
            assert!(!import.drawing.can_undo(), "no history");
        }
    }

    #[test]
    fn a_file_without_a_unit_or_with_unit_zero_is_unitless() {
        for header in [
            &[][..],
            &[(9, "$ACADVER"), (1, "AC1009")],
            &[(9, "$INSUNITS"), (70, "0")],
            // Not a whole number, and a value group that is not the unit's.
            &[(9, "$INSUNITS"), (70, "mm")],
            &[(9, "$INSUNITS"), (40, "4")],
            // The value belongs to the variable just before it only.
            &[(9, "$INSUNITS"), (9, "$LUNITS"), (70, "4")],
        ] {
            let import = import(with_header(header).as_bytes()).unwrap();
            assert_eq!(import.drawing.unit(), None, "{header:?}");
            assert_eq!(import.report.unsupported_unit, None, "{header:?}");
            assert_eq!(import.report.summary(), vec!["Imported 1 line.".to_owned()]);
        }
    }

    #[test]
    fn a_unit_the_drawing_cannot_be_in_is_reported_and_the_drawing_is_unitless() {
        // 3 is miles, 7 kilometres, 13 microns.
        for code in ["3", "7", "13", "-1", "99999"] {
            let text = with_header(&[(9, "$INSUNITS"), (70, code)]);
            let import = import(text.as_bytes()).unwrap();
            assert_eq!(import.drawing.unit(), None);
            assert!(
                import.report.has_unsupported_content(),
                "exporting would lose it"
            );
            assert_eq!(
                import.report.summary().last().unwrap(),
                &format!(
                    "The file's drawing unit (code {code}) is not supported: the drawing is unitless."
                )
            );
        }
    }

    #[test]
    fn the_drawing_unit_survives_a_round_trip_and_a_unitless_file_is_plain_r12() {
        let mut drawing = Drawing::from_entities([Entity::Line(line(0.0, 0.0, 25.0, 0.0))]);
        let plain = crate::export(&drawing);
        assert!(
            !plain.contains("$INSUNITS"),
            "nothing newer than R12 without a unit"
        );

        for unit in LengthUnit::ALL {
            let mut tx = drawing.transaction();
            tx.set_unit(Some(unit));
            tx.commit();
            let text = crate::export(&drawing);
            assert!(text.contains(&format!("  9\n$INSUNITS\n 70\n{}\n", insunits_code(unit))));
            let back = import(text.as_bytes()).unwrap();
            assert_eq!(back.drawing.unit(), Some(unit));
            assert_eq!(
                crate::export(&back.drawing),
                text,
                "export → import → export"
            );
        }
    }

    #[test]
    fn unsupported_entities_are_counted_by_kind_and_supported_ones_still_import() {
        let mut body = vec![(0, "SOLID"), (10, "0"), (20, "0"), (40, "5")];
        body.extend_from_slice(&LINE_0_0_TO_10_5);
        body.extend_from_slice(&[(0, "TRACE"), (70, "8"), (0, "SOLID"), (40, "1")]);
        // A 3D polyline is unsupported; its vertices belong to it and are not counted separately.
        body.extend_from_slice(&[
            (0, "POLYLINE"),
            (70, "8"),
            (0, "VERTEX"),
            (10, "1"),
            (0, "VERTEX"),
            (0, "SEQEND"),
        ]);

        let import = import(entities(&body).as_bytes()).unwrap();
        assert_eq!(import.report.lines, 1);
        let counts: Vec<(&str, usize)> = import
            .report
            .unsupported
            .iter()
            .map(|(kind, count)| (kind.as_str(), *count))
            .collect();
        assert_eq!(counts, vec![("POLYLINE", 1), ("SOLID", 2), ("TRACE", 1)]);
        assert!(import.report.has_unsupported_content());
    }

    #[test]
    fn a_hatch_with_no_boundary_is_invalid_geometry_and_never_panics() {
        let body = [(0, "HATCH"), (2, "SOLID")];
        let empty = import(entities(&body).as_bytes()).unwrap();
        assert_eq!(empty.report.unsupported.get(INVALID), Some(&1));
        // Claimed counts far beyond the groups present read what is there.
        let body = [
            (0, "HATCH"),
            (2, "SOLID"),
            (70, "1"),
            (91, "999999999"),
            (92, "2"),
            (72, "0"),
            (73, "1"),
            (93, "999999999"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
            (10, "10"),
            (20, "10"),
            (97, "0"),
            (75, "0"),
            (76, "1"),
        ];
        let claimed = import(entities(&body).as_bytes()).unwrap();
        assert_eq!(claimed.report.hatches, 1);
    }

    /// #648: compare each kind to the same dimension written face up.
    /// The two lines meet at (3, 2), away from the reflection axis.
    #[test]
    fn a_dimension_facing_down_reflects_only_its_local_coordinates() {
        let read = |kind, normal, x11, x16, angle, turn| {
            let groups = [
                (0, "DIMENSION"),
                (8, "0"),
                (70, kind),
                (10, "3"),
                (20, "8"),
                (11, x11),
                (21, "6"),
                (13, "3"),
                (23, "2"),
                (14, "9"),
                (24, "2"),
                (15, "3"),
                (25, "-2"),
                (16, x16),
                (26, "5"),
                (50, angle),
                (53, turn),
                (230, normal),
            ];
            import(entities(&groups).as_bytes()).unwrap()
        };
        for kind in ["32", "33", "34", "35", "36", "37", "38"] {
            let down = read(kind, "-1", "-20", "-6", "30", "15");
            let up = read(kind, "1", "20", "6", "150", "-15");
            let actual = entities_of(&down);
            let [Entity::Dimension(d)] = actual.as_slice() else {
                panic!("{kind}: {actual:?}")
            };
            let expected = entities_of(&up);
            let [Entity::Dimension(other)] = expected.as_slice() else {
                panic!("{kind}: {expected:?}")
            };
            assert_eq!(d.line_point, other.line_point, "kind {kind}");
            if let (
                Measure::Linear { a, b, rotation },
                Measure::Linear {
                    a: aa,
                    b: bb,
                    rotation: r,
                },
            ) = (&d.measure, &other.measure)
            {
                assert_eq!((a, b), (aa, bb));
                assert!((rotation - r).abs() < 1e-12);
            } else {
                assert_eq!(d.measure, other.measure);
            }
            assert!((d.text_angle.unwrap() - other.text_angle.unwrap()).abs() < 1e-12);
            assert!(down.report.unsupported.is_empty());
            let first = export(&down.drawing);
            assert_eq!(
                export(&import(first.as_bytes()).unwrap().drawing),
                first,
                "kind {kind}"
            );
        }
    }

    #[test]
    fn a_radius_keeps_its_world_point_without_text_and_reports_a_tilt() {
        let mut groups = vec![
            (0, "DIMENSION"),
            (8, "0"),
            (70, "36"),
            (10, "3"),
            (20, "8"),
            (15, "7"),
            (25, "8"),
            (230, "-1"),
        ];
        let down = import(entities(&groups).as_bytes()).unwrap();
        let Entity::Dimension(d) = &entities_of(&down)[0] else {
            panic!()
        };
        assert_eq!(d.line_point, Point2::new(7.0, 8.0));
        groups.extend([(11, "-20"), (21, "6"), (210, "1")]);
        let tilted = import(entities(&groups).as_bytes()).unwrap();
        let Entity::Dimension(d) = &entities_of(&tilted)[0] else {
            panic!()
        };
        assert_eq!(d.line_point, Point2::new(-20.0, 6.0));
        assert_eq!(tilted.report.unsupported.get(EXTRUSION_TILTED), Some(&1));
    }

    /// #391: an object whose coordinate system faces down — AutoCAD's
    /// mirrored arc, circle, polyline, text, reference — comes in where it
    /// stands in the world: reflected across the Y axis. One tilted out of
    /// the plane is kept as read and reported; a normal facing up changes
    /// nothing.
    #[test]
    fn an_object_facing_down_is_read_where_it_stands() {
        use std::f64::consts::{FRAC_PI_2, PI};
        let down: [(i32, &str); 3] = [(210, "0.0"), (220, "0.0"), (230, "-1.0")];
        let with = |groups: &[(i32, &str)], normal: &[(i32, &str)]| -> Vec<(i32, String)> {
            groups
                .iter()
                .chain(normal)
                .map(|(code, value)| (*code, (*value).to_owned()))
                .collect()
        };
        let mut body: Vec<(i32, String)> = Vec::new();
        body.extend(with(
            &[
                (0, "ARC"),
                (8, "0"),
                (10, "10.0"),
                (20, "5.0"),
                (40, "2.0"),
                (50, "0.0"),
                (51, "90.0"),
            ],
            &down,
        ));
        body.extend(with(
            &[
                (0, "CIRCLE"),
                (8, "0"),
                (10, "3.0"),
                (20, "4.0"),
                (40, "1.0"),
            ],
            &down,
        ));
        body.extend(with(
            &[
                (0, "LWPOLYLINE"),
                (8, "0"),
                (90, "2"),
                (70, "0"),
                (10, "0.0"),
                (20, "0.0"),
                (42, "0.5"),
                (10, "10.0"),
                (20, "0.0"),
            ],
            &down,
        ));
        body.extend(with(
            &[
                (0, "TEXT"),
                (8, "0"),
                (10, "7.0"),
                (20, "1.0"),
                (40, "2.5"),
                (1, "Ab"),
            ],
            &down,
        ));
        // A half ellipse, upper as its parameters run about a normal facing
        // down: the lower half seen from above.
        body.extend(with(
            &[
                (0, "ELLIPSE"),
                (8, "0"),
                (10, "0.0"),
                (20, "0.0"),
                (11, "4.0"),
                (21, "0.0"),
                (40, "0.5"),
                (41, "0.0"),
                (42, "3.141592653589793"),
            ],
            &down,
        ));
        // A paragraph turned by a rotation alone, about its own X axis.
        body.extend(with(
            &[
                (0, "MTEXT"),
                (8, "0"),
                (10, "0.0"),
                (20, "20.0"),
                (40, "2.5"),
                (50, "30.0"),
                (1, "Ab"),
            ],
            &down,
        ));
        // Facing up, said or not: as read.
        body.extend(with(
            &[
                (0, "CIRCLE"),
                (8, "0"),
                (10, "3.0"),
                (20, "4.0"),
                (40, "1.0"),
            ],
            &[(210, "0.0"), (220, "0.0"), (230, "1.0")],
        ));
        // Tilted: as read, reported.
        body.extend(with(
            &[
                (0, "CIRCLE"),
                (8, "0"),
                (10, "3.0"),
                (20, "4.0"),
                (40, "1.0"),
            ],
            &[(210, "1.0"), (220, "0.0"), (230, "0.0")],
        ));
        let borrowed: Vec<(i32, &str)> = body.iter().map(|(c, v)| (*c, v.as_str())).collect();
        let import = import(entities(&borrowed).as_bytes()).unwrap();
        let read = entities_of(&import);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;

        let Entity::Arc(arc) = &read[0] else {
            panic!("{:?}", read[0])
        };
        assert!(
            close(arc.center.x, -10.0) && close(arc.center.y, 5.0),
            "{arc:?}"
        );
        assert!(
            close(arc.start_angle, FRAC_PI_2) && close(arc.end_angle, PI),
            "from 90° to 180°: {arc:?}"
        );
        let Entity::Circle(circle) = &read[1] else {
            panic!("{:?}", read[1])
        };
        assert_eq!(circle.center, Point2::new(-3.0, 4.0));
        let Entity::Polyline(polyline) = &read[2] else {
            panic!("{:?}", read[2])
        };
        assert_eq!(
            polyline.vertices,
            vec![Point2::new(0.0, 0.0), Point2::new(-10.0, 0.0)]
        );
        assert!(close(polyline.bulge(0), -0.5), "its arc bows the other way");
        let Entity::Text(text) = &read[3] else {
            panic!("{:?}", read[3])
        };
        assert!(text.insertion.x < 0.0, "placed where it stands: {text:?}");
        let Entity::Ellipse(ellipse) = &read[4] else {
            panic!("{:?}", read[4])
        };
        let curve = ellipse.ellipse();
        let middle = curve.point_at(curve.start + curve.sweep / 2.0);
        assert!(close(curve.sweep, PI), "still a half: {ellipse:?}");
        assert!(
            middle.y < 0.0,
            "the lower half, seen from above: {middle:?}"
        );
        let Entity::MText(mtext) = &read[5] else {
            panic!("{:?}", read[5])
        };
        assert!(
            close(mtext.rotation, 150f64.to_radians()),
            "π − 30°: {mtext:?}"
        );
        let Entity::Circle(up) = &read[6] else {
            panic!("{:?}", read[6])
        };
        assert_eq!(up.center, Point2::new(3.0, 4.0));
        let Entity::Circle(tilted) = &read[7] else {
            panic!("{:?}", read[7])
        };
        assert_eq!(tilted.center, Point2::new(3.0, 4.0));
        assert_eq!(import.report.unsupported.get(EXTRUSION_TILTED), Some(&1));
        assert_eq!(
            import.report.unsupported.get(TEXT_BACKWARDS),
            Some(&2),
            "the text and the paragraph"
        );
        assert_eq!(
            import.report.unsupported.len(),
            2,
            "{:?}",
            import.report.unsupported
        );
    }

    /// #391: a reference facing down is mirrored, turned to π − its
    /// rotation, and placed with its X negated.
    #[test]
    fn a_reference_facing_down_is_mirrored_where_it_stands() {
        let groups = [
            (0, "SECTION"),
            (2, "BLOCKS"),
            (0, "BLOCK"),
            (8, "0"),
            (2, "B"),
            (70, "0"),
            (10, "0.0"),
            (20, "0.0"),
            (0, "LINE"),
            (8, "0"),
            (10, "0.0"),
            (20, "0.0"),
            (11, "1.0"),
            (21, "0.0"),
            (0, "ENDBLK"),
            (0, "ENDSEC"),
            (0, "SECTION"),
            (2, "ENTITIES"),
            (0, "INSERT"),
            (8, "0"),
            (2, "B"),
            (10, "5.0"),
            (20, "2.0"),
            (50, "30.0"),
            (210, "0.0"),
            (220, "0.0"),
            (230, "-1.0"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ];
        let import = import(dxf(&groups).as_bytes()).unwrap();
        let read = entities_of(&import);
        let Some(Entity::BlockRef(reference)) = read.first() else {
            panic!("{read:?}")
        };
        assert_eq!(reference.insertion, Point2::new(-5.0, 2.0));
        assert!(
            (reference.rotation - 150f64.to_radians()).abs() < 1e-9,
            "{reference:?}"
        );
        assert!(reference.mirrored);
    }

    #[test]
    fn imports_circles_and_arcs_with_angles_converted_from_degrees() {
        use std::f64::consts::{FRAC_PI_2, PI};
        let body = [
            (0, "CIRCLE"),
            (8, "0"),
            (10, "1.5"),
            (20, "-2"),
            (40, "3"),
            (0, "ARC"),
            (8, "0"),
            (10, "0"),
            (20, "0"),
            (40, "10"),
            (50, "90"),
            (51, "180"),
        ];
        let import = import(entities(&body).as_bytes()).unwrap();

        assert_eq!(
            (
                import.report.lines,
                import.report.circles,
                import.report.arcs
            ),
            (0, 1, 1)
        );
        assert!(!import.report.has_unsupported_content());
        let imported = entities_of(&import);
        assert_eq!(
            imported[0],
            Entity::Circle(CircleEntity::new(Point2::new(1.5, -2.0), 3.0))
        );
        let Entity::Arc(arc) = &imported[1] else {
            panic!("expected an arc, got {:?}", imported[1])
        };
        assert_eq!((arc.center, arc.radius), (Point2::ORIGIN, 10.0));
        assert!((arc.start_angle - FRAC_PI_2).abs() < 1e-12 && (arc.end_angle - PI).abs() < 1e-12);
    }

    fn polylines_of(import: &Import) -> Vec<PolylineEntity> {
        entities_of(import)
            .into_iter()
            .filter_map(|entity| match entity {
                Entity::Polyline(polyline) => Some(polyline),
                _ => None,
            })
            .collect()
    }

    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }

    #[test]
    fn imports_r12_polylines_from_their_vertex_records() {
        let body = [
            (0, "POLYLINE"),
            (8, "0"),
            (66, "1"),
            (70, "1"),
            (0, "VERTEX"),
            (8, "0"),
            (10, "0"),
            (20, "0"),
            (0, "VERTEX"),
            (8, "0"),
            (10, "4"),
            (20, "0"),
            (0, "VERTEX"),
            (8, "0"),
            (10, "4"),
            (20, "3"),
            (0, "SEQEND"),
        ];
        let import =
            import(entities(&[body.as_slice(), &LINE_0_0_TO_10_5].concat()).as_bytes()).unwrap();
        assert_eq!((import.report.polylines, import.report.lines), (1, 1));
        assert!(!import.report.has_unsupported_content());
        assert_eq!(
            polylines_of(&import),
            vec![PolylineEntity::new(
                vec![p(0.0, 0.0), p(4.0, 0.0), p(4.0, 3.0)],
                true
            )]
        );
    }

    /// #636: a vertex that gives no width has the polyline's own, zero where
    /// it has none, as writers leave out a width that is zero. So a width at
    /// one vertex varies along the polyline and is dropped and counted, in
    /// either form; the last vertex of an open one starts no segment, and
    /// its width is no width of the polyline. Vertices that all give a width
    /// other than the constant one have theirs, and the constant one is
    /// counted as dropped.
    #[test]
    fn a_vertex_without_a_width_has_the_polylines_own() {
        type Pairs = &'static [(i32, &'static str)];
        const FIVE: Pairs = &[(40, "5"), (41, "5")];
        const ZERO: Pairs = &[(40, "0"), (41, "0")];
        const NONE: Pairs = &[];
        // Open or closed (70), the polyline's own widths, each vertex's; the
        // width read, and whether one was dropped.
        type Case = (&'static str, Pairs, [Pairs; 3], f64, bool);
        let light: &[Case] = &[
            ("0", NONE, [NONE, NONE, NONE], 0.0, false),
            ("0", NONE, [FIVE, NONE, NONE], 0.0, true),
            ("0", NONE, [NONE, FIVE, NONE], 0.0, true),
            ("0", NONE, [FIVE, FIVE, NONE], 5.0, false),
            ("1", NONE, [FIVE, FIVE, NONE], 0.0, true),
            ("1", NONE, [FIVE, FIVE, FIVE], 5.0, false),
            ("0", NONE, [&[(40, "5")], &[(40, "5")], NONE], 0.0, true),
            ("0", &[(43, "5")], [NONE, NONE, NONE], 5.0, false),
            ("0", &[(43, "-5")], [NONE, NONE, NONE], 0.0, true),
            ("0", &[(43, "5")], [FIVE, FIVE, FIVE], 5.0, false),
            ("0", &[(43, "5")], [ZERO, ZERO, ZERO], 0.0, true),
            ("0", &[(43, "2")], [FIVE, FIVE, FIVE], 5.0, true),
            ("0", &[(43, "5")], [ZERO, NONE, NONE], 0.0, true),
            ("0", &[(43, "0")], [FIVE, FIVE, FIVE], 5.0, false),
        ];
        let heavy: &[Case] = &[
            ("0", FIVE, [NONE, NONE, NONE], 5.0, false),
            ("0", FIVE, [FIVE, NONE, NONE], 5.0, false),
            ("0", NONE, [FIVE, NONE, NONE], 0.0, true),
            ("0", &[(40, "5"), (41, "2")], [NONE, NONE, NONE], 0.0, true),
        ];
        const AT: [Pairs; 3] = [
            &[(10, "0"), (20, "0")],
            &[(10, "10"), (20, "0")],
            &[(10, "10"), (20, "10")],
        ];
        let check = |body: &[(i32, &str)], case: &Case| {
            let import = import(entities(body).as_bytes()).unwrap();
            let read = polylines_of(&import);
            assert_eq!(read.len(), 1, "{case:?}");
            let dropped = import.report.with_dropped_properties == 1;
            assert_eq!((read[0].width(), dropped), (case.3, case.4), "{case:?}");
        };
        for case in light {
            let (closed, own, vertices, ..) = case;
            let mut body = vec![(0, "LWPOLYLINE"), (90, "3"), (70, closed)];
            body.extend_from_slice(own);
            for (at, widths) in AT.iter().zip(vertices) {
                body.extend_from_slice(at);
                body.extend_from_slice(widths);
            }
            check(&body, case);
        }
        for case in heavy
            .iter()
            .chain(light.iter().filter(|case| case.1.is_empty()))
        {
            let (closed, own, vertices, ..) = case;
            let mut body = vec![(0, "POLYLINE"), (66, "1"), (10, "0"), (20, "0")];
            body.push((70, closed));
            body.extend_from_slice(own);
            for (at, widths) in AT.iter().zip(vertices) {
                body.push((0, "VERTEX"));
                body.extend_from_slice(at);
                body.extend_from_slice(widths);
            }
            body.push((0, "SEQEND"));
            check(&body, case);
        }
    }

    /// A polyline PEDIT has fitted (#395): a spline's frame (vertex flag
    /// 16) is not drawn and not read, the spline's vertices (8) are; a
    /// curve's vertices, the ones it was made from and the ones fitting
    /// added (1), are all on the curve with their bulges. Either is
    /// reported, since its fit is not kept.
    #[test]
    fn a_fitted_polyline_is_read_as_it_is_drawn() {
        let mut spline = vec![(0, "POLYLINE"), (66, "1"), (70, "4")];
        let frame = [("0", "0"), ("5", "5"), ("10", "0")];
        for (x, y) in frame {
            spline.extend([(0, "VERTEX"), (10, x), (20, y), (70, "16")]);
        }
        let fitted: Vec<(String, String)> = (0..9)
            .map(|i| {
                let x = f64::from(i) * 1.25;
                (x.to_string(), (2.5 - (x - 5.0).abs() / 2.0).to_string())
            })
            .collect();
        for (x, y) in &fitted {
            spline.extend([(0, "VERTEX"), (10, x), (20, y), (70, "8")]);
        }
        spline.push((0, "SEQEND"));
        let curve = [
            (0, "POLYLINE"),
            (66, "1"),
            (70, "2"),
            (0, "VERTEX"),
            (10, "0"),
            (20, "0"),
            (42, "0.2"),
            (70, "0"),
            (0, "VERTEX"),
            (10, "2"),
            (20, "1"),
            (42, "0.1"),
            (70, "1"),
            (0, "VERTEX"),
            (10, "4"),
            (20, "0"),
            (70, "0"),
            (0, "SEQEND"),
        ];
        let import = import(entities(&[spline.as_slice(), &curve].concat()).as_bytes()).unwrap();
        assert_eq!(import.report.polylines, 2);
        assert_eq!(import.report.unsupported.get(FITTED_POLYLINE), Some(&2));
        assert_eq!(import.report.unsupported.len(), 1);
        let expected: Vec<Point2> = fitted
            .iter()
            .map(|(x, y)| p(x.parse().unwrap(), y.parse().unwrap()))
            .collect();
        assert_eq!(
            polylines_of(&import),
            vec![
                PolylineEntity::new(expected, false),
                PolylineEntity::with_bulges(
                    vec![p(0.0, 0.0), p(2.0, 1.0), p(4.0, 0.0)],
                    vec![0.2, 0.1, 0.0],
                    false
                ),
            ]
        );
    }

    /// What a drawing cannot hold is counted, never dropped in silence
    /// (#398): an invisible object (60) comes in visible and a lightweight
    /// polyline's elevation (38) flat, each a property dropped. Each
    /// default — 0 — loses nothing.
    #[test]
    fn invisibility_and_elevation_are_reported() {
        let line = |sixty: &'static str| {
            vec![
                (0, "LINE"),
                (60, sixty),
                (10, "0"),
                (20, "0"),
                (11, "1"),
                (21, "1"),
            ]
        };
        let polyline = |elevation: &'static str| {
            vec![
                (0, "LWPOLYLINE"),
                (90, "2"),
                (70, "0"),
                (38, elevation),
                (10, "0"),
                (20, "0"),
                (10, "1"),
                (20, "0"),
            ]
        };
        let count = |records: &[Vec<(i32, &str)>]| {
            let body: Vec<(i32, &str)> = records.concat();
            let import = import(entities(&body).as_bytes()).unwrap();
            assert!(import.report.unsupported.is_empty(), "{:?}", import.report);
            import.report.with_dropped_properties
        };
        assert_eq!(count(&[line("1")]), 1);
        assert_eq!(count(&[polyline("5.0")]), 1);
        assert_eq!(
            count(&[line("0"), polyline("0.0")]),
            0,
            "the defaults lose nothing"
        );
    }

    /// A text AutoCAD draws mirrored — by its generation flag (71:
    /// backwards 2, upside down 4) or by a normal facing down (#391) — is
    /// read where AutoCAD shows it (#398). Mirrored twice it is turned or
    /// moved, which a text holds exactly, and nothing is said: backwards
    /// and facing down cancel, backwards and upside down is a half turn.
    /// Mirrored once or three times it is a mirror image, read the right
    /// way round and said under one key whichever way the file put it.
    /// An attribute definition alike.
    #[test]
    fn a_mirrored_text_is_read_as_autocad_shows_it() {
        let text = |kind: &'static str, flags: &'static str, normal: &'static str| {
            vec![
                (0, kind),
                (10, "1"),
                (20, "0"),
                (40, "1"),
                (1, "AB"),
                (2, "TAG"),
                (71, flags),
                (230, normal),
            ]
        };
        let read = |records: Vec<(i32, &str)>| {
            let import = import(entities(&records).as_bytes()).unwrap();
            assert_eq!(import.report.with_dropped_properties, 0);
            let found = |key| import.report.unsupported.get(key).copied().unwrap_or(0);
            let keys = (
                found(TEXT_BACKWARDS),
                found(TEXT_UPSIDE_DOWN),
                import.report.unsupported.len(),
            );
            let placed = import
                .drawing
                .entities()
                .find_map(|(_, entity)| match entity {
                    Entity::Text(text) => Some(text.clone()),
                    Entity::AttributeDefinition(definition) => Some(definition.text.clone()),
                    _ => None,
                })
                .unwrap();
            (keys, placed)
        };
        let width = TextEntity::new(p(0.0, 0.0), 1.0, 0.0, "AB").width();
        let close = |a: Point2, b: Point2| a.distance_to(b) < 1e-9;
        let turn = |a: f64, b: f64| {
            (a - b)
                .rem_euclid(std::f64::consts::TAU)
                .min((b - a).rem_euclid(std::f64::consts::TAU))
                < 1e-9
        };

        // As it reads.
        let (keys, plain) = read(text("TEXT", "0", "1"));
        assert_eq!(keys, (0, 0, 0));
        assert!(close(plain.insertion, p(1.0, 0.0)) && turn(plain.rotation, 0.0));

        // Mirrored once: said, and placed over the mirror image.
        let (keys, backwards) = read(text("TEXT", "2", "1"));
        assert_eq!(keys, (1, 0, 1));
        assert!(
            close(backwards.start(), p(1.0 - width, 0.0)),
            "{backwards:?}"
        );
        assert_eq!(read(text("TEXT", "0", "-1")).0, (1, 0, 1));
        assert_eq!(read(text("ATTDEF", "2", "1")).0, (1, 0, 1));
        assert_eq!(read(text("TEXT", "4", "1")).0, (0, 1, 1));

        // Mirrored twice: held exactly, nothing said. Backwards and facing
        // down: AutoCAD reads it forwards from where its normal puts it.
        let (keys, twice) = read(text("TEXT", "2", "-1"));
        assert_eq!(keys, (0, 0, 0));
        assert!(
            close(twice.insertion, p(-1.0, 0.0)) && turn(twice.rotation, 0.0),
            "{twice:?}"
        );
        // Backwards and upside down: a half turn about the insertion.
        let (keys, half) = read(text("TEXT", "6", "1"));
        assert_eq!(keys, (0, 0, 0));
        assert!(
            close(half.insertion, p(1.0, 0.0)) && turn(half.rotation, std::f64::consts::PI),
            "{half:?}"
        );
        let (keys, half) = read(text("ATTDEF", "4", "-1"));
        assert_eq!(keys, (0, 0, 0));
        assert!(
            close(half.insertion, p(-1.0, 0.0)) && turn(half.rotation, std::f64::consts::PI),
            "{half:?}"
        );

        // Three times: a mirror image again.
        assert_eq!(read(text("TEXT", "6", "-1")).0, (1, 0, 1));

        // Justified, the mirrors are about the anchor — the alignment
        // point — not the baseline: top-justified at (0, 10), upside down
        // hangs up from it, its baseline on y = 10; turned half round, the
        // baseline is a height above it. Middle alike, half a height.
        let justified = |flags: &'static str, halign: &'static str, valign: &'static str| {
            vec![
                (0, "TEXT"),
                (10, "0"),
                (20, "0"),
                (11, "0"),
                (21, "10"),
                (40, "1"),
                (1, "AB"),
                (72, halign),
                (73, valign),
                (71, flags),
            ]
        };
        let (keys, hanging) = read(justified("4", "0", "3"));
        assert_eq!(keys, (0, 1, 1));
        assert!(close(hanging.start(), p(0.0, 10.0)), "{hanging:?}");
        let (keys, turned) = read(justified("6", "0", "3"));
        assert_eq!(keys, (0, 0, 0));
        assert!(
            close(turned.insertion, p(0.0, 11.0)) && turn(turned.rotation, std::f64::consts::PI),
            "{turned:?}"
        );
        let (keys, middle) = read(justified("6", "4", "0"));
        assert_eq!(keys, (0, 0, 0));
        assert!(
            close(middle.insertion, p(0.0, 10.5)) && turn(middle.rotation, std::f64::consts::PI),
            "{middle:?}"
        );
        // Upside down about its middle, it fills the box it filled.
        let (keys, middle) = read(justified("4", "4", "0"));
        assert_eq!(keys, (0, 1, 1));
        assert!(close(middle.insertion, p(0.0, 9.5)), "{middle:?}");
    }

    #[test]
    fn imports_lwpolylines_from_their_repeated_coordinates() {
        let open = [
            (0, "LWPOLYLINE"),
            (90, "3"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "0"),
            (10, "1"),
            (20, "1"),
        ];
        let import = import(entities(&open).as_bytes()).unwrap();
        assert_eq!(
            polylines_of(&import),
            vec![PolylineEntity::new(
                vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)],
                false
            )]
        );
    }

    /// #115: group 42 is read in both encodings, on the vertex it follows.
    #[test]
    fn polylines_with_arc_segments_keep_their_bulges() {
        let lightweight = [
            (0, "LWPOLYLINE"),
            (70, "1"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
            (42, "1.0"),
            (10, "10"),
            (20, "4"),
            (10, "0"),
            (20, "4"),
            (42, "-0.5"),
        ];
        let classic = [
            (0, "POLYLINE"),
            (70, "0"),
            (0, "VERTEX"),
            (10, "0"),
            (20, "0"),
            (42, "1.0"),
            (0, "VERTEX"),
            (10, "2"),
            (20, "0"),
            (0, "SEQEND"),
        ];
        let import =
            import(entities(&[lightweight.as_slice(), &classic].concat()).as_bytes()).unwrap();
        assert_eq!(import.report.polylines, 2);
        assert!(import.report.unsupported.is_empty());
        assert_eq!(
            polylines_of(&import),
            vec![
                PolylineEntity::with_bulges(
                    vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 4.0), p(0.0, 4.0)],
                    vec![0.0, 1.0, 0.0, -0.5],
                    true
                ),
                PolylineEntity::with_bulges(vec![p(0.0, 0.0), p(2.0, 0.0)], vec![1.0], false),
            ]
        );
    }

    /// Regression: a circle written as a closed polyline of two arcs — a
    /// common encoding — imports as the whole circle and round-trips.
    #[test]
    fn a_circle_written_as_two_arcs_imports_whole() {
        let body = [
            (0, "LWPOLYLINE"),
            (70, "1"),
            (10, "0"),
            (20, "0"),
            (42, "1"),
            (10, "100"),
            (20, "0"),
            (42, "1"),
        ];
        let first = import(entities(&body).as_bytes()).unwrap();
        let circle = polylines_of(&first)[0].clone();
        assert_eq!(circle.bulges().collect::<Vec<_>>(), vec![1.0, 1.0]);
        let shape = Entity::Polyline(circle.clone());
        assert_eq!(shape.primitives(cad_document::Tables::none()).len(), 2);
        assert!(
            shape.distance_to(p(50.0, 50.0), cad_document::Tables::none()) < 1e-12
                && shape.distance_to(p(50.0, -50.0), cad_document::Tables::none()) < 1e-12
        );

        let text = export(&first.drawing);
        // The ENTITIES section only: the layouts after it have 42s of their own.
        let entities = &text[text.find("ENTITIES").unwrap()..];
        let entities = &entities[..entities.find("ENDSEC").unwrap()];
        assert_eq!(entities.matches("\n 42\n").count(), 2);
        assert_eq!(
            polylines_of(&import(text.as_bytes()).unwrap()),
            vec![circle]
        );
    }

    #[test]
    fn an_absurd_bulge_never_becomes_unbounded_geometry() {
        let with_bulge = |bulge: &'static str| {
            let body = [
                (0, "LWPOLYLINE"),
                (10, "0"),
                (20, "0"),
                (42, bulge),
                (10, "1"),
                (20, "0"),
            ];
            import(entities(&body).as_bytes())
        };
        // Finite but far too large to square: imported, as a straight segment.
        let import = with_bulge("1e200").unwrap();
        let bounds =
            Entity::Polyline(polylines_of(&import)[0].clone()).bounds(cad_document::Tables::none());
        assert!(bounds.min().is_finite() && bounds.max().is_finite());
        // Not a finite number, or not a number: a malformed file, as for a coordinate.
        for bulge in ["1e400", "round"] {
            assert!(
                matches!(
                    with_bulge(bulge),
                    Err(DxfError::InvalidNumber { group: 42, .. })
                ),
                "bulge {bulge}"
            );
        }
    }

    /// #115: export → import → export is byte-identical for bulged polylines.
    #[test]
    fn a_bulged_polyline_survives_a_round_trip_exactly() {
        let slot = PolylineEntity::with_bulges(
            vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 4.0), p(0.0, 4.0)],
            vec![0.0, 1.0, 0.0, 2f64.sqrt() - 1.0],
            true,
        );
        let open = PolylineEntity::with_bulges(
            vec![p(0.1, 0.2), p(7.3, -9.1), p(20.0, 0.0)],
            vec![-0.333_333_333_333_333_3, 0.0],
            false,
        );
        let drawing = Drawing::from_entities([
            Entity::Polyline(slot.clone()),
            Entity::Polyline(open.clone()),
        ]);
        let text = export(&drawing);
        let reread = import(text.as_bytes()).unwrap();
        assert_eq!(polylines_of(&reread), vec![slot, open]);
        assert_eq!(export(&reread.drawing), text);
    }

    #[test]
    fn a_zero_bulge_is_a_straight_segment() {
        let body = [
            (0, "LWPOLYLINE"),
            (70, "1"),
            (10, "0"),
            (20, "0"),
            (42, "0.0"),
            (10, "1"),
            (20, "0"),
            (10, "1"),
            (20, "1"),
        ];
        let import = import(entities(&body).as_bytes()).unwrap();
        assert_eq!(import.report.polylines, 1);
        assert!(polylines_of(&import)[0].closed);
    }

    #[test]
    fn degenerate_and_malformed_polylines() {
        let one_vertex = [(0, "LWPOLYLINE"), (10, "0"), (20, "0")];
        let import_one = import(entities(&one_vertex).as_bytes()).unwrap();
        assert_eq!(import_one.report.unsupported.get(INVALID), Some(&1));

        let missing_y = entities(&[(0, "LWPOLYLINE"), (10, "0"), (20, "0"), (10, "1")]);
        assert_eq!(
            import(missing_y.as_bytes()).unwrap_err(),
            DxfError::MissingCoordinate {
                line: 5,
                entity: "LWPOLYLINE",
                group: 20
            }
        );
    }

    #[test]
    fn a_polyline_survives_a_round_trip_exactly() {
        let original = PolylineEntity::new(
            vec![p(0.1, 0.2), p(707.1067811865476, -3.5), p(1e6, 2.5e-3)],
            true,
        );
        let text = export(&Drawing::from_entities([Entity::Polyline(
            original.clone(),
        )]));
        let reread = import(text.as_bytes()).unwrap();
        assert_eq!(polylines_of(&reread), vec![original]);
        assert_eq!(export(&reread.drawing), text);
    }

    #[test]
    fn curves_with_a_radius_that_is_not_positive_are_reported_not_imported() {
        let body = [
            (0, "CIRCLE"),
            (10, "0"),
            (20, "0"),
            (40, "0"),
            (0, "ARC"),
            (10, "0"),
            (20, "0"),
            (40, "-1"),
            (50, "0"),
            (51, "90"),
        ];
        let import = import(entities(&body).as_bytes()).unwrap();
        assert!(import.drawing.is_empty());
        assert_eq!(import.report.unsupported.get(INVALID), Some(&2));
    }

    #[test]
    fn curves_missing_required_groups_are_malformed() {
        let no_radius = entities(&[(0, "CIRCLE"), (10, "0"), (20, "0")]);
        assert_eq!(
            import(no_radius.as_bytes()).unwrap_err(),
            DxfError::MissingCoordinate {
                line: 5,
                entity: "CIRCLE",
                group: 40
            }
        );
        let no_end = entities(&[(0, "ARC"), (10, "0"), (20, "0"), (40, "1"), (50, "0")]);
        assert_eq!(
            import(no_end.as_bytes()).unwrap_err(),
            DxfError::MissingCoordinate {
                line: 5,
                entity: "ARC",
                group: 51
            }
        );
    }

    /// Angles pass through degrees, so they come back within floating-point
    /// rounding rather than bit for bit; everything else is exact.
    #[test]
    fn circles_and_arcs_survive_a_round_trip() {
        let original = vec![
            Entity::Circle(CircleEntity::new(Point2::new(12.5, -7.25), 0.1)),
            Entity::Arc(ArcEntity::new(
                Point2::new(-3.0, 4.0),
                707.1067811865476,
                0.3,
                5.9,
            )),
            Entity::Arc(ArcEntity::new(Point2::ORIGIN, 1.0, 6.0, 0.25)),
        ];
        let text = export(&Drawing::from_entities(original.clone()));
        let reread = entities_of(&import(text.as_bytes()).unwrap());

        assert_eq!(reread[0], original[0]);
        for (read, written) in reread.iter().zip(&original).skip(1) {
            let (Entity::Arc(read), Entity::Arc(written)) = (read, written) else {
                panic!("expected arcs")
            };
            assert_eq!((read.center, read.radius), (written.center, written.radius));
            assert!((read.start_angle - written.start_angle).abs() < 1e-12);
            assert!((read.end_angle - written.end_angle).abs() < 1e-12);
        }
    }

    #[test]
    fn properties_the_drawing_cannot_hold_are_reported() {
        let plain = LINE_0_0_TO_10_5;
        // A layer, a colour, a linetype, and a lineweight are held (#139).
        let styled = [
            (0, "LINE"),
            (8, "WALLS"),
            (62, "1"),
            (6, "DASHED"),
            (370, "50"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
        ];
        let elevated = [
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "7.5"),
            (11, "1"),
            (21, "1"),
            (31, "0.0"),
        ];
        let flat = [
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "0.0"),
            (11, "1"),
            (21, "1"),
            (31, "0"),
        ];
        // A linetype scale of its own, a thickness, a colour that is no
        // colour, a lineweight that is not standard.
        let scaled = [
            (0, "LINE"),
            (48, "2.0"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
        ];
        let thick = [
            (0, "LINE"),
            (39, "1"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
        ];
        let odd_colour = [
            (0, "LINE"),
            (62, "300"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
        ];
        let odd_weight = [
            (0, "LINE"),
            (370, "51"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
        ];
        let body = [
            plain.as_slice(),
            &styled,
            &elevated,
            &flat,
            &scaled,
            &thick,
            &odd_colour,
            &odd_weight,
        ]
        .concat();

        let import = import(entities(&body).as_bytes()).unwrap();
        assert_eq!(import.report.lines, 8);
        assert_eq!(
            import.report.with_dropped_properties, 5,
            "elevated, scaled, thick, two odd"
        );
        let properties: Vec<Properties> = {
            let mut records: Vec<_> = import
                .drawing
                .records()
                .map(|(id, r)| (id, r.properties))
                .collect();
            records.sort_by_key(|(id, _)| *id);
            records.into_iter().map(|(_, p)| p).collect()
        };
        let walls = import.drawing.layers().find("walls").unwrap();
        let dashed = import.drawing.linetypes().find("dashed").unwrap();
        assert_eq!(
            properties[1],
            Properties {
                layer: walls,
                color: Color::Index(1),
                linetype: Linetype::Named(dashed),
                lineweight: Lineweight::Hundredths(50),
            }
        );
        // What could not be read keeps the default, and is counted.
        assert_eq!(properties[6], Properties::default());
        assert_eq!(properties[7], Properties::default());
        assert_eq!(
            import.report.summary(),
            vec![
                "Imported 8 lines.",
                "With 1 layer and 1 linetype.",
                "Named but not defined in the file, so created: 1 layer and 1 linetype.",
                "Properties the drawing cannot hold were dropped from 5 entities.",
            ]
        );
        assert!(import.report.has_unsupported_content());
    }

    // ── layers and linetypes (#139) ──

    /// A file with LAYER and LTYPE tables, as groups.
    fn with_tables(tables: &[(i32, &str)], body: &[(i32, &str)]) -> String {
        let mut groups = vec![(0, "SECTION"), (2, "TABLES")];
        groups.extend_from_slice(tables);
        groups.extend_from_slice(&[(0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")]);
        groups.extend_from_slice(body);
        groups.extend_from_slice(&[(0, "ENDSEC"), (0, "EOF")]);
        dxf(&groups)
    }

    const TABLES: [(i32, &str); 46] = [
        (0, "TABLE"),
        (2, "LTYPE"),
        (70, "4"),
        (0, "LTYPE"),
        (2, "ByLayer"),
        (70, "0"),
        (0, "LTYPE"),
        (2, "CONTINUOUS"),
        (70, "0"),
        (3, "Solid line"),
        (72, "65"),
        (73, "0"),
        (40, "0.0"),
        (0, "LTYPE"),
        (2, "DASHED"),
        (70, "0"),
        (3, "Dashed __ __"),
        (72, "65"),
        (73, "2"),
        (40, "0.75"),
        (49, "0.5"),
        (49, "-0.25"),
        (0, "LTYPE"),
        (2, "DOT"),
        (70, "0"),
        (3, "Dot . . ."),
        (72, "65"),
        (73, "2"),
        (40, "0.25"),
        (49, "0.0"),
        (49, "-0.25"),
        (0, "ENDTAB"),
        (0, "TABLE"),
        (2, "LAYER"),
        (70, "3"),
        (0, "LAYER"),
        (2, "0"),
        (70, "0"),
        (62, "7"),
        (6, "CONTINUOUS"),
        (0, "LAYER"),
        (2, "Walls"),
        (70, "4"),
        (62, "-1"),
        (6, "DASHED"),
        (0, "ENDTAB"),
    ];

    #[test]
    fn the_layer_and_linetype_tables_are_read() {
        let import = import(with_tables(&TABLES, &LINE_0_0_TO_10_5).as_bytes()).unwrap();
        let drawing = &import.drawing;
        assert_eq!(drawing.linetypes().len(), 3, "ByLayer is not a linetype");
        let dashed = drawing.linetypes().find("Dashed").unwrap();
        assert_eq!(dashed, LinetypeId::from_raw(1));
        let def = drawing.linetypes().get(dashed).unwrap();
        assert_eq!(def.name, "DASHED");
        assert_eq!(def.description, "Dashed __ __");
        assert_eq!(def.pattern, vec![0.5, 0.25]);
        let dot = drawing.linetypes().get(LinetypeId::from_raw(2)).unwrap();
        assert_eq!(
            (dot.name.as_str(), dot.pattern.as_slice()),
            ("DOT", &[0.0, 0.25][..])
        );

        assert_eq!(drawing.layers().len(), 2);
        let walls = drawing.layers().get(LayerId::from_raw(1)).unwrap();
        assert_eq!(walls.name, "Walls");
        assert_eq!(
            walls.color,
            Color::Index(1),
            "a negative colour is the colour, off"
        );
        assert!(!walls.on);
        assert!(walls.locked, "flag 4");
        assert_eq!(walls.linetype, Linetype::Named(dashed));
        assert_eq!(walls.lineweight, Lineweight::Default);
        let zero = drawing.layers().get(LayerId::FIRST).unwrap();
        assert_eq!(zero.color, Color::Index(7));
        assert!(zero.on);

        assert_eq!((import.report.layers, import.report.linetypes), (1, 2));
        assert_eq!(
            (
                import.report.created_layers,
                import.report.created_linetypes
            ),
            (0, 0)
        );
        assert!(!import.report.has_unsupported_content());
        assert_eq!(
            import.report.summary(),
            vec!["Imported 1 line.", "With 1 layer and 2 linetypes."]
        );
    }

    #[test]
    fn a_frozen_layer_is_frozen_and_a_lineweight_on_a_layer_is_kept() {
        let tables = [
            (0, "TABLE"),
            (2, "LAYER"),
            (70, "1"),
            (0, "LAYER"),
            (2, "Frozen"),
            (70, "1"),
            (62, "3"),
            (370, "100"),
            (0, "LAYER"),
            (2, "frozen"),
            (70, "0"),
            (62, "4"),
            (0, "LAYER"),
            (2, "Odd"),
            (62, "0"),
            (370, "51"),
            (6, "BYLAYER"),
            (0, "LAYER"),
            (70, "0"),
            (0, "LAYER"),
            (2, "bad,name"),
            (0, "ENDTAB"),
        ];
        let import = import(with_tables(&tables, &[]).as_bytes()).unwrap();
        let layers = import.drawing.layers();
        assert_eq!(layers.len(), 3, "a repeated name counts once");
        let frozen = layers.get(layers.find("FROZEN").unwrap()).unwrap();
        assert!(
            frozen.frozen && frozen.on && !frozen.locked,
            "frozen, not off (#213)"
        );
        assert!(!frozen.is_shown());
        assert_eq!(frozen.color, Color::Index(3), "the first row of a name");
        assert_eq!(frozen.lineweight, Lineweight::Hundredths(100));
        let odd = layers.get(layers.find("odd").unwrap()).unwrap();
        assert_eq!(
            odd.color,
            Layer::DEFAULT_COLOR,
            "ByBlock is no colour for a layer"
        );
        assert_eq!(odd.lineweight, Lineweight::Default, "51 is not a width");
        assert_eq!(
            odd.linetype,
            Linetype::CONTINUOUS,
            "ByLayer is no linetype for a layer"
        );
        assert_eq!(import.report.unsupported.get("(layer name)"), Some(&2));
    }

    #[test]
    fn names_the_file_uses_but_never_defines_are_created_and_reported() {
        let body = [
            (0, "LINE"),
            (8, "Ghost"),
            (6, "PHANTOM"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
            (0, "CIRCLE"),
            (8, "ghost"),
            (6, "Phantom"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (0, "ARC"),
            (8, "Ghost"),
            (6, "Continuous"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (50, "0"),
            (51, "90"),
        ];
        let tables = [
            (0, "TABLE"),
            (2, "LAYER"),
            (70, "1"),
            (0, "LAYER"),
            (2, "Dashed walls"),
            (62, "7"),
            (6, "DASHED"),
            (0, "ENDTAB"),
        ];
        let import = import(with_tables(&tables, &body).as_bytes()).unwrap();
        let drawing = &import.drawing;
        // The file's layer, then the one made for the entities.
        assert_eq!(
            drawing.layers().find("Dashed walls"),
            Some(LayerId::from_raw(1))
        );
        assert_eq!(drawing.layers().find("ghost"), Some(LayerId::from_raw(2)));
        // The linetype the layer names, then the one the entities name.
        let dashed = drawing.linetypes().find("dashed").unwrap();
        let phantom = drawing.linetypes().find("phantom").unwrap();
        assert_eq!(
            (dashed, phantom),
            (LinetypeId::from_raw(1), LinetypeId::from_raw(2))
        );
        assert!(
            drawing.linetypes().get(phantom).unwrap().is_continuous(),
            "nothing better is known"
        );
        let ghost = drawing.layers().get(LayerId::from_raw(2)).unwrap();
        assert_eq!(
            (ghost.name.as_str(), ghost.linetype),
            ("Ghost", Linetype::CONTINUOUS)
        );
        let mut properties: Vec<_> = drawing
            .records()
            .map(|(id, r)| (id, r.properties))
            .collect();
        properties.sort_by_key(|(id, _)| *id);
        assert!(
            properties
                .iter()
                .all(|(_, p)| p.layer == LayerId::from_raw(2))
        );
        assert_eq!(properties[0].1.linetype, Linetype::Named(phantom));
        assert_eq!(properties[1].1.linetype, Linetype::Named(phantom));
        assert_eq!(properties[2].1.linetype, Linetype::CONTINUOUS);
        assert_eq!(
            import.report.summary(),
            vec![
                "Imported 1 line, 1 circle, 1 arc.",
                "With 2 layers and 2 linetypes.",
                "Named but not defined in the file, so created: 1 layer and 2 linetypes.",
            ]
        );
        assert!(!import.report.has_unsupported_content(), "nothing was lost");
        assert!(!drawing.can_undo());
    }

    #[test]
    fn a_complex_or_overlong_pattern_is_reported_and_the_dashes_kept() {
        let tables = [
            (0, "TABLE"),
            (2, "LTYPE"),
            (70, "2"),
            (0, "LTYPE"),
            (2, "GAS"),
            (3, "Gas line ----GAS----"),
            (72, "65"),
            (73, "3"),
            (40, "0.95"),
            (49, "0.5"),
            (74, "0"),
            (49, "-0.2"),
            (74, "2"),
            (49, "-0.25"),
            (74, "0"),
            (0, "LTYPE"),
            (2, "LONG"),
            (73, "10"),
            (40, "10"),
            (49, "1"),
            (49, "-1"),
            (49, "1"),
            (49, "-1"),
            (49, "1"),
            (49, "-1"),
            (49, "1"),
            (49, "-1"),
            (49, "1"),
            (49, "-1"),
            (0, "LTYPE"),
            (2, "CONTINUOUS"),
            (3, "Said to be dashed"),
            (49, "1"),
            (49, "-1"),
            (0, "ENDTAB"),
        ];
        let import = import(with_tables(&tables, &[]).as_bytes()).unwrap();
        let linetypes = import.drawing.linetypes();
        assert_eq!(linetypes.len(), 3);
        let gas = linetypes.get(linetypes.find("gas").unwrap()).unwrap();
        assert_eq!(
            gas.pattern,
            vec![0.5, 0.45],
            "the text's gap merges with the gap"
        );
        let long = linetypes.get(linetypes.find("long").unwrap()).unwrap();
        assert!(long.is_continuous());
        let continuous = linetypes.get(LinetypeId::FIRST).unwrap();
        assert!(continuous.is_continuous());
        assert_eq!(continuous.description, "Said to be dashed");
        assert_eq!(import.report.unsupported.get("(linetype shapes)"), Some(&1));
        assert_eq!(
            import.report.unsupported.get("(linetype pattern)"),
            Some(&1)
        );
        assert!(import.report.has_unsupported_content());
    }

    #[test]
    fn the_header_sets_the_current_layer_colour_linetype_lineweight_and_scale() {
        let header = [
            (9, "$CLAYER"),
            (8, "Walls"),
            (9, "$CECOLOR"),
            (62, "3"),
            (9, "$CELTYPE"),
            (6, "DASHED"),
            (9, "$CELWEIGHT"),
            (370, "35"),
            (9, "$LTSCALE"),
            (40, "25"),
        ];
        let mut groups = vec![(0, "SECTION"), (2, "HEADER")];
        groups.extend_from_slice(&header);
        groups.push((0, "ENDSEC"));
        let mut tables = TABLES.to_vec();
        // Walls is off in TABLES: switch it on so it can be current.
        let off = tables
            .iter()
            .position(|group| *group == (62, "-1"))
            .unwrap();
        tables[off] = (62, "1");
        let text = dxf(&groups) + &with_tables(&tables, &LINE_0_0_TO_10_5);
        let import = import(text.as_bytes()).unwrap();
        let drawing = &import.drawing;
        assert_eq!(drawing.current_layer(), LayerId::from_raw(1));
        assert_eq!(drawing.current_color(), Color::Index(3));
        assert_eq!(
            drawing.current_linetype(),
            Linetype::Named(LinetypeId::from_raw(1))
        );
        assert_eq!(drawing.current_lineweight(), Lineweight::Hundredths(35));
        assert_eq!(drawing.ltscale(), 25.0);
        assert!(!drawing.can_undo());

        // What the header names but the file does not have, or cannot be
        // current, leaves the default.
        let header = [
            (9, "$CLAYER"),
            (8, "Walls"),
            (9, "$CELTYPE"),
            (6, "ZIGZAG"),
            (9, "$LTSCALE"),
            (40, "-2"),
            (9, "$CECOLOR"),
            (62, "999"),
        ];
        let mut groups = vec![(0, "SECTION"), (2, "HEADER")];
        groups.extend_from_slice(&header);
        groups.push((0, "ENDSEC"));
        let text = dxf(&groups) + &with_tables(&TABLES, &LINE_0_0_TO_10_5);
        let import = super::import(text.as_bytes()).unwrap();
        let drawing = &import.drawing;
        assert_eq!(drawing.current_layer(), LayerId::FIRST, "Walls is off");
        assert_eq!(drawing.current_linetype(), Linetype::ByLayer);
        assert_eq!(drawing.ltscale(), 1.0);
        assert_eq!(drawing.current_color(), Color::ByLayer);
        assert_eq!(
            drawing.linetypes().len(),
            3,
            "the header does not make rows"
        );
    }

    /// #153: a true colour (group 420) becomes the index beside it, or the
    /// nearest one, and is reported as a dropped property.
    #[test]
    fn a_true_colour_becomes_the_nearest_index_and_is_reported() {
        let text = dxf(&[
            (0, "SECTION"),
            (2, "TABLES"),
            (0, "TABLE"),
            (2, "LAYER"),
            (0, "LAYER"),
            (2, "TEAL"),
            (62, "3"),
            (420, "32896"), // 0x008080
            (0, "ENDTAB"),
            (0, "ENDSEC"),
            (0, "SECTION"),
            (2, "ENTITIES"),
            (0, "LINE"),
            (420, "16744448"), // 0xFF8000: orange, nearest 30
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "0"),
            (0, "LINE"),
            (62, "7"),
            (420, "660730"), // 0x0A14FA, nearly blue: the index beside it is a default
            (10, "0"),
            (20, "1"),
            (11, "1"),
            (21, "1"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]);
        let import = import(text.as_bytes()).unwrap();
        let colours: Vec<Color> = {
            let mut records: Vec<_> = import.drawing.records().collect();
            records.sort_by_key(|(id, _)| *id);
            records.iter().map(|(_, r)| r.properties.color).collect()
        };
        assert_eq!(colours, [Color::Index(30), Color::Index(5)]);
        assert_eq!(import.report.with_dropped_properties, 2);
        let teal = import.drawing.layers().find("TEAL").unwrap();
        assert_eq!(
            import.drawing.layers().get(teal).unwrap().color,
            Color::Index(nearest_index([0, 128, 128])),
            "the nearest index, not the 3 beside it"
        );
        assert_eq!(import.report.unsupported.get(LAYER_TRUE_COLOUR), Some(&1));
        assert!(import.report.has_unsupported_content());
    }

    #[test]
    fn user_blocks_are_imported_and_structural_ones_are_not() {
        let text = dxf(&[
            (0, "SECTION"),
            (2, "BLOCKS"),
            (0, "BLOCK"),
            (2, "*Model_Space"),
            (0, "ENDBLK"),
            (0, "BLOCK"),
            (2, "DOOR"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
            (0, "ENDBLK"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]);
        let import = import(text.as_bytes()).unwrap();
        assert!(
            import.drawing.is_empty(),
            "geometry inside block definitions is not model space"
        );
        assert_eq!(
            import.drawing.blocks().len(),
            2,
            "the door, not model space"
        );
        let door = import.drawing.blocks().find("DOOR").unwrap();
        assert_eq!(import.drawing.blocks().get(door).unwrap().entities.len(), 1);
        assert_eq!(import.report.blocks, 1);
        assert!(import.report.unsupported.is_empty());
    }

    /// #644: an external reference is content the file does not have. It is
    /// said which, once however often it is inserted, and no reference to
    /// nothing stays in the drawing.
    #[test]
    fn an_external_reference_is_reported_by_its_path() {
        let read = |flags: &str, name: &str, path: &str, line: bool| {
            let mut pairs = vec![
                (0, "SECTION"),
                (2, "BLOCKS"),
                (0, "BLOCK"),
                (2, name),
                (70, flags),
                (10, "0"),
                (20, "0"),
                (3, name),
                (1, path),
            ];
            if line {
                pairs.extend(LINE_0_0_TO_10_5);
            }
            pairs.extend([(0, "ENDBLK"), (0, "BLOCK"), (2, "HOUSE")]);
            pairs.extend(LINE_0_0_TO_10_5);
            // Inside a block, and twice in the drawing.
            let insert = [(0, "INSERT"), (2, name), (10, "5"), (20, "5")];
            pairs.extend(insert);
            pairs.extend([
                (0, "ENDBLK"),
                (0, "ENDSEC"),
                (0, "SECTION"),
                (2, "ENTITIES"),
            ]);
            pairs.extend(insert);
            pairs.extend(insert);
            pairs.extend([(0, "INSERT"), (2, "HOUSE"), (10, "0"), (20, "0")]);
            pairs.extend([(0, "ENDSEC"), (0, "EOF")]);
            import(dxf(&pairs).as_bytes()).unwrap()
        };
        let reported = |import: &Import| -> Vec<(String, usize)> {
            let unsupported = &import.report.unsupported;
            unsupported.iter().map(|(k, n)| (k.clone(), *n)).collect()
        };
        let said = |of: &str| vec![(format!("(external reference to {of})"), 1)];
        for (flags, name, path, of) in [
            ("4", "site", r"C:\plans\site.dwg", r"C:\plans\site.dwg"),
            // Laid over; loaded when it was saved; a name none may have.
            ("12", "site", "site.dwg", "site.dwg"),
            ("8", "site", "site.dwg", "site.dwg"),
            ("36", "site=2", "site.dwg", "site.dwg"),
            ("4", "site", "", "site"),
        ] {
            let read = read(flags, name, path, false);
            assert_eq!(reported(&read), said(of), "{flags} {name}");
            assert_eq!(read.drawing.len(), 1, "the house");
            assert_eq!(read.drawing.blocks().len(), 2, "model space and the house");
            assert_eq!(read.report.losses().len(), 1);
        }
        // What the file does have of it is drawn, and it is still said.
        let kept = read("4", "site", "site.dwg", true);
        assert_eq!(reported(&kept), said("site.dwg"));
        assert_eq!(kept.drawing.len(), 3);
        // Nor is a block one for the other flags: anonymous, attributes.
        let own = read("2", "site", "", true);
        assert!(own.report.unsupported.is_empty());
        // Of a path too long to show, the end, which names the drawing.
        let name = r"\étage 2.dwg";
        let folders = |n: usize| "é".repeat(n - name.chars().count()) + name;
        let long = read("4", "site", &folders(10_000), false);
        let shown = folders(MAX_PATH_SHOWN);
        assert_eq!(reported(&long), said(&format!("…{shown}")));
        let whole = read("4", "site", &shown, false);
        assert_eq!(reported(&whole), said(&shown));
    }

    #[test]
    fn structural_block_names_are_recognised_in_every_spelling() {
        for name in [
            "*Model_Space",
            "*Paper_Space",
            "*U12",
            "$MODEL_SPACE",
            "$Paper_Space",
        ] {
            assert!(is_structural_block(name), "{name}");
        }
        for name in ["DOOR", "MODEL_SPACE", "$TITLE"] {
            assert!(!is_structural_block(name), "{name}");
        }
    }

    #[test]
    fn binary_dxf_is_rejected_with_a_clear_message() {
        let error = import(b"AutoCAD Binary DXF\r\n\x1a\0\0\0").unwrap_err();
        assert_eq!(error, DxfError::BinaryDxf);
        assert!(error.to_string().contains("save as ASCII"));
    }

    #[test]
    fn malformed_files_return_structured_errors() {
        let cases: Vec<(String, DxfError)> = vec![
            (String::new(), DxfError::UnexpectedEnd { line: 1 }),
            (
                "hello\nworld\n".into(),
                DxfError::InvalidGroupCode { line: 1 },
            ),
            ("  0\n".into(), DxfError::UnexpectedEnd { line: 1 }),
            // No EOF marker: the file was truncated.
            (
                dxf(&[(0, "SECTION"), (2, "ENTITIES"), (0, "ENDSEC")]),
                DxfError::UnexpectedEnd { line: 7 },
            ),
            (
                dxf(&[(0, "SECTION"), (2, "ENTITIES"), (0, "LINE"), (10, "1")]),
                DxfError::UnexpectedEnd { line: 9 },
            ),
            (
                entities(&[(0, "LINE"), (10, "abc"), (20, "0"), (11, "1"), (21, "1")]),
                DxfError::InvalidNumber { line: 8, group: 10 },
            ),
            (
                entities(&[(0, "LINE"), (10, "inf"), (20, "0"), (11, "1"), (21, "1")]),
                DxfError::InvalidNumber { line: 8, group: 10 },
            ),
            (
                entities(&[(0, "LINE"), (10, "NaN"), (20, "0"), (11, "1"), (21, "1")]),
                DxfError::InvalidNumber { line: 8, group: 10 },
            ),
            (
                entities(&[(0, "LINE"), (10, "0"), (20, "0"), (11, "1")]),
                DxfError::MissingCoordinate {
                    line: 5,
                    entity: "LINE",
                    group: 21,
                },
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(import(text.as_bytes()).unwrap_err(), expected, "{text:?}");
        }
    }

    #[test]
    fn limits_are_enforced() {
        let text = entities(
            &[
                LINE_0_0_TO_10_5.as_slice(),
                &LINE_0_0_TO_10_5,
                &LINE_0_0_TO_10_5,
            ]
            .concat(),
        );

        let too_big = ImportLimits {
            max_bytes: 10,
            ..Default::default()
        };
        assert_eq!(
            import_with_limits(text.as_bytes(), &too_big).unwrap_err(),
            DxfError::FileTooLarge {
                bytes: text.len(),
                limit: 10
            }
        );

        let too_many = ImportLimits {
            max_entities: 2,
            ..Default::default()
        };
        assert_eq!(
            import_with_limits(text.as_bytes(), &too_many).unwrap_err(),
            DxfError::TooManyEntities { limit: 2 }
        );

        let exact = ImportLimits {
            max_entities: 3,
            ..Default::default()
        };
        assert_eq!(
            import_with_limits(text.as_bytes(), &exact)
                .unwrap()
                .report
                .lines,
            3
        );
    }

    #[test]
    fn hostile_type_names_are_sanitised() {
        let long = "X".repeat(10_000);
        let import =
            import(entities(&[(0, long.as_str()), (0, "we\u{202e}ird name")]).as_bytes()).unwrap();
        let kinds: Vec<&String> = import.report.unsupported.keys().collect();
        assert_eq!(kinds, vec!["WEIRDNAME", &"X".repeat(MAX_KIND_LENGTH)]);
    }

    /// A file that starts with a UTF-8 byte order mark opens, the mark
    /// passed over and the lines counted as before (#396).
    #[test]
    fn a_byte_order_mark_is_passed_over() {
        let mut bytes = BYTE_ORDER_MARK.to_vec();
        bytes.extend_from_slice(entities(&LINE_0_0_TO_10_5).as_bytes());
        let opened = import(&bytes).unwrap();
        assert_eq!(opened.report.lines, 1);
        assert!(!opened.report.has_unsupported_content());
        // Only at the start: elsewhere it is a character of the words.
        let mut late = b"999\n".to_vec();
        late.extend_from_slice(BYTE_ORDER_MARK);
        late.extend_from_slice(b"note\n");
        late.extend_from_slice(entities(&LINE_0_0_TO_10_5).as_bytes());
        assert_eq!(import(&late).unwrap().report.lines, 1);
        // A mark with no file after it is an empty file, as without it.
        assert_eq!(
            import(BYTE_ORDER_MARK).map(|i| i.report.lines).ok(),
            import(b"").map(|i| i.report.lines).ok()
        );
        // The line of an error is the file's own line.
        let mut broken = BYTE_ORDER_MARK.to_vec();
        broken.extend_from_slice(b"  0\nSECTION\nnot a code\n");
        assert_eq!(
            import(&broken).map(|_| ()),
            import(b"  0\nSECTION\nnot a code\n").map(|_| ())
        );
    }

    #[test]
    fn non_utf8_bytes_do_not_stop_an_import() {
        let mut bytes = b"999\ncaf\xe9\n".to_vec();
        bytes.extend_from_slice(entities(&LINE_0_0_TO_10_5).as_bytes());
        assert_eq!(import(&bytes).unwrap().report.lines, 1);
    }

    /// Text of a file before 2007: the code page's bytes, and `\\U+`
    /// escapes for the rest, read as the characters they are (#358).
    #[test]
    fn code_page_bytes_and_unicode_escapes_read_as_their_characters() {
        assert_eq!(decoded(b"caf\xe9 \x96 2 m\xb2"), "café – 2 m²");
        assert_eq!(decoded(b"A\\U+2014B \\U+2192"), "A—B →");
        // Not an escape, or one for an ASCII control character: left as
        // written, so no line is split.
        assert_eq!(decoded(b"\\U+12 \\U+000A"), "\\U+12 \\U+000A");
        assert_eq!(
            decoded(b"\\U+0000 \\U+000D \\U+007F"),
            "\\U+0000 \\U+000D \\U+007F"
        );
        // A C1 control splits no line, and is what the writer escapes and
        // a byte of the code page reads as: the character.
        assert_eq!(
            decoded(b"\\U+0080\\U+0081 \\U+008D\\U+009F"),
            "\u{80}\u{81} \u{8D}\u{9F}"
        );
        assert_eq!(decoded(b"a\x81b \\U+0081"), "a\u{81}b \u{81}");
        assert_eq!(decoded("plain ²".as_bytes()), "plain ²");
        // A backslash written as an escape is read once, not again with
        // the words after it (#394).
        assert_eq!(decoded(b"\\U+005CU+0041"), "\\U+0041");
        assert_eq!(decoded(b"\\\\U+005CU+0041"), "\\\\U+0041");
    }

    /// #637: a control character is a caret and a letter in the words of a
    /// DXF file, and a caret is one and a space. A line feed does not split
    /// its line. A caret before anything else was written bare.
    #[test]
    fn caret_codes_read_as_their_characters() {
        let group = |kind: &str, code: i32, value: &[u8]| -> String {
            let mut file = format!("  0\n{kind}\n{code:>3}\n").into_bytes();
            let before = file.len();
            file.extend_from_slice(value);
            decoded(&file)[before..].to_owned()
        };
        let words = |value: &[u8]| group("TEXT", 1, value);
        assert_eq!(words(b"1.^IFirst x^ 2"), "1.\tFirst x^2");
        assert_eq!(words(b"^ I ^  I ^ ^ "), "^I ^ I ^^");
        assert_eq!(words(b"a^Jb^Mc"), "a\u{B}b\rc");
        assert_eq!(words(b"A^B x^2 a^^b ^i ^"), "A^B x^2 a^^b ^i ^");
        assert_eq!(words(b"x^\n  8\nI^I\n"), "x^\n  8\nI^I\n");
        // A caret by its escape is one already, and the bytes of the code
        // page are read as they are beside a code.
        assert_eq!(words(b"\\U+005EI caf\xe9^ "), "^I café^");
        for (kind, code) in [
            ("MTEXT", 1),
            ("MTEXT", 3),
            ("ATTRIB", 1),
            ("ATTDEF", 1),
            ("ATTDEF", 3),
            ("DIMENSION", 1),
            ("MULTILEADER", 304),
        ] {
            assert_eq!(group(kind, code, b"a^Ib"), "a\tb", "{kind} {code}");
        }
        // Elsewhere a caret and a space is one, and the rest a name's own.
        for (kind, code) in [("LAYER", 2), ("DIMENSION", 3), ("LAYOUT", 1), ("TEXT", 8)] {
            assert_eq!(group(kind, code, b"a^Ib^ I"), "a^Ib^I", "{kind} {code}");
        }
    }

    /// #637: our files to 0.4.0 have a caret in a name bare. A name holds no
    /// control character, so `^M` in one is a caret and an M, and the block
    /// opens with its reference, the layers are two, and the sheet is there.
    #[test]
    fn a_bare_caret_in_a_name_is_a_caret() {
        let mut groups = layer_rows(&["Type", "Type^I"]);
        groups.extend([(0, "SECTION"), (2, "BLOCKS")]);
        groups.extend([(0, "BLOCK"), (8, "0"), (2, "REV^Main"), (70, "0")]);
        groups.extend([(10, "0"), (20, "0"), (0, "LINE"), (8, "Type^I")]);
        groups.extend([(10, "0"), (20, "0"), (11, "1"), (21, "0")]);
        groups.extend([(0, "ENDBLK"), (0, "ENDSEC")]);
        groups.extend([(0, "SECTION"), (2, "ENTITIES")]);
        groups.extend([(0, "INSERT"), (8, "Type^I"), (2, "REV^Main")]);
        groups.extend([(10, "5"), (20, "5"), (0, "ENDSEC"), (0, "EOF")]);
        let import = import(dxf(&groups).as_bytes()).unwrap();
        assert!(!import.report.has_unsupported_content(), "{import:?}");
        let check = |drawing: &Drawing| {
            assert!(drawing.layers().find("Type").is_some());
            let layer = drawing.layers().find("Type^I").expect("its own layer");
            let block = drawing.blocks().find("REV^Main").expect("the block");
            let [record] = drawing.records().collect::<Vec<_>>()[..] else {
                panic!("one reference");
            };
            assert_eq!(record.1.properties.layer, layer);
            let Entity::BlockRef(reference) = &*record.1.entity else {
                panic!("{:?}", record.1);
            };
            assert_eq!(reference.block, block);
        };
        check(&import.drawing);
        // Written, the carets are codes, and the names are the same.
        let text = crate::export(&import.drawing);
        assert!(text.contains("\nREV^ Main\n") && text.contains("\nType^ I\n"));
        check(&super::import(text.as_bytes()).unwrap().drawing);
        // A layout's name, which is a group 1 as a text's words are.
        let mut drawing = import.drawing;
        let mut tx = drawing.transaction();
        tx.add_layout(cad_document::Layout::named("A^Main"))
            .unwrap();
        tx.commit();
        let bare = crate::export(&drawing).replace("^ ", "^");
        assert!(bare.contains("\nA^Main\n"));
        let back = super::import(bare.as_bytes()).unwrap().drawing;
        check(&back);
        assert!(back.layouts().iter().any(|(_, l)| l.name == "A^Main"));
    }

    /// A character beyond the first 65,536 — an emoji, a mathematical
    /// letter, a CJK Extension B character — is written as a surrogate
    /// pair of escapes and read as the one character (#393). Half a pair
    /// names no character and is left as written.
    #[test]
    fn a_surrogate_pair_of_escapes_reads_as_its_character() {
        assert_eq!(decoded(b"smile \\U+D83D\\U+DE00 x"), "smile 😀 x");
        assert_eq!(decoded(b"\\U+D835\\U+DC65\\U+D840\\U+DC0B"), "𝑥𠀋");
        assert_eq!(decoded(b"\\U+D83D x"), "\\U+D83D x");
        assert_eq!(decoded(b"\\U+DE00\\U+D83D"), "\\U+DE00\\U+D83D");
        assert_eq!(decoded(b"\\U+D83D\\U+2014"), "\\U+D83D—");
        assert_eq!(decoded(b"end \\U+D83D"), "end \\U+D83D");
        assert_eq!(decoded("\\U+D8é\\U+DE00".as_bytes()), "\\U+D8é\\U+DE00");
    }

    // ── hostile files (§43, #156): every bound is reached by a test ──

    fn layer_rows(names: &[&str]) -> Vec<(i32, &'static str)> {
        let mut groups = vec![(0, "SECTION"), (2, "TABLES"), (0, "TABLE"), (2, "LAYER")];
        for name in names {
            let name: &'static str = Box::leak((*name).to_owned().into_boxed_str());
            groups.extend([(0, "LAYER"), (2, name), (62, "7")]);
        }
        groups.extend([(0, "ENDTAB"), (0, "ENDSEC")]);
        groups
    }

    #[test]
    fn a_table_with_more_rows_than_the_limit_is_refused() {
        let mut groups = layer_rows(&["A", "B", "C"]);
        groups.extend([(0, "SECTION"), (2, "ENTITIES"), (0, "ENDSEC"), (0, "EOF")]);
        let text = dxf(&groups);
        let limits = ImportLimits {
            max_table_rows: 2,
            ..Default::default()
        };
        assert_eq!(
            import_with_limits(text.as_bytes(), &limits).unwrap_err(),
            DxfError::TooManyRows {
                table: "LAYER",
                limit: 2
            }
        );
        assert_eq!(import(text.as_bytes()).unwrap().report.layers, 3);
    }

    #[test]
    fn rows_made_for_undefined_names_stop_at_the_limit_and_are_reported() {
        let mut groups = vec![(0, "SECTION"), (2, "ENTITIES")];
        for layer in ["L1", "L2", "L3", "L4", "L5"] {
            groups.extend([
                (0, "LINE"),
                (8, layer),
                (10, "0"),
                (20, "0"),
                (11, "1"),
                (21, "1"),
            ]);
        }
        groups.extend([(0, "ENDSEC"), (0, "EOF")]);
        let text = dxf(&groups);
        let limits = ImportLimits {
            max_table_rows: 3,
            ..Default::default()
        };
        let imported = import_with_limits(text.as_bytes(), &limits).unwrap();
        assert_eq!(imported.report.lines, 5, "every line is imported");
        assert_eq!(imported.report.created_layers, 3);
        assert_eq!(
            imported.report.with_dropped_properties, 2,
            "two lines fell to layer 0, and it is said"
        );
        let on_zero = imported
            .drawing
            .records()
            .filter(|(_, record)| record.properties.layer == LayerId::FIRST)
            .count();
        assert_eq!(on_zero, 2);
    }

    #[test]
    fn a_record_with_more_groups_than_the_limit_is_refused() {
        let text = entities(&LINE_0_0_TO_10_5);
        let limits = ImportLimits {
            max_record_groups: 3,
            ..Default::default()
        };
        assert!(matches!(
            import_with_limits(text.as_bytes(), &limits).unwrap_err(),
            DxfError::RecordTooLarge { limit: 3, .. }
        ));
    }

    #[test]
    fn a_value_longer_than_the_limit_is_refused() {
        let text = entities(&[
            (0, "LWPOLYLINE"),
            (8, "ABCDEFGHIJ"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "1"),
        ]);
        let limits = ImportLimits {
            max_value_bytes: 5,
            ..Default::default()
        };
        assert!(matches!(
            import_with_limits(text.as_bytes(), &limits).unwrap_err(),
            DxfError::ValueTooLong { limit: 5, .. }
        ));
    }

    /// #638: an attribute is of the reference it follows. One whose INSERT
    /// was refused, for it has no size, goes with it and leaves the reference
    /// before as it was, in the drawing and in a block; one of a reference on
    /// the active layout's paper, which the ENTITIES section flags (67), is
    /// that one's, not the model's last.
    #[test]
    fn an_attribute_is_never_given_to_the_reference_before_its_own() {
        const DEFINITION: &[(i32, &str)] = &[
            (0, "BLOCK"),
            (2, "D"),
            (10, "0"),
            (20, "0"),
            (0, "ATTDEF"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (1, "-"),
            (2, "T"),
            (0, "ENDBLK"),
        ];
        let reference = |scale: &'static str, paper: &'static str, words: &'static str| {
            [
                (0, "INSERT"),
                (66, "1"),
                (67, paper),
                (2, "D"),
                (10, "0"),
                (20, "0"),
                (41, scale),
                (0, "ATTRIB"),
                (67, paper),
                (10, "0"),
                (20, "0"),
                (40, "1"),
                (1, words),
                (2, "T"),
                (0, "SEQEND"),
            ]
        };
        let read = |references: &[(i32, &'static str)]| {
            let mut groups = vec![(0, "SECTION"), (2, "BLOCKS")];
            groups.extend_from_slice(DEFINITION);
            groups.extend([(0, "BLOCK"), (2, "OUTER"), (10, "0"), (20, "0")]);
            groups.extend_from_slice(references);
            groups.extend([(0, "ENDBLK"), (0, "ENDSEC"), (0, "SECTION")]);
            groups.push((2, "ENTITIES"));
            groups.extend_from_slice(references);
            groups.extend([(0, "ENDSEC"), (0, "EOF")]);
            import(dxf(&groups).as_bytes()).unwrap()
        };
        let words = |entity: &Entity| match entity {
            Entity::BlockRef(reference) => reference.attribute("T").map(str::to_owned),
            other => panic!("{other:?}"),
        };

        let refused = read(&[reference("1", "0", "FIRST"), reference("0", "0", "SECOND")].concat());
        let model: Vec<_> = entities_of(&refused).iter().map(words).collect();
        assert_eq!(model, [Some("FIRST".to_owned())]);
        let outer = refused.drawing.blocks().find("OUTER").unwrap();
        let outer = &refused.drawing.blocks().get(outer).unwrap().entities;
        let in_block: Vec<_> = outer.iter().map(|record| words(&record.entity)).collect();
        assert_eq!(in_block, [Some("FIRST".to_owned())]);
        assert_eq!(refused.report.unsupported.get(INVALID), Some(&2));

        let on_paper = read(&[reference("1", "0", "MODEL"), reference("1", "1", "PAPER")].concat());
        let mut placed: Vec<_> = on_paper
            .drawing
            .records()
            .map(|(_, record)| (record.space == LayoutId::MODEL, words(&record.entity)))
            .collect();
        placed.sort();
        assert_eq!(
            placed,
            [
                (false, Some("PAPER".to_owned())),
                (true, Some("MODEL".to_owned()))
            ]
        );
    }

    /// A chain of blocks, each placing the next; the model places the first.
    fn insert_chain(depth: usize) -> String {
        let names: Vec<String> = (0..depth).map(|i| format!("B{i}")).collect();
        let mut groups: Vec<(i32, &str)> = vec![(0, "SECTION"), (2, "BLOCKS")];
        for (i, name) in names.iter().enumerate() {
            groups.extend([(0, "BLOCK"), (2, name.as_str()), (10, "0"), (20, "0")]);
            match names.get(i + 1) {
                Some(next) => {
                    groups.extend([(0, "INSERT"), (2, next.as_str()), (10, "1"), (20, "0")])
                }
                None => groups.extend([(0, "LINE"), (10, "0"), (20, "0"), (11, "1"), (21, "0")]),
            }
            groups.push((0, "ENDBLK"));
        }
        groups.extend([(0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")]);
        groups.extend([
            (0, "INSERT"),
            (2, "B0"),
            (10, "0"),
            (20, "0"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]);
        dxf(&groups)
    }

    #[test]
    fn blocks_nested_deeper_than_the_limit_are_reported() {
        let shallow = import(insert_chain(3).as_bytes()).unwrap();
        assert_eq!(shallow.report.blocks, 3);
        assert!(!shallow.report.unsupported.contains_key(NESTING_TOO_DEEP));

        let limits = ImportLimits {
            max_nesting: 1,
            ..Default::default()
        };
        let tight = import_with_limits(insert_chain(3).as_bytes(), &limits).unwrap();
        assert_eq!(tight.report.unsupported.get(NESTING_TOO_DEEP), Some(&1));

        // Forty deep is more than the model follows: imported, and said.
        let deep = import(insert_chain(40).as_bytes()).unwrap();
        assert_eq!((deep.report.blocks, deep.report.block_references), (40, 1));
        assert_eq!(deep.report.unsupported.get(NESTING_TOO_DEEP), Some(&1));
        assert!(deep.report.has_unsupported_content());
    }

    #[test]
    fn construction_lines_in_a_block_are_left_out_and_reported() {
        // A block cannot hold an xline or a ray (#415): the block keeps its
        // line, the reference's extents are the line's, and the drawing's
        // own construction line stays.
        let text = dxf(&[
            (0, "SECTION"),
            (2, "BLOCKS"),
            (0, "BLOCK"),
            (2, "GUIDE"),
            (10, "0"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "10"),
            (21, "10"),
            (0, "XLINE"),
            (10, "0"),
            (20, "5"),
            (11, "1"),
            (21, "0"),
            (0, "RAY"),
            (10, "0"),
            (20, "5"),
            (11, "0"),
            (21, "1"),
            (0, "ENDBLK"),
            (0, "ENDSEC"),
            (0, "SECTION"),
            (2, "ENTITIES"),
            (0, "INSERT"),
            (2, "GUIDE"),
            (10, "0"),
            (20, "0"),
            (0, "XLINE"),
            (10, "0"),
            (20, "5"),
            (11, "1"),
            (21, "0"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]);
        let imported = import(text.as_bytes()).unwrap();
        assert_eq!(
            imported.report.unsupported.get(CONSTRUCTION_IN_BLOCK),
            Some(&2)
        );
        assert_eq!(imported.report.construction_lines, 1);
        let drawing = &imported.drawing;
        let guide = drawing.blocks().find("GUIDE").unwrap();
        assert_eq!(drawing.blocks().get(guide).unwrap().entities.len(), 1);
        let extents = drawing.extents().unwrap();
        assert_eq!(
            (extents.min(), extents.max()),
            (Point2::ORIGIN, Point2::new(10.0, 10.0))
        );
    }

    #[test]
    fn a_flood_of_empty_blocks_stops_at_the_row_limit() {
        let mut text = String::from("  0\nSECTION\n  2\nBLOCKS\n");
        for i in 0..150_000 {
            text.push_str(&format!("  0\nBLOCK\n  2\nB{i}\n  0\nENDBLK\n"));
        }
        text.push_str("  0\nENDSEC\n  0\nEOF\n");
        let started = std::time::Instant::now();
        assert_eq!(
            import(text.as_bytes()).unwrap_err(),
            DxfError::TooManyRows {
                table: "BLOCK",
                limit: ImportLimits::default().max_table_rows
            }
        );
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    }

    #[test]
    fn a_polyline_claiming_billions_of_vertices_imports_the_two_it_has() {
        let text = entities(&[
            (0, "LWPOLYLINE"),
            (90, "4294967296"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
        ]);
        let imported = import(text.as_bytes()).unwrap();
        assert_eq!(polylines_of(&imported)[0].vertices.len(), 2);
        assert!(!imported.report.has_unsupported_content());
    }

    /// The reader's work is proportional to the bytes read.
    fn groups_of_nothing(megabytes: usize) -> String {
        let group = "999\nx\n";
        let mut text = group.repeat(megabytes * 1024 * 1024 / group.len());
        text.push_str("  0\nEOF\n");
        text
    }

    #[test]
    fn ten_megabytes_of_groups_import_in_bounded_time() {
        let text = groups_of_nothing(10);
        let started = std::time::Instant::now();
        assert!(import(text.as_bytes()).unwrap().drawing.is_empty());
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    }

    /// Run by `scripts/stress.sh`, in release: a hundred megabytes within
    /// the budget. A minute is generous; the point is that it is bounded.
    #[test]
    #[ignore = "a hundred megabytes: the time budget, run by scripts/stress.sh"]
    fn a_hundred_megabytes_of_groups_import_within_the_budget() {
        let text = groups_of_nothing(100);
        let started = std::time::Instant::now();
        assert!(import(text.as_bytes()).unwrap().drawing.is_empty());
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    }

    fn coordinate() -> impl Strategy<Value = f64> {
        prop_oneof![-1.0e9..1.0e9_f64, proptest::num::f64::NORMAL]
    }

    proptest! {
        /// Imported files are untrusted: no input may panic.
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = import(&bytes);
        }

        #[test]
        fn arbitrary_dxf_shaped_text_never_panics(
            groups in proptest::collection::vec((0..1100i32, "[A-Z0-9.*$ -]{0,12}"), 0..60)
        ) {
            let text: String = groups.iter().map(|(code, value)| format!("{code}\n{value}\n")).collect();
            let _ = import(text.as_bytes());
        }

        /// #156: files of every record kind with any groups never panic,
        /// and whatever they import survives export → import → export.
        #[test]
        fn arbitrary_records_of_every_kind_never_panic_and_round_trip(
            records in proptest::collection::vec(
                (
                    prop_oneof![
                        Just("SECTION"), Just("ENDSEC"), Just("TABLE"), Just("ENDTAB"),
                        Just("LAYER"), Just("LTYPE"), Just("STYLE"), Just("BLOCK_RECORD"),
                        Just("BLOCK"), Just("ENDBLK"), Just("LINE"), Just("CIRCLE"), Just("ARC"),
                        Just("LWPOLYLINE"), Just("POLYLINE"), Just("VERTEX"), Just("SEQEND"),
                        Just("TEXT"), Just("MTEXT"), Just("INSERT"), Just("ATTRIB"), Just("HATCH"),
                        Just("EOF"), Just("DICTIONARY"), Just("LAYOUT"), Just("WIPEOUT"),
                        Just("SORTENTSTABLE"), Just("WIPEOUTVARIABLES"), Just("XRECORD"),
                        Just("MULTILEADER"), Just("MLEADERSTYLE"),
                    ],
                    proptest::collection::vec(
                        (
                            prop_oneof![
                                Just(1), Just(2), Just(3), Just(5), Just(6), Just(7), Just(8), Just(9),
                                Just(10), Just(20), Just(30), Just(11), Just(21), Just(40), Just(41),
                                Just(42), Just(43), Just(48), Just(49), Just(50), Just(51), Just(62),
                                Just(66), Just(70), Just(71), Just(72), Just(73), Just(74), Just(90),
                                Just(100), Just(330), Just(370), Just(420), Just(1001), Just(12),
                                Just(22), Just(13), Just(23), Just(14), Just(24), Just(331),
                                Just(290), Just(300), Just(301), Just(302), Just(303), Just(304),
                                Just(305), Just(340), Just(296), Just(170), 0..2000i32,
                            ],
                            prop_oneof![
                                (-1000i64..1000).prop_map(|n| n.to_string()),
                                (-100_000i64..100_000).prop_map(|n| format!("{}.{:03}", n / 1000, (n % 1000).abs())),
                                Just("1e308".to_owned()), Just("-1e308".to_owned()), Just("1e999".to_owned()),
                                Just("inf".to_owned()), Just("nan".to_owned()), Just(String::new()),
                                Just("4294967296".to_owned()),
                                "[A-Z]{1,6}", "[A-Za-z0-9 *$_.-]{0,10}",
                                Just("BYLAYER".to_owned()), Just("ByBlock".to_owned()),
                                Just("Continuous".to_owned()), Just("*Model_Space".to_owned()),
                                Just("ENTITIES".to_owned()), Just("TABLES".to_owned()),
                                Just("BLOCKS".to_owned()), Just("HEADER".to_owned()),
                                Just("\\P{a\\}".to_owned()),
                                Just("CONTEXT_DATA{".to_owned()), Just("LEADER{".to_owned()),
                                Just("LEADER_LINE{".to_owned()), Just("}".to_owned()),
                                Just("ACAD_MLEADERSTYLE".to_owned()),
                            ],
                        ),
                        0..10,
                    ),
                ),
                0..40,
            )
        ) {
            let mut text = String::new();
            for (kind, groups) in &records {
                text.push_str(&format!("  0\n{kind}\n"));
                for (code, value) in groups {
                    text.push_str(&format!("{code:>3}\n{value}\n"));
                }
            }
            text.push_str("  0\nEOF\n");
            if let Ok(imported) = import(text.as_bytes()) {
                let first = export(&imported.drawing);
                let again = import(first.as_bytes()).unwrap();
                prop_assert!(!again.report.has_unsupported_content(), "{:?}", again.report.summary());
                prop_assert_eq!(again.drawing.len(), imported.drawing.len());
                prop_assert_eq!(export(&again.drawing), first);
            }
        }

        /// #139: tables and property groups of any shape never panic, and
        /// always yield a drawing whose tables are consistent.
        #[test]
        fn arbitrary_tables_and_properties_never_panic(
            rows in proptest::collection::vec(
                (prop_oneof![Just("LAYER"), Just("LTYPE"), Just("STYLE")],
                 proptest::collection::vec(
                     (prop_oneof![Just(2), Just(3), Just(6), Just(62), Just(70), Just(370), Just(49), Just(74), Just(40), Just(73)],
                      "[A-Za-z0-9 .*,<-]{0,8}"),
                     0..8)),
                0..12),
            lines in proptest::collection::vec(
                proptest::collection::vec(
                    (prop_oneof![Just(8), Just(6), Just(62), Just(370), Just(48)], "[A-Za-z0-9 .<-]{0,8}"),
                    0..5),
                0..6),
            texts in proptest::collection::vec(
                (prop_oneof![Just("TEXT"), Just("MTEXT")],
                 proptest::collection::vec(
                     (prop_oneof![Just(1), Just(3), Just(7), Just(8), Just(40), Just(41), Just(50), Just(71), Just(72), Just(73), Just(11), Just(21)],
                      "[A-Za-z0-9 .^;{}\\\\P~<-]{0,10}"),
                     0..8)),
                0..4),
        ) {
            let mut groups: Vec<(i32, String)> = vec![(0, "SECTION".into()), (2, "TABLES".into())];
            for (kind, body) in &rows {
                groups.push((0, (*kind).into()));
                groups.extend(body.iter().map(|(code, value)| (*code, value.clone())));
            }
            groups.extend([(0, "ENDSEC".into()), (0, "SECTION".into()), (2, "ENTITIES".into())]);
            for body in &lines {
                groups.push((0, "LINE".into()));
                groups.extend(body.iter().map(|(code, value)| (*code, value.clone())));
                groups.extend([(10, "0".into()), (20, "0".into()), (11, "1".into()), (21, "1".into())]);
            }
            for (kind, body) in &texts {
                groups.push((0, (*kind).into()));
                groups.extend([(10, "0".into()), (20, "0".into()), (40, "2.5".into())]);
                groups.extend(body.iter().map(|(code, value)| (*code, value.clone())));
            }
            groups.extend([(0, "ENDSEC".into()), (0, "EOF".into())]);
            let text: String = groups.iter().map(|(code, value)| format!("{code}\n{value}\n")).collect();
            if let Ok(imported) = import(text.as_bytes()) {
                let drawing = &imported.drawing;
                // Every object is imported or counted: a text whose height
                // comes to zero or less is invalid geometry (#419); the
                // lines here never are.
                let invalid = imported.report.unsupported.get(INVALID).copied().unwrap_or(0);
                prop_assert_eq!(drawing.len() + invalid, lines.len() + texts.len());
                for (_, entity) in drawing.entities() {
                    let style = match entity {
                        Entity::Text(t) => Some(t.style),
                        Entity::MText(t) => Some(t.style),
                        _ => None,
                    };
                    if let Some(style) = style {
                        prop_assert!(drawing.text_styles().contains(style));
                    }
                }
                for (_, record) in drawing.records() {
                    prop_assert!(drawing.layers().contains(record.properties.layer));
                    if let Linetype::Named(id) = record.properties.linetype {
                        prop_assert!(drawing.linetypes().contains(id));
                    }
                }
                for (_, layer) in drawing.layers().iter() {
                    if let Linetype::Named(id) = layer.linetype {
                        prop_assert!(drawing.linetypes().contains(id));
                    }
                }
                // And what came in goes out and comes back the same.
                let text = crate::export(drawing);
                let back = import(text.as_bytes()).unwrap();
                prop_assert_eq!(crate::export(&back.drawing), text);
            }
        }

        /// Export → import reproduces every coordinate bit for bit.
        /// #115: any polyline, bulged or not, survives export and import
        /// exactly, and a second export is byte-identical.
        #[test]
        fn polylines_with_bulges_round_trip_exactly(
            vertices in proptest::collection::vec((coordinate(), coordinate()), 2..8),
            bulges in proptest::collection::vec(prop_oneof![Just(0.0), -4.0..4.0f64], 0..8),
            closed in any::<bool>(),
        ) {
            let vertices: Vec<Point2> = vertices.into_iter().map(|(x, y)| p(x, y)).collect();
            let original = PolylineEntity::with_bulges(vertices, bulges, closed);
            let text = export(&Drawing::from_entities([Entity::Polyline(original.clone())]));
            let imported = import(text.as_bytes()).unwrap();
            prop_assert_eq!(polylines_of(&imported), vec![original]);
            prop_assert!(!imported.report.has_unsupported_content());
            prop_assert_eq!(export(&imported.drawing), text);
        }

        #[test]
        fn export_then_import_is_exact(
            coordinates in proptest::collection::vec((coordinate(), coordinate(), coordinate(), coordinate()), 0..20)
        ) {
            let original: Vec<LineEntity> =
                coordinates.iter().map(|&(x0, y0, x1, y1)| line(x0, y0, x1, y1)).collect();
            let drawing = Drawing::from_entities(original.iter().map(|line| Entity::Line(*line)));

            let text = export(&drawing);
            let imported = import(text.as_bytes()).unwrap();

            let mut reread: Vec<(u64, LineEntity)> =
                imported
                    .drawing
                    .entities()
                    .filter_map(|(id, entity)| Some((id.raw(), *entity.as_line()?)))
                    .collect();
            reread.sort_by_key(|(id, _)| *id);
            let reread: Vec<LineEntity> = reread.into_iter().map(|(_, line)| line).collect();
            prop_assert_eq!(reread, original);
            prop_assert!(!imported.report.has_unsupported_content());
            // And a second trip changes nothing.
            prop_assert_eq!(export(&imported.drawing), text);
        }
    }
}
