//! PLOT (#187): a paper size, an area, a scale, and whether lineweights
//! and colours are plotted; the page itself is `cad-plot`'s to make, and
//! the download the host's. The last settings are the next defaults.
//!
//! On a layout (#194) the paper is the layout's sheet: the prompt offers
//! the sheet as it is, and a paper named here becomes the sheet, kept on
//! the layout's row with the other choices as one undoable change when the
//! last prompt is answered: cancelled before that, the command changes
//! nothing (#651). The area is the sheet or a window of it; a fit of the
//! sheet is one to one.

use cad_core::{Aabb, Point2, Vec2};
use cad_document::{Layout, LayoutArea, LayoutId, LayoutPlot};

use super::ltscale::display;
use cad_input::{ExpectedInput, InputKind, Keyword};

use crate::{
    Command, CommandContext, CommandInput, HostRequest, Paper, PlotArea, PlotScale, PlotSettings,
    Prompt, Step,
};

const PAPERS: [Keyword; 7] = [
    Keyword::new("A4"),
    Keyword::new("A3"),
    Keyword::new("A2"),
    Keyword::new("A1"),
    Keyword::new("A0"),
    Keyword::new("Letter"),
    Keyword::new("Tabloid"),
];
const EXTENTS: Keyword = Keyword::new("Extents");
const SHEET: Keyword = Keyword::new("Layout");
const WINDOW: Keyword = Keyword::new("Window");
const FIT: Keyword = Keyword::new("Fit");
const YES: Keyword = Keyword::new("Yes");
const NO: Keyword = Keyword::new("No");
const COLOUR: Keyword = Keyword::new("Colour");
const MONOCHROME: Keyword = Keyword::new("Monochrome");

#[derive(Debug)]
enum State {
    Paper,
    Area,
    WindowFirst,
    WindowSecond(Point2),
    Scale,
    /// On a layout (#208): the quarter turns the sheet is plotted turned.
    Rotation,
    Lineweights,
    Colour,
}

#[derive(Debug)]
pub(crate) struct PlotCommand {
    state: State,
    settings: PlotSettings,
    /// The layout plotted, with its name and its sheet: as the command
    /// found it, or of the paper named since. `None` on the model.
    layout: Option<(LayoutId, String, Vec2)>,
    /// On a layout, its plot settings as the prompts leave them (#208):
    /// they start as the layout's own and are kept on its row.
    plot: LayoutPlot,
}

impl PlotCommand {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Paper,
            settings: PlotSettings::default(),
            layout: None,
            plot: LayoutPlot::default(),
        }
    }

    /// The paper a sheet is, by name, either way up; or its size.
    fn describe_sheet(size: Vec2) -> String {
        let same = |a: f64, b: f64| (a - b).abs() < 0.05;
        Paper::ALL
            .iter()
            .find(|paper| {
                let (w, h) = paper.size_mm();
                (same(size.x, w) && same(size.y, h)) || (same(size.x, h) && same(size.y, w))
            })
            .map_or_else(
                || format!("{} x {} mm", size.x, size.y),
                |paper| paper.name().to_owned(),
            )
    }

    /// `paper` held as the sheet is: landscape when the sheet is.
    fn sheet_of(paper: Paper, like: Vec2) -> Vec2 {
        let (w, h) = paper.size_mm();
        if like.x > like.y {
            Vec2::new(h, w)
        } else {
            Vec2::new(w, h)
        }
    }

    /// On a layout, a paper named becomes its sheet, once the command is
    /// finished ([`Self::finish_layout`]).
    fn take_paper(&mut self, paper: Paper) {
        match &mut self.layout {
            None => self.settings.paper = paper,
            Some((_, _, sheet)) => *sheet = Self::sheet_of(paper, *sheet),
        }
    }

    /// `1:50`, `1=50`, or `50` is one to fifty; `2:1` is twice the size.
    fn parse_scale(text: &str) -> Option<PlotScale> {
        let text = text.trim();
        if text.is_empty() || FIT.matches(text) {
            return Some(PlotScale::Fit);
        }
        let (paper, drawing) = match text.split_once([':', '=']) {
            Some((paper, drawing)) => (
                paper.trim().parse::<f64>().ok()?,
                drawing.trim().parse::<f64>().ok()?,
            ),
            None => (1.0, text.parse::<f64>().ok()?),
        };
        (paper > 0.0 && drawing > 0.0 && paper.is_finite() && drawing.is_finite())
            .then(|| PlotScale::Ratio(drawing / paper))
    }

    fn describe_scale(scale: PlotScale) -> String {
        match scale {
            PlotScale::Fit => "Fit".to_owned(),
            PlotScale::Ratio(denominator) => format!("1:{denominator}"),
        }
    }

    /// A layout's scale as typed: `Fit`, or `1:N` for a paper millimetre
    /// per N units.
    fn describe_layout_scale(scale: Option<f64>) -> String {
        match scale {
            None => "Fit".to_owned(),
            Some(millimetres) => format!("1:{}", display(1.0 / millimetres)),
        }
    }

    fn finish(&self, ctx: &mut CommandContext<'_>) -> Step {
        if let Some((id, name, sheet)) = &self.layout {
            return self.finish_layout(ctx, *id, name.clone(), *sheet);
        }
        // The layout's sheet is the layout's, not the next model plot's.
        ctx.settings.plot = PlotSettings {
            paper: match self.layout {
                Some(_) => ctx.settings.plot.paper,
                None => self.settings.paper,
            },
            ..self.settings
        };
        ctx.request_host(HostRequest::Plot);
        let (area, paper) = match &self.layout {
            None => (
                match self.settings.area {
                    PlotArea::Extents => "the extents",
                    PlotArea::Window(_) => "the window",
                },
                self.settings.paper.name().to_owned(),
            ),
            Some((_, _, sheet)) => (
                match self.settings.area {
                    PlotArea::Extents => "the sheet",
                    PlotArea::Window(_) => "the window",
                },
                Self::describe_sheet(*sheet),
            ),
        };
        let space = match &self.layout {
            None => "model space".to_owned(),
            Some((_, name, _)) => format!("layout \"{name}\""),
        };
        ctx.message(format!(
            "Plotting {} of {}{} on {}, {}.",
            area,
            space,
            if self.settings.monochrome {
                " in black"
            } else {
                ""
            },
            paper,
            match self.settings.scale {
                PlotScale::Fit => "to fit".to_owned(),
                PlotScale::Ratio(denominator) => format!("at 1:{denominator}"),
            }
        ));
        Step::Finished
    }
}

impl PlotCommand {
    /// A layout's plot (#208): its sheet and its settings kept on its row
    /// when the prompts changed them — one undoable change — then the page
    /// asked of the host.
    fn finish_layout(
        &self,
        ctx: &mut CommandContext<'_>,
        id: LayoutId,
        name: String,
        sheet: Vec2,
    ) -> Step {
        ctx.settings.plot.lineweights = self.settings.lineweights;
        ctx.settings.plot.monochrome = self.settings.monochrome;
        let row = ctx.drawing.layouts().get(id);
        let new_sheet = row.map(Layout::sheet_size) != Some(sheet);
        let new_plot = row.map(Layout::plot_settings) != Some(self.plot);
        if new_sheet || new_plot {
            let mut tx = ctx.transaction();
            // The sheet first: it was named the way the layout is held now,
            // and a turn chosen since turns it.
            if new_sheet && let Err(error) = tx.set_layout_sheet(id, sheet) {
                drop(tx);
                ctx.refuse(format_args!("The sheet cannot be set: {error}"));
                return Step::Finished;
            }
            if new_plot && let Err(error) = tx.set_layout_plot(id, self.plot) {
                drop(tx);
                ctx.refuse(format_args!("The plot settings cannot be kept: {error}"));
                return Step::Finished;
            }
            tx.commit();
        }
        ctx.request_host(HostRequest::Plot);
        let area = match self.plot.area {
            LayoutArea::Layout => "the sheet",
            LayoutArea::Extents => "the extents",
            LayoutArea::Window(_) => "the window",
        };
        let scale = match self.plot.scale {
            None => "to fit".to_owned(),
            Some(millimetres) => format!("at 1:{}", display(1.0 / millimetres)),
        };
        let turned = match self.plot.turns {
            0 => String::new(),
            turns => format!(", turned {}°", u32::from(turns) * 90),
        };
        ctx.message(format!(
            "Plotting {area} of layout \"{name}\"{} on {}, {scale}{turned}.",
            if self.settings.monochrome {
                " in black"
            } else {
                ""
            },
            Self::describe_sheet(sheet),
        ));
        Step::Finished
    }
}

impl Command for PlotCommand {
    fn start(&mut self, ctx: &mut CommandContext<'_>) -> Step {
        self.settings = ctx.settings.plot;
        if ctx.space != LayoutId::MODEL
            && let Some(layout) = ctx.drawing.layouts().get(ctx.space)
        {
            self.layout = Some((ctx.space, layout.name.clone(), layout.sheet_size()));
            self.plot = layout.plot_settings();
        }
        Step::Continue
    }

    fn prompt(&self) -> Prompt {
        match self.state {
            State::Paper => Prompt::new("Paper size").with_default(match &self.layout {
                None => self.settings.paper.name().to_owned(),
                Some((_, _, sheet)) => Self::describe_sheet(*sheet),
            }),
            State::Area if self.layout.is_some() => {
                Prompt::new("Plot area").with_default(match self.plot.area {
                    LayoutArea::Layout => "Layout",
                    LayoutArea::Extents => "Extents",
                    LayoutArea::Window(_) => "Window",
                })
            }
            State::Area => Prompt::new("Plot area").with_default(match self.settings.area {
                PlotArea::Extents => "Extents",
                PlotArea::Window(_) => "Window",
            }),
            State::WindowFirst => Prompt::new("Specify first corner of the window"),
            State::WindowSecond(_) => Prompt::new("Specify opposite corner"),
            State::Scale if self.layout.is_some() => Prompt::new("Scale, as 1:N")
                .with_default(Self::describe_layout_scale(self.plot.scale)),
            State::Scale => {
                Prompt::new("Scale, as 1:N").with_default(Self::describe_scale(self.settings.scale))
            }
            State::Rotation => Prompt::new("Plot rotation in degrees")
                .with_default((u32::from(self.plot.turns) * 90).to_string()),
            State::Lineweights => {
                Prompt::new("Plot lineweights?").with_default(if self.settings.lineweights {
                    "Yes"
                } else {
                    "No"
                })
            }
            State::Colour => {
                Prompt::new("Colour or monochrome?").with_default(if self.settings.monochrome {
                    "Monochrome"
                } else {
                    "Colour"
                })
            }
        }
    }

    fn expected(&self) -> ExpectedInput {
        match self.state {
            State::Paper => ExpectedInput::new(InputKind::Nothing).with_keywords(&PAPERS),
            State::Area if self.layout.is_some() => {
                ExpectedInput::new(InputKind::Nothing).with_keywords(&[SHEET, EXTENTS, WINDOW])
            }
            State::Area => ExpectedInput::new(InputKind::Nothing).with_keywords(&[EXTENTS, WINDOW]),
            State::Rotation => ExpectedInput::angle(),
            State::WindowFirst | State::WindowSecond(_) => ExpectedInput::point(),
            State::Scale => ExpectedInput::text().with_keywords(&[FIT]),
            State::Lineweights => ExpectedInput::new(InputKind::Nothing).with_keywords(&[YES, NO]),
            State::Colour => {
                ExpectedInput::new(InputKind::Nothing).with_keywords(&[COLOUR, MONOCHROME])
            }
        }
    }

    /// The corners of a window are places on the screen, not points of
    /// the drawing.
    fn takes_object_snap(&self) -> bool {
        false
    }

    fn step(&mut self, input: CommandInput, ctx: &mut CommandContext<'_>) -> Step {
        match (&self.state, input) {
            (State::Paper, CommandInput::Keyword(keyword)) => {
                if let Some(paper) = Paper::ALL
                    .iter()
                    .zip(PAPERS)
                    .find(|(_, name)| *name == keyword)
                    .map(|(paper, _)| *paper)
                {
                    self.take_paper(paper);
                }
                self.state = State::Area;
            }
            (State::Paper, CommandInput::Accept) => self.state = State::Area,
            // On a layout, the area, the scale, and the turn are the
            // layout's own (#208).
            (State::Area, CommandInput::Keyword(SHEET)) if self.layout.is_some() => {
                self.plot.area = LayoutArea::Layout;
                self.state = State::Scale;
            }
            (State::Area, CommandInput::Keyword(EXTENTS)) if self.layout.is_some() => {
                self.plot.area = LayoutArea::Extents;
                self.state = State::Scale;
            }
            (State::Area, CommandInput::Accept) if self.layout.is_some() => {
                self.state = State::Scale;
            }
            (State::Scale, CommandInput::Keyword(_)) if self.layout.is_some() => {
                self.plot.scale = None;
                self.state = State::Rotation;
            }
            (State::Scale, CommandInput::Accept) if self.layout.is_some() => {
                self.state = State::Rotation;
            }
            (State::Scale, CommandInput::Text(text)) if self.layout.is_some() => {
                match Self::parse_scale(&text) {
                    Some(PlotScale::Ratio(denominator)) => {
                        self.plot.scale = Some(1.0 / denominator);
                        self.state = State::Rotation;
                    }
                    Some(PlotScale::Fit) => {
                        self.plot.scale = None;
                        self.state = State::Rotation;
                    }
                    None => ctx.message("A scale is 1:N — 1:50, 1:100 — or Fit."),
                }
            }
            (State::Rotation, CommandInput::Angle(degrees)) => {
                let quarters = (degrees / 90.0).round();
                if degrees.is_finite() && (degrees - quarters * 90.0).abs() < 1e-9 {
                    self.plot.turns = quarters.rem_euclid(4.0) as u8;
                    self.state = State::Lineweights;
                } else {
                    ctx.message("The rotation is 0, 90, 180, or 270 degrees.");
                }
            }
            (State::Rotation, CommandInput::Accept) => self.state = State::Lineweights,
            (State::Area, CommandInput::Keyword(WINDOW)) => self.state = State::WindowFirst,
            (State::Area, CommandInput::Keyword(_)) => {
                self.settings.area = PlotArea::Extents;
                self.state = State::Scale;
            }
            (State::Area, CommandInput::Accept) => {
                self.state = match self.settings.area {
                    PlotArea::Extents => State::Scale,
                    PlotArea::Window(_) => State::WindowFirst,
                }
            }
            (State::WindowFirst, CommandInput::Point(first)) => {
                self.state = State::WindowSecond(first);
            }
            (State::WindowSecond(first), CommandInput::Point(second)) => {
                let window = Aabb::from_points(*first, second);
                let size = window.max() - window.min();
                if size.x <= 0.0 || size.y <= 0.0 {
                    ctx.message("A window needs two different corners.");
                    self.state = State::WindowFirst;
                } else if self.layout.is_some() {
                    self.plot.area = LayoutArea::Window(window);
                    self.state = State::Scale;
                } else {
                    self.settings.area = PlotArea::Window(window);
                    self.state = State::Scale;
                }
            }
            (State::Scale, CommandInput::Keyword(_)) => {
                self.settings.scale = PlotScale::Fit;
                self.state = State::Lineweights;
            }
            (State::Scale, CommandInput::Accept) => self.state = State::Lineweights,
            (State::Scale, CommandInput::Text(text)) => match Self::parse_scale(&text) {
                Some(scale) => {
                    self.settings.scale = scale;
                    self.state = State::Lineweights;
                }
                None => ctx.message("A scale is 1:N — 1:50, 1:100 — or Fit."),
            },
            (State::Lineweights, CommandInput::Keyword(keyword)) => {
                self.settings.lineweights = keyword == YES;
                self.state = State::Colour;
            }
            (State::Lineweights, CommandInput::Accept) => self.state = State::Colour,
            (State::Colour, CommandInput::Keyword(keyword)) => {
                self.settings.monochrome = keyword == MONOCHROME;
                return self.finish(ctx);
            }
            (State::Colour, CommandInput::Accept) => return self.finish(ctx),
            _ => {}
        }
        Step::Continue
    }
}
