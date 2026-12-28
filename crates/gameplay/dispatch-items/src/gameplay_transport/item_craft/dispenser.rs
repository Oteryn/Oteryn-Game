//! Flask-on-dispenser is an ordinary USE_WITH, composed with the item action owner.

use crate::durability::CheckoutOutcome;
use crate::durability::consume_transform::{
    ConsumeTransformRequest, ConsumeTransformResult, DispenserActionContext,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::map_item_mint::MapItemMintError;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static DISPENSER_LOST_ACK: ();
    pub static DISPENSER_COLLISION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static DISPENSER_ACK_BARRIER: std::sync::Arc<tokio::sync::Notify>;
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn with_dispenser_lost_ack<F: std::future::Future>(&self, future: F) -> F::Output {
        DISPENSER_LOST_ACK.scope((), future).await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn use_dispenser(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
            return Ok(None);
        };
        let outcome = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(crate::durability::DurabilityError::HolderBusy(busy)) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                return Ok(None);
            }
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        let weights = NativeItemWeights(native).for_admission(&self.0);
        let mut request = ConsumeTransformRequest {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| ())?,
            ),
            source: [0; 16],
            target: None,
            intent: oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                .map_err(|_| ())?,
        };
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            use crate::durability::consume_transform::HouseActionContext;
            let context = {
                let runtime = self.runtime.lock().await;
                if pinned_index(&runtime, self.active_generation).is_none() {
                    return Ok(outcome(UseDisposition::StaleState));
                }
                let Ok(context) = HouseActionContext::from_native_owner(
                    &runtime,
                    actor,
                    command.game_session_id,
                    fence,
                ) else {
                    return Ok(outcome(UseDisposition::Rejected));
                };
                context
            };
            let receipt = match self
                .root
                .consume_dispenser_in_house(
                    &permit,
                    self.character,
                    self.holder,
                    &context,
                    request.clone(),
                    native,
                    &weights,
                    true,
                )
                .await
            {
                Ok(receipt) => receipt,
                Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            };
            if let Some(receipt) = receipt {
                return Ok(
                    if receipt.recipe.as_deref() == Some("oteryn:dispenser.fill") {
                        outcome(receipt.disposition)
                    } else {
                        self.mark_use_receipt(command, None);
                        None
                    },
                );
            }
            let (Some(ItemKey::Instance(flask)), Some(ItemKey::Instance(dispenser))) =
                (source, target)
            else {
                return Ok(None);
            };
            if flask == dispenser {
                return Ok(None);
            }
            if !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(flask))
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(dispenser))
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
            request.source = flask;
            request.target = Some(dispenser);
            let owns_receipt = self.bind_use_receipt_owner(
                command,
                Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Dispenser(
                    request.intent.clone(),
                )),
            );
            let Some(receipt) = self.transform_use_result(
                command,
                self.root
                    .consume_dispenser_in_house(
                        &permit,
                        self.character,
                        self.holder,
                        &context,
                        request,
                        native,
                        &weights,
                        false,
                    )
                    .await,
            )?
            else {
                if owns_receipt {
                    self.mark_use_receipt(command, None);
                }
                return Ok(None);
            };
            if receipt.disposition == UseDisposition::NothingToUse {
                if owns_receipt {
                    self.mark_use_receipt(command, None);
                }
                return Ok(None);
            }
            return self
                .finish_dispenser(command.game_session_id, Some(receipt))
                .await;
        }
        let receipt = match self
            .root
            .consume_transform_detailed(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &weights,
                true,
            )
            .await
        {
            Ok(receipt) => receipt,
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        if let Some(receipt) = receipt {
            return if receipt.recipe.as_deref() == Some("oteryn:dispenser.fill") {
                self.finish_dispenser(command.game_session_id, Some(receipt))
                    .await
            } else {
                self.mark_use_receipt(command, None);
                Ok(None)
            };
        }
        let Some(ItemKey::Instance(flask)) = source else {
            return Ok(None);
        };
        let (instance, map_mint) = match target {
            Some(ItemKey::Instance(dispenser)) if flask != dispenser => (Some(dispenser), None),
            Some(ItemKey::Instance(_)) => return Ok(None),
            _ => {
                let runtime = self.runtime.lock().await;
                let Some(mint) = self.map_cask_request(&runtime, intent, target, request.command)
                else {
                    return Ok(None);
                };
                (None, Some(mint))
            }
        };
        let inventory = match self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
        {
            Ok(inventory) => inventory,
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        let mut entries = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item));
        let Some(source) = entries.clone().find(|item| item.item_instance_id == flask) else {
            return Ok(None);
        };
        if let Some((mint, position)) = map_mint {
            if !matching_flask(&mint.item.definition, &source.definition) {
                return Ok(None);
            }
            {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                if !dispenser_actor_current(&runtime, &states, actor, command)
                    || runtime.binding().runtime_scope() != fence.runtime_scope
                    || runtime.binding().scope_generation() != fence.scope_ownership_generation
                    || !self
                        .states
                        .player_trades
                        .physical(command.game_session_id, Some(flask))
                {
                    return Ok(outcome(UseDisposition::Rejected));
                }
                let Some((positioned, at)) = runtime
                    .positioned_player_for_session(command.game_session_id)
                    .map_err(|_| ())?
                else {
                    return Ok(outcome(UseDisposition::Rejected));
                };
                if positioned != actor {
                    return Ok(outcome(UseDisposition::Rejected));
                }
                let at = at.position();
                if at.floor != position.floor
                    || at.x.abs_diff(position.x) > 1
                    || at.y.abs_diff(position.y) > 1
                {
                    return Ok(outcome(UseDisposition::TooFar));
                }
            }
            request.source = flask;
            let owns_receipt = self.bind_use_receipt_owner(
                command,
                Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Dispenser(
                    request.intent.clone(),
                )),
            );
            let _ground_change =
                oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(Some(
                    &self.states.loop_ground,
                ));
            let receipt = match self
                .root
                .consume_dispenser_from_map(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    request,
                    mint,
                    native,
                    &weights,
                )
                .await
            {
                Ok(receipt) => receipt,
                Err(MapItemMintError::Refused(_)) => {
                    return Ok(outcome(UseDisposition::StaleState));
                }
                Err(MapItemMintError::Unavailable(
                    crate::durability::DurabilityError::CommitTransactionTimeout
                    | crate::durability::DurabilityError::CommitRejected,
                )) => {
                    self.complete_consumable(command, UseDisposition::Rejected);
                    return Ok(outcome(UseDisposition::Rejected));
                }
                Err(MapItemMintError::Unavailable(_) | MapItemMintError::CapacityExceeded) => {
                    return Err(());
                }
                Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            };
            if receipt.is_none() && owns_receipt {
                self.mark_use_receipt(command, None);
            }
            return self
                .finish_dispenser(command.game_session_id, receipt)
                .await;
        }
        let dispenser = instance.ok_or(())?;
        let target_definition;
        let ground_source;
        if let Some(target) = entries.find(|item| item.item_instance_id == dispenser) {
            target_definition = target.definition.clone();
            ground_source = None;
        } else {
            let target = match self
                .root
                .read_ground_action_source(self.character, fence, dispenser)
                .await
            {
                Ok(Some(target)) => target,
                Ok(None) => return Ok(None),
                Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            };
            target_definition = target.definition().clone();
            ground_source = Some(target);
        }
        if !matching_flask(&target_definition, &source.definition) {
            return Ok(None);
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(flask))
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(dispenser))
        {
            return Ok(outcome(UseDisposition::Rejected));
        }
        let ground_context = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !dispenser_actor_current(&runtime, &states, actor, command)
                || pinned_index(&runtime, self.active_generation).is_none()
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
            let room = self.rooms().gate_ground_item_action();
            if ground_source.is_some() && room.is_none() {
                return Ok(outcome(UseDisposition::NotPossible));
            }
            // The actor's own tile receives potions that do not fit the carried tree.
            let map_revision = self
                .bundle_map()
                .map(|map| crate::map::overlay::map_revision(map.overlay.base()));
            match DispenserActionContext::from_native_owner(
                room,
                &runtime,
                actor,
                command.game_session_id,
                ground_source,
                map_revision.as_deref(),
            ) {
                Ok(context) => context,
                Err("ground action source is not adjacent in current scope") => {
                    return Ok(outcome(UseDisposition::TooFar));
                }
                Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            }
        };
        request.source = flask;
        request.target = Some(dispenser);
        let owns_receipt = self.bind_use_receipt_owner(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Dispenser(
                request.intent.clone(),
            )),
        );
        let _ground_change =
            oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(
                ground_context
                    .touches_ground()
                    .then_some(&self.states.loop_ground),
            );
        let receipt = self
            .root
            .consume_dispenser(
                &permit,
                self.character,
                self.holder,
                fence,
                request,
                native,
                &weights,
                &ground_context,
            )
            .await;
        if receipt.as_ref().is_ok_and(Option::is_none) && owns_receipt {
            self.mark_use_receipt(command, None);
        }
        self.finish_dispenser(
            command.game_session_id,
            self.transform_use_result(command, receipt)?,
        )
        .await
    }
}

pub fn dispenser_actor_current(
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    runtime.owner_fence().is_ok()
        && !states.is_dead(actor)
        && states.spell_idle(runtime, actor, command.game_session_id)
        && runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
}

pub fn matching_flask(dispenser: &TypedDefinitionRef, flask: &TypedDefinitionRef) -> bool {
    let id = |key: &str| key.strip_prefix("oteryn:item.tibia.i")?.parse::<u32>().ok();
    id(&dispenser.production_key)
        .zip(id(&flask.production_key))
        .and_then(|(keg, flask)| {
            oteryn_gameplay_items::remaining_consumables::keg_fill(keg, flask, 1, 1)
        })
        .is_some()
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn finish_dispenser(
        &self,
        session: GameSessionId,
        receipt: Option<ConsumeTransformResult>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(receipt) = receipt else {
            return Ok(None);
        };
        if receipt.disposition == UseDisposition::Committed {
            #[cfg(any(test, feature = "test-support"))]
            if receipt.fresh && DISPENSER_LOST_ACK.try_with(|()| ()).is_ok() {
                return Err(());
            }
            let dispenser = &receipt.effects["dispenser"];
            let remaining = dispenser["after"].as_u64();
            #[cfg(any(test, feature = "test-support"))]
            if receipt.fresh
                && DISPENSER_ACK_BARRIER
                    .try_with(|ready| ready.notify_one())
                    .is_ok()
            {
                std::future::pending::<()>().await;
            }
            if remaining == Some(0) && dispenser["source_kind"].as_i64() == Some(3) {
                #[cfg(any(test, feature = "test-support"))]
                if let Ok(barrier) = DISPENSER_COLLISION_BARRIER.try_with(std::sync::Arc::clone) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                self.states.loop_ground.invalidate();
                match self.host.reconcile_cask_collision().await {
                    // The invalidated collision pin is rebuilt by the next movement preflight.
                    CheckoutOutcome::Acquired(()) | CheckoutOutcome::Busy(_) => {}
                    CheckoutOutcome::Failed(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                            &format!("event=dispenser_cask_collision_failed error={error:?}"),
                        );
                    }
                }
            }
            if receipt.fresh
                && let Some(charges) = remaining
            {
                self.states.loop_ground.invalidate();
                self.states
                    .chat
                    .push_quest_feedback(session, &format!("Remaining {charges} charges."));
            }
        }
        Ok(Some(UseOutcome {
            disposition: receipt.disposition,
            ..UseOutcome::rejected()
        }))
    }
}
