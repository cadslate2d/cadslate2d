//! Extended entity data (ODA spec §28), as the DXF groups it is in a file:
//! `1001` and the application's name, then each value under its code.

use crate::Version;
use crate::groups::{Groups, real_text};

/// The values one application's bytes hold. What cannot be read ends them:
/// the object they are attached to is there without them.
pub fn groups(application: &str, bytes: &[u8], version: Version) -> Groups {
    let mut out = Groups::default();
    out.text(1001, application);
    let mut rest = Bytes(bytes);
    while value(&mut out, &mut rest, version).is_some() {}
    out
}

/// One value: a byte that is its code less 1000, then what the code says.
fn value(out: &mut Groups, bytes: &mut Bytes<'_>, version: Version) -> Option<()> {
    let [kind] = bytes.array()?;
    let code = 1000 + i32::from(kind);
    match kind {
        0 if version >= Version::R2007 => {
            let length = usize::from(u16::from_le_bytes(bytes.array()?));
            let units: Vec<u16> = bytes
                .take(length * 2)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit))
                .collect();
            out.text(code, &String::from_utf16_lossy(&units));
        }
        0 => {
            // Its length in a byte, its code page in two, its characters.
            let [length, _, _] = bytes.array()?;
            let text = bytes.take(usize::from(length))?;
            out.text(code, &cad_dxf::from_code_page(text));
        }
        2 => {
            let [closes] = bytes.array()?;
            out.text(code, if closes == 0 { "{" } else { "}" });
        }
        // A layer and an object, by handle: most significant byte first.
        3 | 5 => out.handle(code, u64::from_be_bytes(bytes.array()?)),
        4 => {
            let [length] = bytes.array()?;
            let chunk = bytes.take(usize::from(length))?;
            let hex: String = chunk.iter().map(|byte| format!("{byte:02X}")).collect();
            out.push(code, hex);
        }
        10..=13 => {
            for axis in 0..3 {
                let value = f64::from_le_bytes(bytes.array()?);
                out.push(code + 10 * axis, real_text(value));
            }
        }
        40..=42 => out.real(code, f64::from_le_bytes(bytes.array()?)),
        70 => out.int(code, i16::from_le_bytes(bytes.array()?)),
        71 => out.int(code, i32::from_le_bytes(bytes.array()?)),
        _ => return None,
    }
    Some(())
}

/// The bytes not read yet.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(bytes: &[u8], version: Version) -> Vec<(i32, String)> {
        groups("ACAD", bytes, version).0
    }

    fn values(expected: &[(i32, &str)]) -> Vec<(i32, String)> {
        std::iter::once(&(1001, "ACAD"))
            .chain(expected)
            .map(|(code, value)| (*code, (*value).to_owned()))
            .collect()
    }

    /// A dimension's override of DIMUPT (288) as AutoCAD writes it, its text
    /// in both encodings; then the other kinds of value.
    #[test]
    fn each_value_is_under_its_code() {
        let list = [2, 0, 70, 0x20, 1, 70, 1, 0, 2, 1];
        let read_list = [(1002, "{"), (1070, "288"), (1070, "1"), (1002, "}")];
        let mut bytes = b"\0\x06\0\x1eDSTYLE".to_vec();
        bytes.extend(list);
        let mut expected = vec![(1000, "DSTYLE")];
        expected.extend(read_list);
        assert_eq!(read(&bytes, Version::R2000), values(&expected));
        let mut bytes = b"\0\x06\0D\0S\0T\0Y\0L\0E\0".to_vec();
        bytes.extend(list);
        assert_eq!(read(&bytes, Version::R2007), values(&expected));

        let mut bytes = vec![40];
        bytes.extend(1.5f64.to_le_bytes());
        bytes.extend([5, 0, 0, 0, 0, 0, 0, 4, 0xA4, 4, 2, 0x18, 0xC3, 71]);
        bytes.extend((-7i32).to_le_bytes());
        bytes.push(11);
        for value in [1.0f64, 2.0, 3.0] {
            bytes.extend(value.to_le_bytes());
        }
        let expected = [
            (1040, "1.5"),
            (1005, "4A4"),
            (1004, "18C3"),
            (1071, "-7"),
            (1011, "1"),
            (1021, "2"),
            (1031, "3"),
        ];
        assert_eq!(read(&bytes, Version::R2000), values(&expected));
        // Cut short, or of a kind there is none of: what came before stands.
        assert_eq!(
            read(&[70, 1, 0, 70, 1], Version::R2000),
            values(&[(1070, "1")])
        );
        assert_eq!(
            read(&[70, 1, 0, 99, 1], Version::R2000),
            values(&[(1070, "1")])
        );
    }

    proptest! {
        #[test]
        fn any_bytes_are_read_without_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            for version in [Version::R2000, Version::R2007] {
                let read = read(&bytes, version);
                prop_assert!(read.len() <= 1 + 2 * bytes.len());
            }
        }
    }
}
