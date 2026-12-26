//! Which viewport on a paper is the paper's own (#631, ADR-0044 §6). An
//! entity does not say it, and neither its place nor its view can: a window
//! may lie and look exactly so. The file says it, or nothing does.

use crate::objects::{ObjectCommon, Streams};
use crate::tables::row_head;
use crate::{DwgError, File, SectionName};

/// The name an R2000 file's viewport table gives the paper's own viewport:
/// its number, which a window has not.
pub(crate) const OWN: &str = "1";

/// A viewport entity header (§20.4.71), R2000's: its name, and the viewport
/// it is of. AutoCAD writes one for each viewport of the paper last on
/// screen, the paper's own named [`OWN`] and its windows nothing; one more
/// is of no viewport. We write them for another paper too, where its first
/// viewport would be taken for what it is not: a paper with headers has said
/// all there is to say of it.
pub(crate) fn viewport_entity_header(
    file: &File<'_>,
    streams: &mut Streams<'_>,
    common: &ObjectCommon,
    handle: u64,
) -> Result<(String, u64), DwgError> {
    let (name, _) = row_head(streams, file)?;
    streams.data.bit()?; // on
    file.object_handles(streams, common)?;
    streams.handles.handle()?; // the xref's block
    let viewport = streams.handles.handle()?.resolve(handle);
    Ok((name, viewport))
}

/// The program that wrote a file, by what it says of the viewports on a
/// paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writer {
    /// It gives every paper it writes a viewport of its own, before any
    /// window, and lists those of the paper last on screen alone.
    AutoCad,
    /// A `LAYOUT` of ours lists its viewports when one is the paper's own,
    /// that one first, and none when none is: the records we write may be
    /// another program's, and need not have one.
    Ours,
    /// Nothing is known of what it means by either.
    Other,
}

impl Writer {
    /// The one a file names (`AcDb:AppInfo`, from R2004 on).
    pub(crate) fn of(file: &File<'_>) -> Self {
        let section = file.section(SectionName::AppInfo);
        Self::named(section.and_then(product).as_deref())
    }

    fn named(product: Option<&str>) -> Self {
        match product {
            Some("CadSlate2D") => Self::Ours,
            Some(name) if name.starts_with("AutoCAD") => Self::AutoCad,
            _ => Self::Other,
        }
    }
}

/// The product an `AcDb:AppInfo` names: after the list's name, how many texts
/// it has and the texts, each behind a checksum. They are the version, which
/// AutoCAD 2025 leaves out, a comment, and the product, as XML.
fn product(section: &[u8]) -> Option<String> {
    let (_, mut rest) = text(section.get(4..)?)?;
    let count = u32::from_le_bytes(*rest.split_off(..4)?.first_chunk()?);
    for _ in 0..count {
        let (xml, after) = text(rest.get(16..)?)?;
        rest = after;
        // `name ="AutoCAD"`, its quotes escaped in some.
        if let Some((_, value)) = xml.split_once("ProductInformation name") {
            let value = value.trim_start_matches([' ', '=', '\\', '"']);
            let end = value.find(['\\', '"'])?;
            return Some(value[..end].to_owned());
        }
    }
    None
}

/// A text with its length in characters before it, and what comes after.
fn text(bytes: &[u8]) -> Option<(String, &[u8])> {
    let (length, after) = bytes.split_first_chunk::<2>()?;
    let length = usize::from(u16::from_le_bytes(*length)) * 2;
    let (text, rest) = after.split_at_checked(length)?;
    let units: Vec<u16> = text
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    Some((String::from_utf16_lossy(&units), rest))
}
#[cfg(test)]
mod tests {
    use super::*;

    /// An `AcDb:AppInfo` of these texts, laid out as the files have it.
    fn app_info(texts: &[&str]) -> Vec<u8> {
        let mut out = 3u32.to_le_bytes().to_vec();
        let mut text = |before: &[u8], text: &str| {
            out.extend_from_slice(before);
            let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
            out.extend_from_slice(&(units.len() as u16).to_le_bytes());
            out.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        };
        text(&[], "AppInfoDataList");
        let mut before = (texts.len() as u32).to_le_bytes().to_vec();
        for next in texts {
            before.extend([7; 16]);
            text(&before, next);
            before.clear();
        }
        out
    }

    #[test]
    fn the_product_a_file_names_as_its_writer_is_read() {
        // With a version, as AutoCAD 2018 writes it, and without, as 2025.
        let named = |xml: &str| {
            let [three, two] = [&["22.0", "Autodesk DWG.", xml][..], &["Autodesk DWG.", xml]]
                .map(|texts| product(&app_info(texts)));
            assert_eq!(three, two, "{xml}");
            three
        };
        // As AutoCAD 2025 and 2018 name it, and acadrust.
        for (xml, name) in [
            (
                r#"<ProductInformation name ="AutoCAD" build_version="V.162.0.0(x64)"/>"#,
                "AutoCAD",
            ),
            (
                r#""<ProductInformation name =\"AutoCAD\" build_version=\"O.48.M.294\">""#,
                "AutoCAD",
            ),
            (
                r#"<ProductInformation name="acadrust" build_version="0.1.0"/>"#,
                "acadrust",
            ),
        ] {
            assert_eq!(named(xml).as_deref(), Some(name), "{xml}");
        }
        assert_eq!(named(""), None);
        for (name, writer) in [
            (Some("AutoCAD"), Writer::AutoCad),
            (Some("AutoCAD LT"), Writer::AutoCad),
            (Some("CadSlate2D"), Writer::Ours),
            (Some("acadrust"), Writer::Other),
            (None, Writer::Other),
        ] {
            assert_eq!(Writer::named(name), writer, "{name:?}");
        }
        // Cut short anywhere, it names none.
        let whole = app_info(&["22.0", "", r#"<ProductInformation name="AutoCAD"/>"#]);
        assert!((0..whole.len()).all(|end| product(&whole[..end]).is_none()));
    }
}
