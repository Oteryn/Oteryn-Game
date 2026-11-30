//! Use item command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, CAPABILITY_ITEM_USE_V1, ContainerObservation, ContainerViewOutcome,
    ContainerViewState, ExactActorRef, FreshAdmissionAuthority, ItemKey, OpenDecision, PendingOpen,
    CommandFailure, SessionItemView, SessionVisibility, UseCommand, UseIntent, UseOutcome, UseOwnerError, UseTarget,
    decode_use_intent_target,
};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::imbuement::CAPABILITY_IMBUE_V1;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
    visibility: &Option<SessionVisibility>,
) -> Result<Dispatch, CommandFailure> {
    let decoded = decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(),
        command.payload,
    );
    let ledger = authority.session_commands();
    let reference = crate::foundation::CommandId::new(command.command_id)
        .ok()
        .map(|id| crate::foundation::CommandRef::new(admitted.game_session_id, id));
    let fresh = if decoded.is_ok() && let (Some(ledger), Some(reference)) = (ledger, reference) {
        ledger.remember_use_wire(reference, command.payload)
            .ok_or_else(|| CommandFailure::new("use_ingress", "CommandBindingMismatch"))?
    } else {
        false
    };
    // Removed gem actions are definite refusals. They need no unrelated receipt or write lane.
    if admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_USE_V1)
        && let Ok(intent) = &decoded
        && let UseTarget::Item(handle) = intent.target
        && let Some(view) = item_view.as_ref()
        && let Some(source) = view.resolve(handle)
        && let Some(definition) = view.backpack_definition(&source)
        && authority
            .legacy_gem_use_is_unusable(
                actor,
                definition,
                intent,
                match intent.use_with_map_item {
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) => {
                        view.resolve(handle)
                    }
                    _ => None,
                },
            )
            .await
    {
        let available = authority
            .player_trade_item_available(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                Some(source),
            )
            .await
            .unwrap_or(false);
        return Ok(Dispatch::Use(UseOutcome {
            disposition: if available {
                oteryn_protocol_oteryn::world_object::UseDisposition::NothingToUse
            } else {
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
            },
            ..UseOutcome::rejected()
        }));
    }
    // A plain USE on a published corpse is a view operation. Unrelated item
    // writers can leave an unresolved receipt and end a command without a reply.
    if let Ok(UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(view) = item_view.as_mut()
        && let Some(key) = view.resolve(*handle)
        && (view.is_map_corpse(key) || matches!(key, ItemKey::Entity(_)))
    {
        let observation = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.observe_corpse_use(actor, key),
        )
        .await
        .map_err(|_| "observation_deadline")
        .and_then(|result| result);
        let opened = observation.and_then(|observation| match observation {
            Some(observation) => view.open(key, observation).map_err(|_| "container_view_unavailable"),
            None => Ok((OpenDecision::StaleState, None)),
        });
        let (decision, delta) = match opened {
            Ok(opened) => opened,
            Err(reason) => {
                transport::operator_event(&format!(
                    "event=corpse_use_refused command_id={} reason={reason}",
                    command.command_id,
                ));
                let payload = oteryn_protocol_oteryn::world_object::encode_use_result(
                    oteryn_protocol_oteryn::world_object::UseDisposition::TemporarilyUnavailable,
                )
                .map_err(|error| CommandFailure::coded("corpse_refusal_encode", error))?;
                return Ok(Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload));
            }
        };
        admitted.continuity.item_view = view.continuity();
        return Ok(Dispatch::UseItem(decision, delta));
    }
    // A harvest can have sent its durable write before an opaque error or timeout.
    if let Ok(UseIntent {
        target: UseTarget::WorldObject(target),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(outcome) = owner_outcome("event_world_object", fresh, tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_event_world_object(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                target.clone(),
            ),
        )
        .await)?
    {
        return Ok(Dispatch::Use(outcome));
    }
    if admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_USE_V1)
        // Cube receipts belong to Channel sessions. A named-House handoff has
        // its own session and must reach its owner after the shared trade check.
        && !admitted.item_fence.is_some_and(|fence| matches!(fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }))
        && let Ok(intent) = &decoded
        && intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
        && matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        )
    {
        // A committed Cube may have consumed the last source unit. Probe its
        // receipt even if the original handle no longer resolves.
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        let use_command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: command.command_id,
            item_fence: admitted.item_fence,
        };
        let receipt = ledger.zip(reference);
        if let Some((ledger, reference)) = receipt {
            ledger.set_use_receipt(reference, Some(transport::session_ingress::UseReceipt::Drome));
        }
        let timed = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_drome_cube(actor, use_command, intent.clone(), source),
        )
        .await;
        // Drop the cancelled owner future and its guards before reading its gate.
        let timed_out = timed.is_err();
        let outcome = match timed {
            Ok(outcome) => outcome,
            Err(_) => authority.drome_use_after_timeout(actor, use_command).await,
        };
        match outcome {
            Ok(Some(outcome)) => return Ok(Dispatch::Use(outcome)),
            Ok(None) => {
                if let Some((ledger, reference)) = receipt {
                    ledger.set_use_receipt(reference, None);
                }
            }
            Err(()) => {
                transport::operator_event("drome_cube_use failed: owner_unavailable_or_deadline");
                let kind = if timed_out { "TimedOut" } else { "OwnerOutcomeUnavailable" };
                return Err(CommandFailure::new("drome_cube", kind));
            }
        }
    }
    if let Ok(intent) = &decoded {
        let source = match intent.target {
            UseTarget::Item(handle) => {
                Some(item_view.as_ref().and_then(|view| view.resolve(handle)))
            }
            UseTarget::ItemByDefinition(_) => Some(None),
            _ => None,
        };
        if let Some(source) = source
            && !authority
                .player_trade_item_available(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: admitted.item_fence,
                    },
                    source,
                )
                .await
                .unwrap_or(false)
        {
            return Ok(Dispatch::Use(UseOutcome::rejected()));
        }
    }
    if let Ok(intent) = &decoded
        && intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
        && matches!(intent.target, UseTarget::Item(_) | UseTarget::WorldObject(_))
        && admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1,
        )
        && admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        )
    {
        let resolved = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        if let Some(outcome) = authority.server_modal_offer_bed(*admitted, intent.target.clone(), resolved).await {
            return Ok(Dispatch::Use(outcome));
        }
    }
    // Direct corpse USE reaches the encounter before any container view opens.
    // Other map items retain their existing item-use capability gate.
    // A ladder timeout can arrive after a movement-triggered quest write was sent.
    if let Ok(UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(key) = item_view.as_ref().and_then(|view| {
            match view.resolve(*handle)? {
                key @ ItemKey::Entity(_) => Some(key),
                _ => view.table().resolve_on_map(*handle),
            }
        })
        && (matches!(key, ItemKey::Entity(_) | ItemKey::Instance(_))
            || admitted.continuity.selected_capabilities.contains(CAPABILITY_ITEM_USE_V1))
        && let Some(outcome) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_map_item(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                key,
            ),
        )
        .await
        .map_err(|_| CommandFailure::new("map_item", "TimedOut"))?
    {
        return Ok(Dispatch::Use(outcome));
    }
    // The shared item-action owner also admits equipped hats and player-targeted toys.
    // Map and position uses must reach their own receipt probes before an unrelated
    // event-item inventory check can reject a historical command's stale fence.
    if let Ok(intent) = &decoded
        && (intent.use_with_map_item.is_none()
            || (admitted.item_fence.is_some_and(|fence| {
                matches!(
                    fence.runtime_scope,
                    crate::foundation::RuntimeScopeRefV1::Instance { .. }
                )
            }) && matches!(
                intent.use_with_map_item.as_ref(),
                Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(
                    _
                ))
            )))
        && intent.use_with_position.is_none()
        && admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_ITEM_USE_V1)
        && (matches!(intent.target, UseTarget::Item(_))
            || (matches!(intent.target, UseTarget::ItemByDefinition(_))
                && intent.use_with.is_none()))
    {
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        // Event-item commits may have been sent before the owner returns an opaque error.
        if let Some(outcome) = owner_outcome("event_item", fresh, tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_event_item(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent.clone(),
                source,
                intent.use_with.is_none_or(|target| {
                    visibility.as_ref().is_some_and(|view| view.shows(target))
                }),
            ),
        )
        .await)?
        {
            return Ok(Dispatch::Use(outcome));
        }
    }
    if let Ok(intent) = &decoded {
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        let target = match intent.use_with_map_item {
            Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) => {
                item_view.as_ref().and_then(|view| view.resolve(handle))
            }
            _ => None,
        };
        // Soul War source consumption may already be committing on an opaque failure.
        if let Some(outcome) = owner_outcome("soul_war_source", fresh, tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_soul_war_source_items(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent.clone(),
                source,
                target,
            ),
        )
        .await)?
        {
            return Ok(Dispatch::Use(outcome));
        }
    }
    if let Ok(intent) = &decoded
        && (intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || (intent.use_with_position.is_none()
                && matches!(intent.target, UseTarget::ItemByDefinition(_))))
    {
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|v| v.resolve(handle)),
            _ => None,
        };
        let item_target = match intent.use_with_map_item {
            Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) => {
                item_view.as_ref().and_then(|v| v.resolve(handle))
            }
            _ => None,
        };
        // Probe the quest receipt before fresh handle/custody admission. A
        // committed sample remains replayable after either handle disappears.
        // An opaque failure can follow a sent quest-tool commit.
        if transport::cosmetic_item_use::quest_targets::probes(intent)
            && let Some(outcome) = owner_outcome("quest_tool", fresh, tokio::time::timeout(
                std::time::Duration::from_secs(10),
                authority.use_quest_tool(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: admitted.item_fence,
                    },
                    intent.clone(),
                    source,
                    item_target,
                ),
            )
            .await)?
        {
            return Ok(Dispatch::Use(outcome));
        }
        match tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.tame_mount(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent.clone(),
                source,
                item_target,
                intent
                    .use_with
                    .is_some_and(|target| visibility.as_ref().is_some_and(|v| v.shows(target))),
            ),
        )
        .await
        {
            Ok(Ok(Some(outcome))) => return Ok(Dispatch::Use(outcome)),
            Ok(Ok(None)) => {}
            Ok(Err(UseOwnerError::Unresolved))
                if matches!(
                    intent.use_with_map_item,
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(_))
                ) =>
            {
                // Base-object USE cannot reach the taming write or the two-carried-item
                // quest write. The base-object callback reports its pending write separately.
                return Ok(Dispatch::Use(UseOutcome::rejected()));
            }
            // Other target arms can lose a taming or quest commit acknowledgement,
            // and a timeout can interrupt the base-object callback while it commits.
            Ok(Err(error)) => return owner_refusal("tame_mount", fresh, error).map(Dispatch::Use),
            Err(_) => return Err(CommandFailure::new("tame_mount", "TimedOut")),
        }
    }
    Ok({
        match decoded {
            Ok(intent) if intent.use_with_map_item.is_some() => {
                let source = match intent.target {
                    UseTarget::Item(handle) => item_view.as_ref().and_then(|v| v.resolve(handle)),
                    _ => None,
                };
                let target = match intent.use_with_map_item {
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) => {
                        item_view.as_ref().and_then(|v| v.resolve(handle))
                    }
                    _ => None,
                };
                // The dispenser mutation can have been sent before an opaque failure.
                if admitted.item_fence.is_some_and(|fence| matches!(fence.runtime_scope,
                    crate::foundation::RuntimeScopeRefV1::Instance{..}))
                    && let Some(outcome)=owner_outcome("dispenser", fresh, tokio::time::timeout(std::time::Duration::from_secs(10),
                        authority.use_dispenser_action(actor,UseCommand{game_session_id:admitted.game_session_id,
                            command_id:command.command_id,item_fence:admitted.item_fence},intent.clone(),source,target))
                        .await)? {
                    return Ok(Dispatch::Use(outcome));
                }
                // Carried targets otherwise enter the pick owner directly. Probe W07
                // here, including historical receipts whose source handle was retired.
                // An opaque failure can follow a sent Soulpit entry or soul-core commit.
                if let Some(outcome) = owner_outcome("soulpit_items", fresh, tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    authority.use_soulpit_items(
                        actor,
                        UseCommand { game_session_id: admitted.game_session_id,
                            command_id: command.command_id, item_fence: admitted.item_fence },
                        intent.clone(), source, target,
                    ),
                ).await)? {
                    return Ok(Dispatch::Use(outcome));
                }
                // Converter and catalyst failures can hide a sent, unacknowledged commit.
                if let (Some(source), Some(target)) = (source, target)
                    && let Some(outcome) = authority.use_coin_converter(actor, UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence }, source, target).await.map_err(|()| CommandFailure::new("coin_converter", "OwnerOutcomeUnavailable"))?
                { return Ok(Dispatch::Use(outcome)); }
                if let Some(outcome) = authority.use_consume_transform(
                    actor,
                    UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence },
                    intent.clone(), source, target,
                ).await { return Ok(Dispatch::Use(outcome)); }
                if let (Some(source), Some(target)) = (source, target)
                    && let Some(outcome) = authority.use_proficiency_catalyst(actor, UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence }, source, target).await.map_err(|()| CommandFailure::new("proficiency_catalyst", "OwnerOutcomeUnavailable"))?
                { return Ok(Dispatch::Use(outcome)); }
                if let (Some(source), Some(target)) = (source, target)
                    && let Some(outcome) = authority
                        .use_fluid_container(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command.command_id,
                                item_fence: admitted.item_fence,
                            },
                            source,
                            target,
                        )
                        .await
                {
                    return Ok(Dispatch::Use(outcome));
                }
                if let Some(outcome) = authority
                    .use_imbuement_item(
                        actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: command.command_id,
                            item_fence: admitted.item_fence,
                        },
                        intent.clone(),
                        source,
                        target,
                    )
                    .await
                {
                    return Ok(Dispatch::Use(outcome));
                }
                if let (
                    Some(source),
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(door)),
                ) = (source, intent.use_with_map_item.clone())
                    && let Some(outcome) = authority
                        .use_key_on_door(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command.command_id,
                                item_fence: admitted.item_fence,
                            },
                            source,
                            door,
                        )
                        .await
                {
                    return Ok(Dispatch::Use(outcome));
                }
                if let (
                    Some(source),
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(target)),
                ) = (source, intent.use_with_map_item.clone())
                    && let Some(outcome) = authority
                        .use_fluid_on_map(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command.command_id,
                                item_fence: admitted.item_fence,
                            },
                            source,
                            target,
                        )
                        .await
                {
                    return Ok(Dispatch::Use(outcome));
                }
                if let Some(outcome) = transport::house_destroy::dispatch_map_use(authority, actor, UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                }, intent.clone(), item_view.as_ref()).await {
                    return Ok(Dispatch::Use(outcome));
                }
                match transport::mining::dispatch_map_use(authority, actor, UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                }, intent, item_view.as_ref()).await {
                    Some(outcome) => Dispatch::Use(outcome),
                    // A map-tool or craft owner can lose the acknowledgement after sending COMMIT.
                    None => return Err(CommandFailure::new("map_use", "OwnerOutcomeUnavailable")),
                }
            }
            Ok(intent) if transport::rune_use_bridge::routes(
                &intent, &admitted.continuity.selected_capabilities,
            ) => match transport::rune_use_bridge::dispatch(
                authority, actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent, item_view.as_ref(), visibility.as_ref(),
                &admitted.continuity.selected_capabilities,
            ).await {
                Some(outcome) => {
                    // Plain carried USE can fall through this bridge to a scroll.
                    if authority.item_use_pending(actor, admitted.game_session_id).await {
                        return Err(CommandFailure::new("rune_use", "CommitOutcomeUnknown"));
                    }
                    Dispatch::Use(outcome)
                },
                // A rune charge or spell commit may still be pending.
                None => return Err(CommandFailure::new("rune_use", "OwnerOutcomeUnavailable")),
            },
            // ITEM-USE-WIRE-1: fields 4 and 5 decode only under capability 15.
            // Creature and unrouted position targets still fail closed here.
            Ok(UseIntent {
                use_with: Some(_), ..
            })
            // WORLDINT-WIRE-1: map targets decode only under capability 11; the
            // mechanic owner above keeps unsupported tool actions closed.
            | Ok(UseIntent {
                use_with_map_item: Some(_),
                ..
            })
            // RUNE-WIRE-1: position uses without a qualified bridge route fail closed.
            | Ok(UseIntent {
                use_with_position: Some(_),
                ..
            }) => Dispatch::Use(UseOutcome::rejected()),
            Ok(UseIntent {
                target: UseTarget::ItemByDefinition(definition),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            }) => {
                let outcome = authority.use_item_by_definition(actor, UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                }, definition).await;
                // A retained native item write must reconcile before acknowledging USE.
                if authority.item_use_pending(actor, admitted.game_session_id).await {
                    return Err(CommandFailure::new("item_by_definition", "CommitOutcomeUnknown"));
                }
                Dispatch::Use(outcome)
            },
            // ITEM-VIEW-1b §4.3: a handle that is not live is STALE before any authority
            // call; opening writes nothing.
            Ok(UseIntent {
                target: UseTarget::Item(handle),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            }) => {
                let key = item_view.as_ref().and_then(|view| view.resolve(handle));
                // BAGS-WIRE-1: with capability 14 a container in reach opens in a new view,
                // and one out of reach is TOO_FAR; anything else takes the corpse path.
                let container = match (key, &*container_views) {
                    (Some(key), Some(_)) => authority.observe_container_with_house_capacity(actor, admitted.item_fence, key, admitted.continuity.selected_capabilities.contains(oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2)).await,
                    _ => None,
                };
                let carried_entry = matches!(container, Some(ContainerObservation::NotAContainer));
                let container = container.filter(|observation| {
                    matches!(
                        observation,
                        ContainerObservation::Container { .. } | ContainerObservation::TooFar
                    )
                });
                // BAGS-USE-1: a carried entry of an open view can be used under capability
                // 15. The owner revalidates custody before PREPARE; equipped sources fail closed.
                let consumable = container.is_none()
                    && matches!(key, Some(ItemKey::Instance(_)))
                    && admitted
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_ITEM_USE_V1)
                    && item_view
                        .as_ref()
                        .zip(key)
                        .is_some_and(|(view, key)| view.is_backpack_entry(&key)
                            || (carried_entry && !view.is_main_backpack(&key)
                                && view.equipped_slot(&key).is_none()));
                let observation = match key.filter(|_| container.is_none() && !consumable) {
                    Some(key) => authority.observe_item_target(actor, key).await,
                    None => None,
                };
                match (item_view.as_mut(), key, observation) {
                    (_, Some(key), _) if consumable => {
                        // The consumable writer may have sent a commit before its timeout or lost ACK.
                        let outcome = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            authority.use_item_completion(
                                actor,
                                UseCommand {
                                    game_session_id: admitted.game_session_id,
                                    command_id: command.command_id,
                                    item_fence: admitted.item_fence,
                                },
                                key,
                            ),
                        ).await
                            .map_err(|_| CommandFailure::new("consumable", "TimedOut"))?
                            .ok_or_else(|| CommandFailure::new("consumable", "OwnerOutcomeUnavailable"))?;
                        if authority.item_use_pending(actor, admitted.game_session_id).await {
                            return Err(CommandFailure::new("consumable", "CommitOutcomeUnknown"));
                        }
                        Dispatch::Use(outcome)
                    },
                    (Some(view), Some(key), _) if container.is_some() => {
                        let views = container_views.as_mut().ok_or_else(|| CommandFailure::new("container_open", "MissingView"))?;
                        let opened = views.apply(view, PendingOpen::new_view(key), container);
                        admitted.continuity.item_view = view.continuity();
                        let (outcome, delta) = opened
                            .map_err(|error| CommandFailure::coded("container_open", error))?;
                        Dispatch::UseItem(
                            match outcome {
                                ContainerViewOutcome::Opened => OpenDecision::Open,
                                ContainerViewOutcome::TooFar => OpenDecision::TooFar,
                                ContainerViewOutcome::Stale | ContainerViewOutcome::Closed => {
                                    OpenDecision::StaleState
                                }
                                ContainerViewOutcome::NotAContainer
                                | ContainerViewOutcome::TooManyViews => {
                                    OpenDecision::NothingToUse
                                }
                            },
                            delta,
                        )
                    }
                    (Some(view), Some(key), Some(observation)) => {
                        let opened = view.open(key, observation);
                        admitted.continuity.item_view = view.continuity();
                        let (decision, delta) = opened.unwrap_or((OpenDecision::StaleState, None));
                        Dispatch::UseItem(decision, delta)
                    }
                    _ => Dispatch::UseItem(OpenDecision::StaleState, None),
                }
            }
            Ok(UseIntent {
                target: UseTarget::WorldObject(target),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            }) => {
                if admitted.continuity.selected_capabilities.contains(CAPABILITY_IMBUE_V1)
                    && let Some(outcome) = authority.use_imbuing_shrine(*admitted, &target).await
                {
                    if outcome.disposition != UseDisposition::Committed {
                        return Ok(Dispatch::Use(outcome));
                    }
                    let payload = transport::imbuement::shrine_picker_reply(*admitted)
                        .ok_or_else(|| CommandFailure::new("imbuing_shrine", "OwnerOutcomeUnavailable"))?;
                    return Ok(Dispatch::Reply(
                        crate::foundation::CommandStatus::Accepted,
                        payload,
                    ));
                }
                Dispatch::Use(
                    authority
                        .use_object(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command.command_id,
                                item_fence: admitted.item_fence,
                            },
                            target,
                        )
                        .await,
                )
            }
            Err(_) => Dispatch::Use(UseOutcome::rejected()),
        }
    })
}

fn owner_outcome(
    stage: &'static str,
    fresh: bool,
    result: Result<Result<Option<UseOutcome>, impl Into<UseOwnerError>>, tokio::time::error::Elapsed>,
) -> Result<Option<UseOutcome>, CommandFailure> {
    match result {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(error)) => owner_refusal(stage, fresh, error.into()).map(Some),
        Err(_) => Err(CommandFailure::new(stage, "TimedOut")),
    }
}

fn owner_refusal(stage: &'static str, fresh: bool, error: UseOwnerError) -> Result<UseOutcome, CommandFailure> {
    if fresh && error.retryable_read() {
        // No USE owner has previously run for this reservation.
        Ok(UseOutcome::rejected())
    } else {
        Err(error.failure(stage))
    }
}

#[cfg(test)]
mod fluid_routing_tests {
    #[test]
    fn donor_generic_fluid_handler_runs_after_specific_map_handlers() {
        let route = include_str!("use_item.rs");
        let fluid = route.find(".use_fluid_on_map(");
        let imbuement = route.find(".use_imbuement_item(");
        let key = route.find(".use_key_on_door(");
        assert!(
            fluid.is_some() && imbuement.is_some() && key.is_some(),
            "handlers present"
        );
        assert!(imbuement < fluid, "imbuement handler before fluid");
        assert!(key < fluid, "key handler before fluid");
    }
}

#[cfg(test)]
#[path = "use_item/tests.rs"]
mod tests;
