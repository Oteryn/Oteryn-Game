//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.
use super::ComposedFreshAdmission;
use crate::durability::{DurabilityError, pvp_live, spell_item_transaction as item_tx};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_combat_rules::pvp::{ExpertMode as RuleMode, WorldPvpType};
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

use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

pub(super) fn root_refusal(error: &DurabilityError) -> RefusalDetail {
    if error.is_holder_unavailable() || matches!(error, DurabilityError::RootPassDeadlineExceeded) {
        RefusalDetail::Busy
    } else {
        RefusalDetail::Unavailable
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn publish_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        requested: Option<ExpertFightModes>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<Result<ExpertFightModes, RefusalDetail>, DurabilityError> {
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
                return Ok(Err(RefusalDetail::AuthorityChanged));
            };
            let control = runtime
                .player_control_facts(actor, session)
                .map_err(|_| unavailable())?;
            if control.control_loss.is_some() {
                return Ok(Err(RefusalDetail::AuthorityChanged));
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
            .await
            .inspect_err(|error| {
                if let Some(busy) = super::checkout_outcome(error) {
                    super::flag_busy(busy);
                }
            })?
            .ok_or(DurabilityError::Unavailable)?;
        let command = CommandRef::new(
            session,
            CommandId::new(command_id).map_err(|_| unavailable())?,
        );
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let mut owner = self;
        pass.run_with_context(&mut owner, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                sqlx::query("SET LOCAL lock_timeout = '1ms'")
                    .execute(&mut *tx)
                    .await?;
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence.item_fence(),
                    command,
                    pin,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let (world, black) = pvp_live::read_expert_pvp_context_in_transaction(
                    &mut tx, owner.root, &authority,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                #[cfg(test)]
                if requested.is_some() {
                    super::rune_use_bridge::test_faults::after_read(
                        super::rune_use_bridge::test_faults::Read::Expert,
                    )
                    .await;
                }
                let result = {
                    let runtime = owner.runtime.try_lock().map_err(|_| unavailable())?;
                    let states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| unavailable())?;
                    let mut attack = owner.states.attack.try_lock().map_err(|_| unavailable())?;
                    let binding = runtime.binding();
                    if runtime.player_control_facts(actor, session) != Ok(control)
                        || runtime.owner_fence().is_err()
                        || runtime.content_pin().server_artifact_digest() != pin
                        || !states.current_cooldown_transport(
                            actor,
                            session,
                            fence.connection_generation.get(),
                        )
                        || !runtime
                            .bound_attacker_lease(actor, session)
                            .is_ok_and(|lease| {
                                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                    && lease.generation() == fence.character_lease_generation
                            })
                        || binding.runtime_scope() != fence.runtime_scope
                        || binding.scope_generation() != fence.scope_ownership_generation
                        || states
                            .get(&runtime, actor, session)
                            .map(|state| state.revision())
                            != Some(state_revision)
                        || attack.expert_modes(actor, session) != before
                    {
                        return Err(unavailable());
                    }
                    let mut modes = requested.unwrap_or(before);
                    // Global fixes Hardcore to Red Fist; ignore the requested expert choice there.
                    if world.is_hardcore() {
                        modes.expert = ExpertMode::RedFist;
                        modes.modes.secure = false;
                    } else if world == WorldPvpType::Optional {
                        // Expert controls are disabled outside Open PvP; ignore the requested choice.
                        modes.expert = ExpertMode::Dove;
                    } else if world == WorldPvpType::RetroOpen {
                        modes.expert = ExpertMode::RedFist;
                    } else if black && modes.expert == ExpertMode::RedFist {
                        if requested.is_some() {
                            return Ok(Err(RefusalDetail::BlackSkullModeRestricted));
                        }
                        modes.expert = ExpertMode::Dove;
                    }
                    attack
                        .set_expert_modes(&runtime, actor, session, modes)
                        .then_some(modes)
                        .ok_or(RefusalDetail::AuthorityChanged)
                };
                // This was a read transaction. Returning its locks cannot undo publication.
                drop(tx);
                Ok(result)
            })
        })
        .await
    }

    pub(super) async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        self.set_expert_fight_modes_with_refusal(actor, session, command_id, modes)
            .await
            .map(|outcome| outcome.unwrap_or(AttackIntentDisposition::Rejected))
    }

    pub(super) async fn set_expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<Result<AttackIntentDisposition, RefusalDetail>, DurabilityError> {
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(permit) => permit,
            super::CheckoutOutcome::Busy(busy) => {
                super::flag_busy(busy);
                return Err(DurabilityError::RootNotReady);
            }
            super::CheckoutOutcome::Failed(error) => return Err(error),
        };
        self.publish_expert_modes(actor, session, command_id, Some(modes), &permit)
            .await
            .map(|r| r.map(|_| AttackIntentDisposition::Ok))
    }
    pub(super) async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        {
            // A House resident is outside the Channel's PvP publication. Its retained modes
            // are normalized by the Channel join that follows the House exit.
            let (runtime, _spells, attack) = self.runtime_with_combat_states().await;
            if let Ok(facts) = runtime.house_player_control_facts(actor, session) {
                return facts
                    .control_loss
                    .is_none()
                    .then(|| attack.expert_modes(actor, session));
            }
        }
        let permit = self.optional_spell_lane_permit().await?;
        self.publish_expert_modes(actor, session, 1, None, &permit)
            .await
            .ok()?
            .ok()
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::pvp::{
        PvpActor, PvpRefusal, PvpRelation, PvpTarget, check_pvp_legality,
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
