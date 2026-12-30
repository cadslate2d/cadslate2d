//! A proposal (ADR-0037, #254): an intent document run against a copy of
//! the drawing, shown by the overlay as what it would add, change, and
//! remove, and applied to the drawing only on Accept — as one undo — or
//! dropped on Reject. The drawing and its revision are untouched until
//! then, as transient edits never touch the document.

use std::collections::BTreeSet;

use cad_core::EntityId;
use cad_document::{Entity, ImageDef, ImageDefId, Revision};
use cad_intent::{Intent, Operation};

use crate::difference::{Difference, Tally};
use crate::intent::{Ran, RunError};
use crate::log::sentence;
use crate::{Dirty, OverlayItem, Session};

/// What an intent would do to the drawing, held by the session until the
/// user decides.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub intent: Intent,
    /// The picture its request came with (#529): Accept lays it as the
    /// proposal did.
    pub picture: Option<ImageDef>,
    /// The pictures it adds to the drawing, by the definition its images
    /// show them by: the overlay draws them before the drawing holds them.
    pub pictures: Vec<(ImageDefId, ImageDef)>,
    /// Objects the intent makes, as they would be.
    pub added: Vec<(EntityId, Entity)>,
    /// Objects it changes: as they are, and as they would be.
    pub changed: Vec<(EntityId, Entity, Entity)>,
    /// Objects it removes, as they are.
    pub removed: Vec<(EntityId, Entity)>,
    /// The layouts it makes, by name: a composed sheet's (#358), on paper
    /// the overlay of the space shown does not draw.
    pub layouts: Vec<String>,
    /// What else it does: to the tables, the constraints, the settings, and
    /// the objects of other spaces, which the overlay does not draw (#618).
    pub besides: Difference,
    /// What ran, or what stopped it. A run that stopped is still a
    /// proposal: what ran before the stop is what it would do.
    pub outcome: Result<Vec<Ran>, RunError>,
    /// The drawing's revision it was computed against. Once the drawing
    /// has changed — an edit, U, REDO — it describes another drawing, and
    /// is no longer offered (#433).
    pub revision: Revision,
    /// The session's space epoch it was computed in: shown, and run, in
    /// that space only (#433).
    pub space_epoch: u64,
    /// The view, selection, aids, and settings it was computed with, which
    /// Accept runs it with again: a pick is a click in that view, "the
    /// selection" that selection (#433).
    pub context: crate::session::RunContext,
}

impl Proposal {
    /// Whether it was computed against the session as it is now: the same
    /// drawing, in the same space.
    fn current(&self, session: &Session) -> bool {
        self.revision == session.drawing().revision() && self.space_epoch == session.space_epoch()
    }
}

/// The proposal as the panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalSummary {
    /// One line: what it adds, changes, and removes, of the objects shown
    /// and of everything else. "Changes nothing" is said of a proposal that
    /// leaves the drawing as it is, and of no other (#618).
    pub headline: String,
    /// Of the objects of the space shown, and so the next two.
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    /// One line per operation: its command, and what the log said.
    pub operations: Vec<String>,
    /// Whether it lays the request's picture under the drawing, which is
    /// only roughly placed (ADR-0042 §7).
    pub underlay: bool,
    /// What stopped the run, if anything.
    pub error: Option<String>,
}

/// What Accept did (#589).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub dirty: Dirty,
    /// Why nothing was applied, as the log says it; none when the proposal
    /// was.
    pub refused: Option<String>,
}

impl Proposal {
    /// What it adds, changes, and removes, in words.
    pub fn summary(&self) -> ProposalSummary {
        let objects = Tally {
            names: ["object", "objects"],
            added: self.added.len(),
            changed: self.changed.len(),
            removed: self.removed.len(),
        };
        let counted = |of: fn(&Tally) -> usize| -> Vec<String> {
            std::iter::once(&objects)
                .chain(&self.besides.tallies)
                .filter_map(|tally| {
                    let [one, many] = tally.names;
                    match of(tally) {
                        0 => None,
                        1 => Some(format!("1 {one}")),
                        n => Some(format!("{n} {many}")),
                    }
                })
                .collect()
        };
        let mut changes = counted(|tally| tally.changed);
        changes.extend(self.besides.settings.iter().map(ToString::to_string));
        let parts: Vec<String> = [
            ("adds", counted(|tally| tally.added)),
            ("changes", changes),
            ("removes", counted(|tally| tally.removed)),
        ]
        .into_iter()
        .filter_map(|(verb, what)| Some(format!("{verb} {}", listed(&what)?)))
        .collect();
        let mut clauses = Vec::new();
        if !parts.is_empty() {
            clauses.push(parts.join(", "));
        }
        // A dimension style's scale resizes every dimension it draws.
        match self.besides.redrawn {
            0 => {}
            1 => clauses.push("redraws 1 object".to_owned()),
            n => clauses.push(format!("redraws {n} objects")),
        }
        // A layout made, said: it is not on the canvas shown (#358).
        if !self.layouts.is_empty() {
            clauses.push(format!("lays it out as {}", self.layouts.join(", ")));
        }
        let mut headline = if clauses.is_empty() {
            "changes nothing".to_owned()
        } else {
            clauses.join("; ")
        };
        if let Some(first) = headline.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        // What was passed over is said where it is seen first (#358).
        let skipped = self
            .outcome
            .as_ref()
            .map_or(0, |ran| ran.iter().filter(|r| r.skipped.is_some()).count());
        match skipped {
            0 => {}
            1 => headline.push_str("; 1 hatch skipped"),
            n => headline.push_str(&format!("; {n} hatches skipped")),
        }
        let operations = match &self.outcome {
            Ok(ran) => ran.iter().map(describe_ran).collect(),
            Err(_) => Vec::new(),
        };
        ProposalSummary {
            headline,
            added: self.added.len(),
            changed: self.changed.len(),
            removed: self.removed.len(),
            operations,
            underlay: self
                .intent
                .operations
                .iter()
                .any(|op| matches!(op, Operation::Underlay { .. })),
            error: self.outcome.as_ref().err().map(ToString::to_string),
        }
    }

    /// What the overlay draws: what would be there in the proposal's
    /// style, what would go in the removal's.
    pub fn overlay(&self, out: &mut Vec<OverlayItem>) {
        for (_, entity) in &self.added {
            out.push(OverlayItem::ProposalAdded(entity.clone()));
        }
        for (_, before, after) in &self.changed {
            out.push(OverlayItem::ProposalRemoved(before.clone()));
            out.push(OverlayItem::ProposalAdded(after.clone()));
        }
        for (_, entity) in &self.removed {
            out.push(OverlayItem::ProposalRemoved(entity.clone()));
        }
    }
}

/// `a`, `a and b`, `a, b, and c`; none of nothing.
fn listed(items: &[String]) -> Option<String> {
    match items {
        [] => None,
        [one] => Some(one.clone()),
        [one, other] => Some(format!("{one} and {other}")),
        [most @ .., last] => Some(format!("{}, and {last}", most.join(", "))),
    }
}

/// `CIRCLE: Imported …`: the command, and the last line the log has of
/// it beyond the echoes of its answers, when there is one.
fn describe_ran(ran: &Ran) -> String {
    if let Some(why) = &ran.skipped {
        return format!("{}: skipped, {why}", ran.command);
    }
    let said = ran
        .log
        .iter()
        .rev()
        .find(|line| !line.starts_with("Command: ") && !line.contains(':'))
        .cloned();
    match said {
        Some(said) => format!("{}: {said}", ran.command),
        None => ran.command.to_owned(),
    }
}

impl Session {
    /// Runs `intent` against a copy of the drawing and keeps the result as
    /// the proposal, replacing any before it. The drawing and its revision
    /// are untouched; the overlay shows what would change.
    pub fn propose(&mut self, intent: Intent) -> Dirty {
        self.propose_with(intent, None)
    }

    /// [`propose`](Self::propose) for a request that came with `picture`,
    /// which an `underlay` lays under the drawing (#529).
    pub fn propose_with(&mut self, intent: Intent, picture: Option<ImageDef>) -> Dirty {
        let mut scratch = self.scratch();
        let outcome = scratch.run_intent_with(&intent, picture.as_ref());
        let before = self.drawing();
        let after = scratch.drawing();
        let mut added = Vec::new();
        let mut changed = Vec::new();
        // What is shown is the space the session is in: what the proposal
        // puts on another — a sheet's viewport, on its layout's paper — is
        // said, not drawn over this one (#358).
        let space = self.space();
        let here = |drawing: &cad_document::Drawing, id: EntityId| {
            drawing.record(id).is_some_and(|r| r.space == space)
        };
        let layouts: Vec<String> = after
            .layouts()
            .iter()
            .map(|(_, l)| l.name.clone())
            .filter(|name| before.layouts().find(name).is_none())
            .collect();
        let pictures: Vec<(ImageDefId, ImageDef)> = after
            .image_defs()
            .iter()
            .filter(|(id, _)| before.image_defs().get(*id).is_none())
            .map(|(id, def)| (id, def.clone()))
            .collect();
        for (id, entity) in after.entities().filter(|(id, _)| here(after, *id)) {
            match before.entity(id) {
                None => added.push((id, entity.clone())),
                // The record whole: its layer and its place in the drawing
                // order too.
                Some(was) if before.record(id) != after.record(id) => {
                    changed.push((id, was.clone(), entity.clone()));
                }
                Some(_) => {}
            }
        }
        let removed: Vec<(EntityId, Entity)> = before
            .entities()
            .filter(|(id, _)| here(before, *id) && after.entity(*id).is_none())
            .map(|(id, entity)| (id, entity.clone()))
            .collect();
        let touched: BTreeSet<EntityId> = added
            .iter()
            .map(|(id, _)| *id)
            .chain(changed.iter().map(|(id, _, _)| *id))
            .collect();
        let besides = Difference::between(before, after, space, &touched);
        // Where the proposal is: what it adds and what it changes as they
        // would be, what it removes as it was.
        let reach = added
            .iter()
            .map(|(_, e)| e)
            .chain(changed.iter().map(|(_, _, now)| now))
            .filter(|e| !e.is_unbounded())
            .map(|e| e.bounds(after.tables()))
            .chain(
                removed
                    .iter()
                    .filter(|(_, e)| !e.is_unbounded())
                    .map(|(_, e)| e.bounds(before.tables())),
            )
            .reduce(|a, b| a.union(&b));
        let revision = before.revision();
        let space_epoch = self.space_epoch();
        let context = self.run_context();
        self.set_proposal(Some(Proposal {
            intent,
            picture,
            pictures,
            added,
            changed,
            removed,
            layouts,
            besides,
            outcome,
            revision,
            space_epoch,
            context,
        }));
        // A proposal is judged by seeing it: one not wholly in view is
        // brought into it, as ZOOM Extents would, the view it left kept
        // for ZOOM Previous (#358). One in view leaves the view alone.
        let moved = reach.map_or(Dirty::NONE, |reach| self.bring_into_view(&reach));
        Dirty::OVERLAY | Dirty::UI | moved
    }

    /// Keeps a document that could not be read, for `reason`, as a proposal
    /// stopped before anything ran, in place of any before it: the panel
    /// learns why from its summary as from any other stop (#588), and the
    /// log says it.
    pub fn refuse_proposal(&mut self, reason: impl Into<String>) -> Dirty {
        let error = RunError::NotValid {
            reason: reason.into(),
        };
        let said = sentence(&error.to_string());
        self.set_proposal(Some(Proposal {
            intent: Intent {
                version: cad_intent::VERSION,
                units: None,
                operations: Vec::new(),
            },
            picture: None,
            pictures: Vec::new(),
            added: Vec::new(),
            changed: Vec::new(),
            removed: Vec::new(),
            layouts: Vec::new(),
            besides: Difference::default(),
            outcome: Err(error),
            revision: self.drawing().revision(),
            space_epoch: self.space_epoch(),
            context: self.run_context(),
        }));
        Dirty::OVERLAY | self.notify(said)
    }

    /// The proposal, if one is waiting for the drawing and the space it
    /// was computed against: one the session has moved on from — an edit,
    /// U, REDO, another space — is not offered (#433).
    pub fn proposal(&self) -> Option<&Proposal> {
        self.proposal_ref()
            .as_ref()
            .filter(|proposal| proposal.current(self))
    }

    /// Applies the proposal to the drawing as one undo step, running its
    /// intent again on the drawing itself — the same commands, the same
    /// answers, the same IDs — and drops it. Nothing happens without one.
    /// Whoever asked is told when it was not applied, and why (#589).
    pub fn accept_proposal(&mut self) -> Accepted {
        let Some(proposal) = self.take_proposal() else {
            return Accepted {
                dirty: Dirty::NONE,
                refused: Some("There is no proposal to accept.".to_owned()),
            };
        };
        // Computed against another drawing: what it showed is not what it
        // would do now, so it is not run (#433).
        if !proposal.current(self) {
            return self.proposal_refused(
                Dirty::OVERLAY,
                "The drawing or the space has changed since the proposal: ask again.".to_owned(),
            );
        }
        // One that could not be read has nothing to run (#588).
        if let Err(error @ RunError::NotValid { .. }) = &proposal.outcome {
            let why = format!("Proposal not applied, nothing changed: {error}.");
            return self.proposal_refused(Dirty::OVERLAY, why);
        }
        // A command still asking is ended first, outside the proposal's
        // group: what it already made is its own undo step, not part of
        // the proposal's (#371).
        let cancelled = if self.command_active() {
            self.cancel_active()
        } else {
            Dirty::NONE
        };
        self.begin_undo_group();
        // With the view, selection, aids, and settings it was shown with:
        // a pick is the same click, "the selection" the same objects.
        let outcome = self.with_run_context(&proposal.context, |session| {
            session.run_intent_with(&proposal.intent, proposal.picture.as_ref())
        });
        // Run again on the same drawing, the intent does what it showed. A
        // stop it did not show is not committed in part: the group is taken
        // back whole (#433). One it showed is what was accepted.
        let unforeseen = outcome.is_err() && proposal.outcome.is_ok();
        if unforeseen {
            self.roll_back_undo_group();
        }
        self.end_undo_group();
        let dirty = Dirty::SCENE | Dirty::OVERLAY | Dirty::UI | cancelled;
        let said = match outcome {
            Ok(_) => "Proposal accepted.".to_owned(),
            Err(error) if unforeseen => {
                return self.proposal_refused(
                    dirty,
                    format!("Proposal not applied, nothing changed: {error}."),
                );
            }
            Err(error) => format!("Proposal stopped: {error}."),
        };
        Accepted {
            dirty: dirty | self.notify(said),
            refused: None,
        }
    }

    /// A proposal not applied, for `why`: said in the log, and to whoever
    /// asked.
    fn proposal_refused(&mut self, dirty: Dirty, why: String) -> Accepted {
        Accepted {
            dirty: dirty | self.notify(why.clone()),
            refused: Some(why),
        }
    }

    /// Drops the proposal; the drawing was never touched.
    pub fn reject_proposal(&mut self) -> Dirty {
        if self.take_proposal().is_none() {
            return Dirty::NONE;
        }
        Dirty::OVERLAY | Dirty::UI
    }
}
