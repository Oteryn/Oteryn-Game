//! PKG5 I17: server-selected equipment intent through the existing fenced owner.
use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use super::equipment_move::{self, read_current_equipment};
use super::item_move::{EquipmentMove, EquipmentMoveResult, LoopMoveResult};
use super::item_ref_admission::NativeItemWeights;
use super::item_ref_admission::pinned_index;
use super::item_view::ItemKey;
use crate::durability::character_equipment::HotkeyPress;
use crate::durability::equipment_policy_abi::EquipmentPolicyLookup;
use crate::durability::item_loop_move::{ItemLoopContent, LoopDestination, LoopMoveRequest};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_protocol_oteryn::hotkey_equip::Request;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome, wire_slot};

/// The dispatch stage that produced the existing wire rejection.
#[derive(Clone, Copy)]
pub(super) enum RejectionStage {
    Payload,
    Throttled,
    InputUnavailable,
    Superseded,
    ItemView,
    AuthorityUnavailable,
    TierRequiresCarried,
    EquipmentReplayConflict,
    ContainerReplayConflict,
    ItemFence,
    Condition,
    ActionGate,
    AmmunitionCondition,
    AmmunitionTrade,
    AmmunitionCommit,
    EquipmentItemFence,
    EquipmentHouse,
    EquipmentTrade,
    EquipmentCondition,
    EquipmentAvailability,
    EquipmentHouseDigest,
    EquipmentCommandId,
    EquipmentRequest,
    EquipmentCommit,
}

impl RejectionStage {
    pub(super) fn token(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Throttled => "throttled",
            Self::InputUnavailable => "input_unavailable",
            Self::Superseded => "superseded",
            Self::ItemView => "item_view",
            Self::AuthorityUnavailable => "authority_unavailable",
            Self::TierRequiresCarried => "tier_requires_carried",
            Self::EquipmentReplayConflict => "equipment_replay_conflict",
            Self::ContainerReplayConflict => "container_replay_conflict",
            Self::ItemFence => "item_fence",
            Self::Condition => "condition",
            Self::ActionGate => "action_gate",
            Self::AmmunitionCondition => "ammunition_condition",
            Self::AmmunitionTrade => "ammunition_trade",
            Self::AmmunitionCommit => "ammunition_commit",
            Self::EquipmentItemFence => "equipment_item_fence",
            Self::EquipmentHouse => "equipment_house",
            Self::EquipmentTrade => "equipment_trade",
            Self::EquipmentCondition => "equipment_condition",
            Self::EquipmentAvailability => "equipment_availability",
            Self::EquipmentHouseDigest => "equipment_house_digest",
            Self::EquipmentCommandId => "equipment_command_id",
            Self::EquipmentRequest => "equipment_request",
            Self::EquipmentCommit => "equipment_commit",
        }
    }

    pub(super) fn log(self, command_id: u64) {
        let stage = self.token();
        super::operator_event(&format!(
            "event=hotkey_equip_rejected stage={stage} command_id={command_id}"
        ));
    }

    pub(super) fn outcome(self, command: UseCommand) -> ItemMoveOutcome {
        self.log(command.command_id);
        ItemMoveOutcome::Rejected
    }
}

macro_rules! authority_methods {
    () => {
        /// One press answered from the memory of the Channel, before every owner that asks the
        /// database. `None`: nothing has happened, and the owner decides.
        fn hotkey_equip_from_memory(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _carried: bool,
            _upgrade_tier: Option<u8>,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>> {
            async { None }
        }
        /// Read-only ordinary-slot readiness for transport coalescing. Jewelry and invalid
        /// definitions return None; the equipment owner rechecks all gates at execution.
        fn hotkey_equip_wait(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _queued_for: std::time::Duration,
        ) -> impl std::future::Future<Output = Option<std::time::Duration>> {
            async { None }
        }
        fn hotkey_equip_carried(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
        /// Capability 485: the carried selection narrowed to one exact upgrade tier.
        fn hotkey_equip_tiered(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _upgrade_tier: u8,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
        fn hotkey_equip(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn hotkey_equip_from_memory(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            carried: bool,
            upgrade_tier: Option<u8>,
        ) -> Option<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
            $crate::gameplay_transport::hotkey_equip::from_memory(
                self, actor, command, request, carried, upgrade_tier,
            )
            .await
        }
        async fn hotkey_equip_wait(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            queued_for: std::time::Duration,
        ) -> Option<std::time::Duration> {
            $crate::gameplay_transport::hotkey_equip::ordinary_delay(
                self, actor, command, request, queued_for,
            )
            .await
        }
        async fn hotkey_equip_carried(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self, actor, command, request, true, None,
            )
            .await
        }
        async fn hotkey_equip_tiered(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            upgrade_tier: u8,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self,
                actor,
                command,
                request,
                true,
                Some(upgrade_tier),
            )
            .await
        }
        async fn hotkey_equip(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self, actor, command, request, false, None,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

fn action_now(owner: &ComposedFreshAdmission<'_, '_, '_>) -> std::time::Duration {
    // Keep the owner cooldown aligned with a paused transport clock in database
    // tests. Production retains the same monotonic clock and full precision.
    #[cfg(test)]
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
pub(super) async fn ordinary_delay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    queued_for: std::time::Duration,
) -> Option<std::time::Duration> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let native = equipment_move::native_for_move(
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

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Result<super::ReceiptOutcome<ItemMoveOutcome>, super::HolderBusy> {
    match execute_inner(owner, actor, command, request, carried, upgrade_tier).await {
        Ok(outcome) => Ok(super::ReceiptOutcome::Committed(outcome)),
        Err(HotkeyError::Unavailable) => Ok(super::current_write()
            .observe(super::WriteState::ReceiptReadFailed(super::ReceiptReadFailure::Unavailable))
            .map(|()| ItemMoveOutcome::Moved)) ,
        Err(HotkeyError::ReadFailed(error)) => Ok(super::current_write()
            .observe(super::WriteState::ReceiptReadFailed(error)).map(|()| ItemMoveOutcome::Moved)),
        Err(HotkeyError::IssuedUnknown(pending)) => Ok(super::ReceiptOutcome::IssuedUnknown(pending)),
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
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
) -> Result<Named, Unnamed> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let native = equipment_move::native_for_move(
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
pub(super) async fn from_memory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Option<ItemMoveOutcome> {
    // The answer of the first send was lost.
    if owner.repeats_move_from_memory(actor, command).await {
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
pub(super) async fn pressed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    ReadFailed(super::ReceiptReadFailure),
    IssuedUnknown(super::PendingCommand),
    Busy(super::HolderBusy),
}

async fn execute_inner(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    let equipment_receipt = Box::pin(equipment_move::committed_equipment_move(owner, actor, command)).await;
    let probe = if equipment_receipt.is_not_issued() {
        Box::pin(super::loop_move::committed_loop_move(owner, command)).await
    } else {
        equipment_receipt
    };
    use super::ReceiptOutcome;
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
    if !action_ready(owner, actor, command, slot).await.ok_or(HotkeyError::Unavailable)? {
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
        let outcome = equipment_move::move_hotkey_carried(
            owner,
            actor,
            command,
            definition,
            slot,
            upgrade_tier,
        )
        .await;
        return finish(owner, actor, slot, command.command_id, outcome);
    }
    // A queued command resolves custody after its wait, like the source's rescheduled call.
    let inventory = hotkey_inventory(owner, fence).await?;
    let equipment = read_current_equipment(owner, command.game_session_id).await.ok_or(HotkeyError::Unavailable)?;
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
        equipment_move::move_hotkey_equipment(owner, actor, command, request).await,
    )
}

/// Crystal game.cpp:3761-3765: ammunition enters the worn right-hand quiver.
/// Reuse the container move owner, including its capacity, stack and session fences.
async fn equip_ammunition(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    definition: &TypedDefinitionRef,
    carried: bool,
) -> Result<ItemMoveOutcome, HotkeyError> {
    let permit = match owner.try_spell_lane_permit().await.checkout_outcome() {
        super::CheckoutOutcome::Acquired(permit) => permit,
        super::CheckoutOutcome::Busy(busy) => return Err(HotkeyError::Busy(busy)),
        super::CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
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
        equipment_move::native_for_move(
            &runtime,
            owner.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        ).ok_or(HotkeyError::Unavailable)?
    };
    let inventory = hotkey_inventory(owner, fence).await?;
    let equipment = read_current_equipment(owner, command.game_session_id).await.ok_or(HotkeyError::Unavailable)?;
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
        Ok(Ok(_)) => super::record_committed(),
        Err(crate::durability::DurabilityError::CommitOutcomeUnknown) => {
            super::record_unresolved();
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
        Ok(Ok(_)) => finish(owner, actor, 6, command.command_id, EquipmentMoveResult::Committed),
        Ok(Err(refusal)) => {
            let outcome = super::item_move::loop_outcome(refusal);
            if outcome == ItemMoveOutcome::Rejected {
                RejectionStage::AmmunitionCommit.log(command.command_id);
            }
            Ok(outcome)
        }
        Err(error) => Err(super::checkout_outcome(&error).map_or(HotkeyError::Unavailable, HotkeyError::Busy)),
    }
}

async fn hotkey_inventory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Result<crate::durability::item_use::ItemUseInventory, HotkeyError> {
    match owner
        .root
        .checkout_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .checkout_outcome()
    {
        super::CheckoutOutcome::Acquired(inventory) => Ok(inventory),
        super::CheckoutOutcome::Busy(busy) => Err(HotkeyError::Busy(busy)),
        super::CheckoutOutcome::Failed(error) => {
            if let crate::durability::item_use::ItemUseError::Unavailable(error) = error {
                super::report_checkout_failure(&error);
            }
            Err(HotkeyError::Unavailable)
        }
    }
}

fn finish(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
            let trace =
                super::connection::diagnostic_connection_trace().map(super::format_connection_trace);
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
        EquipmentMoveResult::Refused(refusal) => Ok(super::item_move::equipment_outcome(refusal)),
        EquipmentMoveResult::Deferred => Ok(ItemMoveOutcome::Rejected),
        EquipmentMoveResult::Busy(busy) => Err(HotkeyError::Busy(busy)),
        EquipmentMoveResult::Unknown => Err(HotkeyError::Unavailable),
    }
}

/// D1 applies before carried-copy selection; the equipment owner still validates custody.
fn select_move(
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

pub(super) fn condition_allows_equip(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: u64,
) -> bool {
    runtime
        .actor_conditions(actor, Some(session))
        .is_ok_and(|store| {
            store.accepts_time(now) && !store.has_status(crate::foundation::StatusKind::Feared, now)
        })
}

/// Canary 52550d5e game.cpp:4171-4190 refuses jewelry during its own clock and
/// schedules an ordinary slot after the shared action delay. No owner lock spans the wait.
async fn action_ready(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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

async fn wait_action(slot: u8, delay: Option<std::time::Duration>) -> bool {
    if let Some(delay) = delay {
        if matches!(slot, 7 | 8) {
            return false;
        }
        tokio::time::sleep(delay).await;
    }
    true
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn ordinary_exhaust_waits_but_jewelry_refuses_without_waiting()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::time::Duration;
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(async {
                tokio::time::pause();
                let start = tokio::time::Instant::now();
                for slot in [7, 8] {
                    assert!(!wait_action(slot, Some(Duration::from_millis(200))).await);
                }
                assert_eq!(tokio::time::Instant::now(), start);
                assert!(wait_action(5, None).await);
                let mut queued = Box::pin(wait_action(5, Some(Duration::from_millis(200))));
                assert!(
                    tokio::time::timeout(Duration::from_millis(199), &mut queued)
                        .await
                        .is_err()
                );
                tokio::time::advance(Duration::from_millis(1)).await;
                assert!(queued.await);
                // Tokio's timer wheel may round the wake up by one tick. The rule is a
                // minimum delay; the exact ready boundary is covered by the gate test.
                assert!(tokio::time::Instant::now() - start >= Duration::from_millis(200));
            });
        Ok(())
    }

    #[test]
    fn equip_timers_share_ordinary_slots_and_isolate_ring_necklace_and_actors()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::time::Duration;
        let (mut runtime, actor, _) = super::super::actor_spell::tests::runtime_with_player(0x95);
        let (_, _, other_session) = super::super::actor_spell::tests::runtime_with_player(0x96);
        let reservation = runtime
            .reserve_fresh_session(other_session)
            .map_err(|e| format!("{e:?}"))?;
        let other = runtime
            .commit_fresh_session(reservation)
            .map_err(|e| format!("{e:?}"))?;
        let mut gate = super::super::map_door::WorldActionGate::default();
        let at = Duration::from_millis(1000);
        for slot in 1..=10 {
            assert_eq!(gate.equip_delay(actor, slot, at), None);
        }
        gate.equip_committed(actor, 5, at);
        for slot in [1, 2, 3, 4, 5, 6, 10] {
            assert_eq!(
                gate.equip_delay(actor, slot, at),
                Some(Duration::from_millis(200))
            );
            assert_eq!(
                gate.equip_delay(actor, slot, at + Duration::from_millis(199)),
                Some(Duration::from_millis(1))
            );
            assert_eq!(
                gate.equip_delay(actor, slot, at + Duration::from_millis(200)),
                None
            );
        }
        assert_eq!(gate.equip_delay(actor, 7, at), None);
        assert_eq!(gate.equip_delay(actor, 8, at), None);
        assert_eq!(gate.equip_delay(other, 5, at), None);
        gate.equip_committed(actor, 7, at + Duration::from_millis(50));
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(200)),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(200)),
            None
        );
        gate.equip_committed(actor, 8, at + Duration::from_millis(100));
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(200)),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(250)),
            None
        );
        assert_eq!(
            gate.equip_delay(actor, 5, at + Duration::from_millis(250)),
            None
        );
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(300)),
            None
        );
        // World-object use and ordinary equip share the existing action clock in both directions.
        assert!(gate.admit(actor, at + Duration::from_millis(300)));
        assert_eq!(
            gate.equip_delay(actor, 5, at + Duration::from_millis(300)),
            Some(Duration::from_millis(200))
        );
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(300)),
            None
        );
        gate.equip_committed(actor, 5, at + Duration::from_millis(350));
        assert!(!gate.admit(actor, at + Duration::from_millis(549)));
        assert!(gate.admit(actor, at + Duration::from_millis(550)));
        Ok(())
    }

    #[test]
    fn feared_refuses_equipment_until_expiry_but_rooted_does_not()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::foundation::StatusKind;
        use oteryn_simulation_determinism::SemanticTimeMicros;
        for kind in [StatusKind::Rooted, StatusKind::Feared] {
            let (mut runtime, actor, session) =
                super::super::actor_spell::tests::runtime_with_player(0x95);
            assert!(condition_allows_equip(&runtime, actor, session, 0));
            apply_status(
                &mut runtime,
                actor,
                session,
                kind,
                SemanticTimeMicros::from_micros(100),
            )?;
            assert!(!condition_allows_equip(&runtime, actor, session, 99));
            assert_eq!(
                condition_allows_equip(&runtime, actor, session, 100),
                kind != StatusKind::Feared
            );
            assert_eq!(
                condition_allows_equip(&runtime, actor, session, 60_000_099),
                kind != StatusKind::Feared
            );
            assert!(condition_allows_equip(&runtime, actor, session, 60_000_100));
            let (_, stale_actor, stale_session) =
                super::super::actor_spell::tests::runtime_with_player(0x96);
            assert!(!condition_allows_equip(
                &runtime,
                stale_actor,
                stale_session,
                60_000_100
            ));
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) fn apply_status(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        status: crate::foundation::StatusKind,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::foundation::{
            ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
            ConditionSourceKind, ConditionValues,
        };
        use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
        let definition = ConditionDefinition::new(
            "test.hotkey.status",
            1,
            ConditionValues::TimedStatus {
                kind: status,
                duration_ms: 60_000,
            },
        )
        .ok_or("status definition")?;
        let root = GameplayDecisionRoot::from_bytes([81; 32]);
        let plan = runtime
            .prepare_actor_condition(
                actor,
                Some(session),
                ActorConditionTransition::Apply {
                    definition: &definition,
                    source: ConditionSource {
                        actor,
                        session: Some(session),
                        kind: ConditionSourceKind::Player,
                    },
                    immunities: &[],
                    facts: ApplicationFacts {
                        now: now.get(),
                        base_speed: 110,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([81; 16]),
                    },
                },
                now,
            )
            .map_err(|e| format!("{e:?}"))?;
        if !runtime
            .commit_actor_condition(&plan, now)
            .map_err(|e| format!("{e:?}"))?
        {
            return Err("status not committed".into());
        }
        Ok(())
    }

    #[test]
    fn worn_match_always_unequips_including_when_a_spare_is_carried() {
        let worn = ItemKey::Instance([1; 16]);
        for spare in [None, Some(ItemKey::Instance([2; 16]))] {
            assert_eq!(
                select_move(Some(worn), spare, EquipmentSlot::RightHand),
                Some(EquipmentMove::Unequip {
                    item: worn,
                    from: EquipmentSlot::RightHand,
                })
            );
        }
    }

    #[test]
    fn carried_copy_equips_only_without_a_worn_match() {
        let spare = ItemKey::Instance([2; 16]);
        assert_eq!(
            select_move(None, Some(spare), EquipmentSlot::RightHand),
            Some(EquipmentMove::Equip {
                item: spare,
                to: EquipmentSlot::RightHand,
            })
        );
        assert_eq!(select_move(None, None, EquipmentSlot::RightHand), None);
    }
}
