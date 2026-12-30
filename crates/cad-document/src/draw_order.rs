//! The drawing order (#226, ADR-0032): which objects are painted over
//! which.
//!
//! Every record is in a tier, an `i16`. An object of a higher tier is
//! painted over one of a lower; within a tier, areas (a solid hatch, a
//! wipeout, a wide polyline) are beneath strokes, and of two areas, or two
//! strokes, the later made is over the earlier. That is the order the
//! screen draws in — areas write depth and strokes only test it — and the
//! order a page is painted in. A file keeps an order as a sequence (DXF
//! `SORTENTSTABLE`): [`paint_key`] turns tiers into one, [`tiers_of`] one
//! into tiers.
//!
//! A block's objects are painted in its definition's order, which one tier
//! cannot say of an area over a stroke. So a reference's parts lie in
//! levels of its tier ([`levels_beneath`], #632): a level is painted as a
//! tier is, over the levels before it, and all but the last are beneath
//! everything else in the tier.

use std::collections::BTreeMap;

use cad_core::EntityId;

/// How many levels a reference's parts may lie in: the screen divides the
/// depth between two tiers into as many (ADR-0032 §8), and the page paints
/// the same ones.
pub const LEVELS_PER_TIER: usize = 64;

/// What an object is painted as, for the tier it needs, first beneath.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Painted {
    /// An area alone: beneath every stroke of its tier.
    Area,
    /// A reference to a block that covers what is beneath it
    /// ([`crate::BlockTable::painted`]): an area to what it is painted
    /// over, and strokes to what is painted over it. Its own strokes lie
    /// over the areas of its tier, so it comes after them, and beneath
    /// every other stroke.
    Both,
    /// Strokes, or a block's areas beneath its strokes.
    Strokes,
}

/// Where an object is painted: sorting by this is painting in the drawing
/// order, first beneath, one whole object after another. It agrees with
/// [`tiers_of`], which reads the sequence back.
pub fn paint_key(id: EntityId, order: i16, painted: Painted) -> (i16, Painted, EntityId) {
    (order, painted, id)
}

/// The tiers that paint objects in the sequence given — each an ID and
/// what it is painted as — as nearly as tiers can: the fewest, from 0 up.
/// A new tier begins where an object must be over one the tiers would
/// put above it: an area after a stroke, an object made before the last of
/// its kind in the tier, or a reference that covers what is beneath it
/// after anything. Past `i16::MAX` tiers, the rest share the last.
pub fn tiers_of(painted: &[(EntityId, Painted)]) -> Vec<i16> {
    let mut tier: i16 = 0;
    let mut latest_area: Option<EntityId> = None;
    let mut latest_stroke: Option<EntityId> = None;
    painted
        .iter()
        .map(|&(id, kind)| {
            let after = |latest: Option<EntityId>| latest.is_some_and(|latest| id < latest);
            let opens = match kind {
                Painted::Area => latest_stroke.is_some() || after(latest_area),
                Painted::Strokes => after(latest_stroke),
                Painted::Both => latest_area.is_some() || latest_stroke.is_some(),
            };
            if opens && tier < i16::MAX {
                tier += 1;
                latest_area = None;
                latest_stroke = None;
            }
            if kind != Painted::Strokes {
                latest_area = Some(id);
            }
            if kind != Painted::Area {
                latest_stroke = Some(id);
            }
            tier
        })
        .collect()
}

/// The tiers, from 0 up, that paint objects made one after another in the
/// order they are made: a definition's, as objects of a drawing.
pub fn tiers_in_turn(painted: impl IntoIterator<Item = Painted>) -> Vec<i16> {
    let numbered: Vec<(EntityId, Painted)> = (1..).map(EntityId::from_raw).zip(painted).collect();
    tiers_of(&numbered)
}

/// The level of each part of a reference in its tier (#632), the parts in
/// the order they are painted and whether each is an area: how many levels
/// it lies beneath the last. A level holds areas and then the strokes over
/// them, so an area after a stroke begins the next. Past
/// [`LEVELS_PER_TIER`], the rest share the lowest.
pub fn levels_beneath(areas: impl IntoIterator<Item = bool>) -> Vec<u8> {
    let mut level: usize = 0;
    let mut stroked = false;
    let levels: Vec<usize> = areas
        .into_iter()
        .map(|area| {
            if area && stroked {
                level += 1;
                stroked = false;
            }
            stroked |= !area;
            level
        })
        .collect();
    levels
        .into_iter()
        .map(|of_part| (level - of_part).min(LEVELS_PER_TIER - 1) as u8)
        .collect()
}

/// The tiers of objects put over others, given the tiers they had: the same
/// order among them, a tier apart, the lowest at `from`. Past `i16::MAX`,
/// the rest share the last.
pub fn stacked(tiers: &[i16], from: i16) -> Vec<i16> {
    let mut used = tiers.to_vec();
    used.sort_unstable();
    used.dedup();
    tiers
        .iter()
        .map(|tier| {
            let rank = used.binary_search(tier).expect("a tier in use");
            i16::try_from(i64::from(from) + rank as i64).unwrap_or(i16::MAX)
        })
        .collect()
}

/// Where `DRAWORDER` puts what it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Over everything else.
    Front,
    /// Beneath everything else.
    Back,
    /// Just over the highest tier of these reference objects, beneath what
    /// was over them.
    Above(i16),
    /// Just beneath the lowest tier of the reference objects.
    Under(i16),
}

/// The new tier of every object that moves when `chosen` goes to
/// `placement`, among `all` — every record with its tier. What is chosen
/// keeps its own order, in as many tiers as it had; for `Above` and
/// `Under`, what lay beyond the reference moves on to make room when it
/// must. When the tiers would run out, every object is renumbered, from
/// the middle of the range. Nothing moves when nothing would change.
pub fn reordered(
    all: &[(EntityId, i16)],
    chosen: &std::collections::HashSet<EntityId>,
    placement: Placement,
) -> Vec<(EntityId, i16)> {
    let mut tiers: Vec<i16> = all
        .iter()
        .filter(|(id, _)| chosen.contains(id))
        .map(|(_, tier)| *tier)
        .collect();
    tiers.sort_unstable();
    tiers.dedup();
    let others = || all.iter().filter(|(id, _)| !chosen.contains(id));
    let (Some(first), Some(last)) = (tiers.first().copied(), tiers.last().copied()) else {
        return Vec::new();
    };
    let span = tiers.len() as i32;
    let rank = |tier: i16| tiers.binary_search(&tier).expect("a chosen tier") as i32;
    // Where the chosen tiers start, and how far the others beyond `at`
    // move — up for a positive shift, down for a negative.
    let (start, at, shift): (i32, i32, i32) = match placement {
        Placement::Front => {
            let Some(top) = others().map(|(_, tier)| *tier).max() else {
                return Vec::new();
            };
            if first > top {
                return Vec::new();
            }
            (i32::from(top) + 1, 0, 0)
        }
        Placement::Back => {
            let Some(bottom) = others().map(|(_, tier)| *tier).min() else {
                return Vec::new();
            };
            if last < bottom {
                return Vec::new();
            }
            (i32::from(bottom) - span, 0, 0)
        }
        Placement::Above(reference) => {
            let reference = i32::from(reference);
            let crowded = others().any(|(_, tier)| {
                let tier = i32::from(*tier);
                tier > reference && tier <= reference + span
            });
            (reference + 1, reference, if crowded { span } else { 0 })
        }
        Placement::Under(reference) => {
            let reference = i32::from(reference);
            let crowded = others().any(|(_, tier)| {
                let tier = i32::from(*tier);
                tier < reference && tier >= reference - span
            });
            (reference - span, reference, if crowded { -span } else { 0 })
        }
    };
    let wanted: Vec<(EntityId, i16, i32)> = all
        .iter()
        .map(|&(id, tier)| {
            let now = i32::from(tier);
            let then = if chosen.contains(&id) {
                start + rank(tier)
            } else if (shift > 0 && now > at) || (shift < 0 && now < at) {
                now + shift
            } else {
                now
            };
            (id, tier, then)
        })
        .collect();
    let fitted = fitted(wanted.iter().map(|(_, _, then)| *then).collect());
    wanted
        .into_iter()
        .map(|(id, now, then)| (id, now, fitted(then)))
        .filter(|(_, now, then)| now != then)
        .map(|(id, _, then)| (id, then))
        .collect()
}

/// The tier for each of `wanted`: itself, or where the tiers would run out,
/// the same order renumbered, every tier one apart, about zero.
fn fitted(mut wanted: Vec<i32>) -> impl Fn(i32) -> i16 {
    wanted.sort_unstable();
    wanted.dedup();
    let fits = wanted.iter().all(|then| i16::try_from(*then).is_ok());
    move |then| {
        if fits {
            return then as i16;
        }
        let rank = wanted.binary_search(&then).expect("a tier in use") as i32;
        let renumbered = rank - (wanted.len() / 2) as i32;
        i16::try_from(renumbered).unwrap_or(if renumbered < 0 { i16::MIN } else { i16::MAX })
    }
}

/// Where the objects of a drawing and the parts of what is exploded go:
/// see [`exploded`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exploded {
    /// The new tier of every other object that moves.
    pub moved: Vec<(EntityId, i16)>,
    /// The tier of each part, for each object exploded.
    pub parts: Vec<Vec<i16>>,
}

/// The tiers when objects come apart where they are (#632). `all` is every
/// record with its tier; each of `opened` is one that comes apart, with the
/// tiers its parts need among them, from 0 up ([`tiers_in_turn`]). The last
/// of its parts stay with its tier's other objects, and those beneath them
/// go in tiers of their own just under: the tier and all above it move up
/// to make the room, and nothing moves where every part shares one tier.
pub fn exploded(all: &[(EntityId, i16)], opened: &[(EntityId, Vec<i16>)]) -> Exploded {
    let last = |parts: &[i16]| parts.iter().copied().max().unwrap_or(0);
    let by_id: std::collections::HashMap<EntityId, &[i16]> = opened
        .iter()
        .map(|(id, parts)| (*id, parts.as_slice()))
        .collect();
    let mut tier_of = std::collections::HashMap::new();
    // How many tiers go in under each tier: the most any object of it needs.
    let mut under: BTreeMap<i16, i32> = BTreeMap::new();
    for (id, tier) in all {
        if let Some(parts) = by_id.get(id) {
            tier_of.insert(*id, *tier);
            let needed = under.entry(*tier).or_default();
            *needed = (*needed).max(i32::from(last(parts)));
        }
    }
    let mut shift = 0;
    for needed in under.values_mut() {
        shift += *needed;
        *needed = shift;
    }
    let now_at = |tier: i16| {
        let shift = under.range(..=tier).next_back().map_or(0, |(_, up)| *up);
        i32::from(tier) + shift
    };
    let others = || all.iter().filter(|(id, _)| !by_id.contains_key(id));
    let parts: Vec<Vec<i32>> = opened
        .iter()
        .map(|(id, parts)| {
            let top = now_at(tier_of.get(id).copied().unwrap_or(0));
            let beneath = |part: &i16| i32::from(last(parts)) - i32::from(*part);
            parts.iter().map(|part| top - beneath(part)).collect()
        })
        .collect();
    let fitted = fitted(
        others()
            .map(|(_, tier)| now_at(*tier))
            .chain(parts.iter().flatten().copied())
            .collect(),
    );
    Exploded {
        moved: others()
            .map(|&(id, tier)| (id, tier, fitted(now_at(tier))))
            .filter(|(_, now, then)| now != then)
            .map(|(id, _, then)| (id, then))
            .collect(),
        parts: parts
            .into_iter()
            .map(|parts| parts.into_iter().map(&fitted).collect())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn id(raw: u64) -> EntityId {
        EntityId::from_raw(raw)
    }

    #[test]
    fn made_order_with_strokes_over_areas_needs_one_tier() {
        let painted = [
            (id(2), Painted::Area),
            (id(5), Painted::Area),
            (id(1), Painted::Strokes),
            (id(3), Painted::Strokes),
        ];
        assert_eq!(tiers_of(&painted), [0, 0, 0, 0]);
    }

    #[test]
    fn an_area_over_a_stroke_or_an_older_object_over_a_newer_needs_another() {
        // A wipeout made after the lines it hides, then a note over it.
        let painted = [
            (id(1), Painted::Strokes),
            (id(2), Painted::Area),
            (id(3), Painted::Strokes),
        ];
        assert_eq!(tiers_of(&painted), [0, 1, 1]);
        // A text brought in front of a line made after it.
        let painted = [(id(2), Painted::Strokes), (id(1), Painted::Strokes)];
        assert_eq!(tiers_of(&painted), [0, 1]);
    }

    /// #632: a block that covers is over all before it, whatever that is,
    /// and strokes after it lie over it in its tier.
    #[test]
    fn a_reference_that_covers_opens_a_tier() {
        use Painted::{Area, Both, Strokes};
        assert_eq!(tiers_in_turn([Strokes, Both, Strokes, Both]), [0, 1, 1, 2]);
        assert_eq!(tiers_in_turn([Both, Area, Both]), [0, 1, 2]);
        assert_eq!(tiers_in_turn([]), Vec::<i16>::new());
    }

    #[test]
    fn a_level_is_areas_and_the_strokes_over_them() {
        assert_eq!(levels_beneath([]), Vec::<u8>::new());
        assert_eq!(levels_beneath([true, true, false, false]), [0, 0, 0, 0]);
        // A line, a wipeout over it, its letter, and a fill over the letter.
        assert_eq!(levels_beneath([false, true, false, true]), [2, 1, 1, 0]);
        // More than a tier holds: the first share the lowest.
        let many = levels_beneath([false, true].repeat(100));
        assert_eq!((many[0], many[2], many[199]), (63, 63, 0));
    }

    #[test]
    fn what_comes_apart_keeps_its_place_and_makes_its_own_room() {
        let all = [(id(1), 0), (id(2), 1), (id(3), 1), (id(4), 2), (id(5), 2)];
        // Parts of one tier: they take the object's, and nothing moves.
        assert_eq!(
            exploded(&all, &[(id(2), vec![0, 0])]),
            Exploded {
                moved: vec![],
                parts: vec![vec![1, 1]],
            }
        );
        // Two in a tier and one over them, of three tiers, two, and two.
        assert_eq!(
            exploded(
                &all,
                &[
                    (id(2), vec![0, 1, 2]),
                    (id(3), vec![0, 1]),
                    (id(4), vec![0, 1])
                ]
            ),
            Exploded {
                moved: vec![(id(5), 5)],
                parts: vec![vec![1, 2, 3], vec![2, 3], vec![4, 5]],
            }
        );
        // Out of tiers: renumbered, in the same order.
        let all = [(id(1), i16::MAX), (id(2), i16::MAX), (id(3), 0)];
        assert_eq!(
            exploded(&all, &[(id(1), vec![0, 1])]),
            Exploded {
                moved: vec![(id(2), 1), (id(3), -1)],
                parts: vec![vec![0, 1]],
            }
        );
    }

    #[test]
    fn stacked_objects_keep_their_order_a_tier_apart_from_the_lowest_up() {
        assert_eq!(stacked(&[], 3), Vec::<i16>::new());
        assert_eq!(stacked(&[4, -2, 4, 900], 3), [4, 3, 4, 5]);
        assert_eq!(stacked(&[i16::MIN, i16::MAX], 0), [0, 1]);
        assert_eq!(
            stacked(&[0, 1, 2], i16::MAX - 1),
            [i16::MAX - 1, i16::MAX, i16::MAX],
            "out of tiers"
        );
    }

    fn moved(all: &[(u64, i16)], chosen: &[u64], placement: Placement) -> Vec<(u64, i16)> {
        let all: Vec<(EntityId, i16)> = all.iter().map(|(raw, tier)| (id(*raw), *tier)).collect();
        let chosen = chosen.iter().map(|raw| id(*raw)).collect();
        let mut moved: Vec<(u64, i16)> = reordered(&all, &chosen, placement)
            .into_iter()
            .map(|(id, tier)| (id.raw(), tier))
            .collect();
        moved.sort_unstable();
        moved
    }

    #[test]
    fn front_and_back_go_past_everything_else_keeping_their_own_order() {
        let all = [(1, 0), (2, 0), (3, 2), (4, 5), (5, -1)];
        assert_eq!(moved(&all, &[1, 3], Placement::Front), [(1, 6), (3, 7)]);
        assert_eq!(moved(&all, &[2, 4], Placement::Back), [(2, -3), (4, -2)]);
        assert!(
            moved(&all, &[4], Placement::Front).is_empty(),
            "already in front"
        );
        assert!(
            moved(&all, &[5], Placement::Back).is_empty(),
            "already at the back"
        );
        assert!(moved(&all, &[1, 2, 3, 4, 5], Placement::Front).is_empty());
        assert!(moved(&all, &[], Placement::Front).is_empty());
    }

    #[test]
    fn above_and_under_go_next_to_the_reference_and_make_room() {
        // Nothing just over tier 0: the chosen go there, nothing else moves.
        let all = [(1, 0), (2, 0), (3, 2), (4, -4)];
        assert_eq!(moved(&all, &[4], Placement::Above(0)), [(4, 1)]);
        // Tier 1 taken: what is over the reference moves up one.
        let all = [(1, 0), (2, 1), (3, 2), (4, -4)];
        assert_eq!(
            moved(&all, &[4], Placement::Above(0)),
            [(2, 2), (3, 3), (4, 1)]
        );
        let all = [(1, 0), (2, -1), (3, 3)];
        assert_eq!(moved(&all, &[3], Placement::Under(0)), [(2, -2), (3, -1)]);
    }

    #[test]
    fn out_of_tiers_everything_is_renumbered_in_the_same_order() {
        let all = [(1, i16::MAX), (2, 0), (3, i16::MIN)];
        assert_eq!(
            moved(&all, &[2], Placement::Front),
            [(1, 0), (2, 1), (3, -1)]
        );
    }

    proptest! {
        /// #632: whatever a definition's order, an area lies over every
        /// stroke before it, and nothing under what comes before it.
        #[test]
        fn levels_paint_any_definition_in_its_order(
            areas in prop::collection::vec(any::<bool>(), 0..60),
        ) {
            let levels = levels_beneath(areas.iter().copied());
            for (later, area) in areas.iter().enumerate() {
                for earlier in 0..later {
                    let over = if *area && !areas[earlier] {
                        levels[later] < levels[earlier]
                    } else {
                        levels[later] <= levels[earlier]
                    };
                    prop_assert!(over, "{earlier} and {later} of {levels:?}");
                }
            }
            prop_assert!(levels.last().is_none_or(|last| *last == 0));
        }

        /// Whatever sequence a file keeps, the tiers paint it back in that
        /// sequence.
        #[test]
        fn tiers_paint_any_sequence_as_it_was(
            kinds in prop::collection::vec(
                prop::sample::select(vec![Painted::Area, Painted::Strokes, Painted::Both]),
                0..40,
            ),
            seed in any::<u64>(),
        ) {
            let mut painted: Vec<(EntityId, Painted)> = kinds
                .iter()
                .enumerate()
                .map(|(n, kind)| (id(n as u64 + 1), *kind))
                .collect();
            // A shuffle, from the seed.
            let mut state = seed | 1;
            for i in (1..painted.len()).rev() {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                painted.swap(i, (state % (i as u64 + 1)) as usize);
            }
            let tiers = tiers_of(&painted);
            let mut again: Vec<(EntityId, Painted)> = painted.clone();
            let tier_of: std::collections::HashMap<EntityId, i16> =
                painted.iter().zip(&tiers).map(|((id, _), tier)| (*id, *tier)).collect();
            again.sort_by_key(|(id, kind)| paint_key(*id, tier_of[id], *kind));
            prop_assert_eq!(again, painted);
        }
    }
}
