//! Core part of `gameplay_transport::encounter_phases::room_deaths`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::CarrierError;
use super::ChannelRuntimeV1;
use super::ExactActorRef;
use super::GameSessionId;
use super::MovementLocalPosition;
use crate::foundation::CreatureDeathOccurrenceKey;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_quests::quest::world_callbacks::Encounter;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[derive(Debug)]
pub struct RoomDeaths {
    pub source: String,
    terminal: ExactActorRef,
    members: Vec<ExactActorRef>,
    deadline_us: u64,
    after_kill_us: u64,
    pub exit: MovementLocalPosition,
    participants: Vec<(ExactActorRef, GameSessionId)>,
    pub pin: (u64, [u8; 32], [u8; 32]),
    victory: Option<CreatureDeathOccurrenceKey>,
    pub link: Option<LinkedCreature>,
}

#[derive(Debug)]
pub struct LinkedCreature {
    pub creature: String,
    at: MovementLocalPosition,
    spawn_us: u64,
    pub actor: Option<ExactActorRef>,
    pub death: Option<CreatureDeathOccurrenceKey>,
}

impl RoomDeaths {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        source: &str,
        encounter: &Encounter,
        actors: &[ExactActorRef],
        players: &[(ExactActorRef, GameSessionId)],
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        let Some(EncounterPhase::RoomDeaths {
            timeout_ms,
            after_kill_ms,
            exit,
            ..
        }) = encounter.phase
        else {
            return Err(CarrierError::PlanConflict);
        };
        let terminal = *actors.first().ok_or(CarrierError::PlanConflict)?;
        if players.is_empty()
            || actors.len() + usize::from(encounter.delayed_link_ms().is_some())
                != encounter.monsters.len()
            || !actors
                .iter()
                .zip(&encounter.monsters)
                .all(|(actor, monster)| {
                    runtime.matches_live_creature_identity(*actor, monster.creature.as_bytes())
                })
        {
            return Err(CarrierError::PlanConflict);
        }
        let link = if let Some(delay) = encounter.delayed_link_ms() {
            let monster = encounter
                .monsters
                .get(1)
                .ok_or(CarrierError::PlanConflict)?;
            Some(LinkedCreature {
                creature: monster.creature.clone(),
                at: local(monster.position),
                spawn_us: now_us.saturating_add(u64::from(delay) * 1_000),
                actor: None,
                death: None,
            })
        } else {
            None
        };
        Ok(Self {
            source: source.to_owned(),
            terminal,
            members: actors.to_vec(),
            deadline_us: now_us.saturating_add(u64::from(timeout_ms) * 1_000),
            after_kill_us: u64::from(after_kill_ms) * 1_000,
            exit: local(exit),
            participants: players.to_vec(),
            pin: Self::pin(runtime),
            victory: None,
            link,
        })
    }

    pub fn pin(runtime: &ChannelRuntimeV1) -> (u64, [u8; 32], [u8; 32]) {
        let pin = runtime.content_pin();
        (
            pin.activation_sequence(),
            pin.server_artifact_digest(),
            pin.map_revision_digest(),
        )
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.pin == Self::pin(runtime)
            && self.terminal.runtime_scope() == runtime.binding().runtime_scope()
            && self.terminal.scope_generation() == runtime.binding().scope_generation()
            && runtime.owner_fence().is_ok()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.is_terminal(actor)
            || self
                .link
                .as_ref()
                .is_some_and(|link| link.actor == Some(actor))
    }

    pub fn is_terminal(&self, actor: ExactActorRef) -> bool {
        self.terminal == actor
    }

    pub fn victors(&self) -> Option<&[(ExactActorRef, GameSessionId)]> {
        self.victory.map(|_| self.participants.as_slice())
    }

    pub(super) fn victory(&self) -> Option<CreatureDeathOccurrenceKey> {
        self.victory
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        if !self.is_current(runtime) || !self.contains(actor) || self.exit_due(now_us) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let (death, _) = runtime.borrow_combat_death().projected_death(actor)?;
        if self.is_terminal(actor) {
            if self.victory.is_some() {
                return Ok(false);
            }
            self.victory = Some(death);
            self.deadline_us = now_us.saturating_add(self.after_kill_us);
            Ok(true)
        } else if let Some(link) = &mut self.link {
            Ok(link.death.replace(death).is_none())
        } else {
            Ok(false)
        }
    }

    pub fn apply_linked_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        let Some(death) = self.link.as_ref().and_then(|link| link.death) else {
            return Ok(None);
        };
        if !self.is_current(runtime) || !runtime.contains_live_creature(self.terminal) {
            return Ok(None);
        }
        let target = runtime.companion_snapshot(self.terminal)?;
        // An unattributed owner commit needs a NUL-free occurrence bound as
        // `occurrence\0...` (damage_ledger), so the binary death key is hex-encoded.
        let occurrence: String = death
            .native_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut binding = occurrence.as_bytes().to_vec();
        binding.push(0);
        binding.extend_from_slice(b"quest-encounter-linked-death-v1");
        let result = runtime
            .borrow_exact_actor_commit_at_us(now_us)
            .commit_raw_creature_damage_batch(
                &[self.terminal],
                OwnerDamageCommand {
                    target: target.state.policy.definition_key.as_bytes(),
                    occurrence: occurrence.as_bytes(),
                    binding: &binding,
                    damage: target.maximum_health,
                },
                |results| results.first().copied().ok_or(CarrierError::PlanConflict),
            )?;
        Ok((result.applied && result.health_after == 0).then_some(self.terminal))
    }

    pub fn exit_due(&self, now_us: u64) -> bool {
        now_us >= self.deadline_us
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for actor in self
            .members
            .iter()
            .copied()
            .chain(self.link.as_ref().and_then(|link| link.actor))
        {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }

    pub fn spawn_due(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        placement: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        if !runtime.contains_live_creature(self.terminal) {
            if let Some(actor) = self.link.as_ref().and_then(|link| link.actor)
                && runtime.contains_live_creature(actor)
            {
                runtime.remove_encounter_actor(actor)?;
            }
            return Ok(());
        }
        let Some(link) = self
            .link
            .as_mut()
            .filter(|link| link.actor.is_none() && now_us >= link.spawn_us)
        else {
            return Ok(());
        };
        if !placement(runtime, link.at)
            || runtime
                .positioned_melee_census()?
                .iter()
                .any(|(_, pos, _)| pos.position() == link.at)
        {
            return Ok(());
        }
        let policy = runtime.companion_policy(&link.creature)?;
        let spawns = runtime.commit_quest_creature_spawn(&[(
            &link.creature,
            policy.maximum_health,
            link.at,
        )])?;
        link.actor = spawns.first().copied();
        Ok(())
    }
}

pub fn local(at: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}
