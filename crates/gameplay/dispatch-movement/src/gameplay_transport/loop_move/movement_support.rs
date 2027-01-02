async fn move_lane(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    equipped_slot: Option<u8>,
) -> Result<crate::durability::spell_owner_commit::SpellLanePermit, LoopMoveResult> {
    use super::CheckoutOutcome;
    // EXTRA can qualify a death's talisman reward. Drain earlier kills before detach.
    let lane = if equipped_slot == Some(10) {
        admission.host.task_board_lane_after_kills().await
    } else {
        match admission
            .host
            .try_spell_lane_permit()
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(permit) => CheckoutOutcome::Acquired(Some(permit)),
            CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error),
        }
    };
    match lane {
        CheckoutOutcome::Acquired(Some(permit)) => Ok(permit),
        CheckoutOutcome::Acquired(None) => Err(LoopMoveResult::Busy),
        CheckoutOutcome::Busy(busy) => Err(LoopMoveResult::HolderBusy(busy)),
        CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            Err(LoopMoveResult::Refused(LoopMoveRefusal::Stale))
        }
    }
}

async fn checkpoint_drag_equipment(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<(), LoopMoveResult> {
    run_drag_clock_step(budget, async || {
        admission
            .host
            .checkpoint_equipment_clock(actor, command.game_session_id, true)
            .await
    })
    .await
}

async fn run_drag_clock_step(
    budget: &super::AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<(), super::timed_item_clock::ClockCheckpointError>,
) -> Result<(), LoopMoveResult> {
    use super::{CheckoutOutcome, timed_item_clock::ClockCheckpointError};
    loop {
        match ClockCheckpointError::classify(step().await) {
            CheckoutOutcome::Acquired(()) => return Ok(()),
            CheckoutOutcome::Busy(busy) => {
                if !budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
                {
                    return Err(LoopMoveResult::HolderBusy(busy));
                }
            }
            CheckoutOutcome::Failed(error) => {
                let unknown = error.commit_unknown();
                error.report();
                return Err(if unknown {
                    LoopMoveResult::Unknown
                } else {
                    LoopMoveResult::Refused(LoopMoveRefusal::Stale)
                });
            }
        }
    }
}

async fn mark_drag_equipment_pending(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    command: UseCommand,
) {
    admission
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .entry(command.game_session_id)
        .or_default()
        .equipment_move_refresh_pending = true;
}

async fn refresh_drag_equipment(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<(), LoopMoveResult> {
    let Some(fence) = command.item_fence else {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Stale));
    };
    checkpoint_drag_equipment(admission, actor, command, budget).await?;
    if matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        // The periodic checkpoint installs only part of the Channel's equipment projection.
        let refreshed = run_drag_clock_step(budget, async || {
            if admission
                .host
                .refresh_clock_equipment_effects(actor, command.game_session_id, fence, false)
                .await?
            {
                Ok(())
            } else {
                Err(super::timed_item_clock::ClockCheckpointError::rejected(
                    "drag equipment effects",
                ))
            }
        })
        .await;
        if refreshed.is_err() {
            mark_drag_equipment_pending(admission, command).await;
        }
        return refreshed;
    }
    Ok(())
}

async fn finish_drag_equipment(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
    equipped_slot: Option<u8>,
    result: LoopMoveResult,
) -> LoopMoveResult {
    if equipped_slot.is_none()
        || !matches!(result, LoopMoveResult::Committed | LoopMoveResult::Unknown)
    {
        return result;
    }
    mark_drag_equipment_pending(admission, command).await;
    if result == LoopMoveResult::Committed
        && let Err(failure) = refresh_drag_equipment(admission, actor, command, budget).await
    {
        if let LoopMoveResult::HolderBusy(busy) = failure {
            super::park_command(busy);
        }
        return LoopMoveResult::Unknown;
    }
    result
}

pub async fn reconcile_drag_equipment(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Result<bool, super::HolderBusy> {
    if !admission
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&command.game_session_id)
        .is_some_and(|clock| clock.equipment_move_refresh_pending)
    {
        return Ok(true);
    }
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    let _permit = match move_lane(admission, None).await {
        Ok(permit) => permit,
        Err(LoopMoveResult::HolderBusy(busy)) => return Err(busy),
        Err(_) => return Ok(false),
    };
    match refresh_drag_equipment(admission, actor, command, &budget).await {
        Ok(()) => Ok(true),
        Err(LoopMoveResult::HolderBusy(busy)) => Err(busy),
        Err(_) => Ok(false),
    }
}

/// A move that the carried writer refused, when its item or its destination lies in a container on
/// the Ground: both containers must be in the current Ground picture and in reach. `None` when
/// neither is on the Ground. The lane is held from that picture to the commit, so no unsaved drop
/// or pickup of the container comes between.
async fn move_in_ground_container(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    (fence, command): (CurrentCharacterItemFence, CommandRef),
    (native, index): (
        &crate::content::native_gameplay::NativeGameplayState,
        Option<&ItemDefinitionIndex>,
    ),
    encounter_pending: bool,
    (request, slot): (LoopMoveRequest, Option<u32>),
) -> Option<LoopMoveResult> {
    let container = match request.destination {
        LoopDestination::Container(container) => Some(container),
        _ => None,
    };
    let checkout = |error: &crate::durability::DurabilityError| {
        super::checkout_outcome(error).map_or(LoopMoveResult::Busy, LoopMoveResult::HolderBusy)
    };
    let index = index?;
    // Nothing is written yet, so each failure below may be tried again.
    let roots = match admission
        .root
        .read_ground_container_roots(admission.character, request.item, container)
        .await
    {
        Ok(roots) => roots,
        Err(error) => return Some(checkout(&error)),
    };
    if roots == [None, None] {
        return None;
    }
    let permit = match move_lane(admission, None).await {
        Ok(permit) => permit,
        Err(result) => return Some(result),
    };
    let (base, at, content_revision, placement_context) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        if admission.host.source_boss_publishing(fence.game_session_id)
            || !item_move_current(
                admission,
                &runtime,
                &states,
                actor,
                fence,
                native,
                encounter_pending,
            )
        {
            return Some(LoopMoveResult::Refused(LoopMoveRefusal::Stale));
        }
        drop(states);
        let pin = runtime.content_pin();
        let content_revision = sha256_revision(pin.server_artifact_digest());
        let placement_context = pin.frame_binding_digest().to_vec();
        let at = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            &admission.movement_cells,
            actor,
        )?;
        (
            at.map.overlay.base().clone(),
            (at.at.x, at.at.y, at.at.floor),
            content_revision,
            placement_context,
        )
    };
    let overlay = match loop_ground_in_lane(admission, &permit, &base, index).await {
        Ok(overlay) => overlay,
        Err(LaneGroundError::HolderBusy(busy)) => return Some(LoopMoveResult::HolderBusy(busy)),
        Err(LaneGroundError::Unavailable) => {
            return Some(LoopMoveResult::Refused(LoopMoveRefusal::Stale));
        }
    };
    for root in roots.iter().flatten() {
        let Some((cell, _)) = overlay.ground_entry(root) else {
            return Some(LoopMoveResult::Refused(LoopMoveRefusal::Stale));
        };
        if !in_reach(
            at,
            (i32::from(cell.x), i32::from(cell.y), i16::from(cell.floor)),
        ) {
            return Some(LoopMoveResult::TooFar);
        }
    }
    let committed = admission
        .root
        .commit_ground_container_item_loop_move(
            &permit,
            admission.character,
            admission.holder,
            (&fence, command),
            &NativeItemWeights(native).for_pickup(&admission.0, fence.game_session_id),
            (
                request,
                slot,
                &LoopGround {
                    spatial_position: ground_cell(at.0, at.1, at.2),
                    map_revision: map_revision(&base),
                    content_revision,
                    placement_context,
                },
            ),
        )
        .await;
    if matches!(committed, Ok(Ok(_))) {
        admission
            .states
            .attack
            .lock()
            .await
            .forget_weapon(actor, fence.game_session_id);
    }
    Some(loop_move_commit_result(committed))
}

fn loop_move_commit_result(
    committed: Result<
        Result<crate::durability::item_loop_move::LoopMoveReceipt, LoopMoveRefusal>,
        crate::durability::DurabilityError,
    >,
) -> LoopMoveResult {
    match committed {
        Ok(Ok(_)) => LoopMoveResult::Committed,
        Ok(Err(refusal)) => LoopMoveResult::Refused(refusal),
        // A refused checkout wrote nothing, teleported or not: queue in the holder FIFO.
        Err(error) => super::checkout_outcome(&error).map_or_else(
            || {
                if retryable_move_error(&error) {
                    LoopMoveResult::Retry
                } else {
                    LoopMoveResult::Unknown
                }
            },
            LoopMoveResult::HolderBusy,
        ),
    }
}

pub fn item_move_current(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    native: &crate::content::native_gameplay::NativeGameplayState,
    encounter_pending: bool,
) -> bool {
    let session = fence.game_session_id;
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
        && admission
            .host
            .activity_connection(session)
            .is_none_or(|current| {
                current.runtime_actor == Some(actor) && current.item_fence == Some(fence)
            })
        && native_for_move(
            runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
        )
        .is_some_and(|current| std::ptr::eq(current, native))
        && !admission.states.newhaven_travel.held(session)
        && !admission.states.dawnport_departures.held(session)
        && !admission.states.player_trades.open(session)
        && admission.host.has_pending_quest_callback(session) == encounter_pending
}

/// Crystal `Player:onMoveItem` (data/events/scripts/player.lua:251-256): nobody puts an item on a
/// tile that holds more than this many, whatever they are; the ground itself is not counted.
pub const TILE_ITEMS_MAX: usize = 20;

/// What lies on `at` above its ground, of the map and of the players.
pub fn items_on_tile(
    overlay: &ChannelOverlay,
    facts: &impl MapFacts,
    at: WorldTilePosition,
) -> Option<usize> {
    let pos = TilePos {
        x: at.x.try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: at.floor.try_into().ok()?,
    };
    let tile = view::compose_tile(overlay, facts, pos).ok()??;
    let ground = Some(oteryn_world_bundle::bundle::TerrainKind::Ground);
    let above = |entry: &&view::ComposedEntry| entry.facts.terrain_kind != ground;
    Some(tile.entries.iter().filter(above).count())
}

/// Whether the tile of `at` is too full for one more item of a player.
fn tile_is_full(overlay: &ChannelOverlay, facts: &impl MapFacts, at: WorldTilePosition) -> bool {
    items_on_tile(overlay, facts, at).is_some_and(|items| items > TILE_ITEMS_MAX)
}

fn corpse_throw_clear(
    scene: &LoopGroundOverlay,
    map: &crate::map::boot::BundleMap,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> bool {
    use crate::foundation::MovementLocalPosition;
    let start = MovementLocalPosition {
        x: from.0,
        y: from.1,
        floor: from.2,
    };
    let end = MovementLocalPosition {
        x: to.x,
        y: to.y,
        floor: to.floor,
    };
    crate::spell::world_execution::source_sight_steps(start, end).is_ok_and(|steps| {
        let facts = scene.facts(&map.facts);
        steps.into_iter().all(|(position, exempt)| {
            if exempt {
                return true;
            }
            let (Ok(x), Ok(y), Ok(floor)) = (
                u16::try_from(position.x),
                u16::try_from(position.y),
                i8::try_from(position.floor),
            ) else {
                return false;
            };
            view::compose_tile(scene.overlay(), &facts, TilePos { x, y, floor })
                .is_ok_and(|tile| view::RoofFacts::of(tile.as_ref()).look_through)
        })
    })
}

/// Whether an item lying on `from`, or carried by the player there, can be thrown onto `to`.
fn throw_clear(
    scene: &LoopGroundOverlay,
    map: &crate::map::boot::BundleMap,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> bool {
    use oteryn_gameplay_items::reach::ThrowTile;
    let facts = scene.facts(&map.facts);
    let closed = ThrowTile {
        ground: true,
        blocks_projectile: true,
    };
    oteryn_gameplay_items::reach::throw_clear(
        (from.0, from.1, i32::from(from.2)),
        (to.x, to.y, i32::from(to.floor)),
        |(x, y, floor)| {
            let (Ok(x), Ok(y), Ok(floor)) =
                (u16::try_from(x), u16::try_from(y), i8::try_from(floor))
            else {
                return closed;
            };
            let Ok(tile) = view::compose_tile(scene.overlay(), &facts, TilePos { x, y, floor })
            else {
                return closed;
            };
            ThrowTile {
                ground: tile.as_ref().is_some_and(|tile| {
                    tile.entries.iter().any(|entry| {
                        entry.facts.terrain_kind
                            == Some(oteryn_world_bundle::bundle::TerrainKind::Ground)
                    })
                }),
                blocks_projectile: !view::RoofFacts::of(tile.as_ref()).look_through,
            }
        },
    )
}

/// Whether nobody can carry an item of this definition, which shortens its throw.
fn is_heavy(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
    revision: &str,
) -> bool {
    use crate::content::ReferenceItemField::Known;
    native.item_policy(key, revision).is_some_and(|policy| {
        matches!(&policy.record().semantics.physical, Known(physical)
            if physical.pickupable == Known(false))
    })
}

/// Whether a heavy item goes from the player at `at` onto `to`.
fn within_heavy_throw(at: (i32, i32, i16), to: WorldTilePosition) -> bool {
    oteryn_gameplay_items::reach::within_throw(
        (at.0, at.1, i32::from(at.2)),
        (to.x, to.y, i32::from(to.floor)),
        oteryn_gameplay_items::reach::HEAVY_THROW_RANGE,
    )
}

/// The 10-byte cell of a drop onto `to`: a base tile of the bundle within a throw of the actor
/// at `at`; otherwise the refusal. `throw_clear` answers for the way there.
fn drop_cell(
    base: &WorldBase,
    at: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    if !oteryn_gameplay_items::reach::within_throw(
        (at.0, at.1, i32::from(at.2)),
        (to.x, to.y, i32::from(to.floor)),
        oteryn_gameplay_items::reach::THROW_RANGE,
    ) {
        return Err(LoopMoveResult::TooFar);
    }
    let tile = match (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    ) {
        (Ok(x), Ok(y), Ok(floor)) => base.tile(x, y, floor),
        _ => None,
    };
    if tile.is_none() {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    Ok(ground_cell(to.x, to.y, to.floor))
}

/// Finite source-script relocation may span a small authored room. Both cells
/// must exist on the same floor; ordinary item drops still use drop_cell.
pub fn source_drop_cell(
    base: &WorldBase,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    if from.2 != to.floor || from.0.abs_diff(to.x) > 32 || from.1.abs_diff(to.y) > 32 {
        return Err(LoopMoveResult::TooFar);
    }
    checked_source_drop_cell(base, from, to)
}

pub fn checked_source_drop_cell(
    base: &WorldBase,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    let source = (
        u16::try_from(from.0),
        u16::try_from(from.1),
        i8::try_from(from.2),
    );
    if !matches!(source, (Ok(x), Ok(y), Ok(floor)) if base.tile(x,y,floor).is_some()) {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    // Validate the actual destination; no fictitious player/source position is used.
    let destination = (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    );
    if !matches!(destination, (Ok(x), Ok(y), Ok(floor)) if base.tile(x,y,floor).is_some()) {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    Ok(ground_cell(to.x, to.y, to.floor))
}

#[derive(Clone, Copy)]
pub enum SourceItemOrigin {
    Door {
        tile: TilePos,
        key: u64,
        revision: u64,
    },
    Rope {
        tile: TilePos,
        hole: u64,
    },
}

impl SourceItemOrigin {
    fn tile(self) -> TilePos {
        match self {
            Self::Door { tile, .. } | Self::Rope { tile, .. } => tile,
        }
    }

    fn drop_cell(self, base: &WorldBase, to: WorldTilePosition) -> Result<Vec<u8>, LoopMoveResult> {
        let from = self.tile();
        let cell = (i32::from(from.x), i32::from(from.y), i16::from(from.floor));
        match self {
            Self::Door { .. } => source_drop_cell(base, cell, to),
            Self::Rope { .. } => {
                let dx = cell.0.abs_diff(to.x);
                let dy = cell.1.abs_diff(to.y);
                if to.floor != cell.2 + 1 || dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
                    return Err(LoopMoveResult::TooFar);
                }
                checked_source_drop_cell(base, cell, to)
            }
        }
    }
}

/// A qualified source script uses the existing item-loop receipt/custody writer.
/// Its caller holds the lane and proves the authored source/destination pair;
/// voluntary moves retain their ordinary one-cell reach check.
#[allow(
    clippy::too_many_arguments,
    reason = "one fenced source script item relocation"
)]
pub async fn relocate_source_item(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    origin: SourceItemOrigin,
    to: TilePos,
) -> Result<LoopMoveResult, SourceRelocationControlLost> {
    let control_lost = std::sync::atomic::AtomicBool::new(false);
    let outcome = relocate_source_item_attempt(
        admission,
        permit,
        actor,
        command,
        item,
        origin,
        to,
        &control_lost,
    )
    .await;
    if matches!(outcome, LoopMoveResult::Refused(_))
        && control_lost.load(std::sync::atomic::Ordering::Relaxed)
    {
        return Err(SourceRelocationControlLost);
    }
    Ok(outcome)
}

#[allow(
    clippy::too_many_arguments,
    reason = "one fenced source script item relocation"
)]
async fn relocate_source_item_attempt(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    origin: SourceItemOrigin,
    to: TilePos,
    control_lost: &std::sync::atomic::AtomicBool,
) -> LoopMoveResult {
    let from = origin.tile();
    let destination = oteryn_protocol_oteryn::item_view::WorldTilePosition {
        x: i32::from(to.x),
        y: i32::from(to.y),
        floor: i16::from(to.floor),
    };
    if matches!(item, ItemKey::MapBase { .. }) {
        return map_pickup::move_map_item(
            admission,
            actor,
            command,
            LoopMove {
                item,
                count: None,
                target: LoopTarget::Ground(destination),
                slot: None,
            },
            permit,
            Some((
                origin,
                control_lost,
                super::session_ingress::pending_use::MapPickupReply::ItemUse,
            )),
        )
        .await;
    }
    let ItemKey::Instance(item) = item else {
        return LoopMoveResult::Refused(LoopMoveRefusal::NotSupported);
    };
    // The item may be a corpse. The lane is held, so the move is retried after its loot is saved.
    let moved = [item];
    let Some(_corpse_write) = admission.states.corpse_write(Corpses::These(&moved)) else {
        return LoopMoveResult::HolderBusy(super::HolderBusy::deadline());
    };
    let Some(fence) = command.item_fence else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let (native, ground, proof) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        match runtime.player_control_facts(actor, command.game_session_id) {
            Ok(facts) if facts.control_loss.is_some() => {
                control_lost.store(true, std::sync::atomic::Ordering::Relaxed);
                return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
            }
            Ok(_) => {}
            Err(_) => return LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
        }
        let native = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        );
        let Some(at) = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            &admission.movement_cells,
            actor,
        ) else {
            return LoopMoveResult::Refused(LoopMoveRefusal::NotSupported);
        };
        let map = at.map;
        let frame = runtime.content_pin().frame_binding_digest();
        let ground = match origin.drop_cell(map.overlay.base(), destination) {
            Ok(cell) => cell,
            Err(refusal) => return refusal,
        };
        (
            native,
            LoopGround {
                spatial_position: ground,
                map_revision: map_revision(map.overlay.base()),
                content_revision: sha256_revision(runtime.content_pin().server_artifact_digest()),
                placement_context: frame.to_vec(),
            },
            ground_teleport::GroundDropProof {
                actor,
                fence,
                origin: (at.at.x, at.at.y, at.at.floor),
                entry: destination,
                hops: None,
                script: Some(origin),
                control_lost: Some(control_lost),
                source: None,
                bundle: map.overlay.base().digest(),
                frame,
            },
        )
    };
    let Some(native) = native else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let request = LoopMoveRequest {
        item,
        count: None,
        pickup_cell: Some(ground_cell(
            i32::from(from.x),
            i32::from(from.y),
            i16::from(from.floor),
        )),
        destination: LoopDestination::Ground(ground),
    };
    let reference = CommandRef::new(command.game_session_id, command_id);
    let weights = NativeItemWeights(native).for_admission(&admission.0);
    let offering = if from != to {
        ground_add::commit(
            admission,
            permit,
            fence,
            reference,
            &weights,
            &request,
            destination,
        )
        .await
    } else {
        None
    };
    let result = match offering {
        Some(receipt) => receipt,
        None => {
            admission
                .root
                .commit_item_loop_teleport(
                    permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    CommandRef::new(command.game_session_id, command_id),
                    &NativeItemWeights(native).for_admission(&admission.0),
                    request,
                    None,
                    &[],
                    &|| proof.current(admission),
                )
                .await
        }
    };
    if !matches!(result, Ok(Err(_))) {
        admission.states.loop_ground.invalidate();
    }
    if (i32::from(from.x), i32::from(from.y), i16::from(from.floor)) == parchment::position()
        && matches!(result, Ok(Ok(_)))
        && !parchment::publish(admission, fence).await
    {
        return LoopMoveResult::Unknown;
    }
    match result {
        Ok(Ok(_)) => {
            admission
                .states
                .browse_fields
                .committed_move(ItemKey::Instance(item), Some(destination));
            LoopMoveResult::Committed
        }
        Ok(Err(reason)) => LoopMoveResult::Refused(reason),
        // The holder checkout was refused: nothing was issued; queue in the holder FIFO.
        Err(error) => super::checkout_outcome(&error).map_or_else(
            || {
                if retryable_move_error(&error) {
                    LoopMoveResult::Retry
                } else {
                    LoopMoveResult::Unknown
                }
            },
            LoopMoveResult::HolderBusy,
        ),
    }
}

/// A carried container or a container below a proven Ground root, with direct entries.
/// Ground reach uses the actor's current same-floor position under the Channel lane.
/// Reach follows the current Ground root; other external sources remain unavailable.
pub async fn observe_container(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
) -> Option<ContainerObservation> {
    admission
        .root
        .with_background_operation(observe_container_with_house_capacity_inner(
            admission, actor, fence, target, false, true,
        ))
        .await
}

pub async fn observe_container_with_house_capacity(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
) -> Option<ContainerObservation> {
    admission
        .root
        .with_background_operation(observe_container_with_house_capacity_inner(
            admission,
            actor,
            fence,
            target,
            house_capacity_v2,
            false,
        ))
        .await
}

async fn observe_container_with_house_capacity_inner(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
    retry_browse: bool,
) -> Option<ContainerObservation> {
    let named_house = if let Some(current) = fence.filter(|current| {
        matches!(
            current.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        )
    }) {
        admission
            .runtime
            .lock()
            .await
            .house_actor_state(actor, current.game_session_id)
            .is_ok()
    } else {
        false
    };
    if named_house {
        return house_container::observe(admission, actor, fence, target, house_capacity_v2).await;
    }
    let inbox = match target {
        ItemKey::Inbox => Some(crate::durability::item_loop_move::MailInboxRead::Locker),
        ItemKey::InboxEntry(item) => Some(
            crate::durability::item_loop_move::MailInboxRead::Parcel(item),
        ),
        _ => None,
    };
    if matches!(target, ItemKey::BrowseField { .. }) {
        return if retry_browse {
            admission
                .host
                .observe_browse_field_with_retry(actor, fence, target)
                .await
        } else {
            admission
                .host
                .observe_browse_field(actor, fence, target)
                .await
        };
    }
    if matches!(target, ItemKey::MapBase { .. }) {
        return map_sources::observe(admission, actor, fence, target, house_capacity_v2).await;
    }
    let fence = fence?;
    // A busy holder met under the lane is retried here, after the lane is released.
    let budget = super::AdmissionRetryBudget::for_command(admission.root);
    loop {
        let observed = super::without_holder_wait(async {
            Ok(if let Some(requested) = inbox {
                if let Some(_permit) = super::flag_lane_checkout(
                    admission
                        .host
                        .try_spell_lane_permit()
                        .await
                        .checkout_outcome(),
                ) {
                    admission.host.observe_inbox(actor, fence, requested).await
                } else {
                    None
                }
            } else if let ItemKey::Instance(container) = target {
                observe_loop_container(admission, actor, fence, container).await
            } else {
                None
            })
        })
        .await;
        match observed {
            Ok(observed) => return observed,
            Err(busy) => {
                if !budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
                {
                    super::park_command(busy);
                    return None;
                }
            }
        }
    }
}
