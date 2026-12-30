//! What a run changed of a drawing besides the objects of the space shown
//! (#618): the rows of its tables, its constraints and settings, and the
//! objects of its other spaces. A proposal says these in its headline, for
//! the overlay does not draw them.

use std::collections::BTreeSet;

use cad_core::EntityId;
use cad_document::{Drawing, DrawingSettings, LayoutId, Table, TableId, TableRow};

/// How many of one kind of thing a run adds, changes, and removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tally {
    /// One of them, and several: "layer", "layers".
    pub names: [&'static str; 2],
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

/// The difference between two drawings, the second made from the first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    /// The kinds of which something differs, and no other.
    pub tallies: Vec<Tally>,
    /// The settings that differ, each as a headline names it.
    pub settings: Vec<&'static str>,
    /// How many objects of the space shown are not changed themselves but
    /// are drawn otherwise: by a style or a definition that is.
    pub redrawn: usize,
}

impl Difference {
    /// What differs between `before` and `after`, seen from `space`.
    /// `touched` are the objects of that space already counted as added or
    /// changed.
    pub fn between(
        before: &Drawing,
        after: &Drawing,
        space: LayoutId,
        touched: &BTreeSet<EntityId>,
    ) -> Self {
        let (mut layouts, _) = rows(["layout", "layouts"], before.layouts(), after.layouts());
        // A layout made is said by its name, and what is on it with it.
        layouts.added = 0;
        let (blocks, changed_blocks) = rows(["block", "blocks"], before.blocks(), after.blocks());
        let (dim_styles, changed_dim_styles) = rows(
            ["dimension style", "dimension styles"],
            before.dim_styles(),
            after.dim_styles(),
        );
        let (mleader_styles, changed_mleader_styles) = rows(
            ["multileader style", "multileader styles"],
            before.mleader_styles(),
            after.mleader_styles(),
        );
        let (mut pictures, changed_pictures) = rows(
            ["picture", "pictures"],
            before.image_defs(),
            after.image_defs(),
        );
        // A picture comes with the image that shows it, which is counted.
        pictures.added = 0;
        let tallies = [
            elsewhere(before, after, space),
            layouts,
            rows(["layer", "layers"], before.layers(), after.layers()).0,
            rows(
                ["linetype", "linetypes"],
                before.linetypes(),
                after.linetypes(),
            )
            .0,
            rows(
                ["text style", "text styles"],
                before.text_styles(),
                after.text_styles(),
            )
            .0,
            dim_styles,
            mleader_styles,
            blocks,
            pictures,
            rows(["group", "groups"], before.groups(), after.groups()).0,
            rows(
                ["constraint", "constraints"],
                before.constraints(),
                after.constraints(),
            )
            .0,
            rows(
                ["layer state", "layer states"],
                before.layer_states(),
                after.layer_states(),
            )
            .0,
            rows(["named view", "named views"], before.views(), after.views()).0,
        ]
        .into_iter()
        .filter(|tally| tally.added + tally.changed + tally.removed > 0)
        .collect();

        let redrawn: BTreeSet<EntityId> = changed_blocks
            .into_iter()
            .map(TableRow::Block)
            .chain(changed_dim_styles.into_iter().map(TableRow::DimStyle))
            .chain(
                changed_mleader_styles
                    .into_iter()
                    .map(TableRow::MLeaderStyle),
            )
            .chain(changed_pictures.into_iter().map(TableRow::Image))
            .flat_map(|row| after.dependents_of(row))
            .filter(|id| !touched.contains(id))
            .filter(|id| after.record(*id).is_some_and(|r| r.space == space))
            .collect();
        Self {
            tallies,
            settings: settings(before.settings(), after.settings()),
            redrawn: redrawn.len(),
        }
    }
}

/// The rows that differ between two states of a table, and those there in
/// both that are not the same.
fn rows<Row: PartialEq>(
    names: [&'static str; 2],
    before: &Table<Row>,
    after: &Table<Row>,
) -> (Tally, Vec<TableId<Row>>) {
    let changed: Vec<TableId<Row>> = after
        .iter()
        .filter(|(id, row)| before.get(*id).is_some_and(|was| was != *row))
        .map(|(id, _)| id)
        .collect();
    let missing = |from: &Table<Row>, of: &Table<Row>| {
        of.iter().filter(|(id, _)| from.get(*id).is_none()).count()
    };
    let tally = Tally {
        names,
        added: missing(before, after),
        changed: changed.len(),
        removed: missing(after, before),
    };
    (tally, changed)
}

/// The objects that differ in the spaces other than `space`, but for what
/// is on a layout the run made.
fn elsewhere(before: &Drawing, after: &Drawing, space: LayoutId) -> Tally {
    let mut tally = Tally {
        names: ["object in another space", "objects in another space"],
        added: 0,
        changed: 0,
        removed: 0,
    };
    for (id, record) in after.records() {
        if record.space == space || before.layouts().get(record.space).is_none() {
            continue;
        }
        match before.record(id) {
            None => tally.added += 1,
            Some(was) if was != record => tally.changed += 1,
            Some(_) => {}
        }
    }
    tally.removed = before
        .records()
        .filter(|(id, was)| was.space != space && after.record(*id).is_none())
        .count();
    tally
}

/// The settings that differ. Every field is named, so one that is added
/// cannot be left out.
fn settings(before: DrawingSettings, after: DrawingSettings) -> Vec<&'static str> {
    let DrawingSettings {
        current_layer,
        current_color,
        current_linetype,
        current_lineweight,
        current_dim_style,
        current_text_style,
        current_mleader_style,
        ltscale,
        unit,
        point_style,
        wipeout_frame,
        image_frame,
    } = after;
    [
        (current_layer != before.current_layer, "the current layer"),
        (current_color != before.current_color, "the current colour"),
        (
            current_linetype != before.current_linetype,
            "the current linetype",
        ),
        (
            current_lineweight != before.current_lineweight,
            "the current lineweight",
        ),
        (
            current_dim_style != before.current_dim_style,
            "the current dimension style",
        ),
        (
            current_text_style != before.current_text_style,
            "the current text style",
        ),
        (
            current_mleader_style != before.current_mleader_style,
            "the current multileader style",
        ),
        (
            ltscale.to_bits() != before.ltscale.to_bits(),
            "the linetype scale",
        ),
        (unit != before.unit, "the drawing's unit"),
        (point_style != before.point_style, "the point style"),
        (wipeout_frame != before.wipeout_frame, "the wipeout frames"),
        (image_frame != before.image_frame, "the image frames"),
    ]
    .into_iter()
    .filter_map(|(differs, name)| differs.then_some(name))
    .collect()
}
