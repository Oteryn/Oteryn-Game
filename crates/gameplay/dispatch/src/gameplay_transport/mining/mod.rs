//! MINING-1: real USE adapter for the Reference pick's shiny-stone refining.
//! The original bounded intent binds the receipt; an unknown commit closes the
//! connection without sequencing a false terminal refusal.

use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_ref_admission::{NativeItemWeights, pinned_index};
use super::item_view::{ItemKey, SessionItemView};
use super::{
    AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission, checkout_outcome, park_command,
    report_checkout_failure,
};
use crate::durability::CheckoutOutcome;
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_gameplay_items::mining::{PICK, refined_item};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

/// One map-target USE. CRAFT-1 owns map-station targets; a map-item handle naming a
/// live instance is a pick target. An unresolved handle may still be a retained pick
/// receipt whose last stone was transformed, so only its committed replay is kept
/// before the station owner.
pub(super) async fn dispatch_map_use<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
) -> Option<UseOutcome> {
    let target = match intent.use_with_map_item {
        Some(MapUseTarget::Item(handle)) => Some(view.and_then(|v| v.resolve(handle))),
        _ => None,
    };
    match target {
        Some(Some(ItemKey::Instance(_))) => {
            let result = dispatch(authority, actor, command, intent.clone(), view).await?;
            // Shrine enchanting resolves only a handle source; a definition-sourced use keeps the pick's NothingToUse.
            if result.disposition == UseDisposition::NothingToUse
                && matches!(intent.target, UseTarget::Item(_))
            {
                super::item_craft::dispatch(authority, actor, command, intent, view).await
            } else {
                Some(result)
            }
        }
        Some(None) => {
            let replay = dispatch(authority, actor, command, intent.clone(), view).await?;
            if replay.disposition == UseDisposition::Committed {
                Some(replay)
            } else {
                super::item_craft::dispatch(authority, actor, command, intent, view).await
            }
        }
        _ => super::item_craft::dispatch(authority, actor, command, intent, view).await,
    }
}

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
) -> Option<UseOutcome> {
    let source = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| v.resolve(handle)),
        _ => None,
    };
    let target = match intent.use_with_map_item {
        Some(MapUseTarget::Item(handle)) => view.and_then(|v| v.resolve(handle)),
        _ => None,
    };
    authority
        .use_pick(actor, command, intent, source, target)
        .await
}

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

/// Why an attempt stopped before its write.
enum Refused {
    Answer(UseDisposition),
    /// The holder was busy and nothing was written, so the attempt is repeated.
    Busy(crate::durability::HolderBusy),
}

impl From<UseDisposition> for Refused {
    fn from(disposition: UseDisposition) -> Self {
        Self::Answer(disposition)
    }
}

impl From<ItemUseError> for Refused {
    fn from(error: ItemUseError) -> Self {
        match error {
            // Both users of this are reads: a cancelled statement is read again.
            ItemUseError::Unavailable(error) => {
                let error =
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(error);
                checkout_outcome(&error)
                    .map_or_else(|| refused("read", format_args!("{error:?}")), Self::Busy)
            }
            error => refused("read", format_args!("{error:?}")),
        }
    }
}

/// Names the reason of a plain `Rejected`, which the player's answer does not carry.
fn refused(stage: &str, cause: std::fmt::Arguments<'_>) -> Refused {
    super::operator_event(&format!(
        "event=pick_refine_refused stage={stage} cause={cause}"
    ));
    Refused::Answer(UseDisposition::Rejected)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_pick_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let busy = match self
                .refine(actor, command, intent.clone(), source, target)
                .await
            {
                Ok(value) => return value.map(outcome),
                Err(Refused::Answer(disposition)) => return Some(outcome(disposition)),
                Err(Refused::Busy(busy)) => busy,
            };
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                park_command(busy);
                return None;
            }
        }
    }

    async fn refine(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseDisposition>, Refused> {
        let fence = command.item_fence.ok_or(UseDisposition::Rejected)?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| UseDisposition::Rejected)?,
        );
        let encoded = encode_item_use_intent(&intent).map_err(|_| UseDisposition::Rejected)?;
        let binding: [u8; 32] = Sha256::digest(&encoded).into();
        let _permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => permit,
            CheckoutOutcome::Busy(busy) => return Err(Refused::Busy(busy)),
            CheckoutOutcome::Failed(error) => {
                report_checkout_failure(&error);
                return Err(UseDisposition::Rejected.into());
            }
        };
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let cause = if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|f| f.control_loss.is_none())
            {
                Some("control_loss")
            } else if states.is_dead(actor) {
                Some("dead")
            } else if !states.spell_idle(&runtime, actor, command.game_session_id) {
                Some("spell_busy")
            } else {
                None
            };
            if let Some(cause) = cause {
                return Err(refused("player", format_args!("{cause}")));
            }
        }
        match self
            .root
            .read_pick_refining_receipt(self.character, fence, command_ref, binding)
            .await
        {
            Ok(Some(_)) => return Ok(Some(UseDisposition::Committed)),
            Ok(None) => {}
            Err(error) => return Err(error.into()),
        }
        let native = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .ok_or(UseDisposition::NothingToUse)?;
        let index = {
            let runtime = self.runtime.lock().await;
            pinned_index(&runtime, self.active_generation).ok_or(UseDisposition::Rejected)?
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await?;
        let bag = inventory
            .backpack
            .as_ref()
            .ok_or(UseDisposition::StaleState)?;
        let tool = match intent.target {
            UseTarget::ItemByDefinition(wanted) => {
                let (key, revision) = index
                    .definition_at(wanted)
                    .ok_or(UseDisposition::NothingToUse)?;
                inventory
                    .first_unreserved(
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .map_err(|_| UseDisposition::NothingToUse)?
            }
            UseTarget::Item(_) => match source {
                Some(ItemKey::Instance(id)) => id,
                _ => return Err(UseDisposition::StaleState.into()),
            },
            _ => return Err(UseDisposition::NothingToUse.into()),
        };
        let Some(ItemKey::Instance(target)) = target else {
            return Err(UseDisposition::NothingToUse.into());
        };
        let entries = bag
            .entries
            .iter()
            .chain(inventory.nested.iter().map(|(_, e)| e));
        let pick = entries
            .clone()
            .find(|e| e.item.item_instance_id == tool)
            .ok_or(UseDisposition::StaleState)?;
        if pick.item.definition.production_key != PICK {
            return Err(UseDisposition::NothingToUse.into());
        }
        let stone = entries
            .clone()
            .find(|e| e.item.item_instance_id == target)
            .ok_or(UseDisposition::StaleState)?;
        // Occurrence is the target instance and remaining quantity, rather than the
        // client-chosen command id: changing a command cannot reroll a refused attempt.
        let mut occurrence = [0; 16];
        let digest = Sha256::new()
            .chain_update(b"oteryn.pick.refine.v1")
            .chain_update(target)
            .chain_update(stone.item.quantity.to_be_bytes())
            .finalize();
        occurrence.copy_from_slice(&digest[..16]);
        let root = GameplayDecisionRoot::from_bytes(native.source_digest());
        let draw = deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(occurrence),
            "pick.refine.draw",
            0,
        )
        .map_err(|_| UseDisposition::Rejected)?;
        let percentile = u8::try_from(crate::spell::uniform_draw(draw, 1, 100))
            .map_err(|_| UseDisposition::Rejected)?;
        let key = refined_item(
            &pick.item.definition.production_key,
            &stone.item.definition.production_key,
            percentile,
        )
        .ok_or(UseDisposition::NothingToUse)?;
        let revision = index.revision(key).ok_or(UseDisposition::NothingToUse)?;
        let output = TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: revision.into(),
        };
        let flask = inventory
            .plan_flask(stone, output, || crate::operator_files::uuid_v7().ok())
            .map_err(|error| refused("plan", format_args!("{error:?}")))?;
        let flask = Some(flask)
            .filter(|plan| !matches!(plan, ItemUseFlaskPlan::Missing | ItemUseFlaskPlan::None))
            .ok_or(UseDisposition::Full)?;
        let request = ItemUseRequest {
            kind: ItemUseKind::PickRefine {
                tool,
                wire_binding: binding,
                percentile,
            },
            command_id: command.command_id,
            content_revision: inventory.content_revision,
            ruleset_revision: inventory.ruleset_revision,
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            transaction_id: crate::operator_files::uuid_v7()
                .map_err(|_| UseDisposition::Rejected)?,
            event_id: crate::operator_files::uuid_v7().map_err(|_| UseDisposition::Rejected)?,
            occurred_at_unix_ms: i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| UseDisposition::Rejected)?
                    .as_millis(),
            )
            .map_err(|_| UseDisposition::Rejected)?,
            server_build_id: SERVER_BUILD_ID.into(),
            source_item_instance_id: target,
            source_definition: stone.item.definition.clone(),
            source_quantity_before: stone.item.quantity,
            flask,
        };
        let content = NativeItemWeights(native).for_admission(self);
        self.mark_use_receipt(
            command,
            Some(super::session_ingress::UseReceipt::MiningPick { binding }),
        );
        match self
            .root
            .commit_pick_refining(self.character, self.holder, fence, request, &content)
            .await
        {
            Ok(_) => {
                #[cfg(test)]
                if test_faults::take() {
                    return Ok(None);
                }
                Ok(Some(UseDisposition::Committed))
            }
            Err(crate::durability::item_use::ItemUseError::Unavailable(error)) => {
                if super::command_write::record_use_error(&error) {
                    Ok(None)
                } else {
                    let _ = refused("store", format_args!("{error:?}"));
                    self.complete_consumable(command, UseDisposition::Rejected);
                    Ok(Some(UseDisposition::Rejected))
                }
            }
            Err(crate::durability::item_use::ItemUseError::StaleState) => {
                self.mark_use_receipt(command, None);
                Err(UseDisposition::StaleState.into())
            }
            Err(crate::durability::item_use::ItemUseError::ConflictingCommand) => {
                match self
                    .root
                    .read_pick_refining_receipt(self.character, fence, command_ref, binding)
                    .await
                {
                    Ok(Some(_)) => Ok(Some(UseDisposition::Committed)),
                    Err(crate::durability::item_use::ItemUseError::Unavailable(_)) => Ok(None),
                    _ => Err(UseDisposition::Rejected.into()),
                }
            }
            Err(error) => {
                self.mark_use_receipt(command, None);
                Err(refused("store", format_args!("{error:?}")))
            }
        }
    }
}

#[cfg(test)]
pub(super) mod test_faults {
    use std::cell::Cell;
    thread_local! { static LOSE_ACK: Cell<bool> = const { Cell::new(false) }; }
    pub(in crate::gameplay_transport) fn lose_next_ack() {
        LOSE_ACK.set(true);
    }
    pub(super) fn take() -> bool {
        LOSE_ACK.replace(false)
    }
}
