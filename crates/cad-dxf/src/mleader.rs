//! Reading a MULTILEADER and a MLEADERSTYLE (#240, #242; ADR-0033).
//!
//! A MULTILEADER's geometry is in its context data, between `300
//! CONTEXT_DATA{` and `301 }`. Inside it come:
//! - the content: an MTEXT's words (`290` 1, then `304`), or a block
//!   (`296` 1, then its record's handle, `341`, and its scale, `16`);
//!   an MTEXT has a fill behind it when `292` is 1, whatever `291` — the
//!   canvas's colour rather than its own (`91`) — says;
//! - then each leader root, between `302 LEADER{` and `303 }`: the last
//!   leader point (`10`, `20`) — our landing — the dogleg's direction and
//!   length, and its leader lines, each between `304 LEADER_LINE{` and
//!   `305 }`, their vertices (`10`, `20`) from the arrowhead's tip.
//!
//! Before the content stand the object's overall scale (`40`) and its text
//! height as drawn, at that scale (`41`): the style's, or its own (#640).
//!
//! After the context data, `340` names the style by handle and `170` the
//! leaders' kind. What the drawing does not hold is reported, not guessed
//! at.

use cad_core::Point2;
use std::collections::HashMap;

use cad_document::{BlockId, MLeaderContent, MLeaderEntity, MLeaderStyle, MLeaderStyleId};

use crate::text_codes::plain_mtext;

/// A second leader root, its leaders brought to the first's landing.
pub(crate) const SECOND_ROOT: &str = "(MULTILEADER with two roots)";
/// A block note of a block the file does not define: the note left out.
pub(crate) const UNDEFINED_BLOCK: &str = "(MULTILEADER of an undefined block)";
/// Spline leaders, read straight through their points.
pub(crate) const SPLINE_LEADER: &str = "(MULTILEADER spline leader)";
/// A fill behind the note's words: they are kept, and what it hid shows.
pub(crate) const BACKGROUND: &str = "(MULTILEADER text background)";

/// A multileader drawn at a scale or a text height of its own, where no style
/// could be made for it: it is drawn by the style it names.
pub(crate) const OWN_SIZES: &str = "(MULTILEADER with sizes of its own)";

/// How far, as a part of itself, a size may be from the style's and still
/// be it: sizes are written after a multiplication.
const SAME_SIZE: f64 = 1e-6;

/// The sizes a multileader is drawn at, as its record gives them: a scale
/// and a height that are positive numbers, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sizes {
    /// The overall scale (40 in the context data).
    pub scale: Option<f64>,
    /// The words' height as drawn (41); none for a note without words.
    pub text_height: Option<f64>,
}

impl Sizes {
    /// The style that draws a multileader of `style` at these sizes, when
    /// `style` itself does not (#640): named for what differs, as `Standard
    /// at 10` or `Standard at 10 with text 5`. A drawing scaled in the
    /// program that wrote it, or an annotative note, is one of these.
    pub fn own_style(self, style: &MLeaderStyle) -> Option<MLeaderStyle> {
        let differs = |a: f64, b: f64| (a - b).abs() > SAME_SIZE * b.abs();
        let mut own = style.clone();
        if let Some(scale) = self.scale.filter(|scale| differs(*scale, style.scale)) {
            own.scale = scale;
            own.name.push_str(&format!(" at {scale}"));
        }
        let words = own.scaled().text_height;
        if let Some(height) = self.text_height.filter(|height| differs(*height, words)) {
            own.text_height = height / own.scale;
            own.name
                .push_str(&format!(" with text {}", own.text_height));
        }
        (own != *style).then_some(own)
    }
}

/// What a MULTILEADER record holds that the drawing keeps.
pub(crate) struct Read {
    pub mleader: MLeaderEntity,
    /// The style's handle, to be found among the MLEADERSTYLE objects.
    pub style: Option<String>,
    /// Report keys for what was left out.
    pub dropped: Vec<&'static str>,
    /// Whether the note's formatting (a height, a colour) was left out.
    pub formatting_dropped: bool,
    /// A block note's BLOCK_RECORD handle, upper case, to be found among
    /// the file's blocks; its content holds the scale until then.
    pub block: Option<String>,
    /// How large it is drawn, to be held against its style's.
    pub sizes: Sizes,
}

/// The multileader the groups describe, or `None` when they make none: no
/// leader line, or a point that is not a number.
pub(crate) fn read(raw: &[(i32, String)]) -> Option<Read> {
    let number = |value: &str| value.trim().parse::<f64>().ok();
    let positive = |value| number(value).filter(|size| size.is_finite() && *size > 0.0);
    let mut dropped = Vec::new();
    let mut formatting_dropped = false;
    let mut leaders: Vec<Vec<Point2>> = Vec::new();
    let mut landing: Option<Point2> = None;
    let mut text: Option<String> = None;
    let mut has_text = false;
    let mut has_fill = false;
    let mut has_block = false;
    let mut block: Option<String> = None;
    let mut block_scale: Option<f64> = None;
    let mut style = None;
    let mut sizes = Sizes::default();
    let mut roots = 0;
    // Where we are: in the context data, a root, a line.
    let (mut context, mut root, mut line) = (false, false, false);
    let mut x: Option<f64> = None;
    let mut current: Vec<Point2> = Vec::new();
    for (code, value) in raw {
        match (*code, value.trim()) {
            (300, "CONTEXT_DATA{") => context = true,
            (301, "}") if context => context = false,
            (302, "LEADER{") if context => {
                root = true;
                roots += 1;
                if roots == 2 {
                    dropped.push(SECOND_ROOT);
                }
            }
            (303, "}") if root => root = false,
            (304, "LEADER_LINE{") if root => {
                line = true;
                current.clear();
            }
            (305, "}") if line => {
                line = false;
                if !current.is_empty() {
                    leaders.push(std::mem::take(&mut current));
                }
            }
            (10, value) if line || (root && roots == 1 && landing.is_none()) => x = number(value),
            (20, value) => {
                if let (Some(px), Some(py)) = (x.take(), number(value)) {
                    let point = Point2::new(px, py);
                    if line {
                        current.push(point);
                    } else if root && roots == 1 && landing.is_none() {
                        landing = Some(point);
                    }
                }
            }
            // Outside the roots, whose own 40 is a dogleg's length.
            (40, value) if context && !root && sizes.scale.is_none() => {
                sizes.scale = positive(value);
            }
            (41, value) if context && !root && sizes.text_height.is_none() => {
                sizes.text_height = positive(value);
            }
            (290, flag) if context && !root && !has_text && text.is_none() => {
                has_text = flag == "1";
            }
            (304, _) if context && !root && has_text && text.is_none() => {
                let (words, dropped_here) = plain_mtext(value);
                formatting_dropped |= dropped_here;
                text = Some(words);
            }
            (292, flag) if context && !root => has_fill = flag == "1",
            (296, "1") if context && !root => has_block = true,
            (341, handle) if context && !root && has_block && block.is_none() => {
                block = Some(handle.to_uppercase());
            }
            (16, scale) if context && !root && has_block && block_scale.is_none() => {
                block_scale = number(scale);
            }
            (340, handle) if !context && style.is_none() => style = Some(handle.to_uppercase()),
            // The leader type after the context data: 2 is a spline.
            (170, "2") if !context && roots > 0 => dropped.push(SPLINE_LEADER),
            _ => {}
        }
    }
    let landing = landing?;
    if leaders.is_empty() || !landing.is_finite() {
        return None;
    }
    let content = match (text, &block) {
        (Some(words), _) if !words.trim().is_empty() => MLeaderContent::Text(words),
        // The block is found by its handle once the file is read.
        (_, Some(_)) => MLeaderContent::Block {
            block: BlockId::FIRST,
            scale: block_scale
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .unwrap_or(1.0),
        },
        _ => MLeaderContent::None,
    };
    if !matches!(content, MLeaderContent::Text(_)) {
        sizes.text_height = None;
    }
    if has_fill && matches!(content, MLeaderContent::Text(_)) {
        dropped.push(BACKGROUND);
    }
    let mleader = MLeaderEntity {
        leaders,
        landing,
        content,
        style: MLeaderStyleId::FIRST,
    };
    mleader.check().ok()?;
    let block = match mleader.content {
        MLeaderContent::Block { .. } => block,
        _ => None,
    };
    Some(Read {
        mleader,
        style,
        dropped,
        formatting_dropped,
        block,
        sizes,
    })
}

/// A MLEADERSTYLE object's values, under `name`: the arrowhead size (44),
/// the landing gap (42), the dogleg (43, none unless 291 is 1), the text
/// height (45), the block a new note is (343, by the handle of its record,
/// named through `blocks`) and its scale (47), and the scale of them all
/// (142; 1 where it is 0, which leaves it to each multileader). `None` when
/// the values are none a multileader can be drawn by.
pub(crate) fn read_style(
    raw: &[(i32, String)],
    name: &str,
    blocks: &HashMap<String, String>,
) -> Option<MLeaderStyle> {
    let value = |code: i32| {
        raw.iter()
            .find(|(c, _)| *c == code)
            .and_then(|(_, value)| value.trim().parse::<f64>().ok())
    };
    let defaults = MLeaderStyle::named(name);
    let dogleg = raw
        .iter()
        .find(|(code, _)| *code == 291)
        .is_none_or(|(_, on)| on.trim() != "0");
    let style = MLeaderStyle {
        arrow_size: value(44).unwrap_or(defaults.arrow_size),
        landing_gap: value(42).unwrap_or(defaults.landing_gap),
        dogleg_length: if dogleg {
            value(43).unwrap_or(defaults.dogleg_length)
        } else {
            0.0
        },
        text_height: value(45).unwrap_or(defaults.text_height),
        block: raw
            .iter()
            .find(|(code, _)| *code == 343)
            .and_then(|(_, handle)| blocks.get(&handle.trim().to_uppercase()))
            .cloned(),
        block_scale: value(47).unwrap_or(defaults.block_scale),
        scale: value(142)
            .filter(|scale| *scale != 0.0)
            .unwrap_or(defaults.scale),
        ..defaults
    };
    style.check().ok().map(|()| style)
}

#[cfg(test)]
mod tests {
    use cad_core::Point2;
    use cad_document::{
        Block, BlockId, CircleEntity, Drawing, DrawingParts, Entity, EntityRecord, MLeaderContent,
        MLeaderEntity, MLeaderStyle, MLeaderStyleId, Properties,
    };
    use proptest::prelude::*;

    use super::{OWN_SIZES, Sizes};
    use crate::{export, import};

    /// #647: formatting dropped from a multileader's note (here a height and
    /// a colour) is counted in the import report, as an MTEXT's is, and its
    /// words are kept.
    #[test]
    fn formatting_dropped_from_a_note_is_reported() {
        let note = MLeaderEntity::new(
            Point2::ORIGIN,
            Point2::new(5.0, 5.0),
            cad_document::MLeaderContent::Text("NOTE".to_owned()),
        );
        let text = export(&Drawing::from_entities([Entity::MLeader(note)]));
        let formatted = text.replacen("\nNOTE\n", "\n{\\H2x;\\C1;NOTE}\n", 1);
        assert_ne!(formatted, text, "the note is in the file");
        let back = import(formatted.as_bytes()).expect("a readable file");
        assert_eq!(
            back.report.formatting_dropped, 1,
            "formatting of the note is reported as dropped"
        );
        let contents: Vec<MLeaderContent> = back
            .drawing
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::MLeader(mleader) => Some(mleader.content.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            contents,
            vec![MLeaderContent::Text("NOTE".to_owned())],
            "the words of the note are kept, without their formatting"
        );
    }

    #[test]
    fn a_multileader_of_other_sizes_than_its_styles_gets_a_style_for_them() {
        let style = MLeaderStyle {
            scale: 10.0,
            ..MLeaderStyle::named("Notes")
        };
        let own = |scale: Option<f64>, text_height: Option<f64>| {
            Sizes { scale, text_height }
                .own_style(&style)
                .map(|own| (own.name, own.scale, own.text_height))
        };
        // Nothing said, or what the style says, but for a last digit.
        assert_eq!(own(None, None), None);
        assert_eq!(own(Some(10.0), Some(25.000_000_000_1)), None);
        assert_eq!(
            own(Some(2.0), Some(5.0)),
            Some(("Notes at 2".to_owned(), 2.0, 2.5))
        );
        assert_eq!(
            own(None, Some(50.0)),
            Some(("Notes with text 5".to_owned(), 10.0, 5.0))
        );
        assert_eq!(
            own(Some(2.0), Some(8.0)),
            Some(("Notes at 2 with text 4".to_owned(), 2.0, 4.0))
        );
    }

    /// #640: where the name a style would have is another's, the multileader
    /// is drawn by the style it names, and the report says so. An overall
    /// scale of 0 leaves the scale to each multileader.
    #[test]
    fn a_multileader_with_sizes_no_style_can_be_made_for_is_reported() {
        let mleader = MLeaderEntity::new(
            Point2::ORIGIN,
            Point2::new(10.0, 10.0),
            MLeaderContent::Text("NOTE".to_owned()),
        );
        let taken = MLeaderStyle {
            arrow_size: 7.0,
            ..MLeaderStyle::named("Standard at 4 with text 0.625")
        };
        let drawing = Drawing::assemble(DrawingParts {
            mleader_styles: vec![taken],
            entities: vec![(
                Entity::MLeader(mleader),
                Properties::default(),
                cad_document::LayoutId::MODEL,
            )],
            ..DrawingParts::default()
        })
        .unwrap();
        let text = export(&drawing);
        let context = "CONTEXT_DATA{\n 40\n";
        let at = |scale: &str| {
            assert!(text.contains(&format!("{context}1.0\n")));
            let text = text.replacen(
                &format!("{context}1.0\n"),
                &format!("{context}{scale}\n"),
                1,
            );
            import(text.as_bytes()).unwrap()
        };
        let clash = at("4.0");
        assert_eq!(clash.report.unsupported.get(OWN_SIZES), Some(&1));
        assert_eq!(clash.drawing.mleader_styles().len(), 2);
        for nothing in ["0.0", "-3.0", "nan"] {
            let read = at(nothing);
            assert!(read.report.unsupported.is_empty(), "{nothing}");
            assert_eq!(read.drawing.mleader_styles().len(), 2, "{nothing}");
        }
        let unset = text.replace("\n142\n1.0\n295\n", "\n142\n0.0\n295\n");
        assert_ne!(unset, text);
        let read = import(unset.as_bytes()).unwrap();
        assert!(read.report.unsupported.is_empty());
        assert_eq!(export(&read.drawing), text);
    }

    fn point() -> impl Strategy<Value = Point2> {
        (-1e6..1e6f64, -1e6..1e6f64).prop_map(|(x, y)| Point2::new(x, y))
    }

    proptest! {
        /// Any multileader in any style comes back from a file as it was,
        /// float for float, and the file written again is the same.
        #[test]
        fn multileaders_and_their_styles_survive_a_round_trip(
            leaders in prop::collection::vec(prop::collection::vec(point(), 1..4), 1..4),
            landing in point(),
            words in prop_oneof![Just(None), "[A-Za-z0-9 ]{0,12}".prop_map(Some)],
            block_scale in prop_oneof![Just(None), (0.01..100.0f64).prop_map(Some)],
            arrow in 0.1..10.0f64, gap in 0.0..5.0f64, dogleg in prop_oneof![Just(0.0), 0.1..20.0f64],
            height in 0.1..10.0f64, scale in prop_oneof![Just(1.0), 0.01..500.0f64], own_style in any::<bool>(), default_block in any::<bool>(),
        ) {
            // A balloon: the drawing's one block, a circle.
            let tag = BlockId::from_raw(1);
            let content = match (block_scale, words) {
                (Some(scale), _) => MLeaderContent::Block { block: tag, scale },
                (None, Some(words)) if !words.trim().is_empty() => MLeaderContent::Text(words),
                _ => MLeaderContent::None,
            };
            let style = MLeaderStyle {
                arrow_size: arrow, landing_gap: gap, dogleg_length: dogleg, text_height: height,
                block: default_block.then(|| "TAG".to_owned()),
                block_scale: block_scale.unwrap_or(1.0),
                scale,
                ..MLeaderStyle::named(if own_style { "Callout" } else { MLeaderStyle::STANDARD })
            };
            let id = if own_style { MLeaderStyleId::from_raw(1) } else { MLeaderStyleId::FIRST };
            let mleader = MLeaderEntity { leaders, landing, content, style: id };
            let drawing = Drawing::assemble(DrawingParts {
                mleader_styles: vec![style.clone()],
                blocks: vec![Block::new("TAG", Point2::ORIGIN, vec![EntityRecord::new(
                    Entity::from(CircleEntity::new(Point2::new(1.0, 2.0), 3.0)),
                    Properties::default(),
                )])],
                entities: vec![(Entity::MLeader(mleader.clone()), Properties::default(), cad_document::LayoutId::MODEL)],
                ..DrawingParts::default()
            }).unwrap();
            let text = export(&drawing);
            let back = import(text.as_bytes()).unwrap();
            prop_assert!(!back.report.has_unsupported_content(), "{:?}", back.report.summary());
            let (_, read) = back.drawing.entities().next().unwrap();
            prop_assert_eq!(read, &Entity::MLeader(mleader));
            prop_assert_eq!(back.drawing.mleader_styles().get(id), Some(&style));
            prop_assert_eq!(export(&back.drawing), text);
        }
    }
}
