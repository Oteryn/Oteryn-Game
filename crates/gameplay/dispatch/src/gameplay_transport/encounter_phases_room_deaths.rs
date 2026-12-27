//! Death effects for exact actors from one admitted quest encounter.
use super::{CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::foundation::CreatureDeathOccurrenceKey;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, EncounterPhase, Position};

#[derive(Debug)]
pub(super) struct RoomDeaths {
    pub(super) source: String,
    terminal: ExactActorRef,
    members: Vec<ExactActorRef>,
    deadline_us: u64,
    after_kill_us: u64,
    pub(super) exit: MovementLocalPosition,
    participants: Vec<(ExactActorRef, GameSessionId)>,
    pin: (u64, [u8; 32], [u8; 32]),
    victory: Option<CreatureDeathOccurrenceKey>,
    link: Option<LinkedCreature>,
}

#[derive(Debug)]
struct LinkedCreature {
    creature: String,
    at: MovementLocalPosition,
    spawn_us: u64,
    actor: Option<ExactActorRef>,
    death: Option<CreatureDeathOccurrenceKey>,
}

impl RoomDeaths {
    pub(super) fn bind(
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

    fn pin(runtime: &ChannelRuntimeV1) -> (u64, [u8; 32], [u8; 32]) {
        let pin = runtime.content_pin();
        (
            pin.activation_sequence(),
            pin.server_artifact_digest(),
            pin.map_revision_digest(),
        )
    }

    pub(super) fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.pin == Self::pin(runtime)
            && self.terminal.runtime_scope() == runtime.binding().runtime_scope()
            && self.terminal.scope_generation() == runtime.binding().scope_generation()
            && runtime.owner_fence().is_ok()
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.is_terminal(actor)
            || self
                .link
                .as_ref()
                .is_some_and(|link| link.actor == Some(actor))
    }

    pub(super) fn is_terminal(&self, actor: ExactActorRef) -> bool {
        self.terminal == actor
    }

    pub(super) fn victors(&self) -> Option<&[(ExactActorRef, GameSessionId)]> {
        self.victory.map(|_| self.participants.as_slice())
    }

    pub(super) fn victory(&self) -> Option<CreatureDeathOccurrenceKey> {
        self.victory
    }

    pub(super) fn projected_death(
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

    pub(super) fn apply_linked_death(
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

    pub(super) fn exit_due(&self, now_us: u64) -> bool {
        now_us >= self.deadline_us
    }

    pub(super) fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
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

    pub(super) fn spawn_due(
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

fn local(at: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use std::error::Error;

    fn id(value: u8) -> [u8; 16] {
        [value, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, value]
    }

    #[test]
    fn q115_feaster_link_requires_the_exact_projected_death_and_replays_once()
    -> Result<(), Box<dyn Error>> {
        let debug = |error| format!("{error:?}");
        let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/q115-feaster-unwelcome")
            .ok_or("Unwelcome callback")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Unwelcome encounter")?;
        let world = WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let native =
            oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at(
                &path,
            )
            .map_err(|error| format!("{error:?}"))?;
        let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            1,
            native.source_digest(),
            [4; 32],
            [5; 32],
            [6; 32],
            (100, 100, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|error| format!("{error:?}"))?,
            NodeId::decode(&id(3)).map_err(|error| format!("{error:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let boss = &encounter.monsters[0];
        let worm = &encounter.monsters[1];
        let health = runtime
            .companion_policy(&boss.creature)
            .map_err(debug)?
            .maximum_health;
        let boss_at = local(boss.position);
        let outside_attempt = MovementLocalPosition {
            x: boss_at.x - 1,
            ..boss_at
        };
        let bosses = runtime
            .commit_quest_creature_spawn(&[
                (&boss.creature, health, boss_at),
                (&boss.creature, health, outside_attempt),
            ])
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(|error| format!("{error:?}"))?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let player = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let mut room = RoomDeaths::bind(
            &runtime,
            &callback.key,
            encounter,
            &bosses[..1],
            &[(player, session)],
            0,
        )
        .map_err(debug)?;
        let due = u64::from(encounter.delayed_link_ms().ok_or("link delay")?) * 1_000;
        room.spawn_due(&mut runtime, due - 1, |_, _| true)
            .map_err(debug)?;
        assert!(room.link.as_ref().and_then(|link| link.actor).is_none());
        room.spawn_due(&mut runtime, due, |_, _| true)
            .map_err(debug)?;
        let actor = room
            .link
            .as_ref()
            .and_then(|link| link.actor)
            .ok_or("delayed Brother Worm")?;
        assert!(room.projected_death(&mut runtime, actor, due).is_err());
        let health = runtime
            .companion_policy(&worm.creature)
            .map_err(debug)?
            .maximum_health;
        runtime
            .borrow_exact_actor_commit_at_us(due)
            .commit_damage(
                actor,
                OwnerDamageCommand {
                    target: worm.creature.as_bytes(),
                    occurrence: b"q115-worm",
                    // An unattributed commit binds as `occurrence\0...` (damage_ledger).
                    binding: b"q115-worm\0death",
                    damage: health,
                },
            )
            .map_err(debug)?;
        assert!(room.projected_death(&mut runtime, actor, due).is_err());
        let mut owner = runtime.borrow_combat_death();
        let death = owner.committed_lethal_receipt(actor).map_err(debug)?;
        owner.project_committed_lethal(death).map_err(debug)?;
        assert!(
            room.projected_death(&mut runtime, actor, due)
                .map_err(debug)?
        );
        assert_eq!(
            room.apply_linked_death(&mut runtime, due).map_err(debug)?,
            Some(bosses[0])
        );
        assert_eq!(
            room.apply_linked_death(&mut runtime, due).map_err(debug)?,
            None
        );
        assert!(runtime.contains_live_creature(bosses[1]));
        Ok(())
    }
}
