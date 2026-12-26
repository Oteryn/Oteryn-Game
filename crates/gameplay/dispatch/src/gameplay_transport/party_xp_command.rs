//! Leader shared-XP setting through the existing CHAT command envelope and PARTY-1 writer.
//! `/sharedxp on` and `/sharedxp off` retain command 13's genuine session/CommandId receipt.
use super::chat_intent::host::ComposedFreshAdmission;
use super::chat_intent::host::PvpLockSource;
use crate::durability::{DurabilityError, spell_item_transaction as item_tx, world_party};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId, PartyAction};
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatIntentResult, ChatSpeechMode};
use sha2::{Digest, Sha256};

/// Whether a shared-XP toggle is refused for a fight. Canary's
/// `Game::playerEnableSharedPartyExperience` (`game.cpp:9786`) refuses `CONDITION_INFIGHT` only
/// outside `TILESTATE_PROTECTIONZONE`. An unknown cell keeps the refusal.
fn shared_xp_refused_in_fight(in_fight: bool, in_protection_zone: Option<bool>) -> bool {
    in_fight && in_protection_zone != Some(true)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn party_shared_xp_chat_command(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ChatIntent,
    ) -> Option<ChatIntentResult> {
        let ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text,
        } = intent
        else {
            return None;
        };
        let enabled = match text.trim() {
            "/sharedxp on" => true,
            "/sharedxp off" => false,
            _ => return None,
        };
        // A busy checkout is returned before the party transaction runs. Drop the
        // attempt's spell and runtime guards before waiting for the holder.
        let reply = super::chat_intent::host::AdmissionRetryBudget::for_command(self.root)
            .retry_command_guard(async || {
                self.party_shared_xp_attempt(actor, session, command_id, enabled)
                    .await
            })
            .await
            .unwrap_or(ChatIntentResult {
                disposition: ChatDisposition::ChatUnavailable,
                wait_seconds: 0,
            });
        Some(reply)
    }

    async fn party_shared_xp_attempt(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        enabled: bool,
    ) -> Result<ChatIntentResult, DurabilityError> {
        let result = |disposition| ChatIntentResult {
            disposition,
            wait_seconds: 0,
        };
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Ok(result(ChatDisposition::ChatUnavailable));
        };
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
            {
                return Err(error);
            }
            _ => return Ok(result(ChatDisposition::Rejected)),
        };
        let Ok(command) = CommandId::new(command_id) else {
            return Ok(result(ChatDisposition::Rejected));
        };
        let item_fence = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: fence.character_id,
            game_session_id: session,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
        };
        let mut runtime = self.runtime.lock().await;
        if runtime.assert_actor_spell_unreserved(actor).is_err()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|p| p.control_loss.is_none())
            || !runtime.bound_attacker_lease(actor, session).is_ok_and(|l| {
                l.character_id().as_bytes() == fence.character_id.as_bytes()
                    && l.generation() == fence.character_lease_generation
            })
        {
            return Ok(result(ChatDisposition::Rejected));
        }
        let in_protection_zone = super::chat_intent::host::qualified_protection_zone(
            &mut runtime,
            self.movement_cells(),
            actor,
        );
        let fight = self.combat_lock_fact(actor, session).await;
        if shared_xp_refused_in_fight(
            fight.pve_in_fight_until.is_some() || fight.pvp == PvpLockSource::LiveBlocked,
            in_protection_zone,
        ) {
            self.states.chat.push_party_spell_feedback(
                session,
                "You cannot change shared experience while in a fight.",
            );
            return Ok(result(ChatDisposition::Rejected));
        }
        let mut bytes = b"oteryn.party.shared-xp.v1".to_vec();
        bytes.push(u8::from(enabled));
        let binding: [u8; 32] = Sha256::digest(bytes).into();
        let mut ctx = (self, &permit, &item_fence);
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                super::chat_intent::host::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let applied = pass
            .run_with_context(&mut ctx, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, permit, fence) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        fence,
                        CommandRef::new(session, command),
                        binding,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let receipt = world_party::apply_world_party_command_in_transaction(
                        &mut tx,
                        &authority,
                        PartyAction::SetSharedExperience { enabled },
                        None,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let source = world_party::read_world_party_in_transaction(&mut tx, &authority)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let icon_recipients = if receipt.disposition == "APPLIED"
                        && !receipt.replayed
                        && let Some(party) =
                            source.party_id.filter(|id| receipt.party_id == Some(*id))
                    {
                        Some(
                            world_party::ingress::notify_party_icons_in_transaction(
                                &mut tx, &authority, party,
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?,
                        )
                    } else {
                        None
                    };
                    crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline)
                        .await?;
                    Ok((receipt.disposition, source, icon_recipients))
                })
            })
            .await;
        match applied {
            Ok((disposition, source, icon_recipients)) => {
                if let Some(tokens) = &icon_recipients {
                    self.states.party_icon_updates.publish(tokens);
                }
                self.states.kill_copies.forget_all();
                if runtime.project_world_party(actor, session, source).is_err() {
                    return Ok(result(ChatDisposition::ChatUnavailable));
                }
                let (disposition, text) = if disposition == "APPLIED" {
                    (
                        ChatDisposition::Ok,
                        if enabled {
                            "Shared experience enabled."
                        } else {
                            "Shared experience disabled."
                        },
                    )
                } else {
                    (
                        ChatDisposition::Rejected,
                        "Only the party leader can change shared experience.",
                    )
                };
                self.states.chat.push_party_spell_feedback(session, text);
                Ok(result(disposition))
            }
            Err(_) => Ok(result(ChatDisposition::ChatUnavailable)),
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::shared_xp_refused_in_fight;

    #[test]
    fn a_fight_refuses_the_shared_xp_toggle_only_outside_a_protection_zone() {
        assert!(shared_xp_refused_in_fight(true, Some(false)));
        assert!(shared_xp_refused_in_fight(true, None));
        assert!(!shared_xp_refused_in_fight(true, Some(true)));
        assert!(!shared_xp_refused_in_fight(false, Some(false)));
        assert!(!shared_xp_refused_in_fight(false, None));
    }
}
