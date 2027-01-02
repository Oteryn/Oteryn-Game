//! MAP-PICKUP-1: command 9 joins the existing exact eligibility, map MINT and item loop owners.
//! Ground drops compose MINT and move in one transaction. Container pickups can resume
//! an existing MINT receipt for the exact command under the same spell permit.

use super::*;

#[path = "loop_map_food.rs"]
pub mod food;
use crate::durability::item_loop_move::MapItemLoopDropError;
use crate::durability::map_item_mint::{
    FlatMapCrateProof, MapItemMintError, MapItemMintOutcome, MapItemMintRequest,
    plan_map_item_mint_request,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::map::overlay::pickup::{self, MintResolution};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::map_pickup::UncertainOrigin;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STEP_DOOR_ITEM_MOVED:
        std::cell::RefCell<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
    /// Parks one map pickup between its committed MINT and the Ground reread.
    pub static AFTER_MAP_MINT:
        std::cell::RefCell<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
    pub static EXPIRE_MAP_PICKUP_AFTER_MINT: ();
    pub static MAP_MINT_ACK_LOST:
        std::cell::RefCell<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
    pub static MAP_MINT_ROLLBACK: ();
    pub static MAP_MINT_RECEIPT_BUSY:
        std::sync::Arc<tokio::sync::Notify>;
}

pub async fn move_map_item(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    permit: &SpellLanePermit,
    source: Option<(
        SourceItemOrigin,
        &std::sync::atomic::AtomicBool,
        super::super::session_ingress::pending_use::MapPickupReply,
    )>,
) -> LoopMoveResult {
    let source_origin = source.map(|(origin, _, _)| origin);
    // Doorway relocations use a synthetic command. Their receipts belong to movement.
    let tracks_command = !matches!(source_origin, Some(SourceItemOrigin::Door { .. }));
    let door_origin = source_origin.map(SourceItemOrigin::tile);
    let ground_cache = &admission.states.loop_ground;
    let refused = LoopMoveResult::Refused;
    let stale = refused(LoopMoveRefusal::Stale);
    let Some(fence) = command.item_fence else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    // The caller already holds the lane permit: runtime, then spell state, then no guards
    // across durable IO (SPELL-LOCK-2 §1.2), exactly as the instance move.
    let (native, index, at, placement_context) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        let native = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        );
        let index = pinned_index(&runtime, admission.active_generation);
        let placement_context = runtime.content_pin().frame_binding_digest();
        let at = super::super::bundle_map_position::bundle_map_position(
            &mut runtime,
            &admission.movement_cells,
            actor,
        );
        (native, index, at, placement_context)
    };
    let Some(native) = native else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let (Some(index), Some(at)) = (index, at) else {
        return refused(LoopMoveRefusal::NotSupported);
    };
    let actor_at = (at.at.x, at.at.y, at.at.floor);
    let mut teleport_hops = None;
    let destination = match request.target {
        LoopTarget::MainBackpack => LoopDestination::MainBackpack,
        LoopTarget::Container(ItemKey::Instance(id)) => LoopDestination::Container(id),
        LoopTarget::Ground(to) => {
            let base = at.map.overlay.base();
            let cell = match source_origin {
                Some(origin) => origin.drop_cell(base, to),
                None => {
                    ground_teleport::drop_position(base, &admission.movement_cells, actor_at, to)
                        .map(|hops| {
                            teleport_hops = hops;
                            ground_cell(to.x, to.y, to.floor)
                        })
                }
            };
            let spatial_position = match cell {
                Ok(cell) => cell,
                Err(result) => return result,
            };
            LoopDestination::Ground(LoopGround {
                spatial_position,
                map_revision: map_revision(at.map.overlay.base()),
                content_revision: sha256_revision(native.source_digest()),
                placement_context: placement_context.to_vec(),
            })
        }
        _ => return refused(LoopMoveRefusal::NotSupported),
    };
    let base = at.map.overlay.base();
    let PreparedMapItemMint {
        placement_key,
        pos,
        ordinal,
        nested,
        historical_fixture,
        mint,
    } = match prepare_map_item_mint(
        at.map,
        native,
        index,
        request,
        CommandRef::new(command.game_session_id, command_id),
        admission.reset_epoch,
        door_origin,
        &destination,
    ) {
        Ok(prepared) => prepared,
        Err(result) => return result,
    };
    if tracks_command {
        // The MINT or atomic map drop can commit before the writer sees a receipt.
        admission.host.mark_item_mutation(
            mint.command,
            super::super::session_ingress::ItemMutationReceipt::MapPickup {
                mint: mint.clone(),
                reply: source.map(|(_, _, reply)| reply).unwrap_or(
                    super::super::session_ingress::pending_use::MapPickupReply::ItemMove,
                ),
            },
        );
    }
    let seal = placement_key == oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT;
    let source_text = oteryn_gameplay_items::map_pickup::written_item(
        placement_key,
        &mint.item.definition.production_key,
    )
    .then(|| at.map.facts.base_text(placement_key))
    .flatten();
    // Redispatch classifies the durable MINT before any fallible preflight or Ground read.
    // Once committed, this command must resume that write rather than be terminalized as a
    // precommit rejection because a later read happens to fail.
    let committed_mint = match admission
        .root
        .checkout_bound_map_item_mint_receipt(admission.character, &fence, &mint)
        .await
        .checkout_outcome()
    {
        super::super::CheckoutOutcome::Acquired(receipt) => {
            if tracks_command && receipt.is_some() {
                // The MINT alone only proves materialization. Custody still needs its receipt.
                super::super::record_unresolved();
            }
            receipt
        }
        super::super::CheckoutOutcome::Busy(busy) => return LoopMoveResult::HolderBusy(busy),
        super::super::CheckoutOutcome::Failed(error) => return first_mint_probe_error(error),
    };
    if historical_fixture && committed_mint.is_none() {
        return refused(LoopMoveRefusal::Stale);
    }
    let ground = match loop_ground_in_lane(admission, permit, base, index).await {
        Ok(ground) => ground,
        Err(LaneGroundError::HolderBusy(busy)) => return LoopMoveResult::HolderBusy(busy),
        Err(LaneGroundError::Unavailable) => return LoopMoveResult::Retry,
    };
    if let (LoopTarget::Ground(to), None, None) = (request.target, source_origin, &committed_mint)
        && tile_is_full(ground.overlay(), &ground.facts(&at.map.facts), to)
    {
        return refused(LoopMoveRefusal::Blocked);
    }
    if let Some(node) = &nested {
        let mut ancestor = node.parent;
        loop {
            if ground.taken_sources.contains(&ancestor) {
                return stale;
            }
            let Some(parent) = at.map.facts.captured_map_item(ancestor) else {
                break;
            };
            ancestor = parent.parent;
        }
    }
    let hidden = ground.taken_sources.contains(&placement_key)
        || ground
            .overlay()
            .tile(pos)
            .is_some_and(|tile| tile.is_hidden(ordinal));
    // A crash-retry is the sole exception to the hidden-origin gate. This probe writes nothing.
    if hidden && committed_mint.is_none() {
        match admission
            .root
            .checkout_bound_map_item_mint_receipt(admission.character, &fence, &mint)
            .await
            .checkout_outcome()
        {
            super::super::CheckoutOutcome::Acquired(Some(_)) => {
                if tracks_command {
                    super::super::record_unresolved();
                }
            }
            super::super::CheckoutOutcome::Acquired(None) => {
                // A prior unknown attempt may have reserved but not committed its MINT.
                // Only that pending command may reconcile it; other commands remain stale.
                let Ok(state) = ground_cache.state.lock() else {
                    return LoopMoveResult::Unknown;
                };
                if state.pending_origins.get(&placement_key) != Some(&mint.command) {
                    return stale;
                }
            }
            super::super::CheckoutOutcome::Busy(busy) => return LoopMoveResult::HolderBusy(busy),
            super::super::CheckoutOutcome::Failed(error) => return precommit_mint_error(error),
        }
    }
    let player = match (
        u16::try_from(at.at.x),
        u16::try_from(at.at.y),
        i8::try_from(at.at.floor),
    ) {
        (Ok(x), Ok(y), Ok(floor)) => TilePos { x, y, floor },
        _ => return LoopMoveResult::TooFar,
    };
    // A qualified source consequence reaches from its proven scripted origin,
    // including authored scene cells and a step-out followed by teleport.
    if !pickup::within_reach(door_origin.unwrap_or(player), pos) {
        return LoopMoveResult::TooFar;
    }
    if let (LoopTarget::Ground(to), None, None) = (request.target, source_origin, &committed_mint) {
        let definition = &mint.item.definition;
        if is_heavy(native, &definition.production_key, &definition.revision_ref)
            && !within_heavy_throw(actor_at, to)
        {
            return LoopMoveResult::TooFar;
        }
        let from = (i32::from(pos.x), i32::from(pos.y), i16::from(pos.floor));
        if !throw_clear(&ground, at.map, from, to) {
            return refused(LoopMoveRefusal::Blocked);
        }
    }
    let weights = NativeItemWeights(native).for_pickup(&admission.0, fence.game_session_id);
    if committed_mint.is_none() {
        match admission
            .root
            .preflight_map_item_loop_pickup(
                permit,
                admission.character,
                admission.holder,
                &fence,
                &weights,
                &mint,
                &destination,
            )
            .await
        {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => return refused(reason),
            // The preflight's holder checkout was refused before the MINT: queue in the FIFO.
            Err(error) => {
                if let Some(busy) = super::super::checkout_outcome(&error) {
                    return LoopMoveResult::HolderBusy(busy);
                }
                return if retryable_move_error(&error) {
                    LoopMoveResult::Retry
                } else {
                    LoopMoveResult::Unknown
                };
            }
        }
    }
    // Use the existing overlay budget admission against every currently hidden origin.
    let mut overlay = ChannelOverlay::new(base.clone(), admission.world_id, admission.channel_id);
    let taken: Vec<_> = ground
        .overlay()
        .tiles()
        .flat_map(|(pos, tile)| {
            (0..64)
                .filter(move |ordinal| tile.is_hidden(*ordinal))
                .filter_map(move |ordinal| view::placement_key(pos, ordinal))
        })
        .collect();
    if pickup::rehide_taken_origins(&mut overlay, &taken).is_err() {
        return LoopMoveResult::Unknown;
    }
    if nested.is_none()
        && !hidden
        && pickup::hide_origin_at_freeze(&mut overlay, placement_key).is_err()
    {
        return refused(LoopMoveRefusal::NoRoom);
    }
    let mut candidate = match admission
        .root
        .freeze_map_item_mint(admission.character, admission.holder, fence, mint)
        .await
    {
        Ok(candidate) => candidate,
        Err(error) => {
            // Freezing can reserve identities but cannot commit the MINT.
            return precommit_mint_error(error);
        }
    };
    pending_origin(
        ground_cache,
        placement_key,
        Some(candidate.request().command),
    );
    let mut attempt = GroundMintAttempt {
        cache: ground_cache,
        origin: Some(Arc::new(UncertainOrigin {
            fence,
            mint: candidate.request().clone(),
        })),
    };
    let basin_target = match request.target {
        LoopTarget::Ground(to)
            if teleport_hops.is_none()
                && (to.x, to.y, to.floor)
                    != (i32::from(pos.x), i32::from(pos.y), i16::from(pos.floor)) =>
        {
            ground_add::rule_at(to).map(|_| to)
        }
        _ => None,
    };
    if let LoopTarget::Ground(entry) = request.target
        && source_text.is_none()
        && basin_target.is_none()
    {
        let proof = ground_teleport::GroundDropProof {
            actor,
            fence,
            origin: actor_at,
            entry,
            hops: teleport_hops.as_deref(),
            script: source_origin,
            control_lost: source.map(|(_, lost, _)| lost),
            source: Some(ground_teleport::DropSource {
                from: (i32::from(pos.x), i32::from(pos.y), i16::from(pos.floor)),
                scene: &ground,
                floor_only_corpse: false,
            }),
            bundle: base.digest(),
            frame: placement_context,
        };
        let hops: Vec<_> = proof
            .hops
            .unwrap_or_default()
            .iter()
            .map(|at| ground_cell(at.x, at.y, at.floor))
            .collect();
        let pickup = LoopMoveRequest {
            item: *candidate.item_instance_id(),
            count: None,
            pickup_cell: Some(ground_cell(
                i32::from(pos.x),
                i32::from(pos.y),
                i16::from(pos.floor),
            )),
            destination,
        };
        let weights = NativeItemWeights(native).for_pickup(&admission.0, fence.game_session_id);
        let current = || proof.current(admission);
        let commit = admission.root.commit_map_item_loop_drop(
            permit,
            admission.character,
            admission.holder,
            &fence,
            &weights,
            &mut candidate,
            pickup,
            request.slot,
            &hops,
            &current,
        );
        #[cfg(not(any(test, feature = "test-support")))]
        let result = commit.await;
        #[cfg(any(test, feature = "test-support"))]
        let result = if MAP_MINT_ROLLBACK.try_with(|()| ()).is_ok() {
            crate::durability::item_loop_move::with_map_item_loop_drop_commit_transport_loss(commit)
                .await
        } else {
            commit.await
        };
        #[cfg(any(test, feature = "test-support"))]
        let result = if (result.is_ok()
            || matches!(&result, Err(MapItemLoopDropError::CommitUncertain(_))))
            && let Ok(Some(barrier)) = MAP_MINT_ACK_LOST.try_with(std::cell::RefCell::take)
        {
            barrier.0.notify_one();
            barrier.1.notified().await;
            Err(MapItemLoopDropError::CommitUncertain(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            ))
        } else {
            result
        };
        let result = match result {
            Err(MapItemLoopDropError::CommitUncertain(_)) => {
                if tracks_command {
                    super::super::record_unresolved();
                }
                return LoopMoveResult::Unknown;
            }
            Err(MapItemLoopDropError::NotCommitted(error)) => Err(error),
            Ok(outcome) => Ok(outcome),
        };
        attempt.origin = None;
        pending_origin(ground_cache, placement_key, None);
        return match result {
            Ok(Ok(_)) => {
                if tracks_command {
                    super::super::record_committed();
                }
                admission
                    .states
                    .attack
                    .lock()
                    .await
                    .forget_weapon(actor, command.game_session_id);
                #[cfg(any(test, feature = "test-support"))]
                if matches!(source_origin, Some(SourceItemOrigin::Door { .. }))
                    && let Ok(Some(barrier)) =
                        STEP_DOOR_ITEM_MOVED.try_with(std::cell::RefCell::take)
                {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                LoopMoveResult::Committed
            }
            Ok(Err(reason)) => refused(reason),
            Err(error) => precommit_mint_error(error),
        };
    }
    let committed = if let Some(minted) = committed_mint {
        super::super::CheckoutOutcome::Acquired(Some(minted))
    } else if hidden {
        admission
            .root
            .checkout_map_item_mint_receipt(admission.character, &mut candidate)
            .await
            .checkout_outcome()
    } else {
        let commit = admission.root.commit_map_item_mint_with_source_text(
            permit,
            admission.character,
            admission.holder,
            fence,
            &mut candidate,
            source_text,
        );
        #[cfg(not(any(test, feature = "test-support")))]
        let result = commit.await;
        #[cfg(any(test, feature = "test-support"))]
        let result = if MAP_MINT_ROLLBACK.try_with(|()| ()).is_ok() {
            crate::durability::map_item_mint::with_map_item_mint_commit_transport_loss(commit).await
        } else {
            commit.await
        };
        #[cfg(any(test, feature = "test-support"))]
        let result = if (result.is_ok()
            || matches!(
                &result,
                Err(MapItemMintError::Unavailable(
                    crate::durability::DurabilityError::CommitOutcomeUnknown
                ))
            ))
            && let Ok(Some(barrier)) = MAP_MINT_ACK_LOST.try_with(std::cell::RefCell::take)
        {
            barrier.0.notify_one();
            barrier.1.notified().await;
            result.and(Err(MapItemMintError::Unavailable(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            )))
        } else {
            result
        };
        match result {
            Ok(
                MapItemMintOutcome::Committed(minted)
                | MapItemMintOutcome::AlreadyCommitted(minted),
            ) => super::super::CheckoutOutcome::Acquired(Some(minted)),
            Err(MapItemMintError::Unavailable(error))
                if super::super::checkout_outcome(&error).is_some() =>
            {
                attempt.origin = None;
                let _ = pickup::settle_origin(
                    &mut overlay,
                    placement_key,
                    MintResolution::ProvenNotCommitted,
                );
                pending_origin(ground_cache, placement_key, None);
                if let Some(busy) = super::super::checkout_outcome(&error) {
                    return LoopMoveResult::HolderBusy(busy);
                }
                return LoopMoveResult::Unknown;
            }
            Err(MapItemMintError::Unavailable(
                crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout,
            )) => super::super::CheckoutOutcome::Acquired(None),
            // The read-only cause lookup proves absence without another write
            // to charge the candidate's work budget after the lost COMMIT.
            Err(MapItemMintError::Unavailable(_)) => {
                let receipt = admission
                    .root
                    .checkout_bound_map_item_mint_receipt(
                        admission.character,
                        &fence,
                        candidate.request(),
                    )
                    .await
                    .checkout_outcome();
                if !matches!(receipt, super::super::CheckoutOutcome::Acquired(None)) {
                    super::super::record_unresolved();
                }
                receipt
            }
            Err(
                error @ (MapItemMintError::InvalidInput
                | MapItemMintError::AuthorityRejected
                | MapItemMintError::Refused(_)
                | MapItemMintError::ConflictingCause
                | MapItemMintError::ConflictingCandidate),
            ) => {
                attempt.origin = None;
                // A semantic refusal proves this attempt did not MINT. A durable receipt
                // belonging to another command is still re-hidden by the invalidated reader.
                let _ = pickup::settle_origin(
                    &mut overlay,
                    placement_key,
                    MintResolution::ProvenNotCommitted,
                );
                pending_origin(ground_cache, placement_key, None);
                return mint_error(error);
            }
            Err(error @ MapItemMintError::CapacityExceeded) => {
                super::super::CheckoutOutcome::Failed(error)
            }
        }
    };
    let minted = match committed {
        super::super::CheckoutOutcome::Acquired(Some(minted)) => {
            attempt.origin = None;
            // The requested pickup is outstanding until the Ground-to-container move commits.
            super::super::record_unresolved();
            let _ = pickup::settle_origin(
                &mut overlay,
                placement_key,
                MintResolution::Committed(&minted),
            );
            pending_origin(ground_cache, placement_key, None);
            minted
        }
        super::super::CheckoutOutcome::Acquired(None) => {
            attempt.origin = None;
            let _ = pickup::settle_origin(
                &mut overlay,
                placement_key,
                MintResolution::ProvenNotCommitted,
            );
            pending_origin(ground_cache, placement_key, None);
            // Confirmed absence settles the command even if a previous poll
            // recorded MINT issuance before losing its response.
            super::super::record_committed();
            return refused(LoopMoveRefusal::Rejected);
        }
        super::super::CheckoutOutcome::Busy(busy) => {
            #[cfg(any(test, feature = "test-support"))]
            let _ = MAP_MINT_RECEIPT_BUSY.try_with(|busy| busy.notify_one());
            let _ = pickup::settle_origin(&mut overlay, placement_key, MintResolution::Unknown);
            return LoopMoveResult::HolderBusy(busy);
        }
        super::super::CheckoutOutcome::Failed(error) => {
            let _ = pickup::settle_origin(&mut overlay, placement_key, MintResolution::Unknown);
            return mint_error(error);
        }
    };
    #[cfg(any(test, feature = "test-support"))]
    if placement_key == oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT
        && admission
            .states
            .loop_ground
            .interrupt_after_parchment_mint
            .swap(false, std::sync::atomic::Ordering::AcqRel)
    {
        return LoopMoveResult::Unknown;
    }
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(Some(barrier)) = AFTER_MAP_MINT.try_with(std::cell::RefCell::take) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    #[cfg(any(test, feature = "test-support"))]
    if EXPIRE_MAP_PICKUP_AFTER_MINT.try_with(|()| ()).is_ok() {
        tokio::time::sleep_until(super::super::item_command_retry_deadline()).await;
        return LoopMoveResult::Retry;
    }
    // The invalidated read proves this exact instance is still on its own tile, even on retry.
    // A busy holder after MINT is retried whole by the command: the same command id replays
    // the committed MINT from its receipt and continues to the pickup, minting nothing new.
    // A conflicting Ground read must leave time to return the holder for the next retry.
    let ground = match admission
        .root
        .with_periodic_lock_budget(loop_ground_in_lane(admission, permit, base, index))
        .await
    {
        Ok(ground) => ground,
        Err(LaneGroundError::HolderBusy(busy)) => return LoopMoveResult::HolderBusy(busy),
        Err(LaneGroundError::Unavailable) => return LoopMoveResult::Retry,
    };
    if ground
        .ground_entry(&minted.item_instance_id)
        .map(|(at, _)| at)
        != Some(pos)
    {
        return stale;
    }
    let pickup = LoopMoveRequest {
        item: minted.item_instance_id,
        count: None,
        pickup_cell: Some(ground_cell(
            i32::from(pos.x),
            i32::from(pos.y),
            i16::from(pos.floor),
        )),
        destination,
    };
    // Capability 510: the picked-up entry takes the requested container slot.
    let command_ref = candidate.request().command;
    let offering = match basin_target {
        Some(to) => {
            ground_add::commit(admission, permit, fence, command_ref, &weights, &pickup, to).await
        }
        None => None,
    };
    let result = match offering {
        Some(receipt) => receipt,
        None => match request.slot {
            Some(slot) => {
                admission
                    .root
                    .commit_item_loop_move_to_slot(
                        permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        candidate.request().command,
                        &weights,
                        pickup,
                        slot,
                    )
                    .await
            }
            None => {
                admission
                    .root
                    .commit_item_loop_move(
                        permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        candidate.request().command,
                        &weights,
                        pickup,
                    )
                    .await
            }
        },
    };
    if matches!(result, Ok(Ok(_))) {
        super::super::record_committed();
    }
    ground_cache.invalidate();
    admission
        .states
        .attack
        .lock()
        .await
        .forget_weapon(actor, command.game_session_id);
    if seal && matches!(result, Ok(Ok(_))) && !parchment::publish(admission, fence).await {
        return LoopMoveResult::Unknown;
    }
    match result {
        Ok(Ok(_)) => LoopMoveResult::Committed,
        Ok(Err(reason)) => refused(reason),
        // The holder was never checked out, so the pickup wrote nothing; the command replays.
        Err(error) => super::super::checkout_outcome(&error)
            .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy),
    }
}
pub struct PreparedMapItemMint {
    placement_key: u64,
    pos: TilePos,
    ordinal: u8,
    nested: Option<crate::map::facts::CapturedMapItem>,
    // A fixed reward fixture can only finish the transfer of an exact pre-upgrade mint.
    pub historical_fixture: bool,
    pub mint: MapItemMintRequest,
}

#[allow(
    clippy::too_many_arguments,
    reason = "the bundle, definition and command all bind the exact source item"
)]
pub fn prepare_map_item_mint(
    map: &crate::map::boot::BundleMap,
    native: &crate::content::native_gameplay::NativeGameplayState,
    index: &ItemDefinitionIndex,
    request: LoopMove,
    command: CommandRef,
    active_reset_epoch: u64,
    door_origin: Option<TilePos>,
    destination: &LoopDestination,
) -> Result<PreparedMapItemMint, LoopMoveResult> {
    let refused = LoopMoveResult::Refused;
    let stale = refused(LoopMoveRefusal::Stale);
    let ItemKey::MapBase {
        bundle_digest,
        placement_key,
        reset_epoch,
    } = request.item
    else {
        return Err(refused(LoopMoveRefusal::NotSupported));
    };
    let base = map.overlay.base();
    // Only boot's durable active epoch may name this physical map generation.
    if bundle_digest != base.digest() || reset_epoch != active_reset_epoch {
        return Err(stale);
    }
    let Some((pos, ordinal)) = view::placement_of(placement_key) else {
        return Err(stale);
    };
    if door_origin.is_some_and(|origin| origin != pos) {
        return Err(stale);
    }
    let Some(tile) = base.tile(pos.x, pos.y, pos.floor) else {
        return Err(stale);
    };
    let nested = map.facts.captured_map_item(placement_key);
    let (reference, quantity, key_number, historical_fixture) = if let Some(node) = &nested {
        let attrs = &node.attrs;
        if map.facts.house_id(pos).is_some()
            || !node.facts.pickupable
            || !node.children.is_empty()
            || attrs.unique.is_some()
            || attrs.door.is_some()
            || attrs.depot.is_some()
            || attrs.teleport.is_some()
            || attrs.text.is_some()
            || attrs.description.is_some()
            || attrs.charges.is_some()
        {
            return Err(stale);
        }
        let MapDefinition::Item(reference) = node.facts.definition else {
            return Err(stale);
        };
        (reference, node.facts.count, attrs.action, false)
    } else {
        let Some(id) = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))
            .map(|(id, _)| *id)
        else {
            return Err(stale);
        };
        let Some(EntryFacts {
            definition: MapDefinition::Item(reference),
            bound,
            ..
        }) = map.facts.base_entry(pos, ordinal, id)
        else {
            return Err(stale);
        };
        let Some(definition) =
            crate::gameplay_transport::item_look::typed_definition(index, reference)
        else {
            return Err(stale);
        };
        if let Some(number) = map.facts.loose_source_key(placement_key) {
            (reference, 1, Some(number), false)
        } else {
            let entry = map.facts.pickup_entry(pos, ordinal, id).or_else(|reason| {
                if matches!(destination, LoopDestination::Ground(_)) {
                    map.facts.flat_ground_push_entry(
                        pos,
                        ordinal,
                        id,
                        tile.depths(),
                        &definition.production_key,
                    )
                } else {
                    Err(reason)
                }
            });
            match entry {
                Ok(entry) => (reference, entry.quantity, None, false),
                // Assembly removed the binding only after checking the complete
                // source attributes. Ordinary pickup still refuses text.
                Err(pickup::Ineligible::Text)
                    if !bound
                        && door_origin.is_none()
                        && !matches!(destination, LoopDestination::Ground(_))
                        && oteryn_gameplay_items::map_pickup::written_item(
                            placement_key,
                            &definition.production_key,
                        ) =>
                {
                    (reference, 1, None, false)
                }
                Err(_) => {
                    if door_origin.is_some() {
                        return Err(stale);
                    }
                    let Some(entry) = map.facts.historical_reward_fixture_entry(pos, ordinal, id)
                    else {
                        return Err(stale);
                    };
                    (reference, entry.quantity, None, true)
                }
            }
        }
    };
    let Some(definition) = crate::gameplay_transport::item_look::typed_definition(index, reference)
    else {
        return Err(stale);
    };
    let ground_push = matches!(destination, LoopDestination::Ground(_));
    if key_number.is_some() && !PICKUP.keys.contains(&definition.production_key.as_str()) {
        return Err(stale);
    }
    if !oteryn_gameplay_items::map_pickup::whole_quantity_requested(quantity, request.count) {
        return Err(refused(LoopMoveRefusal::NotSupported));
    }
    let item = if ground_push {
        oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts(native, &definition)
    } else {
        generation_item_facts(native, &definition)
    };
    let Ok(item) = item else {
        return Err(stale);
    };
    let mint = MapItemMintRequest {
        key_number,
        flat_crate: FlatMapCrateProof::qualify(&item, bundle_digest, placement_key, tile.depths()),
        command,
        base_bundle_digest: bundle_digest,
        placement_key,
        reset_epoch,
        item,
        quantity,
        content_revision: sha256_revision(native.source_digest()),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
    };
    if plan_map_item_mint_request(&mint, false).is_err() {
        return Err(stale);
    }
    Ok(PreparedMapItemMint {
        placement_key,
        pos,
        ordinal,
        nested,
        historical_fixture,
        mint,
    })
}

struct GroundMintAttempt<'a> {
    cache: &'a LoopGroundCache,
    origin: Option<Arc<UncertainOrigin>>,
}

impl Drop for GroundMintAttempt<'_> {
    fn drop(&mut self) {
        if let Some(origin) = self.origin.take()
            && let Ok(mut state) = self.cache.state.lock()
            && state.pending_origins.get(&origin.mint.placement_key) == Some(&origin.mint.command)
        {
            // Expose the recovery probe only when the writer has returned or
            // been cancelled. A receipt could be absent before it starts.
            state
                .uncertain_origins
                .insert(origin.mint.placement_key, origin);
        }
    }
}

pub async fn reconcile_ground_origins(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    scope: crate::foundation::RuntimeScopeRefV1,
    bundle_digest: [u8; 32],
) -> Result<Option<()>, super::super::HolderBusy> {
    let cache = &admission.states.loop_ground;
    let unresolved: Vec<_> = {
        let Ok(state) = cache.state.lock() else {
            return Ok(None);
        };
        state
            .uncertain_origins
            .values()
            .filter(|origin| {
                origin.fence.runtime_scope == scope
                    && origin.mint.base_bundle_digest == bundle_digest
                    && origin.mint.reset_epoch == admission.reset_epoch
            })
            .cloned()
            .collect()
    };
    if unresolved.is_empty() {
        return Ok(Some(()));
    }
    let retry = super::super::AdmissionRetryBudget::for_command(admission.root);
    for origin in unresolved {
        // The read asserts the current recovery fence and locks the original
        // cause before checking its intent-bound receipt. In either proved
        // outcome, the next projection reads the authoritative taken state.
        loop {
            match admission
                .root
                .checkout_bound_map_item_mint_receipt(
                    admission.character,
                    &origin.fence,
                    &origin.mint,
                )
                .await
                .checkout_outcome()
            {
                super::super::CheckoutOutcome::Acquired(_) => break,
                super::super::CheckoutOutcome::Busy(busy) => {
                    if !retry
                        .retries_unavailable(super::super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
                super::super::CheckoutOutcome::Failed(MapItemMintError::Unavailable(error))
                    if retryable_move_error(&error)
                        && retry
                            .retries_unavailable(super::super::AdmissionRefusal::Unavailable)
                            .await =>
                {
                    continue;
                }
                super::super::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::operator_event(&format!(
                        "event=holder_checkout_failed error={error:?}"
                    ));
                    return Ok(Some(()));
                }
            }
        }
        let key = origin.mint.placement_key;
        let Ok(mut state) = cache.state.lock() else {
            return Ok(None);
        };
        if state
            .uncertain_origins
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, &origin))
        {
            state.uncertain_origins.remove(&key);
            if state.pending_origins.get(&key) == Some(&origin.mint.command) {
                state.pending_origins.remove(&key);
                state.epoch = state.epoch.wrapping_add(1);
                state.current = None;
            }
        }
    }
    Ok(Some(()))
}

/// Settle the original origin before retaining the recovered command result.
pub async fn recover_mint_origin(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    fence: CurrentCharacterItemFence,
    mint: &MapItemMintRequest,
) -> Option<()> {
    match admission
        .root
        .checkout_bound_map_item_mint_receipt(admission.character, &fence, mint)
        .await
        .checkout_outcome()
    {
        // Both outcomes can drop the speculative reservation. The invalidated
        // Ground projection reads the durable taken origin if MINT committed.
        super::super::CheckoutOutcome::Acquired(Some(_))
        | super::super::CheckoutOutcome::Acquired(None) => {}
        super::super::CheckoutOutcome::Busy(busy) => {
            super::super::flag_busy(busy);
            return None;
        }
        super::super::CheckoutOutcome::Failed(error) => {
            super::super::operator_event(&format!(
                "event=map_mint_recovery_failed error={error:?}"
            ));
            return None;
        }
    }
    let Ok(mut state) = admission.states.loop_ground.state.lock() else {
        return None;
    };
    if state.pending_origins.get(&mint.placement_key) == Some(&mint.command) {
        state.pending_origins.remove(&mint.placement_key);
        state.uncertain_origins.remove(&mint.placement_key);
        state.epoch = state.epoch.wrapping_add(1);
        state.current = None;
    }
    Some(())
}

fn pending_origin(cache: &LoopGroundCache, key: u64, pending: Option<CommandRef>) {
    if let Ok(mut state) = cache.state.lock() {
        state.uncertain_origins.remove(&key);
        if let Some(command) = pending {
            state.pending_origins.insert(key, command);
        } else {
            state.pending_origins.remove(&key);
        }
        state.epoch = state.epoch.wrapping_add(1);
        state.current = None;
    }
}

fn first_mint_probe_error(error: MapItemMintError) -> LoopMoveResult {
    // This read issued nothing. Any previously issued MINT still has its
    // original command write state carried across redispatch.
    match error {
        MapItemMintError::Unavailable(_) => LoopMoveResult::Retry,
        MapItemMintError::CapacityExceeded => LoopMoveResult::Refused(LoopMoveRefusal::NoRoom),
        definitive => mint_error(definitive),
    }
}

#[cfg(test)]
#[test]
fn first_mint_probe_failure_is_retryable_without_an_issued_write() {
    assert!(matches!(
        first_mint_probe_error(MapItemMintError::Unavailable(
            crate::durability::DurabilityError::Unavailable
        )),
        LoopMoveResult::Retry,
    ));
    assert!(matches!(
        first_mint_probe_error(MapItemMintError::CapacityExceeded),
        LoopMoveResult::Refused(LoopMoveRefusal::NoRoom),
    ));
}

/// A MINT error at an exit that has committed nothing: a refused holder checkout
/// queues in the holder FIFO; it is never a retry or an unknown outcome.
fn precommit_mint_error(error: MapItemMintError) -> LoopMoveResult {
    if let MapItemMintError::Unavailable(error) = &error {
        if let Some(busy) = super::super::checkout_outcome(error) {
            return LoopMoveResult::HolderBusy(busy);
        }
        if retryable_move_error(error) {
            return LoopMoveResult::Retry;
        }
    }
    mint_error(error)
}

fn mint_error(error: MapItemMintError) -> LoopMoveResult {
    match error {
        MapItemMintError::InvalidInput
        | MapItemMintError::ConflictingCause
        | MapItemMintError::ConflictingCandidate
        | MapItemMintError::Refused(_) => LoopMoveResult::Refused(LoopMoveRefusal::Stale),
        MapItemMintError::AuthorityRejected => LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
        MapItemMintError::CapacityExceeded | MapItemMintError::Unavailable(_) => {
            LoopMoveResult::Unknown
        }
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickupContent {
    #[serde(borrow)]
    pub keys: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PICKUP: std::sync::LazyLock<PickupContent> = std::sync::LazyLock::new(|| {
    let content: PickupContent =
        serde_json::from_str(include_str!("../../../../../content/items/map-keys.json"))
            .expect("invalid items/map-keys content");

    content
});

#[test]
fn load_pickup_content() {
    assert!(!PICKUP.keys.is_empty());
}
