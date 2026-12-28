//! W07 uses the existing Item USE/use-with command and the existing Type2 craft owner.
//! The client selects carried handles; pinned content and durable custody select the outcome.

pub mod cadence;
pub mod completion_notice;
pub mod content;
pub mod entry;
pub mod handoff;
pub mod handoff_owner;
pub mod owner_runtime;
pub mod passages;
pub mod rewards;
pub mod runtime;
pub mod scene;

use crate::durability::item_craft::soulpit::{SoulCoreCraftRequest, is_soul_core_craft_source};
use crate::durability::item_mint::GroundPlacement;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SOULPIT_TEST_HANDOFF_ID: [u8; 16];
}

#[cfg_attr(any(test, feature = "test-support"), track_caller)]
pub fn outcome(disposition: UseDisposition) -> UseOutcome {
    #[cfg(any(test, feature = "test-support"))]
    eprintln!(
        "SRX3_SOULPIT disposition={disposition:?} source={}",
        std::panic::Location::caller()
    );
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SOUL_CORE_CANDIDATE_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<'a, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, '_, '_, H> {
    /// A historical receipt is checked before resolving handles which a successful craft
    /// may have retired. Every live mutation still proves current actor and item authority.
    #[allow(clippy::result_unit_err)]
    pub async fn use_soul_core(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if !matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        ) || !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
        {
            return Ok(None);
        }
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        let id = CommandId::new(command.command_id).map_err(|_| ())?;
        let reference = CommandRef::new(command.game_session_id, id);
        let definition = match intent.target {
            UseTarget::ItemByDefinition(wanted) => native.item_index().and_then(|index| {
                oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
                    index, wanted,
                )
            }),
            _ => None,
        };
        let instance = match (&intent.target, source) {
            (UseTarget::Item(_), Some(ItemKey::Instance(id))) => Some(id),
            _ => None,
        };
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            instance.map(ItemKey::Instance),
            |carried| is_soul_core_craft_source(native, carried),
        ) {
            return Ok(None);
        }
        // A prior Soul Core command may have retired its original handles.
        // The applicability check grants no authority to replay or mutate.
        if !definition
            .as_ref()
            .is_some_and(|definition| is_soul_core_craft_source(native, definition))
        {
            #[cfg(any(test, feature = "test-support"))]
            if let Ok(barrier) = SOUL_CORE_CANDIDATE_CHECKOUT.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            match self
                .root
                .has_soul_core_craft_candidate(
                    self.character,
                    self.world_id,
                    reference,
                    instance,
                    native,
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
            }
        }

        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(crate::durability::DurabilityError::HolderBusy(busy)) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                return Ok(None);
            }
            Err(_) => return Ok(Some(outcome(UseDisposition::Rejected))),
        };
        let mut request = SoulCoreCraftRequest {
            command: reference,
            source: [0; 16],
            target: [0; 16],
            intent: encode_item_use_intent(intent).map_err(|_| ())?,
            ground: None,
        };
        let history = self
            .root
            .craft_soul_core(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &NativeItemWeights(native).with_suspended_imbuements(&self.hosted, None),
                true,
            )
            .await;
        match history {
            Ok(Some(result)) => return Ok(Some(outcome(result))),
            Ok(None) => {}
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        // Historical receipts above remain readable after ownership changes. A new
        // command must reject a stale scope before the fenced inventory reader;
        // otherwise its expected authority refusal would close the connection.
        {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if fence.game_session_id != command.game_session_id
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(_) => return Ok(Some(outcome(UseDisposition::Rejected))),
        };
        let source = instance.or_else(|| {
            definition
                .as_ref()
                .and_then(|definition| inventory.first_unreserved(definition, &[]).ok())
        });
        let Some(source) = source else {
            return Ok(None);
        };
        let carried = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry));
        let Some(source_item) = carried
            .clone()
            .find(|entry| entry.item.item_instance_id == source)
        else {
            return Ok(None);
        };
        if !is_soul_core_craft_source(native, &source_item.item.definition) {
            return Ok(None);
        }
        let Some(ItemKey::Instance(target)) = target else {
            return Ok(Some(outcome(UseDisposition::StaleState)));
        };
        if !carried
            .clone()
            .any(|entry| entry.item.item_instance_id == target)
        {
            return Ok(Some(outcome(UseDisposition::StaleState)));
        }
        for item in [source, target] {
            if !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(item))
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        request.source = source;
        request.target = target;
        request.ground = {
            let mut runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let binding = runtime.binding();
            if fence.game_session_id != command.game_session_id
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || pinned_index(&runtime, self.active_generation).is_none()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let pin = runtime.content_pin();
            let content_revision = format!(
                "sha256:{}",
                pin.server_artifact_digest()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            );
            let native_room_placement_context = pin.frame_binding_digest().to_vec();
            let Some(at) = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
            else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            let mut spatial_position = Vec::with_capacity(10);
            spatial_position.extend_from_slice(&at.at.x.to_be_bytes());
            spatial_position.extend_from_slice(&at.at.y.to_be_bytes());
            spatial_position.extend_from_slice(&at.at.floor.to_be_bytes());
            Some(GroundPlacement {
                spatial_position,
                corpse_ref: Vec::new(),
                map_revision: crate::map::overlay::map_revision(at.map.overlay.base()),
                content_revision,
                native_room_placement_context,
            })
        };
        if !self.bind_use_receipt_owner(command, Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Craft)) {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let result = match self
            .root
            .craft_soul_core(
                &permit,
                self.character,
                self.holder,
                fence,
                request,
                native,
                &NativeItemWeights(native).with_suspended_imbuements(&self.hosted, None),
                false,
            )
            .await
        {
            Ok(Some(result)) => result,
            Err(
                crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout,
            ) => {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            Ok(None) => return Err(()),
            Err(error) => {
                // A refused checkout issued nothing; any other failure may have.
                let busy =
                    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&error)
                        .ok_or(())?;
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        };
        if result == UseDisposition::Committed {
            self.states.loop_ground.invalidate();
        }
        Ok(Some(outcome(result)))
    }
}
