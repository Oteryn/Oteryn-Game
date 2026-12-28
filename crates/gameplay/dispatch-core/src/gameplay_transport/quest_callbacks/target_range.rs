//! Core part of `gameplay_transport::quest_callbacks::target_range`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::collections::HashMap;
use world_callbacks::TARGETS;
use world_callbacks::TargetRange;

#[derive(Clone, Copy)]
pub struct Lane {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub stand: TilePos,
    pub rule: TargetRange,
    pub turn: u64,
    pub next_us: u64,
    pub shown: Option<u16>,
}

/// One entry per occupied lane, keyed by the tile of its target.
#[derive(Default)]
pub struct Lanes(pub HashMap<TilePos, Lane>);

pub struct Turn {
    pub target: TilePos,
    /// None when the lane closed.
    pub raise: Option<(u16, u64)>,
}

impl Lanes {
    /// Turns every lane that is due. `drawn` picks one of [`TARGETS`].
    pub fn turn(
        &mut self,
        now: u64,
        stands: impl Fn(ExactActorRef, GameSessionId) -> Option<TilePos>,
        drawn: impl Fn(GameSessionId, u64) -> usize,
    ) -> Vec<Turn> {
        let mut turns = Vec::new();
        self.0.retain(|target, lane| {
            if lane.next_us > now {
                return true;
            }
            let occupied = stands(lane.actor, lane.session) == Some(lane.stand);
            let raise = occupied.then(|| {
                let appearance = TARGETS[drawn(lane.session, lane.turn) % TARGETS.len()];
                lane.turn += 1;
                lane.next_us = now.saturating_add(u64::from(lane.rule.every_seconds) * 1_000_000);
                lane.shown = Some(appearance);
                (appearance, lane.next_us)
            });
            turns.push(Turn {
                target: *target,
                raise,
            });
            occupied
        });
        turns
    }

    pub fn raised(&self, session: GameSessionId, hit: world_callbacks::TargetHit) -> bool {
        self.0
            .get(&tile(hit.position))
            .is_some_and(|lane| lane.session == session && lane.shown == Some(hit.appearance))
    }
}

pub fn take_down(map: &BundleMap, target: TilePos) {
    for (at, entry) in map.facts.movement_item_entries() {
        if at == target
            && TARGETS.contains(&entry.facts.appearance_id)
            && let crate::map::view::EntrySource::Added(id) = entry.source
        {
            map.facts
                .remove_movement_item(at, id.get(), entry.facts.appearance_id);
        }
    }
}

impl PendingCallbacks {
    /// Drops the rows whose target is not up in the lane of this player.
    pub fn keep_raised_targets(&self, session: GameSessionId, selected: &mut Vec<&Callback>) {
        let lanes = self.target_lanes.lock();
        selected.retain(|row| {
            row.effects
                .target_hit
                .is_none_or(|hit| lanes.as_ref().is_ok_and(|lanes| lanes.raised(session, hit)))
        });
    }

    /// After a fresh row: opens the lane of a step or takes down the hit target.
    /// True when a lane waits for its first target.
    pub fn publish_target_range(
        &self,
        map: &BundleMap,
        (actor, session): (ExactActorRef, GameSessionId),
        callback: &Callback,
        now: u64,
    ) -> bool {
        if let Some(hit) = callback.effects.target_hit {
            if let Ok(mut lanes) = self.target_lanes.lock()
                && let Some(lane) = lanes.0.get_mut(&tile(hit.position))
                && lane.session == session
            {
                lane.shown = None;
            }
            take_down(map, tile(hit.position));
        }
        let (Some(rule), Some(stand)) = (callback.effects.target_range, callback.selector.position)
        else {
            return false;
        };
        self.target_lanes
            .lock()
            .map(|mut lanes| {
                lanes.0.insert(
                    tile(rule.position),
                    Lane {
                        actor,
                        session,
                        stand: tile(stand),
                        rule,
                        turn: now,
                        next_us: now,
                        shown: None,
                    },
                )
            })
            .is_ok()
    }

    pub fn next_target_due_us(&self) -> Option<u64> {
        self.target_lanes
            .lock()
            .ok()?
            .0
            .values()
            .map(|lane| lane.next_us)
            .min()
    }
}
