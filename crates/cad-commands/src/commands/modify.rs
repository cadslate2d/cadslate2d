//! ERASE, and what every command that acts on a selection set shares.
//!
//! Such a command accepts a selection made beforehand (noun–verb) or asks for
//! one (verb–noun). Building the set is the session's job — clicks, windows, and
//! crossing boxes work the same at the idle prompt and at `Select objects:` —
//! so these state machines only say when they want one.

use cad_core::{Aabb, EntityId};
use cad_document::{Drawing, Entity};
use cad_input::{ExpectedInput, InputKind};

use crate::{Command, CommandContext, CommandInput, Prompt, Step, TransientEdit};

pub(super) const SELECT_OBJECTS: &str = "Select objects";
pub(super) const NOTHING_SELECTED: &str = "No objects selected.";

pub(super) fn selection_expected() -> ExpectedInput {
    ExpectedInput::new(InputKind::Selection)
}

/// "1 polyline", "2 polylines".
pub(super) fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

/// The current selection as the sources of an edit. With nothing selected
/// there is nothing to edit: says so and returns `None`.
pub(super) fn adopt_selection(ctx: &mut CommandContext<'_>) -> Option<TransientEdit> {
    let edit = TransientEdit::of(ctx.selection);
    if edit.is_empty() {
        ctx.message(NOTHING_SELECTED);
        return None;
    }
    Some(edit)
}

/// The box of those of `entities` that have bounds, or `None` when none has:
/// a construction line answers for its bounds with a stand-in a million units
/// long (ADR-0031), which is not where it is.
pub(super) fn extent_of<'a>(
    drawing: &Drawing,
    entities: impl IntoIterator<Item = &'a Entity>,
) -> Option<Aabb> {
    entities
        .into_iter()
        .filter(|entity| !entity.is_unbounded())
        .map(|entity| drawing.bounds_of(entity))
        .reduce(|a, b| a.union(&b))
}

/// The box `entities` are placed by, its corner or its centre: that of those
/// with bounds, or where none has, of the construction lines' base points.
/// `None` only for no entities.
pub(super) fn placing_box<'a>(
    drawing: &Drawing,
    entities: impl IntoIterator<Item = &'a Entity> + Clone,
) -> Option<Aabb> {
    extent_of(drawing, entities.clone()).or_else(|| {
        entities
            .into_iter()
            .filter_map(Entity::construction)
            .map(|(base, ..)| Aabb::from_points(base, base))
            .reduce(|a, b| a.union(&b))
    })
}

// ── ERASE ──

#[derive(Debug)]
pub(crate) struct EraseCommand;

impl EraseCommand {
    fn erase(ctx: &mut CommandContext<'_>) -> Step {
        let ids: Vec<EntityId> = ctx.selection.iter().collect();
        if ids.is_empty() {
            ctx.message(NOTHING_SELECTED);
            return Step::Finished;
        }
        let mut transaction = ctx.transaction();
        for id in &ids {
            transaction
                .remove(*id)
                .expect("selected entities are live and appear once");
        }
        transaction.commit();
        ctx.message(format!("{} erased.", ids.len()));
        Step::Finished
    }
}

impl Command for EraseCommand {
    fn start(&mut self, ctx: &mut CommandContext<'_>) -> Step {
        if ctx.selection.is_empty() {
            Step::Continue
        } else {
            Self::erase(ctx)
        }
    }

    fn prompt(&self) -> Prompt {
        Prompt::new(SELECT_OBJECTS)
    }

    fn expected(&self) -> ExpectedInput {
        selection_expected()
    }

    fn step(&mut self, input: CommandInput, ctx: &mut CommandContext<'_>) -> Step {
        match input {
            CommandInput::Accept => Self::erase(ctx),
            _ => Step::Continue,
        }
    }
}
