//! Full weekly/bounty Task Board. All actions share one fenced durable owner.
use std::sync::Arc;

use super::{
    ComposedFreshAdmission, capabilities::OfferedCapability, connection::AdmittedSession,
    operator_event,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceRewardOccurrence,
};
use crate::durability::quest_state::QuestCause;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::{TaskBoardCatalogue, TaskBoardCommand, TaskBoardCommit};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;
use oteryn_protocol_oteryn::task_board as wire;

#[cfg(test)]
tokio::task_local! {
    pub(super) static TASK_BOARD_LOST_ACK: ();
    pub(super) static TASK_BOARD_FEE_READ:
        (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>);
}

#[path = "bounty_talisman.rs"]
pub(super) mod bounty_talisman;
#[path = "task_board_projection.rs"]
pub(super) mod projection;
#[path = "task_board_quest_entries.rs"]
pub(super) mod quest_entries;
#[path = "task_board/soulseals.rs"]
pub(crate) mod soulseals;

#[derive(Debug)]
pub enum TaskBoardReply {
    Rejected,
    Payload(Vec<u8>),
    Delivered(Vec<u8>),
    Unavailable,
}

/// Preserve the bundle-world rollout gate from the capability fragment.
pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|capability| {
            available
                || !matches!(
                    capability.id,
                    wire::CAPABILITY_TASK_BOARD_V1
                        | wire::full::CAPABILITY_WEEKLY_RESULTS_V1
                        | wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1
                        | wire::full::CAPABILITY_TASK_BOARD_MARKERS_V1
                        | wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1
                )
        })
        .collect()
}

pub(super) fn decode_action(payload: &[u8]) -> Option<(TaskBoardAction, bool)> {
    if let Ok(request) = wire::full::decode_request(payload) {
        let slot = u8::try_from(request.selection).ok()?;
        let action = match request.action {
            4 => TaskBoardAction::Query,
            5 => TaskBoardAction::StartWeekly { difficulty: slot },
            6 => TaskBoardAction::Deliver { slot },
            7 => TaskBoardAction::OpenBounty,
            8 => TaskBoardAction::SelectBounty { slot },
            9 => TaskBoardAction::ClaimBounty,
            10 => TaskBoardAction::ChangeBountyDifficulty { difficulty: slot },
            11 => TaskBoardAction::RerollBounty,
            13 => TaskBoardAction::SetPreferred {
                slot,
                race: (!request.race.is_empty()).then_some(request.race),
            },
            14 => TaskBoardAction::SetUnwanted {
                slot,
                race: (!request.race.is_empty()).then_some(request.race),
            },
            15 => TaskBoardAction::UnlockList,
            16 => TaskBoardAction::BuyShop {
                offer: request.selection,
            },
            17 => TaskBoardAction::BuyTalisman,
            18 => TaskBoardAction::UpgradeTalisman { path: slot },
            19 => TaskBoardAction::SetElite { enabled: slot == 1 },
            wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN => TaskBoardAction::ClaimDailyBountyToken,
            _ => return None,
        };
        return Some((action, false));
    }
    let request = wire::decode_task_board_request(payload).ok()?;
    let action = match request.action {
        0 => TaskBoardAction::Query,
        1 | 2 => TaskBoardAction::RefuseLegacy {
            action: request.action,
            task: request.task,
        },
        3 => TaskBoardAction::UpgradeTalisman {
            path: request.task.checked_sub(1)?,
        },
        _ => return None,
    };
    Some((action, true))
}

pub(super) struct CachedCatalogue {
    native_digest: [u8; 32],
    catalogue: Arc<TaskBoardCatalogue>,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static TASK_BOARD_REVISION_READ_COMMIT_LOSS: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn task_board_catalogue(&self) -> Option<TaskBoardCatalogue> {
        let mut catalogue =
            TaskBoardCatalogue::try_from(self.active_generation?.native_gameplay()?).ok()?;
        catalogue.gameplay_content_revision =
            self.quest_catalogue.as_ref()?.content_revision().to_owned();
        Some(catalogue)
    }

    pub(super) fn shared_task_board_catalogue(&self) -> Option<Arc<TaskBoardCatalogue>> {
        let native_digest = self.active_generation?.native_gameplay()?.source_digest();
        let revision = self.quest_catalogue.as_ref()?.content_revision();
        let mut cached = self.states.task_board_catalogue.lock().ok()?;
        if let Some(entry) = cached.as_ref()
            && entry.native_digest == native_digest
            && entry.catalogue.gameplay_content_revision == revision
        {
            return Some(Arc::clone(&entry.catalogue));
        }
        let catalogue = Arc::new(self.task_board_catalogue()?);
        *cached = Some(CachedCatalogue {
            native_digest,
            catalogue: Arc::clone(&catalogue),
        });
        Some(catalogue)
    }

    pub(super) async fn task_board_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TaskBoardReply {
        if kind == wire::soulpit::COMMAND_TYPE {
            self.soulseal_wire(admitted, id, payload).await
        } else {
            self.normal_task_board_wire(admitted, id, kind, payload)
                .await
        }
    }
    pub(super) async fn normal_task_board_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TaskBoardReply {
        let Some((action, legacy)) = decode_action(payload) else {
            return TaskBoardReply::Rejected;
        };
        let results_query = kind == wire::full::COMMAND_WEEKLY_RESULTS;
        let elite_command = kind == wire::full::COMMAND_ELITE_BOUNTY;
        let daily_command = kind == wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN;
        let daily_capability = admitted
            .continuity
            .selected_capabilities
            .contains(wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1);
        if daily_command != (action == TaskBoardAction::ClaimDailyBountyToken)
            || (daily_command && !daily_capability)
        {
            return TaskBoardReply::Rejected;
        }
        if (kind != wire::COMMAND_TYPE_TASK_BOARD
            && !results_query
            && !elite_command
            && !daily_command)
            || (results_query
                && (legacy
                    || action != TaskBoardAction::Query
                    || !admitted
                        .continuity
                        .selected_capabilities
                        .contains(wire::full::CAPABILITY_WEEKLY_RESULTS_V1)))
        {
            return TaskBoardReply::Rejected;
        }
        if (elite_command
            && (legacy
                || !matches!(
                    action,
                    TaskBoardAction::Query | TaskBoardAction::SetElite { .. }
                )
                || !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::full::CAPABILITY_WEEKLY_RESULTS_V1)))
            || (!elite_command && matches!(action, TaskBoardAction::SetElite { .. }))
        {
            return TaskBoardReply::Rejected;
        }
        let Some(item_fence) = admitted.item_fence else {
            return TaskBoardReply::Rejected;
        };
        let Ok(command) = CommandId::new(id) else {
            return TaskBoardReply::Rejected;
        };
        let Some(catalogue) = self.shared_task_board_catalogue() else {
            return TaskBoardReply::Rejected;
        };
        let markers_selected = admitted
            .continuity
            .selected_capabilities
            .contains(wire::full::CAPABILITY_TASK_BOARD_MARKERS_V1);
        let include_daily_bounty_claimed = admitted
            .continuity
            .selected_capabilities
            .contains(wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1);
        let markers_generation_is_current = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_TASK_BOARD_V1)
                || item_fence.game_session_id != admitted.game_session_id
                || item_fence.connection_generation.get()
                    != admitted.continuity.connection_generation
                || admitted.world_id != binding.world_id()
                || Some(admitted.channel_id) != binding.channel_id()
                || item_fence.runtime_scope != binding.runtime_scope()
                || item_fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !admitted.runtime_actor.is_some_and(|actor| {
                    runtime
                        .player_control_facts(actor, admitted.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                })
            {
                return TaskBoardReply::Rejected;
            }
            markers_selected
                && super::item_ref_admission::pinned_index(&runtime, self.active_generation).is_some()
        };
        // Every contributor and shared-XP member can own task credit from another
        // principal's queue. Drain it before changing the board, then retain the
        // lane only after checking that no intervening death remains unresolved.
        let permit = match self.task_board_lane_after_kills().await {
            super::CheckoutOutcome::Acquired(Some(permit)) => permit,
            super::CheckoutOutcome::Acquired(None) => return TaskBoardReply::Rejected,
            super::CheckoutOutcome::Busy(busy) => {
                super::park_command(busy);
                return TaskBoardReply::Unavailable;
            }
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return TaskBoardReply::Rejected;
            }
        };
        let fence = self
            .current_quest_fence_durable(admitted.game_session_id)
            .await;
        let Some(Some(fence)) =
            super::flag_lane_checkout(super::CheckoutResult::classify(fence).checkout_outcome())
        else {
            return TaskBoardReply::Rejected;
        };
        if fence.character_id.as_bytes() != item_fence.character_id.as_bytes()
            || fence.connection_generation != item_fence.connection_generation
            || fence.character_lease_generation != item_fence.character_lease_generation
            || fence.runtime_scope != item_fence.runtime_scope
            || fence.scope_ownership_generation != item_fence.scope_ownership_generation
        {
            return TaskBoardReply::Rejected;
        }
        let fee_change = if action == TaskBoardAction::BuyTalisman {
            // A failed fee pre-read stops the purchase before the writer is called.
            let backpack = match self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
            {
                Ok(backpack) => backpack,
                Err(_) => return TaskBoardReply::Rejected,
            };
            #[cfg(test)]
            if let Ok((read, bind)) =
                TASK_BOARD_FEE_READ.try_with(|(read, bind)| (Arc::clone(read), Arc::clone(bind)))
            {
                read.notify_one();
                bind.notified().await;
            }
            let runtime = self.runtime.lock().await;
            super::charm_progression::fee_change(
                self,
                &runtime,
                backpack.as_ref(),
                [
                    super::npc_trade_command::derived(
                        b"taskboard:change:platinum",
                        admitted.game_session_id,
                        id,
                    ),
                    super::npc_trade_command::derived(
                        b"taskboard:change:gold",
                        admitted.game_session_id,
                        id,
                    ),
                ],
            )
        } else {
            None
        };
        let programme_acceptance = matches!(action, TaskBoardAction::StartWeekly { .. });
        let delivery = matches!(action, TaskBoardAction::Deliver { .. });
        let request = TaskBoardCommand {
            fee_change,
            cause: QuestCause::Command(CommandRef::new(admitted.game_session_id, command)),
            action,
            payload_binding: payload.to_vec(),
        };
        if !self.bind_use_receipt_owner(
            super::connection::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: id,
                item_fence: Some(item_fence),
            },
            Some(super::session_ingress::UseReceipt::TaskBoard),
        ) {
            return TaskBoardReply::Rejected;
        }
        let operation = self.commit_task_board(fence, request, Some(&permit));
        #[cfg(test)]
        let operation = async {
            if let Ok(armed) = TASK_BOARD_REVISION_READ_COMMIT_LOSS.try_with(Clone::clone) {
                crate::durability::with_commit_transport_loss(armed, operation).await
            } else {
                operation.await
            }
        };
        let result = match operation.await {
            Ok(result) => result,
            Err(CharacterProgressionError::TaskBoardReadFailed(_)) => {
                super::command_write::record_read_failed();
                return TaskBoardReply::Rejected;
            }
            Err(CharacterProgressionError::Unavailable(
                crate::durability::DurabilityError::CommitTransactionTimeout | crate::durability::DurabilityError::CommitRejected,
            )) => return TaskBoardReply::Rejected,
            Err(CharacterProgressionError::Unavailable(error)) => {
                super::flag_checkout(error);
                return TaskBoardReply::Unavailable;
            }
            Err(_) => return TaskBoardReply::Unavailable,
        };
        #[cfg(test)]
        if TASK_BOARD_LOST_ACK.try_with(|()| ()).is_ok() {
            return TaskBoardReply::Unavailable;
        }
        drop(permit);
        let quest_entry_committed = super::without_command_parking(async {
            self.refresh_quest_session(admitted.game_session_id, false)
                .await;
            if programme_acceptance
                && result.refusal.is_none()
                && let Some(actor) = admitted.runtime_actor
            {
                return quest_entries::after_acceptance(
                    self,
                    actor,
                    super::connection::UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: id,
                        item_fence: Some(item_fence),
                    },
                )
                .await;
            }
            true
        })
        .await;
        if !quest_entry_committed {
            return TaskBoardReply::Unavailable;
        }
        // Encode the immutable receipt view, not a new read that could change the replay response.
        let encoded = if legacy {
            projection::legacy(&result).and_then(|reply| wire::encode_task_board_reply(&reply).ok())
        } else {
            projection::full(
                &result,
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::full::CAPABILITY_WEEKLY_RESULTS_V1),
                daily_capability.then_some(&catalogue.items),
            )
            .and_then(|reply| {
                let markers = if markers_selected {
                    let generation = self
                        .active_generation
                        .filter(|_| markers_generation_is_current)
                        .and_then(|active| {
                            let digest = active.identity().server_artifact_digest();
                            (Some(digest) == catalogue.content_generation).then_some((
                                digest,
                                super::charm_progression::canonical_races()?,
                                active.native_gameplay()?.creature_profiles(),
                            ))
                        });
                    projection::markers(
                        &result,
                        generation.map(|(digest, races, _)| (digest, races)),
                        |key, revision| {
                            catalogue
                                .creatures
                                .binary_search_by(|creature| creature.race.as_str().cmp(key))
                                .is_ok()
                                && generation.is_some_and(|(_, _, profiles)| {
                                    profiles.records.iter().any(|record| {
                                        let target = &record.profile.target;
                                        target.key == key && target.revision == revision
                                    })
                                })
                        },
                    )
                } else {
                    wire::full::Markers::default()
                };
                wire::full::encode_reply_with_extensions(&reply, markers, include_daily_bounty_claimed)
                    .ok()
            })
        };
        encoded.map_or(TaskBoardReply::Unavailable, |payload| {
            if delivery && result.refusal.is_none() {
                TaskBoardReply::Delivered(payload)
            } else {
                TaskBoardReply::Payload(payload)
            }
        })
    }

    async fn commit_task_board(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: TaskBoardCommand,
        permit: Option<&SpellLanePermit>,
    ) -> Result<TaskBoardCommit, CharacterProgressionError> {
        let catalogue = match self.shared_task_board_catalogue() {
            Some(catalogue) => catalogue,
            None if matches!(request.action, TaskBoardAction::CreditKill { .. }) => {
                Arc::new(TaskBoardCatalogue {
                    content_generation: None,
                    creatures: Vec::new(),
                    content_revision: String::new(),
                    items: std::collections::BTreeMap::new(),
                    cosmetics: None,
                    gameplay_content_revision: String::new(),
                    progression: None,
                })
            }
            None => return Err(CharacterProgressionError::InvalidInput),
        };
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let result = slot
            .commit_task_board(
                self.root,
                self.character,
                self.holder,
                fence,
                request,
                catalogue,
                permit,
            )
            .await;
        drop(slot);
        // Only a changed title source needs enrichment. Keep its database work on the
        // existing actor cadence, away from board queries, refusals and receipt replays.
        if let Ok(commit) = &result
            && !commit.replayed
            && commit.transition.as_ref().is_some_and(|transition| {
                transition.changes.iter().any(|change| {
                    change.track == oteryn_gameplay_quests::quest::task_board::POINTS
                        && change.before != change.after
                })
            })
        {
            self.states.title_refresh.mark([fence.character_id]);
        }
        if let Err(error) = &result {
            operator_event(&format!("task_board_write_failed reason={error:?}"));
        }
        result
    }

    /// Credit every eligible recipient with the already memoized per-Character death occurrence.
    /// A failed write retains the kill-settle work for retry under the same occurrence.
    #[cfg(test)]
    pub(super) async fn credit_task_board_kill(
        &self,
        fence: CurrentCharacterGameplayFence,
        race: &str,
        occurrence: [u8; 16],
    ) -> bool {
        self.credit_task_board_kill_durable(fence, race, occurrence).await.is_ok()
    }

    pub(super) async fn credit_task_board_kill_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        race: &str,
        occurrence: [u8; 16],
    ) -> Result<(), crate::durability::character_progression::CharacterProgressionError> {
        let occurrence = ExperienceRewardOccurrence::from_bytes(occurrence)?;
        let session = fence.game_session_id;
        let request = TaskBoardCommand {
            cause: QuestCause::CreatureDeath(occurrence),
            action: TaskBoardAction::CreditKill {
                race: race.to_owned(),
            },
            payload_binding: Vec::new(),
            fee_change: None,
        };
        let commit = match self.commit_task_board(fence, request, None).await {
            Ok(commit) => commit,
            Err(error) => {
                self.schedule_quest_refresh(session);
                return Err(error);
            }
        };
        if commit.replayed || commit.transition.is_some() {
            self.refresh_quest_session(session, false).await;
        } else {
            // XP and other owners can advance the character before a no-op credit.
            // Keep callbacks current without consuming the owner cadence's pending work.
            self.reload_quest_copy(session).await;
        }
        Ok(())
    }
}

macro_rules! authority_methods {
    () => {
        fn task_board_available(&self) -> bool { false }
        fn task_board_command(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _id:u64, _kind:u32, _payload:&[u8]) -> impl std::future::Future<Output=$crate::gameplay_transport::task_board::TaskBoardReply> {
            async { $crate::gameplay_transport::task_board::TaskBoardReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn task_board_available(&self) -> bool {
            self.shared_task_board_catalogue().is_some()
        }
        async fn task_board_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> task_board::TaskBoardReply {
            self.task_board_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "task_board_tests.rs"]
mod tests;
