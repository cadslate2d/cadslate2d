//! Settling constraints inside a transaction (ADR-0038 §5).
//!
//! When a transaction commits, the constraints it reaches are solved over
//! the drawing as it will be: the entities it changed, the constraints it
//! added or gave new values, and everything joined to those by a
//! constraint. Unknowns the transaction set are held — the end a grip put
//! somewhere, all of an entity replaced whole, the object a new constraint
//! is drawn to — and the rest of each constrained part follows, in the
//! same transaction, so one edit is one undo. An edit that cannot be
//! settled is not applied, and says which constraint it would break.
//!
//! The mapping between entities and the solver's unknowns is here too: a
//! line is its two ends, a circle its centre and radius, an arc its centre,
//! radius, and two ends kept on its circle, a polyline its vertices, a
//! point its position.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cad_core::{EntityId, Point2};
use cad_geometry::constraint::{
    Assessment, CircleVar, Equation, LineVar, PointVar, System, Tangency, Tolerances,
};

use super::{Drawing, TransactionBuilder};
use crate::constraint::{Axis, Constraint, ConstraintId, Kind, Part, Touch};
use crate::transaction::{Change, EntityChange};
use crate::{ArcEntity, CircleEntity, Entity, LineEntity, PointEntity, PolylineEntity};

/// The least a settled radius may be, at the circle's magnitude: a circle
/// no larger is none (#424).
const RADIUS: cad_core::tolerance::LinearTolerance = cad_core::tolerance::LinearTolerance::DEFAULT;

/// How near the solver leaves the equations of lengths, at the system's
/// magnitude: what a side it brought to nothing is told by (#559).
const LENGTH: cad_core::tolerance::LinearTolerance = cad_core::tolerance::LinearTolerance::DEFAULT;

/// An entity's unknowns.
#[derive(Clone, Debug)]
enum Vars {
    Line {
        start: PointVar,
        end: PointVar,
    },
    Circle(CircleVar),
    Arc {
        circle: CircleVar,
        start: PointVar,
        end: PointVar,
    },
    Polyline(Vec<PointVar>),
    Point(PointVar),
}

/// The unknowns of `entity`, added to `system`; `None` for a kind that is
/// not constrained.
fn vars_of(system: &mut System, entity: &Entity) -> Option<Vars> {
    let point = |system: &mut System, p: Point2| system.point(p.x, p.y);
    Some(match entity {
        Entity::Line(line) => Vars::Line {
            start: point(system, line.start),
            end: point(system, line.end),
        },
        Entity::Circle(circle) => Vars::Circle(CircleVar {
            center: point(system, circle.center),
            radius: system.param(circle.radius),
        }),
        Entity::Arc(arc) => {
            let a = arc.arc();
            Vars::Arc {
                circle: CircleVar {
                    center: point(system, arc.center),
                    radius: system.param(arc.radius),
                },
                start: point(system, a.start_point()),
                end: point(system, a.end_point()),
            }
        }
        Entity::Polyline(polyline) => Vars::Polyline(
            polyline
                .vertices
                .iter()
                .map(|&v| point(system, v))
                .collect(),
        ),
        Entity::Point(p) => Vars::Point(point(system, p.position)),
        _ => return None,
    })
}

impl Vars {
    /// A circle's or an arc's centre and radius, whatever its part.
    fn round(&self) -> Option<CircleVar> {
        match self {
            Self::Circle(c) | Self::Arc { circle: c, .. } => Some(*c),
            _ => None,
        }
    }

    /// The two ends of each stretch of `entity` that must not come to
    /// nothing: a line's, an arc's, each segment's of a polyline.
    fn stretches(&self, entity: &Entity) -> Vec<(PointVar, PointVar)> {
        match self {
            Self::Line { start, end } | Self::Arc { start, end, .. } => vec![(*start, *end)],
            Self::Polyline(vertices) => {
                let mut sides: Vec<_> = vertices.windows(2).map(|v| (v[0], v[1])).collect();
                if let (Entity::Polyline(p), [first, .., last]) = (entity, vertices.as_slice())
                    && p.closed
                {
                    sides.push((*last, *first));
                }
                sides
            }
            Self::Circle(_) | Self::Point(_) => Vec::new(),
        }
    }

    /// Every unknown, in a fixed order.
    fn params(&self) -> Vec<usize> {
        let p = |v: &PointVar| [v.x, v.y];
        match self {
            Self::Line { start, end } => [p(start), p(end)].concat(),
            Self::Circle(c) => vec![c.center.x, c.center.y, c.radius],
            Self::Arc { circle, start, end } => [
                &[circle.center.x, circle.center.y, circle.radius][..],
                &p(start),
                &p(end),
            ]
            .concat(),
            Self::Polyline(vertices) => vertices.iter().flat_map(p).collect(),
            Self::Point(v) => p(v).to_vec(),
        }
    }

    fn point(&self, part: Part) -> Option<PointVar> {
        match (self, part) {
            (Self::Line { start, .. } | Self::Arc { start, .. }, Part::Start) => Some(*start),
            (Self::Line { end, .. } | Self::Arc { end, .. }, Part::End) => Some(*end),
            (Self::Circle(c) | Self::Arc { circle: c, .. }, Part::Center) => Some(c.center),
            (Self::Polyline(vertices), Part::Vertex(n)) => vertices.get(n as usize).copied(),
            (Self::Point(p), Part::Point) => Some(*p),
            _ => None,
        }
    }

    fn line(&self, part: Part) -> Option<LineVar> {
        match (self, part) {
            (Self::Line { start, end }, Part::Edge) => Some(LineVar { a: *start, b: *end }),
            (Self::Polyline(vertices), Part::Segment(n)) => {
                let n = n as usize;
                let a = *vertices.get(n)?;
                let b = *vertices.get((n + 1) % vertices.len())?;
                Some(LineVar { a, b })
            }
            _ => None,
        }
    }

    fn circle(&self, part: Part) -> Option<CircleVar> {
        match (self, part) {
            (Self::Circle(c) | Self::Arc { circle: c, .. }, Part::Edge) => Some(*c),
            _ => None,
        }
    }

    /// Equations that keep the entity itself whole: an arc's ends on its
    /// circle.
    fn own_equations(&self) -> Vec<Equation> {
        match self {
            Self::Arc { circle, start, end } => vec![
                Equation::PointOnCircle {
                    point: *start,
                    circle: *circle,
                },
                Equation::PointOnCircle {
                    point: *end,
                    circle: *circle,
                },
            ],
            _ => Vec::new(),
        }
    }

    /// `entity` with its geometry read back from `values`.
    fn write_back(&self, entity: &Entity, values: &[f64]) -> Entity {
        let at = |p: &PointVar| Point2::new(values[p.x], values[p.y]);
        match (self, entity) {
            (Self::Line { start, end }, _) => Entity::Line(LineEntity::new(at(start), at(end))),
            (Self::Circle(c), _) => {
                Entity::Circle(CircleEntity::new(at(&c.center), values[c.radius]))
            }
            (Self::Arc { circle, start, end }, _) => {
                let center = at(&circle.center);
                let angle = |p: Point2| (p.y - center.y).atan2(p.x - center.x);
                Entity::Arc(ArcEntity::new(
                    center,
                    values[circle.radius],
                    angle(at(start)),
                    angle(at(end)),
                ))
            }
            (Self::Polyline(vertices), Entity::Polyline(polyline)) => {
                let moved = vertices.iter().map(at).collect();
                Entity::Polyline(
                    PolylineEntity::with_bulges(
                        moved,
                        polyline.bulges().collect(),
                        polyline.closed,
                    )
                    .with_width(polyline.width()),
                )
            }
            (Self::Point(p), Entity::Point(_)) => Entity::Point(PointEntity::new(at(p))),
            _ => entity.clone(),
        }
    }
}

/// The equations of `constraint`, over the unknowns of its entities.
fn equations_of(constraint: &Constraint, vars: &BTreeMap<EntityId, Vars>) -> Option<Vec<Equation>> {
    let of = |i: usize| -> Option<(&Vars, Part)> {
        let reference = constraint.references.get(i)?;
        Some((vars.get(&reference.entity)?, reference.part))
    };
    let point = |i| of(i).and_then(|(v, part)| v.point(part));
    let line = |i| of(i).and_then(|(v, part)| v.line(part));
    let circle = |i| of(i).and_then(|(v, part)| v.circle(part));
    let coincide = |p: PointVar, q: PointVar| {
        vec![
            Equation::Equal { a: p.x, b: q.x },
            Equation::Equal { a: p.y, b: q.y },
        ]
    };
    Some(match &constraint.kind {
        Kind::Coincident => match (point(0), point(1)) {
            (Some(p), Some(q)) => coincide(p, q),
            (Some(p), None) | (None, Some(p)) => {
                let other = usize::from(point(0).is_some());
                match (line(other), circle(other)) {
                    (Some(l), _) => vec![Equation::PointOnLine { point: p, line: l }],
                    (_, Some(c)) => vec![Equation::PointOnCircle {
                        point: p,
                        circle: c,
                    }],
                    _ => return None,
                }
            }
            _ => return None,
        },
        Kind::Horizontal | Kind::Vertical => {
            let (p, q) = match line(0) {
                Some(l) => (l.a, l.b),
                None => (point(0)?, point(1)?),
            };
            if matches!(constraint.kind, Kind::Horizontal) {
                vec![Equation::Equal { a: p.y, b: q.y }]
            } else {
                vec![Equation::Equal { a: p.x, b: q.x }]
            }
        }
        Kind::Parallel => vec![Equation::Parallel {
            a: line(0)?,
            b: line(1)?,
        }],
        Kind::Perpendicular => vec![Equation::Perpendicular {
            a: line(0)?,
            b: line(1)?,
        }],
        Kind::Collinear => {
            let (a, b) = (line(0)?, line(1)?);
            vec![
                Equation::Parallel { a, b },
                Equation::PointOnLine {
                    point: b.a,
                    line: a,
                },
            ]
        }
        Kind::Concentric => coincide(circle(0)?.center, circle(1)?.center),
        Kind::Equal => match (line(0), line(1)) {
            (Some(a), Some(b)) => vec![Equation::EqualLength { a, b }],
            _ => vec![Equation::Equal {
                a: circle(0)?.radius,
                b: circle(1)?.radius,
            }],
        },
        Kind::Tangent { touch } => match (line(0), line(1), circle(0), circle(1)) {
            (Some(l), _, _, Some(c)) | (_, Some(l), Some(c), _) => vec![Equation::LineTangent {
                line: l,
                circle: c,
                side: if matches!(touch, Touch::Right) {
                    -1.0
                } else {
                    1.0
                },
            }],
            (_, _, Some(a), Some(b)) => vec![Equation::CircleTangent {
                a,
                b,
                tangency: match touch {
                    Touch::FirstInside => Tangency::FirstInside,
                    Touch::SecondInside => Tangency::SecondInside,
                    _ => Tangency::Outside,
                },
            }],
            _ => return None,
        },
        Kind::Symmetric => {
            let (a, b, l) = (point(0)?, point(1)?, line(2)?);
            vec![
                Equation::MidpointOnLine { a, b, line: l },
                Equation::PerpendicularTo { a, b, line: l },
            ]
        }
        Kind::Fix { at } => {
            let p = point(0)?;
            vec![
                Equation::Fixed {
                    param: p.x,
                    value: at.x,
                },
                Equation::Fixed {
                    param: p.y,
                    value: at.y,
                },
            ]
        }
        Kind::Distance { axis, value } => {
            let (p, q) = (point(0)?, point(1)?);
            vec![match axis {
                Axis::Horizontal => Equation::Offset {
                    from: p.x,
                    to: q.x,
                    value: *value,
                },
                Axis::Vertical => Equation::Offset {
                    from: p.y,
                    to: q.y,
                    value: *value,
                },
                Axis::Aligned => Equation::Distance {
                    a: p,
                    b: q,
                    value: *value,
                },
            }]
        }
        Kind::Angle { value } => vec![Equation::Angle {
            a: line(0)?,
            b: line(1)?,
            value: *value,
        }],
        Kind::Radius { value } => vec![Equation::Fixed {
            param: circle(0)?.radius,
            value: *value,
        }],
        Kind::Diameter { value } => vec![Equation::Fixed {
            param: circle(0)?.radius,
            value: value / 2.0,
        }],
    })
}

/// How a constraint is named when an edit would break it.
pub(crate) fn describe(constraint: &Constraint) -> String {
    match &constraint.kind {
        Kind::Angle { value } => format!("{} = {:.4}°", constraint.name, value.to_degrees()),
        kind if kind.is_dimensional() => {
            format!(
                "{} = {:.4}",
                constraint.name,
                kind.value().unwrap_or_default()
            )
        }
        kind => {
            let name = format!("{kind:?}");
            let word = name.split([' ', '{']).next().unwrap_or("").to_lowercase();
            format!("the {word} constraint")
        }
    }
}

/// The constraints a set of entities reaches, and the entities those
/// reach, until nothing more is joined; in ID order.
type Reach = (BTreeSet<EntityId>, Vec<(ConstraintId, Constraint)>);

/// A constrained part as the solver sees it: the system, each entity's
/// unknowns, and which constraint each equation is of.
pub(crate) struct Constrained {
    pub system: System,
    vars: BTreeMap<EntityId, Vars>,
    owners: Vec<Option<ConstraintId>>,
    constraints: BTreeMap<ConstraintId, Constraint>,
}

/// The drawing as it will be: some entities replaced, made, or gone, and
/// the constraint rows as they will be. A transaction's, before it
/// commits; a grip's preview's, while it is dragged.
pub(crate) struct Prospect<'a> {
    drawing: &'a Drawing,
    /// Entities other than the drawing's: replaced or made (`Some`), or
    /// gone (`None`).
    entities: BTreeMap<EntityId, Option<Entity>>,
    constraints: Vec<(ConstraintId, Constraint)>,
}

impl<'a> Prospect<'a> {
    /// The drawing with `entities` in place of its own.
    pub(crate) fn of(drawing: &'a Drawing, entities: BTreeMap<EntityId, Option<Entity>>) -> Self {
        Self {
            drawing,
            entities,
            constraints: drawing
                .constraints
                .iter()
                .map(|(id, c)| (id, c.clone()))
                .collect(),
        }
    }

    fn entity(&self, id: EntityId) -> Option<&Entity> {
        match self.entities.get(&id) {
            Some(entity) => entity.as_ref(),
            None => self.drawing.entity(id),
        }
    }

    /// The constraints `entities` reach, and their entities.
    fn reach(&self, mut entities: BTreeSet<EntityId>) -> Reach {
        // From each entity to the constraints on it, and from those to the
        // entities they relate, each looked at once: a chain of holes is as
        // long as it has holes.
        let mut on: HashMap<EntityId, Vec<usize>> = HashMap::new();
        for (i, (_, constraint)) in self.constraints.iter().enumerate() {
            for r in &constraint.references {
                on.entry(r.entity).or_default().push(i);
            }
        }
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let mut from: Vec<EntityId> = entities.iter().copied().collect();
        while let Some(entity) = from.pop() {
            for &i in on.get(&entity).into_iter().flatten() {
                if taken.insert(i) {
                    for r in &self.constraints[i].1.references {
                        if entities.insert(r.entity) {
                            from.push(r.entity);
                        }
                    }
                }
            }
        }
        // In the table's order.
        let constraints = taken
            .into_iter()
            .map(|i| self.constraints[i].clone())
            .collect();
        (entities, constraints)
    }

    /// The solver's view of `reach`, at the entities as they will be.
    fn part(&self, (entities, constraints): Reach) -> Constrained {
        let mut system = System::default();
        let mut vars = BTreeMap::new();
        for id in entities {
            if let Some(entity) = self.entity(id)
                && let Some(v) = vars_of(&mut system, entity)
            {
                vars.insert(id, v);
            }
        }
        let mut owners = Vec::new();
        for v in vars.values() {
            for equation in v.own_equations() {
                system.equations.push(equation);
                owners.push(None);
            }
        }
        for (id, constraint) in &constraints {
            for equation in equations_of(constraint, &vars).unwrap_or_default() {
                system.equations.push(equation);
                owners.push(Some(*id));
            }
        }
        Constrained {
            system,
            vars,
            owners,
            constraints: constraints.into_iter().collect(),
        }
    }

    /// What `values` bring to nothing that had a length in `part`: two
    /// constraints no side can meet, as level and plumb, are both met by
    /// one with no length (#559). An arc whose ends meet is read as a full
    /// turn, so it is no more an arc. One the drawing already has so is not
    /// the edit's doing.
    ///
    /// The solver stops short of nothing. Where an equation is met to the
    /// second order in the side's length `l`, as `l² / was` is, it may stop
    /// as soon as that is a tolerance, so a side is gone when it is no
    /// longer than the square root of the tolerance times what it was: from
    /// 50, two ten-thousandths.
    fn collapsed(&self, part: &Constrained, values: &[f64]) -> Option<&'static str> {
        let before = &part.system.values;
        let magnitude = values
            .iter()
            .chain(before)
            .fold(0.0_f64, |most, v| most.max(v.abs()));
        let tolerance = LENGTH.at_magnitude(magnitude).value();
        let apart = |values: &[f64], (a, b): (PointVar, PointVar)| {
            (values[b.x] - values[a.x]).hypot(values[b.y] - values[a.y])
        };
        part.vars.iter().find_map(|(id, v)| {
            v.stretches(self.entity(*id)?)
                .into_iter()
                .any(|ends| {
                    let was = apart(before, ends);
                    was > tolerance && apart(values, ends) <= (tolerance * was).sqrt()
                })
                .then_some(match v {
                    Vars::Arc { .. } => "The edit would bring the two ends of an arc together.",
                    Vars::Polyline(_) => "The edit would leave a polyline segment with no length.",
                    _ => "The edit would leave a line with no length.",
                })
        })
    }

    /// Settles what `triggers` reach: the unknowns of `moved` entities
    /// that differ from the drawing's are held, and every unknown of
    /// `held` ones. The other entities that move, with their new geometry;
    /// or why it cannot be settled.
    fn settle(
        &self,
        triggers: BTreeSet<EntityId>,
        moved: &BTreeSet<EntityId>,
        held: &BTreeSet<EntityId>,
    ) -> Result<Vec<(EntityId, Entity)>, String> {
        let reach = self.reach(triggers);
        if reach.1.is_empty() {
            return Ok(Vec::new());
        }
        let mut part = self.part(reach);
        // What is on a locked layer is not changed: held, so an edit that
        // would have to move it is refused (#423).
        let mut locked: Vec<usize> = Vec::new();
        for (id, v) in &part.vars {
            let params = v.params();
            if self.drawing.is_locked(*id) {
                locked.extend(&params);
            } else if held.contains(id) {
                for &p in &params {
                    part.system.hold(p);
                }
            } else if moved.contains(id) {
                // The entity as it was, read the same way: an unknown
                // whose value differs is one the edit set.
                let mut was = System::default();
                let before: Vec<f64> = self
                    .drawing
                    .entity(*id)
                    .and_then(|entity| vars_of(&mut was, entity))
                    .map(|b| b.params().iter().map(|&q| was.values[q]).collect())
                    .unwrap_or_default();
                for (i, &p) in params.iter().enumerate() {
                    // Exactly: the same bits are an unknown the edit left alone.
                    if before.len() != params.len()
                        || before[i].to_bits() != part.system.values[p].to_bits()
                    {
                        part.system.hold(p);
                    }
                }
            }
        }
        let unlocked = (!locked.is_empty()).then(|| part.system.clone());
        for &p in &locked {
            part.system.hold(p);
        }
        let mut solution = cad_geometry::constraint::solve(&part.system, Tolerances::default());
        // The nearest solution may push a radius through zero, turning a
        // circle inside out to keep a tangency, or fail on the way there,
        // as an arc's does (#424). Held where they were, the radii stay
        // and the rest of the part moves instead; where it cannot, an edit
        // that only settled inside out is refused, and one that did not
        // settle at all says why as before.
        // Only what this solve flattened: a circle the drawing already has
        // that small is not the edit's doing. The floor is the linear
        // tolerance at the circle's own magnitude.
        let before = &part.system.values;
        let flat = |values: &[f64]| -> Vec<usize> {
            part.vars
                .values()
                .filter_map(Vars::round)
                .filter(|c| {
                    let floor = |values: &[f64]| {
                        RADIUS
                            .around(&[Point2::new(values[c.center.x], values[c.center.y])])
                            .value()
                    };
                    let r = values[c.radius];
                    r.is_nan() || (r <= floor(values) && before[c.radius] > floor(before))
                })
                .map(|c| c.radius)
                .collect()
        };
        let radii: Vec<usize> = if solution.is_solved() {
            flat(&solution.values)
        } else {
            part.vars
                .values()
                .filter_map(Vars::round)
                .map(|c| c.radius)
                .collect()
        };
        if !radii.is_empty() {
            let mut kept = part.system.clone();
            for &r in &radii {
                kept.hold(r);
            }
            let again = cad_geometry::constraint::solve(&kept, Tolerances::default());
            if again.is_solved() && flat(&again.values).is_empty() {
                solution = again;
            } else if solution.is_solved() {
                return Err("The edit would leave a circle or an arc with no radius.".to_owned());
            }
        }
        if !solution.is_solved() {
            // Settled were the locked free to move: it is the lock that
            // refuses the edit, not a constraint.
            if unlocked.is_some_and(|system| {
                cad_geometry::constraint::solve(&system, Tolerances::default()).is_solved()
            }) {
                return Err("The edit would move an object on a locked layer.".to_owned());
            }
            // The constraints most broken at the solver's best compromise,
            // up to three.
            let mut blamed: Vec<ConstraintId> = Vec::new();
            for id in solution.unsatisfied.iter().filter_map(|&i| part.owners[i]) {
                if !blamed.contains(&id) && blamed.len() < 3 {
                    blamed.push(id);
                }
            }
            let names: Vec<String> = blamed
                .iter()
                .filter_map(|id| part.constraints.get(id))
                .map(describe)
                .collect();
            return Err(match names.as_slice() {
                [] => "The edit cannot keep the constraints.".to_owned(),
                [one] => format!("The edit would break {one}."),
                [first @ .., last] => {
                    format!("The edit would break {} and {last}.", first.join(", "))
                }
            });
        }
        if let Some(why) = self.collapsed(&part, &solution.values) {
            return Err(why.to_owned());
        }
        Ok(part
            .vars
            .iter()
            .filter(|(_, v)| {
                v.params()
                    .iter()
                    .any(|&p| solution.values[p].to_bits() != part.system.values[p].to_bits())
            })
            .filter_map(|(id, v)| {
                let entity = self.entity(*id)?;
                Some((*id, v.write_back(entity, &solution.values)))
            })
            .collect())
    }
}

impl Drawing {
    /// What the rest of the constrained parts would become were `replaced`
    /// put in place (ADR-0038 §5): the other entities that would move, with
    /// their geometry — what a grip's preview draws as it is dragged — or
    /// why the edit would be refused. Those of them in `whole` are held
    /// whole, as `TransactionBuilder::replace_whole` holds them.
    pub fn settled_with(
        &self,
        replaced: &[(EntityId, Entity)],
        whole: &[EntityId],
    ) -> Result<Vec<(EntityId, Entity)>, String> {
        if self.constraints.is_empty() {
            return Ok(Vec::new());
        }
        let entities = replaced
            .iter()
            .map(|(id, entity)| (*id, Some(entity.clone())))
            .collect();
        let ids: BTreeSet<EntityId> = replaced.iter().map(|(id, _)| *id).collect();
        let held = whole.iter().copied().collect();
        Prospect::of(self, entities).settle(ids.clone(), &ids, &held)
    }

    /// The constraints that do not hold as the drawing is, in ID order:
    /// none, when every edit went through a transaction (ADR-0038). A
    /// drawing read from a file may hold some.
    pub fn unsatisfied_constraints(&self) -> Vec<ConstraintId> {
        let prospect = Prospect::of(self, BTreeMap::new());
        let mut unsatisfied = Vec::new();
        for (id, constraint) in &prospect.constraints {
            let entities = constraint.references.iter().map(|r| r.entity).collect();
            let mut part = prospect.part((entities, vec![(*id, constraint.clone())]));
            // Every unknown held: solving only checks.
            for p in 0..part.system.values.len() {
                part.system.hold(p);
            }
            let fits = equations_of(constraint, &part.vars).is_some();
            if !fits
                || !cad_geometry::constraint::solve(&part.system, Tolerances::default()).is_solved()
            {
                unsatisfied.push(*id);
            }
        }
        unsatisfied
    }
}

impl TransactionBuilder<'_> {
    /// The drawing as this transaction leaves it.
    fn prospect(&self) -> Prospect<'_> {
        let entities = self
            .touched
            .keys()
            .map(|&id| {
                (
                    id,
                    self.record_now(id).map(|record| (*record.entity).clone()),
                )
            })
            .collect();
        Prospect {
            drawing: self.drawing,
            entities,
            constraints: self.constraints_now(),
        }
    }

    /// What adding `constraint` would do (ADR-0038 §4): fix something the
    /// constraints it reaches leave free, add nothing (redundant), or
    /// contradict them — judged with the drawing as this transaction
    /// leaves it. `None` when its parts cannot be read.
    pub fn assess(&self, constraint: &Constraint) -> Option<Assessment> {
        let entities = constraint.references.iter().map(|r| r.entity).collect();
        let prospect = self.prospect();
        let part = prospect.part(prospect.reach(entities));
        let equations = equations_of(constraint, &part.vars)?;
        Some(cad_geometry::constraint::assess(
            &part.system,
            &equations,
            Tolerances::default(),
        ))
    }

    /// How many constraints this transaction adds.
    pub fn added_constraints(&self) -> usize {
        self.others()
            .filter(|change| {
                matches!(
                    change,
                    Change::Constraint(crate::table::TableChange::Insert { .. })
                )
            })
            .count()
    }

    /// The first `prefix` and number no constraint is called, counting
    /// those this transaction adds: `d3`, `dia1`.
    pub fn free_constraint_name(&self, prefix: &str) -> String {
        self.free_constraint_names(prefix)
            .next()
            .expect("a free name")
    }

    /// Every `prefix` and number no constraint is called, from the first:
    /// as many as a part with many dimensions takes, each looked for once.
    pub fn free_constraint_names(&self, prefix: &str) -> impl Iterator<Item = String> {
        let index = self.constraint_index();
        (1..)
            .map(move |n| format!("{prefix}{n}"))
            .filter(|name| index.named(name).next().is_none())
    }

    /// Holds every unknown of `id` when the transaction settles: a
    /// constraint drawn to it moves the other object, as AutoCAD's does.
    pub fn hold(&mut self, id: EntityId) {
        self.held.insert(id);
    }

    /// Settles what this transaction reaches; why not, when it cannot be.
    pub(super) fn settle(&mut self) -> Result<(), String> {
        let constraint_changes: Vec<&Change> = self
            .others()
            .filter(|change| matches!(change, Change::Constraint(_)))
            .collect();
        if self.drawing.constraints.is_empty() && constraint_changes.is_empty() {
            return Ok(());
        }
        // What triggers a solve: entities whose geometry this transaction
        // changed or made, and constraints it added or gave a new value.
        let mut triggers: BTreeSet<EntityId> = BTreeSet::new();
        let mut moved: BTreeSet<EntityId> = BTreeSet::new();
        for &id in self.touched.keys() {
            let before = self.drawing.entities.record(id);
            let after = self.record_now(id);
            match (before, after) {
                (Some(before), Some(after)) if before.entity != after.entity => {
                    triggers.insert(id);
                    moved.insert(id);
                }
                (None, Some(_)) => {
                    triggers.insert(id);
                }
                _ => {}
            }
        }
        for change in constraint_changes {
            if let Change::Constraint(change) = change {
                use crate::table::TableChange;
                match change {
                    TableChange::Insert { row, .. } => {
                        triggers.extend(row.references.iter().map(|r| r.entity));
                    }
                    TableChange::Replace { before, after, .. } if before != after => {
                        triggers.extend(after.references.iter().map(|r| r.entity));
                    }
                    _ => {}
                }
            }
        }
        let settled = self.prospect().settle(triggers, &moved, &self.held)?;
        for (id, entity) in settled {
            self.settle_entity(id, entity);
        }
        Ok(())
    }

    /// Moves each dimensional constraint's place by as much as what it
    /// measures moved, so its dimension stays beside its geometry (#426):
    /// after a grip, a STRETCH, or settling. One this transaction
    /// restated with a transform (`restate_constraints` says so) or whose
    /// place it set is left.
    pub(super) fn follow_dimensions(&mut self) {
        if self.drawing.constraints.is_empty() {
            return;
        }
        // The centre of what a row measures, its references read against
        // the geometry of the same moment: the stored row against the
        // drawing as it was, the row as it will be against the drawing as
        // it will be — a part renamed in between (a vertex inserted
        // before it) is still the same point.
        let centre = |references: &[crate::constraint::Reference],
                      entity: &dyn Fn(EntityId) -> Option<Entity>|
         -> Option<Point2> {
            let mut sum = cad_core::Vec2::new(0.0, 0.0);
            for reference in references {
                sum = sum + (anchor(reference.part, &entity(reference.entity)?)? - Point2::ORIGIN);
            }
            (!references.is_empty()).then(|| Point2::ORIGIN + sum * (1.0 / references.len() as f64))
        };
        for (id, now) in self.constraints_now() {
            let Some(place) = now.place else {
                continue;
            };
            let Some(was) = self.drawing.constraints.get(id) else {
                continue;
            };
            if self.restated.contains(&id)
                || was.place != now.place
                || !now
                    .references
                    .iter()
                    .any(|r| self.touched.contains_key(&r.entity))
            {
                continue;
            }
            let before = centre(&was.references, &|e| self.drawing.entity(e).cloned());
            let after = centre(&now.references, &|e| {
                self.record_now(e).map(|record| (*record.entity).clone())
            });
            let (Some(before), Some(after)) = (before, after) else {
                continue;
            };
            let by = after - before;
            if by.x != 0.0 || by.y != 0.0 {
                let after = Constraint {
                    place: Some(place + by),
                    ..now.clone()
                };
                self.push_other(Change::Constraint(crate::table::TableChange::Replace {
                    id,
                    before: now,
                    after,
                }));
            }
        }
    }

    /// Puts `entity` as `id`'s geometry: into this transaction's change of
    /// it, or as a new replacement.
    fn settle_entity(&mut self, id: EntityId, entity: Entity) {
        if let Some(&last) = self.touched.get(&id) {
            if let Change::Entity(
                EntityChange::Insert { record, .. } | EntityChange::Replace { after: record, .. },
            ) = &mut self.changes[last]
            {
                *record = record.with_entity(entity);
            }
        } else if let Some(before) = self.drawing.entities.record(id).cloned() {
            let after = before.with_entity(entity);
            self.push(EntityChange::Replace { id, before, after });
        }
    }
}

/// Where a part of `entity` is, for a dimension to follow: a point's
/// position, a straight edge's middle, a circular edge's centre.
fn anchor(part: Part, entity: &Entity) -> Option<Point2> {
    if let Some(at) = part.position_on(entity) {
        return Some(at);
    }
    let middle = |a: Point2, b: Point2| a + (b - a) * 0.5;
    match (entity, part) {
        (Entity::Line(line), Part::Edge) => Some(middle(line.start, line.end)),
        (Entity::Circle(circle), Part::Edge) => Some(circle.center),
        (Entity::Arc(arc), Part::Edge) => Some(arc.center),
        (Entity::Polyline(polyline), Part::Segment(n)) => {
            let count = polyline.vertices.len();
            let n = n as usize;
            Some(middle(
                *polyline.vertices.get(n)?,
                polyline.vertices[(n + 1) % count],
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)]

    use cad_core::{EntityId, Point2};

    use crate::constraint::{Axis, Constraint, Kind, Part, Reference};
    use crate::{ArcEntity, Drawing, Entity, LineEntity, PolylineEntity};

    fn near(a: Point2, b: Point2) -> bool {
        a.distance_to(b) < 1e-7
    }

    fn line_of(drawing: &Drawing, id: EntityId) -> LineEntity {
        *drawing
            .entity(id)
            .and_then(Entity::as_line)
            .expect("a line")
    }

    fn at(id: EntityId, part: Part) -> Reference {
        Reference::new(id, part)
    }

    fn add(drawing: &mut Drawing, line: LineEntity) -> EntityId {
        let mut tx = drawing.transaction();
        let id = tx.insert(line).unwrap();
        tx.commit();
        id
    }

    /// Two lines meeting at a corner: their shared end coincident, the
    /// first fixed at its start, horizontal, and 100 long; the second
    /// vertical.
    fn corner() -> (Drawing, EntityId, EntityId) {
        let mut drawing = Drawing::new();
        let a = add(
            &mut drawing,
            LineEntity::new(Point2::ORIGIN, Point2::new(100.0, 0.0)),
        );
        let b = add(
            &mut drawing,
            LineEntity::new(Point2::new(100.0, 0.0), Point2::new(100.0, 50.0)),
        );
        let mut tx = drawing.transaction();
        for constraint in [
            Constraint::geometric(Kind::Coincident, vec![at(a, Part::End), at(b, Part::Start)]),
            Constraint::geometric(Kind::Fix { at: Point2::ORIGIN }, vec![at(a, Part::Start)]),
            Constraint::geometric(Kind::Horizontal, vec![at(a, Part::Edge)]),
            Constraint::geometric(Kind::Vertical, vec![at(b, Part::Edge)]),
            Constraint::dimensional(
                "d1",
                Kind::Distance {
                    axis: Axis::Horizontal,
                    value: 100.0,
                },
                vec![at(a, Part::Start), at(a, Part::End)],
            ),
        ] {
            tx.add_constraint(constraint).unwrap();
        }
        assert_eq!(tx.commit().refused, None);
        (drawing, a, b)
    }

    #[test]
    fn a_new_constraint_moves_the_geometry_in_the_same_undo() {
        let mut drawing = Drawing::new();
        let slanted = add(
            &mut drawing,
            LineEntity::new(Point2::ORIGIN, Point2::new(100.0, 10.0)),
        );
        let revision = drawing.revision();
        let mut tx = drawing.transaction();
        tx.add_constraint(Constraint::geometric(
            Kind::Horizontal,
            vec![at(slanted, Part::Edge)],
        ))
        .unwrap();
        tx.commit();
        let line = line_of(&drawing, slanted);
        assert!((line.start.y - line.end.y).abs() < 1e-9, "{line:?}");
        // The nearest level line: both ends moved half the rise.
        assert!((line.start.y - 5.0).abs() < 1e-7, "{line:?}");
        // One undo takes the constraint and the move back together.
        drawing.undo();
        assert_eq!(line_of(&drawing, slanted).end, Point2::new(100.0, 10.0));
        assert!(drawing.constraints().is_empty());
        assert!(drawing.revision() != revision);
    }

    #[test]
    fn a_held_object_stays_and_the_other_comes_to_it() {
        let mut drawing = Drawing::new();
        let a = add(
            &mut drawing,
            LineEntity::new(Point2::ORIGIN, Point2::new(100.0, 0.0)),
        );
        let b = add(
            &mut drawing,
            LineEntity::new(Point2::new(110.0, 5.0), Point2::new(110.0, 60.0)),
        );
        let mut tx = drawing.transaction();
        tx.add_constraint(Constraint::geometric(
            Kind::Coincident,
            vec![at(a, Part::End), at(b, Part::Start)],
        ))
        .unwrap();
        tx.hold(a);
        tx.commit();
        assert_eq!(line_of(&drawing, a).end, Point2::new(100.0, 0.0));
        assert!(near(line_of(&drawing, b).start, Point2::new(100.0, 0.0)));
        assert_eq!(
            line_of(&drawing, b).end,
            Point2::new(110.0, 60.0),
            "the other end is free"
        );
    }

    #[test]
    fn a_reshaped_polyline_carries_its_vertex_and_segment_constraints_by_place() {
        // #421: a polyline cut in two numbers its vertices and segments
        // afresh; what was on its last vertex and its last segment is the
        // second piece's, at the same places, and nothing moves.
        let mut drawing = Drawing::new();
        let p = Point2::new;
        let mut tx = drawing.transaction();
        let path = tx
            .insert(PolylineEntity::new(
                vec![p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0), p(30.0, 0.0)],
                false,
            ))
            .unwrap();
        let point = tx.insert(crate::PointEntity::new(p(30.0, 0.0))).unwrap();
        tx.commit();
        let mut tx = drawing.transaction();
        for constraint in [
            Constraint::geometric(
                Kind::Coincident,
                vec![at(path, Part::Vertex(3)), at(point, Part::Point)],
            ),
            Constraint::geometric(Kind::Horizontal, vec![at(path, Part::Segment(2))]),
            Constraint::geometric(Kind::Horizontal, vec![at(path, Part::Segment(0))]),
        ] {
            tx.add_constraint(constraint).unwrap();
        }
        assert_eq!(tx.commit().refused, None);

        let mut tx = drawing.transaction();
        let pieces = tx
            .reshape(
                path,
                PolylineEntity::new(vec![p(0.0, 0.0), p(10.0, 0.0), p(12.0, 0.0)], false).into(),
                vec![
                    PolylineEntity::new(vec![p(18.0, 0.0), p(20.0, 0.0), p(30.0, 0.0)], false)
                        .into(),
                ],
                &[],
            )
            .unwrap();
        assert_eq!(tx.commit().refused, None);
        let far = pieces[0];
        let references: Vec<Vec<Reference>> = drawing
            .constraints()
            .iter()
            .map(|(_, c)| c.references.clone())
            .collect();
        assert_eq!(
            references,
            vec![
                vec![at(far, Part::Vertex(2)), at(point, Part::Point)],
                vec![at(far, Part::Segment(1))],
                vec![at(path, Part::Segment(0))],
            ]
        );
        assert_eq!(
            drawing.entity(point),
            Some(&crate::PointEntity::new(p(30.0, 0.0)).into())
        );
        assert!(drawing.unsatisfied_constraints().is_empty());
    }

    #[test]
    fn a_signed_angle_on_a_member_joined_the_other_way_round_goes() {
        // #422: run the other way, the line's angle to another is turned
        // half round; its level holds either way and is carried.
        let mut drawing = Drawing::new();
        let p = Point2::new;
        let mut tx = drawing.transaction();
        let path = tx
            .insert(PolylineEntity::new(
                vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 50.0)],
                false,
            ))
            .unwrap();
        let member = tx
            .insert(LineEntity::new(p(0.0, 0.0), p(-50.0, 0.0)))
            .unwrap();
        let other = tx
            .insert(LineEntity::new(p(-50.0, 0.0), p(-50.0, 30.0)))
            .unwrap();
        tx.commit();
        let mut tx = drawing.transaction();
        tx.add_constraint(Constraint::geometric(
            Kind::Horizontal,
            vec![at(member, Part::Edge)],
        ))
        .unwrap();
        tx.add_constraint(Constraint::dimensional(
            "a1",
            Kind::Angle {
                value: -std::f64::consts::FRAC_PI_2,
            },
            vec![at(member, Part::Edge), at(other, Part::Edge)],
        ))
        .unwrap();
        tx.hold(member);
        assert_eq!(tx.commit().refused, None);
        let before = drawing.entity(other).cloned();

        let mut tx = drawing.transaction();
        tx.reshape(
            path,
            PolylineEntity::new(
                vec![p(-50.0, 0.0), p(0.0, 0.0), p(100.0, 0.0), p(100.0, 50.0)],
                false,
            )
            .into(),
            Vec::new(),
            &[member],
        )
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        let rows: Vec<(Kind, Vec<Reference>)> = drawing
            .constraints()
            .iter()
            .map(|(_, c)| (c.kind.clone(), c.references.clone()))
            .collect();
        assert_eq!(
            rows,
            vec![(Kind::Horizontal, vec![at(path, Part::Segment(0))])]
        );
        assert_eq!(drawing.entity(other).cloned(), before, "nothing moved");
    }

    #[test]
    fn an_entity_replaced_whole_is_held_whole() {
        // #420: a line d1 = 100 long scaled by 2 about its start. Its start
        // keeps its bits; replaced in part, it is free and slides to keep
        // d1; replaced whole, it is held and the edit is refused.
        let measured = || {
            let mut drawing = Drawing::new();
            let a = add(
                &mut drawing,
                LineEntity::new(Point2::ORIGIN, Point2::new(100.0, 0.0)),
            );
            let mut tx = drawing.transaction();
            tx.add_constraint(Constraint::dimensional(
                "d1",
                Kind::Distance {
                    axis: Axis::Horizontal,
                    value: 100.0,
                },
                vec![at(a, Part::Start), at(a, Part::End)],
            ))
            .unwrap();
            assert_eq!(tx.commit().refused, None);
            (drawing, a)
        };
        let scaled = LineEntity::new(Point2::ORIGIN, Point2::new(200.0, 0.0));

        let (mut drawing, a) = measured();
        let mut tx = drawing.transaction();
        tx.replace(a, scaled).unwrap();
        assert_eq!(tx.commit().refused, None);
        assert!(near(line_of(&drawing, a).start, Point2::new(100.0, 0.0)));
        assert_eq!(line_of(&drawing, a).end, Point2::new(200.0, 0.0));

        let (mut drawing, a) = measured();
        let revision = drawing.revision();
        let mut tx = drawing.transaction();
        tx.replace_whole(a, scaled).unwrap();
        assert!(tx.commit().refused.is_some());
        assert_eq!(drawing.revision(), revision);
        assert_eq!(line_of(&drawing, a).start, Point2::ORIGIN);
    }

    #[test]
    fn a_circle_already_that_small_does_not_refuse_an_edit_of_its_part() {
        // #424: only what a solve flattens is held and refused; a circle a
        // file brought in at radius 5e-10 is not the edit's doing.
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let line = tx
            .insert(LineEntity::new(Point2::ORIGIN, Point2::new(10.0, 0.0)))
            .unwrap();
        let tiny = tx
            .insert(crate::CircleEntity::new(Point2::ORIGIN, 5e-10))
            .unwrap();
        tx.add_constraint(Constraint::geometric(
            Kind::Coincident,
            vec![at(line, Part::Start), at(tiny, Part::Center)],
        ))
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        let mut tx = drawing.transaction();
        tx.replace(
            line,
            LineEntity::new(Point2::ORIGIN, Point2::new(10.0, 5.0)),
        )
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        assert_eq!(line_of(&drawing, line).end, Point2::new(10.0, 5.0));
    }

    #[test]
    fn a_long_chain_that_closes_on_a_side_is_a_collapse_near_and_far() {
        // #559: each coincidence may be a tolerance out, so thirty-one
        // leave the ends of the side they close on more than one apart:
        // 7e-9 near the origin, 2e-7 ten million out.
        for off in [0.0, 1e7] {
            let p = |x: f64, y: f64| Point2::new(off + x, off + y);
            let mut drawing = Drawing::new();
            let side = add(&mut drawing, LineEntity::new(p(0.0, 0.0), p(50.0, 20.0)));
            let links: Vec<EntityId> = (0..30)
                .map(|i| {
                    let i = f64::from(i);
                    let link = LineEntity::new(p(i * 3.0, 40.0), p(i * 7.0, -30.0));
                    add(&mut drawing, link)
                })
                .collect();
            let revision = drawing.revision();
            let mut tx = drawing.transaction();
            let mut last = at(side, Part::Start);
            for next in links
                .iter()
                .map(|&link| at(link, Part::Start))
                .chain([at(side, Part::End)])
            {
                tx.add_constraint(Constraint::geometric(Kind::Coincident, vec![last, next]))
                    .unwrap();
                last = next;
            }
            assert_eq!(
                tx.commit().refused.as_deref(),
                Some("The edit would leave a line with no length."),
                "at {off}"
            );
            assert_eq!(drawing.revision(), revision);
        }
    }

    #[test]
    fn a_side_already_with_no_length_does_not_refuse_an_edit_of_its_part() {
        // #559: a drawing saved before the rule may hold one; it is not the
        // edit's doing.
        let mut drawing = Drawing::new();
        let p = Point2::new;
        let mut tx = drawing.transaction();
        let path = tx
            .insert(PolylineEntity::new(
                vec![p(0.0, 0.0), p(25.0, 0.0), p(25.0, 0.0), p(50.0, 50.0)],
                false,
            ))
            .unwrap();
        for kind in [Kind::Horizontal, Kind::Vertical] {
            tx.add_constraint(Constraint::geometric(
                kind,
                vec![at(path, Part::Segment(1))],
            ))
            .unwrap();
        }
        assert_eq!(tx.commit().refused, None);
        let moved = PolylineEntity::new(
            vec![p(0.0, 0.0), p(25.0, 0.0), p(25.0, 0.0), p(60.0, 40.0)],
            false,
        );
        let mut tx = drawing.transaction();
        tx.replace(path, moved.clone()).unwrap();
        assert_eq!(tx.commit().refused, None);
        assert_eq!(drawing.entity(path), Some(&moved.into()));
    }

    #[test]
    fn an_edit_that_would_drag_a_side_to_nothing_is_refused_in_the_preview_too() {
        // #559: an upright with its top fixed, its foot dragged up to it by
        // the line it is joined to.
        let mut drawing = Drawing::new();
        let foot = Point2::new(100.0, 0.0);
        let top = Point2::new(100.0, 50.0);
        let a = add(&mut drawing, LineEntity::new(Point2::ORIGIN, foot));
        let b = add(&mut drawing, LineEntity::new(foot, top));
        let mut tx = drawing.transaction();
        for constraint in [
            Constraint::geometric(Kind::Coincident, vec![at(a, Part::End), at(b, Part::Start)]),
            Constraint::geometric(Kind::Fix { at: top }, vec![at(b, Part::End)]),
        ] {
            tx.add_constraint(constraint).unwrap();
        }
        assert_eq!(tx.commit().refused, None);
        let why = "The edit would leave a line with no length.";
        let dragged = LineEntity::new(Point2::ORIGIN, top);
        assert_eq!(
            drawing.settled_with(&[(a, dragged.into())], &[]).err(),
            Some(why.to_owned())
        );
        let mut tx = drawing.transaction();
        tx.replace(a, dragged).unwrap();
        assert_eq!(tx.commit().refused.as_deref(), Some(why));
        assert_eq!(line_of(&drawing, b), LineEntity::new(foot, top));
    }

    #[test]
    fn a_dimension_follows_its_points_through_a_renamed_part() {
        // #426: a vertex inserted before the one measured renames it
        // Vertex(2); read as it was against the drawing as it was, the
        // point did not move, and neither does the dimension.
        let mut drawing = Drawing::new();
        let p = Point2::new;
        let mut tx = drawing.transaction();
        let path = tx
            .insert(PolylineEntity::new(
                vec![p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0)],
                false,
            ))
            .unwrap();
        let point = tx.insert(crate::PointEntity::new(p(10.0, -20.0))).unwrap();
        let mut d1 = Constraint::dimensional(
            "d1",
            Kind::Distance {
                axis: Axis::Aligned,
                value: 20.0,
            },
            vec![at(path, Part::Vertex(1)), at(point, Part::Point)],
        );
        d1.place = Some(p(20.0, -10.0));
        let id = tx.add_constraint(d1.clone()).unwrap();
        assert_eq!(tx.commit().refused, None);

        let mut tx = drawing.transaction();
        tx.replace(
            path,
            PolylineEntity::new(
                vec![p(0.0, 0.0), p(5.0, 5.0), p(10.0, 0.0), p(20.0, 0.0)],
                false,
            ),
        )
        .unwrap();
        tx.replace_constraint(
            id,
            Constraint {
                references: vec![at(path, Part::Vertex(2)), at(point, Part::Point)],
                ..d1
            },
        )
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        assert_eq!(
            drawing.constraints().get(id).unwrap().place,
            Some(p(20.0, -10.0))
        );
    }

    #[test]
    fn a_dimension_given_a_new_value_moves_what_it_measures() {
        let (mut drawing, a, b) = corner();
        let d1 = drawing.constraints().find("d1").unwrap();
        let mut wider = drawing.constraints().get(d1).unwrap().clone();
        wider.kind = wider.kind.with_value(140.0);
        let mut tx = drawing.transaction();
        tx.replace_constraint(d1, wider).unwrap();
        tx.commit();
        assert!(near(line_of(&drawing, a).end, Point2::new(140.0, 0.0)));
        // The vertical line came along, its corner and its plumb kept.
        let b_line = line_of(&drawing, b);
        assert!(near(b_line.start, Point2::new(140.0, 0.0)));
        assert!((b_line.end.x - 140.0).abs() < 1e-7);
    }

    #[test]
    fn an_edit_moves_the_rest_of_its_part_and_one_that_breaks_it_is_refused() {
        let (mut drawing, a, b) = corner();
        // The second line's top dragged higher: nothing holds its height,
        // and its foot is the first line's end, which d1 and the fix keep.
        let mut tx = drawing.transaction();
        tx.replace(
            b,
            LineEntity::new(Point2::new(100.0, 0.0), Point2::new(100.0, 80.0)),
        )
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        assert_eq!(line_of(&drawing, b).end, Point2::new(100.0, 80.0));

        // The first line's end pulled to 120: d1 says 100, and the start
        // is fixed. Refused, and nothing changes.
        let revision = drawing.revision();
        let mut tx = drawing.transaction();
        tx.replace(a, LineEntity::new(Point2::ORIGIN, Point2::new(120.0, 0.0)))
            .unwrap();
        let report = tx.commit();
        assert_eq!(
            report.refused.as_deref(),
            Some("The edit would break d1 = 100.0000 and the fix constraint.")
        );
        assert_eq!(drawing.revision(), revision);
        assert_eq!(line_of(&drawing, a).end, Point2::new(100.0, 0.0));
        assert_eq!(
            drawing.take_refusals(),
            ["The edit would break d1 = 100.0000 and the fix constraint."]
        );
        assert!(drawing.take_refusals().is_empty());

        // Moving both lines together breaks nothing but the fix: refused.
        let up = cad_core::Vec2::new(0.0, 5.0);
        let lines = [line_of(&drawing, a), line_of(&drawing, b)];
        let mut tx = drawing.transaction();
        for (id, line) in [a, b].into_iter().zip(lines) {
            tx.replace(id, LineEntity::new(line.start + up, line.end + up))
                .unwrap();
        }
        assert!(tx.commit().refused.is_some_and(|why| why.contains("fix")));
    }

    #[test]
    fn arcs_keep_their_ends_on_their_circle_and_polylines_their_bulges() {
        let mut drawing = Drawing::new();
        let mut tx = drawing.transaction();
        let arc = tx
            .insert(ArcEntity::new(
                Point2::ORIGIN,
                10.0,
                0.0,
                std::f64::consts::FRAC_PI_2,
            ))
            .unwrap();
        let polyline = tx
            .insert(PolylineEntity::with_bulges(
                vec![
                    Point2::new(0.0, 50.0),
                    Point2::new(40.0, 53.0),
                    Point2::new(80.0, 53.0),
                ],
                vec![0.0, 0.5, 0.0],
                false,
            ))
            .unwrap();
        tx.commit();
        let mut tx = drawing.transaction();
        tx.add_constraint(Constraint::dimensional(
            "r",
            Kind::Radius { value: 15.0 },
            vec![at(arc, Part::Edge)],
        ))
        .unwrap();
        tx.add_constraint(Constraint::geometric(
            Kind::Horizontal,
            vec![at(polyline, Part::Segment(0))],
        ))
        .unwrap();
        assert_eq!(tx.commit().refused, None);
        let Some(Entity::Arc(arc)) = drawing.entity(arc) else {
            panic!()
        };
        assert!((arc.radius - 15.0).abs() < 1e-9);
        assert!(arc.center.distance_to(Point2::ORIGIN) < 10.0, "{arc:?}");
        let Some(Entity::Polyline(polyline)) = drawing.entity(polyline) else {
            panic!()
        };
        assert!((polyline.vertices[0].y - polyline.vertices[1].y).abs() < 1e-9);
        assert_eq!(polyline.bulges().collect::<Vec<_>>(), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn an_unconstrained_drawing_is_not_touched() {
        let mut drawing = Drawing::new();
        let a = add(
            &mut drawing,
            LineEntity::new(Point2::ORIGIN, Point2::new(1.0, 1.0)),
        );
        let mut tx = drawing.transaction();
        tx.replace(a, LineEntity::new(Point2::ORIGIN, Point2::new(2.0, 3.0)))
            .unwrap();
        let report = tx.commit();
        assert_eq!(report.refused, None);
        assert_eq!(report.replaced, [a]);
        assert_eq!(line_of(&drawing, a).end, Point2::new(2.0, 3.0));
    }
}
