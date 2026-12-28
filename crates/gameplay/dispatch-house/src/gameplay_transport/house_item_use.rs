//! Ordinary USE of HouseInterior items through the existing named-House actor and map view.
use super::house_query::host::ItemKey;
use super::house_query::host::{
    AdmittedSession, HouseHost, HouseOwner, PendingCommand, ReceiptReadFailure, UseCommand,
    UseOutcome, WriteState,
};
use crate::durability::consume_transform::{
    ConsumeTransformRequest, ConsumeTransformResult, HouseActionContext,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, MovementLocalPosition};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::SessionItemView;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    HouseMapEntry, MapUpdate, MapViewError, MapViewSource, SessionMapView,
};
use oteryn_gameplay_items::novelty_items::{self, GHOSTSILVER_LANTERN_UNLIT, NoveltyEffects};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::house_item_use::PendingHouseClue;

#[path = "house_item_use/presentation.rs"]
pub mod presentation;

#[cfg(any(test, feature = "test-support"))]
pub enum LanternWriterFault {
    LostAcknowledgement,
    PauseAfterCommit(std::sync::Arc<tokio::sync::Notify>),
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static LANTERN_WRITER_FAULT: LanternWriterFault;
}

/// An item without a known sight fact shows like the same item in the bundle world. A missing
/// fact never hides the House map.
pub fn house_item_blocks_projectile(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
) -> bool {
    crate::map::boot::native_item_definition(Some(native), key)
        .is_none_or(|item| item.blocks_projectile)
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn use_house_event_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, WriteState> {
        let read_failed = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
        let refuse = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let Some(fence) = command.item_fence else {
            return Ok(refuse(UseDisposition::Rejected));
        };
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| WriteState::not_issued())?,
        );
        let command_type = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
        let encoded = match self.host.original_wire(reference, command_type) {
            Some(wire) => wire,
            None => oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                .map_err(|_| read_failed)?,
        };
        let original = PendingCommand::from_wire(
            command.game_session_id,
            oteryn_protocol_oteryn::ClientCommandView {
                command_id: command.command_id,
                command_type,
                payload: &encoded,
            },
        )
        .ok_or_else(WriteState::not_issued)?;
        let issued_unknown = WriteState::IssuedUnknown(original);
        let mut request = ConsumeTransformRequest {
            command: reference,
            source: match source {
                Some(ItemKey::Instance(id)) => id,
                _ => [0; 16],
            },
            target: None,
            intent: encoded,
        };
        match self
            .host
            .probe_owner_receipt(reference, command_type, &request.intent, fence)
            .await
        {
            Ok(Some(crate::durability::command_replay::CommandReceipt::HouseItem(receipt))) => {
                // This live owner must still hold the named-House actor. The
                // receipt itself also serves historical recovery after exit.
                let current = {
                    let runtime = self.runtime.lock().await;
                    HouseActionContext::from_native_owner(
                        &runtime,
                        actor,
                        command.game_session_id,
                        fence,
                    )
                    .is_ok()
                };
                if !current {
                    return Ok(refuse(UseDisposition::StaleState));
                }
                let _ = self.finish_house_clue(actor, &request, &receipt).await;
                return Ok(refuse(receipt.disposition));
            }
            Ok(Some(crate::durability::command_replay::CommandReceipt::Stale)) => {
                return Ok(refuse(UseDisposition::StaleState));
            }
            Ok(_) => {}
            Err(_) => return Err(read_failed),
        }
        if !matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        ) || intent.use_with.is_some()
            || matches!(
                intent.use_with_map_item.as_ref(),
                Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(_))
            )
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        if matches!(intent.target, UseTarget::Item(_))
            && intent.use_with_map_item.is_none()
            && let Some(source) = source
            && let Some(outcome) = self
                .host
                .use_rotten_essence_item(actor, command, source)
                .await
        {
            let state = super::house_query::host::current_write();
            if matches!(
                state,
                WriteState::IssuedUnknown(_) | WriteState::ReceiptReadFailed(_)
            ) {
                return Err(state);
            }
            return Ok(Some(outcome));
        }
        let definition = if let UseTarget::ItemByDefinition(reference) = intent.target {
            let runtime = self.runtime.lock().await;
            let Some((key, revision)) =
                super::house_query::host::pinned_index(&runtime, self.active_generation)
                    .and_then(|index| index.definition_at(reference))
            else {
                return Ok(None);
            };
            let applicable = if intent.use_with_map_item.is_some() {
                HouseActionContext::is_bed_kit(key).map_err(|_| read_failed)?
            } else {
                novelty_items::is_ghostsilver_lantern(key)
                    || super::house_query::host::is_watch(key)
            };
            if !applicable {
                return Ok(None);
            }
            Some(crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            })
        } else {
            None
        };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(refuse(UseDisposition::NotPossible));
        };
        let Ok(_lane) = self.host.spell_lane_permit().await else {
            return Ok(refuse(UseDisposition::Exhausted));
        };
        let mut context = {
            let runtime = self.runtime.lock().await;
            if super::house_query::host::pinned_index(&runtime, self.active_generation).is_none() {
                return Ok(refuse(UseDisposition::StaleState));
            }
            match HouseActionContext::from_native_owner(
                &runtime,
                actor,
                command.game_session_id,
                fence,
            ) {
                Ok(context) => context,
                Err(_) => return Ok(refuse(UseDisposition::StaleState)),
            }
        };
        let bed_target = match intent.use_with_map_item.as_ref() {
            Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(target)) => {
                Some(target)
            }
            _ => None,
        };
        if source.is_none() && definition.is_none() && bed_target.is_none() {
            return Ok(refuse(UseDisposition::StaleState));
        }
        let inventory = self
            .root
            .read_house_carried_inventory(
                self.character,
                self.holder,
                fence,
                *self.channel_id.as_bytes(),
            )
            .await
            .map_err(|_| read_failed)?;
        if let Some(definition) = definition {
            let states = self.host.spell_states().lock().await;
            let reserved = states
                .item_uses
                .reserved_sources(actor, command.game_session_id);
            request.source = match inventory.first_novelty_source(&definition, reserved) {
                Ok(id) => id,
                Err(oteryn_gameplay_items::hotkey_search::HotkeyRefusal::BoundExceeded) => {
                    return Ok(refuse(UseDisposition::Rejected));
                }
                Err(_) => return Ok(refuse(UseDisposition::NothingToUse)),
            };
        }
        let carried = inventory
            .equipment
            .iter()
            .chain(
                inventory
                    .backpack
                    .iter()
                    .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
            )
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .find(|item| item.item_instance_id == request.source);
        let placed_clock = if bed_target.is_none()
            && carried.is_none()
            && matches!(source, Some(ItemKey::Instance(_)))
        {
            self.root
                .read_house_action_items(self.holder, context.clone())
                .await
                .map_err(|_| read_failed)?
                .ok_or(read_failed)?
                .items
                .into_iter()
                .find(|item| {
                    item.item_instance_id == request.source
                        && super::house_query::host::is_watch(&item.definition.production_key)
                })
                .map(|item| {
                    HouseActionContext::decode_spatial_position(&item.spatial_position)
                        .ok_or(read_failed)
                })
                .transpose()?
        } else {
            None
        };
        if bed_target.is_none()
            && (placed_clock.is_some()
                || carried.is_some_and(|item| {
                    super::house_query::host::is_watch(&item.definition.production_key)
                }))
        {
            let runtime = self.runtime.lock().await;
            let Ok(current) = HouseActionContext::from_native_owner(
                &runtime,
                actor,
                command.game_session_id,
                fence,
            ) else {
                return Ok(refuse(UseDisposition::StaleState));
            };
            if current.house() != context.house() {
                return Ok(refuse(UseDisposition::StaleState));
            }
            if let Some([x, y, z]) = placed_clock {
                let [ax, ay, az] = current.position();
                if az != z || ax.abs_diff(x) > 1 || ay.abs_diff(y) > 1 {
                    return Ok(refuse(UseDisposition::TooFar));
                }
            }
            self.host
                .publish_watch_time(command)
                .map_err(|()| read_failed)?;
            return Ok(refuse(UseDisposition::Committed));
        }
        if let Some(target) = bed_target {
            if !self
                .root
                .house_source_is_bed_kit(self.holder, &context, request.source)
                .await
                .map_err(|_| read_failed)?
            {
                return Ok(None);
            }
            let Some(target) = self.prepare_house_bed_changes(&context, target).await else {
                return Ok(refuse(UseDisposition::NotPossible));
            };
            context = context.with_bed_target(target);
        }
        // Crystal carpets.lua:185-201 uses the actual tile stack. Capture only
        // native base entries; Channel-created items cannot become House facts.
        if let Some(map) = self.host.bundle_map() {
            let changes = self
                .house_base_decoration_facts(&context, map.overlay.base().digest())
                .await
                .ok_or(read_failed)?;
            let base = map.facts.base_only();
            let facts = super::house_query::host::DecoratedFacts {
                base: &base,
                changes: &changes,
            };
            let index = native.item_index().ok_or(read_failed)?;
            let at = context.position();
            let mut base_items = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(x) = at[0].checked_add(dx).and_then(|x| u16::try_from(x).ok()) else {
                        continue;
                    };
                    let Some(y) = at[1].checked_add(dy).and_then(|y| u16::try_from(y).ok()) else {
                        continue;
                    };
                    let Some(floor) = i8::try_from(at[2]).ok().and_then(i8::checked_neg) else {
                        continue;
                    };
                    let position = crate::map::overlay::TilePos { x, y, floor };
                    let mut entries = Vec::new();
                    crate::map::view::compose_into(
                        map.overlay.base(),
                        None,
                        &facts,
                        position,
                        &mut entries,
                    )
                    .map_err(|_| read_failed)?;
                    for (ordinal, entry) in entries.iter().enumerate() {
                        if entry.facts.terrain_kind.is_some() {
                            continue;
                        }
                        let oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) =
                            entry.facts.definition
                        else {
                            continue;
                        };
                        let definition =
                            super::house_query::host::typed_definition(index, reference)
                                .ok_or(read_failed)?;
                        base_items.push(
                            crate::durability::consume_transform::HouseDecorationBaseItem {
                                position: [i32::from(x), i32::from(y), at[2]],
                                ordinal: ordinal as u64,
                                definition,
                            },
                        );
                    }
                }
            }
            context = context.with_decoration_base_items(base_items);
        }
        let publication_house = context.house().clone();
        // A map handle may name a lantern outside the carried inventory. Retain
        // the actor's original observation until the receipt classifies the USE.
        if bed_target.is_none() {
            let [x, y, floor] = context.position();
            let position = MovementLocalPosition {
                x,
                y,
                floor: i16::try_from(floor).map_err(|_| read_failed)?,
            };
            let mut states = self.host.spell_states().lock().await;
            if !states.pending_house_clues.iter().any(|memo| {
                memo.actor == actor
                    && memo.command == request.command
                    && memo.intent == request.intent
            }) {
                states.pending_house_clues.push(PendingHouseClue {
                    actor,
                    command: request.command,
                    fence,
                    intent: request.intent.clone(),
                    position,
                    recovered: None,
                    clue: super::house_query::host::lantern_feedback(
                        position,
                        super::house_query::host::carries_lantern_key(&inventory),
                    ),
                });
            }
        }
        self.host
            .mark_use_receipt(command, Some(super::house_query::host::UseReceipt::House));
        let writer_result = self
            .root
            .consume_transform_in_house(self.holder, context, request.clone(), native)
            .await;
        #[cfg(any(test, feature = "test-support"))]
        let mut writer_result = writer_result;
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(result) = &writer_result
            && result.effects["source_item_id"] == GHOSTSILVER_LANTERN_UNLIT
        {
            let fault = LANTERN_WRITER_FAULT
                .try_with(|fault| match fault {
                    LanternWriterFault::LostAcknowledgement => Some(None),
                    LanternWriterFault::PauseAfterCommit(signal) => Some(Some(signal.clone())),
                })
                .ok()
                .flatten();
            match fault {
                Some(None) if result.fresh => {
                    // `fresh` is emitted only by the writer that durably committed this receipt.
                    // Lose its acknowledgement before production classifies the raw result.
                    writer_result = Err(crate::durability::DurabilityError::CommitOutcomeUnknown);
                }
                Some(Some(signal)) if result.fresh => {
                    signal.notify_one();
                    std::future::pending::<()>().await;
                }
                _ => {}
            }
        }
        let result = match writer_result {
            Ok(result) => result,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown) => {
                return Err(issued_unknown);
            }
            Err(
                crate::durability::DurabilityError::CommitTransactionTimeout
                | crate::durability::DurabilityError::CommitRejected,
            ) => {
                self.host
                    .complete_consumable(command, UseDisposition::Rejected);
                return Ok(refuse(UseDisposition::Rejected));
            }
            Err(_) => return Err(read_failed),
        };
        if result.fresh
            && result
                .effects
                .get("kind")
                .and_then(serde_json::Value::as_str)
                == Some("house_decoration")
        {
            presentation::publish(
                &self.runtime,
                self.host.spell_states(),
                self.host.chat(),
                presentation::Publication {
                    actor,
                    fence,
                    house: &publication_house,
                    effects: &result.effects,
                },
            )
            .await;
        }
        if bed_target.is_none() {
            self.finish_house_clue(actor, &request, &result)
                .await
                .map_err(|()| issued_unknown)?;
        }
        // A current House source that disappeared or changed custody has a
        // definite refusal. Do not fall through to Channel-only item handlers.
        if result.recipe.is_none() && result.disposition == UseDisposition::NothingToUse {
            self.host.mark_use_receipt(command, None);
            return Ok(None);
        }
        Ok(refuse(result.disposition))
    }

    #[allow(clippy::result_unit_err)]
    pub async fn finish_house_clue(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        result: &ConsumeTransformResult,
    ) -> Result<(), ()> {
        let (runtime, mut states) = super::house_query::host::lock_runtime_and_spell_states(
            &self.runtime,
            self.host.spell_states(),
        )
        .await;
        let Some(index) = states.pending_house_clues.iter().position(|memo| {
            memo.actor == actor && memo.command == request.command && memo.intent == request.intent
        }) else {
            return Ok(());
        };
        if result.disposition == UseDisposition::Committed
            && let Ok(effects) = serde_json::from_value::<NoveltyEffects>(result.effects.clone())
            && novelty_items::is_decoration_kit(&format!(
                "oteryn:item.tibia.i{}",
                effects.source_item_id
            ))
        {
            let ground = effects.ground.as_ref();
            let position = ground.map_or(states.pending_house_clues[index].position, |ground| {
                MovementLocalPosition {
                    x: ground.x,
                    y: ground.y,
                    floor: ground.floor,
                }
            });
            states.publish_novelty_visuals(&runtime, actor, position, &effects);
        }
        let memo = &states.pending_house_clues[index];
        if result.disposition == UseDisposition::Committed
            && result.effects["source_item_id"] == GHOSTSILVER_LANTERN_UNLIT
        {
            let session = request.command.game_session_id();
            let effects: NoveltyEffects =
                serde_json::from_value(result.effects.clone()).map_err(|_| ())?;
            if runtime
                .house_player_control_facts(actor, session)
                .map_err(|_| ())?
                .control_loss
                .is_some()
            {
                states.pending_house_clues[index].recovered = Some(effects);
                return Ok(());
            }
            HouseActionContext::from_native_owner(&runtime, actor, session, memo.fence)
                .map_err(|_| ())?;
            let (position, clue) = (memo.position, memo.clue);
            states.publish_novelty_visuals(&runtime, actor, position, &effects);
            self.host.chat().push_quest_feedback(session, clue);
        }
        states.pending_house_clues.swap_remove(index);
        Ok(())
    }

    pub async fn publish_resumed_house_clues(&self, admitted: &AdmittedSession) {
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return;
        };
        let (runtime, mut states) = super::house_query::host::lock_runtime_and_spell_states(
            &self.runtime,
            self.host.spell_states(),
        )
        .await;
        if HouseActionContext::from_native_owner(&runtime, actor, admitted.game_session_id, fence)
            .is_err()
        {
            return;
        }
        while let Some(index) = states.pending_house_clues.iter().position(|memo| {
            memo.actor == actor
                && memo.command.game_session_id() == admitted.game_session_id
                && memo.fence.runtime_scope == fence.runtime_scope
                && memo.fence.character_id == fence.character_id
                && memo.fence.character_lease_generation == fence.character_lease_generation
                && memo.fence.scope_ownership_generation == fence.scope_ownership_generation
                && memo.recovered.is_some()
        }) {
            let memo = states.pending_house_clues.swap_remove(index);
            if let Some(effects) = memo.recovered {
                states.publish_novelty_visuals(&runtime, actor, memo.position, &effects);
                self.host
                    .chat()
                    .push_quest_feedback(admitted.game_session_id, memo.clue);
            }
        }
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// The existing domain-17 planner reads actual HouseInterior custody; Channel
    /// Ground overlays and their mutation eligibility are not imported into it.
    /// As for the Channel map, a busy holder is waited for outside the lane: the first
    /// snapshot fails closed, a live poll keeps its cursors and reports "unchanged".
    pub async fn observe_house_item_map(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
        let initial = view.awaiting_snapshot();
        let retry = if initial {
            AdmissionRetryBudget::for_initial_read(self.root)
        } else {
            AdmissionRetryBudget::for_command(self.root)
        };
        loop {
            let attempt =
                oteryn_gameplay_dispatch_core::gameplay_transport::without_holder_wait(async {
                    Ok(self
                        .observe_house_item_map_in_lane(admitted, view, items)
                        .await)
                })
                .await;
            match attempt {
                Ok(update) => return update,
                Err(_) => {
                    if !retry
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return if initial { None } else { Some(Ok(None)) };
                    }
                }
            }
        }
    }

    pub async fn observe_house_item_map_in_lane(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        let actor = admitted.runtime_actor?;
        let fence = admitted.item_fence?;
        // A busy holder flags the attempt, which `observe_house_item_map` repeats.
        let _lane = oteryn_gameplay_dispatch_core::gameplay_transport::flag_lane_checkout(
            self.host.try_spell_lane_permit().await.checkout_outcome(),
        )?;
        let (context, content_generation, index) = {
            let runtime = self.runtime.lock().await;
            (
                HouseActionContext::from_native_owner(
                    &runtime,
                    actor,
                    admitted.game_session_id,
                    fence,
                )
                .ok()?,
                runtime.content_pin().client_artifact_digest(),
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)?,
            )
        };
        if !self
            .root
            .settle_house_timed_decorations(self.holder, fence, context.house().clone())
            .await
            .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)
            .ok()?
        {
            return None;
        }
        let at = context.position();
        let map = self.bundle_map()?;
        let snapshot = self
            .root
            .read_house_action_items(self.holder, context.clone())
            .await
            .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)
            .ok()??;
        // The custody read can wait while a remote assignment changes generations.
        // Re-prove the named-House owner before exposing its historical items.
        if !self
            .root
            .house_action_current(self.holder, &context)
            .await
            .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)
            .ok()?
        {
            return None;
        }
        {
            let runtime = self.runtime.lock().await;
            let current = HouseActionContext::from_native_owner(
                &runtime,
                actor,
                admitted.game_session_id,
                fence,
            )
            .ok()?;
            if current.position() != at
                || oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return None;
            }
        }
        let native = self.active_generation?.native_gameplay()?;
        let mut entries = Vec::with_capacity(snapshot.items.len());
        for item in snapshot.items {
            let [x, y, floor] =
                HouseActionContext::decode_spatial_position(&item.spatial_position)?;
            let position = crate::map::overlay::TilePos {
                x: u16::try_from(x).ok()?,
                y: u16::try_from(y).ok()?,
                floor: i8::try_from(floor).ok()?.checked_neg()?,
            };
            let reference =
                oteryn_gameplay_items::item_ref_admission::definition_ref(index, &item.definition)?;
            entries.push(HouseMapEntry {
                position,
                item: item.item_instance_id,
                ordinal: item.stack_ordinal,
                facts: crate::map::view::EntryFacts {
                    definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference),
                    terrain_kind: None,
                    appearance_id: crate::map::view::appearance_id(
                        &item.definition.production_key,
                        None,
                    ),
                    blocks_projectile: house_item_blocks_projectile(
                        native,
                        &item.definition.production_key,
                    ),
                    pickupable: false,
                    bound: false,
                    count: item.quantity,
                    sub_type: item.key_number,
                },
            });
        }
        let Some(base_changes) = self
            .house_base_decoration_facts_checked(&context, map.overlay.base().digest())
            .await
            .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)
            .ok()?
        else {
            // Access changed while the player was inside. Publish no House map update.
            return Some(Ok(None));
        };
        let base_facts = map.facts.base_only();
        let facts = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::DecoratedFacts {
            base: &base_facts,
            changes: &base_changes,
        };
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation,
            reset_epoch: self.reset_epoch,
        };
        let actor = oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: at[0],
            y: at[1],
            floor: i16::try_from(at[2]).ok()?.checked_neg()?,
        };
        Some(view.update_house(items, &source, actor, &entries))
    }
}
