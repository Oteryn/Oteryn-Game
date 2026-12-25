//! Use item command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, CAPABILITY_ITEM_USE_V1, ContainerObservation, ContainerViewOutcome,
    ContainerViewState, ExactActorRef, FreshAdmissionAuthority, ItemKey, OpenDecision, PendingOpen,
    SessionItemView, SessionVisibility, UseCommand, UseIntent, UseOutcome, UseTarget,
    decode_use_intent_target,
};
use super::Dispatch;
#[path = "use_item/carried.rs"]
mod carried;
#[path = "use_item/from_memory.rs"]
mod from_memory;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::imbuement::CAPABILITY_IMBUE_V1;
use oteryn_protocol_oteryn::world_object::UseDisposition;

use crate::gameplay_transport::{PendingCommand, ReceiptReadFailure, WriteState};

#[track_caller]
fn log_unresolved(stage: &str, reason: &str, command_id: u64) {
    transport::operator_event(&unresolved_event(
        stage,
        reason,
        command_id,
        std::panic::Location::caller(),
    ));
}

fn unresolved_event(
    stage: &str,
    reason: &str,
    command_id: u64,
    source: &std::panic::Location<'_>,
) -> String {
    format!("event=use_command_unresolved stage={stage} reason={reason} command_id={command_id} source={source}")
}

/// The time of an owner ended and its future is dropped. Whether it sent a write is not for this
/// route to say: the state stays unknown. The wait counts as refused, so an attempt whose passes
/// all ended as reads (`checkout_refusal_ended_attempt`) is parked and tried again, and one that
/// was cancelled inside a pass or had committed stays unknown.
fn after_timeout(issued_unknown: WriteState) -> WriteState {
    crate::durability::note_refused_lane_wait();
    issued_unknown
}


pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
    visibility: &Option<SessionVisibility>,
) -> Result<Dispatch, WriteState> {
    let Some(original) = PendingCommand::from_wire(admitted.game_session_id, command) else {
        return Err(WriteState::not_issued());
    };
    let not_issued = WriteState::not_issued();
    let issued_unknown = WriteState::IssuedUnknown(original);
    let read_failed = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
    let decoded = decode_use_intent_target(
        &admitted.continuity.selected_capabilities.to_vec(),
        command.payload,
    );
    let ledger = authority.session_commands();
    let reference = crate::foundation::CommandId::new(command.command_id)
        .ok()
        .map(|id| crate::foundation::CommandRef::new(admitted.game_session_id, id));
    if decoded.is_ok()
        && let (Some(ledger), Some(reference)) = (ledger, reference)
    {
        ledger
            .remember_use_wire(reference, command.payload)
            .ok_or(not_issued)?;
    }
    if let Some(answer) = Box::pin(from_memory::answer(
        authority,
        actor,
        admitted,
        command,
        decoded.as_ref().ok(),
        (
            item_view.as_ref(),
            container_views.as_ref(),
            visibility.as_ref(),
        ),
    ))
    .await?
    {
        return Ok(answer);
    }
    if let Ok(UseIntent {
        target: UseTarget::WorldObject(target),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1)
        && let Some(outcome) = authority.use_multi_training_statue(*admitted, target).await
    {
        return Ok(Dispatch::Use(outcome));
    }
    // Removed gem actions, including retired melee weapon enchanting, are definite
    // refusals. They need no unrelated receipt or write lane.
    if admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_USE_V1)
        && let Ok(intent) = &decoded
        && let UseTarget::Item(handle) = intent.target
        && let Some(view) = item_view.as_ref()
        && let Some(source) = view.resolve(handle)
        && let Some(definition) = view.backpack_definition(&source)
        && (authority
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
            || if let Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) =
                intent.use_with_map_item
                && let Some(target) = view
                    .resolve(handle)
                    .and_then(|target| view.backpack_definition(&target))
            {
                authority.legacy_weapon_enchanting(definition, target).await
            } else {
                false
            })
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
    // A harvest can have sent its durable write before an opaque error or timeout.
    if let Ok(UseIntent {
        target: UseTarget::WorldObject(target),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(outcome) = tokio::time::timeout(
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
        .await
        .inspect_err(|_| log_unresolved("event_world_object", "deadline", command.command_id))
        .map_err(|_| after_timeout(issued_unknown))?
        .inspect_err(|_| log_unresolved("event_world_object", "owner_error", command.command_id))
        .map_err(|()| issued_unknown)?
    {
        return Ok(Dispatch::Use(outcome));
    }
    if let Ok(UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(key) = item_view.as_ref().and_then(|view| match view.resolve(*handle)? {
            key @ ItemKey::Entity(_) => Some(key),
            _ => view.table().resolve_on_map(*handle),
        })
        && let Some(outcome) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_cult_quest_corpse(actor, UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command.command_id,
                item_fence: admitted.item_fence,
            }, key, command.payload),
        )
        .await
        .inspect_err(|_| log_unresolved("cult_quest_corpse", "deadline", command.command_id))
        .map_err(|_| after_timeout(issued_unknown))?
        .inspect_err(|_| log_unresolved("cult_quest_corpse", "owner_error", command.command_id))
        .map_err(|()| issued_unknown)?
    {
        return Ok(Dispatch::Use(outcome));
    }
    // A published corpse uses the read-only corpse owner, including in an activity
    // Instance. Unresolved handles still reach the carried-item receipt probes.
    let carried_use = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_USE_V1);
    if let Ok(intent @ UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(view) = item_view.as_mut()
        && let Some(key @ ItemKey::Entity(identity)) = view.resolve(*handle)
        && (visibility
            .as_ref()
            .is_some_and(|shown| shown.shows_corpse(identity))
            || carried_use)
    {
        let use_command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: command.command_id,
            item_fence: admitted.item_fence,
        };
        if authority
            .player_trade_item_available(actor, use_command, Some(key))
            .await
            != Some(true)
        {
            return Ok(Dispatch::Use(UseOutcome::rejected()));
        }
        // Sessions that previously reached the map owner still give its direct
        // encounter action precedence over opening the ordinary container view.
        if !carried_use
            && let Some(outcome) = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                authority.use_map_item(actor, *admitted, use_command, key, intent.clone()),
            )
            .await
            .map_err(|_| after_timeout(issued_unknown))?
            .map_err(|()| match transport::current_write() {
                WriteState::NotIssued => read_failed,
                write => write,
            })?
        {
            return Ok(Dispatch::Use(outcome));
        }
        let Some(observation) = authority.observe_item_target(actor, key).await else {
            return Ok(Dispatch::UseItem(OpenDecision::StaleState, None));
        };
        let opened = view.open(key, observation);
        admitted.continuity.item_view = view.continuity();
        let (decision, delta) = opened
            .inspect_err(|_| log_unresolved("corpse_open", "projection_error", command.command_id))
            .map_err(|_| read_failed)?;
        return Ok(Dispatch::UseItem(decision, delta));
    }
    if admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_USE_V1)
        && let Ok(intent) = &decoded
        && intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
        && matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        )
    {
        let use_command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: command.command_id,
            item_fence: admitted.item_fence,
        };
        // A committed Stamina Extension may have consumed the last source unit.
        // Probe its receipt even if the original handle no longer resolves.
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        if let UseTarget::Item(handle) = intent.target
            && source.is_none()
            && let Some(outcome) = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                authority.replay_stamina_extension_handle(actor, use_command, handle),
            )
            .await
            .map_err(|_| after_timeout(issued_unknown))?
            .map_err(|_| issued_unknown)?
        {
            return Ok(Dispatch::Use(outcome));
        }
        let definition = match intent.target {
            UseTarget::ItemByDefinition(definition) => Some(definition),
            _ => source.and_then(|key| {
                item_view.as_ref().and_then(|view| view.projected_definition(key))
                    .or_else(|| container_views.as_ref().and_then(|views| views.projected_definition(key)))
            }),
        };
        // The Cube and Kooldown preflights use Channel custody. Named-House
        // item uses continue to the House owner after the shared trade check.
        if !admitted.item_fence.is_some_and(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            )
        }) && match definition {
            Some(definition) => authority.drome_use_candidate(definition).await,
            None => true,
        } {
            let receipt = ledger.zip(reference);
            if let Some((ledger, reference)) = receipt {
                ledger.set_use_receipt(
                    reference,
                    Some(transport::session_ingress::UseReceipt::Drome),
                );
            }
            let timed = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                authority.use_drome_cube(actor, use_command, intent.clone(), source),
            )
            .await;
            // Drop the cancelled owner future and its guards before reading its gate.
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
                    log_unresolved("drome_cube_receipt", "owner_error_or_deadline", command.command_id);
                    // The owner cannot prove whether this occurrence reached the writer.
                    return Err(issued_unknown);
                }
            }
        }
    }
    if let Ok(intent) = &decoded
        && admitted.item_fence.is_some_and(|fence| {
            matches!(fence.runtime_scope, crate::foundation::RuntimeScopeRefV1::Channel { .. })
        })
        && let Some(outcome) = transport::house_destroy::dispatch_channel_bar_use(
            authority,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command.command_id,
                item_fence: admitted.item_fence,
            },
            intent,
            item_view.as_ref(),
        ).await
    {
        return Ok(Dispatch::Use(outcome));
    }
    if let Ok(intent) = &decoded {
        let source = match intent.target {
            UseTarget::Item(handle) => {
                Some(item_view.as_ref().and_then(|view| view.resolve(handle)))
            }
            UseTarget::ItemByDefinition(_) => Some(None),
            _ => None,
        };
        if let Some(source) = source {
            match authority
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
            {
                Some(true) => {}
                // This policy gate runs before any USE writer and owns the
                // existing rejected USE response for unavailable eligibility.
                Some(false) | None => return Ok(Dispatch::Use(UseOutcome::rejected())),
            }
        }
    }
    if let Ok(intent) = &decoded
        && intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
        && matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::WorldObject(_)
        )
        && admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1)
        && admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1)
    {
        let resolved = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        if let Some(outcome) = authority
            .server_modal_offer_bed(*admitted, command.command_id, intent.target.clone(), resolved)
            .await
            .map_err(|_| match transport::current_write() {
                WriteState::NotIssued => read_failed,
                write => write,
            })?
        {
            return Ok(Dispatch::Use(outcome));
        }
    }
    // Direct corpse USE reaches the encounter before any container view opens.
    // Other map items retain their existing item-use capability gate.
    // A ladder timeout can arrive after a movement-triggered quest write was sent.
    if let Ok(intent @ UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(key) = item_view
            .as_ref()
            .and_then(|view| match view.resolve(*handle)? {
                key @ ItemKey::Entity(_) => Some(key),
                _ => view.table().resolve_on_map(*handle),
            })
        && (matches!(key, ItemKey::Entity(_) | ItemKey::Instance(_))
            || admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_ITEM_USE_V1))
        && let Some(outcome) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_map_item(
                actor,
                *admitted,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                key,
                intent.clone(),
            ),
        )
        .await
        .map_err(|_| after_timeout(issued_unknown))?
        .map_err(|()| match transport::current_write() {
            WriteState::NotIssued => read_failed,
            write => write,
        })?
    {
        return Ok(Dispatch::Use(outcome));
    }
    if let Ok(UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }) = &decoded
        && let Some(target) = item_view
            .as_ref()
            .and_then(|view| view.table().resolve_ground_use(*handle))
        && let Some(outcome) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.use_quest_corpse(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                target,
            ),
        )
        .await
        .map_err(|_| after_timeout(issued_unknown))?
        .map_err(|()| issued_unknown)?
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
        let event =
            Box::pin(authority.use_event_item_with_binding(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent.clone(),
                source,
                match intent.target {
                    UseTarget::Item(handle) => admitted.continuity.item_view.plain_use_binding(command.command_id, handle),
                    _ => None,
                },
                intent.use_with.is_none_or(|target| {
                    visibility.as_ref().is_some_and(|view| view.shows(target))
                }),
            ));
        // House scope bounds issuance. The owner must receive the result of
        // a pass that has already sent its write.
        let outcome = if admitted.item_fence.is_some_and(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            )
        }) {
            event.await
        } else {
            tokio::time::timeout(std::time::Duration::from_secs(10), event)
                .await
                .inspect_err(|_| log_unresolved("event_item", "deadline", command.command_id))
                .map_err(|_| after_timeout(issued_unknown))?
        };
        let outcome = outcome.inspect_err(|_| {
            log_unresolved("event_item", "owner_error", command.command_id);
        });
        let outcome = match outcome {
            // An unrelated receipt that cannot be read issued nothing. A plain backpack
            // food or potion has its own writer and custody check, so it stays usable.
            Err(failure @ WriteState::ReceiptReadFailed(_)) => {
                match carried::plain_backpack_consumable(
                    authority,
                    actor,
                    admitted,
                    command.command_id,
                    intent,
                    item_view.as_ref(),
                    issued_unknown,
                )
                .await?
                {
                    Some(outcome) => return Ok(Dispatch::Use(outcome)),
                    None => return Err(failure),
                }
            }
            outcome => outcome?,
        };
        if let Some(outcome) = outcome {
            return Ok(Dispatch::Use(outcome));
        }
    }
    let mount_machine = decoded
        .as_ref()
        .is_ok_and(|intent| authority.is_mount_taming_machine(intent));
    if mount_machine && let Ok(intent) = &decoded {
        let source = match intent.target {
            UseTarget::Item(handle) => item_view.as_ref().and_then(|view| view.resolve(handle)),
            _ => None,
        };
        // A committed machine replay must reach its receipt even while another
        // owner holds the spell lane. An opaque failure leaves the USE reserved.
        if let Some(outcome) = tokio::time::timeout(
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
                None,
                false,
            ),
        )
        .await
        .inspect_err(|_| log_unresolved("mount_machine", "deadline", command.command_id))
        .map_err(|_| after_timeout(issued_unknown))?
        .inspect_err(|_| log_unresolved("mount_machine", "owner_error", command.command_id))
        .map_err(|()| issued_unknown)?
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
        if let Some(outcome) = tokio::time::timeout(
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
        .await
        .inspect_err(|_| log_unresolved("soul_war_source", "deadline", command.command_id))
        .map_err(|_| after_timeout(issued_unknown))?
        .inspect_err(|_| log_unresolved("soul_war_source", "owner_error", command.command_id))
        .map_err(|()| issued_unknown)?
        {
            return Ok(Dispatch::Use(outcome));
        }
    }
    if let Ok(intent) = &decoded
        && (intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
            || matches!(intent.target, UseTarget::ItemByDefinition(_)))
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
        let before = transport::current_write();
        if transport::cosmetic_item_use::quest_targets::probes(intent)
            && let Some(outcome) = tokio::time::timeout(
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
                    item_view.as_ref(),
                ),
            )
            .await
            .inspect_err(|_| log_unresolved("quest_tool", "deadline", command.command_id))
            .map_err(|_| after_timeout(issued_unknown))?
            .inspect_err(|_| log_unresolved("quest_tool", "owner_error", command.command_id))
            // The owner records a receipt it could not read before its first write.
            .map_err(|()| match transport::current_write() {
                failure @ WriteState::ReceiptReadFailed(_) if before.is_not_issued() => failure,
                _ => issued_unknown,
            })?
        {
            return Ok(Dispatch::Use(outcome));
        }
        if !mount_machine {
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
                Ok(Err(()))
                    if matches!(
                        intent.use_with_map_item,
                        Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Object(
                            _
                        ))
                    ) =>
                {
                    // Base-object USE cannot reach the taming write or the two-carried-item
                    // quest write. The base-object callback reports its pending write separately.
                    return Ok(Dispatch::Use(UseOutcome::rejected()));
                }
                // Other target arms can lose a taming or quest commit acknowledgement,
                // and a timeout can interrupt the base-object callback while it commits.
                Ok(Err(())) => {
                    log_unresolved("mount_taming", "owner_error", command.command_id);
                    return Err(issued_unknown);
                }
                Err(_) => {
                    log_unresolved("mount_taming", "deadline", command.command_id);
                    return Err(after_timeout(issued_unknown));
                }
            }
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
                    && let Some(outcome)=tokio::time::timeout(std::time::Duration::from_secs(10),
                        authority.use_dispenser_action(actor,UseCommand{game_session_id:admitted.game_session_id,
                            command_id:command.command_id,item_fence:admitted.item_fence},intent.clone(),source,target))
                        .await.map_err(|_| after_timeout(issued_unknown))?.map_err(|()| issued_unknown)? {
                    return Ok(Dispatch::Use(outcome));
                }
                // Carried targets otherwise enter the pick owner directly. Probe W07
                // here, including historical receipts whose source handle was retired.
                // An opaque failure can follow a sent Soulpit entry or soul-core commit.
                if let Some(outcome) = tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    authority.use_soulpit_items(
                        actor,
                        UseCommand { game_session_id: admitted.game_session_id,
                            command_id: command.command_id, item_fence: admitted.item_fence },
                        intent.clone(), source, target,
                    ),
                ).await.map_err(|_| after_timeout(issued_unknown))?.map_err(|()| issued_unknown)? {
                    return Ok(Dispatch::Use(outcome));
                }
                // A projected instance can be House furniture. Give its owner the
                // first check before carried-item probes present the House fence to
                // the Channel lane. The destroy owner proves the named House and custody.
                let projected_instance = admitted.item_fence.is_some_and(|fence| {
                    matches!(fence.runtime_scope, crate::foundation::RuntimeScopeRefV1::Instance { .. })
                }) && match intent.use_with_map_item {
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(handle)) => {
                        matches!(
                            item_view.as_ref().and_then(|view| view.table().resolve_on_map(handle)),
                            Some(ItemKey::Instance(_))
                        )
                    }
                    _ => false,
                };
                let destroy = || transport::house_destroy::dispatch_map_use(
                    authority,
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: admitted.item_fence,
                    },
                    intent.clone(),
                    item_view.as_ref(),
                );
                if projected_instance {
                    if let Some(outcome) = destroy().await.transpose().map_err(|_| issued_unknown)? {
                        return Ok(Dispatch::Use(outcome));
                    }
                    // The House owner may already have sent its write.
                    if ledger.is_some_and(|ledger| {
                        ledger.targeted_item_use_pending(admitted.game_session_id)
                    }) || authority.item_use_pending(actor, admitted.game_session_id).await {
                        return Err(issued_unknown);
                    }
                }
                // Converter and catalyst failures can hide a sent, unacknowledged commit.
                if let (Some(source), Some(target)) = (source, target)
                    && let Some(outcome) = authority.use_coin_converter(actor, UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence }, source, target).await.map_err(|()| issued_unknown)?
                { return Ok(Dispatch::Use(outcome)); }
                if let Some(outcome) = authority.use_consume_transform(
                    actor,
                    UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence },
                    intent.clone(), source, target,
                ).await.map_err(|()| issued_unknown)? { return Ok(Dispatch::Use(outcome)); }
                if let (Some(source), Some(target)) = (source, target)
                    && let Some(outcome) = authority.use_proficiency_catalyst(actor, UseCommand { game_session_id: admitted.game_session_id, command_id: command.command_id, item_fence: admitted.item_fence }, source, target).await.map_err(|()| issued_unknown)?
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
                // A targeted imbuement owns the retained USE wire before COMMIT. If its
                // acknowledgement is lost, no later map-use owner may terminalize it.
                if ledger.is_some_and(|ledger| {
                    ledger.targeted_item_use_pending(admitted.game_session_id)
                }) || authority.item_use_pending(actor, admitted.game_session_id).await {
                    return Err(issued_unknown);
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
                    if matches!(transport::command_write::current_write(), WriteState::IssuedUnknown(_)) {
                        return Err(issued_unknown);
                    }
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
                if !projected_instance && let Some(outcome) = destroy().await.transpose().map_err(|_| issued_unknown)? {
                    return Ok(Dispatch::Use(outcome));
                }
                // House destroy binds before its durable write, so a missing result with a
                // retained owner is an ambiguous COMMIT rather than a tool fall-through.
                if ledger.is_some_and(|ledger| {
                    ledger.targeted_item_use_pending(admitted.game_session_id)
                }) || authority.item_use_pending(actor, admitted.game_session_id).await {
                    return Err(issued_unknown);
                }
                match transport::mining::dispatch_map_use(authority, actor, UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                }, intent, item_view.as_ref()).await {
                    Some(outcome) => Dispatch::Use(outcome),
                    // A map-tool or craft owner can lose the acknowledgement after sending COMMIT.
                    None => return Err(issued_unknown),
                }
            }
            // Plain USE on a published spatial item belongs to the object opener below.
            Ok(intent) if transport::rune_use_bridge::routes(
                authority, &intent, &admitted.continuity.selected_capabilities,
                item_view.as_ref(), container_views.as_ref(),
            ).await && !matches!(
                &intent,
                UseIntent { target: UseTarget::Item(handle), use_with: None, use_with_position: None, .. }
                    if matches!(
                        item_view.as_ref().and_then(|view| view.resolve(*handle)),
                        Some(ItemKey::Entity(_))
                    )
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
                    if authority.item_use_pending(actor, admitted.game_session_id).await {
                        return Err(issued_unknown);
                    }
                    Dispatch::Use(outcome)
                },
                // A rune charge or spell commit may still be pending.
                None => return Err(issued_unknown),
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
                if authority.item_use_pending(actor, admitted.game_session_id).await { return Err(issued_unknown); }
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
                return carried::open_or_use(
                    authority, actor, admitted, command.command_id, handle,
                    carried::CarriedViews {
                        item_view,
                        container_views,
                    },
                    issued_unknown,
                ).await;

            }
            Ok(UseIntent {
                target: UseTarget::WorldObject(target),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            }) => {
                return carried::use_world_object(authority, actor, admitted, command.command_id, target).await;
            }
            Err(_) => Dispatch::Use(UseOutcome::rejected()),
        }
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "use_item/tests.rs"]
mod tests;

#[cfg(test)]
include!("use_item/test_support.rs");
