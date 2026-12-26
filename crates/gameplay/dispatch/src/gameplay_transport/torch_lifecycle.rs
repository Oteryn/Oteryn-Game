//! Ordinary USE of a visible torch uses the same command and actor fences as other Item actions.
use super::ComposedFreshAdmission;
use super::channel_journal::NotRecorded;
use super::composed_admission::current_item_actor;
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_use::from_memory::{PLANS, SAVED_WITHIN};
use super::item_view::ItemKey;
use super::plain_object::answered;
use crate::durability::item_queue::QueuedItem;
use crate::durability::torch_lifecycle::{TorchUse, plan_torch};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::sync::Arc;
use tokio::time::Instant;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A bundle needs both the client references and the portable native profiles before any use
    /// can create one of the successor stages.
    fn torches_are_complete(&self) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return false;
        };
        let Some(index) = native.item_index() else {
            return false;
        };
        !(TORCH_STAGES.first..=TORCH_STAGES.last).any(|id| {
            use crate::content::native_gameplay::{NativeItemDestination, NativeItemStackClass};
            let key = format!("oteryn:item.tibia.i{id}");
            index
                .definition_ref("Item", &key, "definition-r1")
                .is_none()
                || native
                    .item_policy(&key, "definition-r1")
                    .is_none_or(|policy| {
                        let admission = &policy.record().admission;
                        !admission.materializable
                            || admission.stack_class != NativeItemStackClass::NonStackable
                            || !admission
                                .legal_destinations
                                .contains(&NativeItemDestination::CharacterInventory)
                            || !admission
                                .legal_destinations
                                .contains(&NativeItemDestination::Ground)
                    })
        })
    }

    /// USE of a torch in the main backpack itself, answered from memory. `None`: nothing has
    /// happened, and [`Self::use_torch_intent`] decides. That is every torch on the Ground, worn or
    /// in a bag, and the last seconds of a stage.
    pub(super) async fn use_torch_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let (journal, saved) = self.journal_of(&fence)?;
        let Some(ItemKey::Instance(item)) = source else {
            return None;
        };
        // A use with an unknown COMMIT is settled by its own owner first.
        if !self.torches_are_complete() || self.item_use_pending(actor, session).await {
            return None;
        }
        let words = encode_item_use_intent(intent).ok()?;
        let reference = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            if let Some((disposition, _)) = self.repeated_use(actor, command).await {
                return Some(answered(disposition));
            }
            let carried = self.carried_copy(journal, saved, fence).await?;
            let recorded = {
                let (runtime, mut states) = self.runtime_with_spell_states().await;
                let states = &mut *states;
                let transaction = crate::operator_files::uuid_v7().ok()?;
                let (torch, after) = plan_torch(
                    &carried,
                    item,
                    (reference, words.clone()),
                    transaction,
                    std::time::Instant::now(),
                )?;
                if !current_item_actor(&runtime, states, actor, fence)
                    || states.is_dead(actor)
                    || !self.states.player_trades.physical(session, Some(item))
                    || !states.item_uses.admit_move(
                        &runtime,
                        (actor, session),
                        &[item],
                        self.owner_ms(),
                    )
                {
                    return None;
                }
                let entry = QueuedItem::new(transaction, &fence, vec![item], Arc::new(torch));
                let recorded = journal.record_item(entry, &carried, after);
                if recorded.is_ok() {
                    states
                        .item_uses
                        .used(&runtime, actor, session, command.command_id);
                }
                recorded
            };
            match recorded {
                Ok(()) => {
                    // Nothing stored was written, so what a step reads is still right.
                    self.states.owner_copies.keep_after_command(session);
                    self.complete_consumable(command, UseDisposition::Committed);
                    return Some(answered(UseDisposition::Committed));
                }
                Err(NotRecorded::Differs) => {}
                Err(NotRecorded::Frozen) => {
                    tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .ok()?;
                }
                Err(_) => return None,
            }
        }
        None
    }

    pub(super) async fn use_torch_intent(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        if !matches!(intent.target, UseTarget::Item(_))
            || intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Ok(None);
        }
        if !self.torches_are_complete() || super::use_admission::rules_out_torch(command) {
            return Ok(None);
        }
        let item = match source {
            Some(ItemKey::Instance(id)) => Some(id),
            None => None, // A committed command can be retried after its handle retired.
            _ => return Ok(None),
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, item)
        {
            return Ok(Some(UseOutcome::rejected()));
        }
        let permit = self.spell_lane_permit().await.map_err(|_| ())?;
        let request = {
            let runtime = self.runtime.lock().await;
            let pin = runtime.content_pin();
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .bound_attacker_lease(actor, command.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
                || self.states.spell_states.lock().await.is_dead(actor)
            {
                return Ok(Some(UseOutcome::rejected()));
            }
            let position = runtime
                .read_actor_position(actor)
                .map_err(|_| ())?
                .position();
            TorchUse {
                command: CommandRef::new(
                    command.game_session_id,
                    CommandId::new(command.command_id).map_err(|_| ())?,
                ),
                item,
                intent: encode_item_use_intent(intent).map_err(|_| ())?,
                position,
                // The current SQL owner checks the digest of the stored map revision.
                map_digest: pin.map_revision_digest(),
                frame_digest: pin.frame_binding_digest(),
                content_digest: pin.server_artifact_digest(),
            }
        };
        let mut ground = super::loop_move::GroundChange(Some(&self.states.loop_ground));
        let result = self
            .root
            .use_torch(&permit, self.character, self.holder, fence, request)
            .await
            .map_err(|_| ())?;
        if result != Some(UseDisposition::Committed) {
            ground.0 = None;
        }
        Ok(result.map(|disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        }))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TorchStages {
    first: u16,
    last: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TORCH_STAGES: std::sync::LazyLock<TorchStages> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/torch-stages.json"
    ))
    .expect("invalid torch-stages content")
});

#[test]
fn loads_torch_stages() {
    assert!(TORCH_STAGES.first <= TORCH_STAGES.last);
}
