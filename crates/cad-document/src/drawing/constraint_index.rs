//! Where a transaction finds constraints: by the entity they refer to and
//! by their name, as they will be once it commits.
//!
//! A transaction asks this of every entity it changes and of every
//! constraint it adds, and one may do so for thousands: read through all
//! the rows each time, a pattern of a thousand holes took seconds (#622).

use std::collections::{BTreeSet, HashMap};

use cad_core::EntityId;

use crate::constraint::{Constraint, ConstraintId};
use crate::table::TableChange;

/// The rows by what they refer to and by name. No set is empty, so two
/// indexes of the same rows are equal.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ConstraintIndex {
    on: HashMap<EntityId, BTreeSet<ConstraintId>>,
    /// By name in lower case: case does not tell two names apart.
    names: HashMap<String, BTreeSet<ConstraintId>>,
}

impl ConstraintIndex {
    pub(super) fn of<'a>(rows: impl Iterator<Item = (ConstraintId, &'a Constraint)>) -> Self {
        let mut index = Self::default();
        for (id, row) in rows {
            index.add(id, row);
        }
        index
    }

    fn add(&mut self, id: ConstraintId, row: &Constraint) {
        for reference in &row.references {
            self.on.entry(reference.entity).or_default().insert(id);
        }
        let name = row.name.to_lowercase();
        self.names.entry(name).or_default().insert(id);
    }

    fn remove(&mut self, id: ConstraintId, row: &Constraint) {
        for reference in &row.references {
            if let Some(ids) = self.on.get_mut(&reference.entity) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.on.remove(&reference.entity);
                }
            }
        }
        let name = row.name.to_lowercase();
        if let Some(ids) = self.names.get_mut(&name) {
            ids.remove(&id);
            if ids.is_empty() {
                self.names.remove(&name);
            }
        }
    }

    /// Follows a change of one row.
    pub(super) fn apply(&mut self, change: &TableChange<Constraint>) {
        match change {
            TableChange::Insert { id, row } => self.add(*id, row),
            TableChange::Remove { id, row } => self.remove(*id, row),
            TableChange::Replace { id, before, after } => {
                self.remove(*id, before);
                self.add(*id, after);
            }
        }
    }

    /// The constraints that refer to `entity`, in ID order.
    pub(super) fn on(&self, entity: EntityId) -> impl Iterator<Item = ConstraintId> + '_ {
        self.on.get(&entity).into_iter().flatten().copied()
    }

    /// The constraints of this name, whatever its case, in ID order.
    pub(super) fn named(&self, name: &str) -> impl Iterator<Item = ConstraintId> + '_ {
        self.names
            .get(&name.to_lowercase())
            .into_iter()
            .flatten()
            .copied()
    }
}
