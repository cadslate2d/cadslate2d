//! Why something was refused is a sentence of the log, a capital first and a
//! period last, for an intent run finds its reason by that (#369, #623).

use std::path::{Path, PathBuf};

use cad_core::EntityId;
use cad_document::{
    BlockId, ConstraintError, ConstraintId, DimStyleError, DimStyleId, DimensionError, GroupId,
    ImageDefError, ImageDefId, ImageError, LayerId, LayerStateId, LayoutId, LeaderError,
    LinetypeError, LinetypeId, MLeaderError, MLeaderStyleError, MLeaderStyleId, NameError,
    NamedViewId, PointStyleError, TextStyleError, TextStyleId, TransactionError, ViewportError,
};

use crate::log::refusal;
use crate::testing::Harness;

/// One of every kind of refusal a transaction gives. A kind added to the
/// enum does not compile until it is here too.
fn every_refusal() -> Vec<TransactionError> {
    macro_rules! every {
        ($($kind:ident $(($held:expr))?),* $(,)?) => {{
            fn _none_is_left_out(error: &TransactionError) {
                match error {
                    $(TransactionError::$kind { .. } => {})*
                }
            }
            vec![$(TransactionError::$kind $(($held))?),*]
        }};
    }
    every![
        UnknownEntity(EntityId::from_raw(7)),
        UnknownMLeaderStyle(MLeaderStyleId::from_raw(7)),
        BadMLeader(MLeaderError::NoLeader),
        BadMLeaderStyleName(NameError::Forbidden('*')),
        DuplicateMLeaderStyleName(MLeaderStyleId::from_raw(7)),
        BadMLeaderStyle(MLeaderStyleError::Negative("gap")),
        PermanentMLeaderStyle,
        MLeaderStyleInUse(MLeaderStyleId::from_raw(7)),
        MergedIntoItself(LayerId::from_raw(7)),
        UnknownLayerState(LayerStateId::from_raw(7)),
        UnknownView(NamedViewId::from_raw(7)),
        BadViewName(NameError::Forbidden('*')),
        DuplicateViewName(NamedViewId::from_raw(7)),
        BadView,
        UnknownImageDef(ImageDefId::from_raw(7)),
        BadImageDef(ImageDefError::NotAnImage),
        DuplicateImageDefName(ImageDefId::from_raw(7)),
        ImageDefInUse(ImageDefId::from_raw(7)),
        BadImage(ImageError::NoArea),
        ImageSizeMismatch(ImageDefId::from_raw(7)),
        BadLayerStateName(NameError::Forbidden('*')),
        DuplicateLayerStateName(LayerStateId::from_raw(7)),
        UnknownGroup(GroupId::from_raw(7)),
        UnknownConstraint(ConstraintId::from_raw(7)),
        BadConstraint(ConstraintError::WrongParts),
        DuplicateConstraintName(ConstraintId::from_raw(7)),
        BadGroupName(NameError::Forbidden('*')),
        DuplicateGroupName(GroupId::from_raw(7)),
        EmptyGroup,
        BadGroupMember(EntityId::from_raw(7)),
        AlreadyChanged(EntityId::from_raw(7)),
        UnknownLayer(LayerId::from_raw(7)),
        LayerAlreadyChanged(LayerId::from_raw(7)),
        PermanentLayer,
        LayerInUse(LayerId::from_raw(7)),
        BadLayerName(NameError::Forbidden('*')),
        DuplicateLayerName(LayerId::from_raw(7)),
        CurrentLayer(LayerId::from_raw(7)),
        LayerIsOff(LayerId::from_raw(7)),
        LayerIsFrozen(LayerId::from_raw(7)),
        UnknownLinetype(LinetypeId::from_raw(7)),
        LinetypeAlreadyChanged(LinetypeId::from_raw(7)),
        PermanentLinetype,
        LinetypeInUse(LinetypeId::from_raw(7)),
        BadLinetype(LinetypeError::Odd),
        DuplicateLinetypeName(LinetypeId::from_raw(7)),
        BadLtscale,
        BadPointStyle(PointStyleError::BadSize),
        BadLeader(LeaderError::NotFinite),
        UnknownDimStyle(DimStyleId::from_raw(7)),
        PermanentDimStyle,
        DimStyleInUse(DimStyleId::from_raw(7)),
        BadDimStyleName(NameError::Forbidden('*')),
        DuplicateDimStyleName(DimStyleId::from_raw(7)),
        BadDimStyle(DimStyleError::NotPositive("text height")),
        BadTextStyle(TextStyleError::Height),
        BadDimension(DimensionError::Coincident),
        UnknownTextStyle(TextStyleId::from_raw(7)),
        PermanentTextStyle,
        TextStyleInUse(TextStyleId::from_raw(7)),
        BadTextStyleName(NameError::Forbidden('*')),
        DuplicateTextStyleName(TextStyleId::from_raw(7)),
        UnknownBlock(BlockId::from_raw(7)),
        BlockAlreadyChanged(BlockId::from_raw(7)),
        PermanentBlock,
        BlockInUse(BlockId::from_raw(7)),
        BadBlockName(NameError::Forbidden('*')),
        DuplicateBlockName(BlockId::from_raw(7)),
        BlockCycle(BlockId::from_raw(7)),
        BadBlockScale,
        BadViewport(ViewportError::Frame),
        ViewportOffPaper,
        ConstructionInBlock,
        UnknownLayout(LayoutId::from_raw(7)),
        PermanentLayout,
        LayoutInUse(LayoutId::from_raw(7)),
        BadLayoutName(NameError::Forbidden('*')),
        BadSheet,
        DuplicateLayoutName(LayoutId::from_raw(7)),
    ]
}

/// Whether `text` is a sentence as the log has it: it begins with no small
/// letter, and ends with one period.
fn is_sentence(text: &str) -> bool {
    !text.starts_with(char::is_lowercase) && text.ends_with('.') && !text.ends_with("..")
}

/// #623: whatever a transaction refuses, what is logged is a sentence, with
/// what was being done before it or without.
#[test]
fn every_refusal_of_a_transaction_is_logged_as_a_sentence() {
    for error in every_refusal() {
        let alone = refusal(error);
        assert!(is_sentence(&alone), "{error:?}: {alone}");
        let told = refusal(format_args!("Cannot make the layout: {error}"));
        assert!(is_sentence(&told), "{error:?}: {told}");
    }
}

/// #623: `BLOCK` said a viewport's refusal without a capital or a period, so
/// an intent run looking for the reason would not have found it.
#[test]
fn a_block_of_a_viewport_is_refused_in_a_sentence() {
    let mut h = Harness::new();
    h.enter_all(&["L", "0,0", "100,0", "", "LAYOUT", "N", "Sheet"]);
    h.enter_all(&["MVIEW", "20,20", "200,150"]);
    h.enter_all(&["SELECT", "ALL", ""]);
    let before = h.session.drawing().revision();
    let from = h.log().len() as u64;
    h.enter_all(&["B", "Window", "0,0"]);
    assert_eq!(
        h.log().last().unwrap(),
        "A viewport belongs on a layout's paper."
    );
    // What an intent run gives as the reason.
    assert_eq!(
        h.session.said_since(from).as_deref(),
        Some("A viewport belongs on a layout's paper.")
    );
    assert_eq!(h.session.drawing().revision(), before);
}

/// #623: a refusal that was a sentence already came out with two periods
/// behind what was being done.
#[test]
fn a_layout_of_a_bad_name_is_refused_with_one_period() {
    let mut h = Harness::new();
    h.enter_all(&["LAYOUT", "N", "A*B"]);
    assert_eq!(
        h.log().last().unwrap(),
        "Cannot make the layout: A layout name cannot contain \"*\"."
    );
    h.escape();
    h.enter_all(&["LAYOUT", "N", "Sheet", "LAYOUT", "R", "Sheet", "A*B"]);
    assert_eq!(
        h.log().last().unwrap(),
        "Cannot rename the layout: A layout name cannot contain \"*\"."
    );
}

/// The Rust files under `dir`, its folders' too, but for the tests'.
fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a folder of the crate") {
        let path = entry.expect("an entry of it").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "tests") {
                sources(&path, into);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            into.push(path);
        }
    }
}

/// #623: most of a transaction's refusals cannot be reached through the
/// commands as they are, so what holds the rule for all of them is that no
/// command hands an error's own words to the log.
#[test]
fn no_command_logs_an_errors_own_words() {
    let bare = [
        "message(error.to_string())",
        "other => other.to_string()",
        "error) => error.to_string()",
        "map_err(|e| e.to_string())",
        "message(format!(\"{error}",
    ];
    let mut files = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&root.join("commands"), &mut files);
    files.push(root.join("compose.rs"));
    assert!(files.len() > 50, "the commands are found");
    for file in files {
        let text = std::fs::read_to_string(&file).expect("a source file");
        for (at, line) in text.lines().enumerate() {
            assert!(
                !bare.iter().any(|words| line.contains(words)),
                "{}:{}: log it with `refuse`, or hand it on with `refusal`: {}",
                file.display(),
                at + 1,
                line.trim()
            );
        }
    }
}
