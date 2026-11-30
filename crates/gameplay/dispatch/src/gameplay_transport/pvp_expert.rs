//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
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

fn reject_expert_modes(reason: &'static str) -> AttackIntentDisposition {
    super::transport_diagnostic(&format!("expert_fight_modes refused reason={reason}"));
    AttackIntentDisposition::Rejected
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn expert_content_digest(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<[u8; 32]>, DurabilityError> {
        let runtime = self.runtime.lock().await;
        let states = self
            .states
            .spell_states
            .try_lock()
            .map_err(|_| DurabilityError::Unavailable)?;
        Ok(states
            .get(&runtime, actor, session)
            .map(|_| runtime.content_pin().server_artifact_digest()))
    }

    async fn expert_context(
        &self,
        budget: Option<&AdmissionRetryBudget<'_>>,
        session: GameSessionId,
        command_id: u64,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        content_digest: [u8; 32],
    ) -> Result<Option<(WorldPvpType, bool, u64)>, DurabilityError> {
        let fence = if let Some(budget) = budget {
            budget
                .retry_borrowing_holder(
                    async || {
                        tokio::time::timeout_at(
                            budget.deadline,
                            self.current_quest_fence_durable(session),
                        )
                        .await
                        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?
                    },
                    super::root_holder_busy,
                )
                .await?
        } else {
            self.root.read_command_gameplay_fence(self.character, session).await
                .map_err(|error| match error {
                    crate::durability::character_authority::CharacterAuthorityError::Unavailable(error) => error,
                    _ => DurabilityError::Unavailable,
                })?
        };
        let Some(fence) = fence else {
            return Ok(None);
        };
        let command = CommandRef::new(
            session,
            CommandId::new(command_id).map_err(|_| DurabilityError::Unavailable)?,
        );
        // Each checkout gets the same FIFO budget. The second pass reasserts the
        // item fence in SQL, so a busy checkout can retry without redoing the first pass.
        let pass = if let Some(budget) = budget {
            budget
                .retry_borrowing_holder(
                    async || self.root.try_issue_semantic_pass_by(budget.deadline),
                    super::root_holder_busy,
                )
                .await?
        } else {
            self.root.issue_command_semantic_pass().await?
        };
        let mut context = (self, permit);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit) = ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let result = async {
                    let authority = match item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        content_digest,
                    )
                    .await
                    {
                        Ok(authority) => authority,
                        Err(item_tx::SpellItemError::Rejected(_)) => {
                            return Ok(None);
                        }
                        Err(error) => return Err(error),
                    };
                    pvp_live::read_expert_pvp_context_in_transaction(
                        &mut tx, owner.root, &authority,
                    )
                    .await
                    .map(|(world, black)| Some((world, black, fence.connection_generation.get())))
                }
                .await;
                tx.rollback().await?;
                result.map_err(|error| match error {
                    item_tx::SpellItemError::Durability(error) => error,
                    item_tx::SpellItemError::Database(error) => error.into(),
                    _ => DurabilityError::Unavailable,
                })
            })
        })
        .await
    }

    pub(super) async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        mut modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        let permit = self.try_spell_lane_permit().await?;
        let Some(content_digest) = self.expert_content_digest(actor, session).await? else {
            return Ok(reject_expert_modes("session_stale"));
        };
        let Some((world, black, generation)) = self
            .expert_context(None, session, command_id, &permit, content_digest)
            .await?
        else {
            return Ok(reject_expert_modes("session_fence"));
        };

        // Recheck the exact runtime actor/session after the fenced SQL read.
        let runtime = self.runtime.lock().await;
        let states = self
            .states
            .spell_states
            .try_lock()
            .map_err(|_| DurabilityError::Unavailable)?;
        if states.get(&runtime, actor, session).is_none()
            || !states.current_cooldown_transport(actor, session, generation)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Ok(reject_expert_modes("session_stale"));
        }
        if runtime.content_pin().server_artifact_digest() != content_digest {
            return Err(DurabilityError::Unavailable);
        }
        // Global fixes Hardcore to Red Fist; ignore the requested expert choice there.
        if world == WorldPvpType::Hardcore {
            modes.expert = ExpertMode::RedFist;
            modes.modes.secure = false;
        } else if world == WorldPvpType::Optional {
            // Expert controls are disabled outside Open PvP; ignore the requested choice.
            modes.expert = ExpertMode::Dove;
        } else if black && modes.expert == ExpertMode::RedFist {
            return Ok(reject_expert_modes("black_skull"));
        }
        // No combat/skull lock on switching to peaceful modes is supported by the references.
        Ok(
            if self
                .states
                .attack
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?
                .set_expert_modes(&runtime, actor, session, modes)
            {
                AttackIntentDisposition::Ok
            } else {
                reject_expert_modes("runtime_state")
            },
        )
    }

    pub(super) async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        let permit = self.spell_lane_permit().await?;
        let content_digest = self.expert_content_digest(actor, session).await.ok()??;
        let (world, black, generation) = self
            .expert_context(Some(&budget), session, 1, &permit, content_digest)
            .await
            .ok()??;
        drop(budget);
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.try_lock().ok()?;
        states.get(&runtime, actor, session)?;
        runtime.player_control_facts(actor, session).ok()?;
        if !states.current_cooldown_transport(actor, session, generation) {
            return None;
        }
        if runtime.content_pin().server_artifact_digest() != content_digest {
            return None;
        }
        let mut attack = self.states.attack.try_lock().ok()?;
        let mut modes = attack.expert_modes(actor, session);
        match world {
            WorldPvpType::Hardcore => {
                modes.expert = ExpertMode::RedFist;
                modes.modes.secure = false;
            }
            WorldPvpType::Optional => modes.expert = ExpertMode::Dove,
            WorldPvpType::Open if black && modes.expert == ExpertMode::RedFist => {
                modes.expert = ExpertMode::Dove;
            }
            WorldPvpType::Open => {}
        }
        attack
            .set_expert_modes(&runtime, actor, session, modes)
            .then_some(modes)
    }
}

#[cfg(test)]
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
