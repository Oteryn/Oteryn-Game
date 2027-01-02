//! Bounded native world guardian groups, one stable slot per authored position.

use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::placement;
use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::guardians::{
    GuardianSlot, LinkedGuardian,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSettlementQueue;
use oteryn_gameplay_encounters::bosses::phase_controller::ferumbras::FerumbrasEncounter;
use oteryn_gameplay_quests::quest::death_objectives;
use oteryn_gameplay_quests::quest::death_objectives::GuardianPhase;

pub fn note_projected_death(
    queue: &KillSettlementQueue,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
) {
    let Ok(mut cache) = queue.1.lock() else {
        return;
    };
    if let Some(phase) = cache
        .guardians
        .iter_mut()
        .filter_map(|slot| slot.phase.as_mut())
        .find(|phase| phase.fight.contains(target))
        && phase.fight.projected_death(runtime, target) == Ok(true)
    {
        phase.advance(runtime);
    }
}

pub const MAX_LIVE_GUARDIANS: usize = 32;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Copy admission already checked the Character fence. Only present players
    /// with an active objective request a spawn. Occupancy and actor exhaustion
    /// retry; they never fabricate a kill or write quest progress.
    pub async fn refresh_quest_guardians(&self, session: GameSessionId) -> bool {
        let (Ok(objectives), Some(map)) = (death_objectives::load(), self.bundle_map()) else {
            return false;
        };
        let mut runtime = self.runtime.lock().await;
        let Some((player, _, _)) = runtime.positioned_actor_census().ok().and_then(|actors| {
            actors
                .into_iter()
                .find(|(_, _, observed)| *observed == Some(session))
        }) else {
            return false;
        };
        let Ok(position) = runtime.read_actor_position(player) else {
            return false;
        };
        let position = position.position();
        if runtime.player_control_facts(player, session).is_err() {
            return false;
        }
        let encounter_boss = |creature: &str| {
            self.host.callback_content().iter().any(|row| {
            row.effects.encounter.as_ref().is_some_and(|encounter| {
                matches!(&encounter.phase,
                    Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::Rebirth(plan))
                        if plan.boss == creature)
                    || matches!(&encounter.phase,
                        Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::BossRoom(room))
                            if room.owns(creature))
            })
        })
        };
        let requested: Vec<_> = self
            .states
            .quest_sessions
            .lock()
            .ok()
            .and_then(|sessions| {
                sessions
                    .get(&session)
                    .and_then(|entry| entry.copy.as_ref())
                    .and_then(|copy| copy.read_tracks(self.quest_catalogue.as_deref()?))
                    .map(|tracks| {
                        objectives
                            .iter()
                            .filter(|objective| {
                                objective.guardian.is_some()
                                    && !encounter_boss(&objective.creature)
                                    && objective.active(&tracks)
                                    && objective.matches(
                                        &objective.creature,
                                        position.x,
                                        position.y,
                                        position.floor,
                                    )
                            })
                            .collect::<Vec<_>>()
                    })
            })
            .unwrap_or_default();
        let dead = self.states.spell_states.lock().await.is_dead(player);
        let now = self.owner_now().get();
        let attack = self.states.attack.lock().await;
        let Ok(mut cache) = attack.kills().1.lock() else {
            return !requested.is_empty();
        };
        // A native death keeps its actor until the existing corpse/kill queue
        // releases it. Never retire a pinned death to make room for another spawn.
        for slot in &mut cache.guardians {
            if let Some(phase) = &mut slot.phase {
                if phase.fight.is_current(&runtime) {
                    phase.advance(&mut runtime);
                    phase.fight.retire_unpinned_deaths(&mut runtime);
                    if !phase.fight.completed(&runtime)
                        || phase
                            .fight
                            .terminal()
                            .is_some_and(|actor| runtime.read_actor_position(actor).is_ok())
                    {
                        continue;
                    }
                }
                slot.phase = None;
                slot.retry_at = now.saturating_add(guardian_respawn_delay(objectives, &slot.key));
            }
            if let Some(actor) = slot.actor
                && runtime.live_creature_health(actor).is_none()
                && !runtime.corpse_projection_pinned(actor)
            {
                if runtime.read_actor_position(actor).is_ok()
                    && runtime.remove_encounter_actor(actor).is_err()
                {
                    continue;
                }
                slot.actor = None;
                slot.retry_at = now.saturating_add(guardian_respawn_delay(objectives, &slot.key));
            }
        }
        if dead {
            return false;
        }
        for objective in &requested {
            let Some(guardian) = &objective.guardian else {
                continue;
            };
            for (ordinal, position) in guardian.positions().enumerate() {
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                let index = if let Some(index) = cache
                    .guardians
                    .iter()
                    .position(|slot| slot.key == objective.key && slot.ordinal == ordinal)
                {
                    index
                } else {
                    if cache.guardians.len() >= death_objectives::MAX_OBJECTIVES {
                        continue;
                    }
                    cache.guardians.push(GuardianSlot {
                        key: objective.key.clone(),
                        ordinal,
                        actor: None,
                        phase: None,
                        retry_at: 0,
                    });
                    cache.guardians.len() - 1
                };
                let live_guardians = cache
                    .guardians
                    .iter()
                    .filter(|slot| slot.actor.is_some() || slot.phase.is_some())
                    .count();
                let slot = &mut cache.guardians[index];
                if slot.actor.is_some()
                    || slot.phase.is_some()
                    || now < slot.retry_at
                    || live_guardians >= MAX_LIVE_GUARDIANS
                {
                    continue;
                }
                slot.retry_at = now.saturating_add(5_000_000);
                let at = MovementLocalPosition {
                    x: i32::from(position.x),
                    y: i32::from(position.y),
                    floor: -i16::from(position.floor),
                };
                let tile = TilePos {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                };
                if map.facts.house_tile(tile)
                    || self.movement_cells.index().lookup(
                        self.movement_cells.scope(),
                        LogicalCell {
                            x: at.x,
                            y: at.y,
                            z: i32::from(at.floor),
                        },
                    ) != Ok(CollisionClass::Walkable)
                    || map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), tile, false)
                    || !runtime.positioned_melee_census().is_ok_and(|actors| {
                        actors
                            .iter()
                            .all(|(_, position, _)| position.position() != at)
                    })
                {
                    continue;
                }
                if let Some(GuardianPhase::Ferumbras) = guardian.phase {
                    if let Ok(fight) = FerumbrasEncounter::bind(
                        &mut runtime,
                        (player, session),
                        at,
                        |runtime, at| placement(&self.movement_cells, runtime, at),
                    ) {
                        slot.phase = Some(LinkedGuardian {
                            fight,
                            cells: (*self.movement_cells).clone(),
                        });
                    }
                    continue;
                }
                let Ok(policy) = runtime.companion_policy(&objective.creature) else {
                    continue;
                };
                let health = policy.maximum_health;
                let Ok(actor) = runtime.admit_encounter_actor(&objective.creature, health, at)
                else {
                    continue;
                };
                if runtime
                    .install_creature_policy(actor, &objective.creature)
                    .is_err()
                {
                    let _ = runtime.remove_encounter_actor(actor);
                    continue;
                }
                if let Some(waves) = &guardian.linked_waves {
                    let spawn = |child: &death_objectives::WaveSpawn| {
                        let at = child.position;
                        (
                            child.creature.clone(),
                            MovementLocalPosition {
                                x: i32::from(at.x),
                                y: i32::from(at.y),
                                floor: -i16::from(at.floor),
                            },
                        )
                    };
                    let plan = oteryn_gameplay_entities::LinkedWavePlan {
                        thresholds: waves.thresholds.clone(),
                        companions: waves.companions.iter().map(spawn).collect(),
                        gate: spawn(&waves.gate),
                        heal: waves.heal,
                    };
                    if runtime.bind_linked_waves(actor, plan).is_err() {
                        let _ = runtime.remove_encounter_actor(actor);
                        continue;
                    }
                }
                slot.actor = Some(actor);
            }
        }
        !requested.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn quest_guardian_for_test(&self, key: &str) -> Option<ExactActorRef> {
        self.quest_guardians_for_test(key).await.into_iter().next()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn quest_guardians_for_test(&self, key: &str) -> Vec<ExactActorRef> {
        let runtime = self.runtime.lock().await;
        let attack = self.states.attack.lock().await;
        let Ok(cache) = attack.kills().1.lock() else {
            return Vec::new();
        };
        cache
            .guardians
            .iter()
            .filter(|slot| slot.key == key)
            .filter_map(|slot| slot.actor)
            .filter(|actor| runtime.live_creature_health(*actor).is_some())
            .collect()
    }
}

pub fn guardian_respawn_delay(objectives: &[death_objectives::DeathObjective], key: &str) -> u64 {
    objectives
        .iter()
        .find(|objective| objective.key == key)
        .and_then(|objective| objective.guardian.as_ref())
        .map_or(90_000_000, |guardian| u64::from(guardian.respawn_ms) * 1000)
}
