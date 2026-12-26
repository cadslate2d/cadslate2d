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
/// is of no viewport.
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

/// Whether the program the file names as its writer (`AcDb:AppInfo`, from
/// R2004 on) is one that gives every paper it writes a viewport of its own,
/// before any window: AutoCAD, or this one.
pub(crate) fn writer_puts_its_own_first(file: &File<'_>) -> bool {
    file.section(SectionName::AppInfo)
        .and_then(product)
        .is_some_and(|name| name.starts_with("AutoCAD") || name == "CadSlate2D")
}

/// The product an `AcDb:AppInfo` names: after the list's name, three texts —
/// the version, a comment, and the product, as XML — each behind a checksum.
fn product(section: &[u8]) -> Option<String> {
    let mut rest = section.get(4..)?;
    let mut text = |skip: usize| -> Option<String> {
        let (length, after) = rest.get(skip..)?.split_first_chunk::<2>()?;
        let bytes = after.get(..usize::from(u16::from_le_bytes(*length)) * 2)?;
        rest = &after[bytes.len()..];
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        Some(String::from_utf16_lossy(&units))
    };
    text(0)?;
    text(4 + 16)?;
    text(16)?;
    let xml = text(16)?;
    // `name ="AutoCAD"`, its quotes escaped in some.
    let (_, value) = xml.split_once("ProductInformation name")?;
    let value = value.trim_start_matches([' ', '=', '\\', '"']);
    let end = value.find(['\\', '"'])?;
    Some(value[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `AcDb:AppInfo` of three texts, laid out as the files have it.
    fn app_info(texts: [&str; 3]) -> Vec<u8> {
        let mut out = 3u32.to_le_bytes().to_vec();
        let mut text = |before: &[u8], text: &str| {
            out.extend_from_slice(before);
            let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
            out.extend_from_slice(&(units.len() as u16).to_le_bytes());
            out.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        };
        text(&[], "AppInfoDataList");
        let mut first = 3u32.to_le_bytes().to_vec();
        first.extend([7; 16]);
        text(&first, texts[0]);
        text(&[7; 16], texts[1]);
        text(&[7; 16], texts[2]);
        out
    }

    #[test]
    fn the_product_a_file_names_as_its_writer_is_read() {
        let named = |xml: &str| product(&app_info(["22.0", "Autodesk DWG.", xml]));
        // As AutoCAD 2025 and 2018 write it, acadrust, and we.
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
        // Cut short anywhere, it names none.
        let whole = app_info(["22.0", "", r#"<ProductInformation name="AutoCAD"/>"#]);
        assert!((0..whole.len()).all(|end| product(&whole[..end]).is_none()));
    }
}
