//! Wave admission and projection run in the ordinary serialized World callback turn.

use crate::content::ReferenceResistanceKind;
use crate::content::{CollisionClass, LogicalCell};
use crate::durability::quest_state::QuestCause;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub struct PreparedWave<'a> {
    pub monsters: Vec<(&'a str, i64, MovementLocalPosition)>,
    pub damage: Option<u32>,
}

pub fn contains(wave: &world_callbacks::Wave, position: MovementLocalPosition) -> bool {
    native(position).is_some_and(|at| {
        wave.contains(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        })
    })
}

impl PreparedWave<'_> {
    pub fn hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        let Some(raw) = self.damage else {
            return;
        };
        let damage = states
            .get(runtime, actor, session)
            .and_then(|state| state.equipped_element_protection(ReferenceResistanceKind::Earth))
            .and_then(|protection| {
                oteryn_gameplay_items::equipment_effects::apply_protection(
                    i64::from(raw),
                    protection,
                )
            })
            .and_then(|damage| u32::try_from(damage).ok())
            .unwrap_or(raw);
        let _ = states.apply_creature_damage_kind(
            runtime,
            actor,
            session,
            damage,
            crate::player_lethal::PlayerHitKind::Earth,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        );
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn prepare_callback_wave<'a>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        callback: &'a Callback,
        cause: QuestCause,
    ) -> Result<PreparedWave<'a>, UseDisposition> {
        let Some(wave) = callback.effects.wave.as_ref() else {
            return Ok(PreparedWave::default());
        };
        let census = runtime
            .positioned_melee_census()
            .map_err(|_| UseDisposition::Rejected)?;
        if !wave.entrance
            && !census.iter().any(|(who, at, owner)| {
                *who == actor && *owner == Some(session) && contains(wave, at.position())
            })
        {
            return Err(UseDisposition::NotPossible);
        }
        if census.iter().any(|(who, at, owner)| {
            contains(wave, at.position())
                && match owner {
                    Some(_) => *who != actor,
                    None => {
                        !wave.entrance
                            && runtime.native_summon_master(*who).is_none()
                            && !runtime
                                .companion_snapshot(*who)
                                .is_ok_and(|creature| creature.state.master.is_some())
                    }
                }
        }) {
            self.states
                .chat
                .push_quest_feedback(session, "The arena must be clear before you continue.");
            return Err(UseDisposition::Occupied);
        }
        if wave.entrance {
            return Ok(PreparedWave::default());
        }
        let QuestCause::Use(command) = cause else {
            return Err(UseDisposition::Rejected);
        };
        let digest = Sha256::new()
            .chain_update(command.game_session_id().as_bytes())
            .chain_update(command.command_id().get().to_be_bytes())
            .chain_update(callback.key.as_bytes())
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let draw = |purpose, index| {
            deterministic_decision_u64(
                &root,
                DecisionOccurrenceId::from_bytes(occurrence),
                purpose,
                index,
            )
            .map_err(|_| UseDisposition::Rejected)
        };
        let damage = if let Some([min, max]) = wave.earth_damage {
            Some(
                crate::spell::uniform_draw(
                    draw("quest.wave.damage", 0)?,
                    i64::from(min),
                    i64::from(max),
                )
                .try_into()
                .map_err(|_| UseDisposition::Rejected)?,
            )
        } else {
            None
        };
        let mut monsters = Vec::new();
        if let Some(chance) = wave.chance_percent
            && crate::spell::uniform_draw(draw("quest.wave.chance", 0)?, 1, 100) > i64::from(chance)
        {
            return Ok(PreparedWave { monsters, damage });
        }
        let mut pads: Vec<_> = wave
            .positions
            .iter()
            .copied()
            .filter(|pos| {
                let at = local(*pos);
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                    && !map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), tile(*pos), false)
                    && !census
                        .iter()
                        .any(|(_, occupied, _)| occupied.position() == at)
            })
            .collect();
        for (index, key) in wave.monsters.iter().enumerate() {
            let last = pads.len().checked_sub(1).ok_or(UseDisposition::Occupied)?;
            let roll = crate::spell::uniform_draw(
                draw("quest.wave.position", index as u64)?,
                0,
                last as i64,
            );
            let position = local(pads.swap_remove(roll as usize));
            let policy = runtime
                .companion_policy(key)
                .map_err(|_| UseDisposition::Rejected)?;
            monsters.push((key.as_str(), policy.maximum_health, position));
        }
        if !monsters.is_empty() {
            runtime
                .preflight_quest_creature_spawn(&monsters)
                .map_err(|_| UseDisposition::Occupied)?;
        }
        Ok(PreparedWave { monsters, damage })
    }
}
