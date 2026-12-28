//! PKG5 I17: server-selected equipment intent through the existing fenced owner.

use super::host::{ItemsHost, ItemsOwner};
use super::item_move::{equipment_outcome, loop_outcome};
use crate::durability::character_equipment::HotkeyPress;
use crate::durability::equipment_policy_abi::EquipmentPolicyLookup;
use crate::durability::item_loop_move::{ItemLoopContent, LoopDestination, LoopMoveRequest};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::{CheckoutOutcome, HolderBusy};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    ReceiptReadFailure, current_write, record_committed, record_unresolved,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    UseCommand, diagnostic_connection_trace,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
use oteryn_gameplay_dispatch_core::gameplay_transport::hotkey_equip::{
    RejectionStage, condition_allows_equip,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    EquipmentMove, EquipmentMoveResult, LoopMoveResult,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    PendingCommand, ReceiptOutcome, WriteState, checkout_outcome, format_connection_trace,
    report_checkout_failure,
};
use oteryn_protocol_oteryn::hotkey_equip::Request;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome, wire_slot};

fn action_now(owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>) -> std::time::Duration {
    // Keep the owner cooldown aligned with a paused transport clock in database
    // tests. Production retains the same monotonic clock and full precision.
    #[cfg(any(test, feature = "test-support"))]
    {
        let fixed = owner
            .states
            .test_owner_time
            .load(std::sync::atomic::Ordering::Relaxed);
        if fixed != 0 {
            return std::time::Duration::from_micros(fixed - 1);
        }
    }
    owner.clock_origin.elapsed()
}

/// This observation grants no custody or input authority. The normal executor rechecks
/// session, conditions, timing and item custody after the transport's bounded wait.
pub async fn ordinary_delay(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    queued_for: std::time::Duration,
) -> Option<std::time::Duration> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let native = native_for_move(
        &runtime,
        owner.active_generation,
        states.is_dead(actor),
        states.has_pending_spell_commit(actor, command.game_session_id),
    )?;
    runtime
        .player_control_facts(actor, command.game_session_id)
        .ok()?;
    if !condition_allows_equip(
        &runtime,
        actor,
        command.game_session_id,
        owner.owner_now().get(),
    ) {
        return None;
    }
    let index = pinned_index(&runtime, owner.active_generation)?;
    let (key, revision) = index.definition_at(request.definition)?;
    if NativeItemWeights(native).is_ammunition(&TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: revision.into(),
    }) {
        return Some(
            owner
                .states
                .world_gate
                .lock()
                .ok()?
                .equip_delay(actor, 6, action_now(owner).saturating_sub(queued_for))
                .unwrap_or_default(),
        );
    }
    let policy = native.equipment_policy(key, revision)?;
    let (slot, _) = policy
        .claims()
        .iter()
        .find(|(slot, claim)| *slot != 10 && claim.is_ok())?;
    if matches!(slot, 7 | 8) {
        return None;
    }
    Some(
        owner
            .states
            .world_gate
            .lock()
            .ok()?
            .equip_delay(actor, *slot, action_now(owner).saturating_sub(queued_for))
            .unwrap_or_default(),
    )
}

pub async fn execute(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Result<ReceiptOutcome<ItemMoveOutcome>, HolderBusy> {
    match execute_inner(owner, actor, command, request, carried, upgrade_tier).await {
        Ok(outcome) => Ok(ReceiptOutcome::Committed(outcome)),
        Err(HotkeyError::Unavailable) => Ok(current_write()
            .observe(WriteState::ReceiptReadFailed(
                ReceiptReadFailure::Unavailable,
            ))
            .map(|()| ItemMoveOutcome::Moved)),
        Err(HotkeyError::ReadFailed(error)) => Ok(current_write()
            .observe(WriteState::ReceiptReadFailed(error))
            .map(|()| ItemMoveOutcome::Moved)),
        Err(HotkeyError::IssuedUnknown(pending)) => Ok(ReceiptOutcome::IssuedUnknown(pending)),
        Err(HotkeyError::Busy(busy)) => Err(busy),
    }
}

/// The item of a press, and where it is worn.
struct Named {
    definition: TypedDefinitionRef,
    slot: u8,
    ammunition: bool,
}

/// Why a press names nothing that this Character may put on now.
enum Unnamed {
    Unavailable,
    Condition,
    Answer(ItemMoveOutcome),
}

async fn named(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
) -> Result<Named, Unnamed> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let native = native_for_move(
        &runtime,
        owner.active_generation,
        states.is_dead(actor),
        states.has_pending_spell_commit(actor, command.game_session_id),
    )
    .ok_or(Unnamed::Unavailable)?;
    runtime
        .player_control_facts(actor, command.game_session_id)
        .map_err(|_| Unnamed::Unavailable)?;
    if !condition_allows_equip(
        &runtime,
        actor,
        command.game_session_id,
        owner.owner_now().get(),
    ) {
        return Err(Unnamed::Condition);
    }
    let index = pinned_index(&runtime, owner.active_generation).ok_or(Unnamed::Unavailable)?;
    let Some((key, revision)) = index.definition_at(request.definition) else {
        return Err(Unnamed::Answer(ItemMoveOutcome::Stale));
    };
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: revision.into(),
    };
    let ammunition = NativeItemWeights(native).is_ammunition(&definition);
    let slot = if ammunition {
        6
    } else {
        native
            .equipment_policy(key, revision)
            .and_then(|policy| {
                policy
                    .claims()
                    .iter()
                    .find(|(slot, claim)| *slot != 10 && claim.is_ok())
                    .map(|(slot, _)| *slot)
            })
            .ok_or(Unnamed::Answer(ItemMoveOutcome::SlotMismatch))?
    };
    Ok(Named {
        definition,
        slot,
        ammunition,
    })
}

/// One press answered from what the Character wears and carries in memory. `None`: nothing has
/// happened, and [`execute`] decides. Ammunition goes into a quiver, which is stored.
pub async fn from_memory(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Option<ItemMoveOutcome> {
    // The answer of the first send was lost.
    if owner.host.repeats_move_from_memory(actor, command).await {
        return Some(ItemMoveOutcome::Moved);
    }
    // A press after a press undoes it, so a repeated command needs its receipt. Only a command
    // that no owner has seen can go without.
    let id = CommandId::new(command.command_id).ok()?;
    let reference = CommandRef::new(command.game_session_id, id);
    if !owner.states.command_ingress.first_dispatch(reference) {
        return None;
    }
    pressed(owner, actor, command, request, carried, upgrade_tier).await
}

/// As [`from_memory`] for a command that has no receipt.
pub async fn pressed(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Option<ItemMoveOutcome> {
    owner.journal_of(command.item_fence.as_ref()?)?;
    let Named {
        definition,
        slot,
        ammunition,
    } = named(owner, actor, command, request).await.ok()?;
    if ammunition || !action_ready(owner, actor, command, slot).await? {
        return None;
    }
    let press = HotkeyPress {
        definition,
        slot,
        upgrade_tier,
        carried,
    };
    let result = owner
        .host
        .press_hotkey_from_memory(actor, command, &press)
        .await?;
    // The move is in the list now, whatever becomes of the clock of the slot.
    (result == LoopMoveResult::Committed).then(|| {
        finish(
            owner,
            actor,
            slot,
            command.command_id,
            EquipmentMoveResult::Committed,
        )
        .unwrap_or(ItemMoveOutcome::Moved)
    })
}

#[derive(Clone, Copy)]
enum HotkeyError {
    Unavailable,
    ReadFailed(ReceiptReadFailure),
    IssuedUnknown(PendingCommand),
    Busy(HolderBusy),
}

async fn execute_inner(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Result<ItemMoveOutcome, HotkeyError> {
    // Capability 485 requires the carried owner; the direct legacy path has no tier filter.
    if upgrade_tier.is_some() && !carried {
        return Ok(RejectionStage::TierRequiresCarried.outcome(command));
    }
    // Foundation binds command id, type and payload before this route. Replay must precede
    // lookup: the selected item has already left its original location after a commit.
    let equipment_receipt = Box::pin(owner.host.committed_equipment_move(actor, command)).await;
    let probe = if equipment_receipt.is_not_issued() {
        Box::pin(owner.host.committed_loop_move(command)).await
    } else {
        equipment_receipt
    };
    match probe {
        ReceiptOutcome::NotIssued => {}
        ReceiptOutcome::ReceiptReadFailed(error) => return Err(HotkeyError::ReadFailed(error)),
        ReceiptOutcome::IssuedUnknown(pending) => return Err(HotkeyError::IssuedUnknown(pending)),
        ReceiptOutcome::Committed(outcome) => {
            if outcome == ItemMoveOutcome::Rejected {
                if equipment_receipt.is_not_issued() {
                    RejectionStage::ContainerReplayConflict.log(command.command_id);
                } else {
                    RejectionStage::EquipmentReplayConflict.log(command.command_id);
                }
            }
            return Ok(outcome);
        }
    }
    let Some(fence) = command.item_fence else {
        return Ok(RejectionStage::ItemFence.outcome(command));
    };
    let Named {
        definition,
        slot,
        ammunition,
    } = match named(owner, actor, command, request).await {
        Ok(named) => named,
        Err(Unnamed::Unavailable) => return Err(HotkeyError::Unavailable),
        Err(Unnamed::Condition) => return Ok(RejectionStage::Condition.outcome(command)),
        Err(Unnamed::Answer(outcome)) => return Ok(outcome),
    };
    let Some(slot_wire) = wire_slot(slot) else {
        return Ok(ItemMoveOutcome::SlotMismatch);
    };
    if !action_ready(owner, actor, command, slot)
        .await
        .ok_or(HotkeyError::Unavailable)?
    {
        return Ok(RejectionStage::ActionGate.outcome(command));
    }
    if ammunition {
        // Ammunition is never classified, so only an unforged tier can name it.
        if upgrade_tier.is_some_and(|tier| tier != 0) {
            return Ok(ItemMoveOutcome::Stale);
        }
        return equip_ammunition(owner, actor, command, &definition, carried).await;
    }
    if carried {
        let outcome = owner
            .host
            .move_hotkey_carried(actor, command, definition, slot, upgrade_tier)
            .await;
        return finish(owner, actor, slot, command.command_id, outcome);
    }
    // A queued command resolves custody after its wait, like the source's rescheduled call.
    let inventory = hotkey_inventory(owner, fence).await?;
    let equipment = owner
        .host
        .read_current_equipment(command.game_session_id)
        .await
        .ok_or(HotkeyError::Unavailable)?;
    // Owner D1: Canary 52550d5e game.cpp:4210 toggles a worn match even with a spare.
    let worn = equipment
        .items
        .iter()
        .find(|item| item.slot == slot && item.definition == definition)
        .map(|item| ItemKey::Instance(item.item_instance_id));
    let direct = inventory.backpack.as_ref().and_then(|bag| {
        bag.entries
            .iter()
            .find(|entry| entry.item.definition == definition)
    });
    let request = if let Some(request) = select_move(
        worn,
        direct.map(|entry| ItemKey::Instance(entry.item.item_instance_id)),
        slot_wire,
    ) {
        request
    } else if inventory
        .nested
        .iter()
        .any(|(_, entry)| entry.item.definition == definition)
    {
        // The current equipment receipt does not admit a nested source. Never stage a
        // non-atomic intermediate move. A worn match has already taken precedence.
        return Ok(ItemMoveOutcome::NotSupported);
    } else {
        return Ok(if inventory.backpack.is_none() {
            ItemMoveOutcome::NoBackpack
        } else {
            ItemMoveOutcome::Stale
        });
    };
    finish(
        owner,
        actor,
        slot,
        command.command_id,
        owner
            .host
            .move_hotkey_equipment(actor, command, request)
            .await,
    )
}

/// Crystal game.cpp:3761-3765: ammunition enters the worn right-hand quiver.
/// Reuse the container move owner, including its capacity, stack and session fences.
async fn equip_ammunition(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    definition: &TypedDefinitionRef,
    carried: bool,
) -> Result<ItemMoveOutcome, HotkeyError> {
    let permit = match owner.host.try_spell_lane_permit().await.checkout_outcome() {
        CheckoutOutcome::Acquired(permit) => permit,
        CheckoutOutcome::Busy(busy) => return Err(HotkeyError::Busy(busy)),
        CheckoutOutcome::Failed(error) => {
            report_checkout_failure(&error);
            return Err(HotkeyError::Unavailable);
        }
    };
    let fence = command.item_fence.ok_or(HotkeyError::Unavailable)?;
    let native = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        if !condition_allows_equip(
            &runtime,
            actor,
            command.game_session_id,
            owner.owner_now().get(),
        ) {
            return Ok(RejectionStage::AmmunitionCondition.outcome(command));
        }
        native_for_move(
            &runtime,
            owner.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        )
        .ok_or(HotkeyError::Unavailable)?
    };
    let inventory = hotkey_inventory(owner, fence).await?;
    let equipment = owner
        .host
        .read_current_equipment(command.game_session_id)
        .await
        .ok_or(HotkeyError::Unavailable)?;
    let content = NativeItemWeights(native);
    let Some(quiver) = equipment
        .items
        .iter()
        .find(|item| item.slot == 6 && content.is_quiver(&item.definition))
    else {
        return Ok(ItemMoveOutcome::SlotMismatch);
    };
    let direct = inventory.backpack.as_ref().and_then(|bag| {
        bag.entries
            .iter()
            .find(|entry| entry.item.definition == *definition)
    });
    let source = if carried {
        crate::durability::character_equipment::select_carried_hotkey_item(&inventory, definition)
    } else {
        direct.map(|entry| entry.item.item_instance_id)
    };
    let Some(source) = source else {
        return Ok(if inventory.backpack.is_none() {
            ItemMoveOutcome::NoBackpack
        } else {
            ItemMoveOutcome::Stale
        });
    };
    if !owner
        .states
        .player_trades
        .physical(command.game_session_id, Some(source))
    {
        return Ok(RejectionStage::AmmunitionTrade.outcome(command));
    }
    let committed = owner
        .root
        .commit_item_loop_move(
            &permit,
            owner.character,
            owner.holder,
            &fence,
            CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| HotkeyError::Unavailable)?,
            ),
            &content,
            LoopMoveRequest {
                item: source,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Container(quiver.item_instance_id),
            },
        )
        .await;
    match &committed {
        Ok(Ok(_)) => record_committed(),
        Err(crate::durability::DurabilityError::CommitOutcomeUnknown) => {
            record_unresolved();
        }
        _ => {}
    }
    // ATTACK-2: a quiver's new contents must invalidate the pending swing observation.
    owner
        .states
        .attack
        .lock()
        .await
        .forget_weapon(actor, command.game_session_id);
    match committed {
        Ok(Ok(_)) => finish(
            owner,
            actor,
            6,
            command.command_id,
            EquipmentMoveResult::Committed,
        ),
        Ok(Err(refusal)) => {
            let outcome = loop_outcome(refusal);
            if outcome == ItemMoveOutcome::Rejected {
                RejectionStage::AmmunitionCommit.log(command.command_id);
            }
            Ok(outcome)
        }
        Err(error) => {
            Err(checkout_outcome(&error).map_or(HotkeyError::Unavailable, HotkeyError::Busy))
        }
    }
}

async fn hotkey_inventory(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Result<crate::durability::item_use::ItemUseInventory, HotkeyError> {
    match owner
        .root
        .checkout_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .checkout_outcome()
    {
        CheckoutOutcome::Acquired(inventory) => Ok(inventory),
        CheckoutOutcome::Busy(busy) => Err(HotkeyError::Busy(busy)),
        CheckoutOutcome::Failed(error) => {
            if let crate::durability::item_use::ItemUseError::Unavailable(error) = error {
                report_checkout_failure(&error);
            }
            Err(HotkeyError::Unavailable)
        }
    }
}

fn finish(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    slot: u8,
    command_id: u64,
    outcome: EquipmentMoveResult,
) -> Result<ItemMoveOutcome, HotkeyError> {
    match outcome {
        EquipmentMoveResult::Committed => {
            let started_at = {
                let mut gate = owner
                    .states
                    .world_gate
                    .lock()
                    .map_err(|_| HotkeyError::Unavailable)?;
                let now = action_now(owner);
                gate.equip_committed(actor, slot, now);
                now
            };
            let trace = diagnostic_connection_trace().map(format_connection_trace);
            let mut line = Line::new(
                Level::Info,
                "gameplay_transport",
                "hotkey_equip_cooldown_started",
            )
            .field("command_id", FieldValue::U64(command_id))
            .field(
                "cooldown_started_at_us",
                FieldValue::Owned(started_at.as_micros().to_string()),
            );
            if let Some(trace) = trace.as_deref() {
                line = line.trace(trace);
            }
            oteryn_error_codes::emit("oteryn-game-server", &line);
            Ok(ItemMoveOutcome::Moved)
        }
        EquipmentMoveResult::Refused(refusal) => Ok(equipment_outcome(refusal)),
        EquipmentMoveResult::Deferred => Ok(ItemMoveOutcome::Rejected),
        EquipmentMoveResult::Busy(busy) => Err(HotkeyError::Busy(busy)),
        EquipmentMoveResult::Unknown => Err(HotkeyError::Unavailable),
    }
}

/// D1 applies before carried-copy selection; the equipment owner still validates custody.
pub fn select_move(
    worn: Option<ItemKey>,
    carried: Option<ItemKey>,
    slot: EquipmentSlot,
) -> Option<EquipmentMove> {
    if let Some(item) = worn {
        Some(EquipmentMove::Unequip { item, from: slot })
    } else {
        carried.map(|item| EquipmentMove::Equip { item, to: slot })
    }
}

/// Canary 52550d5e game.cpp:4171-4190 refuses jewelry during its own clock and
/// schedules an ordinary slot after the shared action delay. No owner lock spans the wait.
async fn action_ready(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    command: UseCommand,
    slot: u8,
) -> Option<bool> {
    loop {
        let delay = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            if states.is_dead(actor)
                || states.has_pending_spell_commit(actor, command.game_session_id)
                || !condition_allows_equip(
                    &runtime,
                    actor,
                    command.game_session_id,
                    owner.owner_now().get(),
                )
            {
                return Some(false);
            }
            owner
                .states
                .world_gate
                .lock()
                .ok()?
                .equip_delay(actor, slot, action_now(owner))
        };
        if !wait_action(slot, delay).await {
            return Some(false);
        }
        if delay.is_none() {
            return Some(true);
        }
    }
}

pub async fn wait_action(slot: u8, delay: Option<std::time::Duration>) -> bool {
    if let Some(delay) = delay {
        if matches!(slot, 7 | 8) {
            return false;
        }
        tokio::time::sleep(delay).await;
    }
    true
}
