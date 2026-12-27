//! EQUIP-WIRE-1 (ITEM-MOVE-WIRE-1 §4, ITEM-MOVE-2a slice): the production equipment owner seam
//! of command type 9. Equip moves one direct main-backpack entry into an equipment slot;
//! an occupied slot exchanges whole items under the owner's qualified stack policy;
//! unequip moves one equipped item into the main backpack. Both commit in one fenced semantic
//! transaction through `apply_equipment_in_transaction`, keyed by the command's CommandRef, under
//! the spell lane (key-33 writer) and with the Channel content pin of the active generation.
//!
//! Timed items checkpoint under the same spell lane before a move. The owner clock
//! starts newly equipped supported definitions and pauses items leaving equipment.
//!
//! Domain 9 shows the occupied slots under capability 12, read through the same current-fence
//! reader movement uses, and names each item by the pinned generation's Item definition index.

use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use super::item_move::{
    EquipmentMove, EquipmentMoveRefusal, EquipmentMoveReplay, EquipmentMoveResult,
};
use super::item_ref_admission::{NativeItemWeights, definition_ref, pinned_index};
use super::item_view::{ItemKey, ViewItem};
use super::timed_item_clock::ClockCheckpointError;
use super::{FreshAdmissionStore, GameSessionId, GameSessionState};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemTarget};
use crate::domain::timed_item_host::resolve_timed_definition;
use crate::durability::character_equipment::{self, EquipmentMoveContent};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, durable_slot, wire_slot};

#[path = "equipment_effects_owner.rs"]
pub(super) mod equipment_effects_owner;

impl oteryn_gameplay_domain::domain::equipment_policy_abi::policy_registration::Registered
    for NativeItemWeights<'_>
{
}
impl oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup
    for NativeItemWeights<'_>
{
    fn source_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }
    fn equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.0.equipment_policy(key, revision)
    }

    fn worn_equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.0.worn_equipment_policy(key, revision)
    }
}

/// A plain item names a Known definition with container semantics `NotApplicable`; a container
/// or an item with unknown container semantics never enters a slot in this slice.
impl EquipmentMoveContent for NativeItemWeights<'_> {
    fn full_timed_values(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<crate::domain::timed_item::TimedValues> {
        super::timed_item_content::facts(self.0, definition).map(|(facts, _)| facts.full)
    }

    fn equipment_stack_class(
        &self,
        production_key: &str,
        revision_ref: &str,
    ) -> crate::durability::item_transfer::ItemStackClass {
        let definition = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".to_owned(),
            production_key: production_key.to_owned(),
            revision_ref: revision_ref.to_owned(),
        };
        super::item_ref_admission::generation_item_facts(self.0, &definition)
            .map(|facts| facts.stack)
            .unwrap_or(crate::durability::item_transfer::ItemStackClass::Unknown)
    }

    fn is_plain_item(&self, production_key: &str, revision_ref: &str) -> bool {
        self.0
            .item_policy(production_key, revision_ref)
            .is_some_and(|policy| {
                matches!(
                    policy.record().semantics.container,
                    ReferenceItemField::NotApplicable
                )
            })
    }

    fn is_quiver_item(&self, key: &str, revision: &str) -> bool {
        crate::durability::item_loop_move::ItemLoopContent::is_quiver(
            self,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            },
        )
    }
    fn is_ammunition_item(&self, key: &str, revision: &str) -> bool {
        crate::durability::item_loop_move::ItemLoopContent::is_ammunition(
            self,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            },
        )
    }
    /// Refuse timed forms the owner cannot host. Supported carried/equipped budgets
    /// are checkpointed by the production move path below.
    fn supports_absolute_deadline(&self, key: &str, revision: &str) -> bool {
        let Some(policy) = self.0.item_policy(key, revision) else {
            return false;
        };
        policy.record().semantics.charges == ReferenceItemField::NotApplicable
            && matches!(&policy.record().semantics.temporal, ReferenceItemField::Known(temporal)
                if temporal.consumption_mode == ReferenceItemField::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline))
            && crate::durability::spell_items_abi::QualifiedItemDefinition::from_native_policy(
                policy,
            )
            .is_ok()
    }

    fn is_timed_item(&self, production_key: &str, revision_ref: &str) -> bool {
        let Some(policy) = self.0.item_policy(production_key, revision_ref) else {
            return true;
        };
        let Ok(definition) = ReferenceItemTarget::new(production_key, revision_ref) else {
            return true;
        };
        let typed = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: production_key.into(),
            revision_ref: revision_ref.into(),
        };
        if super::timed_item::facts(self.0, &typed).is_some() {
            return false;
        }
        if matches!(&policy.record().semantics.temporal, ReferenceItemField::Known(temporal)
            if temporal.consumption_mode == ReferenceItemField::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline))
        {
            return true;
        }
        let paired = matches!(&policy.record().semantics.use_transform, ReferenceItemField::Known(transforms)
            if transforms.targets.iter().any(|target| target.kind == crate::content::ReferenceTransformKind::Equip
                && matches!(target.target, ReferenceItemField::Known(_))));
        paired
            || !matches!(
                resolve_timed_definition(&definition, &policy.record().semantics),
                Ok(None)
            )
    }
}

/// The durable move of one wire request: only an `INSTANCE` handle names a durable item.
pub(super) fn durable_move(request: EquipmentMove) -> Option<character_equipment::EquipmentMove> {
    let (key, from_slot, to_slot) = match request {
        EquipmentMove::Equip { item, to } => (item, None, Some(durable_slot(to)?)),
        EquipmentMove::Unequip { item, from } => (item, Some(durable_slot(from)?), None),
    };
    let ItemKey::Instance(item) = key else {
        return None;
    };
    Some(character_equipment::EquipmentMove {
        item,
        from_slot,
        to_slot,
    })
}

/// The pre-durable checks of one move, under the caller's runtime lock: a living actor with no
/// pending spell commit, and a Channel content pin that is the generation whose policies decide
/// the move. `None` refuses it before any durable read.
pub(super) fn native_for_move<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g crate::content::ActiveGeneration>,
    dead: bool,
    pending_spell_commit: bool,
) -> Option<&'g NativeGameplayState> {
    if dead || pending_spell_commit {
        return None;
    }
    pinned_index(runtime, generation)?;
    let native = generation?.native_gameplay()?;
    (native.source_digest() == runtime.content_pin().server_artifact_digest()).then_some(native)
}

/// The equipment of `game_session_id`'s Character under the current item fence, with the
/// Channel content digest it was read at. `None` when the session is not current, the Channel
/// pin is another generation or the equipment owner cannot be read.
pub(super) async fn read_current_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    game_session_id: GameSessionId,
) -> Option<character_equipment::EquipmentSnapshot> {
    let retry = super::AdmissionRetryBudget::for_command(admission.root);
    let store = FreshAdmissionStore::from_root(admission.root.clone());
    // Join snapshots interleave these reads for multiple admitted players.
    // A busy holder proves neither an absent equipment view nor stale control.
    let current = retry
        .retry_command_guard(async || store.current_session_at(game_session_id).await)
        .await
        .map_err(super::flag_checkout)
        .ok()?
        .0;
    if current.session_state() != GameSessionState::Active {
        return None;
    }
    let fence = super::item_fence_of(current)?;
    let digest = pinned_equipment_digest(admission, &fence).await?;
    read_equipment_within(admission, &retry, &fence, digest).await
}

/// The Content digest of this runtime, when `fence` still names its scope and generation.
async fn pinned_equipment_digest(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Option<[u8; 32]> {
    let runtime = admission
        .root
        .without_holder_reservation(admission.runtime.lock())
        .await;
    if fence.runtime_scope != runtime.binding().runtime_scope()
        || fence.scope_ownership_generation != runtime.binding().scope_generation()
    {
        return None;
    }
    let digest = runtime.content_pin().server_artifact_digest();
    pinned_index(&runtime, admission.active_generation)?;
    if admission
        .active_generation?
        .native_gameplay()?
        .source_digest()
        != digest
    {
        return None;
    }
    Some(digest)
}

/// The runtime checks of an equipment read whose durable part is one snapshot.
async fn require_pinned_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Result<(), ()> {
    pinned_equipment_digest(admission, fence)
        .await
        .map(|_| ())
        .ok_or(())
}

/// Read equipment under an already resolved active or reconnectable fence, with the changes of
/// gear that are not saved yet.
pub(super) async fn read_equipment_within(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    retry: &super::AdmissionRetryBudget<'_>,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
    digest: [u8; 32],
) -> Option<character_equipment::EquipmentSnapshot> {
    let read = loop {
        match admission
            .root
            .read_movement_equipment(admission.character, admission.holder, fence, digest)
            .await
        {
            Ok(read) => break read,
            Err(character_equipment::EquipmentError::Durability(error)) => {
                if let Some(busy) = super::checkout_outcome(&error) {
                    if retry
                        .retries_unavailable(super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        continue;
                    }
                    super::park_command(busy);
                } else if super::loop_move::retryable_move_error(&error)
                    && retry.retries_changed_snapshot().await
                {
                    continue;
                }
                return None;
            }
            Err(_) => return None,
        }
    };
    if read.fence() != fence || read.equipment().content_digest != digest {
        return None;
    }
    let worn = &admission.states.owner_copies;
    Some(worn.wears(fence.game_session_id, read.equipment().clone()))
}

pub(super) async fn read_house_clock_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Result<character_equipment::EquipmentSnapshot, character_equipment::EquipmentError> {
    read_house_equipment_for(admission, actor, session, fence, true).await
}

pub(in crate::gameplay_transport) async fn read_house_equipment_for(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    clock: bool,
) -> Result<character_equipment::EquipmentSnapshot, character_equipment::EquipmentError> {
    use character_equipment::EquipmentError;
    let digest = house_equipment_digest(admission, actor, session, fence)
        .await
        .ok_or(EquipmentError::Rejected("house equipment fence"))?;
    let read = if clock {
        admission
            .root
            .read_house_clock_equipment(
                admission.character,
                admission.holder,
                &fence,
                *admission.channel_id.as_bytes(),
                digest,
            )
            .await
    } else {
        admission
            .root
            .read_house_equipment(
                admission.character,
                admission.holder,
                &fence,
                *admission.channel_id.as_bytes(),
                digest,
            )
            .await
    }?;
    if read.fence() != &fence
        || read.equipment().content_digest != digest
        || house_equipment_digest(admission, actor, session, fence).await != Some(digest)
    {
        return Err(EquipmentError::Rejected("house equipment fence changed"));
    }
    Ok(read.equipment().clone())
}

// A durable read can wait while native custody changes. Prove the same resident,
// lease, scope generation and active content both before and after that read.
async fn house_equipment_digest(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Option<[u8; 32]> {
    let runtime = admission.runtime.lock().await;
    let house = runtime.house_actor_state(actor, session).ok()?;
    if fence.game_session_id != session
        || house.scope != fence.runtime_scope
        || house.generation != fence.scope_ownership_generation
        || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
        || house.lease.generation() != fence.character_lease_generation
    {
        return None;
    }
    pinned_index(&runtime, admission.active_generation)?;
    let digest = runtime.content_pin().server_artifact_digest();
    (admission
        .active_generation?
        .native_gameplay()?
        .source_digest()
        == digest)
        .then_some(digest)
}

/// Domain 9's occupied equipment slots of `game_session_id`'s Character, in ascending wire slot
/// order. `None` when the session is not current, the Channel pin is another generation, the
/// equipment owner cannot be read or an item is not named by the pinned index.
pub(super) async fn observe_character_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    game_session_id: GameSessionId,
) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
    let equipment = observe_current_equipment(admission, game_session_id).await?;
    equipment_view(admission, equipment).await
}

/// [`read_current_equipment`] for a picture: one snapshot on a read connection, without a lock.
/// No write may be decided by it.
async fn observe_current_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    game_session_id: GameSessionId,
) -> Option<character_equipment::EquipmentSnapshot> {
    use super::connection::AdmissionRefusal::{Rejected, Unavailable};
    let digest = admission
        .root
        .without_holder_reservation(admission.runtime.lock())
        .await
        .content_pin()
        .server_artifact_digest();
    let mut refused = None;
    let read = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_unavailable(async || {
            admission
                .root
                .observe_movement_equipment(
                    admission.character,
                    admission.holder,
                    game_session_id,
                    digest,
                )
                .await
                .map_err(|error| match error {
                    character_equipment::EquipmentError::Durability(error)
                        if super::transient_preparation(&error) =>
                    {
                        refused = super::checkout_outcome(&error);
                        Unavailable
                    }
                    _ => {
                        refused = None;
                        Rejected
                    }
                })
        })
        .await;
    let Ok(read) = read else {
        // The enclosing attempt retries where this read may not wait.
        if let Some(busy) = refused {
            super::flag_busy(busy);
        }
        return None;
    };
    if pinned_equipment_digest(admission, read.fence()).await? != digest {
        return None;
    }
    let worn = &admission.states.owner_copies;
    Some(worn.wears(game_session_id, read.equipment().clone()))
}

/// The same domain-9 projection under the actual named-House actor and session. The actual
/// scope is retained through the native equipment reader; no Channel actor ref is manufactured.
/// As for the inventory half, a busy holder is waited for: it must not end a House join.
pub(super) async fn observe_house_character_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    game_session_id: GameSessionId,
) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
    use super::connection::AdmissionRefusal::{Rejected, Unavailable};
    let mut refused = None;
    let equipment = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_unavailable(async || {
            let (current, _) = FreshAdmissionStore::from_root(admission.root.clone())
                .current_session_at(game_session_id)
                .await
                .map_err(|error| {
                    refused = super::checkout_outcome(&error);
                    if super::transient_preparation(&error) {
                        Unavailable
                    } else {
                        Rejected
                    }
                })?;
            if current.session_state() != GameSessionState::Active {
                return Err(Rejected);
            }
            let fence = super::item_fence_of(current).ok_or(Rejected)?;
            match ClockCheckpointError::classify(
                read_house_equipment_for(admission, actor, game_session_id, fence, false)
                    .await
                    .map_err(ClockCheckpointError::from),
            ) {
                super::CheckoutOutcome::Acquired(snapshot) => Ok(snapshot),
                super::CheckoutOutcome::Busy(busy) => {
                    refused = Some(busy);
                    Err(Unavailable)
                }
                super::CheckoutOutcome::Failed(error) => {
                    refused = None;
                    error.report();
                    Err(Rejected)
                }
            }
        })
        .await;
    let Ok(equipment) = equipment else {
        // The enclosing attempt retries where this read may not wait.
        if let Some(busy) = refused {
            super::flag_busy(busy);
        }
        return None;
    };
    equipment_view(admission, equipment).await
}

pub(super) async fn equipment_view(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    equipment: character_equipment::EquipmentSnapshot,
) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
    let native = admission.active_generation?.native_gameplay()?;
    let index = pinned_index(
        &*admission.runtime.lock().await,
        admission.active_generation,
    )?;
    let mut equipment = equipment
        .items
        .iter()
        .map(|item| {
            let definition =
                super::timed_item_content::equipped_definition(native, &item.definition)?;
            Some((
                wire_slot(item.slot)?,
                ViewItem {
                    appearance_id: super::item_view::appearance_of(&definition),
                    key: ItemKey::Instance(item.item_instance_id),
                    item_definition_ref: definition_ref(index, &definition)?,
                    count: std::num::NonZeroU32::new(item.quantity)?,
                    sub_type: 0,
                },
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    equipment.sort_by_key(|(slot, _)| *slot);
    Some(equipment)
}

/// The equipment receipt of command 9's CommandRef. A session without an item fence has none.
pub(super) async fn committed_equipment_move(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
) -> super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    match equipment_move_receipt_with_wait(admission, actor, command, true).await {
        Ok(replay) => replay,
        Err(busy) => {
            #[cfg(test)]
            let _ = super::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY
                .try_with(|terminal| terminal.set(Some(busy)));
            super::park_command(busy);
            super::ReceiptOutcome::ReceiptReadFailed(super::ReceiptReadFailure::Unavailable)
        }
    }
}

/// A busy checkout before the receipt verdict can park for a bounded retry.
pub(super) async fn probe_equipment_move_receipt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
) -> Result<
    super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
    super::HolderBusy,
> {
    equipment_move_receipt_with_wait(admission, actor, command, false).await
}

async fn equipment_move_receipt_with_wait(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    wait_for_checkout: bool,
) -> Result<
    super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
    super::HolderBusy,
> {
    let Some(fence) = command.item_fence else {
        return Ok(crate::gameplay_transport::ReceiptOutcome::not_issued());
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return Ok(super::ReceiptOutcome::not_issued());
    };
    use super::{AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome};
    let budget = AdmissionRetryBudget::for_item_command(admission.root);
    // Force a real busy checkout on the first probe.
    #[cfg(test)]
    let held = if EQUIPMENT_RECEIPT_BUSY
        .try_with(|(armed, _)| armed.get())
        .unwrap_or(false)
    {
        let held = match super::fixture_checkout(admission.root.checkout_semantic_pass()) {
            Ok(held) => held,
            Err(error) => {
                super::report_checkout_failure(&error);
                return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                    super::ReceiptReadFailure::Unavailable,
                ));
            }
        };
        Some(held)
    } else {
        None
    };
    loop {
        match admission
            .root
            .checkout_equipment_move_receipt(
                admission.character,
                fence.character_id,
                CommandRef::new(command.game_session_id, command_id),
            )
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(EquipmentMoveReplay::Moved) => {
                admission.states.command_ingress.record_write(
                    CommandRef::new(command.game_session_id, command_id),
                    super::session_ingress::WriteState::Committed,
                );
                break;
            }
            CheckoutOutcome::Acquired(EquipmentMoveReplay::Absent) => {
                return Ok(super::ReceiptOutcome::not_issued());
            }
            CheckoutOutcome::Acquired(EquipmentMoveReplay::Conflicting) => {
                return Ok(super::ReceiptOutcome::Committed(
                    oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
                ));
            }
            CheckoutOutcome::Busy(busy) => {
                #[cfg(test)]
                if held.is_some() {
                    let close = EQUIPMENT_RECEIPT_BUSY.with(|(armed, close)| {
                        armed.set(false);
                        close.clone()
                    });
                    if let Some((closing, closed)) = close.as_deref() {
                        closing.notify_one();
                        closed.notified().await;
                    }
                    return Err(busy);
                }
                if !wait_for_checkout
                    || !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                {
                    return Err(busy);
                }
            }
            CheckoutOutcome::Failed(error)
                if super::loop_move::retryable_move_error(&error)
                    && budget.retries_changed_snapshot().await =>
            {
                continue;
            }
            CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Ok(
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                        crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                    ),
                );
            }
        }
    }
    super::record_committed();
    let session = command.game_session_id;
    if !admission
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&session)
        .is_some_and(|clock| clock.equipment_move_refresh_pending)
    {
        return Ok(crate::gameplay_transport::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
        ));
    }
    let _permit = match admission.try_spell_lane_permit().await.checkout_outcome() {
        CheckoutOutcome::Acquired(permit) => permit,
        CheckoutOutcome::Busy(busy) => {
            #[cfg(test)]
            let _ = super::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY
                .try_with(|terminal| terminal.set(Some(busy)));
            super::park_command(busy);
            return Ok(
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                ),
            );
        }
        CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            return Ok(
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                ),
            );
        }
    };
    let house = admission
        .runtime
        .lock()
        .await
        .house_actor_state(actor, session)
        .is_ok();
    Ok(
        match settle_equipment_move(admission, &budget, actor, fence, house).await {
            CheckoutOutcome::Acquired(()) => crate::gameplay_transport::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
            ),
            CheckoutOutcome::Busy(busy) => {
                #[cfg(test)]
                let _ = super::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY
                    .try_with(|terminal| terminal.set(Some(busy)));
                super::park_command(busy);
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                )
            }
            CheckoutOutcome::Failed(error) => {
                error.report();
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                )
            }
        },
    )
}

/// One equip or unequip of command 9 through the equipment owner. A dead actor, a pending spell
/// commit, another Channel generation, a session without an item fence or a handle that is not a
/// durable instance is refused before any durable write; a durable failure is `Unknown`.
pub(super) async fn move_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    request: EquipmentMove,
) -> EquipmentMoveResult {
    move_equipment_inner(
        admission,
        actor,
        command,
        MoveRequest::Exact(request),
        false,
    )
    .await
}

/// Hotkeys share the same equipment transaction and recheck fear under its writer lane.
pub(super) async fn move_hotkey_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    request: EquipmentMove,
) -> EquipmentMoveResult {
    move_equipment_inner(admission, actor, command, MoveRequest::Exact(request), true).await
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static BEFORE_EQUIPMENT_CUSTODY: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
}

enum MoveRequest {
    Exact(EquipmentMove),
    Hotkey {
        definition: crate::durability::item_mint::TypedDefinitionRef,
        slot: u8,
        upgrade_tier: Option<u8>,
    },
}

pub(super) async fn move_hotkey_carried(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    definition: crate::durability::item_mint::TypedDefinitionRef,
    slot: u8,
    upgrade_tier: Option<u8>,
) -> EquipmentMoveResult {
    move_equipment_inner(
        admission,
        actor,
        command,
        MoveRequest::Hotkey {
            definition,
            slot,
            upgrade_tier,
        },
        true,
    )
    .await
}

async fn move_equipment_inner(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    request: MoveRequest,
    hotkey: bool,
) -> EquipmentMoveResult {
    use super::hotkey_equip::RejectionStage;

    let refused = |stage: RejectionStage| {
        if hotkey {
            stage.log(command.command_id);
        } else {
            super::command_refused(command.command_id, stage.token());
        }
        EquipmentMoveResult::Refused(EquipmentMoveRefusal::Rejected)
    };
    let session = command.game_session_id;
    let Some(fence) = command.item_fence else {
        return refused(RejectionStage::EquipmentItemFence);
    };
    let house = admission
        .runtime
        .lock()
        .await
        .house_actor_state(actor, session)
        .is_ok();
    if house && hotkey {
        return refused(RejectionStage::EquipmentHouse);
    }
    // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard; the move is a key-33
    // writer. Holder exhaustion is retryable with no equipment move applied.
    // EXTRA can qualify a death's talisman reward. Settle earlier deaths before
    // changing that slot, then retain the lane returned by the queue recheck.
    let changes_extra = match &request {
        MoveRequest::Exact(
            EquipmentMove::Equip { to: slot, .. } | EquipmentMove::Unequip { from: slot, .. },
        ) => durable_slot(*slot) == Some(10),
        MoveRequest::Hotkey { slot, .. } => *slot == 10,
    };
    let lane = if changes_extra {
        admission.task_board_lane_after_kills().await
    } else {
        match admission.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(permit) => {
                super::CheckoutOutcome::Acquired(Some(permit))
            }
            super::CheckoutOutcome::Busy(busy) => super::CheckoutOutcome::Busy(busy),
            super::CheckoutOutcome::Failed(error) => super::CheckoutOutcome::Failed(error),
        }
    };
    let _permit = match lane {
        super::CheckoutOutcome::Acquired(Some(permit)) => permit,
        super::CheckoutOutcome::Acquired(None) => return EquipmentMoveResult::Deferred,
        super::CheckoutOutcome::Busy(busy) => return EquipmentMoveResult::Busy(busy),
        super::CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            return refused(RejectionStage::EquipmentAvailability);
        }
    };
    let trade_ready = match &request {
        MoveRequest::Hotkey { .. } => admission
            .states
            .player_trades
            .physical_service(command.game_session_id),
        MoveRequest::Exact(request) => {
            let key = match request {
                EquipmentMove::Equip { item, .. } | EquipmentMove::Unequip { item, .. } => item,
            };
            admission.states.player_trades.physical(
                command.game_session_id,
                match key {
                    ItemKey::Instance(id) => Some(*id),
                    _ => None,
                },
            )
        }
    };
    if !trade_ready {
        return refused(RejectionStage::EquipmentTrade);
    }
    let retry = super::AdmissionRetryBudget::for_item_command(admission.root);
    // The clock retains its pending occurrence if a checkpoint needs reconciliation.
    match retry
        .retry_equipment_checkpoint(async || {
            admission
                .checkpoint_equipment_clock(actor, session, true)
                .await
        })
        .await
    {
        super::CheckoutOutcome::Acquired(()) => {}
        super::CheckoutOutcome::Busy(busy) => return EquipmentMoveResult::Busy(busy),
        super::CheckoutOutcome::Failed(error) => {
            let commit_unknown = error.commit_unknown();
            error.report();
            return if commit_unknown {
                EquipmentMoveResult::Unknown
            } else {
                refused(RejectionStage::EquipmentAvailability)
            };
        }
    }
    let native = {
        let runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let dead = states.is_dead(actor);
        let pending = states.has_pending_spell_commit(actor, command.game_session_id);
        if hotkey
            && !super::hotkey_equip::condition_allows_equip(
                &runtime,
                actor,
                command.game_session_id,
                admission.owner_now().get(),
            )
        {
            return refused(RejectionStage::EquipmentCondition);
        }
        native_for_move(&runtime, admission.active_generation, dead, pending)
    };
    let Some(native) = native else {
        return refused(RejectionStage::EquipmentAvailability);
    };
    if house
        && house_equipment_digest(admission, actor, session, fence).await
            != Some(native.source_digest())
    {
        return refused(RejectionStage::EquipmentHouseDigest);
    }
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return refused(RejectionStage::EquipmentCommandId);
    };
    #[cfg(test)]
    if let Ok((ready, resume)) = BEFORE_EQUIPMENT_CUSTODY.try_with(Clone::clone) {
        ready.notify_one();
        resume.notified().await;
    }
    let source_selection = matches!(request, MoveRequest::Hotkey { .. });
    let intent = match request {
        MoveRequest::Hotkey {
            definition,
            slot,
            upgrade_tier,
        } => character_equipment::EquipmentIntent::Hotkey {
            definition,
            slot,
            upgrade_tier,
        },
        MoveRequest::Exact(request) => {
            let Some(character_equipment::EquipmentMove {
                item,
                from_slot,
                to_slot,
            }) = durable_move(request)
            else {
                return refused(RejectionStage::EquipmentRequest);
            };
            if hotkey {
                character_equipment::EquipmentIntent::HotkeyMove {
                    item,
                    from_slot,
                    to_slot,
                }
            } else {
                character_equipment::EquipmentIntent::Move {
                    item,
                    from_slot,
                    to_slot,
                }
            }
        }
    };
    let weights = NativeItemWeights(native);
    let elapsed = |items: &[[u8; 16]]| admission.equipment_move_imbuement_debits(session, items);
    let scoped_command = (
        CommandRef::new(session, command_id),
        house.then(|| *admission.channel_id.as_bytes()),
    );
    let commit = || async {
        let write = admission.root.checkout_equipment_intent(
            admission.character,
            admission.holder,
            &fence,
            scoped_command,
            &weights,
            (intent.clone(), Some(&elapsed)),
        );
        #[cfg(test)]
        if EQUIPMENT_ACK_LOSS.try_with(|_| ()).is_ok() {
            let (result, committed) = crate::durability::with_stalled_commit_response(write).await;
            EQUIPMENT_ACK_LOSS.with(|armed| armed.set(committed));
            return result;
        }
        write.await
    };
    let committed = if source_selection {
        loop {
            match commit().await.checkout_outcome() {
                super::CheckoutOutcome::Busy(busy) => {
                    if !retry
                        .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                        .await
                    {
                        break super::CheckoutOutcome::Busy(busy);
                    }
                }
                result => break result,
            }
        }
    } else {
        commit().await.checkout_outcome()
    };
    if let super::CheckoutOutcome::Acquired(Ok(receipt)) = &committed {
        if !house {
            super::record_committed();
        }
        admission.states.command_ingress.record_write(
            scoped_command.0,
            super::session_ingress::WriteState::Committed,
        );
        admission.commit_moved_imbuements(session, &receipt.removed_from_equipment);
    }
    // ATTACK-2: the swing weapon read before this move is no longer the equipment's, whatever
    // the outcome; the next swing waits for a fresh read.
    admission
        .states
        .attack
        .lock()
        .await
        .forget_weapon(actor, command.game_session_id);
    match committed {
        super::CheckoutOutcome::Acquired(Ok(receipt)) => {
            let refreshed = settle_equipment_move(admission, &retry, actor, fence, house).await;
            // The equip already committed. Publish its one-shot effect even if
            // the follow-up read cannot produce a client acknowledgement.
            apply_noxious_claw_equip(admission, actor, session, &receipt).await;
            match refreshed {
                super::CheckoutOutcome::Acquired(()) => {
                    super::record_committed();
                    EquipmentMoveResult::Committed
                }
                // House retains the committed receipt for publication on resume.
                super::CheckoutOutcome::Busy(_) if house => {
                    super::record_unresolved();
                    EquipmentMoveResult::Unknown
                }
                super::CheckoutOutcome::Busy(_) => EquipmentMoveResult::Committed,
                super::CheckoutOutcome::Failed(error) => {
                    error.report();
                    EquipmentMoveResult::Unknown
                }
            }
        }
        super::CheckoutOutcome::Acquired(Err(EquipmentMoveRefusal::Rejected)) => {
            refused(RejectionStage::EquipmentCommit)
        }
        super::CheckoutOutcome::Acquired(Err(refusal)) => EquipmentMoveResult::Refused(refusal),
        super::CheckoutOutcome::Busy(busy) => EquipmentMoveResult::Busy(busy),
        super::CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            if matches!(
                error,
                crate::durability::DurabilityError::CommitOutcomeUnknown
            ) {
                // Receipt replay must rebuild the clock and effects if this move committed.
                admission
                    .states
                    .timed_items
                    .sessions
                    .lock()
                    .await
                    .entry(session)
                    .or_default()
                    .equipment_move_refresh_pending = true;
                super::record_unresolved();
                admission.states.command_ingress.record_write(
                    scoped_command.0,
                    super::session_ingress::WriteState::IssuedUnknown,
                );
                EquipmentMoveResult::Unknown
            } else {
                refused(RejectionStage::EquipmentCommit)
            }
        }
    }
}

async fn settle_equipment_move(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    retry: &super::AdmissionRetryBudget<'_>,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    house: bool,
) -> super::CheckoutOutcome<(), ClockCheckpointError> {
    use super::CheckoutOutcome;
    let session = fence.game_session_id;
    let mut retried_worn_read = false;
    let checkpoint = retry
        .retry_equipment_checkpoint(async || {
            let checkpoint = admission
                .checkpoint_equipment_clock(actor, session, true)
                .await;
            if let Err(ClockCheckpointError::WornImbuementRead(error)) = &checkpoint
                && (matches!(error, crate::durability::DurabilityError::Unavailable)
                    || super::loop_move::retryable_move_error(error))
                && !retried_worn_read
                && tokio::time::Instant::now() < retry.deadline
            {
                // The custody receipt is already proven. A fresh sample
                // can replace the unreadable worn snapshot without reissuing it.
                retried_worn_read = true;
                return admission
                    .checkpoint_equipment_clock(actor, session, true)
                    .await;
            }
            checkpoint
        })
        .await;
    let refreshed = match checkpoint {
        CheckoutOutcome::Acquired(()) => {
            #[cfg(test)]
            let _held =
                if let Ok(barrier) = EQUIPMENT_PUBLICATION_BUSY.try_with(std::sync::Arc::clone) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                    match super::fixture_checkout(admission.root.checkout_semantic_pass()) {
                        Ok(held) => Some(held),
                        Err(error) => return CheckoutOutcome::Failed(error.into()),
                    }
                } else {
                    None
                };
            retry
                .retry_equipment_checkpoint(async || {
                    #[cfg(test)]
                    if let Ok(Some((entered, proceed))) =
                        BEFORE_POST_EQUIP_REFRESH.try_with(std::cell::RefCell::take)
                    {
                        entered.notify_one();
                        proceed.notified().await;
                    }
                    #[cfg(test)]
                    if FAIL_POST_EQUIP_REFRESH.with(|fail| fail.replace(false)) {
                        return Err(ClockCheckpointError::rejected("post-move refresh"));
                    }
                    if admission
                        .refresh_clock_equipment_effects(actor, session, fence, house)
                        .await?
                    {
                        Ok(())
                    } else {
                        Err(ClockCheckpointError::rejected("post-move refresh"))
                    }
                })
                .await
        }
        CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
        CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error),
    };
    let mut clocks = admission.states.timed_items.sessions.lock().await;
    if !matches!(refreshed, CheckoutOutcome::Acquired(())) {
        clocks
            .entry(session)
            .or_default()
            .equipment_move_refresh_pending = true;
    } else if matches!(refreshed, CheckoutOutcome::Acquired(()))
        && let Some(clock) = clocks.get_mut(&session)
    {
        clock.equipment_move_refresh_pending = false;
    }
    refreshed
}

impl super::AdmissionRetryBudget<'_> {
    async fn retry_equipment_checkpoint<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, ClockCheckpointError>,
    ) -> super::CheckoutOutcome<T, ClockCheckpointError> {
        loop {
            let outcome = ClockCheckpointError::classify(step().await);
            if !matches!(outcome, super::CheckoutOutcome::Busy(_))
                || !self
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await
            {
                return outcome;
            }
        }
    }
}

/// Crystal 201189f8: data/scripts/movements/claw_of_the_noxious_spawn.lua:3-18.
/// A committed equip has one neutral physical hit and one personal advance message.
async fn apply_noxious_claw_equip(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    receipt: &character_equipment::EquipmentReceipt,
) {
    use oteryn_gameplay_domain::domain::source_normal_draw::source_normal_draw;
    use oteryn_protocol_oteryn::analyser::AnalyserDamageSource;
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };

    let Some((slot, definition)) = &receipt.newly_equipped else {
        return;
    };
    if wire_slot(*slot) != Some(EquipmentSlot::Ring) || definition.production_key != CLAW.item {
        return;
    }
    let mut runtime = admission.runtime.lock().await;
    if !runtime
        .player_control_facts(actor, session)
        .is_ok_and(|facts| facts.control_loss.is_none())
        || super::actor_spell::qualified_protection_zone(
            &mut runtime,
            admission.movement_cells(),
            actor,
        ) != Some(false)
    {
        return;
    }
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let event = DecisionOccurrenceId::from_bytes(receipt.event_id);
    let Ok(roll) = deterministic_decision_u64(&root, event, "equipment.noxious-claw", 0) else {
        return;
    };
    let Some(damage) = source_normal_draw(roll, CLAW.minimum, CLAW.maximum) else {
        return;
    };
    let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
        admission.owner_now().get(),
    );
    let hit = admission
        .states
        .spell_states
        .lock()
        .await
        .apply_creature_damage_kind(
            &runtime,
            actor,
            session,
            damage,
            crate::player_lethal::PlayerHitKind::Physical,
            now,
            AnalyserDamageSource::None,
        );
    let Some(hit) = hit else {
        return;
    };
    if hit.damage.applied > 0
        && let Some(at) = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            admission.movement_cells(),
            actor,
        )
        && let Some(tile) = super::world_map::tile_pos(at.at)
    {
        at.map.facts.emit_movement_effect(tile, CLAW.effect);
    }
    let message = if deterministic_decision_u64(&root, event, "equipment.noxious-claw", 1)
        .is_ok_and(|roll| roll & 1 == 0)
    {
        CLAW.tightens
    } else {
        CLAW.pricks
    };
    admission
        .states
        .server_messages
        .send_current(session, ServerMessage::Advance(message.into()));
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static BEFORE_POST_EQUIP_REFRESH: std::cell::RefCell<Option<(
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    )>>;
}

#[cfg(test)]
thread_local! {
    static FAIL_POST_EQUIP_REFRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn fail_post_equip_refresh_once() {
    FAIL_POST_EQUIP_REFRESH.with(|fail| fail.set(true));
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::expect_used)]
    fn a_definition_the_generation_does_not_name_is_timed_and_never_enters_a_slot() {
        // The fixture generation has no Item profiles: no definition is known to be untimed.
        let controller =
            crate::content::native_gameplay::test_support::activated_with_item_keys(None);
        let native = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .expect("native gameplay");
        assert!(NativeItemWeights(native).is_timed_item("fixture:unknown", "definition-r1"));
        assert!(NativeItemWeights(native).is_timed_item("", ""));
        assert_eq!(
            NativeItemWeights(native).equipment_stack_class("fixture:unknown", "definition-r1"),
            crate::durability::item_transfer::ItemStackClass::Unknown
        );
    }

    #[test]
    fn only_an_instance_handle_names_a_durable_move() {
        let item = [0xA5; 16];
        assert_eq!(
            durable_move(EquipmentMove::Equip {
                item: ItemKey::Instance(item),
                to: EquipmentSlot::RightHand,
            }),
            Some(character_equipment::EquipmentMove {
                item,
                from_slot: None,
                to_slot: Some(5),
            })
        );
        assert_eq!(
            durable_move(EquipmentMove::Unequip {
                item: ItemKey::Instance(item),
                from: EquipmentSlot::Armor,
            }),
            Some(character_equipment::EquipmentMove {
                item,
                from_slot: Some(2),
                to_slot: None,
            })
        );
        assert_eq!(
            durable_move(EquipmentMove::Equip {
                item: ItemKey::Entity([7; super::super::world_spatial::ENTITY_IDENTITY_BYTES]),
                to: EquipmentSlot::Head,
            }),
            None
        );
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum HouseEquipmentFault {
    AckLoss,
    PublicationBusy,
    UnequipPublicationBusy,
    ReceiptBusy,
    ReceiptBusyEof,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static EQUIPMENT_RECEIPT_BUSY: (
        std::cell::Cell<bool>,
        Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>,
    );
    pub(in crate::gameplay_transport) static EQUIPMENT_ACK_LOSS: std::cell::Cell<bool>;
    pub(in crate::gameplay_transport) static EQUIPMENT_PUBLICATION_BUSY: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(super) fn noxious_claw() -> &'static str {
    CLAW.item
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ClawContent {
    item: &'static str,
    tightens: &'static str,
    pricks: &'static str,
    minimum: u32,
    maximum: u32,
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CLAW: std::sync::LazyLock<ClawContent> = std::sync::LazyLock::new(|| {
    let content: ClawContent = serde_json::from_str(include_str!(
        "../../../../../content/items/noxious-claw.json"
    ))
    .expect("invalid items/noxious-claw content");
    assert!(content.minimum <= content.maximum && content.maximum - content.minimum <= 30_000);
    content
});

#[test]
fn load_claw_content() {
    assert!(!CLAW.item.is_empty());
}
