#[cfg(test)]
type HeraldProjectionFault = Box<dyn FnOnce(&mut crate::foundation::ChannelRuntimeV1) + Send>;

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_HERALD_PROJECTION: std::cell::RefCell<Option<HeraldProjectionFault>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn fail_next_herald_projection(
    fault: impl FnOnce(&mut crate::foundation::ChannelRuntimeV1) + Send + 'static,
) {
    FAIL_NEXT_HERALD_PROJECTION.replace(Some(Box::new(fault)));
}

/// Refresh the isolated Herald room's durable fire cells within the spell lane.
pub(super) async fn refresh_herald_rune_fields(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> Option<()> {
    let Some(map) = owner.bundle_map() else {
        return Some(());
    };
    let scope = map.overlay.runtime_scope();
    if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
        return Some(());
    }
    let (generation, content, revision, frame) = {
        let runtime = owner.runtime.lock().await;
        if !runtime.activity_herald_is_alive() {
            return Some(());
        }
        runtime.owner_fence().ok()?;
        if runtime.binding().runtime_scope() != scope {
            return None;
        }
        let pin = runtime.content_pin();
        (
            runtime.binding().scope_generation(),
            pin.server_artifact_digest(),
            pin.map_revision_digest(),
            pin.frame_binding_digest(),
        )
    };
    let content_revision = sha256_revision(content);
    let native_revision = sha256_revision(revision);
    let loop_revision = map_revision(map.overlay.base());
    let native = owner.active_generation?.native_gameplay()?;
    if native.source_digest() != content {
        return None;
    }
    let rows = projection_read(
        || owner.root.read_item_loop_ground_for_scope(scope),
        |error| {
            if let Some(busy) = super::checkout_outcome(error) {
                super::flag_busy(busy);
            }
            None
        },
    )
    .await?;
    // The lane's initial read must succeed. Inject only once the committed cast is visible.
    #[cfg(test)]
    if !rows.is_empty() {
        let fault = FAIL_NEXT_HERALD_PROJECTION.take();
        if let Some(inject) = fault {
            let mut runtime = owner.runtime.lock().await;
            inject(&mut runtime);
            return None;
        }
    }
    let cells = rows
        .iter()
        .filter_map(|row| {
            let item = &row.item;
            if item.runtime_scope != scope
                || item.runtime_scope_ownership_generation != generation.get()
                || item.ground.content_revision != content_revision
                || item.ground.native_room_placement_context.as_slice() != frame
                || item.definition.family != "Item"
                || native
                    .item_policy(
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                    .is_none()
                || !matches!(
                    item.definition.production_key.as_str(),
                    "oteryn:item.tibia.i2118"
                        | "oteryn:item.tibia.i2119"
                        | "oteryn:item.tibia.i2120"
                )
            {
                return None;
            }
            let mut cell = crate::durability::native_world_items::decode_ground_cell(
                &item.ground.spatial_position,
            )
            .ok()?;
            if item.ground.map_revision == loop_revision {
                cell.z = cell.z.checked_neg()?;
            } else if item.ground.map_revision != native_revision {
                return None;
            }
            crate::content::bundle_spell_tiles::tile_pos(cell)
        })
        .collect();
    let runtime = owner.runtime.lock().await;
    let owner_fence = runtime.owner_fence().ok()?;
    if !owner_fence.is_current_for_scope(scope, generation)
        || runtime.content_pin().server_artifact_digest() != content
        || runtime.content_pin().frame_binding_digest() != frame
        || runtime.map_revision_digest() != revision
    {
        return None;
    }
    map.replace_herald_rune_fields(scope, cells).then_some(())
}

/// Movement shares the runtime's static collision index with Ground USE-WITH.
pub(super) async fn reconcile_cask_collision(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
) -> super::CheckoutOutcome<(), crate::durability::map_item_mint::MapItemMintError> {
    use super::CheckoutOutcome::{Acquired, Busy, Failed};
    use crate::durability::map_item_mint::MapItemMintError;
    let Some(map) = admission.bundle_map() else {
        return Acquired(());
    };
    let base = map.overlay.base();
    let (scope, generation) = {
        let runtime = admission.runtime.lock().await;
        (
            runtime.binding().runtime_scope(),
            runtime.binding().scope_generation().get(),
        )
    };
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Acquired(());
    };
    let cache = &admission.states.loop_ground;
    let pin = {
        let Ok(state) = cache.state.lock() else {
            return Failed(crate::durability::DurabilityError::RootTaskFailed.into());
        };
        let pin = CaskCollisionPin {
            scope,
            generation,
            bundle: base.digest(),
            reset_epoch: admission.reset_epoch,
            cache_epoch: state.epoch,
        };
        if state.cask_collision.as_ref() == Some(&pin) {
            return Acquired(());
        }
        pin
    };
    let budget = super::AdmissionRetryBudget::for_command(admission.root);
    let mut exhausted = None;
    let retired = loop {
        let read = super::within_operation(
            budget.deadline,
            admission.root.checkout_retired_map_cask_placements(
                world_id,
                channel_id,
                pin.bundle,
                pin.reset_epoch,
                base.entry_count(),
            ),
        )
        .await;
        match read {
            Ok(read) => match read.checkout_outcome() {
                Acquired(placements) => break placements,
                Busy(busy) => {
                    exhausted = Some(busy);
                    if !budget
                        .retries_unavailable(super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Busy(busy);
                    }
                }
                Failed(error) => return Failed(error),
            },
            Err(_) => {
                return match exhausted {
                    Some(busy) => Busy(busy),
                    None => {
                        Failed(crate::durability::DurabilityError::RootPassDeadlineExceeded.into())
                    }
                };
            }
        }
    };
    drop(budget);
    let runtime = admission.runtime.lock().await;
    if runtime.owner_fence().is_err()
        || runtime.binding().runtime_scope() != scope
        || runtime.binding().scope_generation().get() != generation
    {
        return Failed(MapItemMintError::AuthorityRejected);
    }
    for key in retired {
        if map_sources::hide_retired_cask(map, key).is_none() {
            return Failed(crate::durability::DurabilityError::InvalidStoredState.into());
        }
    }
    let Ok(mut state) = cache.state.lock() else {
        return Failed(crate::durability::DurabilityError::RootTaskFailed.into());
    };
    if state.epoch == pin.cache_epoch {
        state.cask_collision = Some(pin);
    }
    Acquired(())
}

/// The Channel's loop Ground overlay over the bundle `base`; `None` without a pinned index or
/// when the item owner cannot be read.
pub async fn loop_ground(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: Option<&ItemDefinitionIndex>,
) -> Option<Arc<LoopGroundOverlay>> {
    loop_ground_with_policy(admission, base, index, GroundRead::Unlocked).await
}

/// A writer that owns the Channel lane must decline or retry outside the lane.
pub(super) async fn loop_ground_in_lane(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    _permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    lane_ground(admission, base, index, GroundRead::Lane).await
}

/// The live map poll's read. It wrote nothing before, and repeats a read that lost a lock race
/// as it repeats one that a busy holder refused.
pub(super) async fn poll_ground_in_lane(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    _permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    lane_ground(admission, base, index, GroundRead::LanePoll).await
}

async fn lane_ground(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
    read: GroundRead,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    let read = super::without_holder_wait(async {
        Ok(loop_ground_with_policy(admission, base, Some(index), read).await)
    })
    .await;
    match read {
        Ok(Some(ground)) => Ok(ground),
        Ok(None) => Err(LaneGroundError::Unavailable),
        Err(busy) => {
            // An enclosing guarded phase observes the same busy holder.
            Err(LaneGroundError::HolderBusy(busy))
        }
    }
}

/// Why a lane-held Ground read returned no projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LaneGroundError {
    /// Retry outside the lane through the holder FIFO.
    HolderBusy(super::HolderBusy),
    /// The projection cannot be built for this scope or pin.
    Unavailable,
}

/// Who reads the projection, and so which refusals it can repeat.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GroundRead {
    /// No lane is held: the read waits for a busy holder itself.
    Unlocked,
    /// A command under the Channel lane: a busy holder is retried outside the lane. A lost lock
    /// race keeps the command's own retry route.
    Lane,
    /// The live map poll under the Channel lane: both are retried outside the lane.
    LanePoll,
    /// The background read for live polls. It holds no lane, uses a read connection, and leaves a
    /// refused read to its next turn.
    Refresh,
}

/// The scope and the pin that a projection of the Ground belongs to now.
async fn ground_pin(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
) -> (crate::foundation::RuntimeScopeRefV1, GroundPin) {
    let runtime = admission.runtime.lock().await;
    (
        runtime.binding().runtime_scope(),
        (
            runtime.content_pin().server_artifact_digest(),
            runtime.content_pin().frame_binding_digest(),
            runtime.binding().scope_generation().get(),
        ),
    )
}

async fn loop_ground_with_policy(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: Option<&ItemDefinitionIndex>,
    read: GroundRead,
) -> Option<Arc<LoopGroundOverlay>> {
    let lane_held = matches!(read, GroundRead::Lane | GroundRead::LanePoll);
    let refresh = read == GroundRead::Refresh;
    let refusal = |error: &crate::durability::DurabilityError| {
        if read == GroundRead::LanePoll {
            super::repeatable_read_refusal(error)
        } else {
            super::checkout_outcome(error)
        }
    };
    let (scope, field_pin) = ground_pin(admission).await;
    let (epoch, cached, synchronize_sculpture) = admission.states.loop_ground.cached();
    let journal = admission.states.journal.get();
    let drops_lost = journal.map_or(0, |journal| journal.drops_lost());
    if let Some(cached) = cached.filter(|cached| {
        cached.drops_lost == drops_lost && cached.belongs_to(scope, field_pin, base)
    }) {
        return Some(cached);
    }
    let retry_busy = |busy| {
        if let Some(busy) = busy
            && lane_held
        {
            super::flag_busy(busy);
            None
        } else {
            busy.filter(|_| !refresh)
        }
    };
    let mint_busy = |error: &crate::durability::map_item_mint::MapItemMintError| {
        retry_busy(match error {
            crate::durability::map_item_mint::MapItemMintError::Unavailable(error) => {
                refusal(error)
            }
            _ => None,
        })
    };
    if matches!(scope, crate::foundation::RuntimeScopeRefV1::Channel { .. })
        && !parchment::reconcile(
            admission,
            (
                scope,
                crate::foundation::ScopeOwnershipGeneration::new(field_pin.2).ok()?,
            ),
            // A busy holder is not an unserved map: retry the read, or the lane-held attempt.
            &mint_busy,
            refresh,
        )
        .await
    {
        return None;
    }
    let index = index?;
    if refresh {
        admission.states.loop_ground.begin_refresh();
    }
    // Taken before the stored rows: a drop that is saved meanwhile is in one of them or in both.
    let unsaved = journal.map_or_else(Vec::new, |journal| journal.unsaved_drops());
    let mut lifted = journal.map_or_else(Default::default, |journal| journal.unsaved_pickups());
    let mut items = foreground_projection_read(
        admission.root,
        || async {
            let read = async || {
                if synchronize_sculpture {
                    admission
                        .root
                        .read_item_loop_ground_after_sculpture(scope)
                        .await
                } else if refresh {
                    admission
                        .root
                        .observe_item_loop_ground_for_scope(scope)
                        .await
                } else {
                    admission.root.read_item_loop_ground_for_scope(scope).await
                }
            };
            use crate::durability::{DurabilityError, SqlxFailureClass};
            let result = read().await;
            if super::browse_field::PARK_ON_FENCE_CONTENTION
                .try_with(|()| ())
                .is_ok()
                && matches!(
                    result,
                    Err(DurabilityError::Database(
                        SqlxFailureClass::RetryableStatement
                    ))
                )
            {
                // A cancelled read has no effects. Retry the projection at the same command fence.
                read().await
            } else {
                result
            }
        },
        |error| retry_busy(refusal(error)),
    )
    .await?;
    // Taken before and after both: a pickup that is saved meanwhile is in one of the two lists,
    // also where the rows were read before its save. A later one ends the validity of this
    // picture, so the next one sees it.
    if let Some(journal) = journal {
        lifted.extend(journal.unsaved_pickups());
    }
    if let Some(merged) = live_ground::with_unsaved(&items, &unsaved, &lifted) {
        items = merged;
    }
    let (taken, seal_reset_at) = if let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    {
        foreground_projection_read(
            admission.root,
            || async {
                // Anchor the database's remaining time to this attempt before
                // building the overlay or waiting on the projection reply.
                let read_at = std::time::Instant::now();
                let (digest, epoch) = (base.digest(), admission.reset_epoch);
                let (root, most) = (admission.root, base.entry_count());
                let (taken, reset_in) = if refresh {
                    root.observe_map_item_mint_projection(world_id, channel_id, digest, epoch, most)
                        .await?
                } else {
                    root.read_map_item_mint_projection(world_id, channel_id, digest, epoch, most)
                        .await?
                };
                Ok((taken, reset_in.and_then(|delay| read_at.checked_add(delay))))
            },
            &mint_busy,
        )
        .await?
    } else {
        (Vec::new(), None)
    };
    let mut built = LoopGroundOverlay::build_with_native(
        base.clone(),
        scope,
        index,
        field_pin,
        items,
        admission
            .active_generation
            .and_then(|generation| generation.native_gameplay()),
    );
    built.seal_reset_at = seal_reset_at;
    built.drops_lost = drops_lost;
    let valid_source = |key| {
        map_sources::is_top_level(base, key)
            || admission
                .bundle_map()
                .is_some_and(|map| map.facts.captured_map_item(key).is_some())
    };
    if taken.iter().any(|(key, _)| !valid_source(*key)) {
        return None;
    }
    if taken.iter().any(|(_, retired_cask)| *retired_cask) {
        let runtime = admission.runtime.lock().await;
        if runtime.owner_fence().is_err()
            || runtime.binding().runtime_scope() != scope
            || runtime.binding().scope_generation().get() != field_pin.2
        {
            return None;
        }
        let map = admission.bundle_map()?;
        if map.overlay.base().digest() != base.digest() {
            return None;
        }
        for &(key, retired_cask) in &taken {
            if retired_cask {
                map_sources::hide_retired_cask(map, key)?;
            }
        }
    }
    built
        .taken_sources
        .extend(taken.iter().map(|(key, _)| *key));
    let roots: Vec<_> = taken
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| map_sources::is_top_level(base, *key))
        .collect();
    crate::map::overlay::pickup::rehide_taken_origins(&mut built.overlay, &roots).ok()?;
    let pending: Vec<_> = admission
        .states
        .loop_ground
        .state
        .lock()
        .ok()?
        .pending_origins
        .keys()
        .copied()
        .collect();
    if refresh {
        // An origin that is being written is shown as the stored rows have it, and the picture
        // serves live polls only, not a command. A write that lost its end is resolved first.
        if admission.states.loop_ground.has_uncertain_origins() {
            return None;
        }
        append_portals(admission, &mut built, index).await;
        return live_ground::install(admission, index, epoch, pending.is_empty(), built).await;
    }
    if pending.iter().any(|key| !valid_source(*key)) {
        return None;
    }
    built.taken_sources.extend(pending.iter().copied());
    let roots: Vec<_> = pending
        .into_iter()
        .filter(|key| map_sources::is_top_level(base, *key))
        .collect();
    crate::map::overlay::pickup::rehide_taken_origins(&mut built.overlay, &roots).ok()?;
    append_portals(admission, &mut built, index).await;
    let built = Arc::new(built);
    admission.states.loop_ground.store(epoch, &built);
    Some(built)
}

async fn append_portals(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    built: &mut LoopGroundOverlay,
    index: &ItemDefinitionIndex,
) {
    let runtime = admission.runtime.lock().await;
    super::echo_warden::append_portals(
        &mut built.overlay,
        &runtime,
        Some(index),
        admission.owner_now().get() / 1000,
    );
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static DREAMER_REPLAY_OFFERING_READ:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The loop item receipt of command 9's CommandRef. A session without an item fence has none.
pub(super) async fn committed_loop_move(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    match probe_loop_move_receipt(admission, command).await {
        Ok(replay) => replay,
        Err(busy) => {
            super::park_command(busy);
            super::ReceiptOutcome::ReceiptReadFailed(super::ReceiptReadFailure::Unavailable)
        }
    }
}

/// A busy checkout before the receipt verdict can park for a bounded retry.
pub(super) async fn probe_loop_move_receipt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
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
    let command = CommandRef::new(command.game_session_id, command_id);
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    let (replay, corpse, capture_claim, map_trigger) =
        match read_loop_move_receipt(admission, &budget, fence, command).await {
            Ok(super::ReceiptOutcome::Committed(receipt)) => receipt,
            Ok(super::ReceiptOutcome::NotIssued) => return Ok(super::ReceiptOutcome::not_issued()),
            Ok(super::ReceiptOutcome::ReceiptReadFailed(error)) => {
                return Ok(super::ReceiptOutcome::ReceiptReadFailed(error));
            }
            Ok(super::ReceiptOutcome::IssuedUnknown(pending)) => {
                return Ok(super::ReceiptOutcome::IssuedUnknown(pending));
            }
            Err(busy) => return Err(busy),
        };
    if replay == LoopMoveReplay::Moved {
        super::record_committed();
        admission
            .states
            .command_ingress
            .record_write(command, super::session_ingress::WriteState::Committed);
    }
    if let Some(claim) = capture_claim {
        if !capture_pickup::reconcile(admission, &claim).await {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        }
        return Ok(match replay {
            LoopMoveReplay::Moved => super::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
            ),
            _ => super::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
            ),
        });
    }
    // A committed Dreamer offering whose acknowledgement was lost publishes before the replay.
    if replay == LoopMoveReplay::Moved
        && (!ground_add::reconcile(admission, fence, command).await
            || !dreamer_ring::reconcile(admission, &budget, fence.character_id, command).await)
    {
        return Ok(
            crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ),
        );
    }
    if map_trigger
        && matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        )
        && admission.bundle_map().is_some()
    {
        let Ok(_permit) = admission.spell_lane_permit().await else {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        };
        if !parchment::publish(admission, fence).await {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        }
    }
    if let Some(item) = corpse {
        match retry_corpse_custody_publication(admission, &budget, fence, item).await {
            Ok(Some(())) => {}
            Ok(None) => super::operator_event("event=item_move_projection_failed stage=corpse"),
            Err(busy) => {
                super::park_command(busy);
                return Ok(
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                        crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                    ),
                );
            }
        }
    }
    Ok(match replay {
        LoopMoveReplay::Moved => super::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
        ),
        LoopMoveReplay::Conflicting => super::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
        ),
        LoopMoveReplay::Absent => super::ReceiptOutcome::not_issued(),
    })
}

async fn read_loop_move_receipt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    budget: &super::AdmissionRetryBudget<'_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<
    super::ReceiptOutcome<(LoopMoveReplay, Option<[u8; 16]>, Option<String>, bool)>,
    super::HolderBusy,
> {
    loop {
        match admission
            .root
            .read_item_loop_move_receipt_with_corpse(
                admission.character,
                fence.character_id,
                command,
            )
            .await
            .checkout_outcome()
        {
            super::CheckoutOutcome::Acquired((LoopMoveReplay::Absent, ..)) => {
                return Ok(super::ReceiptOutcome::not_issued());
            }
            super::CheckoutOutcome::Acquired(receipt) => {
                return Ok(super::ReceiptOutcome::Committed(receipt));
            }
            super::CheckoutOutcome::Busy(_)
                if budget
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await => {}
            super::CheckoutOutcome::Busy(busy) => return Err(busy),
            super::CheckoutOutcome::Failed(error)
                if retryable_move_error(&error) && budget.retries_changed_snapshot().await => {}
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Ok(
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                        crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                    ),
                );
            }
        }
    }
}

async fn retry_corpse_custody_publication(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    budget: &super::AdmissionRetryBudget<'_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
) -> Result<Option<()>, super::HolderBusy> {
    loop {
        let result = match admission.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(_permit) => {
                super::without_holder_wait(publish_current_corpse_custody(admission, fence, item))
                    .await
            }
            super::CheckoutOutcome::Busy(busy) => Err(busy),
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Ok(None);
            }
        };
        match result {
            Err(_)
                if budget
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await => {}
            result => return result,
        }
    }
}

/// Reconcile under the item lane. A later command may have changed custody
/// since this receipt committed, so project only the current scoped Ground row.
async fn publish_current_corpse_custody(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
) -> Result<Option<()>, super::HolderBusy> {
    let schedule = match admission
        .root
        .checkout_corpse_schedule_page(admission.character, fence.runtime_scope, Some(item))
        .await
        .checkout_outcome()
    {
        super::CheckoutOutcome::Acquired(schedule) => schedule,
        super::CheckoutOutcome::Busy(busy) => return Err(busy),
        super::CheckoutOutcome::Failed(error) => {
            crate::gameplay_transport::operator_event(&format!(
                "event=holder_checkout_failed error={error:?}"
            ));
            return Ok(None);
        }
    };
    Ok(project_current_corpse_custody(admission, fence, item, schedule).await)
}

async fn project_current_corpse_custody(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
    schedule: crate::durability::item_decay_retire::CorpseDecaySchedule,
) -> Option<()> {
    let current = schedule
        .corpses
        .iter()
        .find(|corpse| corpse.corpse_item_instance_id == item);
    let mut runtime = admission.runtime.lock().await;
    if runtime.binding().runtime_scope() != fence.runtime_scope
        || runtime.owner_fence().ok()?.generation() != fence.scope_ownership_generation
    {
        return None;
    }
    match current {
        Some(corpse) => {
            runtime
                .refresh_corpse_item(
                    item,
                    &corpse.definition.family,
                    &corpse.definition.production_key,
                    &corpse.definition.revision_ref,
                )
                .ok()?;
            if corpse.loop_ground_spatial_position.is_some() {
                runtime
                    .relocate_corpse_item(item, corpse.relocated_position()?)
                    .ok()?;
            }
        }
        None => runtime.set_corpse_item_ground_position(item, None).ok()?,
    }
    admission.states.loop_ground.invalidate();
    Some(())
}

/// The 10-byte Ground cell codec of the item owner (x i32 BE, y i32 BE, floor i16 BE).
fn ground_cell(x: i32, y: i32, floor: i16) -> Vec<u8> {
    let mut cell = Vec::with_capacity(10);
    cell.extend_from_slice(&x.to_be_bytes());
    cell.extend_from_slice(&y.to_be_bytes());
    cell.extend_from_slice(&floor.to_be_bytes());
    cell
}

/// Same floor and Chebyshev distance <= 1 in the native frame.
fn in_reach(actor: (i32, i32, i16), cell: (i32, i32, i16)) -> bool {
    oteryn_gameplay_items::reach::within_reach(
        (actor.0, actor.1, i32::from(actor.2)),
        (cell.0, cell.1, i32::from(cell.2)),
    )
}

fn sha256_revision(digest: [u8; 32]) -> String {
    let mut revision = String::with_capacity(71);
    revision.push_str("sha256:");
    for byte in digest {
        revision.push_str(&format!("{byte:02x}"));
    }
    revision
}
