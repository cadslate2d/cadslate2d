//! Whether a dimension's text has a fill behind it (DIMTFILL): the drawing
//! holds none, so one that is there is reported (§24.2).
//!
//! 0 is none, 1 the canvas's colour, and 2 the colour DIMTFILLCLR names. A
//! style has it as a group of its own (69) since release 2007. The rest is
//! extended data, after a `1001` naming its application:
//! - a dimension's overrides of its style, under `ACAD`: `1000 DSTYLE`,
//!   then between `1002 {` and `1002 }` each variable's group code (`1070`)
//!   and its value;
//! - in a file before 2007, a style's or a dimension's, under
//!   [`BEFORE_2007`]: `1070 376`, then `1070` and the value, written as a
//!   pair in the same way.

/// Report key for a dimension whose own overrides fill behind its text.
pub(crate) const DIMENSION: &str = "(DIMENSION text background)";
/// Report key for a dimension style that fills behind the text, said once
/// for the style, not for each dimension drawn by it.
pub(crate) const STYLE: &str = "(DIMSTYLE text background)";

/// The application whose extended data holds it before release 2007.
const BEFORE_2007: &str = "ACAD_DSTYLE_DIMTEXT_FILL";

/// Whether the value fills: every other is none, 0 being what a writer
/// puts down for a style without one.
pub(crate) fn fills(dimtfill: i64) -> bool {
    matches!(dimtfill, 1 | 2)
}

/// DIMTFILL as the extended data (1000 and up) gives it, or `None`.
pub(crate) fn in_extended_data(data: &[(i32, String)]) -> Option<i64> {
    data.chunk_by(|_, next| next.0 != 1001)
        .find_map(|application| {
            let ((_, name), values) = application.split_first()?;
            if name.eq_ignore_ascii_case("ACAD") {
                let named = |(code, value): &(i32, String)| *code == 1000 && value == "DSTYLE";
                let list = values.get(values.iter().position(named)? + 1..)?;
                let list = list.strip_prefix(&[(1002, "{".to_owned())])?;
                let end = list.iter().position(|(code, _)| *code == 1002);
                variable(&list[..end.unwrap_or(list.len())], 69)
            } else if name.eq_ignore_ascii_case(BEFORE_2007) {
                variable(values, 376)
            } else {
                None
            }
        })
}

/// The value of the variable `code` names, in pairs of the two: a value
/// that happens to be the code sought names nothing.
fn variable(pairs: &[(i32, String)], code: i64) -> Option<i64> {
    let int = |(group, value): &(i32, String)| {
        (*group == 1070).then(|| value.trim().parse::<i64>().ok())?
    };
    let (pairs, _) = pairs.as_chunks::<2>();
    pairs
        .iter()
        .find_map(|[name, value]| (int(name) == Some(code)).then(|| int(value)).flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(groups: &[(i32, &str)]) -> Vec<(i32, String)> {
        groups
            .iter()
            .map(|(code, value)| (*code, (*value).to_owned()))
            .collect()
    }

    #[test]
    fn dimtfill_is_the_value_after_its_code_in_the_applications_that_hold_it() {
        type Case = (&'static [(i32, &'static str)], Option<i64>);
        let cases: &[Case] = &[
            (&[], None),
            (
                &[
                    (1001, "ACAD"),
                    (1000, "DSTYLE"),
                    (1002, "{"),
                    (1070, "147"),
                    (1040, "0.5"),
                    (1070, "69"),
                    (1070, "2"),
                    (1002, "}"),
                ],
                Some(2),
            ),
            // DIMTFILLCLR (70) of colour 69: a value, not the code.
            (
                &[
                    (1001, "ACAD"),
                    (1000, "DSTYLE"),
                    (1002, "{"),
                    (1070, "70"),
                    (1070, "69"),
                    (1070, "1"),
                    (1070, "1"),
                    (1002, "}"),
                ],
                None,
            ),
            // After the list, and under another application or name.
            (
                &[
                    (1001, "ACAD"),
                    (1000, "DSTYLE"),
                    (1002, "{"),
                    (1002, "}"),
                    (1070, "69"),
                    (1070, "1"),
                ],
                None,
            ),
            (
                &[
                    (1001, "OTHER"),
                    (1000, "DSTYLE"),
                    (1002, "{"),
                    (1070, "69"),
                    (1070, "1"),
                    (1002, "}"),
                ],
                None,
            ),
            // A style AutoCAD saved to release 2000, after another's data.
            (
                &[
                    (1001, "ACAD_DSTYLE_DIMJAG"),
                    (1070, "388"),
                    (1040, "1.5"),
                    (1001, "ACAD_DSTYLE_DIMTEXT_FILL"),
                    (1070, "376"),
                    (1070, "2"),
                    (1070, "377"),
                    (1004, "18000000"),
                ],
                Some(2),
            ),
            // Cut short.
            (&[(1001, "ACAD"), (1000, "DSTYLE")], None),
            (&[(1001, "ACAD_DSTYLE_DIMTEXT_FILL"), (1070, "376")], None),
        ];
        for (groups, expected) in cases {
            assert_eq!(in_extended_data(&data(groups)), *expected, "{groups:?}");
        }
        assert!(!fills(0) && fills(1) && fills(2) && !fills(-1));
    }
}
