//! One source-qualified boss in a freshly allocated activity runtime.
//! BossLever creates one boss per attempt; it is never an ordinary respawn point.
use super::*;
use oteryn_gameplay_content::content::{
    ActiveGeneration, bosses::activity_template::QualifiedActivityRoomTemplate,
};
use std::sync::Arc;

impl ChannelRuntimeV1 {
    pub fn realize_activity_boss(
        &mut self,
        template: &QualifiedActivityRoomTemplate,
        active: &ActiveGeneration,
    ) -> Result<ExactActorRef, CarrierError> {
        self.owner_fence()?;
        if !matches!(
            self.binding.runtime_scope(),
            RuntimeScopeRefV1::Instance { .. }
        ) || !self.positioned_actor_census()?.is_empty()
            || !self.visible_corpses().is_empty()
            || template.spite_source_setup().is_some_and(|setup| {
                active
                    .native_gameplay()
                    .is_none_or(|native| setup.source_digest() != native.source_digest())
            })
            || !template
                .issue_runtime_pin(active)
                .is_ok_and(|pin| &pin == self.content_pin())
        {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let creature = template.creature_key();
        let policy = self.companion_policy(creature)?;
        if policy.reward_boss != Some(true) {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let health = policy.maximum_health;
        let position = template.boss_position();
        let at = MovementLocalPosition {
            x: position.x,
            y: position.y,
            floor: i16::try_from(position.z).map_err(|_| CarrierError::InvalidSpawnDefinition)?,
        };
        if !self.native_summon_cell_free(at) {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let context = self.pinned_position_context();
        let actor = ExactActorRef(self.carrier.admit_creature(
            &self.continuity,
            ActorState(0),
            creature,
            health,
        )?);
        let result = self
            .carrier
            .initialize_position(
                &self.continuity,
                actor.0,
                context,
                LocalPosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )
            .and_then(|_| self.install_creature_policy(actor, creature))
            .and_then(|()| {
                if let Some(sequence) = template.boss_forms() {
                    self.bind_activity_boss_forms(actor, Arc::clone(sequence))?;
                }
                Ok(())
            });
        if let Err(error) = result {
            let _ = self.carrier.remove(&self.continuity, actor.0);
            return Err(error);
        }
        if !template.protected_positions().is_empty() {
            self.install_protected_boss(actor, template.protected_positions())?;
        }
        Ok(actor)
    }
}

const SAPLING: &str = "oteryn:creature.megasylvan_sapling";
const INCANTATION: &str = "demihbouldr sommbha wither";
// BR Megasylvan Sapling (Criatura) and Adventures of Galthen. The turn uses
// Yselda's two-second attack interval from Crystal's monster definition.
const SAPLING_HEALTH: i64 = 10_000;
const PRESSURE: i64 = 200;
const TURN_US: u64 = 2_000_000;

#[derive(Debug)]
pub(super) struct ProtectedBoss {
    boss: ExactActorRef,
    actors: Vec<ExactActorRef>,
    sapling_policy: Arc<oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy>,
    next_damage: Option<u64>,
}

fn protected_survive<T: Copy>(members: &[T], alive: impl Fn(T) -> bool) -> bool {
    !members.is_empty() && members.iter().copied().all(alive)
}

impl ChannelRuntimeV1 {
    fn install_protected_boss(
        &mut self,
        boss: ExactActorRef,
        positions: &[oteryn_gameplay_content::content::LogicalCell],
    ) -> Result<(), CarrierError> {
        let policy = Arc::new(self.projected_sapling_policy()?);
        let context = self.pinned_position_context();
        let mut actors = Vec::with_capacity(positions.len());
        let result = (|| {
            self.set_protected_boss_attackable(boss, false)?;
            for cell in positions {
                let actor = ExactActorRef(self.carrier.admit_creature(
                    &self.continuity,
                    ActorState(0),
                    SAPLING,
                    SAPLING_HEALTH,
                )?);
                actors.push(actor);
                self.carrier.initialize_position(
                    &self.continuity,
                    actor.0,
                    context,
                    LocalPosition {
                        x: cell.x,
                        y: cell.y,
                        floor: i16::try_from(cell.z)
                            .map_err(|_| CarrierError::InvalidSpawnDefinition)?,
                    },
                )?;
                self.install_projected_creature_policy(actor, Arc::clone(&policy))?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            for actor in actors.into_iter().chain([boss]) {
                let _ = self.remove_arena_opponent(actor);
            }
            return Err(error);
        }
        self.protected_boss = Some(ProtectedBoss {
            boss,
            actors,
            sapling_policy: policy,
            next_damage: None,
        });
        Ok(())
    }

    fn projected_sapling_policy(
        &self,
    ) -> Result<
        oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy,
        CarrierError,
    > {
        let mut policy = self
            .companion_policy(
                oteryn_gameplay_content::content::bosses::activity_template::SAPLING_PROFILE,
            )?
            .as_ref()
            .clone();
        policy.definition_key = SAPLING.into();
        policy.display_name = "Megasylvan Sapling".into();
        policy.maximum_health = SAPLING_HEALTH;
        policy.base_speed = 0;
        policy.summonable = false;
        policy.convinceable = false;
        policy.flags.illusionable = false;
        policy.defense = None;
        policy.armor = None;
        policy.mitigation = None;
        policy.damage_immunities.clear();
        policy.resistances.clear();
        policy.condition_immunities.clear();
        Ok(policy)
    }

    pub(super) fn accepts_projected_sapling(
        &self,
        current: &super::runtime_actor_companion::CompanionSnapshot,
    ) -> bool {
        current.state.master.is_none()
            && self.protected_boss.as_ref().is_some_and(|room| {
                room.actors.contains(&current.actor) && room.sapling_policy == current.state.policy
            })
    }

    pub(super) fn protected_boss_has_barrier(&self, actor: ExactActorRef) -> bool {
        self.protected_boss
            .as_ref()
            .is_some_and(|room| room.boss == actor && room.next_damage.is_none())
    }

    fn set_protected_boss_attackable(
        &mut self,
        boss: ExactActorRef,
        attackable: bool,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(boss)?;
        let index = self.carrier.validate_ref(&self.continuity, boss.0)?;
        let Slot::CreatureOccupied {
            companion: Some(companion),
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        Arc::make_mut(&mut companion.policy).flags.attackable = attackable;
        Ok(())
    }

    pub fn open_protected_boss(
        &mut self,
        speaker: ExactActorRef,
        session: GameSessionId,
        text: &str,
        now: u64,
    ) -> Result<bool, CarrierError> {
        let Some(room) = &self.protected_boss else {
            return Ok(false);
        };
        if room.next_damage.is_some() || !text.trim().eq_ignore_ascii_case(INCANTATION) {
            return Ok(false);
        }
        self.owner_fence()?;
        if self
            .player_control_facts(speaker, session)?
            .control_loss
            .is_some()
        {
            return Ok(false);
        }
        let at = self.read_actor_position(speaker)?.position();
        let boss = room.boss;
        let target = self.read_actor_position(boss)?.position();
        if at.floor != target.floor || at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) > 3 {
            return Ok(false);
        }
        self.set_protected_boss_attackable(boss, true)?;
        if let Some(room) = &mut self.protected_boss {
            room.next_damage = Some(now.saturating_add(TURN_US));
        }
        Ok(true)
    }

    pub fn drive_protected_boss(&mut self, now: u64) -> Result<(), CarrierError> {
        let Some(room) = &self.protected_boss else {
            return Ok(());
        };
        let Some(due) = room.next_damage.filter(|due| *due <= now) else {
            return Ok(());
        };
        if self.companion_snapshot(room.boss).is_err() {
            return Ok(());
        }
        let actors: Vec<_> = room
            .actors
            .iter()
            .copied()
            .filter(|actor| self.companion_snapshot(*actor).is_ok())
            .collect();
        let occurrence = due.to_be_bytes();
        self.borrow_exact_actor_commit_at_us(now)
            .commit_raw_creature_damage_batch(
                &actors,
                OwnerDamageCommand {
                    target: SAPLING.as_bytes(),
                    occurrence: &occurrence,
                    binding: b"yselda-sapling-pressure",
                    damage: PRESSURE,
                },
                |_| Ok(()),
            )?;
        if let Some(room) = &mut self.protected_boss {
            room.next_damage = Some(due.saturating_add(TURN_US));
        }
        Ok(())
    }

    pub fn is_protected_boss_actor(&self, actor: ExactActorRef) -> bool {
        self.protected_boss
            .as_ref()
            .is_some_and(|room| room.actors.contains(&actor))
            && self.companion_snapshot(actor).is_ok()
    }

    /// The caller freezes this on the lethal owner turn, before room teardown.
    pub fn protected_boss_outcome(&self, boss: ExactActorRef) -> Option<bool> {
        let room = self.protected_boss.as_ref()?;
        (room.boss == boss && room.next_damage.is_some() && self.retains_corpse_projection(boss))
            .then(|| {
                protected_survive(&room.actors, |actor| self.companion_snapshot(actor).is_ok())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_boss_requires_every_original_member_alive() {
        assert!(protected_survive(&[1, 2, 3, 4], |actor| (1..=4).contains(&actor)));
        assert!(!protected_survive(&[1, 2, 3, 4], |actor| [1, 2, 4, 5].contains(&actor)));
        assert!(!protected_survive::<u8>(&[], |_| true));
    }
}
