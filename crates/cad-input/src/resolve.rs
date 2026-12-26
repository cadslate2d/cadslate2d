//! Context-sensitive input resolution (DESIGN §13.3).
//!
//! The same text means different things at different prompts. The active
//! prompt states what it expects, and resolution is a pure function of
//! `(text, expectation, alias table)` — so it is deterministic by construction.

use cad_core::LengthUnit;

use crate::number::{Span, parse_length, parse_number};
use crate::{CommandAliases, Diagnostic, Keyword, PointInput, parse_point_in};

/// The primary kind of input a prompt accepts.
///
/// Not `#[non_exhaustive]`: adding a kind in a later milestone must force
/// every match to be revisited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// The idle prompt: a command name or alias.
    Command,
    /// A point in any coordinate syntax.
    Point,
    /// A length: a number, or a point that the caller measures from a base point.
    Distance,
    /// An angle in degrees, counter-clockwise: a number, or a point that the
    /// caller measures from a base point.
    Angle,
    /// A selection set, built with the pointer; Enter finishes it.
    Selection,
    /// One object, picked with the pointer. Typed text can only be an option
    /// keyword or Enter.
    Object,
    /// Nothing but an option keyword or Enter.
    Nothing,
    /// Free text: a name. Everything typed is the text — spaces included, so
    /// Space does not submit at such a prompt — except that an option
    /// keyword, where the prompt offers any, still comes first.
    Text,
}

/// What the current prompt accepts: one primary kind plus option keywords.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedInput {
    pub kind: InputKind,
    /// Options offered in brackets. Inside a command they take precedence
    /// over every other reading of the text.
    pub keywords: Vec<Keyword>,
    /// At a point prompt: a bare number is a distance along the cursor
    /// direction from the previous point (direct-distance entry).
    pub direct_distance: bool,
    /// At a distance prompt: the number is a plain number — a scale factor,
    /// a count — not a length, so a unit suffix makes no sense on it.
    pub plain_number: bool,
}

impl ExpectedInput {
    pub fn new(kind: InputKind) -> Self {
        Self {
            kind,
            keywords: Vec::new(),
            direct_distance: false,
            plain_number: false,
        }
    }

    pub fn command() -> Self {
        Self::new(InputKind::Command)
    }

    pub fn point() -> Self {
        Self::new(InputKind::Point)
    }

    pub fn distance() -> Self {
        Self::new(InputKind::Distance)
    }

    /// A number that is not a length: a factor, a count. It is asked for
    /// and delivered like a distance, but takes no unit suffix.
    pub fn factor() -> Self {
        Self {
            plain_number: true,
            ..Self::new(InputKind::Distance)
        }
    }

    pub fn angle() -> Self {
        Self::new(InputKind::Angle)
    }

    pub fn object() -> Self {
        Self::new(InputKind::Object)
    }

    pub fn text() -> Self {
        Self::new(InputKind::Text)
    }

    /// Whether Space submits the line, as Enter does. It does everywhere
    /// except where a space can be part of what is being typed.
    pub fn space_accepts(&self) -> bool {
        self.kind != InputKind::Text
    }

    pub fn with_keywords(mut self, keywords: &[Keyword]) -> Self {
        self.keywords.extend_from_slice(keywords);
        self
    }

    pub fn with_direct_distance(mut self) -> Self {
        self.direct_distance = true;
        self
    }
}

/// Typed input, ready for a command state machine.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A canonical command name.
    Command(String),
    /// A point, not yet resolved against the previous point.
    Point(PointInput),
    /// A length in drawing units.
    Distance(f64),
    /// An angle in degrees, counter-clockwise from +X.
    Angle(f64),
    /// A distance to travel from the previous point towards the cursor.
    DirectDistance(f64),
    /// One of the prompt's option keywords.
    Keyword(Keyword),
    /// Free text, with the spaces around it removed and those inside kept.
    Text(String),
    /// Enter or Space on an empty line: accept, confirm, or finish.
    Accept,
}

/// Interprets one line of command-line text for the given expectation.
///
/// Text that does not fit the expectation is a diagnostic — never a silent
/// fallback to some other interpretation.
///
/// `drawing_unit` is what a length with a unit suffix is converted into;
/// `None` is a unitless drawing, where only plain numbers are lengths.
pub fn resolve(
    text: &str,
    expected: &ExpectedInput,
    aliases: &CommandAliases,
    drawing_unit: Option<LengthUnit>,
) -> Result<Input, Diagnostic> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Input::Accept);
    }
    let position = text.len() - text.trim_start().len();

    if expected.kind == InputKind::Command {
        return match aliases.resolve(trimmed) {
            Some(canonical) => Ok(Input::Command(canonical.to_owned())),
            None => Err(Diagnostic::new(
                format!("Unknown command \"{trimmed}\"."),
                position,
            )),
        };
    }

    // Inside a command, an option keyword wins over any other reading (§13.3):
    // at `[Close/Undo]`, `C` is Close, not CIRCLE.
    let matching: Vec<Keyword> = expected
        .keywords
        .iter()
        .copied()
        .filter(|k| k.matches(trimmed))
        .collect();
    match matching.as_slice() {
        [] => {}
        [keyword] => return Ok(Input::Keyword(*keyword)),
        several => {
            let names: Vec<&str> = several.iter().map(|keyword| keyword.name()).collect();
            let message = format!("Ambiguous option \"{trimmed}\": {}?", names.join(" or "));
            return Err(Diagnostic::new(message, position));
        }
    }

    // A length may carry a unit suffix; an angle or a factor may not.
    let length = || parse_length(Span::new(text, 0), drawing_unit);
    let number = || parse_number(Span::new(text, 0));
    let point = || parse_point_in(text, drawing_unit);
    let result = match expected.kind {
        InputKind::Command => unreachable!("handled above"),
        InputKind::Point => point().map(Input::Point).or_else(|error| {
            if error.specific {
                return Err(error);
            }
            match length() {
                Ok(distance) if expected.direct_distance => Ok(Input::DirectDistance(distance)),
                Err(unit) if unit.specific && expected.direct_distance => Err(unit),
                _ => Err(error),
            }
        }),
        // A number, or a point for the caller to measure from its base point.
        // A factor may be written `2x`, as a zoom factor classically is.
        InputKind::Distance if expected.plain_number => number()
            .or_else(|error| match trimmed.strip_suffix(['x', 'X']) {
                Some(bare) => parse_number(Span::new(bare, 0)).map_err(|_| error),
                None => Err(error),
            })
            .map(Input::Distance)
            .or_else(|_| point().map(Input::Point)),
        InputKind::Distance => length().map(Input::Distance).or_else(|error| {
            if error.specific {
                Err(error)
            } else {
                point().map(Input::Point)
            }
        }),
        InputKind::Angle => number()
            .map(Input::Angle)
            .or_else(|_| point().map(Input::Point)),
        InputKind::Nothing | InputKind::Selection | InputKind::Object => {
            Err(Diagnostic::new("", position))
        }
        // Anything at all is text.
        InputKind::Text => return Ok(Input::Text(trimmed.to_owned())),
    };
    result.map_err(|error| {
        // A message that says exactly what is wrong is more use than a
        // reminder of what the prompt accepts.
        if error.specific {
            error
        } else {
            Diagnostic::new(requirement(expected), error.position.max(position))
        }
    })
}

/// A one-line reminder of everything the prompt accepts.
fn requirement(expected: &ExpectedInput) -> String {
    if expected.kind == InputKind::Selection {
        return "Select objects by clicking them or with a window, then press Enter.".to_owned();
    }
    if expected.kind == InputKind::Object {
        let otherwise = if expected.keywords.is_empty() {
            "press Enter to finish"
        } else {
            "enter an option keyword"
        };
        return format!("Pick an object with the pointer, or {otherwise}.");
    }
    let mut accepted: Vec<&str> = match expected.kind {
        InputKind::Command => vec!["a command"],
        InputKind::Point => vec!["a point"],
        InputKind::Distance => vec!["a distance", "a point"],
        InputKind::Angle => vec!["an angle", "a point"],
        InputKind::Nothing | InputKind::Selection | InputKind::Object => vec![],
        InputKind::Text => vec!["text"],
    };
    if !expected.keywords.is_empty() || accepted.is_empty() {
        accepted.push("an option keyword");
    }
    let list = match accepted.as_slice() {
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
        [] => unreachable!("at least one alternative is always accepted"),
    };
    let mut sentence = format!("{list} is required.");
    sentence[..1].make_ascii_uppercase();
    sentence
}

#[cfg(test)]
mod tests {
    use cad_core::{Point2, Vec2};
    use proptest::prelude::*;

    use super::*;

    const CLOSE: Keyword = Keyword::new("Close");
    const UNDO: Keyword = Keyword::new("Undo");

    fn aliases() -> CommandAliases {
        let mut aliases = CommandAliases::new();
        aliases.register("LINE", &["L"]).unwrap();
        aliases.register("CIRCLE", &["C"]).unwrap();
        aliases
    }

    fn resolved(text: &str, expected: &ExpectedInput) -> Result<Input, Diagnostic> {
        resolve(text, expected, &aliases(), None)
    }

    /// The same, in a drawing whose unit is `unit`.
    fn resolved_in(
        unit: LengthUnit,
        text: &str,
        expected: &ExpectedInput,
    ) -> Result<Input, Diagnostic> {
        resolve(text, expected, &aliases(), Some(unit))
    }

    fn message(text: &str, expected: &ExpectedInput) -> String {
        resolved(text, expected).unwrap_err().message
    }

    fn message_in(unit: LengthUnit, text: &str, expected: &ExpectedInput) -> String {
        resolved_in(unit, text, expected).unwrap_err().message
    }

    fn command(name: &str) -> Result<Input, Diagnostic> {
        Ok(Input::Command(name.to_owned()))
    }

    fn point(x: f64, y: f64) -> Result<Input, Diagnostic> {
        Ok(Input::Point(PointInput::Absolute(Point2::new(x, y))))
    }

    #[test]
    fn an_object_prompt_takes_only_keywords_and_enter_from_the_keyboard() {
        let plain = ExpectedInput::object();
        assert_eq!(resolved("", &plain), Ok(Input::Accept));
        assert_eq!(
            message("10,20", &plain),
            "Pick an object with the pointer, or press Enter to finish."
        );
        assert_eq!(
            message("L", &plain),
            "Pick an object with the pointer, or press Enter to finish."
        );

        let with_option = ExpectedInput::object().with_keywords(&[UNDO]);
        assert_eq!(resolved("u", &with_option), Ok(Input::Keyword(UNDO)));
        assert_eq!(
            message("5", &with_option),
            "Pick an object with the pointer, or enter an option keyword."
        );
    }

    /// DESIGN §26.3 criterion 7: `L` and `LINE` invoke the same command.
    #[test]
    fn every_spelling_of_a_command_resolves_identically() {
        for text in ["L", "l", "LINE", "line", " Line "] {
            assert_eq!(
                resolved(text, &ExpectedInput::command()),
                command("LINE"),
                "{text:?}"
            );
        }
    }

    #[test]
    fn empty_input_is_accept_in_every_context() {
        let contexts = [
            ExpectedInput::command(),
            ExpectedInput::point(),
            ExpectedInput::distance().with_keywords(&[CLOSE]),
            ExpectedInput::angle(),
            ExpectedInput::new(InputKind::Nothing),
        ];
        for expected in contexts {
            assert_eq!(resolved("", &expected), Ok(Input::Accept));
            assert_eq!(resolved("   ", &expected), Ok(Input::Accept));
        }
    }

    /// DESIGN §13.3, verbatim: at `Specify next point or [Close/Undo]:`, `C`
    /// resolves to Close; at the idle prompt, `C` may resolve to CIRCLE.
    #[test]
    fn c_is_close_inside_line_and_circle_at_the_idle_prompt() {
        let next_point = ExpectedInput::point().with_keywords(&[CLOSE, UNDO]);
        assert_eq!(resolved("C", &next_point), Ok(Input::Keyword(CLOSE)));
        assert_eq!(resolved("c", &next_point), Ok(Input::Keyword(CLOSE)));
        assert_eq!(resolved("C", &ExpectedInput::command()), command("CIRCLE"));
    }

    /// The whole decision table for one prompt, so the rule is visible at a glance.
    #[test]
    fn resolution_table_for_a_point_prompt_with_options() {
        let expected = ExpectedInput::point()
            .with_keywords(&[CLOSE, UNDO])
            .with_direct_distance();
        let cases: [(&str, Result<Input, Diagnostic>); 9] = [
            ("10,20", point(10.0, 20.0)),
            ("C", Ok(Input::Keyword(CLOSE))),
            ("close", Ok(Input::Keyword(CLOSE))),
            ("U", Ok(Input::Keyword(UNDO))),
            ("und", Ok(Input::Keyword(UNDO))),
            ("500", Ok(Input::DirectDistance(500.0))),
            ("-2.5", Ok(Input::DirectDistance(-2.5))),
            ("", Ok(Input::Accept)),
            (
                "@5<90",
                Ok(Input::Point(PointInput::RelativePolar {
                    distance: 5.0,
                    angle_degrees: 90.0,
                })),
            ),
        ];
        for (text, outcome) in cases {
            assert_eq!(resolved(text, &expected), outcome, "{text:?}");
        }
        for text in ["L", "LINE", "CX", "banana", "1,2,3"] {
            assert_eq!(
                message(text, &expected),
                "A point or an option keyword is required.",
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_bare_number_at_a_point_prompt_needs_direct_distance_to_be_enabled() {
        assert_eq!(
            message("500", &ExpectedInput::point()),
            "A point is required."
        );
        assert_eq!(
            resolved("500", &ExpectedInput::point().with_direct_distance()),
            Ok(Input::DirectDistance(500.0))
        );
    }

    #[test]
    fn distance_and_angle_prompts_take_a_number_or_a_point() {
        assert_eq!(
            resolved("12.5", &ExpectedInput::distance()),
            Ok(Input::Distance(12.5))
        );
        assert_eq!(resolved("3,4", &ExpectedInput::distance()), point(3.0, 4.0));
        assert_eq!(
            resolved("-45", &ExpectedInput::angle()),
            Ok(Input::Angle(-45.0))
        );
        assert_eq!(resolved("0,1", &ExpectedInput::angle()), point(0.0, 1.0));
        assert_eq!(
            message("far", &ExpectedInput::distance()),
            "A distance or a point is required."
        );
        assert_eq!(
            message("north", &ExpectedInput::angle()),
            "An angle or a point is required."
        );
    }

    #[test]
    fn a_number_stays_a_number_next_to_a_digit_keyword() {
        let two_point = Keyword::new("2P");
        let expected =
            ExpectedInput::distance().with_keywords(&[two_point, Keyword::new("Diameter")]);
        assert_eq!(resolved("2", &expected), Ok(Input::Distance(2.0)));
        assert_eq!(resolved("2p", &expected), Ok(Input::Keyword(two_point)));
        assert_eq!(
            resolved("d", &expected),
            Ok(Input::Keyword(Keyword::new("Diameter")))
        );
        assert_eq!(
            message("x", &expected),
            "A distance, a point, or an option keyword is required."
        );
    }

    #[test]
    fn ambiguous_abbreviations_are_refused_not_guessed() {
        // Poorly chosen keywords: both start with a capital C.
        let expected = ExpectedInput::point().with_keywords(&[CLOSE, Keyword::new("Continue")]);
        assert_eq!(
            message("C", &expected),
            "Ambiguous option \"C\": Close or Continue?"
        );
        assert_eq!(resolved("CL", &expected), Ok(Input::Keyword(CLOSE)));
    }

    #[test]
    fn a_keyword_only_prompt_accepts_nothing_else() {
        let expected = ExpectedInput::new(InputKind::Nothing)
            .with_keywords(&[Keyword::new("Yes"), Keyword::new("No")]);
        assert_eq!(
            resolved("y", &expected),
            Ok(Input::Keyword(Keyword::new("Yes")))
        );
        assert_eq!(message("1,2", &expected), "An option keyword is required.");
        assert_eq!(
            message("maybe", &expected),
            "An option keyword is required."
        );
    }

    #[test]
    fn a_selection_prompt_takes_only_enter_from_the_keyboard() {
        let expected = ExpectedInput::new(InputKind::Selection);
        assert_eq!(resolved("", &expected), Ok(Input::Accept));
        assert_eq!(
            message("1,2", &expected),
            "Select objects by clicking them or with a window, then press Enter."
        );
    }

    #[test]
    fn command_names_are_not_recognised_inside_a_command() {
        assert_eq!(
            message("LINE", &ExpectedInput::point()),
            "A point is required."
        );
    }

    #[test]
    fn unknown_commands_are_reported_by_name() {
        let error = resolved("  frobnicate", &ExpectedInput::command()).unwrap_err();
        assert_eq!(error.message, "Unknown command \"frobnicate\".");
        assert_eq!(error.position, 2);
    }

    #[test]
    fn diagnostics_keep_the_position_of_the_problem() {
        assert_eq!(
            resolved("5,b", &ExpectedInput::point())
                .unwrap_err()
                .position,
            2
        );
    }

    #[test]
    fn a_text_prompt_takes_everything_typed_spaces_and_all() {
        let name = ExpectedInput::text();
        let text = |typed: &str| Ok(Input::Text(typed.to_owned()));
        assert_eq!(resolved("walls", &name), text("walls"));
        assert_eq!(resolved("  Ground floor  ", &name), text("Ground floor"));
        // What would be a command, a point, or a number elsewhere is text here.
        for typed in ["L", "10,20", "@5<30", "42", "a, b,c", "über-Wände"] {
            assert_eq!(resolved(typed, &name), text(typed), "{typed}");
        }
        assert_eq!(resolved("", &name), Ok(Input::Accept));
        assert_eq!(resolved("   ", &name), Ok(Input::Accept));
        assert!(!name.space_accepts(), "a space is part of the text");
        assert!(ExpectedInput::point().space_accepts());
        assert!(ExpectedInput::command().space_accepts());
    }

    #[test]
    fn at_a_text_prompt_an_offered_keyword_still_comes_first() {
        let expected = ExpectedInput::text().with_keywords(&[CLOSE, Keyword::new("?")]);
        assert_eq!(resolved("c", &expected), Ok(Input::Keyword(CLOSE)));
        assert_eq!(
            resolved("?", &expected),
            Ok(Input::Keyword(Keyword::new("?")))
        );
        assert_eq!(
            resolved("closet", &expected),
            Ok(Input::Text("closet".to_owned()))
        );
    }

    // ── unit suffixes (#113) ──

    use LengthUnit::{Feet, Inches, Metres, Millimetres};

    /// The issue's criterion: `25mm` at a distance prompt in a metre
    /// drawing yields 0.025.
    #[test]
    fn a_length_with_a_unit_is_converted_into_the_drawings_unit() {
        let distance = ExpectedInput::distance();
        assert_eq!(
            resolved_in(Metres, "25mm", &distance),
            Ok(Input::Distance(0.025))
        );
        assert_eq!(
            resolved_in(Millimetres, "2.5m", &distance),
            Ok(Input::Distance(2500.0))
        );
        assert_eq!(
            resolved_in(Millimetres, "1in", &distance),
            Ok(Input::Distance(25.4))
        );
        assert_eq!(
            resolved_in(Inches, "2ft", &distance),
            Ok(Input::Distance(24.0))
        );
        assert_eq!(
            resolved_in(Feet, "6 IN", &distance),
            Ok(Input::Distance(0.5))
        );
        assert_eq!(
            resolved_in(Metres, "-1e3mm", &distance),
            Ok(Input::Distance(-1.0))
        );
        assert_eq!(
            resolved_in(Metres, "3m", &distance),
            Ok(Input::Distance(3.0))
        );
    }

    /// A bare number is unchanged in meaning, whatever the drawing's unit.
    #[test]
    fn a_bare_number_means_what_it_always_meant() {
        for unit in LengthUnit::ALL {
            assert_eq!(
                resolved_in(unit, "25", &ExpectedInput::distance()),
                Ok(Input::Distance(25.0))
            );
            assert_eq!(
                resolved_in(unit, "10,20", &ExpectedInput::point()),
                point(10.0, 20.0)
            );
            assert_eq!(
                resolved_in(unit, "1e3", &ExpectedInput::distance()),
                Ok(Input::Distance(1000.0)),
                "an exponent is not a suffix"
            );
        }
        assert_eq!(
            resolved("25", &ExpectedInput::distance()),
            Ok(Input::Distance(25.0))
        );
    }

    #[test]
    fn coordinates_and_polar_distances_take_units_and_angles_do_not() {
        let expected = ExpectedInput::point().with_direct_distance();
        assert_eq!(
            resolved_in(Metres, "250mm,1.5", &expected),
            point(0.25, 1.5)
        );
        assert_eq!(
            resolved_in(Millimetres, "@1m,2cm", &expected),
            Ok(Input::Point(PointInput::RelativeCartesian(Vec2::new(
                1000.0, 20.0
            ))))
        );
        assert_eq!(
            resolved_in(Millimetres, "@1in<45", &expected),
            Ok(Input::Point(PointInput::RelativePolar {
                distance: 25.4,
                angle_degrees: 45.0
            }))
        );
        assert_eq!(
            resolved_in(Metres, "500mm", &expected),
            Ok(Input::DirectDistance(0.5))
        );
        // An angle is in degrees: a unit of length on it is not understood.
        assert_eq!(
            message_in(Millimetres, "@10<45mm", &expected),
            "A point is required."
        );
        assert_eq!(
            message_in(Millimetres, "45mm", &ExpectedInput::angle()),
            "An angle or a point is required."
        );
    }

    #[test]
    fn an_unknown_unit_and_a_unitless_drawing_each_say_what_is_wrong() {
        let distance = ExpectedInput::distance();
        let not_a_unit = |suffix: &str| {
            format!("\"{suffix}\" is not a unit of length. Use mm, cm, m, in, or ft.")
        };
        assert_eq!(message_in(Metres, "25km", &distance), not_a_unit("km"));
        assert_eq!(
            message_in(Metres, "25 parsecs", &distance),
            not_a_unit("parsecs")
        );
        assert_eq!(message("25km", &distance), not_a_unit("km"));
        assert_eq!(
            message_in(Metres, "10,5furlongs", &ExpectedInput::point()),
            not_a_unit("furlongs")
        );
        // The diagnostic points at the suffix.
        assert_eq!(
            resolved_in(Metres, "25km", &distance).unwrap_err().position,
            2
        );

        let no_unit = |typed: &str| {
            format!(
                "This drawing has no unit, so \"{typed}\" cannot be converted. Set one with UNITS."
            )
        };
        assert_eq!(message("25mm", &distance), no_unit("25mm"));
        assert_eq!(message("10mm,5", &ExpectedInput::point()), no_unit("10mm"));
        assert_eq!(
            message("3ft", &ExpectedInput::point().with_direct_distance()),
            no_unit("3ft")
        );
        // Words are still not numbers, and say so the usual way.
        assert_eq!(
            message_in(Metres, "mm", &distance),
            "A distance or a point is required."
        );
        assert_eq!(
            message_in(Metres, "abc", &distance),
            "A distance or a point is required."
        );
    }

    /// #563: finite as typed, not in the drawing's unit.
    #[test]
    fn a_number_out_of_range_is_said_to_be() {
        use LengthUnit::Millimetres;
        let message =
            |text: &str, expected: &ExpectedInput| message_in(Millimetres, text, expected);
        for (text, expected, said) in [
            (
                "1e306m",
                ExpectedInput::distance(),
                "\"1e306m\" is out of range.",
            ),
            (
                "1e306m,0",
                ExpectedInput::point(),
                "\"1e306m\" is out of range.",
            ),
            (
                "@1e306m<45",
                ExpectedInput::point(),
                "\"1e306m\" is out of range.",
            ),
            (
                "1e400,0",
                ExpectedInput::point(),
                "\"1e400\" is out of range.",
            ),
        ] {
            assert_eq!(message(text, &expected), said, "{text}");
        }
    }

    #[test]
    fn a_factor_is_a_plain_number_and_takes_no_unit() {
        let factor = ExpectedInput::factor();
        assert_eq!(resolved_in(Metres, "2", &factor), Ok(Input::Distance(2.0)));
        // A zoom factor is classically written with an x (#180).
        assert_eq!(resolved_in(Metres, "2x", &factor), Ok(Input::Distance(2.0)));
        assert_eq!(
            resolved_in(Metres, "0.5X", &factor),
            Ok(Input::Distance(0.5))
        );
        assert!(resolved_in(Metres, "x", &factor).is_err());
        assert!(resolved_in(Metres, "2xx", &factor).is_err());
        assert_eq!(
            resolved_in(Metres, "0.5", &factor),
            Ok(Input::Distance(0.5))
        );
        assert_eq!(
            message_in(Metres, "2mm", &factor),
            "A distance or a point is required."
        );
        // It can still be given by pointing, like any distance.
        assert_eq!(resolved_in(Metres, "3,4", &factor), point(3.0, 4.0));
    }

    proptest! {
        /// A number with a known unit, typed in a drawing with a unit, is
        /// always a distance: the number times a fixed ratio.
        #[test]
        fn a_number_with_a_unit_is_always_a_length(
            value in -1e6..1e6f64,
            from in proptest::sample::select(LengthUnit::ALL.to_vec()),
            to in proptest::sample::select(LengthUnit::ALL.to_vec()),
        ) {
            let typed = format!("{value}{}", from.suffix());
            let got = resolve(&typed, &ExpectedInput::distance(), &aliases(), Some(to));
            prop_assert_eq!(got, Ok(Input::Distance(from.convert(value, to))));
        }

        /// Whatever is typed at a text prompt comes back as text — the same
        /// characters, less the spaces around them — or as Enter.
        #[test]
        fn a_text_prompt_never_refuses_and_never_changes_the_text(text in "\\PC*") {
            match resolve(&text, &ExpectedInput::text(), &aliases(), None) {
                Ok(Input::Text(got)) => prop_assert_eq!(got, text.trim()),
                Ok(Input::Accept) => prop_assert!(text.trim().is_empty()),
                other => prop_assert!(false, "{:?}", other),
            }
        }

        #[test]
        fn resolution_is_deterministic_and_never_panics(
            text in "\\PC*",
            unit in proptest::option::of(proptest::sample::select(LengthUnit::ALL.to_vec())),
        ) {
            let aliases = aliases();
            let contexts = [
                ExpectedInput::command(),
                ExpectedInput::point().with_keywords(&[CLOSE, UNDO]).with_direct_distance(),
                ExpectedInput::distance().with_keywords(&[Keyword::new("2P")]),
                ExpectedInput::angle(),
                ExpectedInput::new(InputKind::Nothing).with_keywords(&[CLOSE]),
                ExpectedInput::text(),
                ExpectedInput::text().with_keywords(&[CLOSE, Keyword::new("?")]),
                ExpectedInput::factor(),
            ];
            for expected in &contexts {
                prop_assert_eq!(resolve(&text, expected, &aliases, unit), resolve(&text, expected, &aliases, unit));
            }
        }
    }
}
