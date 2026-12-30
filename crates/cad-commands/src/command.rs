//! The command abstraction (DESIGN §15).
//!
//! Every command is an explicit state machine (State pattern). It consumes
//! typed and pointer input through the same [`Command::step`], so a point is a
//! point no matter where it came from, and a toolbar button can never bypass
//! the command architecture.

use std::fmt::Debug;

use cad_core::{Aabb, EntityId, LengthUnit, Point2, Vec2, View};
use cad_document::{Drawing, Entity, ImageDef, ImageDefId, LayoutId, TransactionBuilder};
use cad_input::{CommandAliases, ExpectedInput, Keyword};

use crate::commands::{Clipboard, Isolation};
use crate::log::CommandLog;
use crate::{DraftingSettings, FileFormat, Grip, HostRequest, OverlayItem, Selection, Toggles};

/// One resolved input handed to the active command.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandInput {
    /// A world point — already resolved from typed coordinates or the pointer.
    Point(Point2),
    /// A length, typed or measured from the command's base point.
    Distance(f64),
    /// An angle in degrees, typed or measured from the command's base point.
    Angle(f64),
    /// One object picked with the pointer, and where on it the pick was.
    Pick { entity: EntityId, at: Point2 },
    /// One of the option keywords the command offered.
    Keyword(Keyword),
    /// Free text typed where the command asked for a name.
    Text(String),
    /// Enter or Space on an empty line.
    Accept,
    /// A drawing the host read from a file the command asked for (#222).
    File(FileDrawing),
    /// A picture the host made for the command that asked for one
    /// (ADR-0042 §3, #525), checked and named after its file.
    Picture(cad_document::ImageDef),
}

/// A drawing read from a file, and the file's name (#222). Shared, as the
/// input is cloned; two are the same input when they are the same read.
#[derive(Clone, Debug)]
pub struct FileDrawing {
    pub name: String,
    pub drawing: std::rc::Rc<Drawing>,
}

impl PartialEq for FileDrawing {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && std::rc::Rc::ptr_eq(&self.drawing, &other.drawing)
    }
}

/// The angle, in degrees counter-clockwise from +X in `[0, 360)`, that a
/// point makes with a base point it is `offset` away from. This is how a
/// click is read where an angle is expected.
pub(crate) fn angle_degrees(offset: Vec2) -> f64 {
    offset.y.atan2(offset.x).to_degrees().rem_euclid(360.0)
}

/// What a command asks for, before formatting.
///
/// Commands never write `[Close/Undo]` or `<default>` by hand: the session
/// renders the option list from [`Command::expected`], so the brackets always
/// match what is actually accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The request, without options or a trailing colon: `Specify next point`.
    pub message: String,
    /// What Enter will use, shown as `<…>`.
    pub default: Option<String>,
}

impl Prompt {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            default: None,
        }
    }

    pub fn with_default(mut self, default: impl Into<String>) -> Self {
        self.default = Some(default.into());
        self
    }

    /// The full prompt line, e.g. `Specify next point or [Close/Undo]:`.
    pub fn render(&self, expected: &ExpectedInput) -> String {
        let mut line = self.message.clone();
        if !expected.keywords.is_empty() {
            let names: Vec<&str> = expected
                .keywords
                .iter()
                .map(|keyword| keyword.name())
                .collect();
            // `Specify next point or [Close/Undo]`, but `Erase source objects? [Yes/No]`.
            let joiner = if line.ends_with('?') { " " } else { " or " };
            line.push_str(&format!("{joiner}[{}]", names.join("/")));
        }
        if let Some(default) = &self.default {
            line.push_str(&format!(" <{default}>"));
        }
        line.push(':');
        line
    }
}

/// What a command wants after consuming an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Keep the command active and prompt again.
    Continue,
    /// The command is complete; return to the idle prompt.
    Finished,
}

/// What a command may touch while it runs.
///
/// The drawing is mutable only through its transaction API, so a command
/// cannot change the document without producing an undo step.
#[derive(Debug)]
pub struct CommandContext<'a> {
    pub drawing: &'a mut Drawing,
    pub selection: &'a mut Selection,
    /// How the drafting aids behave; session state, never undoable.
    pub settings: &'a mut DraftingSettings,
    /// Which status-bar toggles are on; `SNAP ON` switches one (#219).
    pub toggles: &'a mut Toggles,
    /// The view: session state, never undoable. ZOOM and PAN move it
    /// (#180); the session reports the change as `Dirty::VIEW`.
    pub view: &'a mut View,
    /// The views ZOOM and PAN moved away from, for ZOOM Previous.
    pub previous_views: &'a mut Vec<View>,
    /// The command names and aliases, for ALIASEDIT to set the user's (#186).
    pub aliases: &'a mut CommandAliases,
    /// The space the session is in (#191): the model, or a layout. New
    /// entities go into it through [`transaction`](Self::transaction).
    pub space: LayoutId,
    /// What the last `LAYISO` changed, for `LAYUNISO` (#213): session
    /// state, like the view, kept apart from the drawing's history.
    pub(crate) isolation: &'a mut Option<Isolation>,
    /// A drawing `WBLOCK` made, and the file name to write it under, for
    /// the host to take (#222).
    pub(crate) block_file: &'a mut Option<(String, Drawing)>,
    /// What COPYCLIP and CUTCLIP took (#223): the session's, kept across
    /// OPEN.
    pub(crate) clipboard: &'a mut Option<Clipboard>,
    /// The format the drawing's file came in (#318): what `SAVE` keeps.
    pub(crate) document_format: FileFormat,
    pub(crate) log: &'a mut CommandLog,
    pub(crate) host_request: &'a mut Option<HostRequest>,
    pub(crate) space_request: &'a mut Option<SpaceRequest>,
}

/// Where a command sends the session (#193): the space, which the
/// session owns with its views, changes after the step, like a host
/// request is served after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpaceRequest {
    /// Go to a space: the model, or a layout.
    Go(LayoutId),
    /// Work in the model through this viewport of the current layout
    /// (`MSPACE`): the view is the viewport's.
    ModelThrough(EntityId),
    /// Back to the paper from the model worked through a viewport
    /// (`PSPACE`); the viewport takes the view as it is now.
    Paper,
    /// Go to a space and show this rectangle of it: a named view
    /// restored (#235). `ZOOM Previous` comes back from it.
    Show { space: LayoutId, frame: Aabb },
}

impl CommandContext<'_> {
    /// A transaction whose new entities go into the current space. The
    /// one way a command changes the drawing.
    pub fn transaction(&mut self) -> TransactionBuilder<'_> {
        self.drawing.transaction().in_space(self.space)
    }

    /// The unit of the current space: the drawing's in the model, the
    /// paper's on a layout, `None` in a unitless drawing. What is shown
    /// beside a length; what a known size is drawn in is `sizing_unit`.
    pub fn unit(&self) -> Option<LengthUnit> {
        self.drawing.unit_in(self.space)
    }

    /// The unit a real size is drawn in, in the current space: its own,
    /// millimetres in a unitless drawing (`Drawing::sizing_unit_in`).
    pub fn sizing_unit(&self) -> LengthUnit {
        self.drawing.sizing_unit_in(self.space)
    }

    /// How many units of the current space a metre is.
    pub fn units_per_metre(&self) -> f64 {
        LengthUnit::Metres.convert(1.0, self.sizing_unit())
    }

    /// Writes a line to the command log.
    pub fn message(&mut self, text: impl Into<String>) {
        self.log.push(text.into());
    }

    /// Writes why something was refused, as a sentence: a capital first, a
    /// period last, whatever the error's own words begin and end with. An
    /// intent run finds its reason by that (#369, #623), so an error goes
    /// to the log here and never through [`Self::message`]. What was being
    /// done goes before it with `format_args!("Cannot …: {error}")`, with
    /// no period of its own; a name the user gave never comes first, for
    /// the capital would change it.
    pub fn refuse(&mut self, error: impl std::fmt::Display) {
        self.log.push(crate::log::refusal(error));
    }

    /// Asks the host to do something a command cannot: show a file picker,
    /// offer a download. The host picks the request up after this step.
    pub fn request_host(&mut self, request: HostRequest) {
        *self.host_request = Some(request);
    }

    /// Sends the session to a space, or through a viewport, after this
    /// step (#193).
    pub fn request_space(&mut self, request: SpaceRequest) {
        *self.space_request = Some(request);
    }
}

/// The object under the cursor while a command asks for one, for previews.
#[derive(Clone, Copy, Debug)]
pub struct HoveredObject<'a> {
    pub id: EntityId,
    pub entity: &'a Entity,
    /// Where on it the cursor is: the point a click would report.
    pub at: Point2,
    /// The drawing, read-only, to look up what the command already holds.
    pub drawing: &'a Drawing,
}

/// An interactive command.
pub trait Command: Debug {
    /// Called once when the command is invoked. Commands that need no input
    /// do their work here and return [`Step::Finished`].
    fn start(&mut self, _ctx: &mut CommandContext<'_>) -> Step {
        Step::Continue
    }

    /// The request for the current state, for example `Specify next point`.
    fn prompt(&self) -> Prompt;

    /// What the current state accepts. Drives input resolution (§13.3).
    fn expected(&self) -> ExpectedInput;

    /// Consumes one input and advances the state machine.
    fn step(&mut self, input: CommandInput, ctx: &mut CommandContext<'_>) -> Step;

    /// Describes, semantically, what the command would create if the next
    /// point were `cursor`. The preview is transient: it lives in the overlay
    /// and never touches the document (§17).
    fn preview(&self, _cursor: Point2, _out: &mut Vec<OverlayItem>) {}

    /// The pointer moved to `at`, as `Session::aim` makes it a point: for a
    /// command that records the pointer's path (SKETCH, #326). It changes
    /// only the command's own state, never the document; the default does
    /// nothing.
    fn pointer_moved(&mut self, _at: Point2) {}

    /// The picture this command is placing, while the drawing does not hold
    /// it: what its preview's image shows, by the definition the preview
    /// gives it (#529).
    fn picture_in_hand(&self) -> Option<(ImageDefId, &ImageDef)> {
        None
    }

    /// Describes what picking the hovered object would do, for commands that
    /// ask for an object. Like [`Command::preview`], it is transient: the
    /// document is not touched, and the description must be what the pick
    /// would then commit.
    fn preview_pick(&self, _hovered: &HoveredObject<'_>, _out: &mut Vec<OverlayItem>) {}

    /// The point the current input is measured from, if any: the anchor of
    /// the rubber band. It gives meaning to direct-distance entry, and to a
    /// point supplied where a distance or an angle is expected.
    fn base_point(&self) -> Option<Point2> {
        None
    }

    /// The distance a point supplied where a distance is expected stands
    /// for: how far it is from the base point. A command whose distance has
    /// a direction — the spacing of an array, which may go the other way —
    /// reads it here, and previews what it reads (#561).
    fn distance_at(&self, point: Point2) -> Option<f64> {
        self.base_point().map(|base| (point - base).length())
    }

    /// The point ORTHO and POLAR constrain the pointer from: the anchor of a
    /// rubber-band line. It is the base point unless the next point is not
    /// reached along such a line — the opposite corner of a rectangle.
    fn tracking_base(&self) -> Option<Point2> {
        self.base_point()
    }

    /// Whether the point being asked for is a point of the drawing, which
    /// object snap may place exactly, or only a place on the screen — the
    /// corner of a window — which is taken where the pointer is.
    fn takes_object_snap(&self) -> bool {
        true
    }

    /// The grip this command is dragging, if it is a grip edit. The session
    /// keeps the grips on screen meanwhile, marks this one, and lets Enter
    /// commit at the pointer.
    fn grip(&self) -> Option<Grip> {
        None
    }

    /// The entities this command is transiently editing. While an edit is in
    /// progress they must not be offered as snap targets at their old
    /// positions (DESIGN §18.2).
    fn transient_sources(&self) -> &[EntityId] {
        &[]
    }

    /// A keyword to take as the command's first input, given once, right
    /// after it starts: `FENCE` at the idle prompt is `SELECT` with `Fence`
    /// already typed (#207). The session feeds it through the same
    /// handling as one typed.
    fn take_opening_keyword(&mut self) -> Option<Keyword> {
        None
    }

    /// Whether the object this command asks for may be on a locked layer.
    /// Nothing acts on what a locked layer holds, so the session refuses
    /// such a pick — except for a command that changes the layer, not the
    /// object: `LAYULK` (#213).
    fn picks_locked_objects(&self) -> bool {
        false
    }

    /// Whether the point this command asks for is a part of an object: the
    /// end, centre, or vertex a constraint holds. An intent names the
    /// object, so such a command takes a `Pick` there too, and finds the
    /// part on that object and on no other through the same point (#593).
    fn picks_a_part(&self) -> bool {
        false
    }

    /// The text the host should open its paragraph editor with, while this
    /// command waits for a paragraph (DESIGN §5: a narrow, task-specific
    /// editor). What the editor submits arrives as `CommandInput::Text`,
    /// line breaks included, through the command line like anything typed.
    fn editor(&self) -> Option<&str> {
        None
    }

    /// Whether the editor `editor` opens takes one line — a single-line
    /// text's words, where Enter finishes — rather than a paragraph.
    fn editor_is_line(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_are_measured_counter_clockwise_from_x_in_degrees() {
        for (x, y, expected) in [
            (1.0, 0.0, 0.0),
            (0.0, 2.0, 90.0),
            (-3.0, 0.0, 180.0),
            (0.0, -1.0, 270.0),
            (1.0, 1.0, 45.0),
        ] {
            assert!(
                (angle_degrees(Vec2::new(x, y)) - expected).abs() < 1e-9,
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn a_question_lists_its_answers_without_or() {
        let expected = ExpectedInput::new(cad_input::InputKind::Nothing)
            .with_keywords(&[Keyword::new("Yes"), Keyword::new("No")]);
        assert_eq!(
            Prompt::new("Erase source objects?")
                .with_default("No")
                .render(&expected),
            "Erase source objects? [Yes/No] <No>:"
        );
    }

    #[test]
    fn a_plain_prompt_ends_with_a_colon() {
        assert_eq!(
            Prompt::new("Specify first point").render(&ExpectedInput::point()),
            "Specify first point:"
        );
    }

    #[test]
    fn options_are_rendered_from_the_expectation() {
        let expected =
            ExpectedInput::point().with_keywords(&[Keyword::new("Close"), Keyword::new("Undo")]);
        assert_eq!(
            Prompt::new("Specify next point").render(&expected),
            "Specify next point or [Close/Undo]:"
        );
    }

    #[test]
    fn a_default_is_shown_in_angle_brackets_after_the_options() {
        let expected = ExpectedInput::distance().with_keywords(&[Keyword::new("Diameter")]);
        let prompt = Prompt::new("Specify radius of circle").with_default("10.0000");
        assert_eq!(
            prompt.render(&expected),
            "Specify radius of circle or [Diameter] <10.0000>:"
        );
        assert_eq!(
            Prompt::new("Specify radius")
                .with_default("5")
                .render(&ExpectedInput::distance()),
            "Specify radius <5>:"
        );
    }
}
