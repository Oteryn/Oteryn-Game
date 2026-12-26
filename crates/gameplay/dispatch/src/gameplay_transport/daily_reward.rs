//! DAILY-1: real admitted commands and shrine USE. The spell lane holds position
//! stable through a claim; the native Root independently fences every DB pass.
use super::task_board::host::ComposedFreshAdmission;
use super::task_board::host::OfferedCapability;
use super::task_board::host::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use crate::content::daily_reward::DailyRewardContent;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::daily_reward_claim::{
    DailyRewardClaimError, DailyRewardClaimOutcome, DailyRewardClaimRequest,
};
use crate::durability::daily_reward_delivery::DailyRewardDeliveryPlan;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::daily_reward as wire;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_command_refusal_detail};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

// Catalog revisions can change rewards while the same claim intent remains replayable.
const DAILY_CLAIM_BINDING_REVISION: &[u8] = b"oteryn:daily-rewards.r3";

#[cfg(test)]
tokio::task_local! {
    pub(super) static DAILY_CLAIM_WRITE_GENERATION: crate::foundation::ConnectionGeneration;
}

#[derive(Default)]
pub(super) struct DailyRewardSessions(
    std::sync::Mutex<BTreeMap<GameSessionId, (ExactActorRef, u64)>>,
);

/// No-capability clients retain the existing empty rejection payload.
pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    command_type: u32,
    payload: &[u8],
    selected_capabilities: &[u32],
) -> Option<Vec<u8>> {
    if matches!(command_type, wire::returner::QUERY | wire::returner::CLAIM) {
        if command_type == wire::returner::QUERY && !payload.is_empty() {
            return None;
        }
        if command_type == wire::returner::CLAIM && wire::returner::decode_claim(payload).is_err() {
            return refusal(3);
        }
        return authority
            .daily_reward_returner(actor, command, command_type, payload)
            .await;
    }
    if matches!(
        command_type,
        wire::details::COMMAND_TYPE | wire::details::COMMAND_TYPE_WITH_RESET
    ) {
        if !payload.is_empty() {
            return None;
        }
        return authority
            .daily_reward_details(actor, command, command_type)
            .await;
    }
    let is_claim = matches!(
        command_type,
        wire::COMMAND_TYPE_DAILY_REWARD_CLAIM | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM
    );
    if wire::decode_daily_reward_query(payload).is_err() {
        return if is_claim { refusal(3) } else { None };
    }
    authority.daily_reward(actor, command, command_type, selected_capabilities).await
}

fn claim_refusal(selected_capabilities: &[u32], detail: RefusalDetail) -> Option<Vec<u8>> {
    let mut bytes = refusal(7)?;
    append_command_refusal_detail(&mut bytes, selected_capabilities, detail);
    Some(bytes)
}

fn refusal(disposition: u8) -> Option<Vec<u8>> {
    wire::DailyRewardResult {
        disposition,
        transaction_id: None,
    }
    .encode()
    .ok()
}

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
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

pub(super) fn result(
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

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn daily_content(
        &self,
    ) -> Option<(&NativeGameplayState, &'static DailyRewardContent)> {
        let native = self.active_generation?.native_gameplay()?;
        Some((native, DailyRewardContent::load(native)?))
    }

    // At most nine tiles and the map's own per-tile entry bound. A shrine is
    // recognized by the admitted production definition, never by client bytes.
    async fn daily_in_reach(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        content: &DailyRewardContent,
    ) -> bool {
        use crate::map::view::MapFacts;
        if self.states.spell_states.lock().await.is_dead(actor) {
            return false;
        }
        let mut runtime = self.runtime.lock().await;
        if runtime.player_control_facts(actor, session).is_err()
            || super::task_board::host::pinned_index(&runtime, self.active_generation).is_none()
        {
            return false;
        }
        if let Some(at) =
            super::task_board::host::bundle_map_position(&mut runtime, self.movement_cells(), actor)
        {
            let Some(index) =
                super::task_board::host::pinned_index(&runtime, self.active_generation)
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
                                    super::task_board::host::typed_definition(index, reference)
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
        if self.movement_cells().scope().coordinate_frame.as_str()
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
            .movement_cells()
            .index()
            .lookup(self.movement_cells().scope(), shrine_cell)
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

    pub(super) async fn open_daily_shrine(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let (_, content) = self.daily_content()?;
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
            let mut sessions = self.states.daily_rewards.0.lock().ok()?;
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

    pub(super) async fn daily_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        selected_capabilities: &[u32],
    ) -> Option<Vec<u8>> {
        let (_, content) = self.daily_content()?;
        let fence = command.item_fence?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let permit = self.optional_spell_lane_permit().await?;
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
                    runtime.player_control_facts(actor, command.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none()),
                    super::task_board::host::pinned_index(&runtime, self.active_generation)
                        .is_some(),
                )
            };
            if !controlled || self.states.spell_states.lock().await.is_dead(actor) {
                return if remote_query { None } else {
                    claim_refusal(selected_capabilities, RefusalDetail::NoPlayerControl)
                };
            }
            if !has_pinned_index {
                return if remote_query { None } else {
                    claim_refusal(selected_capabilities, RefusalDetail::ContentUnavailable)
                };
            }
        }
        let reachable = self
            .daily_in_reach(actor, command.game_session_id, content)
            .await;
        let opened = self
            .states
            .daily_rewards
            .0
            .lock()
            .ok()?
            .get(&command.game_session_id)
            .map(|(_, generation)| *generation)
            == Some(fence.connection_generation.get());
        let shrine_required = kind == wire::COMMAND_TYPE_DAILY_REWARD_CLAIM
            && (!opened || !reachable);
        let query = matches!(
            kind,
            wire::COMMAND_TYPE_DAILY_REWARD_QUERY | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY
        );
        // A wall query writes nothing and has no earlier view to fall back on: it waits for a
        // busy holder longer than one command window, without the lane other casts need.
        let permit = (!query).then_some(permit);
        let budget = if query {
            super::task_board::host::AdmissionRetryBudget::for_initial_read(self.root)
        } else {
            super::task_board::host::AdmissionRetryBudget::for_command(self.root)
        };
        let view = loop {
            match self
                .root
                .read_daily_reward_view(self.character, self.holder, fence, command_ref)
                .await
            {
                Ok(view) => break view,
                Err(error) => {
                    super::task_board::host::operator_event(&format!(
                        "event=daily_reward_refused phase=reward_view error={error:?} command_id={}",
                        command.command_id,
                    ));
                    let transient = matches!(&error, DailyRewardClaimError::Durability(error)
                        if super::task_board::host::transient_preparation(error));
                    // The unopened shrine cannot grant a reward. Keep typed
                    // authority/receipt outcomes when the durable view is readable.
                    if shrine_required && transient {
                        return refusal(4);
                    }
                    if transient
                        && budget
                            .retries_unavailable(
                                super::task_board::host::AdmissionRefusal::Unavailable,
                            )
                            .await
                    {
                        continue;
                    }
                    return if remote_query { None } else { refusal(5) };
                }
            }
        };
        self.states
            .resting_areas
            .install(command.game_session_id, actor, view.streak);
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
                    .states
                    .spell_states
                    .lock()
                    .await
                    .has_pending_spell_commit(actor, command.game_session_id);
                let busy_trade = self
                    .states
                    .player_trades
                    .transitioning(command.game_session_id);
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
            .states
            .player_trades
            .physical(command.game_session_id, None)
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
            let states = self.states.spell_states.lock().await;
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
        #[cfg(test)]
        let fence = DAILY_CLAIM_WRITE_GENERATION
            .try_with(|generation| crate::durability::item_transfer::CurrentCharacterItemFence {
                connection_generation: *generation,
                ..fence
            })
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
                &super::task_board::host::DailyRewardPremium(self.premium_coordinator),
            )
            .await;
        slot.observe_committed_action();
        drop(slot);
        match claimed {
            Ok(DailyRewardClaimOutcome::Committed(receipt)) => {
                drop(permit);
                Box::pin(self.refresh_quest_session(command.game_session_id, false)).await;
                self.states.resting_areas.install(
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
                super::task_board::host::flag_checkout(error);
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
macro_rules! authority_methods {
    () => {
        fn daily_reward_returner(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn daily_reward_details(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn daily_reward_available(&self) -> bool {
            false
        }
        fn daily_reward(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
            _selected_capabilities: &[u32],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn daily_reward_returner(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.daily_returner(actor, command, kind, payload).await
        }
        async fn daily_reward_details(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
        ) -> Option<Vec<u8>> {
            self.daily_details(actor, command, kind).await
        }
        fn daily_reward_available(&self) -> bool {
            self.daily_content().is_some()
        }
        async fn daily_reward(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            selected_capabilities: &[u32],
        ) -> Option<Vec<u8>> {
            self.daily_command(actor, command, kind, selected_capabilities).await
        }
    };
}
pub(super) use composed_methods;

#[path = "daily_reward/returner.rs"]
mod returner;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod picker_retired_tests {
    use super::*;

    /// WU26-05: the retired item picker commands are routed nowhere. Dispatch routes exactly
    /// the commands capability 182 owns, and neither picker command is among them, so the
    /// connection refuses both as unregistered without reaching the daily owner.
    #[test]
    fn daily_picker_commands_are_not_routed_after_rework() -> Result<(), Box<dyn std::error::Error>>
    {
        let mechanic = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/mechanics/0464-daily_reward_v2.mechanic"
        ));
        let routed = mechanic
            .lines()
            .find_map(|line| line.strip_prefix("commands="))
            .ok_or("daily mechanic commands")?
            .split(',')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()?;
        let owned: Vec<_> = oteryn_protocol_oteryn::capability_tables::GATED
            .iter()
            .filter(|(capability, _, _)| {
                matches!(
                    *capability,
                    wire::CAPABILITY_DAILY_REWARD_V2 | wire::CAPABILITY_DAILY_REWARD_ACCESS_V1
                )
            })
            .flat_map(|(_, commands, _)| commands.iter().copied())
            .collect();
        assert_eq!(routed, owned);
        assert_eq!(
            routed,
            [
                wire::COMMAND_TYPE_DAILY_REWARD_CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_QUERY,
                wire::details::COMMAND_TYPE,
                wire::returner::QUERY,
                wire::returner::CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY,
                wire::details::COMMAND_TYPE_WITH_RESET,
            ]
        );
        for retired in [wire::picker::QUERY, wire::picker::CLAIM] {
            assert!(
                !routed.contains(&retired),
                "picker command {retired} is not routed"
            );
        }
        Ok(())
    }
}
