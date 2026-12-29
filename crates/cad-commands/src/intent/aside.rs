//! A document whose sheet is drawn beside what the drawing holds (#358)
//! goes there whole (#602): what of it moves with the sheet, and what is
//! about something the drawing already has and stays with that.

use cad_core::tolerance::LinearTolerance;
use cad_core::{Aabb, EntityId, Point2, Vec2};
use cad_document::{Entity, LayoutId};
use cad_intent::{Compiled, Operation, Step, Targets};

use crate::commands::hatch::Boundaries;
use crate::snap::{SnapMode, entity_snap_points};
use crate::titleblock::SheetFrame;
use crate::{Session, titleblock};

/// The move of a document, and which objects are not on the moved sheet.
pub(super) struct Aside {
    /// How far everything written in the sheet's coordinates goes.
    pub by: Vec2,
    /// The first ID the document's own objects have.
    first_new: u64,
    /// What the document made of objects that are not on the sheet.
    made_off: Vec<EntityId>,
}

/// What an operation given by points alone is attached to.
enum Attached {
    /// The region around a point.
    Region(Point2),
    /// The ends, centres, and vertices at some points.
    Ends(Vec<Point2>),
}

impl Aside {
    pub(super) fn new(by: Vec2, first_new: u64) -> Self {
        Self {
            by,
            first_new,
            made_off: Vec::new(),
        }
    }

    /// Whether the object is not on the moved sheet: the drawing held it,
    /// or the document made it of one that is not.
    pub(super) fn is_off(&self, id: EntityId) -> bool {
        id.raw() < self.first_new || self.made_off.contains(&id)
    }

    /// `made` was made where it was written, off the sheet.
    pub(super) fn made_off_sheet(&mut self, made: &[EntityId]) {
        self.made_off.extend(made);
    }
}

impl Session {
    /// Whether an operation is about something that is not on the moved
    /// sheet, so that its points are where that is: it names such an
    /// object, or, given by points alone, its points are on one as written
    /// and on nothing of the document's own once moved.
    pub(super) fn is_off_sheet(
        &self,
        compiled: &Compiled,
        operation: &Operation,
        scale: f64,
        aside: &Aside,
    ) -> bool {
        let named = compiled.steps.iter().any(|step| match step {
            Step::Select(Targets::Selection(_)) => {
                self.selection().iter().any(|id| aside.is_off(id))
            }
            Step::Select(Targets::Ids(ids)) => {
                ids.iter().any(|&id| aside.is_off(EntityId::from_raw(id)))
            }
            Step::Pick(pick) => aside.is_off(EntityId::from_raw(pick.id)),
            _ => false,
        });
        // What is arrayed inside a boundary is no part of it.
        let arrayed =
            |id| matches!(operation, Operation::GridArray { .. }) && self.selection().contains(id);
        named
            || attached(operation, scale).is_some_and(|at| {
                self.has(&at, Vec2::new(0.0, 0.0), |id| aside.is_off(id))
                    && !self.has(&at, aside.by, |id| !aside.is_off(id) && !arrayed(id))
            })
    }

    /// Whether the plan of this name is not on the moved sheet.
    pub(super) fn plan_is_off_sheet(&self, plan: &str, aside: &Aside) -> bool {
        self.drawing()
            .groups()
            .iter()
            .find(|(_, group)| cad_document::same_name(&group.name, plan))
            .is_some_and(|(_, group)| group.members.iter().any(|id| aside.is_off(*id)))
    }

    /// Whether what `at` is attached to is there, moved by `by`, among the
    /// objects `among` keeps. A sheet's border is not a region to fill: it
    /// is round every point of the sheet.
    fn has(&self, at: &Attached, by: Vec2, among: impl Fn(EntityId) -> bool) -> bool {
        let (drawing, space) = (self.drawing(), self.space());
        match at {
            Attached::Region(point) => {
                let shown: Vec<&Entity> = drawing
                    .shown_in(space)
                    .filter(|(id, _)| among(*id) && !self.is_of_a_title_block(*id))
                    .map(|(_, entity)| entity)
                    .collect();
                Boundaries::among(&shown, drawing.tables())
                    .region_at(*point + by)
                    .is_some()
            }
            Attached::Ends(points) => points
                .iter()
                .all(|point| self.an_end_is_at(*point + by, space, &among)),
        }
    }

    /// Whether an object `among` keeps has an end, a middle, a centre, a
    /// quadrant, or a place of its own at `point`.
    fn an_end_is_at(
        &self,
        point: Point2,
        space: LayoutId,
        among: &impl Fn(EntityId) -> bool,
    ) -> bool {
        let tolerance = LinearTolerance::DEFAULT.around(&[point]);
        let reach = Vec2::new(tolerance.value(), tolerance.value());
        let drawing = self.drawing();
        drawing
            .query_shown_in(space, &Aabb::from_points(point - reach, point + reach))
            .into_iter()
            .filter(|id| among(*id))
            .filter_map(|id| drawing.entity(id))
            .any(|entity| {
                [
                    SnapMode::Endpoint,
                    SnapMode::Midpoint,
                    SnapMode::Center,
                    SnapMode::Quadrant,
                    SnapMode::Node,
                ]
                .into_iter()
                .flat_map(|mode| entity_snap_points(entity, mode, drawing.tables()))
                .any(|end| tolerance.is_zero(end.distance_to(point)))
            })
    }

    fn is_of_a_title_block(&self, id: EntityId) -> bool {
        self.drawing().groups_of(id).any(|(_, group)| {
            group.name.starts_with(titleblock::GROUP)
                && SheetFrame::read(&group.description).is_some()
        })
    }
}

/// What an operation given by points is attached to, in the drawing's
/// units; `None` for one that draws where it says, or names its objects.
fn attached(operation: &Operation, scale: f64) -> Option<Attached> {
    let at = |p: &cad_intent::Point| Point2::new(p[0] * scale, p[1] * scale);
    match operation {
        Operation::Hatch {
            inside: Some(point),
            ..
        }
        | Operation::GridArray { inside: point, .. } => Some(Attached::Region(at(point))),
        Operation::DimLinear { from, to, .. } | Operation::DimAligned { from, to, .. } => {
            Some(Attached::Ends(vec![at(from), at(to)]))
        }
        Operation::DimAngular {
            vertex,
            first,
            second,
            ..
        } => Some(Attached::Ends(vec![at(vertex), at(first), at(second)])),
        Operation::DimChain { points, .. } => Some(Attached::Ends(points.iter().map(at).collect())),
        Operation::ConstrainDimension {
            points: Some([a, b]),
            ..
        } => Some(Attached::Ends(vec![at(a), at(b)])),
        _ => None,
    }
}
