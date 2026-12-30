//! What a request states of its sheet (#358): the paper it names, which way
//! up, and the scales it gives. A model short of room has answered with
//! another sheet or scale than the one asked for — A1 for an A2, 1:300 for
//! a 1:200 inset — and said so only in passing. What is stated is read from
//! the request's words here, held against the answer by the review, and
//! never advised away: what does not fit is said, not changed.
//!
//! Read conservatively: a paper only when the request names exactly one,
//! a scale only as a drafter writes one (`1:50`, `2:1`) and not a slope.

use cad_intent::{Intent, Operation, PaperSize};

/// What a request states of its sheet; empty when it states nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stated {
    pub paper: Option<PaperSize>,
    /// Portrait (`true`) or landscape (`false`), when the request says.
    pub portrait: Option<bool>,
    /// Each scale it gives, paper to real: 0.02 for 1:50.
    pub scales: Vec<f64>,
}

/// The scales a drafter gives, 1:N or N:1: a ratio not among them — a
/// slope of 1:12, a time of 10:30 — is not read as one.
const DRAFTING: [f64; 26] = [
    1.0, 2.0, 2.5, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 75.0, 100.0, 125.0, 150.0, 200.0,
    250.0, 300.0, 400.0, 500.0, 750.0, 1000.0, 1250.0, 2000.0, 2500.0, 5000.0,
];

/// What separates a number's thousands or its decimals: English writes
/// `2,500.5`, and Portuguese `2.500,5`.
const SEPARATORS: [char; 2] = ['.', ','];

/// Words that make a ratio a slope, in the languages the corpus asks in.
const SLOPES: [&str; 9] = [
    "slope", "gradient", "ramp", "pitch", "inclin", "declive", "caimento", "rampa", "pendente",
];

impl Stated {
    pub fn is_empty(&self) -> bool {
        self.paper.is_none() && self.portrait.is_none() && self.scales.is_empty()
    }
}

/// What `prompt` states of its sheet.
pub fn stated(prompt: &str) -> Stated {
    let chars: Vec<char> = prompt.chars().collect();
    let word = |c: char| c.is_alphanumeric();
    // Papers: `A0` to `A4` as a word of their own.
    let mut papers: Vec<PaperSize> = Vec::new();
    for i in 0..chars.len().saturating_sub(1) {
        let before = i == 0 || !word(chars[i - 1]);
        let after = chars.get(i + 2).is_none_or(|c| !word(*c));
        if chars[i] == 'A' && before && after {
            let paper = match chars[i + 1] {
                '0' => Some(PaperSize::A0),
                '1' => Some(PaperSize::A1),
                '2' => Some(PaperSize::A2),
                '3' => Some(PaperSize::A3),
                '4' => Some(PaperSize::A4),
                _ => None,
            };
            if let Some(paper) = paper
                && !papers.contains(&paper)
            {
                papers.push(paper);
            }
        }
    }
    let lower = prompt.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let portrait = match (
        says(&["portrait", "retrato"]),
        says(&["landscape", "paisagem"]),
    ) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    };
    // Scales: digits, a colon, digits, neither run touching more digits.
    let mut scales: Vec<f64> = Vec::new();
    // The digits at `from` and the separators among them, reading on by
    // `step`, and where the run begins and ends.
    let run = |from: usize, step: isize| -> (usize, usize) {
        let mut at = from;
        while let Some(next) = at.checked_add_signed(step)
            && chars
                .get(next)
                .is_some_and(|c| c.is_ascii_digit() || SEPARATORS.contains(c))
        {
            at = next;
        }
        while SEPARATORS.contains(&chars[at]) {
            at = at.saturating_add_signed(-step);
        }
        (from.min(at), from.max(at) + 1)
    };
    let colon = |c: Option<&char>| c == Some(&':');
    let comma = |from: usize, to: usize| (from..to).rev().find(|i| chars[*i] == ',');
    for (i, c) in chars.iter().enumerate() {
        if *c != ':' || i == 0 {
            continue;
        }
        // Nothing but spaces before the colon: no number to its left (#368).
        let spaces = chars[..i].iter().rev().take_while(|c| **c == ' ').count();
        let Some(left) = i.checked_sub(1 + spaces) else {
            continue;
        };
        let right = i + 1 + chars[i + 1..].iter().take_while(|c| **c == ' ').count();
        if right >= chars.len() || !chars[left].is_ascii_digit() || !chars[right].is_ascii_digit() {
            continue;
        }
        let (mut start, end) = run(left, -1);
        let (from, mut to) = run(right, 1);
        // Scales listed with no space, `1:50,1:200`: the comma between two
        // colons is the list's, and so is one after what is no scale's
        // number, `A2,1:50`, or after a digit that ends a word, `A2,5:1`.
        let listed = colon(chars[..start].iter().rev().find(|c| **c != ' '));
        let ends_word = start > 0 && chars[start - 1].is_alphabetic();
        let is_scales = |from: usize, to: usize| {
            numeral(&chars[from..to]).is_some_and(|n| DRAFTING.contains(&n))
        };
        if let Some(at) = comma(start, end)
            && (listed || ends_word || !is_scales(start, end))
        {
            start = at + 1;
        }
        if let Some(at) = comma(from, to)
            && colon(chars[to..].iter().find(|c| **c != ' '))
        {
            to = at;
        }
        let (Some(paper), Some(real)) = (numeral(&chars[start..end]), numeral(&chars[from..to]))
        else {
            continue;
        };
        let ratio = paper / real;
        // A drafter's scale has a 1 on one side: 1:50, 5:1.
        let n = if chars[start..end] == ['1'] {
            real
        } else if chars[from..to] == ['1'] {
            paper
        } else {
            continue;
        };
        if !DRAFTING.contains(&n) {
            continue;
        }
        // A slope said just before it is not a scale.
        let lead: String = chars[start.saturating_sub(24)..start].iter().collect();
        if SLOPES.iter().any(|s| lead.to_lowercase().contains(s)) {
            continue;
        }
        if !scales.iter().any(|s| close(*s, ratio)) {
            scales.push(ratio);
        }
    }
    Stated {
        paper: (papers.len() == 1).then(|| papers[0]),
        portrait,
        scales,
    }
}

/// A number as either language writes it (#604): a separator before exactly
/// three digits separates thousands, and any other is the decimal sign,
/// whichever of the two it is. `0.500` has no thousands. `None` for digits
/// grouped as no number is.
fn numeral(text: &[char]) -> Option<f64> {
    let groups: Vec<String> = text
        .split(|c| SEPARATORS.contains(c))
        .map(|group| group.iter().collect())
        .collect();
    let (whole, rest) = groups.split_first()?;
    let grouped = whole.len() <= 3 && !whole.starts_with('0');
    let (thousands, decimals) = match rest.split_last() {
        Some((last, before)) if last.len() != 3 || !grouped => (before, last.as_str()),
        _ => (rest, "0"),
    };
    if !thousands.is_empty() && !(grouped && thousands.iter().all(|group| group.len() == 3)) {
        return None;
    }
    format!("{whole}{}.{decimals}", thousands.concat())
        .parse()
        .ok()
}

fn close(a: f64, b: f64) -> bool {
    (a / b - 1.0).abs() < 1e-9
}

/// The ratio `text` is, paper to real, when it is meant to be nothing else:
/// `1:48`, `2:1`, any at all, and not a common one alone as in prose (#606).
/// A scale among other words, `scale 1:50`, is read as [`stated`] reads it.
pub fn ratio(text: &str) -> Option<f64> {
    let number = |text: &str| {
        let digits: Vec<char> = text.trim().chars().collect();
        let written = digits.first().is_some_and(char::is_ascii_digit)
            && digits
                .iter()
                .all(|c| c.is_ascii_digit() || SEPARATORS.contains(c));
        written.then(|| numeral(&digits)).flatten()
    };
    let whole = text.split_once(':').and_then(|(paper, real)| {
        let ratio = number(paper)? / number(real)?;
        (ratio.is_finite() && ratio > 0.0).then_some(ratio)
    });
    whole.or_else(|| stated(text).scales.first().copied())
}

/// A ratio as a drafter writes it.
fn written(ratio: f64) -> String {
    crate::compose::ratio_text(ratio)
}

/// Where `intent`, a sheet, departs from what was `stated`: each a sentence
/// a model can act on. Nothing when it draws no sheet.
pub fn departures(intent: &Intent, stated: &Stated) -> Vec<String> {
    departed(intent, stated)
        .into_iter()
        .map(|(finding, _)| finding)
        .collect()
}

/// The same departures as the user is told them, when an answer still
/// makes them: what was asked, and what the sheet is instead.
pub fn departures_said(intent: &Intent, stated: &Stated) -> Vec<String> {
    departed(intent, stated)
        .into_iter()
        .map(|(_, said)| said)
        .collect()
}

/// Each departure: what the model is told, and what the user is.
fn departed(intent: &Intent, stated: &Stated) -> Vec<(String, String)> {
    let blocks: Vec<(PaperSize, bool, f64)> = intent
        .operations
        .iter()
        .filter_map(|op| match op {
            Operation::TitleBlock {
                paper,
                portrait,
                scale,
                ..
            } => Some((*paper, *portrait, scale.unwrap_or(1.0))),
            _ => None,
        })
        .collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let way = |portrait: bool| if portrait { "portrait" } else { "landscape" };
    if let Some(asked) = stated.paper
        && let Some((paper, _, _)) = blocks.iter().find(|(paper, _, _)| *paper != asked)
    {
        out.push((
            format!(
                "The request asks for an {asked:?} sheet, and the title block is {paper:?}. Keep {asked:?}: if what is asked does not fit on it, keep {asked:?} anyway and say in `reply` what does not fit, rather than choosing another sheet."
            ),
            format!("You asked for {asked:?}; this sheet is {paper:?}."),
        ));
    }
    if let Some(asked) = stated.portrait
        && let Some((_, portrait, _)) = blocks.iter().find(|(_, portrait, _)| *portrait != asked)
    {
        out.push((
            format!(
                "The request asks for a {} sheet, and the title block is {}. Keep it {}.",
                way(asked),
                way(*portrait),
                way(asked)
            ),
            format!(
                "You asked for {}; this sheet is {}.",
                way(asked),
                way(*portrait)
            ),
        ));
    }
    // Every scale on the sheet: its own, and each view's.
    let mut drawn: Vec<f64> = blocks.iter().map(|(_, _, n)| 1.0 / n).collect();
    drawn.extend(intent.operations.iter().filter_map(|op| match op {
        Operation::View { ratio, .. } => *ratio,
        _ => None,
    }));
    let missing: Vec<f64> = stated
        .scales
        .iter()
        .copied()
        .filter(|s| !drawn.iter().any(|d| close(*d, *s)))
        .collect();
    if !missing.is_empty() {
        let said: Vec<String> = missing.iter().map(|s| written(*s)).collect();
        let found: Vec<String> = drawn.iter().map(|s| written(*s)).collect();
        out.push((
            format!(
                "The request gives the scale {}, and nothing on the sheet is drawn at it: the sheet and its views are at {}. Keep each scale the request gives — the sheet's in the title block's `scale`, a view's in its own `scale` — and if a view does not fit at it, say so in `reply` rather than choosing another.",
                said.join(" and "),
                found.join(", ")
            ),
            format!(
                "You asked for {}; nothing on this sheet is drawn at it ({}).",
                said.join(" and "),
                found.join(", ")
            ),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #368: a colon with only spaces before it reads no scale, and does
    /// not panic.
    #[test]
    fn a_colon_with_nothing_before_it_but_spaces_is_no_scale() {
        for text in [" :5", "  :50", ":50", " : 50", "   :"] {
            assert!(stated(text).scales.is_empty(), "{text:?}");
        }
        assert_eq!(stated(" 1:50").scales, vec![1.0 / 50.0]);
    }

    proptest::proptest! {
        /// `stated` reads a request, a sheet's texts, and a model's checks:
        /// any text is read without a panic (#368).
        #[test]
        fn any_text_is_read_without_a_panic(text in "\\PC{0,40}") {
            let _ = stated(&text);
        }

        /// Spaces, colons, and digits: what a scale is made of, in any
        /// order — a colon first among them.
        #[test]
        fn any_run_of_spaces_colons_and_digits_is_read_without_a_panic(text in "[ :0-9.,]{0,12}") {
            let _ = stated(&text);
        }
    }

    /// #604: thousands and decimals as English and Portuguese write them.
    #[test]
    fn a_scales_number_is_read_with_either_languages_separators() {
        for (text, scales) in [
            ("Planta na escala 1:2.500, folha A1", &[2500.0][..]),
            ("escala 1:5.000", &[5000.0]),
            ("scale 1:1,000", &[1000.0]),
            ("1:1.000", &[1000.0]),
            ("escala 1:2,5", &[2.5]),
            ("scale 1:2.5", &[2.5]),
            ("at 1 : 1,250.", &[1250.0]),
            ("1:1.250, 1:50", &[1250.0, 50.0]),
            ("1:100.", &[100.0]),
            ("1:100,", &[100.0]),
            ("detalhe em 2,5:1", &[1.0 / 2.5]),
            ("a detail at 2.5:1", &[1.0 / 2.5]),
            // Listed with no space between them.
            ("1:50,1:200", &[50.0, 200.0]),
            ("1:2.500,1:500", &[2500.0, 500.0]),
            ("1:2,500,1:500", &[2500.0, 500.0]),
            ("1:20,2.5:1", &[20.0, 1.0 / 2.5]),
            ("1:20,5:1", &[20.0, 1.0 / 5.0]),
            ("A2,1:50", &[50.0]),
            ("A2,5:1", &[1.0 / 5.0]),
            // Not the scale its first digits are.
            ("1:50.000", &[]),
            ("1:50,000", &[]),
            ("1:1,5", &[]),
            ("1:0.500", &[]),
            ("1:1.00.000", &[]),
            ("3.1:50", &[]),
        ] {
            let read = stated(text).scales;
            assert_eq!(read.len(), scales.len(), "{text}: {read:?}");
            for (read, n) in read.iter().zip(scales) {
                assert!(close(*read, 1.0 / n), "{text}: {read}");
            }
        }
    }

    #[test]
    fn the_paper_and_scales_a_request_names_are_read_and_slopes_are_not() {
        let house = stated(
            "A2 portrait sheet; main floor plan at 1:50. Show site and setback lines in a separate 1:200 inset. A ramp at 1:12, slope 1:20, from 10:30.",
        );
        assert_eq!(house.paper, Some(PaperSize::A2));
        assert_eq!(house.portrait, Some(true));
        assert_eq!(house.scales, vec![1.0 / 50.0, 1.0 / 200.0]);
        // Portuguese, an enlargement, spaces round the colon.
        let detail = stated("Folha A3 paisagem na escala 1 : 100, detalhe em 5:1");
        assert_eq!(detail.paper, Some(PaperSize::A3));
        assert_eq!(detail.portrait, Some(false));
        assert_eq!(detail.scales, vec![0.01, 5.0]);
        // Two papers named, or a section A-A, state no paper.
        assert_eq!(stated("on A3 or A2").paper, None);
        assert_eq!(stated("section A-A and B-B, room A12").paper, None);
        assert!(stated("Draw a circle of radius 25").is_empty());
    }

    fn sheet(paper: &str, extra: &str) -> Intent {
        cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
               {{"op": "title_block", "paper": "{paper}", "portrait": true, "scale": 50, "title": "X", "at": [0, 0]}}{extra}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap()
    }

    #[test]
    fn a_sheet_that_departs_from_what_was_stated_is_told_and_one_that_keeps_it_is_not() {
        let asked = stated("A2 portrait sheet; main floor plan at 1:50; a 1:200 inset");
        let inset = |scale: &str| {
            format!(
                r#", {{"op": "view", "id": "site", "placed": "free", "scale": "{scale}", "operations": [
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [10000, 30000]}}]}}"#
            )
        };
        assert_eq!(
            departures(&sheet("A2", &inset("1:200")), &asked),
            Vec::<String>::new()
        );
        let moved = departures(&sheet("A1", &inset("1:300")), &asked);
        assert_eq!(moved.len(), 2, "{moved:?}");
        assert!(
            moved[0].starts_with("The request asks for an A2 sheet, and the title block is A1.")
        );
        assert!(
            moved[1].starts_with(
                "The request gives the scale 1:200, and nothing on the sheet is drawn at it: the sheet and its views are at 1:50, 1:300."
            ),
            "{}",
            moved[1]
        );
        // A site plan at the scale a Portuguese request writes (#604).
        let site = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
               {{"op": "title_block", "paper": "A1", "scale": 2500, "title": "X", "at": [0, 0]}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        let asked_site = stated("Planta na escala 1:2.500, folha A1");
        assert_eq!(departures(&site, &asked_site), Vec::<String>::new());
        // A document that draws no sheet departs from nothing.
        let circle = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [{{"op": "circle", "center": [0, 0], "radius": 5}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        assert!(departures(&circle, &asked).is_empty());
        // And as the user is told it.
        assert_eq!(
            departures_said(&sheet("A1", &inset("1:300")), &asked),
            vec![
                "You asked for A2; this sheet is A1.".to_owned(),
                "You asked for 1:200; nothing on this sheet is drawn at it (1:50, 1:300)."
                    .to_owned()
            ]
        );
    }

    /// #606: a ratio on its own is read whatever it is.
    #[test]
    fn a_ratio_on_its_own_is_read_whatever_it_is() {
        for (text, wanted) in [
            ("1:48", Some(1.0 / 48.0)),
            (" 1 : 12 ", Some(1.0 / 12.0)),
            ("3:1", Some(3.0)),
            ("1:2.500", Some(1.0 / 2500.0)),
            ("1:2,5", Some(1.0 / 2.5)),
            ("scale 1:50", Some(1.0 / 50.0)),
            ("0:5", None),
            ("1:0", None),
            ("1:-5", None),
            ("1:inf", None),
            (":", None),
            ("48", None),
        ] {
            assert_eq!(ratio(text), wanted, "{text}");
        }
    }

    proptest::proptest! {
        #[test]
        fn any_ratio_is_read_without_a_panic(text in "[ :0-9.,a-]{0,12}") {
            let read = ratio(&text);
            assert!(read.is_none_or(|r| r.is_finite() && r > 0.0), "{read:?}");
        }
    }
}
