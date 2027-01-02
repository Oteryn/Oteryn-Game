//! Full weekly/bounty Task Board. All actions share one fenced durable owner.
use std::sync::Arc;

use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceRewardOccurrence,
};
use crate::durability::quest_state::QuestCause;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::{TaskBoardCatalogue, TaskBoardCommand, TaskBoardCommit};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{
    AdmittedSession, OfferedCapability, Part, ProgressionHost, ProgressionOwner, Whose,
    operator_event,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::task_board::CachedCatalogue;
use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;
use oteryn_protocol_oteryn::task_board as wire;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TASK_BOARD_LOST_ACK: ();
    pub static TASK_BOARD_BEFORE_BIND:
        (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>);
}

#[path = "task_board_projection.rs"]
pub mod projection;
#[path = "task_board_quest_entries.rs"]
pub mod quest_entries;
pub mod soulseals;

#[derive(Debug)]
pub enum TaskBoardReply {
    Rejected,
    Payload(Vec<u8>),
    Delivered(Vec<u8>),
    Unavailable,
}

/// Preserve the bundle-world rollout gate from the capability fragment.
pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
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

pub fn decode_action(payload: &[u8]) -> Option<(TaskBoardAction, bool)> {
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
            17 => TaskBoardAction::RetiredTalismanPurchase,
            18 => TaskBoardAction::UpgradeTalisman { path: slot },
            19 => TaskBoardAction::SetElite { enabled: slot == 1 },
            wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN => TaskBoardAction::ClaimDailyBountyToken,
            wire::full::ACTION_REPLACE_OLDEST_BOUNTY_TOKEN => {
                TaskBoardAction::ReplaceOldestBountyToken
            }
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

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TASK_BOARD_REVISION_READ_COMMIT_LOSS: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub fn task_board_catalogue(&self) -> Option<TaskBoardCatalogue> {
        let mut catalogue =
            TaskBoardCatalogue::try_from(self.active_generation?.native_gameplay()?).ok()?;
        catalogue.gameplay_content_revision =
            self.quest_catalogue.as_ref()?.content_revision().to_owned();
        Some(catalogue)
    }

    pub fn shared_task_board_catalogue(&self) -> Option<Arc<TaskBoardCatalogue>> {
        let native_digest = self.active_generation?.native_gameplay()?.source_digest();
        let revision = self.quest_catalogue.as_ref()?.content_revision();
        let mut cached = self.host.task_board_catalogue_cache().lock().ok()?;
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

    pub async fn normal_task_board_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TaskBoardReply {
        // The canonical first field is the action. Avoid decoding normal commands twice.
        let catalogue_request = if payload.starts_with(&[8, wire::full::catalogue::ACTION]) {
            wire::full::decode_request(payload).ok()
        } else {
            None
        };
        let (action, legacy) = if catalogue_request.is_some() {
            if kind != wire::COMMAND_TYPE_TASK_BOARD {
                return TaskBoardReply::Rejected;
            }
            (TaskBoardAction::Query, false)
        } else if let Some(decoded) = decode_action(payload) {
            decoded
        } else {
            return TaskBoardReply::Rejected;
        };
        let results_query = kind == wire::full::COMMAND_WEEKLY_RESULTS;
        let elite_command = kind == wire::full::COMMAND_ELITE_BOUNTY;
        let daily_command = kind == wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN;
        let daily_capability = admitted
            .continuity
            .selected_capabilities
            .contains(wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1);
        let replace = action == TaskBoardAction::ReplaceOldestBountyToken;
        if daily_command != (action == TaskBoardAction::ClaimDailyBountyToken || replace)
            || (daily_command && !daily_capability)
            || (replace
                && !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1))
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
            let pinned = (markers_selected || catalogue_request.is_some())
                && crate::gameplay_transport::host::pinned_index(&runtime, self.active_generation)
                    .is_some();
            if catalogue_request.is_some() && !pinned {
                return TaskBoardReply::Rejected;
            }
            markers_selected && pinned
        };
        // Same immutable list as set_list. No receipt, XP lane or SQL required.
        if let Some(request) = catalogue_request {
            return projection::creature_page(
                catalogue.creatures.iter().map(|row| row.race.as_str()),
                request.selection,
                request.race,
            )
            .map_or(TaskBoardReply::Rejected, TaskBoardReply::Payload);
        }
        // Every contributor and shared-XP member can own task credit from another
        // principal's queue. Drain it before changing the board, then retain the
        // lane only after checking that no intervening death remains unresolved.
        let permit = match self.host.task_board_lane_after_kills().await {
            crate::gameplay_transport::host::CheckoutOutcome::Acquired(Some(permit)) => permit,
            crate::gameplay_transport::host::CheckoutOutcome::Acquired(None) => {
                return TaskBoardReply::Rejected;
            }
            crate::gameplay_transport::host::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::host::park_command(busy);
                return TaskBoardReply::Unavailable;
            }
            crate::gameplay_transport::host::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::host::report_checkout_failure(&error);
                return TaskBoardReply::Rejected;
            }
        };
        let fence = self
            .current_quest_fence_durable(admitted.game_session_id)
            .await;
        let Some(Some(fence)) = crate::gameplay_transport::host::flag_lane_checkout(
            crate::gameplay_transport::host::CheckoutResult::classify(fence).checkout_outcome(),
        ) else {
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
        let taken = action.clone();
        let delivery = matches!(action, TaskBoardAction::Deliver { .. });
        let request = TaskBoardCommand {
            cause: QuestCause::Command(CommandRef::new(admitted.game_session_id, command)),
            action,
            payload_binding: payload.to_vec(),
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok((ready, bind)) =
            TASK_BOARD_BEFORE_BIND.try_with(|(ready, bind)| (Arc::clone(ready), Arc::clone(bind)))
        {
            ready.notify_one();
            bind.notified().await;
        }
        if !self.host.bind_use_receipt_owner(
            crate::gameplay_transport::host::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: id,
                item_fence: Some(item_fence),
            },
            Some(crate::gameplay_transport::host::UseReceipt::TaskBoard),
        ) {
            return TaskBoardReply::Rejected;
        }
        let operation = self.commit_task_board(fence, request, Some(&permit));
        #[cfg(any(test, feature = "test-support"))]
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
                crate::gameplay_transport::host::record_read_failed();
                return TaskBoardReply::Rejected;
            }
            Err(CharacterProgressionError::Unavailable(
                crate::durability::DurabilityError::CommitTransactionTimeout
                | crate::durability::DurabilityError::CommitRejected,
            )) => return TaskBoardReply::Rejected,
            Err(CharacterProgressionError::Unavailable(error)) => {
                crate::gameplay_transport::host::flag_checkout(error);
                return TaskBoardReply::Unavailable;
            }
            Err(_) => return TaskBoardReply::Unavailable,
        };
        #[cfg(any(test, feature = "test-support"))]
        if TASK_BOARD_LOST_ACK.try_with(|()| ()).is_ok() {
            return TaskBoardReply::Unavailable;
        }
        drop(permit);
        let quest_entry_committed =
            crate::gameplay_transport::host::without_command_parking(async {
                self.host
                    .refresh_quest_session(admitted.game_session_id, false)
                    .await;
                if crate::durability::task_board::proves_quest_step(&taken, result.refusal.as_ref())
                    && let Some(actor) = admitted.runtime_actor
                {
                    return quest_entries::after_acceptance(
                        self,
                        actor,
                        crate::gameplay_transport::host::UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: id,
                            item_fence: Some(item_fence),
                        },
                        &taken,
                    )
                    .await;
                }
                true
            })
            .await;
        if !quest_entry_committed {
            // The close leaves the ordinal to the authenticated recovery; name why.
            operator_event("event=task_board_unavailable cause=quest_entry_after_commit");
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
                                crate::gameplay_transport::host::canonical_races()?,
                                active.native_gameplay()?,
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
                                && generation.is_some_and(|(_, _, native)| {
                                    native.creature_record_at(key, revision).is_some()
                                })
                        },
                    )
                } else {
                    wire::full::Markers::default()
                };
                wire::full::encode_reply_with_extensions(
                    &reply,
                    markers,
                    include_daily_bounty_claimed,
                )
                .ok()
            })
        };
        if encoded.is_none() {
            operator_event("event=task_board_unavailable cause=reply_not_encoded");
        }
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
        let writing = self
            .host
            .owner_copies()
            .writing(Whose::Session(fence.game_session_id), Part::Talisman);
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
        drop(writing);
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
            self.host.mark_title_refresh(fence.character_id);
        }
        if let Err(error) = &result {
            operator_event(&format!("task_board_write_failed reason={error:?}"));
        }
        result
    }

    /// Credit every eligible recipient with the already memoized per-Character death occurrence.
    /// A failed write retains the kill-settle work for retry under the same occurrence.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn credit_task_board_kill(
        &self,
        fence: CurrentCharacterGameplayFence,
        race: &str,
        occurrence: [u8; 16],
    ) -> bool {
        self.credit_task_board_kill_durable(fence, race, occurrence)
            .await
            .is_ok()
    }

    pub async fn credit_task_board_kill_durable(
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
        };
        let commit = match self.commit_task_board(fence, request, None).await {
            Ok(commit) => commit,
            Err(error) => {
                self.host.schedule_quest_refresh(session);
                return Err(error);
            }
        };
        if commit.replayed || commit.transition.is_some() {
            // The step may have used or ended what a kill reads: the bounty and its dust.
            self.host.forget_kill_copy(session);
            self.host.refresh_quest_session(session, false).await;
        } else {
            // XP and other owners can advance the character before a no-op credit.
            // Keep callbacks current without consuming the owner cadence's pending work.
            self.host.reload_quest_copy(session).await;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "task_board_tests.rs"]
mod tests;

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn task_board_wire(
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
}
