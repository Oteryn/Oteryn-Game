//! Multi-switch encounters use the same map scene and deadline owners as single switches.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::shared_latch::LatchRun;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, native, tile};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, SharedLatch};
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(
        clippy::too_many_arguments,
        reason = "one owner turn binds the selected switch and native encounter"
    )]
    pub fn pull_shared_latch(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        callback: &Callback,
        map: &BundleMap,
        key: u64,
        revision: u64,
        entry: EntryFacts,
    ) -> UseDisposition {
        let Some(latch) = &callback.effects.shared_latch else {
            return UseDisposition::Rejected;
        };
        let Some(at) = runtime
            .read_actor_position(actor)
            .ok()
            .and_then(|at| native(at.position()))
        else {
            return UseDisposition::Rejected;
        };
        if !latch.stations.iter().any(|station| tile(*station) == at)
            || callback
                .lever
                .is_none_or(|pair| entry.appearance_id != pair[0])
            || runtime.owner_fence().is_err()
        {
            return UseDisposition::Rejected;
        }
        let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
            return UseDisposition::Rejected;
        };
        if pending.iter().any(|memo| {
            memo.holds_source_key(key) || memo.callback.effects.shared_latch.as_ref() == Some(latch)
        }) {
            return UseDisposition::Occupied;
        }

        let mut switches = Vec::new();
        let mut unlatched = 0;
        for position in &latch.switches {
            let mut candidates = self.host.callback_content().iter().filter(|candidate| {
                candidate.selector.position == Some(*position)
                    && candidate.effects.shared_latch.as_ref() == Some(latch)
            });
            let Some(candidate) = candidates.next() else {
                return UseDisposition::Rejected;
            };
            let Some(pair) = candidate.lever else {
                return UseDisposition::Rejected;
            };
            let Some((switch, facts)) = read_switch(map, *position, pair) else {
                return UseDisposition::Rejected;
            };
            if candidates.next().is_some() {
                return UseDisposition::Rejected;
            }
            unlatched += usize::from(facts.appearance_id == pair[0] && switch != key);
            let seen = map.facts.object_revision(switch);
            let Some(after) = seen.checked_add(u64::from(switch == key)) else {
                return UseDisposition::Exhausted;
            };
            switches.push((candidate.clone(), switch, after));
        }
        let Some(pair) = callback.lever else {
            return UseDisposition::Rejected;
        };
        let Some(after) = map.facts.quest_callback_replacement(key, pair[1]) else {
            return UseDisposition::Rejected;
        };
        let projection = match self.prepare_quest_scene(map, callback, false) {
            Ok(projection) => projection,
            Err(refusal) => return refusal,
        };
        let project = || {
            map.facts.apply_quest_callback(
                key,
                revision,
                after,
                &[],
                &[],
                false,
                projection.as_ref(),
            )
        };
        if unlatched != 0 {
            return if project() {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            };
        }

        if pending.len()
            >= crate::gameplay_transport::quest_callbacks::timed_encounter::MAX_TIMED_ENCOUNTERS
            || pending.try_reserve_one().is_err()
        {
            return UseDisposition::Exhausted;
        }
        let Some(native_gameplay) = self.active_generation.and_then(|g| g.native_gameplay()) else {
            return UseDisposition::Rejected;
        };
        if native_gameplay.install_companion_policies(runtime).is_err() {
            return UseDisposition::Rejected;
        }
        let spawn = local(latch.monster.position);
        let cell = crate::content::LogicalCell {
            x: spawn.x,
            y: spawn.y,
            z: i32::from(spawn.floor),
        };
        if self
            .movement_cells
            .index()
            .lookup(self.movement_cells.scope(), cell)
            != Ok(crate::content::CollisionClass::Walkable)
            || map.facts.quest_callback_blocked(
                map.overlay.base(),
                tile(latch.monster.position),
                false,
            )
        {
            return UseDisposition::NotPossible;
        }
        let Ok(policy) = runtime.companion_policy(&latch.monster.creature) else {
            return UseDisposition::Rejected;
        };
        let Ok(census) = runtime.positioned_melee_player_rows() else {
            return UseDisposition::Rejected;
        };
        let participants: Vec<_> = census
            .into_iter()
            .filter_map(|(actor, at, session)| {
                latch
                    .stations
                    .iter()
                    .any(|station| local(*station) == at.position())
                    .then_some((actor, session?))
            })
            .collect();
        let Ok(spawned) = runtime.commit_quest_creature_spawn_with_projection(
            &[(
                latch.monster.creature.as_str(),
                policy.maximum_health,
                spawn,
            )],
            project,
        ) else {
            return UseDisposition::Rejected;
        };
        let now = self.owner_now().get();
        for &(_, session) in &participants {
            self.states
                .chat
                .push_quest_feedback(session, &warning(latch.reset_after_ms));
        }
        let warning_at = now.saturating_add(u64::from(latch.warning_after_ms) * 1000);
        pending.enqueue(
            warning_at,
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter::for_latch(
                runtime,
                map,
                callback,
                (key, revision + 1),
                spawned,
                now.saturating_add(u64::from(latch.reset_after_ms) * 1000),
                LatchRun {
                    switches,
                    participants,
                    warning: Some(warning_at),
                },
            ),
        );
        states.owner_wake.notify_one();
        UseDisposition::Committed
    }

    pub fn tick_shared_latch(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        memo: &mut oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter,
        now: u64,
    ) -> bool {
        let (Some(latch), Some(run)) = (&memo.callback.effects.shared_latch, &mut memo.latch)
        else {
            return true;
        };
        if now < memo.reset_at {
            if run.warning.take().is_some() {
                for &(actor, session) in &run.participants {
                    if inside(runtime, latch, actor, session).is_some() {
                        self.states.chat.push_quest_feedback(
                            session,
                            &warning(latch.reset_after_ms - latch.warning_after_ms),
                        );
                    }
                }
            }
            return false;
        }
        run.warning = None;
        let closed = crate::map::floor::BundleDoors(&map.facts);
        run.participants.retain(|&(actor, session)| {
            let Some(before) = inside(runtime, latch, actor, session) else {
                return false;
            };
            if self.host.has_pending_quest_callback(session) {
                return true;
            }
            let blocked =
                oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                    states,
                    actor,
                    session,
                    self.owner_now(),
                );
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                runtime,
                &self.movement_cells,
                actor,
                session,
                before,
                local(latch.exit),
                blocked,
                &closed,
                true,
            ) else {
                return true;
            };
            let Ok(after) = runtime.commit_source_step(proof) else {
                return true;
            };
            self.stage_platform_player(runtime, states, map, actor, session, before, after, None);
            map.facts.emit_movement_effect(tile(latch.exit), 11);
            false
        });
        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::personal_trial::cleanup(
            runtime,
            &mut memo.spawned,
        );
        run.switches.retain(|(callback, key, revision)| {
            let Some(pair) = callback.lever else {
                return false;
            };
            if map.facts.object_revision(*key) != *revision {
                return false;
            }
            let Some(after) = map.facts.quest_callback_replacement(*key, pair[0]) else {
                return true;
            };
            let Ok(projection) = self.prepare_quest_scene(map, callback, true) else {
                return true;
            };
            !map.facts.apply_quest_callback(
                *key,
                *revision,
                after,
                &[],
                &[],
                true,
                projection.as_ref(),
            )
        });
        if run.participants.is_empty() && run.switches.is_empty() {
            true
        } else {
            memo.reset_at = now.saturating_add(100_000);
            false
        }
    }
}

pub fn read_switch(
    map: &BundleMap,
    position: Position,
    pair: [u16; 2],
) -> Option<(u64, EntryFacts)> {
    let at = tile(position);
    let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
    let mut candidates = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            let key = placement_key(at, ordinal)?;
            let facts = map.facts.base_entry(at, ordinal, *id)?;
            (!map.facts.base_hidden(key)
                && !facts.pickupable
                && pair.contains(&facts.appearance_id))
            .then_some((key, facts))
        });
    let found = candidates.next()?;
    candidates.next().is_none().then_some(found)
}

pub fn inside(
    runtime: &ChannelRuntimeV1,
    latch: &SharedLatch,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<MovementPositionSnapshot> {
    runtime.bound_attacker_lease(actor, session).ok()?;
    let at = runtime.read_actor_position(actor).ok()?;
    let pos = native(at.position())?;
    latch
        .contains(Position {
            x: pos.x,
            y: pos.y,
            floor: pos.floor,
        })
        .then_some(at)
}

pub fn warning(duration_ms: u32) -> String {
    let seconds = duration_ms.div_ceil(1000);
    let time = if seconds.is_multiple_of(60) {
        format!("{} minutes", seconds / 60)
    } else {
        format!("{seconds} seconds")
    };
    format!("You have {time} from now on until you get teleported out.")
}
