//! P01 skinning uses a current carried tool and the exact selected durable corpse handle.

use crate::durability::CheckoutOutcome;
use crate::durability::item_craft::{ItemCraftRequest, SkinningOutcome, SkinningRequest};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_craft::terrain::{JamRouteError, checkout_failure as busy};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::dialogue::encounters::TEXT as LINES;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, detect_parked_command, within_operation,
};
use oteryn_gameplay_items::fishing;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FAIL_SKINNING_PROJECTION: (usize, std::sync::Arc<std::sync::atomic::AtomicUsize>);
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_skinning(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.retry_jam_route(async || {
            self.use_skinning_once(actor, command, intent, source, target)
                .await
        })
        .await
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one ordinary use action keeps replay, exact corpse resolution and runtime fencing together"
    )]
    pub async fn use_skinning_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, JamRouteError> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        let source_id = |key: &str| {
            key.strip_prefix("oteryn:item.tibia.i")
                .and_then(|id| id.parse::<u16>().ok())
        };
        let hotkey = if let UseTarget::ItemByDefinition(wanted) = intent.target {
            let Some((key, revision)) = native
                .item_index()
                .and_then(|index| index.definition_at(wanted))
            else {
                return Ok(None);
            };
            if !source_id(key).is_some_and(oteryn_gameplay_items::fishing::rabbit_skinning_knife) {
                return Ok(None);
            }
            Some((key, revision))
        } else {
            None
        };
        let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(holder) => {
                return Err(JamRouteError::Busy(holder));
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Ok(Some(UseOutcome::rejected()));
            }
        };
        let outcome = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let mut request = SkinningRequest {
            craft: ItemCraftRequest {
                command: CommandRef::new(
                    command.game_session_id,
                    CommandId::new(command.command_id).map_err(|_| JamRouteError::Failed)?,
                ),
                source: [0; 16],
                tool: None,
                ingredient: None,
                station: None,
                gathering: None,
                enchanting: None,
                intent: oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                    .map_err(|_| JamRouteError::Failed)?,
            },
            corpse: [0; 16],
            actor_position: [0; 3],
            actor_map_revision_digest: [0; 32],
        };
        let weights = NativeItemWeights(native).for_admission(&self.0);
        let history = self
            .root
            .skin_corpse(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &weights,
                self.imported_charms,
                true,
            )
            .await;
        match history {
            Ok(Some(result)) => {
                return Ok(Some(self.finish_skinning(permit, fence, result).await));
            }
            Ok(None) => {}
            Err(error) => match busy(&error) {
                JamRouteError::Busy(holder) => return Err(JamRouteError::Busy(holder)),
                JamRouteError::Failed => return Ok(Some(UseOutcome::rejected())),
            },
        }
        if hotkey.is_none() && !matches!(source, Some(ItemKey::Instance(_))) {
            return Ok(None);
        }
        let inventory = match self
            .root
            .checkout_item_use_inventory(self.character, self.holder, fence)
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(inventory) => inventory,
            // The skinning receipt is absent. Let the remaining owners check their receipts.
            crate::durability::CheckoutOutcome::Failed(ItemUseError::AuthorityRejected) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=skinning_unresolved stage=inventory",
                );
                return Ok(None);
            }
            crate::durability::CheckoutOutcome::Busy(holder) => {
                return Err(JamRouteError::Busy(holder));
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                return Ok(Some(UseOutcome::rejected()));
            }
        };
        let entry = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| {
                if let Some((key, revision)) = hotkey {
                    entry.item.definition.family == "Item"
                        && entry.item.definition.production_key == key
                        && entry.item.definition.revision_ref == revision
                        && self
                            .states
                            .player_trades
                            .physical(command.game_session_id, Some(entry.item.item_instance_id))
                } else {
                    source == Some(ItemKey::Instance(entry.item.item_instance_id))
                }
            });
        let Some(entry) = entry else {
            if hotkey.is_none() {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=skinning_unresolved stage=tool",
                );
            }
            return Ok(None);
        };
        let tool = entry.item.item_instance_id;
        let Some(tool_id) = source_id(&entry.item.definition.production_key) else {
            return Ok(None);
        };
        let rabbit_knife = oteryn_gameplay_items::fishing::rabbit_skinning_knife(tool_id);
        if !rabbit_knife && !matches!(tool_id, 3483 | 5942 | 9306) {
            return Ok(None);
        }
        let corpse = match target {
            Some(ItemKey::Instance(item)) => item,
            Some(ItemKey::Entity(identity)) => {
                let runtime = self.runtime.lock().await;
                let Some(corpse) = runtime.bound_corpse(identity) else {
                    return Ok(outcome(UseDisposition::StaleState));
                };
                corpse.item.item_instance_id
            }
            _ => return Ok(None),
        };
        // The rows of a corpse that lies in memory alone are saved first. The lane may be held, so
        // the command parks and lets go.
        if self
            .states
            .corpse_write(Corpses::These(&[corpse]))
            .is_none()
        {
            return Err(JamRouteError::Busy(
                crate::durability::HolderBusy::deadline(),
            ));
        }
        // Other obsidian-knife uses (ice/marble) retain their existing owners.
        // This identifies the rule shape only; the durable provenance supplies the race.
        let ground = match self
            .root
            .read_skinning_ground_source(self.character, fence, corpse)
            .await
        {
            Ok(Some(ground)) => ground,
            Ok(None) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=skinning_unresolved stage=ground",
                );
                return Ok(None);
            }
            Err(error) => match busy(&error) {
                JamRouteError::Busy(holder) => return Err(JamRouteError::Busy(holder)),
                JamRouteError::Failed => return Ok(Some(UseOutcome::rejected())),
            },
        };
        let corpse_id = source_id(&ground.definition().production_key);
        if hotkey.is_some() && !matches!(corpse_id, Some(6017 | 4301)) {
            return Ok(None);
        }
        let fresh_rabbit = rabbit_knife && corpse_id == Some(6017);
        let fishing = corpse_id.is_some_and(|target| fishing::is_fishing_corpse(tool_id, target));
        if !fresh_rabbit
            && !fishing
            && !corpse_id
                .and_then(|target| {
                    oteryn_gameplay_items::fishing::corpse_skinning_rule(tool_id, target)
                })
                .is_some_and(|(target, _)| {
                    matches!(
                        target,
                        oteryn_gameplay_items::fishing::GatheringTarget::Corpse { spent_item: 1.. }
                    )
                })
        {
            return Ok(None);
        }

        {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                return Ok(outcome(UseDisposition::Rejected));
            };
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || pinned_index(&runtime, self.active_generation).is_none()
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(tool))
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(corpse))
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return Ok(outcome(UseDisposition::Rejected));
            };
            let position = position.position();
            request.actor_position = [position.x, position.y, i32::from(position.floor)];
            request.actor_map_revision_digest = runtime.content_pin().map_revision_digest();
        }
        let Ok(cell) = ground.corpse_action_cell(&request.actor_map_revision_digest) else {
            return Ok(outcome(UseDisposition::StaleState));
        };
        let reached = request.actor_position[0].abs_diff(cell.x) <= 1
            && request.actor_position[1].abs_diff(cell.y) <= 1
            && request.actor_position[2] == cell.z;
        if fresh_rabbit {
            if reached {
                self.states.chat.push_quest_feedback(
                    command.game_session_id,
                    "You have to wait a bit before you can skin this animal.",
                );
            }
            return Ok(outcome(UseDisposition::NothingToUse));
        }
        if reached
            && oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::agent_tool_jams(
                command,
                &entry.item.definition.production_key,
                tool,
            )
        {
            return self
                .commit_agent_jam(&permit, command, tool, request.craft.intent)
                .await
                .map(Some)
                .map_err(|busy| busy.map_or(JamRouteError::Failed, JamRouteError::Busy));
        }
        // The lane is held: while loot from this corpse is unsaved the command parks and lets go.
        let skinned = [corpse];
        let Some(_corpse_write) = self.states.corpse_write(Corpses::These(&skinned)) else {
            return Err(JamRouteError::Busy(
                crate::durability::HolderBusy::deadline(),
            ));
        };
        request.craft.source = tool;
        request.corpse = corpse;
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Skinning(
                request.craft.intent.clone(),
            )),
        );
        let result = self
            .root
            .skin_corpse(
                &permit,
                self.character,
                self.holder,
                fence,
                request,
                native,
                &weights,
                self.imported_charms,
                false,
            )
            .await
            .map_err(|error| busy(&error))?
            .ok_or(JamRouteError::Failed)?;
        if result.disposition == UseDisposition::NothingToUse {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=skinning_unresolved stage=commit",
            );
        }
        Ok(Some(self.finish_skinning(permit, fence, result).await))
    }

    pub async fn finish_skinning(
        &self,
        permit: SpellLanePermit,
        fence: CurrentCharacterItemFence,
        result: SkinningOutcome,
    ) -> UseOutcome {
        if result.disposition == UseDisposition::Committed {
            self.states.loop_ground.invalidate();
            let budget = AdmissionRetryBudget::for_command(self.root);
            let refreshed = detect_parked_command(within_operation(
                budget.deadline,
                self.refresh_skinning_projection(permit, fence, result.corpse, &budget),
            ))
            .await;
            let error = match refreshed {
                Ok(Ok(Ok(()))) => None,
                Ok(Ok(Err(error))) => Some(error),
                Ok(Err(_)) | Err(_) => Some("holder_busy".to_owned()),
            };
            if let Some(error) = error {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=skinning_projection_failed error={error}"
                ));
            }
        } else {
            drop(permit);
        }
        if let Some(feet) = result.rabbit_feet {
            let message = match feet {
                0 => LINES.skinning_failed,
                1 => LINES.skinning_one,
                _ => LINES.skinning_two,
            };
            self.states
                .chat
                .push_quest_feedback(fence.game_session_id, message);
        }
        UseOutcome {
            disposition: result.disposition,
            ..UseOutcome::rejected()
        }
    }

    /// Read the exact committed corpse even when older Ground exceeds the admission cap.
    /// Keep a successful read and publication in the same lane; queue outside it on busy.
    pub async fn refresh_skinning_projection(
        &self,
        permit: SpellLanePermit,
        fence: CurrentCharacterItemFence,
        item: Option<[u8; 16]>,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), String> {
        let mut first_permit = Some(permit);
        let (schedule, _permit) = loop {
            let permit = match first_permit.take() {
                Some(permit) => permit,
                None => match self.host.try_spell_lane_permit().await.checkout_outcome() {
                    CheckoutOutcome::Acquired(permit) => permit,
                    CheckoutOutcome::Failed(error) => return Err(error.to_string()),
                    CheckoutOutcome::Busy(_) => {
                        if budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await
                        {
                            continue;
                        }
                        return Err("holder_busy".to_owned());
                    }
                },
            };
            #[cfg(any(test, feature = "test-support"))]
            let injected = FAIL_SKINNING_PROJECTION
                .try_with(|(failures, attempts)| {
                    attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < *failures
                })
                .unwrap_or(false);
            #[cfg(any(test, feature = "test-support"))]
            let checkout = if injected {
                CheckoutOutcome::Busy(crate::durability::HolderBusy::for_test())
            } else {
                self.root
                    .checkout_corpse_schedule_page(self.character, fence.runtime_scope, item)
                    .await
                    .checkout_outcome()
            };
            #[cfg(not(any(test, feature = "test-support")))]
            let checkout = self
                .root
                .checkout_corpse_schedule_page(self.character, fence.runtime_scope, item)
                .await
                .checkout_outcome();
            match checkout {
                CheckoutOutcome::Acquired(schedule) => break (schedule, permit),
                CheckoutOutcome::Failed(error) => return Err(error.to_string()),
                CheckoutOutcome::Busy(_) => drop(permit),
            }
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                return Err("holder_busy".to_owned());
            }
        };
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().runtime_scope() != fence.runtime_scope
            || !runtime
                .owner_fence()
                .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
        {
            return Ok(());
        }
        for corpse in &schedule.corpses {
            let _ = runtime.refresh_corpse_item(
                corpse.corpse_item_instance_id,
                &corpse.definition.family,
                &corpse.definition.production_key,
                &corpse.definition.revision_ref,
            );
        }
        Ok(())
    }
}
