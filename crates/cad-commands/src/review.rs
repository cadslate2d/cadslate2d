//! A drawing's review (#349): what is plainly wrong with a sheet a request
//! made, said so it can be put right before the proposal is shown. Words
//! that run into each other; anything off the sheet; a drawing that fills a
//! sliver of its sheet, as one shrunk to a scale the sheet was already
//! enlarged by; a sheet whose sizes are typed instead of dimensioned. Each
//! finding is a sentence a model can act on. Nothing here changes the
//! drawing.

use cad_core::{Aabb, EntityId, Point2, Vec2};
use cad_document::{Drawing, Entity};

use crate::titleblock::GROUP;

/// The most findings of one kind that are spelled out; the rest are counted.
const SPELLED_OUT: usize = 6;

/// How much of the smaller of two texts' boxes another must cover for the
/// two to run into each other.
const OVERLAP: f64 = 0.2;

/// Below this share of the sheet inside its border, a drawing is not drawn
/// at the sheet's scale.
const FILLED: f64 = 0.12;

/// An object of the drawing and the box round it.
type Boxed<'e> = (EntityId, &'e Entity, Aabb);

/// What is wrong with `drawing` as a sheet, each finding a sentence; empty
/// when nothing is.
pub fn review(drawing: &Drawing) -> Vec<String> {
    let tables = drawing.tables();
    let boxed: Vec<(EntityId, &Entity, Aabb)> = drawing
        .entities()
        // An xline or a ray has no box to be on a sheet with (ADR-0031);
        // a layout's paper — a sheet's viewport onto it (#358) — is not the
        // sheet drawn in the model.
        .filter(|(id, entity)| {
            !entity.is_unbounded()
                && drawing
                    .record(*id)
                    .is_some_and(|r| r.space == cad_document::LayoutId::MODEL)
        })
        .map(|(id, entity)| (id, entity, entity.bounds(tables)))
        .collect();
    let mut findings = Vec::new();
    // Each text, and the figures of each dimension where its style lays
    // them out: a callout over a dimension's figures is as unreadable as
    // one over another text (#358).
    let mut texts: Vec<(String, Aabb)> = boxed
        .iter()
        .filter_map(|(_, entity, b)| Some((words(entity)?.to_owned(), *b)))
        .collect();
    for (_, entity, _) in &boxed {
        if let Entity::Dimension(dimension) = entity {
            let layout = dimension.layout(tables.dim_style(dimension.style));
            texts.extend(layout.text.map(|text| {
                let bounds = text.bounds();
                (text.content, bounds)
            }));
        }
    }
    findings.extend(overlapping_texts(&texts));
    findings.extend(structure(drawing));
    findings.extend(dimensions_on_nothing(drawing));
    findings.extend(on_layer_zero(drawing));
    let sheets = sheets(drawing, &boxed);
    if !sheets.is_empty() {
        findings.extend(off_the_sheets(&sheets, &boxed));
        // A sheet with nothing drawn on it is one asked for alone — a title
        // block round views already drawn, which the review does not see:
        // only what is drawn on the sheet can be too small or undimensioned.
        let drawn: Vec<(&Sheet, Vec<Boxed>)> = by_sheet(&sheets, &boxed)
            .into_iter()
            .filter(|(sheet, on)| {
                on.iter()
                    .any(|(id, entity, _)| !sheet.members.contains(id) && words(entity).is_none())
            })
            .collect();
        if drawn.is_empty() {
            return findings;
        }
        // What is read at a sheet's scale, or against its size, is said of
        // each sheet by itself, named where there are several.
        let of_each = |check: &dyn Fn(&Sheet, &[Boxed]) -> Vec<String>| {
            let mut said = Vec::new();
            for (sheet, on) in &drawn {
                let found = check(sheet, on).into_iter();
                said.extend(found.map(|f| said_of(&sheet.number, sheets.len(), f)));
            }
            said
        };
        findings.extend(of_each(&sliver));
        findings.extend(of_each(&|sheet, on| {
            hiding_fills(drawing, on, sheet.units_per_mm)
        }));
        findings.extend(scales_said(drawing));
        findings.extend(fills_over_voids(drawing, &boxed));
        findings.extend(labels_on_lines(drawing, &boxed));
        findings.extend(of_each(&too_small));
        let dimensioned = boxed
            .iter()
            .any(|(_, entity, _)| matches!(entity, Entity::Dimension(_)));
        if !dimensioned {
            findings.push(
                "The sheet has no dimensions: sizes are typed as text. Dimension the views with dim_linear (and dim_radius, dim_diameter), drawn at true size so the dimensions measure what they say."
                    .to_owned(),
            );
        }
    }
    findings
}

/// Below this spacing on paper, a pattern's lines crowd the labels laid on
/// it, millimetres: ANSI37 at the sheet's scale is 3.2 mm, both ways.
const BUSY: f64 = 4.0;

/// The colour `id` prints in: its own, or its layer's; the foreground, 7,
/// when neither says.
fn ink(drawing: &Drawing, id: EntityId) -> u8 {
    use cad_document::Color;
    let Some(properties) = drawing.properties(id) else {
        return 7;
    };
    match properties.color {
        Color::Index(n) => n,
        _ => match drawing.layers().get(properties.layer).map(|l| l.color) {
            Some(Color::Index(n)) => n,
            _ => 7,
        },
    }
}

fn layer_name(drawing: &Drawing, id: EntityId) -> String {
    drawing
        .properties(id)
        .and_then(|p| drawing.layers().get(p.layer))
        .map_or_else(|| "0".to_owned(), |l| l.name.clone())
}

/// Fills that hide what is drawn on them (#358): a solid fill the colour
/// of the lines on it — roads filled black under their crosswalks, curbs,
/// and centrelines, which vanish into it when printed — and hatching whose
/// lines crowd the labels on it, closer than [`BUSY`] on paper.
fn hiding_fills(drawing: &Drawing, boxed: &[(EntityId, &Entity, Aabb)], unit: f64) -> Vec<String> {
    use cad_document::HatchStyle;
    let mut out = Vec::new();
    // Solid fills, by layer: the layers of what vanishes into them.
    let mut solid: Vec<(String, Vec<String>)> = Vec::new();
    // Busy hatching, by layer: its pattern, spacing on paper, labels, and
    // the scale that spaces its lines [`BUSY`] apart.
    let mut busy: Vec<(String, String, f64, usize, f64)> = Vec::new();
    for (id, entity, b) in boxed {
        let Entity::Hatch(hatch) = entity else {
            continue;
        };
        let on: Vec<&(EntityId, &Entity, Aabb)> = boxed
            .iter()
            .filter(|(other, e, ob)| {
                other != id
                    && !matches!(e, Entity::Hatch(_))
                    && b.intersects(ob)
                    && hatch.contains(ob.center())
            })
            .collect();
        let layer = layer_name(drawing, *id);
        match &hatch.style {
            HatchStyle::Solid => {
                let colour = ink(drawing, *id);
                let hidden: Vec<String> = on
                    .iter()
                    .filter(|(other, e, _)| words(e).is_none() && ink(drawing, *other) == colour)
                    .map(|(other, ..)| layer_name(drawing, *other))
                    .collect();
                if hidden.is_empty() {
                    continue;
                }
                let at = match solid.iter().position(|(l, _)| *l == layer) {
                    Some(at) => at,
                    None => {
                        solid.push((layer.clone(), Vec::new()));
                        solid.len() - 1
                    }
                };
                for name in hidden {
                    if name != layer && !solid[at].1.contains(&name) {
                        solid[at].1.push(name);
                    }
                }
            }
            HatchStyle::Pattern { name, scale, .. } => {
                let Some(pattern) = cad_document::hatch_pattern(name) else {
                    continue;
                };
                let spacing = pattern
                    .families
                    .iter()
                    .map(|f| f.spacing.abs())
                    .fold(f64::INFINITY, f64::min)
                    * scale
                    / unit;
                let labels = on.iter().filter(|(_, e, _)| words(e).is_some()).count();
                if !(spacing < BUSY && labels > 0) {
                    continue;
                }
                let enough = (scale * BUSY / spacing).ceil();
                match busy.iter_mut().find(|(l, ..)| *l == layer) {
                    Some(row) => row.3 += labels,
                    None => busy.push((layer, name.clone(), spacing, labels, enough)),
                }
            }
        }
    }
    for (layer, hidden) in solid.into_iter().filter(|(_, h)| !h.is_empty()) {
        out.push(format!(
            "The solid fill on {layer} prints in the colour of what is drawn on it — {} — which vanishes into it on paper. Give {layer} a light colour (`color` 9, a light grey) or a pattern, and draw what is on it in a colour of its own.",
            hidden.join(", ")
        ));
    }
    for (layer, pattern, spacing, labels, enough) in busy {
        let (said, is) = if labels == 1 {
            ("1 label lies".to_owned(), "is")
        } else {
            (format!("{labels} labels lie"), "are")
        };
        out.push(format!(
            "{said} on {pattern} hatching on {layer}, its lines {} mm apart on paper, and {is} hard to read there. Make the hatch's `scale` at least {} — lines {BUSY} mm or more apart — or fill it solid in a light colour (`color` 9).",
            number(spacing),
            number(enough)
        ));
    }
    out
}

/// How much of a label's box, each side, a line may graze without
/// crossing it: a tenth.
const GRAZE: f64 = 0.1;

/// Labels laid over the drawing (#358): beam V01's bottom-bar callout on
/// the bars it names. A text crossed by a line, curve, or outline on
/// another layer — a leader from it, a title block's cells, a table's
/// grid are on the text's own — is hard to read and reads as part of the
/// drawing.
fn labels_on_lines(drawing: &Drawing, boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<String> {
    let tables = drawing.tables();
    // The program's own words — a section's letters, a view's title, the
    // title block, notes, tables — are placed by it, not the model.
    let placed = [
        crate::titleblock::LAYER,
        crate::compose::TITLE_LAYER,
        crate::compose::SECTION_LAYER,
        crate::bom::TABLE_LAYER,
        crate::bom::BALLOON_LAYER,
        crate::commands::NOTES_LAYER,
    ];
    let mut crossed: Vec<(String, String)> = Vec::new();
    for (id, entity, b) in boxed {
        let Some(text) = words(entity) else {
            continue;
        };
        let layer = layer_name(drawing, *id);
        if placed.contains(&layer.as_str()) {
            continue;
        }
        let (w, h) = (b.max().x - b.min().x, b.max().y - b.min().y);
        let inner = Aabb::from_points(
            Point2::new(b.min().x + w * GRAZE, b.min().y + h * GRAZE),
            Point2::new(b.max().x - w * GRAZE, b.max().y - h * GRAZE),
        );
        let over = boxed.iter().find(|(other, e, ob)| {
            other != id
                && words(e).is_none()
                && !matches!(
                    e,
                    Entity::Dimension(_) | Entity::Hatch(_) | Entity::Viewport(_)
                )
                && ob.intersects(&inner)
                && layer_name(drawing, *other) != layer
                && e.crosses(&inner, tables)
        });
        if let Some((other, ..)) = over {
            crossed.push((text.to_owned(), layer_name(drawing, *other)));
        }
    }
    if crossed.is_empty() {
        return Vec::new();
    }
    let named: Vec<String> = crossed
        .iter()
        .take(SPELLED_OUT)
        .map(|(text, on)| format!("\"{text}\" on {on}"))
        .collect();
    let more = crossed.len().saturating_sub(SPELLED_OUT);
    let (count, lie) = if crossed.len() == 1 {
        ("1 label".to_owned(), "lies")
    } else {
        (format!("{} labels", crossed.len()), "lie")
    };
    vec![format!(
        "{count} {lie} over the drawing's lines — {}{}: hard to read, and read as part of what is drawn. Move each clear of what it names, beside it, with a `leader` to it where it is not plain what it labels.",
        named.join(", "),
        if more > 0 {
            format!(", and {more} more")
        } else {
            String::new()
        }
    )]
}

/// How many points each way two hatches' common box is sampled at.
const SAMPLES: u32 = 12;

/// The points of a closed outline: a closed polyline's vertices.
fn ring(entity: &Entity) -> Option<Vec<Point2>> {
    match entity {
        Entity::Polyline(p) if p.closes() && p.vertices.len() >= 3 => Some(p.vertices.clone()),
        _ => None,
    }
}

/// Hatching where there is no material (#358): culvert H01's inlet face
/// hatched whole, its opening with it, and its walls' and slabs' own
/// hatches laid over that one. Two hatches that fill the same ground, and
/// a hatch over a closed outline inside its own boundary — on the
/// boundary's layer, so an opening, not a marking drawn on the fill.
fn fills_over_voids(drawing: &Drawing, boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<String> {
    let hatches: Vec<(EntityId, &cad_document::HatchEntity, Aabb)> = boxed
        .iter()
        .filter_map(|(id, e, b)| match e {
            Entity::Hatch(h) => Some((*id, h, *b)),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    // Overlaps: a grid inside where two boxes meet, a point in both fills.
    let mut overlaps = 0;
    for (i, (_, a, ab)) in hatches.iter().enumerate() {
        for (_, b, bb) in &hatches[i + 1..] {
            if !ab.intersects(bb) {
                continue;
            }
            let lo = Point2::new(ab.min().x.max(bb.min().x), ab.min().y.max(bb.min().y));
            let hi = Point2::new(ab.max().x.min(bb.max().x), ab.max().y.min(bb.max().y));
            let (w, h) = (hi.x - lo.x, hi.y - lo.y);
            let size = (ab.max() - ab.min())
                .length()
                .max((bb.max() - bb.min()).length());
            if w <= size * 1e-6 || h <= size * 1e-6 {
                continue;
            }
            // A grid fine enough to land in a wall's thickness beside an
            // opening, each point half a step in from the box's edges.
            let at = |k: u32, of: f64| (f64::from(k) + 0.5) / f64::from(SAMPLES) * of;
            let common = (0..SAMPLES).any(|i| {
                (0..SAMPLES).any(|j| {
                    let q = Point2::new(lo.x + at(i, w), lo.y + at(j, h));
                    a.contains(q) && b.contains(q)
                })
            });
            if common {
                overlaps += 1;
            }
        }
    }
    if overlaps > 0 {
        out.push(format!(
            "{} hatched regions fill ground another hatch fills too: drawn twice, one over the other. Hatch each region once — a wall, a slab — its inside point in it, after the outlines that bound it.",
            overlaps * 2
        ));
    }
    // Voids: a closed outline inside a hatch, on its boundary's layer.
    let mut voids = 0;
    for (_, hatch, hb) in &hatches {
        let size = (hb.max() - hb.min()).length();
        // The outline that bounds it: a closed one with the hatch's box.
        let bounding = boxed.iter().find(|(_, e, b)| {
            ring(e).is_some()
                && (b.min() - hb.min()).length() <= size * 1e-6
                && (b.max() - hb.max()).length() <= size * 1e-6
        });
        let Some((outer, ..)) = bounding else {
            continue;
        };
        let layer = layer_name(drawing, *outer);
        voids += boxed
            .iter()
            .filter(|(id, e, b)| {
                id != outer
                    && layer_name(drawing, *id) == layer
                    && (b.max() - b.min()).length() > size * 0.05
                    && ring(e).is_some_and(|r| r.iter().all(|q| hatch.contains(*q)))
                    && hatch.contains(b.center())
            })
            .count();
    }
    if voids > 0 {
        let said = if voids == 1 {
            "1 closed outline lies inside a hatch that fills over it".to_owned()
        } else {
            format!("{voids} closed outlines lie inside a hatch that fills over them")
        };
        out.push(format!(
            "{said}, on its boundary's layer: openings hatched as if solid. Hatch only the material between an outline and the opening inside it — its inside point in the solid part, drawn after both outlines — and never over an opening."
        ));
    }
    out
}

/// What a view's own words say against what it is (#358): a scale written
/// in it that is not the one it is drawn at — spillway H02's section B-B
/// said 1:50 and was drawn at the sheet's 1:100 — and its title written
/// again, the program having titled it.
fn scales_said(drawing: &Drawing) -> Vec<String> {
    use crate::compose::{same_scale, sheet_of, sheet_scale, view_group, views_on};
    let Some(sheet) = sheet_of(drawing) else {
        return Vec::new();
    };
    // The sheet's own scale, as its title block writes it.
    let sheet_ratio = 1.0 / sheet_scale(drawing, &sheet);
    // Words that are a table's or the notes' speak for the sheet, not a view.
    let sheet_words = [
        crate::commands::NOTES_LAYER,
        crate::bom::TABLE_LAYER,
        crate::compose::TITLE_LAYER,
    ];
    let mut out = Vec::new();
    for view in views_on(drawing, &sheet.group) {
        let drawn = view.ratio.unwrap_or(sheet_ratio);
        let group = view_group(&sheet.group, &view.id);
        let Some((_, members)) = drawing.groups().iter().find(|(_, g)| g.name == group) else {
            continue;
        };
        let title = view.title.to_lowercase();
        let bare = title.split(" (").next().unwrap_or(&title).trim().to_owned();
        let mut wrong: Option<f64> = None;
        let mut twice = false;
        for id in &members.members {
            let Some(entity) = drawing.entity(*id) else {
                continue;
            };
            let Some(text) = words(entity) else {
                continue;
            };
            let layer = layer_name(drawing, *id);
            if sheet_words.contains(&layer.as_str()) {
                continue;
            }
            if let Some(said) = crate::stated::stated(text)
                .scales
                .into_iter()
                .find(|s| !same_scale(*s, drawn))
            {
                wrong = Some(said);
            }
            // A title long enough to be told from a label's word.
            if bare.len() >= 8 && text.to_lowercase().contains(&bare) {
                twice = true;
            }
        }
        if let Some(said) = wrong {
            out.push(format!(
                "View {} says {} and is drawn at {}: what it says and what it measures on paper must agree. Give the view the `scale` it says — a section or a free view may have its own — or say {}.",
                view.id,
                crate::compose::ratio_text(said),
                crate::compose::ratio_text(drawn),
                crate::compose::ratio_text(drawn)
            ));
        }
        if twice {
            out.push(format!(
                "View {}'s title is written twice: the program titles each view from its `title`, with its scale when it has its own. Put all the title should say — its scale too, when asked — in the view's `title`, and leave it out of the view's own text.",
                view.id
            ));
        }
    }
    out
}

/// Below this share of its sheet used, a sheet is larger than its views
/// need, if a smaller one holds them.
const ROOMY: f64 = 0.35;

/// How much of its sheet a drawing uses: the box round what is drawn
/// inside the border, against the border's; `None` with no sheet.
fn used(drawing: &Drawing) -> Option<f64> {
    let frame = crate::compose::sheet_of(drawing)?.frame;
    let tables = drawing.tables();
    let members: Vec<EntityId> = drawing
        .groups()
        .iter()
        .filter(|(_, g)| g.name.starts_with(GROUP))
        .flat_map(|(_, g)| g.members.clone())
        .collect();
    let drawn = drawing
        .entities()
        .filter(|(id, e)| {
            !members.contains(id)
                && !e.is_unbounded()
                && drawing
                    .record(*id)
                    .is_some_and(|r| r.space == cad_document::LayoutId::MODEL)
        })
        .map(|(_, e)| e.bounds(tables))
        .filter(|b| inside(&frame.border, b))
        .reduce(|a, b| a.union(&b))?;
    Some(area(&drawn) / area(&frame.border))
}

/// The commands that compose a sheet: what they refuse is the layout.
const COMPOSING: [&str; 4] = ["VIEWFRAME", "BOMTABLE", "NOTES", "BALLOON"];

/// The scales a drafter gives a sheet, 1:N, in order.
const STANDARD_SCALES: [f64; 19] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 75.0, 100.0, 125.0, 200.0, 250.0, 500.0, 1000.0, 1250.0,
    2000.0, 2500.0, 5000.0, 10000.0,
];

/// The operations of the sheet that operation `at` is on: from its title
/// block — from the document's start, for the first — to the next one.
fn sheet_operations(operations: &[cad_intent::Operation], at: usize) -> std::ops::Range<usize> {
    let mut range = 0..operations.len();
    let blocks = operations
        .iter()
        .enumerate()
        .filter(|(_, op)| matches!(op, cad_intent::Operation::TitleBlock { .. }));
    for (block, _) in blocks.skip(1) {
        if block > at {
            range.end = block;
            break;
        }
        range.start = block;
    }
    range
}

/// `intent` as far as the sheet of the operations `own` goes, that sheet on
/// `paper`: what comes after it says nothing of whether it composes.
fn on_paper(
    intent: &cad_intent::Intent,
    own: &std::ops::Range<usize>,
    paper: cad_intent::PaperSize,
) -> cad_intent::Intent {
    let mut tried = intent.clone();
    tried.operations.truncate(own.end);
    for op in &mut tried.operations[own.start..] {
        if let cad_intent::Operation::TitleBlock { paper: on, .. } = op {
            *on = paper;
        }
    }
    tried
}

/// `intent` with the sheet of the operations `own` on `paper` at 1:`to`,
/// and a dimension scale that was the sheet's moved with it.
fn rescaled(
    intent: &cad_intent::Intent,
    own: &std::ops::Range<usize>,
    paper: cad_intent::PaperSize,
    from: f64,
    to: f64,
) -> cad_intent::Intent {
    use cad_intent::Operation;
    let mut tried = on_paper(intent, own, paper);
    for op in &mut tried.operations[own.start..] {
        match op {
            Operation::TitleBlock { scale, .. } => *scale = Some(to),
            Operation::DimScale { scale } if (*scale - from).abs() < 1e-9 => *scale = to,
            _ => {}
        }
    }
    tried
}

/// A document reviewed as a sheet of its own: run on an empty drawing in
/// `unit` (a suffix, `mm`), as the AI service does before it answers with
/// it. `None` when it does not run there — it acts on objects of a drawing
/// it was not given — so there is nothing to review.
pub fn review_document(intent: &cad_intent::Intent, unit: Option<&str>) -> Option<Vec<String>> {
    review_stated(intent, unit, &crate::stated::Stated::default())
}

/// [`review_document`], held to what the request `stated` of its sheet
/// (#358): where the document departs from the paper or a scale the
/// request names is a finding, and no finding advises another paper or
/// scale than the one stated — what does not fit is said, not changed.
pub fn review_stated(
    intent: &cad_intent::Intent,
    unit: Option<&str>,
    stated: &crate::stated::Stated,
) -> Option<Vec<String>> {
    let departures = crate::stated::departures(intent, stated);
    let mut findings = review_unstated(intent, unit, stated)?;
    findings.extend(departures);
    Some(findings)
}

fn review_unstated(
    intent: &cad_intent::Intent,
    unit: Option<&str>,
    stated: &crate::stated::Stated,
) -> Option<Vec<String>> {
    let run = |intent: &cad_intent::Intent| crate::intent::run_on_empty(intent, unit);
    // A finding of the sheet that operation `at` is on.
    let said = |at: usize, finding: String| {
        let blocks: Vec<usize> = intent
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| matches!(op, cad_intent::Operation::TitleBlock { .. }))
            .map(|(block, _)| block)
            .collect();
        let number = blocks.iter().filter(|block| **block <= at).count().max(1);
        said_of(&number.to_string(), blocks.len(), finding)
    };
    match run(intent) {
        // A hatch passed over is still the model's to put right (#358).
        Ok((session, ran)) => {
            let mut findings = review(session.drawing());
            findings.extend(free_views_disagree(session.drawing(), intent));
            // A sheet larger than its views need, when the request named
            // none (#358): the U01 plan's 400 × 300 mm on A0 left most of
            // it empty. The smallest paper it composes on at its scale.
            let roomy = used(session.drawing()).is_some_and(|share| share < ROOMY);
            if roomy && stated.paper.is_none() {
                use cad_intent::{Operation, PaperSize};
                let order = [
                    PaperSize::A4,
                    PaperSize::A3,
                    PaperSize::A2,
                    PaperSize::A1,
                    PaperSize::A0,
                ];
                // The last sheet, which is the one `used` measures.
                let last = intent.operations.len();
                let own = sheet_operations(&intent.operations, last);
                let current = intent.operations[own.clone()]
                    .iter()
                    .find_map(|op| match op {
                        Operation::TitleBlock { paper, .. } => Some(*paper),
                        _ => None,
                    });
                let at = current.and_then(|p| order.iter().position(|o| *o == p));
                let smallest = at.and_then(|at| {
                    order[..at]
                        .iter()
                        .rev()
                        .take_while(|smaller| run(&on_paper(intent, &own, **smaller)).is_ok())
                        .last()
                        .copied()
                });
                if let (Some(paper), Some(smaller)) = (current, smallest) {
                    findings.push(said(last, format!(
                        "The views take under a third of the {paper:?} sheet, and they compose on {smaller:?} at the same scale: use {smaller:?}, so the drawing fills its sheet."
                    )));
                }
            }
            findings.extend(ran.iter().filter_map(|r| r.skipped.as_ref()).map(|why| {
                format!(
                    "HATCH was skipped, {why}: draw the closed outline it fills in that view, its point well inside it, or leave the hatch out."
                )
            }));
            Some(findings)
        }
        // A sheet that cannot be composed — a view with no room — is the
        // document's own layout, which a revision can put right; any other
        // refusal is the program's answer to the request, not a finding.
        // The smallest paper it composes on, the rest the same, is said.
        Err(crate::intent::RunError::Refused {
            operation,
            command,
            reason,
        }) if COMPOSING.contains(&command) => {
            use cad_intent::{Operation, PaperSize};
            // The sheet that was refused, of several.
            let own = sheet_operations(&intent.operations, operation);
            let sheet = &intent.operations[own.clone()];
            let larger = |paper: PaperSize| {
                let order = [
                    PaperSize::A4,
                    PaperSize::A3,
                    PaperSize::A2,
                    PaperSize::A1,
                    PaperSize::A0,
                ];
                let at = order.iter().position(|p| *p == paper).unwrap_or(0);
                order[at + 1..].to_vec()
            };
            let current = sheet.iter().find_map(|op| match op {
                Operation::TitleBlock { paper, .. } => Some(*paper),
                _ => None,
            });
            // Only a sheet without room is told of paper and scale.
            // A view at its own scale is told in the reason what fits:
            // the sheet's paper and scale do not size it; nor does any
            // scale a view whose text and dimensions are its size (#358).
            let room = reason.contains("there is not that much room")
                && !reason.contains("its own scale alone sets its size")
                && !reason.contains("a smaller scale would not make room");
            // What the request fixed is not advised away (#358): no other
            // paper when it named one, no other scale when it gave the
            // sheet's.
            let sheet_scale = sheet.iter().find_map(|op| match op {
                Operation::TitleBlock { scale, .. } => Some(scale.unwrap_or(1.0)),
                _ => None,
            });
            let paper_fixed = stated.paper.is_some();
            let scale_fixed = sheet_scale
                .is_some_and(|n| stated.scales.iter().any(|s| (s * n - 1.0).abs() < 1e-9));
            let fits = current.filter(|_| room && !paper_fixed).and_then(|paper| {
                larger(paper)
                    .into_iter()
                    .find(|bigger| run(&on_paper(intent, &own, *bigger)).is_ok())
            });
            // No paper large enough at this scale: the first standard scale,
            // on this paper or on A0, at which it does compose — a number to
            // give back, as a detail is told the ratio that fits (#358).
            let scaled = (room && fits.is_none() && !paper_fixed && !scale_fixed)
                .then(|| {
                    let (paper, scale) = sheet.iter().find_map(|op| match op {
                        Operation::TitleBlock { paper, scale, .. } => {
                            Some((*paper, scale.unwrap_or(1.0)))
                        }
                        _ => None,
                    })?;
                    let papers = if paper == PaperSize::A0 {
                        vec![paper]
                    } else {
                        vec![paper, PaperSize::A0]
                    };
                    papers.into_iter().find_map(|on| {
                        STANDARD_SCALES
                            .iter()
                            .copied()
                            .filter(|n| *n > scale)
                            .find(|n| run(&rescaled(intent, &own, on, scale, *n)).is_ok())
                            .map(|n| (on, n))
                    })
                })
                .flatten();
            // A view's own scale the request gave is not advised away either.
            let reason = match reason.find(" A `scale` of") {
                Some(at) if !stated.scales.is_empty() => &reason[..at],
                _ => reason.as_str(),
            };
            let reason = reason.trim_end_matches('.');
            let fixed = paper_fixed || scale_fixed || !stated.scales.is_empty();
            let advice = match (fits, scaled) {
                (None, None) if room && fixed => " The request fixes this sheet and its scales: make room on it — less drawn around each view, fewer or narrower notes, views stacked rather than side by side — or keep them as they are and say in `reply` what does not fit, rather than choosing another sheet or scale.".to_owned(),
                (Some(paper), _) => format!(
                    " At this scale it composes on {paper:?}: use {paper:?}, or a smaller scale, narrower notes, or fewer views."
                ),
                (None, Some((paper, n))) => format!(
                    " Not even A0 has room at this scale. On {paper:?} it composes at 1:{n}: give the title block `paper` {paper:?} and `scale` {n}, and `dim_scale` {n}."
                ),
                (None, None) if room => " Not even A0 has room at this scale: choose a smaller scale, narrower notes, or fewer views.".to_owned(),
                (None, None) => String::new(),
            };
            // What the notes take, measured, where neither paper nor scale
            // is the answer (AI service #15): the L-bracket's one-line note,
            // 120 mm wide on the A4 its request fixed, left no room and
            // composed at 110; another's notes took the room its bill of
            // materials needed. Told the width that composes, or that the
            // sheet composes without them, a model is not left to guess.
            let notes = if room && fits.is_none() && scaled.is_none() {
                notes_room(intent, &own, |tried| run(tried).is_ok())
            } else {
                String::new()
            };
            Some(vec![said(
                operation,
                format!("The sheet could not be composed: {reason}.{advice}{notes}"),
            )])
        }
        // So is what a view's own drawing refuses — a hatch with no closed
        // boundary: the view's geometry, which the model draws again.
        Err(crate::intent::RunError::Refused {
            operation,
            command,
            reason,
        }) if matches!(
            intent.operations.get(operation),
            Some(cad_intent::Operation::View { .. })
        ) =>
        {
            let id = match &intent.operations[operation] {
                cad_intent::Operation::View { id, .. } => id.clone(),
                _ => String::new(),
            };
            let reason = reason.trim_end_matches('.');
            Some(vec![format!(
                "View {id} could not be drawn: {command} refused: {reason}. Draw the view's geometry so that it does what is asked of it."
            )])
        }
        Err(_) => None,
    }
}

/// The narrowest the notes are tried at, paper millimetres: a few words a
/// line.
const NARROWEST_NOTES: f64 = 40.0;

/// How a sheet with no room composes by its notes: the widest width, in
/// steps of ten paper millimetres below the widest they have, at which it
/// does, every note no wider — or, at none, whether it does without them.
/// Empty when it has no notes, or composes neither way. The sheet is that
/// of the operations `own`; another's notes are left as they are.
fn notes_room(
    intent: &cad_intent::Intent,
    own: &std::ops::Range<usize>,
    composes: impl Fn(&cad_intent::Intent) -> bool,
) -> String {
    use cad_intent::Operation;
    let widest = intent.operations[own.clone()]
        .iter()
        .filter_map(|op| match op {
            Operation::Notes { width, .. } => Some(width.unwrap_or(crate::commands::notes::WIDTH)),
            _ => None,
        })
        .fold(None, |most: Option<f64>, w| {
            Some(most.map_or(w, |m| m.max(w)))
        });
    let Some(widest) = widest else {
        return String::new();
    };
    let narrowed = |at: f64| {
        let mut tried = intent.clone();
        tried.operations.truncate(own.end);
        for op in &mut tried.operations[own.start..] {
            if let Operation::Notes { width, .. } = op {
                *width = Some(width.unwrap_or(crate::commands::notes::WIDTH).min(at));
            }
        }
        tried
    };
    let mut at = ((widest - 1.0) / 10.0).floor() * 10.0;
    while at >= NARROWEST_NOTES {
        if composes(&narrowed(at)) {
            return format!(
                " With the notes no wider than {} mm it composes: give each `notes` a `width` of {} or less.",
                number(at),
                number(at)
            );
        }
        at -= 10.0;
    }
    let mut without = intent.clone();
    without.operations.truncate(own.end);
    let mut at = 0;
    without.operations.retain(|op| {
        at += 1;
        at <= own.start || !matches!(op, Operation::Notes { .. })
    });
    if composes(&without) {
        return " Without its notes the sheet composes, at any width they take: leave out notes the request does not ask for, and say in `reply` what they would have said.".to_owned();
    }
    String::new()
}

/// A view's outline: the box round its continuous lines — not its text,
/// dimensions, fills, centre or hidden lines, balloons, or markers — which
/// is the object as the view shows it.
fn outline(drawing: &Drawing, sheet: &str, view: &crate::compose::ViewRecord) -> Option<Aabb> {
    let tables = drawing.tables();
    let name = crate::compose::view_group(sheet, &view.id);
    let members = drawing
        .groups()
        .iter()
        .find(|(_, g)| g.name == name)
        .map(|(_, g)| g.members.clone())
        .unwrap_or_default();
    let skipped = [crate::compose::SECTION_LAYER, crate::bom::BALLOON_LAYER]
        .map(|name| drawing.layers().find(name));
    members
        .iter()
        .filter_map(|id| Some((drawing.entity(*id)?, drawing.record(*id)?)))
        .filter(|(e, record)| {
            let layer = drawing.layers().get(record.properties.layer);
            let linetype = match record.properties.linetype {
                cad_document::Linetype::ByLayer => {
                    layer.map_or(cad_document::Linetype::CONTINUOUS, |l| l.linetype)
                }
                other => other,
            };
            !matches!(
                e,
                Entity::Text(_) | Entity::MText(_) | Entity::Dimension(_) | Entity::Hatch(_)
            ) && (linetype == cad_document::Linetype::ByBlock
                || linetype == cad_document::Linetype::CONTINUOUS)
                && !skipped.contains(&Some(record.properties.layer))
        })
        .map(|(e, _)| e.bounds(tables))
        .reduce(|a, b| a.union(&b))
}

/// A free view that says where it looks from (#361) shows the object as a
/// projected view from there would (AI service #15): MK-III's rear view, a
/// free view looking from behind, stood on 130 while the front stood on 0,
/// the armour 1820 tall from behind and 1950 from the front. Its outline
/// spans the principal view's height (from a side or behind) or width
/// (from above or below), as a projected view's spans its parent's. A
/// section shows a cut, a view at a scale of its own a part, and neither
/// is held to it.
fn free_views_disagree(drawing: &Drawing, intent: &cad_intent::Intent) -> Vec<String> {
    use cad_intent::ViewLooking;
    let Some(sheet) = crate::compose::sheet_of(drawing) else {
        return Vec::new();
    };
    let views = crate::compose::views_on(drawing, &sheet.group);
    let Some(principal) = views
        .iter()
        .find(|v| v.role == cad_geometry::composition::Role::Principal)
    else {
        return Vec::new();
    };
    let Some(front) = outline(drawing, &sheet.group, principal) else {
        return Vec::new();
    };
    let tolerance = 1e-6 * (area(&sheet.frame.border).sqrt() + 1.0);
    let mut findings = Vec::new();
    for view in &views {
        if view.role != cad_geometry::composition::Role::Free
            || view.section.is_some()
            || view.ratio.is_some()
            || !view.parts.is_empty()
        {
            continue;
        }
        let looking = intent.operations.iter().find_map(|op| match op {
            cad_intent::Operation::View { id, looking, .. } if *id == view.id => *looking,
            _ => None,
        });
        let (axis, from) = match looking {
            Some(ViewLooking::FromBehind) => ("height", "behind"),
            Some(ViewLooking::FromLeft) => ("height", "the left"),
            Some(ViewLooking::FromRight) => ("height", "the right"),
            Some(ViewLooking::FromAbove) => ("width", "above"),
            Some(ViewLooking::FromBelow) => ("width", "below"),
            _ => continue,
        };
        let Some(here) = outline(drawing, &sheet.group, view) else {
            continue;
        };
        let span = |b: &Aabb| match axis {
            "height" => b.max().y - b.min().y,
            _ => b.max().x - b.min().x,
        };
        let (a, b) = (span(&here), span(&front));
        if (a - b).abs() > 0.005 * a.max(b) + tolerance {
            findings.push(format!(
                "Views {} and {} disagree on the object's {axis}: {} in {} and {} in {}. A view looking from {from} shows the whole object, as {} as the principal view: draw both from the same positions.",
                view.id,
                principal.id,
                number(a),
                view.id,
                number(b),
                principal.id,
                if axis == "height" { "tall" } else { "wide" },
            ));
        }
    }
    findings
}

/// What is wrong with a composed sheet's structure (ADR-0041 §7, #357):
/// a view's objects outside its box, views overlapping, a projected view
/// out of line with its parent, a section without its marker, a balloon
/// for a part no bill has. A view moved by hand is where its title went.
fn structure(drawing: &Drawing) -> Vec<String> {
    use crate::compose::{parts_on, section_group, sheet_of, view_group, views_on};
    use cad_geometry::composition::{Looking, Role};
    let Some(sheet) = sheet_of(drawing) else {
        return Vec::new();
    };
    let tables = drawing.tables();
    let views = views_on(drawing, &sheet.group);
    let group = |name: &str| {
        drawing
            .groups()
            .iter()
            .find(|(_, g)| g.name == name)
            .map(|(_, g)| g.members.clone())
    };
    let tolerance = 1e-6 * (area(&sheet.frame.border).sqrt() + 1.0);
    // Each view where it is now: moved as far as its title was.
    let moved: Vec<(String, cad_core::Vec2, Aabb)> = views
        .iter()
        .map(|view| {
            let members = group(&view_group(&sheet.group, &view.id)).unwrap_or_default();
            let title = members.iter().find_map(|id| match drawing.entity(*id) {
                Some(Entity::Text(t)) if t.content == view.title => Some(t.insertion),
                _ => None,
            });
            let by = match (title, view.title_at) {
                (Some(now), Some(then)) => now - then,
                _ => cad_core::Vec2::new(0.0, 0.0),
            };
            let at = view.origin + by;
            let b = Aabb::from_points(
                at + (view.extent.min() - Point2::ORIGIN),
                at + (view.extent.max() - Point2::ORIGIN),
            );
            (view.id.clone(), by, b)
        })
        .collect();
    let mut findings = Vec::new();
    for (view, (_, _, b)) in views.iter().zip(&moved) {
        let members = group(&view_group(&sheet.group, &view.id)).unwrap_or_default();
        let outside = members.iter().any(|id| {
            drawing.entity(*id).is_some_and(|e| {
                let e = e.bounds(tables);
                e.min().x < b.min().x - tolerance
                    || e.min().y < b.min().y - tolerance
                    || e.max().x > b.max().x + tolerance
                    || e.max().y > b.max().y + tolerance
            })
        });
        if outside {
            findings.push(format!(
                "View {} has objects outside its frame: keep a view's drawing inside it, or draw the view again.",
                view.id
            ));
        }
    }
    for (i, (a, _, box_a)) in moved.iter().enumerate() {
        for (b, _, box_b) in &moved[i + 1..] {
            if common(box_a, box_b) > 0.0 {
                findings.push(format!("Views {a} and {b} overlap: place them apart."));
            }
        }
    }
    for (view, (_, by, _)) in views.iter().zip(&moved) {
        let Role::Projected { of, looking } = &view.role else {
            continue;
        };
        let Some(parent) = views.iter().position(|v| &v.id == of) else {
            continue;
        };
        let here = view.origin + *by;
        let there = views[parent].origin + moved[parent].1;
        let off = match looking {
            Looking::Above | Looking::Below => (here.x - there.x).abs(),
            _ => (here.y - there.y).abs(),
        };
        if off > tolerance {
            findings.push(format!(
                "View {} is out of line with view {of}, which it is projected from: move it back in line.",
                view.id
            ));
        }
    }
    // A projected view shows the object's height (from a side or behind)
    // or its width (from above or below) as its parent does: its outline —
    // not its text, dimensions, centre or hidden lines, balloons, or
    // markers — spans the same (#358).
    let outline = |view: &crate::compose::ViewRecord| outline(drawing, &sheet.group, view);
    for view in &views {
        let Role::Projected { of, looking } = &view.role else {
            continue;
        };
        let Some(parent) = views.iter().find(|v| &v.id == of) else {
            continue;
        };
        let (Some(here), Some(there)) = (outline(view), outline(parent)) else {
            continue;
        };
        let (axis, a, b) = match looking {
            Looking::Above | Looking::Below => (
                "width",
                here.max().x - here.min().x,
                there.max().x - there.min().x,
            ),
            _ => (
                "height",
                here.max().y - here.min().y,
                there.max().y - there.min().y,
            ),
        };
        if (a - b).abs() > 0.005 * a.max(b) + tolerance {
            findings.push(format!(
                "Views {} and {of} disagree on the object's {axis}: {} in {} and {} in {of}. A projected view shows the whole object, as tall and as wide as the view it is projected from: draw both from the same positions.",
                view.id,
                number(a),
                view.id,
                number(b)
            ));
        }
    }
    for view in &views {
        if let Some((letter, _)) = &view.section {
            let marked = group(&section_group(&sheet.group, *letter))
                .is_some_and(|members| members.iter().any(|id| drawing.entity(*id).is_some()));
            if !marked {
                findings.push(format!(
                    "Section {letter}-{letter} has no cutting line marked: draw the section again."
                ));
            }
        }
    }
    let parts: Vec<u32> = parts_on(drawing, &sheet.group)
        .iter()
        .map(|p| p.number)
        .collect();
    for (part, _) in crate::bom::balloons_on(drawing, &sheet.group) {
        if !parts.contains(&part) {
            findings.push(format!(
                "A balloon names part {part}, which no bill of materials on the sheet has."
            ));
        }
    }
    findings
}

/// How far, on paper, a dimension's end may be from what its view draws
/// and still measure it, millimetres: half a millimetre, a pen's line.
const ON_THE_DRAWING: f64 = 0.5;

/// Dimensions that measure from nothing (AI service #15): the MK-III
/// armour's overall height dimensioned from 0 to 1950 while its boots
/// stood at 35, the figure 1915 tall and the dimension saying otherwise.
/// A linear or aligned dimension reads the distance between its ends along
/// its direction, so an end measures to whatever is at its level there: an
/// end on nothing of its view, and at the level of no corner, edge, centre,
/// or extreme of a curve the view draws, reads a size the drawing does not
/// have. One measured from between a figure's feet, at the level of their
/// soles, reads true.
fn dimensions_on_nothing(drawing: &Drawing) -> Vec<String> {
    use crate::compose::{sheet_of, view_group, views_on};
    use cad_geometry::Primitive;
    let Some(sheet) = sheet_of(drawing) else {
        return Vec::new();
    };
    let tables = drawing.tables();
    let unit = sheet.frame.units_per_mm;
    let tolerance = ON_THE_DRAWING * unit;
    let mut findings = Vec::new();
    for view in views_on(drawing, &sheet.group) {
        let name = view_group(&sheet.group, &view.id);
        let Some((_, group)) = drawing.groups().iter().find(|(_, g)| g.name == name) else {
            continue;
        };
        let entities: Vec<&Entity> = group
            .members
            .iter()
            .filter_map(|id| drawing.entity(*id))
            .collect();
        let drawn: Vec<&Entity> = entities
            .iter()
            .copied()
            .filter(|e| {
                !matches!(
                    e,
                    Entity::Text(_)
                        | Entity::MText(_)
                        | Entity::Dimension(_)
                        | Entity::Hatch(_)
                        | Entity::Leader(_)
                )
            })
            .collect();
        if drawn.is_empty() {
            continue;
        }
        // What a dimension can measure to: each piece's ends, each curve's
        // centre, and its extremes along `along`.
        let primitives: Vec<Primitive> = drawn.iter().flat_map(|e| e.primitives(tables)).collect();
        let features = |along: Vec2| -> Vec<f64> {
            let level = |q: Point2| (q - Point2::ORIGIN).dot(along);
            primitives
                .iter()
                .flat_map(|p| match p {
                    Primitive::Segment(s) => vec![level(s.start), level(s.end)],
                    Primitive::Circle(c) => {
                        let at = level(c.center);
                        vec![at, at - c.radius, at + c.radius]
                    }
                    Primitive::Arc(a) => {
                        let at = level(a.center);
                        vec![at, at - a.radius, at + a.radius]
                    }
                })
                .collect()
        };
        // Real lengths, as the view's own numbers give them: a view at a
        // scale of its own is drawn `k` times them (#352).
        let k = view.ratio.map_or(1.0, |r| sheet.frame.magnification(r));
        for entity in &entities {
            let Entity::Dimension(dimension) = entity else {
                continue;
            };
            let (a, b, along) = match dimension.measure {
                cad_document::Measure::Linear { a, b, rotation } => {
                    (a, b, Vec2::from_polar(1.0, rotation))
                }
                cad_document::Measure::Aligned { a, b } => match cad_geometry::normalized(b - a) {
                    Some(along) => (a, b, along),
                    None => continue,
                },
                _ => continue,
            };
            let levels = features(along);
            let off = |end: Point2| {
                let on = drawn
                    .iter()
                    .map(|e| e.distance_to(end, tables))
                    .fold(f64::INFINITY, f64::min);
                if on <= tolerance {
                    return 0.0;
                }
                let at = (end - Point2::ORIGIN).dot(along);
                levels
                    .iter()
                    .map(|level| (level - at).abs())
                    .fold(f64::INFINITY, f64::min)
            };
            let off = off(a).max(off(b));
            if off > tolerance {
                findings.push(format!(
                    "In view {}, the dimension reading {} has an end {} from the level of anything the view draws: a dimension measures between points of the drawing, and this one reads a size the drawing does not have. Draw the part to the size the request gives, reaching the points dimensioned, or dimension what is drawn.",
                    view.id,
                    number(dimension.value() / k),
                    number(off / k)
                ));
            }
        }
    }
    findings
}

/// A document's review from its text, as the model wrote it: the drawn
/// sheet's findings ([`review_document`]) and its datums declared for views
/// that do not draw them (ADR-0041 §7). `None` when it is no document, or
/// does not run on an empty drawing.
pub fn review_text(text: &str, unit: Option<&str>) -> Option<Vec<String>> {
    review_text_stated(text, unit, &crate::stated::Stated::default())
}

/// [`review_text`], held to what the request stated of its sheet (#358).
pub fn review_text_stated(
    text: &str,
    unit: Option<&str>,
    stated: &crate::stated::Stated,
) -> Option<Vec<String>> {
    let intent = cad_intent::parse(text).ok()?;
    let mut findings = review_stated(&intent, unit, stated)?;
    findings.extend(cad_intent::unused_datums(text));
    Some(findings)
}

/// A length as a finding says it: to the hundredth, no trailing zeros.
fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The words of a text, for a finding.
fn words(entity: &Entity) -> Option<&str> {
    match entity {
        Entity::Text(t) => Some(t.content.as_str()),
        Entity::MText(m) => Some(m.content.as_str()),
        _ => None,
    }
}

fn area(b: &Aabb) -> f64 {
    (b.max().x - b.min().x) * (b.max().y - b.min().y)
}

fn common(a: &Aabb, b: &Aabb) -> f64 {
    let w = a.max().x.min(b.max().x) - a.min().x.max(b.min().x);
    let h = a.max().y.min(b.max().y) - a.min().y.max(b.min().y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

fn inside(outer: &Aabb, inner: &Aabb) -> bool {
    let tolerance = 1e-6 * (area(outer).sqrt() + 1.0);
    inner.min().x >= outer.min().x - tolerance
        && inner.min().y >= outer.min().y - tolerance
        && inner.max().x <= outer.max().x + tolerance
        && inner.max().y <= outer.max().y + tolerance
}

fn overlapping_texts(texts: &[(String, Aabb)]) -> Vec<String> {
    let mut pairs = Vec::new();
    for (i, (a, box_a)) in texts.iter().enumerate() {
        for (b, box_b) in &texts[i + 1..] {
            let smaller = area(box_a).min(area(box_b));
            if smaller > 0.0 && common(box_a, box_b) > OVERLAP * smaller {
                pairs.push(format!("\"{a}\" and \"{b}\""));
            }
        }
    }
    if pairs.is_empty() {
        return Vec::new();
    }
    let more = pairs.len().saturating_sub(SPELLED_OUT);
    pairs.truncate(SPELLED_OUT);
    let mut finding = format!("Texts run into each other: {}", pairs.join("; "));
    if more > 0 {
        finding.push_str(&format!("; and {more} more pairs"));
    }
    finding.push_str(". Move them apart, or set them smaller.");
    vec![finding]
}

/// Text too small to read on paper (#358): under 1.8 mm once the sheet's
/// scale is taken out of its height. Said with the height on paper and
/// the height that would read.
fn too_small(sheet: &Sheet, boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<String> {
    let per_mm = sheet.units_per_mm;
    let small: Vec<(String, f64)> = boxed
        .iter()
        .filter(|(id, _, _)| !sheet.members.contains(id))
        .filter_map(|(_, entity, _)| {
            let (words, height) = match entity {
                Entity::Text(t) => (t.content.as_str(), t.height),
                Entity::MText(m) => (m.content.as_str(), m.height),
                _ => return None,
            };
            let on_paper = height / per_mm;
            (on_paper < SMALLEST_TEXT).then(|| (words.to_owned(), on_paper))
        })
        .collect();
    if small.is_empty() {
        return Vec::new();
    }
    let named: Vec<String> = small
        .iter()
        .take(SPELLED_OUT)
        .map(|(words, mm)| format!("\"{words}\" {mm:.1} mm"))
        .collect();
    let more = small.len().saturating_sub(SPELLED_OUT);
    let and_more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    vec![format!(
        "Texts too small to read on paper: {}{and_more}. Give each at least 2.5 mm on paper — a `height` of {} at this sheet's scale.",
        named.join(", "),
        number(2.5 * per_mm)
    )]
}

/// Text under this height on paper, in millimetres, cannot be read.
const SMALLEST_TEXT: f64 = 1.8;

/// The objects of a sheet's views left on layer 0 when the drawing has
/// layers of its own for them (#358): stirrups drawn before their layer
/// was made current, beside the one that was. Said by kind, so the model
/// can tell which.
fn on_layer_zero(drawing: &Drawing) -> Vec<String> {
    use crate::compose::{VIEW_GROUP, sheet_of};
    let Some(sheet) = sheet_of(drawing) else {
        return Vec::new();
    };
    let zero = drawing.layers().find(cad_document::Layer::ZERO);
    // Layers of the drawing's own: not 0, and not those the sheet's
    // machinery is drawn on.
    let machinery = [
        crate::titleblock::LAYER,
        crate::compose::TITLE_LAYER,
        crate::compose::SECTION_LAYER,
        crate::bom::TABLE_LAYER,
        crate::bom::BALLOON_LAYER,
        crate::commands::NOTES_LAYER,
        crate::commands::VIEWPORTS_LAYER,
    ];
    let own_layers = drawing.layers().iter().any(|(_, layer)| {
        layer.name != cad_document::Layer::ZERO && !machinery.contains(&layer.name.as_str())
    });
    if zero.is_none() || !own_layers {
        return Vec::new();
    }
    let mut kinds: Vec<(&'static str, usize)> = Vec::new();
    for (_, group) in drawing.groups().iter() {
        let of_sheet = serde_json::from_str::<serde_json::Value>(&group.description)
            .is_ok_and(|v| v["sheet"].as_str() == Some(sheet.group.as_str()));
        if !group.name.starts_with(VIEW_GROUP) || !of_sheet {
            continue;
        }
        for id in &group.members {
            let (Some(entity), Some(record)) = (drawing.entity(*id), drawing.record(*id)) else {
                continue;
            };
            if Some(record.properties.layer) != zero {
                continue;
            }
            let kind = entity.kind_name();
            match kinds.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => kinds.push((kind, 1)),
            }
        }
    }
    let total: usize = kinds.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return Vec::new();
    }
    let listed: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {k}")).collect();
    vec![format!(
        "{total} objects of the views are on layer 0 ({}), beside layers made for them: make each kind's layer current with `layer` before drawing it, or move them onto it with `set_properties`.",
        listed.join(", ")
    )]
}

/// A finding of the sheet `number`, which it names where the drawing has
/// several: they are numbered in the order of their title blocks.
fn said_of(number: &str, sheets: usize, finding: String) -> String {
    if sheets > 1 {
        format!("On sheet {number}: {finding}")
    } else {
        finding
    }
}

/// A sheet a title block drew: its number, as in `TITLE-2`, the largest closed
/// outline of the group, its members, which are the sheet itself, and how
/// many drawing units a millimetre of its paper is.
struct Sheet {
    number: String,
    edge: Aabb,
    members: Vec<EntityId>,
    units_per_mm: f64,
}

/// Every sheet of the drawing: it may hold several beside each other, each
/// at a scale of its own.
fn sheets(drawing: &Drawing, boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<Sheet> {
    drawing
        .groups()
        .iter()
        .filter_map(|(_, group)| {
            let number = group.name.strip_prefix(GROUP)?;
            let frame = crate::titleblock::SheetFrame::read(&group.description)?;
            let edge = boxed
                .iter()
                .filter(|(id, entity, _)| {
                    group.members.contains(id)
                        && matches!(entity, Entity::Polyline(p) if p.closes())
                })
                .map(|(_, _, b)| *b)
                .max_by(|a, b| area(a).total_cmp(&area(b)))?;
            Some(Sheet {
                number: number.to_owned(),
                edge,
                members: group.members.clone(),
                units_per_mm: frame.units_per_mm,
            })
        })
        .collect()
}

/// Each sheet with what is on it: an object goes to the sheet its middle
/// is on, or, off them all, to the nearest.
fn by_sheet<'s, 'e>(sheets: &'s [Sheet], boxed: &[Boxed<'e>]) -> Vec<(&'s Sheet, Vec<Boxed<'e>>)> {
    let mut on: Vec<(&Sheet, Vec<_>)> = sheets.iter().map(|s| (s, Vec::new())).collect();
    for object in boxed {
        let middle = object.2.center();
        let away = |sheet: &Sheet| {
            let (lo, hi) = (sheet.edge.min(), sheet.edge.max());
            let nearest = Point2::new(middle.x.clamp(lo.x, hi.x), middle.y.clamp(lo.y, hi.y));
            nearest.distance_to(middle)
        };
        if let Some((_, held)) = on
            .iter_mut()
            .min_by(|(a, _), (b, _)| away(a).total_cmp(&away(b)))
        {
            held.push(*object);
        }
    }
    on
}

/// What is on no sheet of the drawing.
fn off_the_sheets(sheets: &[Sheet], boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<String> {
    let outside: Vec<String> = boxed
        .iter()
        .filter(|(id, _, b)| {
            !sheets
                .iter()
                .any(|sheet| sheet.members.contains(id) || inside(&sheet.edge, b))
        })
        .map(|(_, entity, _)| match words(entity) {
            Some(words) => format!("the text \"{words}\""),
            None => format!("a {}", entity.kind_name()),
        })
        .collect();
    if outside.is_empty() {
        return Vec::new();
    }
    let count = outside.len();
    let named: Vec<String> = outside.into_iter().take(SPELLED_OUT).collect();
    vec![format!(
        "{count} object{} lie{} outside {} ({}): place every view and note inside the border, or choose a larger sheet.",
        if count == 1 { "" } else { "s" },
        if count == 1 { "s" } else { "" },
        if sheets.len() == 1 {
            "the sheet"
        } else {
            "every sheet"
        },
        named.join(", ")
    )]
}

fn sliver(sheet: &Sheet, boxed: &[(EntityId, &Entity, Aabb)]) -> Vec<String> {
    let drawn = boxed
        .iter()
        // What is on the sheet: what lies off it is a finding of its own.
        .filter(|(id, _, b)| !sheet.members.contains(id) && inside(&sheet.edge, b))
        .map(|(_, _, b)| *b)
        .reduce(|a, b| a.union(&b));
    let Some(drawn) = drawn else {
        return Vec::new();
    };
    let share = area(&drawn) / area(&sheet.edge);
    if share >= FILLED {
        return Vec::new();
    }
    vec![format!(
        "The drawing fills only {:.0}% of the sheet. A title block at a scale enlarges the sheet: draw the views at true size inside it, never shrunk by the scale as well; or choose a smaller sheet or scale.",
        share * 100.0
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    fn reviewed(lines: &[&str]) -> Vec<String> {
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "mm"]);
        h.enter_all(lines);
        review(h.session.drawing())
    }

    /// A sheet that cannot be composed is a finding, for the model to lay
    /// out again; a refusal of another kind is not.
    /// The maintainer's house (#358): a 7 × 15 m ground floor at 1:50 and
    /// a 10 × 30 m site inset at 1:200 on A2 portrait take 140 × 300 mm and
    /// 50 × 150 mm of a 420 × 594 mm sheet, and compose with nothing to
    /// say. An inset made large by its labels is told so, measured — its
    /// drawing's size and its tallest text on paper — and never sent to a
    /// smaller scale or a larger sheet, which would not make room.
    #[test]
    fn a_site_inset_at_its_own_scale_fits_and_one_too_large_says_what_makes_it() {
        let house = |label_height: u32| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A2", "portrait": true, "scale": 50, "title": "HOUSE", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 50}},
                   {{"op": "view", "id": "plan", "placed": "principal", "title": "GROUND FLOOR PLAN", "operations": [
                       {{"op": "rectangle", "corner": [1500, 5000], "opposite": [8500, 20000]}},
                       {{"op": "rectangle", "corner": [1700, 5200], "opposite": [8300, 19800]}},
                       {{"op": "dim_linear", "from": [1500, 5000], "to": [8500, 5000], "at": [5000, 3800]}},
                       {{"op": "dim_linear", "from": [1500, 5000], "to": [1500, 20000], "at": [300, 12500]}},
                       {{"op": "text", "at": [3000, 7000], "height": 125, "text": "LIVING"}}]}},
                   {{"op": "view", "id": "site", "placed": "free", "looking": "from_above", "scale": "1:200", "title": "SITE PLAN", "operations": [
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [10000, 30000]}},
                       {{"op": "rectangle", "corner": [1500, 5000], "opposite": [8500, 20000]}},
                       {{"op": "segments", "segments": [[[1500, 0], [1500, 30000]], [[8500, 0], [8500, 30000]], [[0, 5000], [10000, 5000]], [[0, 20000], [10000, 20000]]]}},
                       {{"op": "text", "at": [2500, 24000], "height": {label_height}, "text": "GARDEN / PATIO"}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [10000, 0], "at": [5000, -1500]}},
                       {{"op": "dim_linear", "from": [10000, 0], "to": [10000, 30000], "at": [11500, 15000]}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        assert_eq!(review_document(&house(125), Some("mm")), Some(vec![]));
        // A label 60 mm high on paper, as if the inset's scale sized it.
        let findings = review_document(&house(3000), Some("mm")).unwrap();
        assert!(
            findings[0].contains("View site, at its own scale 1:200, needs")
                && findings[0].contains("yet its drawing at that scale is only 50 × 150 mm")
                && findings[0].contains("\"GARDEN / PATIO\", is 60 mm high on paper")
                && findings[0].contains("Keep the scale")
                && !findings[0].contains("or smaller fits")
                && !findings[0].contains("composes on"),
            "{findings:?}"
        );
    }

    /// Beam V01's bottom-bar callout lay on the bars it names (#358): found;
    /// the same callout below the beam, with a leader to the bars on its own
    /// layer, and a label inside a closed outline it does not touch, not.
    #[test]
    fn a_label_laid_over_the_drawing_is_found() {
        let beam = |label_y: i32, leader: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A3", "scale": 20, "title": "V01", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 20}},
                   {{"op": "view", "id": "elevation", "placed": "principal", "operations": [
                       {{"op": "layer", "name": "CONCRETE", "current": true}},
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [6300, 600]}},
                       {{"op": "layer", "name": "REBAR", "current": true}},
                       {{"op": "line", "points": [[70, 60], [6230, 60]]}},
                       {{"op": "layer", "name": "ANNO", "current": true}},
                       {{"op": "text", "at": [2500, {label_y}], "height": 50, "text": "3Ø20 BOTTOM"}}{leader},
                       {{"op": "text", "at": [4500, 300], "height": 50, "text": "V01 300 × 600"}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [6300, 0], "at": [3150, -400]}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let said = |findings: &[String]| {
            findings
                .iter()
                .find(|f| f.contains("over the drawing's lines"))
                .cloned()
        };
        let on = review_document(&beam(45, ""), Some("mm")).unwrap();
        assert_eq!(
            said(&on).as_deref(),
            Some(
                "1 label lies over the drawing's lines — \"3Ø20 BOTTOM\" on REBAR: hard to read, and read as part of what is drawn. Move each clear of what it names, beside it, with a `leader` to it where it is not plain what it labels."
            ),
            "{on:?}"
        );
        let clear = review_document(
            &beam(
                -200,
                r#", {"op": "line", "points": [[2600, -150], [2600, 60]]}"#,
            ),
            Some("mm"),
        )
        .unwrap();
        assert_eq!(said(&clear), None, "{clear:?}");
    }

    /// Culvert H01's inlet face was hatched whole, its opening drawn after
    /// and hatched over, and its walls hatched again on top (#358): both
    /// found. Drawn as material — both outlines, one hatch between — not.
    #[test]
    fn hatching_over_an_opening_and_hatching_twice_are_found() {
        let face = |operations: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A3", "scale": 25, "title": "H01", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 25}},
                   {{"op": "view", "id": "inlet", "placed": "principal", "operations": [
                       {{"op": "layer", "name": "CONCRETE", "current": true}},
                       {operations},
                       {{"op": "dim_linear", "from": [0, 0], "to": [2500, 0], "at": [1250, -400]}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let said = |findings: &[String]| {
            (
                findings
                    .iter()
                    .any(|f| f.contains("fill ground another hatch fills too")),
                findings
                    .iter()
                    .any(|f| f.contains("openings hatched as if solid")),
            )
        };
        let wrong = review_document(
            &face(
                r#"{"op": "rectangle", "corner": [0, 0], "opposite": [2500, 2050]},
                   {"op": "hatch", "pattern": "ANSI31", "scale": 25, "inside": [1250, 1000]},
                   {"op": "rectangle", "corner": [250, 250], "opposite": [2250, 1750]},
                   {"op": "hatch", "pattern": "ANSI31", "scale": 25, "inside": [125, 1000]}"#,
            ),
            Some("mm"),
        )
        .unwrap();
        assert_eq!(said(&wrong), (true, true), "{wrong:?}");
        let right = review_document(
            &face(
                r#"{"op": "rectangle", "corner": [0, 0], "opposite": [2500, 2050]},
                   {"op": "rectangle", "corner": [250, 250], "opposite": [2250, 1750]},
                   {"op": "hatch", "pattern": "ANSI31", "scale": 25, "inside": [125, 1000]}"#,
            ),
            Some("mm"),
        )
        .unwrap();
        assert_eq!(said(&right), (false, false), "{right:?}");
    }

    /// Spillway H02's section B-B said 1:50 in its own text and was drawn
    /// at the sheet's 1:100, its title written twice (#358): both found;
    /// the section at its own 1:50, titled by the program alone, neither.
    /// (The program letters a sheet's sections from A: this one is A-A.)
    #[test]
    fn a_scale_said_must_be_the_scale_drawn_and_a_title_said_once() {
        let sheet = |bb: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A1", "scale": 100, "title": "H02", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 100}},
                   {{"op": "view", "id": "plan", "placed": "principal", "title": "TOP PLAN", "operations": [
                       {{"op": "rectangle", "corner": [0, -600], "opposite": [44000, 10600]}},
                       {{"op": "dim_linear", "from": [0, -600], "to": [44000, -600], "at": [22000, -2000]}}]}},
                   {{"op": "view", "id": "bb", "placed": "section", "title": "SECTION B-B", "cut": {{"of": "plan", "from": [28500, -1000], "to": [28500, 11000], "toward": [40000, 5000]}}{bb}}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let said = |findings: &[String]| {
            (
                findings
                    .iter()
                    .any(|f| f.starts_with("View bb says 1:50 and is drawn at 1:100")),
                findings
                    .iter()
                    .any(|f| f.starts_with("View bb's title is written twice")),
            )
        };
        let wrong = review_document(
            &sheet(r#", "operations": [
                {"op": "rectangle", "corner": [-600, 0], "opposite": [10600, 1000]},
                {"op": "text", "at": [0, -1500], "height": 250, "text": "TRANSVERSE SECTION A-A — SCALE 1:50"}]"#),
            Some("mm"),
        )
        .unwrap();
        assert_eq!(said(&wrong), (true, true), "{wrong:?}");
        let right = review_document(
            &sheet(
                r#", "scale": "1:50", "operations": [
                {"op": "rectangle", "corner": [-600, 0], "opposite": [10600, 1000]}]"#,
            ),
            Some("mm"),
        )
        .unwrap();
        assert_eq!(said(&right), (false, false), "{right:?}");
        // On a sheet at a scale that is not a common one, too (#606).
        let mut at_96 = sheet(
            r#", "operations": [
                {"op": "rectangle", "corner": [-600, 0], "opposite": [10600, 1000]},
                {"op": "text", "at": [0, -1500], "height": 250, "text": "SCALE 1:50"}]"#,
        );
        if let cad_intent::Operation::TitleBlock { scale, .. } = &mut at_96.operations[0] {
            *scale = Some(96.0);
        }
        let wrong = review_document(&at_96, Some("mm")).unwrap();
        assert!(
            wrong
                .iter()
                .any(|f| f.starts_with("View bb says 1:50 and is drawn at 1:96")),
            "{wrong:?}"
        );
    }

    /// The U01 plan, 400 × 300 m at 1:1000, was sheeted on A0 and left most
    /// of it empty (#358): told the smallest paper it composes on; on that
    /// paper, or on A0 when the request named A0, told nothing.
    #[test]
    fn a_sheet_larger_than_its_views_need_is_told_the_one_that_holds_them() {
        let plan = |paper: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "{paper}", "scale": 1000, "title": "U01", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 1000}},
                   {{"op": "view", "id": "plan", "placed": "principal", "operations": [
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [400000, 300000]}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [400000, 0], "at": [200000, -20000]}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let told = |findings: &[String]| {
            findings
                .iter()
                .find(|f| f.starts_with("The views take under a third"))
                .cloned()
        };
        let on_a0 = review_document(&plan("A0"), Some("mm")).unwrap();
        assert_eq!(
            told(&on_a0).as_deref(),
            Some(
                "The views take under a third of the A0 sheet, and they compose on A2 at the same scale: use A2, so the drawing fills its sheet."
            ),
            "{on_a0:?}"
        );
        assert_eq!(
            told(&review_document(&plan("A2"), Some("mm")).unwrap()),
            None
        );
        let stated = crate::stated::stated("the plan on an A0 sheet");
        assert_eq!(
            told(&review_stated(&plan("A0"), Some("mm"), &stated).unwrap()),
            None
        );
    }

    /// The U01 sheet's roads were filled black under their crosswalks and
    /// its parcels cross-hatched 3.2 mm apart under their labels (#358):
    /// both found; a light fill and a hatch scaled up are not.
    #[test]
    fn fills_that_hide_what_is_on_them_are_found() {
        let sheet = |road_colour: &str, parcel_scale: u32| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A2", "scale": 1000, "title": "U01", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 1000}},
                   {{"op": "view", "id": "plan", "placed": "principal", "operations": [
                       {{"op": "layer", "name": "ROAD", "current": true{road_colour}}},
                       {{"op": "rectangle", "corner": [0, 140000], "opposite": [400000, 160000]}},
                       {{"op": "hatch", "pattern": "SOLID", "inside": [100000, 150000]}},
                       {{"op": "layer", "name": "CROSSWALK", "current": true}},
                       {{"op": "segments", "segments": [[[180000, 142000], [180000, 158000]], [[182000, 142000], [182000, 158000]]]}},
                       {{"op": "layer", "name": "PARCEL", "current": true}},
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [38000, 140000]}},
                       {{"op": "hatch", "pattern": "ANSI37", "scale": {parcel_scale}, "inside": [19000, 30000]}},
                       {{"op": "text", "at": [10000, 70000], "height": 5000, "text": "P01"}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [400000, 0], "at": [200000, -20000]}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let findings = review_document(&sheet("", 1000), Some("mm")).unwrap();
        assert!(
            findings.iter().any(|f| f.starts_with(
                "The solid fill on ROAD prints in the colour of what is drawn on it — CROSSWALK"
            )),
            "{findings:?}"
        );
        assert!(
            findings.iter().any(|f| f.starts_with(
                "1 label lies on ANSI37 hatching on PARCEL, its lines 3.17 mm apart on paper"
            ) && f.contains("`scale` at least 1260")),
            "{findings:?}"
        );
        let light = review_document(&sheet(r#", "color": 9"#, 2000), Some("mm")).unwrap();
        assert!(
            !light
                .iter()
                .any(|f| f.contains("solid fill") || f.contains("hatching on")),
            "{light:?}"
        );
    }

    /// A sheet the request fixed is never advised onto another (#358): the
    /// house's sections were asked for on A2 and answered on A1, the review
    /// having said "use A1". Stated, the advice is to make room on A2 or to
    /// say what does not fit; and the departure itself is a finding.
    #[test]
    fn a_sheet_and_scale_the_request_fixed_are_not_advised_away() {
        let crowded = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
               {{"op": "title_block", "paper": "A4", "scale": 1, "title": "X", "at": [0, 0]}},
               {{"op": "view", "id": "front", "placed": "principal", "operations": [
                   {{"op": "rectangle", "corner": [0, 0], "opposite": [600, 400]}}]}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        let unstated = review_document(&crowded, Some("mm")).unwrap();
        assert!(
            unstated[0].contains("it composes on A1: use A1"),
            "{unstated:?}"
        );
        let stated = crate::stated::stated("an A4 sheet at 1:1");
        let findings = review_stated(&crowded, Some("mm"), &stated).unwrap();
        assert!(
            findings[0].contains("The request fixes this sheet and its scales: make room on it")
                && !findings[0].contains("A1")
                && !findings[0].contains("smaller scale"),
            "{findings:?}"
        );
        // Answered on A3 instead, it is told to keep A4.
        let moved = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
               {{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]}},
               {{"op": "view", "id": "front", "placed": "principal", "operations": [
                   {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 60]}}]}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        let findings = review_stated(&moved, Some("mm"), &stated).unwrap();
        assert!(
            findings
                .iter()
                .any(|f| f
                    .starts_with("The request asks for an A4 sheet, and the title block is A3.")),
            "{findings:?}"
        );
    }

    /// The nightly's MK-III armour (AI service #15): its overall height
    /// dimensioned from 0 to 1950, its boots standing at 35 — a figure
    /// 1915 tall said to be 1950. A dimension with an end nothing of its
    /// view is at is a finding, saying the view and what it reads, in the
    /// view's own numbers, also in a view at a scale of its own; one from
    /// an edge, a corner, or a hole's centre, or along a centreline, is not.
    #[test]
    fn a_dimension_with_an_end_on_nothing_is_a_finding() {
        let sheet = |bottom: u32, detail: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A1", "scale": 5, "title": "MK-III", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 5}},
                   {{"op": "layer", "name": "OUTLINES", "current": true}},
                   {{"op": "view", "id": "FRONT", "placed": "principal", "operations": [
                       {{"op": "polyline", "closed": true, "points": [[-150, {bottom}], [150, {bottom}], [150, 1950], [-150, 1950]]}},
                       {{"op": "circle", "center": [0, 1360], "radius": 65}},
                       {{"op": "line", "points": [[0, 1200], [0, 1520]]}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [0, 1950], "at": [400, 975], "orientation": "vertical"}},
                       {{"op": "dim_linear", "from": [-150, 1950], "to": [150, 1950], "at": [0, 2050], "orientation": "horizontal"}},
                       {{"op": "dim_linear", "from": [0, 1360], "to": [150, 1360], "at": [0, 1700], "orientation": "horizontal"}},
                       {{"op": "dim_linear", "from": [0, 1300], "to": [-150, 1300], "at": [0, 1100], "orientation": "horizontal"}}]}}
                   {detail}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let on_nothing = |intent: &cad_intent::Intent| -> Vec<String> {
            review_document(intent, Some("mm"))
                .unwrap()
                .into_iter()
                .filter(|f| f.contains("from the level of anything the view draws"))
                .collect()
        };
        assert!(
            on_nothing(&sheet(0, "")).is_empty(),
            "{:?}",
            on_nothing(&sheet(0, ""))
        );
        let short = on_nothing(&sheet(35, ""));
        assert_eq!(short.len(), 1, "{short:?}");
        assert!(
            short[0].starts_with(
                "In view FRONT, the dimension reading 1950 has an end 35 from the level of anything the view draws"
            ),
            "{short:?}"
        );
        // A detail at 2:1 on the 1:5 sheet, its numbers its own.
        let detail = |from: u32| {
            format!(
                r#", {{"op": "view", "id": "D", "placed": "free", "scale": "2:1", "operations": [
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [40, 20]}},
                       {{"op": "dim_linear", "from": [{from}, 0], "to": [40, 0], "at": [20, -10], "orientation": "horizontal"}}]}}"#
            )
        };
        assert!(on_nothing(&sheet(0, &detail(0))).is_empty());
        let off = on_nothing(&sheet(
            0,
            &detail(0).replace("[0, 0], \"to\"", "[-3, 0], \"to\""),
        ));
        assert!(
            off.len() == 1
                && off[0]
                    .starts_with("In view D, the dimension reading 43 has an end 3 from the level"),
            "{off:?}"
        );
    }

    /// The nightly's MK-III armour (AI service #15): its rear view, a free
    /// view looking from behind, stood on 130 while the front stood on 0.
    /// A free view that says where it looks from is held to the principal
    /// view's height or width as a projected view is; one that says
    /// nothing, or a detail at a scale of its own, is not.
    #[test]
    fn a_free_view_looking_from_behind_is_as_tall_as_the_front() {
        let sheet = |rear: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A1", "scale": 5, "title": "MK-III", "at": [0, 0]}},
                   {{"op": "dim_scale", "scale": 5}},
                   {{"op": "layer", "name": "OUTLINES", "current": true}},
                   {{"op": "view", "id": "FRONT", "placed": "principal", "operations": [
                       {{"op": "rectangle", "corner": [-150, 0], "opposite": [150, 1950]}},
                       {{"op": "dim_linear", "from": [-150, 0], "to": [-150, 1950], "at": [-300, 975], "orientation": "vertical"}}]}},
                   {{"op": "view", "id": "REAR", "placed": "free"{rear}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let disagree = |rear: &str| -> Vec<String> {
            review_document(&sheet(rear), Some("mm"))
                .unwrap()
                .into_iter()
                .filter(|f| f.contains("disagree"))
                .collect()
        };
        let short = r#", "looking": "from_behind", "operations": [
                       {"op": "rectangle", "corner": [-150, 130], "opposite": [150, 1950]}"#;
        assert_eq!(
            disagree(short),
            [
                "Views REAR and FRONT disagree on the object's height: 1820 in REAR and 1950 in FRONT. A view looking from behind shows the whole object, as tall as the principal view: draw both from the same positions."
            ]
        );
        let whole = short.replace("[-150, 130]", "[-150, 0]");
        assert!(disagree(&whole).is_empty(), "{:?}", disagree(&whole));
        let said_nothing = short.replace(r#""looking": "from_behind", "#, "");
        assert!(disagree(&said_nothing).is_empty());
        let detail = short.replace(r#""looking""#, r#""scale": "1:2", "looking""#);
        assert!(disagree(&detail).is_empty(), "{:?}", disagree(&detail));
    }

    /// The nightly's L-bracket (AI service #15), asked for on A4 at 1:1:
    /// a one-line note 120 mm wide left no room, and was kept through
    /// every ask, the model told only to make room. The finding says the
    /// width the notes compose at — here 100, 110 still too wide; where narrower notes do not make room
    /// — ten lines of them taking what the bill of materials needed — that
    /// the sheet composes without them; and nothing of notes it has none.
    #[test]
    fn a_sheet_with_no_room_is_told_what_its_notes_take() {
        let sheet = |notes: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [
                   {{"op": "title_block", "paper": "A4", "scale": 1, "title": "L-BRACKET", "projection": "third", "at": [0, 0]}},
                   {{"op": "layer", "name": "OUTLINE", "current": true}},
                   {{"op": "view", "id": "front", "placed": "principal", "operations": [
                       {{"op": "polyline", "closed": true, "points": [[0, 0], [80, 0], [80, 5], [5, 5], [5, 60], [0, 60]]}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [80, 0], "at": [40, -15], "orientation": "horizontal"}},
                       {{"op": "dim_linear", "from": [0, 0], "to": [0, 60], "at": [-15, 30], "orientation": "vertical"}}]}},
                   {{"op": "view", "id": "left", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
                       {{"op": "rectangle", "corner": [-40, 0], "opposite": [0, 60]}},
                       {{"op": "dim_linear", "from": [-40, 0], "to": [0, 0], "at": [-20, -15], "orientation": "horizontal"}}]}},
                   {{"op": "view", "id": "top", "placed": "projected", "of": "front", "looking": "from_above", "operations": [
                       {{"op": "rectangle", "corner": [0, 0], "opposite": [80, 40]}}]}}
                   {notes},
                   {{"op": "bill_of_materials", "parts": [{{"number": 1, "name": "Bracket", "quantity": 1, "material": "S235"}}]}}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let stated = crate::stated::stated("an L-bracket on an A4 sheet at 1:1");
        let found = |notes: &str| review_stated(&sheet(notes), Some("mm"), &stated).unwrap();
        let wide = found(
            r#", {"op": "notes", "lines": ["Schematic L-bracket; bend radius and other manufacturing details not specified."], "width": 120}"#,
        );
        assert!(
            wide[0].starts_with("The sheet could not be composed: View notes needs 120 × 22 mm")
                && wide[0].ends_with(
                    " With the notes no wider than 100 mm it composes: give each `notes` a `width` of 100 or less."
                ),
            "{wide:?}"
        );
        let lines: Vec<String> = (1..=10)
            .map(|i| format!("\"Note {i}: material and finish as specified.\""))
            .collect();
        let tall = found(&format!(
            r#", {{"op": "notes", "lines": [{}], "width": 80}}"#,
            lines.join(", ")
        ));
        assert!(
            tall[0].starts_with("The sheet could not be composed: View bom needs")
                && tall[0].ends_with(
                    " Without its notes the sheet composes, at any width they take: leave out notes the request does not ask for, and say in `reply` what they would have said."
                ),
            "{tall:?}"
        );
        // Composed, there is nothing to say of the notes.
        assert!(
            found(r#", {"op": "notes", "lines": ["Break all edges."], "width": 60}"#)
                .iter()
                .all(|f| !f.contains("notes")),
        );
    }

    #[test]
    fn a_sheet_with_no_room_is_a_finding_and_other_refusals_are_not() {
        let parse = |operations: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [{operations}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let crowded = parse(
            r#"{"op": "title_block", "paper": "A4", "scale": 1, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "front", "placed": "principal", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [600, 400]}]}"#,
        );
        let findings = review_document(&crowded, Some("mm")).unwrap();
        assert!(
            findings[0].starts_with("The sheet could not be composed: View front needs")
                && findings[0].ends_with(
                    "At this scale it composes on A1: use A1, or a smaller scale, narrower notes, or fewer views."
                ),
            "{findings:?}"
        );
        let parallel = parse(
            r#"{"op": "line", "points": [[0, 0], [10, 0]]},
               {"op": "line", "points": [[0, 5], [10, 5]]},
               {"op": "fillet", "radius": 1, "first": {"id": 1, "near": [5, 0]}, "second": {"id": 2, "near": [5, 5]}}"#,
        );
        assert_eq!(review_document(&parallel, Some("mm")), None);
        // A hatch in a view with no outline around it is skipped, and the
        // review still says so, for the model to draw the outline.
        let open = parse(
            r#"{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "front", "placed": "principal", "operations": [
                   {"op": "line", "points": [[0, 0], [50, 0], [50, 30]]},
                   {"op": "hatch", "pattern": "ANSI31", "inside": [25, 10]}]}"#,
        );
        let findings = review_document(&open, Some("mm")).unwrap();
        assert!(
            findings.iter().any(|f| f.starts_with(
                "HATCH was skipped, a hatch in view front: no closed outline surrounds its point"
            )),
            "{findings:?}"
        );
        // A plan too large for A0 at 1:20, as a culvert's was (#358): told
        // the first standard scale at which it composes, not only to choose
        // a smaller one.
        let culvert = parse(
            r#"{"op": "title_block", "paper": "A0", "scale": 20, "title": "H01", "at": [0, 0]},
               {"op": "dim_scale", "scale": 20},
               {"op": "view", "id": "plan", "placed": "free", "looking": "from_above", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [18000, 18400]}]}"#,
        );
        let findings = review_document(&culvert, Some("mm")).unwrap();
        assert!(
            findings[0].contains("Not even A0 has room at this scale. On A0 it composes at 1:25"),
            "{findings:?}"
        );
        // A detail too large at its own scale is told the ratio that fits,
        // and nothing of the sheet's scale, which does not size it.
        let detail = parse(
            r#"{"op": "title_block", "paper": "A3", "scale": 100, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "front", "placed": "principal", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [20000, 5000]}]},
               {"op": "view", "id": "sill", "placed": "free", "ratio": 2, "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [500, 1000]}]}"#,
        );
        let findings = review_document(&detail, Some("mm")).unwrap();
        assert!(
            findings[0].contains("at its own scale 2:1")
                && findings[0].ends_with("A `scale` of \"1:10\" or smaller fits."),
            "{findings:?}"
        );
        // A refusal of the sheet that is not about room is told as it is,
        // not with paper and scale.
        let unlisted = parse(
            r#"{"op": "title_block", "paper": "A3", "scale": 1, "title": "X", "at": [0, 0]},
               {"op": "view", "id": "front", "placed": "principal", "operations": [
                   {"op": "rectangle", "corner": [0, 0], "opposite": [50, 30]}]},
               {"op": "balloon", "part": 9, "view": "front", "at": [25, 30], "to": [60, 50]}"#,
        );
        let findings = review_document(&unlisted, Some("mm")).unwrap();
        assert!(
            findings[0].starts_with("The sheet could not be composed: ")
                && !findings[0].contains("scale")
                && !findings[0].contains(".."),
            "{findings:?}"
        );
    }

    /// What the beam and spillway sheets showed (#358): a label 0.5 mm high
    /// on paper, stirrups left on layer 0 beside the layer made for them, a
    /// callout over a dimension's figures — each a finding — and a detail
    /// whose title says its scale already, not said twice.
    #[test]
    fn small_texts_layer_zero_and_callouts_on_dimensions_are_found() {
        let document = cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [
                {{"op": "title_block", "paper": "A1", "scale": 100, "title": "B", "at": [0, 0]}},
                {{"op": "layer", "name": "OUTLINE", "lineweight": "0.5"}},
                {{"op": "view", "id": "front", "placed": "principal", "operations": [
                    {{"op": "layer", "name": "OUTLINE", "current": true}},
                    {{"op": "rectangle", "corner": [0, 0], "opposite": [20000, 6000]}},
                    {{"op": "layer", "name": "0", "current": true}},
                    {{"op": "rectangle", "corner": [1000, 1000], "opposite": [2000, 5000]}},
                    {{"op": "dim_linear", "from": [0, 0], "to": [20000, 0], "orientation": "horizontal", "at": [10000, -1500]}},
                    {{"op": "text", "at": [9000, -1450], "height": 300, "text": "BARS 3 PHI 20"}},
                    {{"op": "text", "at": [500, 3000], "height": 50, "text": "COVER 30"}}]}},
                {{"op": "view", "id": "detail", "title": "DETAIL (2:1)", "placed": "free", "ratio": 2, "operations": [
                    {{"op": "rectangle", "corner": [0, 0], "opposite": [100, 100]}}]}}]}}"#,
            cad_intent::VERSION
        ))
        .unwrap();
        let findings = review_document(&document, Some("mm")).unwrap();
        let found = |words: &str| findings.iter().any(|f| f.contains(words));
        assert!(
            found("Texts too small to read on paper: \"COVER 30\" 0.5 mm"),
            "{findings:?}"
        );
        assert!(found("a `height` of 250"), "{findings:?}");
        assert!(
            found("5 objects of the views are on layer 0 (2 polyline, 1 dimension, 2 text)"),
            "{findings:?}"
        );
        assert!(found("\"BARS 3 PHI 20\" and \"20000"), "{findings:?}");
        // The detail's title as written, its scale said once.
        let mut session = crate::Session::new();
        session.submit_text("UNITS");
        session.submit_text("mm");
        session.run_intent(&document).unwrap();
        let titles: Vec<String> = session
            .drawing()
            .entities()
            .filter_map(|(_, e)| match e {
                Entity::Text(t) if t.content.starts_with("DETAIL") => Some(t.content.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(titles, ["DETAIL (2:1)"]);
    }

    /// What the service reviews: the document on an empty drawing; one that
    /// acts on objects it was not given is not reviewed.
    #[test]
    fn a_document_is_reviewed_on_an_empty_drawing() {
        let parse = |operations: &str| {
            cad_intent::parse(&format!(
                r#"{{"version": {}, "operations": [{operations}]}}"#,
                cad_intent::VERSION
            ))
            .unwrap()
        };
        let overlapping = parse(
            r#"{"op": "text", "at": [0, 0], "text": "SIDE ELEVATION", "height": 10},
               {"op": "text", "at": [20, 2], "text": "SCHEMATIC", "height": 10}"#,
        );
        let findings = review_document(&overlapping, Some("mm")).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        let elsewhere = parse(r#"{"op": "erase", "targets": [7]}"#);
        assert_eq!(review_document(&elsewhere, Some("mm")), None);
    }

    #[test]
    fn a_plain_drawing_without_a_sheet_has_nothing_to_say() {
        assert!(reviewed(&["LINE", "0,0", "100,0", ""]).is_empty());
    }

    #[test]
    fn texts_that_run_into_each_other_are_named() {
        let findings = reviewed(&[
            "TEXT",
            "0,0",
            "10",
            "0",
            "SIDE ELEVATION",
            "TEXT",
            "20,2",
            "10",
            "0",
            "SCHEMATIC",
        ]);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("\"SIDE ELEVATION\" and \"SCHEMATIC\""),
            "{findings:?}"
        );
        assert!(
            reviewed(&[
                "TEXT", "0,0", "10", "0", "ONE", "TEXT", "0,100", "10", "0", "TWO"
            ])
            .is_empty()
        );
    }

    /// The Iron Man sheet: an A0 at 1:3, the figure shrunk by 3 as well,
    /// its sizes typed — and one note past the border.
    #[test]
    fn a_shrunk_undimensioned_drawing_on_a_scaled_sheet_is_found() {
        let mut h = Harness::new();
        h.enter_all(&[
            "UNITS",
            "mm",
            "TITLEBLOCK",
            "A0",
            "Landscape",
            "3",
            "ARMOR",
            "",
            "",
            "",
            "",
            "First",
            "0,0",
        ]);
        assert!(
            h.log().iter().any(|l| l.contains("drawn as TITLE-1")),
            "{:?}",
            h.log()
        );
        h.enter_all(&["RECTANG", "1000,500", "1200,1150"]);
        h.enter_all(&["TEXT", "-500,-500", "10", "0", "STRAY NOTE"]);
        let findings = review(h.session.drawing());
        let all = findings.join(" | ");
        assert!(all.contains("fills only"), "{all}");
        assert!(
            all.contains("outside the sheet (the text \"STRAY NOTE\")"),
            "{all}"
        );
        assert!(all.contains("no dimensions"), "{all}");

        // Drawn at true size and dimensioned, inside the border: nothing.
        let mut h = Harness::new();
        h.enter_all(&[
            "UNITS",
            "mm",
            "TITLEBLOCK",
            "A0",
            "Landscape",
            "3",
            "ARMOR",
            "",
            "",
            "",
            "",
            "First",
            "0,0",
        ]);
        h.enter_all(&["RECTANG", "300,300", "2800,2200"]);
        h.enter_all(&["DIMLINEAR", "300,300", "2800,300", "1500,200"]);
        assert_eq!(review(h.session.drawing()), Vec::<String>::new());
    }

    /// A title block asked for alone — round views the review does not see
    /// — is not faulted for being empty or undimensioned; a note on it is
    /// not a drawing either.
    #[test]
    fn a_sheet_asked_for_alone_is_not_faulted() {
        let mut h = Harness::new();
        h.enter_all(&[
            "UNITS",
            "mm",
            "TITLEBLOCK",
            "A3",
            "Landscape",
            "1",
            "BRACKET",
            "",
            "",
            "",
            "",
            "First",
            "-150,-140",
        ]);
        h.enter_all(&["TEXT", "0,0", "5", "0", "GENERAL NOTES"]);
        assert_eq!(review(h.session.drawing()), Vec::<String>::new());
    }

    /// A sheet of one document: its title block at `x`, and a dimensioned
    /// view of a part `w` × `h` with a label of a height that reads at the
    /// sheet's scale, and hatching whose lines are as far apart there as
    /// they should be.
    fn sheet_at(x: f64, paper: &str, scale: f64, id: &str, (w, h): (f64, f64)) -> String {
        let (label, off) = (3.0 * scale, 12.0 * scale);
        format!(
            r#"{{"op": "title_block", "paper": "{paper}", "scale": {scale}, "title": "SHEET {id}", "at": [{x}, 0]}},
               {{"op": "view", "id": "{id}", "placed": "principal", "title": "VIEW {id}", "operations": [
                   {{"op": "rectangle", "corner": [0, 0], "opposite": [{w}, {h}]}},
                   {{"op": "hatch", "pattern": "ANSI31", "scale": {}, "inside": [{}, {}]}},
                   {{"op": "text", "at": [{}, {}], "height": {label}, "text": "PART {id}"}},
                   {{"op": "dim_linear", "from": [0, 0], "to": [{w}, 0], "at": [{}, -{off}]}}]}}"#,
            1.5 * scale,
            w / 2.0,
            h / 2.0,
            w / 4.0,
            h / 2.0,
            w / 2.0
        )
    }

    fn document(sheets: &[String]) -> cad_intent::Intent {
        cad_intent::parse(&format!(
            r#"{{"version": {}, "operations": [{}]}}"#,
            cad_intent::VERSION,
            sheets.join(", ")
        ))
        .unwrap()
    }

    /// A document of two sheets beside each other, at scales of their own:
    /// what is on the second is not off the first, and what is read at one
    /// sheet's scale is not measured by the other's, whichever comes last.
    #[test]
    fn each_sheet_of_a_document_is_reviewed_as_itself() {
        let detail = || sheet_at(0.0, "A3", 1.0, "detail", (250.0, 160.0));
        let site = || sheet_at(1000.0, "A3", 50.0, "site", (12500.0, 8000.0));
        for sheets in [[detail(), site()], [site(), detail()]] {
            assert_eq!(
                review_document(&document(&sheets), Some("mm")),
                Some(vec![]),
                "{sheets:?}"
            );
        }
    }

    /// The same document run twice in one drawing: its second sheet is
    /// drawn to the right of the first.
    #[test]
    fn a_sheet_drawn_beside_another_is_not_off_it() {
        let intent = document(&[
            sheet_at(0.0, "A3", 1.0, "front", (200.0, 120.0)),
            r#"{"op": "bill_of_materials", "parts": [{"number": 1, "name": "Block", "quantity": 1}]}"#.to_owned(),
        ]);
        let mut h = Harness::new();
        h.enter_all(&["UNITS", "mm"]);
        for sheets in 1..=2 {
            h.session
                .run_intent(&intent)
                .unwrap_or_else(|e| panic!("{e:?}: {:?}", h.log()));
            let drawing = h.session.drawing();
            assert_eq!(review(drawing), Vec::<String>::new(), "{sheets} sheets");
        }
        // Between the two, and beyond both: on neither.
        h.enter_all(&["TEXT", "-500,-500", "5", "0", "STRAY NOTE"]);
        let edge = crate::compose::sheet_of(h.session.drawing())
            .unwrap()
            .frame
            .border;
        let left = format!("{},150", edge.min().x - 60.0);
        h.enter_all(&["CIRCLE", &left, "50"]);
        let findings = review(h.session.drawing());
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].starts_with(
                "2 objects lie outside every sheet (the text \"STRAY NOTE\", a circle)"
            ),
            "{findings:?}"
        );
    }

    /// A fault of one sheet of several is said of that sheet, whichever it
    /// is: a drawing that fills a sliver of it, text too small at its scale.
    #[test]
    fn a_fault_of_one_sheet_is_said_of_that_sheet() {
        let good = |x: f64| sheet_at(x, "A3", 1.0, "good", (250.0, 160.0));
        let bad = |x: f64| {
            format!(
                r#"{{"op": "title_block", "paper": "A3", "scale": 50, "title": "SITE", "at": [{x}, 0]}},
                   {{"op": "rectangle", "corner": [{}, 6000], "opposite": [{}, 6160]}},
                   {{"op": "text", "at": [{}, 6050], "height": 5, "text": "TINY"}}"#,
                x + 6000.0,
                x + 6250.0,
                x + 6050.0
            )
        };
        for (sheets, n) in [
            ([good(0.0), bad(1000.0)], 2),
            ([bad(0.0), good(30000.0)], 1),
        ] {
            let findings = review_document(&document(&sheets), Some("mm")).unwrap();
            let on = |what: &str| {
                findings
                    .iter()
                    .any(|f| f.starts_with(&format!("On sheet {n}: ")) && f.contains(what))
            };
            assert!(on("fills only 0% of the sheet"), "{findings:?}");
            assert!(on("\"TINY\" 0.1 mm"), "{findings:?}");
            assert!(
                findings
                    .iter()
                    .all(|f| f.starts_with(&format!("On sheet {n}: "))),
                "{findings:?}"
            );
        }
    }

    /// Paper is advised for the sheet that needs it, tried alone: the size
    /// of the first says nothing of the second's.
    #[test]
    fn paper_is_advised_for_the_sheet_that_needs_it() {
        let first = || sheet_at(0.0, "A1", 1.0, "first", (550.0, 350.0));
        let roomy = sheet_at(1000.0, "A2", 1.0, "second", (250.0, 160.0));
        let findings = review_document(&document(&[first(), roomy]), Some("mm")).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].starts_with("On sheet 2: The views take under a third of the A2 sheet")
                && findings[0].contains("compose on A3"),
            "{findings:?}"
        );
        let crowded = || sheet_at(1000.0, "A4", 1.0, "second", (450.0, 200.0));
        let third = || sheet_at(3000.0, "A4", 1.0, "third", (3000.0, 2000.0));
        for sheets in [vec![first(), crowded()], vec![first(), crowded(), third()]] {
            let findings = review_document(&document(&sheets), Some("mm")).unwrap();
            assert_eq!(findings.len(), 1, "{findings:?}");
            assert!(
                findings[0].starts_with("On sheet 2: The sheet could not be composed")
                    && findings[0].contains("composes on A2: use A2"),
                "{findings:?}"
            );
        }
        // Nor is what a sheet's own notes take lost to a sheet after it.
        let noted = sheet_at(0.0, "A4", 1.0, "noted", (120.0, 100.0))
            + r#", {"op": "notes", "lines": ["Break all edges."], "width": 200}"#;
        let stated = crate::stated::stated("two A4 sheets, one of them on an A4 sheet at 1:1");
        let findings = review_stated(&document(&[noted, third()]), Some("mm"), &stated).unwrap();
        assert!(
            findings[0].starts_with("On sheet 1: The sheet could not be composed: View notes")
                && findings[0].contains(" With the notes no wider than "),
            "{findings:?}"
        );
    }
}
