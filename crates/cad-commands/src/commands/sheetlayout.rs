//! SHEETLAYOUT (#358): the sheet composed in the model, as a paper-space
//! layout too. A composed sheet is drawn in the model at its scale — its
//! frame and title block 1:N times their paper size — which prints at
//! scale only when the plot is set to 1:N by hand. This makes the layout
//! that holds it: named after the drawing's number, as near it as a
//! layout's name can be (#624), on the sheet's paper and orientation, with
//! one viewport over the whole paper showing the sheet at exactly 1:N; the
//! layout plots its whole sheet at one to one.
//! The model is left as it is. One undo; a sheet that has its layout
//! already is said so.

use cad_core::tolerance::LinearTolerance;
use cad_core::{Point2, Vec2};
use cad_document::{
    Drawing, Entity, Group, Layer, Layout, LayoutId, Properties, ViewportEntity, name_from_text,
};
use cad_input::{ExpectedInput, InputKind};

use crate::compose::{sheet_of, sheet_scale};
use crate::settings::Paper;
use crate::titleblock::SheetFrame;
use crate::{Command, CommandContext, CommandInput, Prompt, Step};

/// The layer a sheet's viewport is on.
pub const VIEWPORTS: &str = "VIEWPORTS";

#[derive(Debug)]
pub(crate) struct SheetLayoutCommand;

impl SheetLayoutCommand {
    pub(crate) fn new() -> Self {
        Self
    }
}

/// The paper of the sheet that `record`, a title block's, is of, and whether
/// it lies landscape; `None` for a paper no layout has.
fn paper_of(record: &serde_json::Value) -> Option<(Paper, bool)> {
    let paper = Paper::ALL
        .into_iter()
        .find(|p| Some(p.name()) == record["paper"].as_str())?;
    Some((paper, record["landscape"].as_bool().unwrap_or(true)))
}

/// The viewport a sheet's layout has: the whole paper, showing the sheet's
/// middle at a paper millimetre to every `per_mm` drawing units, 1:N.
fn viewport_of(
    record: &serde_json::Value,
    (paper, landscape): (Paper, bool),
    per_mm: f64,
) -> ViewportEntity {
    let at = Point2::new(
        record["at"][0].as_f64().unwrap_or(0.0),
        record["at"][1].as_f64().unwrap_or(0.0),
    );
    let (w, h) = crate::titleblock::sheet(paper, landscape);
    ViewportEntity::new(
        Point2::new(w / 2.0, h / 2.0),
        w,
        h,
        at + Vec2::new(w * per_mm / 2.0, h * per_mm / 2.0),
        1.0 / per_mm,
    )
}

/// Whether two viewports show the same of the model at the same scale,
/// wherever they lie on their papers.
fn show_the_same(a: &ViewportEntity, b: &ViewportEntity) -> bool {
    let places = LinearTolerance::DEFAULT.around(&[a.view_center, b.view_center]);
    places.coincident(a.view_center, b.view_center)
        && crate::compose::same_scale(a.scale, b.scale)
        && LinearTolerance::DEFAULT.eq(a.width, b.width)
        && LinearTolerance::DEFAULT.eq(a.height, b.height)
}

/// The layout the sheet seen by `whole` has already. It is read from what
/// the layouts show and not from their names, which may be changed, and may
/// be another sheet's (#624). Sheets drawn over each other are seen by the
/// same viewport: while fewer layouts show it than there are such sheets,
/// the newest has none.
fn laid_out(drawing: &Drawing, whole: &ViewportEntity) -> Option<LayoutId> {
    let sheets = drawing
        .groups()
        .iter()
        .filter(|(_, group)| {
            let seen = |group: &Group| {
                let frame = SheetFrame::read(&group.description)?;
                let record = serde_json::from_str(&group.description).ok()?;
                Some(viewport_of(&record, paper_of(&record)?, frame.units_per_mm))
            };
            group.name.starts_with(crate::titleblock::GROUP)
                && seen(group).is_some_and(|other| show_the_same(&other, whole))
        })
        .count();
    let mut layouts: Vec<LayoutId> = drawing
        .records()
        .filter(|(_, record)| record.space != LayoutId::MODEL)
        .filter(|(_, record)| {
            matches!(&*record.entity, Entity::Viewport(other) if show_the_same(other, whole))
        })
        .map(|(_, record)| record.space)
        .collect();
    layouts.sort_unstable();
    layouts.dedup();
    layouts.pop().filter(|_| layouts.len() + 1 >= sheets)
}

/// The layout of the drawing's sheet, made; what is said of it, or why not.
fn make(ctx: &mut CommandContext<'_>) -> Result<String, String> {
    let sheet = sheet_of(ctx.drawing)
        .ok_or("There is no sheet to lay out: compose one on a title block first.")?;
    let record: serde_json::Value = ctx
        .drawing
        .groups()
        .iter()
        .find(|(_, g)| g.name == sheet.group)
        .and_then(|(_, g)| serde_json::from_str(&g.description).ok())
        .ok_or("The sheet's title block keeps no record of its paper.")?;
    let (paper, landscape) =
        paper_of(&record).ok_or("The sheet's paper is not one a layout has.")?;
    let per_mm = sheet.frame.units_per_mm;
    let viewport = viewport_of(&record, (paper, landscape), per_mm);
    if let Some(id) = laid_out(ctx.drawing, &viewport) {
        let name = ctx
            .drawing
            .layouts()
            .get(id)
            .map_or_else(String::new, |row| row.name.clone());
        // Named what it is: what was asked for is so already, which is no
        // refusal to an intent that draws an erased sheet again (#434).
        let mut transaction = ctx.drawing.transaction();
        if transaction.rename_layout(id, name.clone()).is_ok() {
            transaction.commit();
        }
        return Ok(format!("The sheet is laid out already, on layout {name}."));
    }
    // The N of the title block's 1:N, real to paper, which is what is said
    // of the sheet. `per_mm` is that in drawing units: the same number only
    // in a drawing in millimetres (#603).
    let real = sheet_scale(ctx.drawing, &sheet);
    let (w, h) = (viewport.width, viewport.height);
    // Named after the drawing's number, or which sheet it is. The number is
    // free text, `A/01`, and may be another sheet's too: the name is as near
    // it as a layout's can be (#624).
    let number = record["number"].as_str().unwrap_or("");
    let name = name_from_text(number).unwrap_or_else(|| {
        let n = sheet
            .group
            .strip_prefix(crate::titleblock::GROUP)
            .unwrap_or("1");
        format!("Sheet {n}")
    });
    let name = ctx.drawing.layouts().free_name(&name);
    let found = ctx.drawing.layers().find(VIEWPORTS);
    let mut transaction = ctx.drawing.transaction();
    let layout = transaction
        .add_layout(Layout::named(name.clone()))
        .map_err(|e| e.to_string())?;
    transaction
        .set_layout_sheet(layout, Vec2::new(w, h))
        .map_err(|e| e.to_string())?;
    let layer = match found {
        Some(id) => id,
        None => transaction
            .add_layer(Layer::named(VIEWPORTS))
            .map_err(|e| e.to_string())?,
    };
    transaction
        .insert_with_in(
            layout,
            Entity::Viewport(viewport),
            Properties {
                layer,
                ..Properties::default()
            },
        )
        .map_err(|e| e.to_string())?;
    transaction.commit();
    Ok(format!(
        "Layout {name}: {} {}, the sheet through one viewport at {}.",
        paper.name(),
        if landscape { "landscape" } else { "portrait" },
        crate::compose::ratio_text(1.0 / real)
    ))
}

impl Command for SheetLayoutCommand {
    fn start(&mut self, ctx: &mut CommandContext<'_>) -> Step {
        match make(ctx) {
            Ok(said) | Err(said) => ctx.message(said),
        }
        Step::Finished
    }

    fn prompt(&self) -> Prompt {
        Prompt::new("Laying out the sheet")
    }

    fn expected(&self) -> ExpectedInput {
        ExpectedInput::new(InputKind::Nothing)
    }

    fn step(&mut self, _input: CommandInput, _ctx: &mut CommandContext<'_>) -> Step {
        Step::Finished
    }
}
