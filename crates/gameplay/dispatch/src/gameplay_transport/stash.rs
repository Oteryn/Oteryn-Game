//! Reachable native locker -> existing Character item fence -> stash conversion.
use super::ComposedFreshAdmission;
pub(super) mod browse;
use super::connection::UseCommand;
use super::equipment_move::native_for_move;
use super::item_ref_admission::NativeItemWeights;
use super::item_view::ItemKey;
use crate::durability::character_stash::StashRequest;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::stash::*;

pub(super) async fn execute(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashIntent,
    filter: Option<StashFilter>,
    selected: Option<ItemKey>,
    row_open: bool,
) -> Option<StashReply> {
    let mut reply = StashReply {
        outcome: StashOutcome::Rejected,
        stowed_quantity: 0,
        transaction: None,
        page: intent.page,
        has_more: false,
        rows: Vec::new(),
    };
    let Some(fence) = command.item_fence else {
        return Some(reply);
    };
    let retry = super::AdmissionRetryBudget::for_command(admission.root);
    let store = super::FreshAdmissionStore::from_root(admission.root.clone());
    let current = retry
        .retry_command_guard(async || store.current_session_at(command.game_session_id).await)
        .await
        .ok()?
        .0;
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
    {
        return Some(reply);
    }
    let permit = admission.spell_lane_permit().await?;
    // Historical receipt identity is independent of current gameplay eligibility.
    // Never use it to reopen a view or reacquire current mutation authority.
    let native = admission.active_generation?.native_gameplay()?;
    let request = StashRequest {
        command: CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        ),
        intent,
        source: match selected {
            Some(ItemKey::Instance(item)) => Some(item),
            _ => None,
        },
        row_open,
        access_refusal: None,
    };
    let reachable;
    if intent.action != StashAction::Browse {
        let weights = NativeItemWeights(native)
            .for_capacity(admission, &[command.game_session_id])
            .await;
        let previous = retry
            .retry_command_guard(async || {
                admission
                    .root
                    .stash_conversion(
                        &permit,
                        admission.character,
                        admission.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        true,
                    )
                    .await
            })
            .await
            .ok()?;
        let (live, locker, hireling) = access(admission, actor, command).await;
        reachable = live.is_some() && (locker || hireling.is_some());
        let receipt = match previous {
            Some(previous) => previous,
            None => {
                if live.is_none() {
                    return Some(reply);
                }
                if !reachable {
                    reply.outcome = StashOutcome::NoLocker;
                    return Some(reply);
                }
                if intent.action.needs_stash_actions()
                    && !admission
                        .states
                        .player_trades
                        .physical_service(command.game_session_id)
                {
                    return Some(reply);
                }
                if let Some(id) = hireling {
                    admission
                        .root
                        .hireling_stash_conversion(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            request,
                            native,
                            &weights,
                            false,
                            admission.channel_id,
                            id,
                        )
                        .await
                        .ok()??
                } else {
                    admission
                        .root
                        .stash_conversion(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            request,
                            native,
                            &weights,
                            false,
                        )
                        .await
                        .ok()??
                }
            }
        };
        reply.outcome = receipt.outcome;
        reply.stowed_quantity = receipt.stowed_quantity;
        reply.transaction = Some(receipt.transaction);
        if receipt.outcome == StashOutcome::Committed {
            admission
                .states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
        }
    } else {
        let (live, locker, hireling) = access(admission, actor, command).await;
        if live.is_none() {
            return Some(reply);
        }
        reachable = locker || hireling.is_some();
        reply.outcome = if reachable {
            StashOutcome::Opened
        } else {
            StashOutcome::NoLocker
        };
    }
    if reachable {
        (reply.rows, reply.has_more) = if let Some(filter) = filter {
            let catalogue = browse::catalogue(native, admission.states.chat.npc_talk(), &filter);
            admission
                .root
                .read_stash_filtered_page(
                    admission.character,
                    fence.character_id,
                    intent.page,
                    native,
                    &filter,
                    &catalogue,
                )
                .await
                .ok()?
        } else {
            admission
                .root
                .read_stash_page(admission.character, fence.character_id, intent.page, native)
                .await
                .ok()?
        };
    }
    Some(reply)
}

async fn access<'g>(
    admission: &ComposedFreshAdmission<'g, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> (
    Option<&'g crate::content::native_gameplay::NativeGameplayState>,
    bool,
    Option<[u8; 16]>,
) {
    let hireling =
        super::npc_command::hireling_services::stash_access(admission, actor, command).await;
    let (native, reachable) = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let controls_actor = if hireling.is_some() {
            runtime
                .house_actor_state(actor, command.game_session_id)
                .is_ok()
        } else {
            runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        };
        if !controls_actor {
            return (None, false, None);
        }
        (
            native_for_move(
                &runtime,
                admission.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, command.game_session_id),
            ),
            super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
                .as_ref()
                .and_then(super::depot::locker)
                .is_some(),
        )
    };
    (native, reachable, hireling)
}

pub(super) async fn row_action(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashRowIntent,
    row_open: bool,
) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
    let (Some(fence), Ok(command_id)) = (command.item_fence, CommandId::new(command.command_id))
    else {
        return Ok(None);
    };
    let permit = admission
        .spell_lane_permit()
        .await
        .ok_or(crate::durability::DurabilityError::Unavailable)?;
    let (native, locker_reachable, hireling) = access(admission, actor, command).await;
    let Some(native) = native else {
        return Ok(None);
    };
    let request = crate::durability::character_stash::StashRowRequest {
        command: CommandRef::new(command.game_session_id, command_id),
        intent,
        row_open,
        locker_reachable,
        steward: hireling.map(|id| (admission.channel_id, id)),
    };
    admission
        .root
        .stash_row_action(
            &permit,
            admission.character,
            admission.holder,
            fence,
            request,
            native,
        )
        .await
}
