//! The names of table rows — layers, linetypes, and later text styles and
//! blocks — and the one set of rules they all follow (DESIGN §11, §32).
//!
//! The rules are DXF's for symbol names, which are also what a command
//! line can take unambiguously: `,` separates names, `*` and `?` are
//! wildcards. Two names that differ only in case are the same name.

pub use cad_core::names::{FORBIDDEN, MAX_NAME};

/// Whether `name` can be a row's name.
pub fn check_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(NameError::TooLong);
    }
    if name != name.trim() {
        return Err(NameError::Padded);
    }
    match name
        .chars()
        .find(|c| c.is_control() || FORBIDDEN.contains(c))
    {
        Some(found) => Err(NameError::Forbidden(found)),
        None => Ok(()),
    }
}

/// A row's name from a file's (#222, #525): the file's name without its
/// extension, each character a name may not hold made `_`, trimmed; `None`
/// when that is not a name.
pub fn name_from_file(file_name: &str) -> Option<String> {
    let last = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = last.rsplit_once('.').map_or(last, |(stem, _)| stem);
    let name = allowed(stem, '_').trim().to_owned();
    check_name(&name).is_ok().then_some(name)
}

/// A row's name as near `text` as one can be, for a row called after what
/// someone wrote, a drawing's number `A/01` (#624): each character a name
/// may not hold made `-`, trimmed, and cut where a name ends; `None` when
/// nothing is left.
pub fn name_from_text(text: &str) -> Option<String> {
    let name = cut(allowed(text, '-').trim(), MAX_NAME).to_owned();
    check_name(&name).is_ok().then_some(name)
}

/// `text` with `instead` for each character a name may not hold.
fn allowed(text: &str, instead: char) -> String {
    text.chars()
        .map(|c| {
            if FORBIDDEN.contains(&c) || c.is_control() {
                instead
            } else {
                c
            }
        })
        .collect()
}

/// The first `most` characters of `text`, with no space left at the end.
fn cut(text: &str, most: usize) -> &str {
    let end = text
        .char_indices()
        .nth(most)
        .map_or(text.len(), |(at, _)| at);
    text[..end].trim_end()
}

/// Whether two names are the same name: case does not count.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Why a string cannot be a row's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    /// More than [`MAX_NAME`] characters.
    TooLong,
    /// It begins or ends with a space.
    Padded,
    /// It contains this character, which a name may not.
    Forbidden(char),
}

impl NameError {
    /// The refusal in the user's terms, for the kind of row named:
    /// `explain("layer")` gives "A layer name cannot be empty.".
    pub fn explain(self, kind: &str) -> String {
        match self {
            Self::Empty => format!("A {kind} name cannot be empty."),
            Self::TooLong => {
                format!("A {kind} name can have at most {MAX_NAME} characters.")
            }
            Self::Padded => format!("A {kind} name cannot begin or end with a space."),
            Self::Forbidden(c) if c.is_control() => {
                format!("A {kind} name cannot contain control characters.")
            }
            Self::Forbidden(c) => format!("A {kind} name cannot contain \"{c}\"."),
        }
    }
}

/// A row that has a name, so its table can be searched by it.
pub trait Named {
    fn name(&self) -> &str;
}

impl<Row: Named> crate::Table<Row> {
    /// The row of that name, whatever its case.
    pub fn find(&self, name: &str) -> Option<crate::TableId<Row>> {
        self.iter()
            .find(|(_, row)| same_name(row.name(), name))
            .map(|(id, _)| id)
    }

    /// `name` where no row has it, or the first of `name (2)`, `name (3)`
    /// that is free, cut to stay a name.
    pub fn free_name(&self, name: &str) -> String {
        let mut free = name.to_owned();
        let mut n = 1;
        while self.find(&free).is_some() {
            n += 1;
            let suffix = format!(" ({n})");
            free = format!("{}{suffix}", cut(name, MAX_NAME - suffix.len()));
        }
        free
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_against_what_a_file_and_a_command_line_can_hold() {
        for good in [
            "0",
            "walls",
            "Ground floor",
            "A-WALL-EXT",
            "Größe 12",
            "x".repeat(255).as_str(),
        ] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        assert_eq!(check_name(""), Err(NameError::Empty));
        assert_eq!(check_name(&"x".repeat(256)), Err(NameError::TooLong));
        for padded in [" walls", "walls ", " "] {
            assert_eq!(check_name(padded), Err(NameError::Padded), "{padded:?}");
        }
        for forbidden in FORBIDDEN {
            let name = format!("a{forbidden}b");
            assert_eq!(check_name(&name), Err(NameError::Forbidden(*forbidden)));
        }
        assert_eq!(check_name("a\tb"), Err(NameError::Forbidden('\t')));
    }

    #[test]
    fn every_name_error_explains_itself_for_the_kind_of_row() {
        let messages = [
            NameError::Empty.explain("layer"),
            NameError::TooLong.explain("layer"),
            NameError::Padded.explain("layer"),
            NameError::Forbidden('*').explain("linetype"),
            NameError::Forbidden('\n').explain("layer"),
        ];
        assert_eq!(messages[3], "A linetype name cannot contain \"*\".");
        assert_eq!(messages[1], "A layer name can have at most 255 characters.");
        assert!(messages.iter().all(|message| message.ends_with('.')));
    }

    #[test]
    fn a_files_name_names_a_row_without_its_extension_or_what_a_name_cannot_hold() {
        assert_eq!(
            name_from_file("Site plan.png").as_deref(),
            Some("Site plan")
        );
        assert_eq!(
            name_from_file("C:\\scans\\a|b.jpeg").as_deref(),
            Some("a_b")
        );
        assert_eq!(name_from_file("chair.v2.dxf").as_deref(), Some("chair.v2"));
        assert_eq!(
            name_from_file("noextension").as_deref(),
            Some("noextension")
        );
        assert_eq!(name_from_file(" .png"), None);
    }

    /// #624: what a drawing is numbered is not always a name.
    #[test]
    fn a_text_names_a_row_with_a_dash_for_what_a_name_cannot_hold() {
        for (text, name) in [
            ("H-02", Some("H-02")),
            ("A/01", Some("A-01")),
            (" REV:A ", Some("REV-A")),
            ("DWG-01/03*", Some("DWG-01-03-")),
            ("a\tb", Some("a-b")),
            ("", None),
            ("  ", None),
        ] {
            assert_eq!(name_from_text(text).as_deref(), name, "{text:?}");
        }
        let long = format!("{} é", "é".repeat(MAX_NAME - 1));
        assert_eq!(name_from_text(&long), Some("é".repeat(MAX_NAME - 1)));
    }

    #[test]
    fn a_free_name_is_the_name_or_the_first_number_after_it() {
        let layouts = |names: &[&str]| {
            let mut drawing = crate::Drawing::new();
            for name in names {
                let mut tx = drawing.transaction();
                tx.add_layout(crate::Layout::named(*name)).unwrap();
                tx.commit();
            }
            drawing
        };
        let drawing = layouts(&["H02", "h02 (2)", "H02 (4)"]);
        assert_eq!(drawing.layouts().free_name("H03"), "H03");
        assert_eq!(drawing.layouts().free_name("h02"), "h02 (3)");
        assert_eq!(drawing.layouts().free_name("Model"), "Model (2)");
        // One as long as a name can be is cut to make room.
        let long = "é".repeat(MAX_NAME);
        let free = layouts(&[&long]).layouts().free_name(&long);
        assert_eq!(free, format!("{} (2)", "é".repeat(MAX_NAME - 4)));
        assert_eq!(check_name(&free), Ok(()));
    }

    #[test]
    fn case_does_not_tell_names_apart() {
        assert!(same_name("STRAßE", "straße"));
        assert!(same_name("Walls", "WALLS"));
        assert!(!same_name("walls", "wall"));
    }
}
