use super::*;

/// The Channel's own writer for a plain food or potion directly in the main backpack.
pub(super) async fn plain_backpack_consumable<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command_id: u64,
    intent: &UseIntent,
    item_view: Option<&SessionItemView>,
    issued_unknown: WriteState,
) -> Result<Option<UseOutcome>, WriteState> {
    let UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    } = intent
    else {
        return Ok(None);
    };
    if !admitted.item_fence.is_some_and(|fence| {
        matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        )
    }) {
        return Ok(None);
    }
    let Some(view) = item_view else {
        return Ok(None);
    };
    let Some(item @ ItemKey::Instance(_)) = view.resolve(*handle) else {
        return Ok(None);
    };
    let Some(definition) = view.backpack_definition(&item) else {
        return Ok(None);
    };
    // The consumable writer may have sent a commit before its timeout or lost ACK.
    let Some(outcome) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        authority.use_backpack_consumable(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            },
            item,
            definition,
            *handle,
        ),
    )
    .await
    .map_err(|_| issued_unknown)?
    else {
        return Ok(None);
    };
    if authority
        .item_use_pending(actor, admitted.game_session_id)
        .await
    {
        return Err(issued_unknown);
    }
    Ok(Some(outcome))
}

pub(super) struct CarriedViews<'a> {
    pub(super) item_view: &'a mut Option<SessionItemView>,
    pub(super) container_views: &'a mut Option<ContainerViewState>,
}

pub(super) async fn open_or_use<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command_id: u64,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
    CarriedViews {
        item_view,
        container_views,
    }: CarriedViews<'_>,
    issued_unknown: WriteState,
) -> Result<Dispatch, WriteState> {
    let not_issued = WriteState::not_issued();
    let read_failed = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
                let key = item_view.as_ref().and_then(|view| view.resolve(handle));
                // A live carried projection can disqualify container opening without
                // a durability read. Carried USE still validates current custody.
                let projected_definition = match (item_view.as_ref(), key) {
                    (Some(view), Some(key @ ItemKey::Instance(_)))
                        if admitted.continuity.selected_capabilities.contains(CAPABILITY_ITEM_USE_V1)
                            && !view.is_main_backpack(&key) && view.equipped_slot(&key).is_none() =>
                    {
                        view.backpack_definition(&key).or_else(|| {
                            container_views.as_ref()?.carried_entry_definition(key)
                        })
                    }
                    _ => None,
                };
                let projected_non_container = match projected_definition {
                    Some(definition) => authority.is_projected_non_container(definition).await,
                    None => false,
                };
                // BAGS-WIRE-1: with capability 14 a container in reach opens in a new view,
                // and one out of reach is TOO_FAR; anything else takes the corpse path.
                let container = match (key, &*container_views) {
                    (Some(key), Some(_)) if !projected_non_container => {
                        super::super::container_view::observe_for_command(authority, actor, admitted, key).await
                    }
                    _ => None,
                };
                if transport::pending_holder_busy() {
                    // The command loop will retry the original read after checkout.
                    // A contended House observation cannot authorize the fallback.
                    return Err(not_issued);
                }
                let carried_entry = projected_non_container
                    || matches!(container, Some(ContainerObservation::NotAContainer));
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
                Ok(match (item_view.as_mut(), key, observation) {
                    (_, Some(key), _) if consumable => {
                        // The consumable writer may have sent a commit before its timeout or lost ACK.
                        let outcome = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            authority.use_item_handle_completion(
                                actor,
                                UseCommand {
                                    game_session_id: admitted.game_session_id,
                                    command_id,
                                    item_fence: admitted.item_fence,
                                },
                                key,
                                handle,
                            ),
                        ).await.map_err(|_| issued_unknown)?.ok_or(issued_unknown)?;
                        if authority.item_use_pending(actor, admitted.game_session_id).await { return Err(issued_unknown); }
                        Dispatch::Use(outcome)
                    },
                    (Some(view), Some(key), _) if container.is_some() => {
                        let views = container_views.as_mut().ok_or(not_issued)?;
                        let opened = views.apply(view, PendingOpen::new_view(key), container);
                        admitted.continuity.item_view = view.continuity();
                        let Ok((outcome, delta)) = opened else {
                            log_unresolved("container_view", "projection_error", command_id);
                            return Err(read_failed);
                        };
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
                        let Ok((decision, delta)) = opened else {
                            log_unresolved("corpse_open", "projection_error", command_id);
                            return Err(read_failed);
                        };
                        Dispatch::UseItem(decision, delta)
                    }
                    _ => Dispatch::UseItem(OpenDecision::StaleState, None),
                })
}

pub(super) async fn use_world_object<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command_id: u64,
    target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Result<Dispatch, WriteState> {
                if admitted.continuity.selected_capabilities.contains(CAPABILITY_IMBUE_V1)
                    && let Some(outcome) = authority.use_imbuing_shrine(*admitted, &target).await
                {
                    if outcome.disposition != UseDisposition::Committed {
                        return Ok(Dispatch::Use(outcome));
                    }
                    let Some(payload) = transport::imbuement::shrine_picker_reply(*admitted) else {
                        return Ok(Dispatch::Use(UseOutcome::rejected()));
                    };
                    return Ok(Dispatch::Reply(
                        crate::foundation::CommandStatus::Accepted,
                        payload,
                    ));
                }
                Ok(Dispatch::Use(
                    authority
                        .use_object(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id,
                                item_fence: admitted.item_fence,
                            },
                            target,
                        )
                        .await,
                ))
}
