//! DAILY-1: real admitted commands and shrine USE. The spell lane holds position
//! stable through a claim; the native Root independently fences every DB pass.
use crate::content::daily_reward::DailyRewardContent;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::daily_reward_claim::{
    DailyRewardClaimError, DailyRewardClaimOutcome, DailyRewardClaimRequest,
};
use crate::durability::daily_reward_delivery::DailyRewardDeliveryPlan;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::OfferedCapability;
use crate::gameplay_transport::host::{AdmissionOwners, UseCommand, UseOutcome};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::daily_reward::DailyRewardSessions;
use oteryn_protocol_oteryn::daily_reward as wire;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_command_refusal_detail};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use sha2::{Digest, Sha256};

// Catalog revisions can change rewards while the same claim intent remains replayable.
const DAILY_CLAIM_BINDING_REVISION: &[u8] = b"oteryn:daily-rewards.r3";

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static DAILY_CLAIM_WRITE_GENERATION: crate::foundation::ConnectionGeneration;
}

fn claim_refusal(selected_capabilities: &[u32], detail: RefusalDetail) -> Option<Vec<u8>> {
    let mut bytes = refusal(7)?;
    append_command_refusal_detail(&mut bytes, selected_capabilities, detail);
    Some(bytes)
}

pub fn refusal(disposition: u8) -> Option<Vec<u8>> {
    wire::DailyRewardResult {
        disposition,
        transaction_id: None,
    }
    .encode()
    .ok()
}

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut result = base.to_vec();
    result.retain(|capability| {
        !matches!(
            capability.id,
            wire::CAPABILITY_DAILY_REWARD_V2 | wire::CAPABILITY_DAILY_REWARD_ACCESS_V1
        )
    });
    if available {
        for capability in [
            OfferedCapability {
                id: wire::CAPABILITY_DAILY_REWARD_V2,
                requires: &[],
            },
            OfferedCapability {
                id: wire::CAPABILITY_DAILY_REWARD_ACCESS_V1,
                requires: &[wire::CAPABILITY_DAILY_REWARD_V2],
            },
        ] {
            let at = result.partition_point(|entry| entry.id < capability.id);
            result.insert(at, capability);
        }
    }
    result
}

pub fn result(
    command_type: u32,
    payload: Option<Vec<u8>>,
) -> (crate::foundation::CommandStatus, Vec<u8>) {
    use crate::foundation::CommandStatus;
    match payload {
        Some(bytes) => (
            if matches!(
                command_type,
                wire::COMMAND_TYPE_DAILY_REWARD_CLAIM
                    | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM
                    | wire::returner::CLAIM
            ) && !matches!(bytes.get(1), Some(1 | 2))
            {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            bytes,
        ),
        None => (CommandStatus::Rejected, Vec::new()),
    }
}

pub fn daily_content<'o>(
    owners: &'o AdmissionOwners<'_, '_, '_>,
) -> Option<(&'o NativeGameplayState, &'static DailyRewardContent)> {
    let native = owners.active_generation?.native_gameplay()?;
    Some((native, DailyRewardContent::load(native)?))
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    // At most nine tiles and the map's own per-tile entry bound. A shrine is
    // recognized by the admitted production definition, never by client bytes.
    async fn daily_in_reach(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        content: &DailyRewardContent,
    ) -> bool {
        use crate::map::view::MapFacts;
        if self.host.spell_states().lock().await.is_dead(actor) {
            return false;
        }
        let mut runtime = self.runtime.lock().await;
        if runtime.player_control_facts(actor, session).is_err()
            || crate::gameplay_transport::host::pinned_index(&runtime, self.active_generation)
                .is_none()
        {
            return false;
        }
        if let Some(at) = crate::gameplay_transport::host::bundle_map_position(
            &mut runtime,
            &self.movement_cells,
            actor,
        ) {
            let Some(index) =
                crate::gameplay_transport::host::pinned_index(&runtime, self.active_generation)
            else {
                return false;
            };
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (Some(x), Some(y)) = (
                        at.at.x.checked_add(dx).and_then(|x| u16::try_from(x).ok()),
                        at.at.y.checked_add(dy).and_then(|y| u16::try_from(y).ok()),
                    ) else {
                        continue;
                    };
                    let Ok(floor) = i8::try_from(at.at.floor) else {
                        return false;
                    };
                    let pos = crate::map::overlay::TilePos { x, y, floor };
                    if let Some(tile) = at.map.overlay.base().tile(x, y, floor) {
                        for (ordinal, (id, _)) in tile
                            .ids()
                            .iter()
                            .zip(tile.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .enumerate()
                        {
                            let Ok(ordinal) = u8::try_from(ordinal) else {
                                break;
                            };
                            if let Some(facts) = at.map.facts.base_entry(pos, ordinal, *id)
                                && let oteryn_protocol_oteryn::world_map::MapDefinition::Item(
                                    reference,
                                ) = facts.definition
                                && let Some(definition) =
                                    crate::gameplay_transport::host::typed_definition(
                                        index, reference,
                                    )
                                && content.shrine_source_ids.iter().any(|id| {
                                    definition.production_key == format!("oteryn:item.tibia.i{id}")
                                })
                            {
                                return true;
                            }
                        }
                    }
                }
            }
            return false;
        }
        if self.movement_cells.scope().coordinate_frame.as_str()
            != content.entry_shrine.coordinate_frame
        {
            return false;
        }
        let shrine_cell = crate::content::LogicalCell {
            x: content.entry_shrine.x,
            y: content.entry_shrine.y,
            z: i32::from(content.entry_shrine.floor),
        };
        if self
            .movement_cells
            .index()
            .lookup(self.movement_cells.scope(), shrine_cell)
            != Ok(crate::content::CollisionClass::Walkable)
        {
            return false;
        }
        let Ok(position) = runtime.borrow_movement_position().read(actor) else {
            return false;
        };
        let p = position.position();
        p.floor == content.entry_shrine.floor
            && p.x.abs_diff(content.entry_shrine.x) <= 1
            && p.y.abs_diff(content.entry_shrine.y) <= 1
    }

    pub async fn open_daily_shrine(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let (_, content) = daily_content(self)?;
        if target.placement != content.entry_shrine.placement.as_bytes() {
            return None;
        }
        let fence = command.item_fence?;
        let reachable = target.expected_revision == 0
            && self
                .daily_in_reach(actor, command.game_session_id, content)
                .await;
        if reachable {
            let runtime = self.runtime.lock().await;
            let mut sessions = self.host.daily_rewards().0.lock().ok()?;
            sessions.retain(|session, (actor, _)| {
                runtime.player_control_facts(*actor, *session).is_ok()
            });
            sessions.insert(
                command.game_session_id,
                (actor, fence.connection_generation.get()),
            );
        }
        Some(UseOutcome {
            disposition: if reachable {
                UseDisposition::Committed
            } else {
                UseDisposition::TooFar
            },
            ..UseOutcome::rejected()
        })
    }

    pub async fn daily_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        selected_capabilities: &[u32],
    ) -> Option<Vec<u8>> {
        let (_, content) = daily_content(self)?;
        let fence = command.item_fence?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let permit = self.host.optional_spell_lane_permit().await?;
        let remote = matches!(
            kind,
            wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM
                | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY
        );
        let remote_query = kind == wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY;
        if remote {
            let (controlled, has_pinned_index) = {
                let runtime = self.runtime.lock().await;
                (
                    runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none()),
                    crate::gameplay_transport::host::pinned_index(&runtime, self.active_generation)
                        .is_some(),
                )
            };
            if !controlled || self.host.spell_states().lock().await.is_dead(actor) {
                return if remote_query {
                    None
                } else {
                    claim_refusal(selected_capabilities, RefusalDetail::NoPlayerControl)
                };
            }
            if !has_pinned_index {
                return if remote_query {
                    None
                } else {
                    claim_refusal(selected_capabilities, RefusalDetail::ContentUnavailable)
                };
            }
        }
        let reachable = self
            .daily_in_reach(actor, command.game_session_id, content)
            .await;
        let opened = self
            .host
            .daily_rewards()
            .0
            .lock()
            .ok()?
            .get(&command.game_session_id)
            .map(|(_, generation)| *generation)
            == Some(fence.connection_generation.get());
        let shrine_required =
            kind == wire::COMMAND_TYPE_DAILY_REWARD_CLAIM && (!opened || !reachable);
        let query = matches!(
            kind,
            wire::COMMAND_TYPE_DAILY_REWARD_QUERY | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY
        );
        // A wall query writes nothing and has no earlier view to fall back on: it waits for a
        // busy holder longer than one command window, without the lane other casts need.
        let mut permit = (!query).then_some(permit);
        let budget = if query {
            crate::gameplay_transport::host::AdmissionRetryBudget::for_initial_read(self.root)
        } else {
            crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root)
        };
        let view = loop {
            match self
                .root
                .read_daily_reward_view(self.character, self.holder, fence, command_ref)
                .await
            {
                Ok(view) => break view,
                Err(error) => {
                    crate::gameplay_transport::host::operator_event(&format!(
                        "event=daily_reward_refused phase=reward_view error={error:?} command_id={}",
                        command.command_id,
                    ));
                    let transient = matches!(&error, DailyRewardClaimError::Durability(error)
                        if crate::gameplay_transport::host::transient_preparation(error));
                    // The unopened shrine cannot grant a reward. Keep typed
                    // authority/receipt outcomes when the durable view is readable.
                    if shrine_required && transient {
                        return refusal(4);
                    }
                    if transient
                        && budget
                            .retries_unavailable(
                                crate::gameplay_transport::host::AdmissionRefusal::Unavailable,
                            )
                            .await
                    {
                        continue;
                    }
                    return if remote_query { None } else { refusal(5) };
                }
            }
        };
        self.host
            .install_resting_area(command.game_session_id, actor, view.streak);
        if query {
            let wall = wire::DailyRewardWall {
                lane_day: view.lane_day,
                streak: view.streak,
                jokers: view.jokers,
                claimed: view.receipt.is_some(),
                claim_enabled: opened && reachable && view.receipt.is_none(),
            };
            return if remote {
                let pending_spell = self
                    .host
                    .spell_states()
                    .lock()
                    .await
                    .has_pending_spell_commit(actor, command.game_session_id);
                let busy_trade = self
                    .host
                    .player_trade_transitioning(command.game_session_id);
                wall.encode_remote(
                    view.receipt.is_none()
                        && view.instant_access_tokens > 0
                        && !pending_spell
                        && !busy_trade,
                    view.instant_access_tokens,
                )
            } else {
                wall.encode()
            }
            .ok();
        }
        if !self
            .host
            .player_trade_physical(command.game_session_id, None)
        {
            return refusal(5);
        }
        // The claim binding identifies the route. The delivery plan pins the catalog separately.
        let mut binding = Sha256::new()
            .chain_update(b"oteryn:daily-reward:v2\0")
            .chain_update(DAILY_CLAIM_BINDING_REVISION);
        if remote {
            binding.update(b"\0remote");
        }
        let binding = binding.finalize().into();
        if let Some(receipt) = view.settled.or(view.receipt) {
            return refusal(if receipt.request_binding == binding {
                2
            } else {
                6
            });
        }
        if shrine_required {
            return refusal(4);
        }
        {
            let states = self.host.spell_states().lock().await;
            if states.has_pending_spell_commit(actor, command.game_session_id) {
                return claim_refusal(selected_capabilities, RefusalDetail::PendingAction);
            }
        }
        let plan = plan(content, view.lane_day, remote)?;
        let transaction_id = crate::operator_files::uuid_v7().ok()?;
        let request = DailyRewardClaimRequest {
            command: command_ref,
            reset_epoch: view.epoch,
            transaction_id,
            request_binding: binding,
        };
        #[cfg(any(test, feature = "test-support"))]
        let fence = DAILY_CLAIM_WRITE_GENERATION
            .try_with(
                |generation| crate::durability::item_transfer::CurrentCharacterItemFence {
                    connection_generation: *generation,
                    ..fence
                },
            )
            .unwrap_or(fence);
        // The claim may complete a quest step and advance the root revision.
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let claimed = self
            .root
            .commit_daily_reward_claim(
                self.character,
                self.holder,
                fence,
                request,
                plan,
                &crate::gameplay_transport::host::DailyRewardPremium(self.premium_coordinator),
            )
            .await;
        slot.observe_committed_action();
        drop(slot);
        let claimed = if matches!(
            claimed,
            Err(DailyRewardClaimError::Durability(
                crate::durability::DurabilityError::CommitOutcomeUnknown
            ))
        ) {
            // A spell lane permit forbids waiting for the holder to recover.
            drop(permit.take());
            match budget
                .retry_refused_pass(
                    |error| {
                        matches!(error, DailyRewardClaimError::Durability(error)
                        if crate::gameplay_transport::host::transient_preparation(error))
                    },
                    async || {
                        self.root
                            .read_daily_reward_view(self.character, self.holder, fence, command_ref)
                            .await
                    },
                )
                .await
                .ok()
                .and_then(|view| view.settled)
                .filter(|receipt| {
                    receipt.request_binding == binding && receipt.transaction_id == transaction_id
                }) {
                Some(receipt) => Ok(DailyRewardClaimOutcome::Committed(receipt)),
                None => {
                    crate::gameplay_transport::host::record_unresolved();
                    claimed
                }
            }
        } else {
            claimed
        };
        match claimed {
            Ok(DailyRewardClaimOutcome::Committed(receipt)) => {
                drop(permit);
                Box::pin(
                    self.host
                        .refresh_quest_session(command.game_session_id, false),
                )
                .await;
                self.host.install_resting_area(
                    command.game_session_id,
                    actor,
                    receipt.streak_after,
                );
                wire::DailyRewardResult {
                    disposition: 1,
                    transaction_id: Some(receipt.transaction_id),
                }
                .encode()
                .ok()
            }
            Ok(DailyRewardClaimOutcome::AlreadyClaimed(_)) => refusal(2),
            Err(DailyRewardClaimError::BindingMismatch) => refusal(6),
            Err(DailyRewardClaimError::InvalidRequest) => refusal(3),
            Err(DailyRewardClaimError::AuthorityRejected) => {
                claim_refusal(selected_capabilities, RefusalDetail::AuthorityChanged)
            }
            Err(DailyRewardClaimError::InstantAccessUnavailable) => refusal(4),
            Err(DailyRewardClaimError::Durability(error)) => {
                crate::gameplay_transport::host::flag_checkout(error);
                refusal(5)
            }
            Err(_) => refusal(5),
        }
    }
}

fn plan(content: &DailyRewardContent, day: u8, remote: bool) -> Option<DailyRewardDeliveryPlan> {
    content.reward(day, false)?;
    Some(DailyRewardDeliveryPlan {
        content_revision: content.revision.clone(),
        remote,
    })
}

#[path = "daily_reward/details.rs"]
mod details;

#[path = "daily_reward/returner.rs"]
mod returner;
