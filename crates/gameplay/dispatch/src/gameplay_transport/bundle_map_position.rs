//! Domain-17 composition under the booted reset epoch.
use super::*;

/// MAP-CUTOVER-1b: domain 17 of the bundle World `movement_cells` carry, at `actor`'s current
/// position in `runtime`; `None` on a fixture World or when the actor has no current position.
/// This compatibility helper supplies epoch zero; production observes the boot-read active epoch.
#[cfg(test)]
pub(super) fn bundle_world_map(
    runtime: &mut ChannelRuntimeV1,
    movement_cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    view: &mut world_map::SessionMapView,
    items: &mut item_view::SessionItemView,
) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
    let at = bundle_map_position(runtime, movement_cells, actor)?;
    Some(at.update(view, items, None, 0, &[]))
}

/// What domain 17 needs from the Channel runtime: the bundle map, the actor's native position
/// and the content generation. It is read under the runtime lock; the view update that composes
/// and encodes the window runs after the lock is released (§1.4).
pub(super) struct BundleMapPosition<'a> {
    pub(super) map: &'a crate::map::boot::BundleMap,
    pub(super) at: ActorPosition,
    pub(super) content_generation: [u8; 32],
}

impl BundleMapPosition<'_> {
    /// The view update over the bundle map and, when given, the Channel's loop Ground items
    /// (ITEM-LOOP-1).
    fn update(
        &self,
        view: &mut world_map::SessionMapView,
        items: &mut item_view::SessionItemView,
        ground: Option<&loop_move::LoopGroundOverlay>,
        reset_epoch: u64,
        training_targets: &[std::num::NonZeroU32],
    ) -> Result<Option<world_map::MapUpdate>, world_map::MapViewError> {
        // MAP-DOOR-1 (Codex 4239177726): one read of every door's state, so each door's
        // appearance and object revision in this update agree.
        let facts = self.map.facts.pinned();
        match ground {
            Some(ground) => {
                let facts = ground.facts(&facts);
                let source = world_map::MapViewSource {
                    overlay: ground.overlay(),
                    facts: &facts,
                    content_generation: self.content_generation,
                    reset_epoch,
                };
                view.update_with_training_targets(items, &source, self.at, training_targets)
            }
            None => {
                let source = world_map::MapViewSource {
                    overlay: &self.map.overlay,
                    facts: &facts,
                    content_generation: self.content_generation,
                    reset_epoch,
                };
                view.update(items, &source, self.at)
            }
        }
    }
}

/// The bundle map and `actor`'s current native position in `runtime`; `None` on a fixture World
/// or when the actor has no current position.
pub(super) fn bundle_map_position<'a>(
    runtime: &mut ChannelRuntimeV1,
    movement_cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
) -> Option<BundleMapPosition<'a>> {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        movement_cells.index()
    else {
        return None;
    };
    let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
    if snapshot.context() != runtime.pinned_movement_context() {
        return None;
    }
    let position = snapshot.position();
    Some(BundleMapPosition {
        map: index.map(),
        at: ActorPosition {
            x: position.x,
            y: position.y,
            floor: position.floor.checked_neg()?,
        },
        content_generation: runtime.content_pin().client_artifact_digest(),
    })
}

pub(super) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    view: &mut world_map::SessionMapView,
    items: &mut item_view::SessionItemView,
) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
    let scope = admission.runtime.lock().await.binding().runtime_scope();
    let bundle = admission.bundle_map()?.overlay.base().digest();
    // Initial snapshots (admission, resume) are never deferred: they wait for the holder
    // within the session's recovery window, then fail closed as an unserved map. Only a
    // live poll that keeps its sent cursors may report "unchanged" and try again later.
    let initial = view.awaiting_snapshot();
    // A live poll shows what memory has. It takes no lane and asks the database nothing.
    if !initial && let Some(update) = observe_from_memory(admission, actor, view, items).await {
        return Some(update);
    }
    match loop_move::map_pickup::reconcile_ground_origins(admission, scope, bundle).await {
        Ok(reconciled) => reconciled?,
        Err(busy) => {
            super::park_command(busy);
            return if initial { None } else { Some(Ok(None)) };
        }
    }
    let retry = if initial {
        AdmissionRetryBudget::for_initial_read(admission.root)
    } else {
        AdmissionRetryBudget::for_command(admission.root)
    };
    loop {
        let attempt =
            without_holder_wait(async { Ok(observe_in_lane(admission, actor, view, items).await) })
                .await;
        match attempt {
            Ok(update) => return update,
            // The attempt has released the Channel lane; queue for the holder.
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

/// The update of a live poll from the Ground as memory has it. `None` when the background does
/// not keep the Ground of this pin, or the actor has no place on the map: the lane decides then.
async fn observe_from_memory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    view: &mut world_map::SessionMapView,
    items: &mut item_view::SessionItemView,
) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
    if !admission.states.loop_ground.is_kept() {
        return None;
    }
    let (at, index) = {
        let mut runtime = admission.runtime.lock().await;
        let index = item_ref_admission::pinned_index(&runtime, admission.active_generation)?;
        (
            bundle_map_position(&mut runtime, admission.movement_cells(), actor)?,
            index,
        )
    };
    let ground =
        loop_move::live_ground::live_ground(admission, at.map.overlay.base(), index).await?;
    let training_targets = training_targets(admission, view, index);
    Some(at.update(
        view,
        items,
        Some(&ground),
        admission.reset_epoch,
        &training_targets,
    ))
}

/// The definitions that `view` marks as training targets.
fn training_targets(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    view: &world_map::SessionMapView,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> Vec<std::num::NonZeroU32> {
    if !view.training_targets_enabled() {
        return Vec::new();
    }
    admission
        .states
        .training
        .config
        .as_deref()
        .filter(|rates| rates.enabled)
        .map(|rates| {
            rates
                .statues
                .keys()
                .chain(rates.dummies.keys())
                .filter_map(|key| index.definition_ref("Item", key, index.revision(key)?))
                .collect()
        })
        .unwrap_or_default()
}

async fn observe_in_lane(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    view: &mut world_map::SessionMapView,
    items: &mut item_view::SessionItemView,
) -> Option<Result<Option<world_map::MapUpdate>, world_map::MapViewError>> {
    // The view reads the same Ground owner as field casts, retirement and
    // expiry. Resolve an uncertain writer and serialize cache rebuilds before
    // borrowing runtime or issuing the bounded durable read.
    let permit = match Box::pin(admission.queued_spell_lane()).await {
        Ok(permit) => permit,
        Err(error) => {
            // A lane step refused by a busy holder changed nothing: `observe` retries it
            // or keeps the sent cursors, and never reports the map as unserved.
            if let Some(busy) = super::checkout_outcome(&error) {
                super::flag_busy(busy);
            }
            return None;
        }
    };
    let (at, index) = {
        let mut runtime = admission.runtime.lock().await;
        let index = item_ref_admission::pinned_index(&runtime, admission.active_generation)?;
        (
            bundle_map_position(&mut runtime, admission.movement_cells(), actor)?,
            index,
        )
    };
    // ITEM-LOOP-1: the dropped items, read after the runtime lock is released.
    // A busy holder also marks the enclosing attempt, which `observe` retries.
    let ground = match loop_move::poll_ground_in_lane(
        admission,
        &permit,
        at.map.overlay.base(),
        index,
    )
    .await
    {
        Ok(ground) => ground,
        Err(loop_move::LaneGroundError::HolderBusy(busy)) => {
            // The Ground read's nested holder scope consumed its busy signal.
            // Report it to the outer attempt so it queues after the lane drops.
            super::flag_busy(busy);
            return None;
        }
        Err(loop_move::LaneGroundError::Unavailable) => return None,
    };
    let training_targets = training_targets(admission, view, index);
    Some(at.update(
        view,
        items,
        Some(&ground),
        admission.reset_epoch,
        &training_targets,
    ))
}
