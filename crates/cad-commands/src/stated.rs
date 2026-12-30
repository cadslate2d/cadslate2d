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

/// Words that make a ratio after them a slope, by what they contain, in the
/// languages the corpus asks in.
const SLOPES: [&str; 9] = [
    "slope", "gradient", "ramp", "pitch", "inclin", "decliv", "caimento", "talude", "pendente",
];

/// Whole words that make a ratio on either side of them no scale (#605): a
/// slope, a taper, the parts of a mix. Whole, for a battery is no batter, a
/// mixed-use building no mix, and a pitched roof is drawn at a scale.
const RATIOS: &[&str] = &[
    "slope",
    "slopes",
    "sloped",
    "sloping",
    "gradient",
    "gradients",
    "ramp",
    "ramps",
    "pitch",
    "incline",
    "inclination",
    "taper",
    "tapers",
    "batter",
    "batters",
    "mix",
    "mixes",
    "inclinação",
    "inclinações",
    "inclinacao",
    "inclinacoes",
    "declive",
    "declives",
    "declividade",
    "declividades",
    "caimento",
    "caimentos",
    "rampa",
    "rampas",
    "pendente",
    "talude",
    "taludes",
    "conicidade",
];

/// Words that do so only directly beside the ratio: a tapered shaft may be
/// drawn at 1:1, and `traço` is a mix in `traço 1:2:4` and a line in
/// `traço-ponto, 1:50`.
const BESIDE: &[&str] = &["tapered", "tapering", "traço", "traco"];

/// Words that make a ratio beside them a scale: the word itself, and what
/// is drawn at one.
const SCALES: &[&str] = &["scale", "scales", "escala", "escalas"];
const DRAWN: &[&str] = &[
    "plan",
    "plans",
    "section",
    "sections",
    "elevation",
    "elevations",
    "detail",
    "details",
    "drawing",
    "view",
    "inset",
    "planta",
    "plantas",
    "corte",
    "cortes",
    "fachada",
    "detalhe",
    "desenho",
];

/// Words that end what is said of the ratio before them: a plan at 1:50 *of*
/// a ramp is not at a slope. Not `de`, for `1:20 de inclinação` is one.
const JOINING: &[&str] = &[
    "of",
    "on",
    "in",
    "at",
    "with",
    "and",
    "or",
    "to",
    "for",
    "from",
    "by",
    "the",
    "a",
    "an",
    "is",
    "are",
    "showing",
    "da",
    "do",
    "das",
    "dos",
    "com",
    "e",
    "ou",
    "em",
    "na",
    "no",
    "nas",
    "nos",
    "para",
    "por",
    "um",
    "uma",
    "o",
    "os",
    "as",
    "é",
    "mostrando",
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
    // Where the words said of the ratio before end, which are none of the
    // next one's.
    let mut told = 0;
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
        // A slope, a taper, a mix: said of it, whatever its numbers are.
        let is_slope = is_slope(&chars, start, to, &mut told);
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
        if is_slope || !DRAFTING.contains(&n) {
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

/// Whether the ratio at `start..end` is said to be a slope, or another
/// proportion that is no scale (#605): in the words after it, `1:2 side
/// slopes`, or by the nearest word before it that says what it is, `talude
/// 1:2`. `told` is where the words said of an earlier ratio end, for a slope
/// said of one, `a 1:20 slope at 1:50`, is not said of the next.
fn is_slope(chars: &[char], start: usize, end: usize, told: &mut usize) -> bool {
    let is_word = |c: &char| c.is_alphanumeric();
    let lower = |word: &[char]| word.iter().collect::<String>().to_lowercase();
    // The words before it, in its own sentence.
    let near = start.saturating_sub(24).max(*told).min(start);
    let ends_sentence = |at: &usize| {
        let next = chars[at + 1..start].iter().find(|c| !c.is_whitespace());
        ".!?".contains(chars[*at]) && next.is_some_and(|c| c.is_uppercase())
    };
    let from = (near..start)
        .rev()
        .find(ends_sentence)
        .map_or(near, |at| at + 1);
    let before: Vec<String> = chars[from..start]
        .split(|c| !is_word(c))
        .filter(|word| !word.is_empty())
        .map(lower)
        .collect();
    // The words after it, up to what says something else. Two ratios share
    // the words after them both: `1:2 and 1:5 side slopes`.
    let mut after: Vec<(String, usize)> = Vec::new();
    let mut shared = false;
    let mut ratio_end = end;
    let mut at = end;
    while after.len() < 3 {
        let gap = chars[at..].iter().take_while(|c| !is_word(c)).count();
        // The colon of a mix, `1:2:4`, is its own; another is the next
        // ratio's.
        if chars[at..at + gap]
            .iter()
            .any(|c| ",;.!?()\n".contains(*c) || (*c == ':' && at != ratio_end))
        {
            break;
        }
        at += gap;
        let length = chars[at..].iter().take_while(|c| is_word(c)).count();
        let word = lower(&chars[at..at + length]);
        at += length;
        if after.is_empty()
            && ["and", "or", "to", "e", "ou", "a"].contains(&word.as_str())
            && let Some(next) = ratio_after(chars, at)
        {
            shared = true;
            ratio_end = next;
            at = next;
            continue;
        }
        if length == 0 || JOINING.contains(&word.as_str()) {
            break;
        }
        after.push((word, at));
    }
    let a_scale = |word: &str| SCALES.contains(&word) || DRAWN.contains(&word);
    let says = |word: &String| {
        let slope =
            RATIOS.contains(&word.as_str()) || SLOPES.iter().any(|stem| word.contains(stem));
        (slope || a_scale(word)).then_some(slope)
    };
    let last = before
        .iter()
        .rev()
        .find(|word| !["of", "is", "at", "de", "em", "é"].contains(&word.as_str()));
    // `Scale 1:50`, `scale of 1:50`: said outright.
    if last.is_some_and(|word| SCALES.contains(&word.as_str()))
        || after.iter().any(|(word, _)| a_scale(word))
    {
        return false;
    }
    // `A plan at 1:50 and 1:20 slopes`: the words shared are the second's
    // alone. Those of `a plan with 1:2 and 1:5 slopes` are of both.
    let of_the_next = shared
        && before
            .iter()
            .rev()
            .take_while(|word| !["with", "com"].contains(&word.as_str()))
            .find_map(says)
            == Some(false);
    let named = after.iter().enumerate().rev().find(|(i, (word, _))| {
        RATIOS.contains(&word.as_str()) || (*i == 0 && BESIDE.contains(&word.as_str()))
    });
    if let Some((_, (_, end))) = named
        && !of_the_next
    {
        // The words both share are left for the next to read.
        if !shared {
            *told = *end;
        }
        return true;
    }
    let parted = chars[from..start]
        .iter()
        .rev()
        .take_while(|c| !is_word(c))
        .any(|c| ",;.".contains(*c));
    (!parted && last.is_some_and(|word| BESIDE.contains(&word.as_str())))
        || before.iter().rev().find_map(says).unwrap_or(false)
}

/// Where the ratio ends that begins at `at`, spaces aside: the `1:5` of
/// `1:2 and 1:5`.
fn ratio_after(chars: &[char], at: usize) -> Option<usize> {
    let spaces = |at: usize| at + chars[at..].iter().take_while(|c| **c == ' ').count();
    let number = |at: usize| {
        let is_digit = |i: &usize| chars.get(*i).is_some_and(char::is_ascii_digit);
        let is_part = |i: &usize| {
            is_digit(i)
                || (chars.get(*i).is_some_and(|c| SEPARATORS.contains(c)) && is_digit(&(i + 1)))
        };
        is_digit(&at).then(|| (at..).take_while(is_part).count() + at)
    };
    let colon = spaces(number(spaces(at))?);
    (chars.get(colon) == Some(&':'))
        .then(|| number(spaces(colon + 1)))
        .flatten()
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

        /// Ratios among the words that say what they are (#605).
        #[test]
        fn any_ratios_among_words_are_read_without_a_panic(
            text in "((1:2|:4|5:1|1 : 2.|slope|mix|scale|and|de|É|[ .,]) ?){0,10}"
        ) {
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

    /// #605: the word that says a ratio is a slope comes after it as often
    /// as before, and what it says of one it does not say of the next.
    #[test]
    fn a_slope_a_taper_or_a_mix_is_not_a_scale_and_does_not_hide_one() {
        for (text, scales) in [
            ("a dam with 1:2 side slopes on A3", &[][..]),
            ("a 1:20 slope to the drain", &[]),
            ("talude 1:2", &[]),
            ("taper 1:10 shaft", &[]),
            ("conicidade 1:20", &[]),
            ("a concrete mix 1:2 on A3", &[]),
            ("a 1:2:4 mix", &[]),
            ("side slopes (1:2)", &[]),
            ("rampa com 1:20 de inclinação", &[]),
            ("declividade de 1:100", &[]),
            ("side slopes of 1:2 and 1:5", &[]),
            ("1:2 upstream slope, 1:5 downstream slope", &[]),
            // Two that share the words after them.
            ("a dam with 1:2 and 1:5 side slopes", &[]),
            ("a dam section with 1:2 and 1:5 side slopes", &[]),
            ("1:2 or 1:5 slopes", &[]),
            ("1:2 to 1 : 2.5 slopes", &[]),
            ("com 1:2 e 1:5 de inclinação", &[]),
            ("a plan at 1:50 and 1:20 slopes", &[50.0]),
            ("plan of a house at 1:50 and 1:20 slopes", &[50.0]),
            ("a plan and details at 1:50 and 1:20", &[50.0, 20.0]),
            // Other forms of the words, and without their accents.
            ("a 1:10 tapered shaft", &[]),
            ("a shaft tapered 1:10", &[]),
            ("1:2 sloping sides", &[]),
            ("1:2 sloped sides", &[]),
            ("piso com 1:20 de inclinacao", &[]),
            ("concreto traço 1:2:4", &[]),
            ("concreto traco 1:2", &[]),
            // A scale beside a slope.
            ("a 1:20 slope, scale 1:50", &[50.0]),
            ("a 1:20 slope at 1:50 on A3", &[50.0]),
            ("a 1:12 ramp at 1:50", &[50.0]),
            ("slope 1:20 at scale 1:50", &[50.0]),
            ("scale 1:50, 1:20 slope", &[50.0]),
            ("escala 1:50 rampa de acesso com 1:20", &[50.0]),
            ("drawn to scale with 1:2 side slopes", &[]),
            ("A house with a ramp. Drawn at 1:50.", &[50.0]),
            // What is drawn at the scale, not at the slope.
            ("a plan at 1:50 of a house with a ramp", &[50.0]),
            ("planta 1:50 da rampa", &[50.0]),
            ("a 1:20 ramp detail", &[20.0]),
            ("the ramp in plan at 1:50", &[50.0]),
            ("1:100 roof slope plan", &[100.0]),
            // Words with those of a proportion in them.
            ("a battery room at 1:50", &[50.0]),
            ("a mixed-use building at 1:100", &[100.0]),
            ("a tapered shaft at 1:1", &[1.0]),
            ("eixos em traço-ponto, 1:50 em A3", &[50.0]),
            ("eixos em traço, 1:50 em A3", &[50.0]),
        ] {
            let read = stated(text).scales;
            assert_eq!(read.len(), scales.len(), "{text}: {read:?}");
            for (read, n) in read.iter().zip(scales) {
                assert!(close(*read, 1.0 / n), "{text}: {read}");
            }
        }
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
