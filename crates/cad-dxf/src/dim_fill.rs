//! What a dimension's or a dimension style's extended data says of how it
//! is drawn that the drawing does not hold, so that it is reported (§24.2):
//! whether the text has a fill behind it (DIMTFILL), and whether the
//! dimension overrides any other variable of its style (#646).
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
/// Report key for a dimension whose own text height, decimals, arrowheads,
/// or any other variable but the fill is not its style's: it is drawn by
/// the style (#646).
pub(crate) const OWN_STYLE: &str = "(DIMENSION with style overrides)";

/// The application whose extended data holds a dimension's overrides.
const OVERRIDES: &str = "ACAD";
/// The application whose extended data holds it before release 2007.
const BEFORE_2007: &str = "ACAD_DSTYLE_DIMTEXT_FILL";

/// Whether the value fills: every other is none, 0 being what a writer
/// puts down for a style without one.
pub(crate) fn fills(dimtfill: i64) -> bool {
    matches!(dimtfill, 1 | 2)
}

/// The variables of the fill behind the text, by their group codes: DIMTFILL
/// and DIMTFILLCLR, its colour.
const FILL: [i64; 2] = [69, 70];

/// A dimension's overrides of its style among one application's extended
/// data: each variable's code, then its value. None where it has no list.
fn overrides(application: &[(i32, String)]) -> Option<&[(i32, String)]> {
    let ((_, name), values) = application.split_first()?;
    if !name.eq_ignore_ascii_case(OVERRIDES) {
        return None;
    }
    let named = |(code, value): &(i32, String)| *code == 1000 && value == "DSTYLE";
    let list = values.get(values.iter().position(named)? + 1..)?;
    let list = list.strip_prefix(&[(1002, "{".to_owned())])?;
    let end = list.iter().position(|(code, _)| *code == 1002);
    Some(&list[..end.unwrap_or(list.len())])
}

/// The first variable a dimension overrides but the fill, with its value.
fn own_variable(data: &[(i32, String)]) -> Option<&[(i32, String); 2]> {
    data.chunk_by(|_, next| next.0 != 1001)
        .filter_map(overrides)
        .flat_map(|list| list.as_chunks::<2>().0)
        .find(|[(group, code), _]| {
            let code = code.trim().parse::<i64>();
            *group == 1070 && code.is_ok_and(|code| !FILL.contains(&code))
        })
}

/// Whether a dimension's extended data overrides its style in anything but
/// the fill.
pub(crate) fn overrides_style(data: &[(i32, String)]) -> bool {
    own_variable(data).is_some()
}

/// DIMTFILL as the extended data (1000 and up) gives it, or `None`.
pub(crate) fn in_extended_data(data: &[(i32, String)]) -> Option<i64> {
    data.chunk_by(|_, next| next.0 != 1001)
        .find_map(|application| {
            let ((_, name), values) = application.split_first()?;
            if name.eq_ignore_ascii_case(OVERRIDES) {
                variable(overrides(application)?, FILL[0])
            } else if name.eq_ignore_ascii_case(BEFORE_2007) {
                variable(values, 376)
            } else {
                None
            }
        })
}

/// Whether an application's extended data is where what is read of a
/// dimension's may be: a reader of another format need take no other's.
pub fn keeps_dimension_data(application: &str) -> bool {
    [OVERRIDES, BEFORE_2007]
        .iter()
        .any(|name| application.eq_ignore_ascii_case(name))
}

/// What one application's extended data says of a dimension that is read
/// here, as the fewest groups that say it: the fill behind its text, none
/// where it fills nothing, and one variable of its style it overrides, for
/// any number of them. The rest of the data is none of a record's.
pub fn dimension_groups(data: &[(i32, String)]) -> Vec<(i32, String)> {
    let mut groups = Vec::new();
    if let Some(value) = in_extended_data(data).filter(|&value| fills(value)) {
        groups.extend([
            (1001, BEFORE_2007.to_owned()),
            (1070, "376".to_owned()),
            (1070, value.to_string()),
        ]);
    }
    if let Some([variable, value]) = own_variable(data) {
        groups.extend([
            (1001, OVERRIDES.to_owned()),
            (1000, "DSTYLE".to_owned()),
            (1002, "{".to_owned()),
            variable.clone(),
            value.clone(),
            (1002, "}".to_owned()),
        ]);
    }
    groups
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

    /// #646: any variable but the fill's two, in the list alone; and what a
    /// reader of another format hands over of it says the same.
    #[test]
    fn an_override_is_any_variable_of_the_list_but_the_fill() {
        let list = |application: &str, inside: &[(i32, &str)], after: &[(i32, &str)]| {
            let mut groups = vec![(1001, application), (1000, "DSTYLE"), (1002, "{")];
            groups.extend(inside);
            groups.push((1002, "}"));
            groups.extend(after);
            data(&groups)
        };
        let decimals = [(1070, "271"), (1070, "0")];
        let fill = [(1070, "69"), (1070, "2"), (1070, "70"), (1070, "271")];
        let both = [fill.as_slice(), &decimals].concat();
        for (groups, own, dimtfill) in [
            (list("ACAD", &decimals, &[]), true, None),
            (
                list("acad", &[(1070, "140"), (1040, "10.0")], &[]),
                true,
                None,
            ),
            (list("ACAD", &both, &[]), true, Some(2)),
            // DIMTFILLCLR of colour 271 would be a value, not a code.
            (list("ACAD", &fill, &[]), false, Some(2)),
            (list("ACAD", &[], &decimals), false, None),
            (list("OTHER", &decimals, &[]), false, None),
            (data(&[]), false, None),
        ] {
            let handed_over = dimension_groups(&groups);
            for groups in [&groups, &handed_over] {
                assert_eq!(overrides_style(groups), own, "{groups:?}");
                assert_eq!(in_extended_data(groups), dimtfill, "{groups:?}");
            }
        }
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
            let groups = data(groups);
            assert_eq!(in_extended_data(&groups), *expected, "{groups:?}");
            // Said again in the fewest groups, it is the same.
            let fewest = dimension_groups(&groups);
            assert_eq!(in_extended_data(&fewest), *expected, "{groups:?}");
            assert!(fewest.len() <= 9);
        }
        let none = data(&[
            (1001, "ACAD_DSTYLE_DIMTEXT_FILL"),
            (1070, "376"),
            (1070, "0"),
        ]);
        assert_eq!(in_extended_data(&none), Some(0));
        assert!(dimension_groups(&none).is_empty());
        assert!(keeps_dimension_data("acad") && keeps_dimension_data("ACAD_DSTYLE_DIMTEXT_FILL"));
        assert!(!keeps_dimension_data("ACAD_DSTYLE_DIMJAG"));
        assert!(!fills(0) && fills(1) && fills(2) && !fills(-1));
    }
}
