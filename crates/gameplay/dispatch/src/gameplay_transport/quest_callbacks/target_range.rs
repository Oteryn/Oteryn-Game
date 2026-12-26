//! Shooting lanes with a player in them, in Channel memory only.
use super::*;
use std::collections::HashMap;
use world_callbacks::{TARGETS, TargetRange};

/// CONST_ME_POFF: Crystal movements_task_shooting.lua:20.
const RAISED: u16 = 3;

#[derive(Clone, Copy)]
struct Lane {
    actor: ExactActorRef,
    session: GameSessionId,
    stand: TilePos,
    rule: TargetRange,
    turn: u64,
    next_us: u64,
    shown: Option<u16>,
}

/// One entry per occupied lane, keyed by the tile of its target.
#[derive(Default)]
pub(super) struct Lanes(HashMap<TilePos, Lane>);

struct Turn {
    target: TilePos,
    /// None when the lane closed.
    raise: Option<(u16, u64)>,
}

impl Lanes {
    /// Turns every lane that is due. `drawn` picks one of [`TARGETS`].
    fn turn(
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

    fn raised(&self, session: GameSessionId, hit: world_callbacks::TargetHit) -> bool {
        self.0
            .get(&tile(hit.position))
            .is_some_and(|lane| lane.session == session && lane.shown == Some(hit.appearance))
    }
}

fn take_down(map: &BundleMap, target: TilePos) {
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
    pub(super) fn keep_raised_targets(
        &self,
        session: GameSessionId,
        selected: &mut Vec<&Callback>,
    ) {
        let lanes = self.target_lanes.lock();
        selected.retain(|row| {
            row.effects
                .target_hit
                .is_none_or(|hit| lanes.as_ref().is_ok_and(|lanes| lanes.raised(session, hit)))
        });
    }

    /// After a fresh row: opens the lane of a step or takes down the hit target.
    /// True when a lane waits for its first target.
    pub(super) fn publish_target_range(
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

    pub(in crate::gameplay_transport) fn next_target_due_us(&self) -> Option<u64> {
        self.target_lanes
            .lock()
            .ok()?
            .0
            .values()
            .map(|lane| lane.next_us)
            .min()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called by the source owner cycle; bounded by the occupied lanes.
    pub(in crate::gameplay_transport) fn turn_target_lanes(
        &self,
        map: &BundleMap,
        runtime: &ChannelRuntimeV1,
    ) {
        let turns = {
            let Ok(mut lanes) = self.states.quest_callbacks.target_lanes.lock() else {
                return;
            };
            if lanes.0.is_empty() {
                return;
            }
            lanes.turn(
                self.owner_now().get(),
                |actor, session| {
                    runtime.player_control_facts(actor, session).ok()?;
                    native(runtime.read_actor_position(actor).ok()?.position())
                },
                |session, turn| {
                    let turn = turn.to_be_bytes();
                    super::vitals::draw(runtime, session, &[&turn, b"target"], (0, 1))
                        .and_then(|value| usize::try_from(value).ok())
                        .unwrap_or_default()
                },
            )
        };
        for turn in turns {
            take_down(map, turn.target);
            // The target carries its own end, so a stopped lane never leaves one behind.
            if let Some((appearance, until)) = turn.raise
                && map
                    .facts
                    .create_timed_movement_item(turn.target, appearance, until)
            {
                map.facts.emit_movement_effect(turn.target, RAISED);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    const SECOND: u64 = 1_000_000;

    /// Crystal movements_task_shooting.lua:12-24,69: a new dummy every 4 seconds until the
    /// player leaves; actions_shooting.lua:9,21: only the shown one can be hit.
    #[test]
    fn a_lane_turns_every_four_seconds_and_closes_behind_its_player() {
        let (_, actor, session) = runtime_with_player(0x74);
        let (_, _, other) = runtime_with_player(0x75);
        let at = |y| TilePos {
            x: 32751,
            y,
            floor: -10,
        };
        let position = Position {
            x: 32751,
            y: 31784,
            floor: -10,
        };
        let hit = |appearance| world_callbacks::TargetHit {
            position,
            appearance,
        };
        let mut lanes = Lanes::default();
        lanes.0.insert(
            at(31784),
            Lane {
                actor,
                session,
                stand: at(31789),
                rule: TargetRange {
                    position,
                    every_seconds: 4,
                },
                turn: 0,
                next_us: 0,
                shown: None,
            },
        );
        let in_lane = |_, _| Some(at(31789));
        let alternate = |_, turn: u64| usize::try_from(turn).unwrap_or_default();
        assert!(!lanes.raised(session, hit(15710)));
        for (now, shown, hidden) in [(0, 15710, 15711), (4, 15711, 15710), (8, 15710, 15711)] {
            let turns = lanes.turn(now * SECOND, in_lane, alternate);
            assert_eq!(turns.len(), 1);
            assert_eq!(turns[0].raise, Some((shown, (now + 4) * SECOND)));
            assert!(lanes.raised(session, hit(shown)));
            assert!(!lanes.raised(session, hit(hidden)));
            assert!(!lanes.raised(other, hit(shown)));
            assert!(
                lanes
                    .turn((now + 3) * SECOND, in_lane, alternate)
                    .is_empty()
            );
        }
        let turns = lanes.turn(12 * SECOND, |_, _| Some(at(31790)), alternate);
        assert!(turns.len() == 1 && turns[0].raise.is_none());
        assert!(lanes.0.is_empty());
    }

    /// The raised target is a map object of its own and leaves with a hit.
    #[test]
    fn a_fresh_hit_takes_the_target_down() -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::BundleCollisionIndexExt;
        let world = crate::map::boot::tests::door_world_with(|key| {
            if key != "oteryn:item.tibia.i15710" {
                return crate::map::boot::tests::door_items(key);
            }
            let open = crate::map::boot::tests::door_items("oteryn:item.tibia.i1630")?;
            Some(crate::map::facts::ItemDefinition {
                reference: std::num::NonZeroU32::new(15711)?,
                ..open
            })
        })?;
        let mut world_id = [1; 16];
        (world_id[6], world_id[8]) = (0x70, 0x80);
        let room = crate::content::qualify_native_entry_room(crate::foundation::WorldId::decode(
            &world_id,
        )?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle cells".into());
        };
        let map = index.map();
        let (_, actor, session) = runtime_with_player(0x74);
        let mut row = world_callbacks::load()?
            .into_iter()
            .find(|callback| callback.trigger == Trigger::Use)
            .ok_or("callback")?;
        row.effects = Default::default();
        let position = Position {
            x: 32751,
            y: 31784,
            floor: -10,
        };
        row.effects.target_hit = Some(world_callbacks::TargetHit {
            position,
            appearance: 15710,
        });
        assert!(
            map.facts
                .create_timed_movement_item(tile(position), 15710, 4 * SECOND)
        );
        let up = || {
            map.facts
                .movement_item_entries()
                .iter()
                .any(|(at, entry)| *at == tile(position) && entry.facts.appearance_id == 15710)
        };
        assert!(up());
        assert!(!PendingCallbacks::default().publish_target_range(map, (actor, session), &row, 1));
        assert!(!up());
        Ok(())
    }
}
