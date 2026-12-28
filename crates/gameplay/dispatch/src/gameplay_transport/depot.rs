//! Live depot composition. The admitted World and session supply locker and Character authority.
use super::ComposedFreshAdmission;
use super::connection::{DepotObservation, UseCommand};
use super::equipment_move::native_for_move;
use super::item_ref_admission::{NativeItemWeights, definition_ref};
use super::item_view::ItemKey;
use crate::durability::item_loop_move::{DepotMove, LoopMoveRefusal, LoopMoveReplay};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::depot::{
    LOCKER_REACH, locker_in,
};
use oteryn_protocol_oteryn::depot::{
    DepotAction, DepotEntry, DepotIntent, DepotOutcome, DepotReply, DepotRequest,
    encode_depot_request,
};
use sha2::{Digest, Sha256};

fn empty(intent: DepotIntent, outcome: DepotOutcome) -> DepotObservation {
    DepotObservation {
        items: Vec::new(),
        reply: DepotReply {
            outcome,
            town: None,
            box_number: intent.box_number,
            page: intent.page,
            total: 0,
            entries: Vec::new(),
        },
    }
}

/// The value of a step, or a log line that names the step the command could not pass.
fn passed<T, E: std::fmt::Debug>(step: &str, answer: Result<T, E>) -> Option<T> {
    answer
        .inspect_err(|error| {
            super::operator_event(&format!(
                "event=depot_command_unavailable step={step} reason={error:?}"
            ));
        })
        .ok()
}

pub(super) async fn execute(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: DepotRequest,
    selected_item: Option<ItemKey>,
) -> Option<DepotObservation> {
    let DepotRequest {
        intent,
        slot,
        cross_town,
    } = request;
    let Some(fence) = command.item_fence else {
        return Some(empty(intent, DepotOutcome::Rejected));
    };
    let (current, _) = passed(
        "session",
        super::FreshAdmissionStore::from_root(admission.root.clone())
            .current_session_at(command.game_session_id)
            .await,
    )?;
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
    {
        return Some(empty(intent, DepotOutcome::Rejected));
    }
    let command_ref = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    );
    let access = DepotMove {
        town: intent.town.unwrap_or(0),
        premium: crate::domain::premium::PremiumGate::CLOSED,
        box_number: intent.box_number,
        deposit: matches!(intent.action, DepotAction::Deposit(_)),
        // The canonical digest includes the slot and any cross-town opt-in.
        request_digest: Sha256::digest(encode_depot_request(request).ok()?).into(),
    };
    // Replay before resolving ephemeral source handles/ordinals. No second effect after a lost reply.
    let replay = if intent.action == DepotAction::Browse {
        LoopMoveReplay::Absent
    } else {
        passed(
            "replay",
            admission
                .root
                .read_depot_move_replay(
                    admission.character,
                    fence.character_id,
                    command_ref,
                    access,
                )
                .await,
        )?
    };
    if replay == LoopMoveReplay::Conflicting {
        return Some(empty(intent, DepotOutcome::Rejected));
    }
    let refused = |outcome| {
        empty(
            intent,
            if replay == LoopMoveReplay::Moved {
                DepotOutcome::Moved
            } else {
                outcome
            },
        )
    };
    let permit = passed(
        "spell_lane",
        admission
            .optional_spell_lane_permit()
            .await
            .ok_or("no_permit"),
    )?;
    if intent.action != DepotAction::Browse
        && !admission
            .states
            .player_trades
            .physical_service(command.game_session_id)
    {
        return Some(refused(DepotOutcome::Rejected));
    }
    let (native, locker_town, target_exists) = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let native = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        );
        let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor);
        let locker_town = at.as_ref().and_then(locker);
        let target_exists = cross_town
            && intent.town.is_some_and(|town| {
                at.as_ref()
                    .is_some_and(|at| at.map.facts.has_depot_town(town))
            });
        (native, locker_town, target_exists)
    };
    let Some(native) = native else {
        return Some(refused(DepotOutcome::Rejected));
    };
    let Some(locker_town) = locker_town else {
        return Some(refused(DepotOutcome::NoLocker));
    };
    let town = match intent.town {
        Some(town) if target_exists || (!cross_town && town == locker_town) => town,
        None if !cross_town => locker_town,
        _ => return Some(refused(DepotOutcome::Stale)),
    };
    let mut outcome = match replay {
        LoopMoveReplay::Absent => DepotOutcome::Opened,
        LoopMoveReplay::Moved => DepotOutcome::Moved,
        LoopMoveReplay::Conflicting => DepotOutcome::Rejected,
    };
    // Only a move takes its item from the page; any other request shows it.
    let moves = replay == LoopMoveReplay::Absent && intent.action != DepotAction::Browse;
    let (root, character) = (admission.root, admission.character);
    let (owner, chest, number) = (fence.character_id, intent.box_number, intent.page);
    let page = if moves {
        root.read_depot_page(character, owner, town, chest, number)
            .await
    } else {
        root.look_at_depot_page(character, owner, town, chest, number)
            .await
    };
    let mut page = passed("page", page)?;
    if moves {
        let item = match intent.action {
            DepotAction::Deposit(_) => match selected_item {
                Some(ItemKey::Instance(item)) => Some(item),
                _ => None,
            },
            DepotAction::Withdraw(ordinal) => page
                .entries
                .iter()
                .find(|entry| {
                    entry.ordinal == ordinal
                        && selected_item == Some(ItemKey::Instance(entry.item.item_instance_id))
                })
                .map(|entry| entry.item.item_instance_id),
            DepotAction::WithdrawDisplayed(_) => match selected_item {
                Some(ItemKey::Instance(item))
                    if page
                        .entries
                        .iter()
                        .any(|entry| entry.item.item_instance_id == item) =>
                {
                    Some(item)
                }
                _ => None,
            },
            DepotAction::Browse => None,
        };
        outcome = if let Some(item) = item {
            // Read the existing native gate at this decision, never a client tier or stored grant.
            let access = DepotMove {
                premium: admission
                    .session_premium_gate(command.game_session_id)
                    .await,
                ..access
            };
            let committed = admission
                .root
                .commit_depot_move_at(
                    &permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(admission),
                    access,
                    item,
                    slot,
                )
                .await;
            match passed("commit", committed)? {
                Ok(_) => DepotOutcome::Moved,
                Err(LoopMoveRefusal::Stale) => DepotOutcome::Stale,
                Err(LoopMoveRefusal::NoRoom) => DepotOutcome::Full,
                Err(LoopMoveRefusal::NoBackpack) => DepotOutcome::NoBackpack,
                Err(LoopMoveRefusal::Overweight) => DepotOutcome::Overweight,
                Err(
                    LoopMoveRefusal::NotSupported
                    | LoopMoveRefusal::WeightUnknown
                    | LoopMoveRefusal::NotPickupable,
                ) => DepotOutcome::Unsupported,
                Err(
                    LoopMoveRefusal::Rejected
                    | LoopMoveRefusal::Blocked
                    | LoopMoveRefusal::HouseAccess,
                ) => DepotOutcome::Rejected,
            }
        } else {
            DepotOutcome::Stale
        };
        if outcome == DepotOutcome::Moved {
            admission
                .states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
            // The move is durable: a busy holder must not turn it into an unknown outcome.
            let Ok(moved) = super::AdmissionRetryBudget::for_command(admission.root)
                .retry_command_guard(async || {
                    root.look_at_depot_page(character, owner, town, chest, number)
                        .await
                })
                .await
            else {
                return Some(empty(intent, DepotOutcome::Moved));
            };
            page = moved;
        }
    }
    // The page read (including a post-commit refresh) can wait while reconnect
    // displaces this connection. Retain the lane and recheck the full session
    // fence before publishing any current town/page identities. A committed
    // move still keeps its terminal result, without granting an open view.
    let read = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_command_guard(async || {
            super::FreshAdmissionStore::from_root(admission.root.clone())
                .current_session_at(command.game_session_id)
                .await
        })
        .await;
    let Some((current, _)) = passed("final_session", read) else {
        return (outcome == DepotOutcome::Moved).then(|| empty(intent, outcome));
    };
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
        || admission
            .runtime
            .lock()
            .await
            .player_control_facts(actor, command.game_session_id)
            .is_err()
    {
        return Some(empty(
            intent,
            if outcome == DepotOutcome::Moved {
                DepotOutcome::Moved
            } else {
                DepotOutcome::Rejected
            },
        ));
    }
    let index = native.item_index()?;
    // Preserve the native identities from this exact post-move page read; an ordinal
    // is a depot-local address, never an ItemInstanceId. The lane stays held here.
    let items = page
        .entries
        .iter()
        .map(|entry| (entry.ordinal, entry.item.item_instance_id))
        .collect();
    let entries = page
        .entries
        .into_iter()
        .map(|entry| {
            Some(DepotEntry {
                ordinal: entry.ordinal,
                definition: definition_ref(index, &entry.item.definition)?.get(),
                count: entry.item.quantity,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(DepotObservation {
        items,
        reply: DepotReply {
            outcome,
            town: Some(town),
            box_number: intent.box_number,
            page: intent.page,
            total: page.total,
            entries,
        },
    })
}
