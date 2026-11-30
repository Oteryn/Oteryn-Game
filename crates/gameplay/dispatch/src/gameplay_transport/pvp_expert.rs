//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.
use super::ComposedFreshAdmission;
use crate::durability::character_equipment::read_cast_equipment_in_transaction;
use crate::durability::spell_field_policy::{
    FieldWorldType, read_world_field_policy_in_transaction,
};
use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_combat_rules::pvp::ExpertMode as RuleMode;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

pub(super) fn effective_mode(mode: ExpertMode, black: bool) -> RuleMode {
    match mode {
        ExpertMode::Dove => RuleMode::Dove,
        ExpertMode::WhiteHand => RuleMode::WhiteHand,
        ExpertMode::YellowHand => RuleMode::YellowHand,
        ExpertMode::RedFist if black => RuleMode::Dove,
        ExpertMode::RedFist => RuleMode::RedFist,
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn publish_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        requested: Option<ExpertFightModes>,
    ) -> Result<Option<ExpertFightModes>, DurabilityError> {
        let unavailable = || DurabilityError::Unavailable;
        let (control, pin, state_revision, before) = {
            let runtime = self.runtime.lock().await;
            // A competing owner should get its turn even if its second lock is busy.
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| unavailable())?;
            let attack = self.states.attack.try_lock().map_err(|_| unavailable())?;
            let Some(state) = states.get(&runtime, actor, session) else {
                return Ok(None);
            };
            let control = runtime
                .player_control_facts(actor, session)
                .map_err(|_| unavailable())?;
            if control.control_loss.is_some() {
                return Ok(None);
            }
            (
                control,
                runtime.content_pin().server_artifact_digest(),
                state.revision(),
                attack.expert_modes(actor, session),
            )
        };
        let fence = self
            .current_quest_fence_durable(session)
            .await?
            .ok_or_else(unavailable)?;
        let command = CommandRef::new(
            session,
            CommandId::new(command_id).map_err(|_| unavailable())?,
        );
        let pass = self.root.try_issue_semantic_pass()?;
        let mut owner = self;
        pass.run_with_context(&mut owner, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                sqlx::query("SET LOCAL lock_timeout = '1ms'").execute(&mut *tx).await.map_err(|_| unavailable())?;
                // The Character and current World policy fences remain locked through
                // publication. There are no key-33 Item operations in this command.
                read_cast_equipment_in_transaction(
                    &mut tx, owner.root, owner.character, owner.holder,
                    &fence.item_fence(), command, pin,
                ).await.map_err(|_| unavailable())?;
                let world = read_world_field_policy_in_transaction(
                    &mut tx, owner.root, fence.runtime_scope, fence.scope_ownership_generation.get(),
                ).await?.ok_or_else(unavailable)?.bind(&tx).mode();
                let black = sqlx::query_scalar::<_, bool>(
                    "SELECT COALESCE(skull=2 AND skull_until>clock_timestamp(),false) FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid FOR SHARE",
                ).bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut *tx).await?.unwrap_or(false);
                #[cfg(test)]
                if requested.is_some() {
                    super::rune_use_bridge::test_faults::after_read(super::rune_use_bridge::test_faults::Read::Expert).await;
                }
                // SQL still owns the Character and World fences. Acquire the
                // spell lane only if immediately free, so a spell holding it can
                // finish its own durability pass and the caller can retry.
                let _permit = tokio::time::timeout(
                    std::time::Duration::ZERO,
                    owner.spell_lane.acquire(),
                ).await.map_err(|_| unavailable())?.map_err(|_| unavailable())?;
                let result = {
                    let runtime = owner.runtime.try_lock().map_err(|_| unavailable())?;
                    let states = owner.states.spell_states.try_lock().map_err(|_| unavailable())?;
                    let mut attack = owner.states.attack.try_lock().map_err(|_| unavailable())?;
                    let binding = runtime.binding();
                    if runtime.player_control_facts(actor, session) != Ok(control)
                        || runtime.owner_fence().is_err()
                        || runtime.content_pin().server_artifact_digest() != pin
                        || !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
                        || !runtime.bound_attacker_lease(actor, session).is_ok_and(|lease| {
                            lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                && lease.generation() == fence.character_lease_generation
                        })
                        || binding.runtime_scope() != fence.runtime_scope
                        || binding.scope_generation() != fence.scope_ownership_generation
                        || states.get(&runtime, actor, session).map(|state| state.revision()) != Some(state_revision)
                        || attack.expert_modes(actor, session) != before
                    {
                        return Err(unavailable());
                    }
                    let mut modes = requested.unwrap_or(before);
                    match world {
                        FieldWorldType::PvpEnforced => {
                            modes.expert = ExpertMode::RedFist;
                            modes.modes.secure = false;
                        }
                        FieldWorldType::NoPvp => modes.expert = ExpertMode::Dove,
                        FieldWorldType::Pvp if black && modes.expert == ExpertMode::RedFist => {
                            if requested.is_some() {
                                return Ok(None);
                            }
                            modes.expert = ExpertMode::Dove;
                        }
                        FieldWorldType::Pvp => {}
                    }
                    attack.set_expert_modes(&runtime, actor, session, modes).then_some(modes)
                };
                // This was a read transaction. Returning its locks cannot undo publication.
                drop(tx);
                Ok(result)
            })
        }).await
    }

    pub(super) async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        Ok(
            match self
                .publish_expert_modes(actor, session, command_id, Some(modes))
                .await?
            {
                Some(_) => AttackIntentDisposition::Ok,
                None => AttackIntentDisposition::Rejected,
            },
        )
    }

    pub(super) async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        self.publish_expert_modes(actor, session, 1, None)
            .await
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::pvp::{
        PvpActor, PvpRefusal, PvpRelation, PvpTarget, WorldPvpType, check_pvp_legality,
    };

    #[test]
    fn pvp_expert_mode_matrix_keeps_party_guild_secure_and_skull_rules() {
        let target = PvpTarget {
            level: 20,
            in_protection_zone: false,
            on_no_pvp_tile: Some(false),
            marked: false,
        };
        let relation = PvpRelation {
            war_between: false,
            same_party_or_guild: Some(false),
            friendly_fire: false,
            target_aggressor_of_actor: false,
            target_aggressor_of_actor_group: false,
        };
        for (mode, neutral, group, marked) in [
            (ExpertMode::Dove, false, false, false),
            (ExpertMode::WhiteHand, false, true, false),
            (ExpertMode::YellowHand, false, true, true),
            (ExpertMode::RedFist, true, true, true),
        ] {
            let actor = PvpActor {
                level: 20,
                in_protection_zone: false,
                on_no_pvp_tile: Some(false),
                post_login_immune: false,
                black_skull: false,
                secure_mode: false,
                expert_mode: effective_mode(mode, false),
            };
            let check = |target: PvpTarget, relation: PvpRelation| {
                check_pvp_legality(WorldPvpType::Open, &actor, &target, &relation)
            };
            assert_eq!(
                check(target, relation).is_ok(),
                neutral,
                "{mode:?}: neutral"
            );
            assert!(
                check(
                    target,
                    PvpRelation {
                        target_aggressor_of_actor: true,
                        ..relation
                    }
                )
                .is_ok()
            );
            assert_eq!(
                check(
                    target,
                    PvpRelation {
                        target_aggressor_of_actor_group: true,
                        ..relation
                    }
                )
                .is_ok(),
                group
            );
            assert_eq!(
                check(
                    PvpTarget {
                        marked: true,
                        ..target
                    },
                    relation
                )
                .is_ok(),
                marked
            );
            // The same durable relation represents both party and guild allies.
            assert_eq!(
                check(
                    PvpTarget {
                        marked: true,
                        ..target
                    },
                    PvpRelation {
                        same_party_or_guild: Some(true),
                        target_aggressor_of_actor: true,
                        ..relation
                    }
                ),
                Err(PvpRefusal::PartyMember)
            );
            assert_eq!(
                check(
                    target,
                    PvpRelation {
                        same_party_or_guild: None,
                        ..relation
                    }
                ),
                Err(PvpRefusal::PartyState)
            );
            assert!(
                check_pvp_legality(WorldPvpType::Optional, &actor, &target, &relation).is_err()
            );
            assert!(check_pvp_legality(WorldPvpType::Hardcore, &actor, &target, &relation).is_ok());
            assert_eq!(
                check_pvp_legality(
                    WorldPvpType::Open,
                    &PvpActor {
                        secure_mode: true,
                        ..actor
                    },
                    &target,
                    &relation
                ),
                Err(PvpRefusal::SecureMode)
            );
            assert!(
                check_pvp_legality(
                    WorldPvpType::Open,
                    &PvpActor {
                        black_skull: true,
                        ..actor
                    },
                    &target,
                    &relation
                )
                .is_err()
            );
        }
        assert_eq!(effective_mode(ExpertMode::RedFist, true), RuleMode::Dove);
        assert_eq!(
            effective_mode(ExpertMode::YellowHand, true),
            RuleMode::YellowHand
        );
    }
}
