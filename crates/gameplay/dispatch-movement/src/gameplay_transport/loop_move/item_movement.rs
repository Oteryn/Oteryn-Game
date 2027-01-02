#[cfg(any(test, feature = "test-support"))]
pub async fn move_loop_item(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
) -> LoopMoveResult {
    let probe = admission.host.collect_probe(&command);
    crate::durability::quest_state::collect_outcome::with_collect_probe(
        probe,
        move_loop_item_with_receipt_owner(admission, actor, command, request, false, None, None),
    )
    .await
    .0
}

pub async fn move_loop_item_with_house_capacity(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> LoopMoveResult {
    let probe = admission.host.collect_probe(&command);
    let (result, receipt_owner) =
        crate::durability::quest_state::collect_outcome::with_collect_probe(
            probe,
            move_loop_item_with_receipt_owner(
                admission,
                actor,
                command,
                request,
                house_capacity_v2,
                binding,
                equipped_slot,
            ),
        )
        .await;
    if result == LoopMoveResult::Committed
        && receipt_owner == LoopMoveReceiptOwner::Inventory
        && !admission.host.quest_after_move(actor, command).await
    {
        return LoopMoveResult::Unknown;
    }
    result
}

#[derive(PartialEq, Eq)]
enum LoopMoveReceiptOwner {
    Inventory,
    House,
    Mail,
}

async fn move_loop_item_with_receipt_owner(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> (LoopMoveResult, LoopMoveReceiptOwner) {
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    // The item may be a corpse, or lie in one that a player loots from memory. No lane is held
    // here, so this waits for the save of such loot.
    let destination = match request.target {
        LoopTarget::Container(container) => Some(container),
        LoopTarget::MainBackpack | LoopTarget::Ground(_) => None,
    };
    let moved: Vec<_> = std::iter::once(request.item)
        .chain(destination)
        .filter_map(|key| match key {
            ItemKey::Instance(item) => Some(item),
            _ => None,
        })
        .collect();
    let corpse_write = admission
        .states
        .corpse_write_when_saved(Corpses::These(&moved))
        .await;
    if corpse_write.is_none() {
        return (
            LoopMoveResult::HolderBusy(super::HolderBusy::deadline()),
            LoopMoveReceiptOwner::Inventory,
        );
    }
    loop {
        let mut receipt_owner = LoopMoveReceiptOwner::Inventory;
        let result = Box::pin(move_loop_item_attempt(
            admission,
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            equipped_slot,
            &budget,
            &mut receipt_owner,
        ))
        .await;
        let retry = match result {
            LoopMoveResult::HolderBusy(_) => {
                budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
            }
            LoopMoveResult::Busy => budget.retries_changed_snapshot().await,
            _ => false,
        };
        if !retry {
            return (result, receipt_owner);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static GROUND_MOVE_READ: (
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
        std::cell::Cell<bool>,
    );
    pub static FAIL_GROUND_MOVE_READ_ONCE: std::cell::Cell<bool>;
    /// Pause a fresh corpse move after COMMIT and before its projection reads the holder.
    pub static BEFORE_FRESH_CORPSE_PUBLICATION:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static DOOR_RELOCATION_PROOF: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// A drop from the Channel onto a House tile needs the character's current access to that House.
/// A resident moves items under the House's own fence and is not decided here.
async fn admit_outside_house_drop(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    command: UseCommand,
    target: LoopTarget,
) -> Result<(), LoopMoveResult> {
    let (LoopTarget::Ground(to), Some(map), Some(fence)) =
        (target, admission.host.bundle_map(), command.item_fence)
    else {
        return Ok(());
    };
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        return Ok(());
    }
    let (Ok(x), Ok(y), Ok(floor)) = (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    ) else {
        return Ok(());
    };
    let at = TilePos { x, y, floor };
    if !map.facts.house_tile(at) {
        return Ok(());
    }
    let denied = LoopMoveResult::Refused(LoopMoveRefusal::HouseAccess);
    let Some(house) = map
        .facts
        .house_id(at)
        .and_then(|id| admission.host.source_house_key(id))
        .and_then(|key| {
            crate::durability::house_scope_handoff::HouseId::new(
                fence.runtime_scope.world_id(),
                key,
            )
        })
    else {
        return Err(denied);
    };
    use crate::durability::house_management::HouseManagementError;
    match admission
        .root
        .house_admits_outside_item(admission.character, admission.holder, fence, house)
        .await
    {
        Ok(true) => Ok(()),
        Ok(false) => Err(denied),
        Err(HouseManagementError::Unavailable(error)) => Err(super::checkout_outcome(&error)
            .map_or(
                LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
                LoopMoveResult::HolderBusy,
            )),
        Err(_) => Err(LoopMoveResult::Refused(LoopMoveRefusal::Rejected)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn move_loop_item_attempt(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
    budget: &super::AdmissionRetryBudget<'_>,
    receipt_owner: &mut LoopMoveReceiptOwner,
) -> LoopMoveResult {
    let refused = LoopMoveResult::Refused;
    // The look can wait for the holder, so it runs before the lane.
    if let Err(result) = admit_outside_house_drop(admission, command, request.target).await {
        return result;
    }
    // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard; the move is a key-33
    // writer. `None` is retryable with no side effect while the lane is fenced.
    let permit = match move_lane(admission, None).await {
        Ok(permit) => permit,
        Err(result) => return result,
    };
    if admission
        .host
        .source_boss_publishing(command.game_session_id)
    {
        return LoopMoveResult::Busy;
    }
    if !admission.states.player_trades.physical(
        command.game_session_id,
        match request.item {
            ItemKey::Instance(id) | ItemKey::InboxEntry(id) => Some(id),
            _ => None,
        },
    ) {
        return refused(LoopMoveRefusal::Rejected);
    }
    let named_house = command.item_fence.is_some_and(|fence| {
        matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        )
    }) && admission
        .runtime
        .lock()
        .await
        .house_actor_state(actor, command.game_session_id)
        .is_ok();
    if named_house {
        *receipt_owner = LoopMoveReceiptOwner::House;
        let permit = if equipped_slot == Some(10) {
            drop(permit);
            match move_lane(admission, equipped_slot).await {
                Ok(permit) => permit,
                Err(result) => return result,
            }
        } else {
            permit
        };
        if equipped_slot.is_some()
            && let Err(result) = checkpoint_drag_equipment(admission, actor, command, budget).await
        {
            return result;
        }
        let result = house_container::move_item(
            admission,
            actor,
            command,
            request,
            &permit,
            house_capacity_v2,
            binding,
            equipped_slot,
        )
        .await;
        return finish_drag_equipment(admission, actor, command, budget, equipped_slot, result)
            .await;
    }
    if let ItemKey::MapAdded(key) = request.item
        && admission
            .host
            .bundle_map()
            .is_some_and(|map| map.facts.captured_movement_item(key).is_some())
    {
        let result = capture_pickup::pickup(admission, actor, command, request, &permit, key).await;
        drop(permit);
        if result == LoopMoveResult::Committed {
            admission
                .host
                .refresh_quest_session(command.game_session_id, false)
                .await;
        }
        return result;
    }
    if let ItemKey::MapAdded(key) = request.item
        && admission.states.quest_callbacks.is_burning(key)
    {
        return fuse_push::push(admission, actor, command, request, &permit, key).await;
    }
    if matches!(request.item, ItemKey::MapBase { .. } | ItemKey::MapAdded(_)) {
        let result =
            map_pickup::move_map_item(admission, actor, command, request, &permit, None).await;
        if result == LoopMoveResult::Committed {
            admission
                .states
                .browse_fields
                .committed_move(request.item, None);
        }
        return result;
    }
    let (item, inbox_entry) = match request.item {
        ItemKey::Instance(item) => (item, false),
        ItemKey::InboxEntry(item) => (item, true),
        _ => return refused(LoopMoveRefusal::NotSupported),
    };
    let (native, pins, index, expected, encounter_pending) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        let dead = states.is_dead(actor);
        let pending = states.has_pending_spell_commit(actor, command.game_session_id);
        drop(states);
        let native = native_for_move(&runtime, admission.active_generation, dead, pending);
        let index = pinned_index(&runtime, admission.active_generation);
        let pin = runtime.content_pin();
        let content_digest = pin.server_artifact_digest();
        let frame_digest = pin.frame_binding_digest();
        let pins = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            &admission.movement_cells,
            actor,
        )
        .map(|at| {
            (
                at.map.overlay.base().clone(),
                (at.at.x, at.at.y, at.at.floor),
                frame_digest,
                content_digest,
            )
        });
        (
            native,
            pins,
            index,
            runtime.read_actor_position(actor),
            admission
                .host
                .has_pending_quest_callback(command.game_session_id),
        )
    };
    let Some(native) = native else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Some(fence) = command.item_fence else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    if inbox_entry {
        if !withdraws_inbox_entry(&request) {
            return refused(LoopMoveRefusal::NotSupported);
        }
        if !admission.host.at_locker(actor, fence).await {
            return LoopMoveResult::TooFar;
        }
        use crate::durability::item_loop_move::DepotSearchRetrieval;
        let reference = CommandRef::new(command.game_session_id, command_id);
        admission.host.mark_item_mutation(
            reference,
            super::session_ingress::ItemMutationReceipt::InboxWithdrawal(item),
        );
        let result = admission
            .root
            .withdraw_mail_root(
                &permit,
                admission.character,
                admission.holder,
                fence,
                reference,
                &NativeItemWeights(native).for_admission(&admission.0),
                item,
            )
            .await;
        return match result {
            Ok(Ok(DepotSearchRetrieval::NotFound)) => refused(LoopMoveRefusal::Stale),
            Ok(Ok(DepotSearchRetrieval::Retrieved(0))) => refused(LoopMoveRefusal::NoRoom),
            Ok(Ok(DepotSearchRetrieval::Retrieved(_))) => LoopMoveResult::Committed,
            Ok(Err(error)) => refused(error),
            Err(error) => super::checkout_outcome(&error)
                .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy),
        };
    }
    drop(permit);
    // The overlay is read outside the lane. Ground moves recheck its epoch
    // when they regain the lane.
    let has_ground_projection = pins.is_some() && index.is_some();
    let ground_epoch = admission.states.loop_ground.epoch();
    let ground_current = || {
        !has_ground_projection
            || (ground_epoch.is_some() && ground_epoch == admission.states.loop_ground.epoch())
    };
    // ITEM-MOVE-2b: an item the map view shows on the Ground is a pickup from its cell.
    let ground = match &pins {
        Some((base, ..)) => match super::without_holder_wait(async {
            Ok(loop_ground(admission, base, index).await)
        })
        .await
        {
            Ok(ground) => ground,
            Err(busy) => return LoopMoveResult::HolderBusy(busy),
        },
        None => None,
    };
    #[cfg(any(test, feature = "test-support"))]
    let ground = if FAIL_GROUND_MOVE_READ_ONCE
        .try_with(|fail| fail.replace(false))
        .unwrap_or(false)
    {
        None
    } else {
        ground
    };
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(Some(barrier)) = GROUND_MOVE_READ
        .try_with(|(barrier, paused)| (!paused.replace(true)).then(|| barrier.clone()))
    {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    // An unavailable projection cannot establish that an item is carried.
    if has_ground_projection && ground.is_none() {
        return LoopMoveResult::Busy;
    }
    let pickup = ground
        .as_ref()
        .filter(|_| equipped_slot.is_none())
        .and_then(|ground| ground.ground_entry(&item))
        .map(|(pos, _)| (i32::from(pos.x), i32::from(pos.y), i16::from(pos.floor)));
    let floor_only_corpse = ground.as_ref().is_some_and(|ground| {
        use crate::content::ReferenceItemField::Known;
        if !ground.ground_corpses.contains(&item) {
            return false;
        }
        ground
            .facts
            .get(&item)
            .and_then(|facts| {
                let MapDefinition::Item(reference) = facts.definition else {
                    return None;
                };
                let (key, revision) = index?.definition_at(reference)?;
                native.item_policy(key, revision)
            })
            .is_some_and(|policy| {
                matches!(&policy.record().semantics.physical, Known(physical)
            if physical.movable == Known(true) && physical.pickupable == Known(false))
            })
    });
    let heavy = ground.as_ref().is_some_and(|ground| {
        ground.facts.get(&item).is_some_and(|facts| {
            let MapDefinition::Item(reference) = facts.definition else {
                return false;
            };
            index
                .and_then(|index| index.definition_at(reference))
                .is_some_and(|(key, revision)| is_heavy(native, key, revision))
        })
    });
    let mut permit = if equipped_slot.is_some()
        || pickup.is_some()
        || matches!(request.target, LoopTarget::Ground(_))
    {
        let permit = match move_lane(admission, equipped_slot).await {
            Ok(permit) => permit,
            Err(result) => return result,
        };
        let (runtime, states) = ground_teleport::move_guards(admission).await;
        if admission
            .host
            .source_boss_publishing(command.game_session_id)
            || !item_move_current(
                admission,
                &runtime,
                &states,
                actor,
                fence,
                native,
                encounter_pending,
            )
            || runtime.read_actor_position(actor) != expected
        {
            return refused(LoopMoveRefusal::Stale);
        }
        if !ground_current() {
            return LoopMoveResult::Busy;
        }
        Some(permit)
    } else {
        None
    };
    let actor_at = pins.as_ref().map(|(_, at, ..)| *at);
    let pickup_cell = match (pickup, actor_at) {
        (Some(cell), Some(at)) if in_reach(at, cell) => {
            ground.as_ref().and_then(|ground| ground.pickup_cell(&item))
        }
        (Some(_), _) => return LoopMoveResult::TooFar,
        (None, _) => None,
    };
    let mut teleport_hops = None;
    // Terrain transforms share the lane. Resolve every destination mechanic
    // against the live map after reacquiring it.
    let (mailbox, ring_target, seed_target, assembly_target) = if equipped_slot.is_none()
        && let (LoopTarget::Ground(to), Some(index), Some(map), Some((.., digest))) =
            (request.target, index, admission.host.bundle_map(), &pins)
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        ) {
        (
            oteryn_gameplay_dispatch_core::gameplay_transport::mail::mailbox::mailbox_at(
                map,
                index,
                TilePos { x, y, floor },
            ),
            dreamer_ring::target(map, to, *digest, admission.reset_epoch),
            seed_drop::target(map, ground.as_deref(), to, *digest, admission.reset_epoch),
            floor_assembly::target(map, to, *digest, admission.reset_epoch),
        )
    } else {
        (None, None, None, None)
    };
    let dreamer_throw = pickup.is_none()
        && ring_target.is_some()
        && matches!((actor_at, request.target), (Some(at), LoopTarget::Ground(to))
            if dreamer_ring::entrance_throw(at, to));
    let command_ref = CommandRef::new(command.game_session_id, command_id);
    let destination = match request.target {
        LoopTarget::MainBackpack => LoopDestination::MainBackpack,
        LoopTarget::Container(ItemKey::Instance(container)) => {
            LoopDestination::Container(container)
        }
        LoopTarget::Container(_) => return refused(LoopMoveRefusal::NotSupported),
        LoopTarget::Ground(to) => {
            let Some((base, at, frame_digest, content_digest)) = &pins else {
                return refused(LoopMoveRefusal::NotSupported);
            };
            let position = if dreamer_throw {
                source_drop_cell(base, *at, to).map(|_| None)
            } else if floor_only_corpse {
                // Crystal 201189f8 item.hpp:331 and game.cpp:2054: floor-only
                // items have a two-tile throw range, with a clear source-to-target path.
                const THROW_RANGE: u32 = 2;
                if at.2 != to.floor
                    || at.0.abs_diff(to.x) > THROW_RANGE
                    || at.1.abs_diff(to.y) > THROW_RANGE
                {
                    return LoopMoveResult::TooFar;
                }
                let clear = ground
                    .as_deref()
                    .zip(admission.host.bundle_map())
                    .zip(pickup)
                    .is_some_and(|((scene, map), from)| corpse_throw_clear(scene, map, from, to));
                if !clear {
                    return refused(LoopMoveRefusal::Blocked);
                }
                source_drop_cell(base, *at, to)
                    .and_then(|_| ground_teleport::route(&admission.movement_cells, to))
            } else if heavy && !within_heavy_throw(*at, to) {
                return LoopMoveResult::TooFar;
            } else {
                let from = pickup.unwrap_or(*at);
                ground_teleport::drop_position(base, &admission.movement_cells, *at, to).and_then(
                    |hops| {
                        let clear = in_reach(from, (to.x, to.y, to.floor))
                            || ground
                                .as_deref()
                                .zip(admission.host.bundle_map())
                                .is_some_and(|(scene, map)| throw_clear(scene, map, from, to));
                        clear
                            .then_some(hops)
                            .ok_or(LoopMoveResult::Refused(LoopMoveRefusal::Blocked))
                    },
                )
            };
            teleport_hops = match position {
                Ok(hops) => hops,
                Err(result) => return result,
            };
            if ground
                .as_deref()
                .zip(admission.host.bundle_map())
                .is_some_and(|(scene, map)| {
                    tile_is_full(scene.overlay(), &scene.facts(&map.facts), to)
                })
            {
                return refused(LoopMoveRefusal::Blocked);
            }
            if teleport_hops.is_none()
                && !floor_only_corpse
                && !dreamer_throw
                && let Some(mailbox) = mailbox
                && let Some(posted) = admission
                    .host
                    .post_moved(fence, command_ref, item, mailbox)
                    .await
            {
                *receipt_owner = LoopMoveReceiptOwner::Mail;
                drop(permit);
                return posted;
            }
            LoopDestination::Ground(LoopGround {
                spatial_position: ground_cell(to.x, to.y, to.floor),
                map_revision: map_revision(base),
                content_revision: sha256_revision(*content_digest),
                placement_context: frame_digest.to_vec(),
            })
        }
    };
    let touches_ground = pickup_cell.is_some() || matches!(destination, LoopDestination::Ground(_));
    // The current arrival owner observes native map coordinates. Preserve the
    // projected source's exact custody bytes, including an unmoved native corpse.
    let loop_request = LoopMoveRequest {
        item,
        count: request.count,
        pickup_cell,
        destination,
    };
    // Native tile teleports take precedence over the entry tile's AddItem scripts.
    let (ring_target, seed_target, assembly_target) = if teleport_hops.is_some() {
        (None, None, None)
    } else {
        (ring_target, seed_target, assembly_target)
    };
    let Some(mut permit) = permit.take() else {
        let weights = NativeItemWeights(native).for_pickup(&admission.0, fence.game_session_id);
        let reprove = || {
            use crate::durability::DurabilityError;
            let Some(_permit) = admission.spell_lane.try_acquire_unparked() else {
                return Err(DurabilityError::RootNotReady);
            };
            let (Ok(runtime), Ok(states)) = (
                admission.runtime.try_lock(),
                admission.states.spell_states.try_lock(),
            ) else {
                return Err(DurabilityError::RootNotReady);
            };
            if admission.host.source_boss_publishing(fence.game_session_id) {
                return Err(DurabilityError::RootNotReady);
            }
            Ok(item_move_current(
                admission,
                &runtime,
                &states,
                actor,
                fence,
                native,
                encounter_pending,
            ))
        };
        let committed = admission
            .root
            .commit_carried_item_loop_move(
                admission.character,
                admission.holder,
                (&fence, command_ref),
                &weights,
                (loop_request.clone(), request.slot),
                &reprove,
            )
            .await;
        if matches!(committed, Ok(Ok(_))) {
            admission
                .states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
        }
        let result = loop_move_commit_result(committed);
        // The writer proves carried custody in SQL. If it refused and the
        // projection changed, retry the source lookup for a possible pickup.
        if result == refused(LoopMoveRefusal::Stale) && !ground_current() {
            return LoopMoveResult::Busy;
        }
        if result == refused(LoopMoveRefusal::Stale)
            && let Some(moved) = move_in_ground_container(
                admission,
                actor,
                (fence, command_ref),
                (native, index),
                encounter_pending,
                (loop_request, request.slot),
            )
            .await
        {
            return moved;
        }
        return result;
    };
    let seed_target = if seed_target.is_some() {
        match admission
            .root
            .item_loop_is_seed(
                &permit,
                admission.character,
                admission.holder,
                fence,
                &NativeItemWeights(native).for_admission(&admission.0),
                crate::durability::item_loop_move::SeedDropProbe {
                    command: command_ref,
                    item,
                },
            )
            .await
        {
            Ok(true) => seed_target,
            Ok(false) => None,
            Err(error) => {
                return super::checkout_outcome(&error)
                    .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy);
            }
        }
    } else {
        None
    };
    let mut ground_change = GroundChange(touches_ground.then_some(&admission.states.loop_ground));
    let ground_add = if !dreamer_throw
        && teleport_hops.is_none()
        && let LoopTarget::Ground(to) = request.target
    {
        ground_add::commit(
            admission,
            &permit,
            fence,
            command_ref,
            &NativeItemWeights(native).with_wheel(admission.premium_coordinator),
            &loop_request,
            to,
        )
        .await
    } else {
        None
    };
    let arrival_result = if !dreamer_throw
        && equipped_slot.is_none()
        && teleport_hops.is_none()
        && ground_add.is_none()
    {
        admission
            .commit_elemental_arrival(
                &mut permit,
                actor,
                command,
                native,
                &loop_request,
                ground.as_deref(),
            )
            .await
    } else {
        ground_add
    };
    let ordinary_move = arrival_result.is_none();
    let mut ring_opened = false;
    let ring_result = match (arrival_result.is_none(), ring_target.as_ref()) {
        (true, Some(prepared)) => {
            admission
                .root
                .commit_item_loop_dreamer_ring(
                    &permit,
                    admission.character,
                    admission.holder,
                    fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(&admission.0),
                    loop_request.clone(),
                    prepared.target.clone(),
                )
                .await
        }
        _ => Ok(None),
    };
    let seed_result = match arrival_result {
        Some(result) => result.map(Some),
        None => match ring_result {
            Ok(Some(Ok((receipt, opened)))) => {
                ring_opened = opened;
                Ok(Some(Ok(receipt)))
            }
            Ok(Some(Err(refusal))) => Ok(Some(Err(refusal))),
            Err(error) => Err(error),
            Ok(None) if dreamer_throw => return LoopMoveResult::TooFar,
            Ok(None) => match seed_target {
                Some(target) => {
                    admission
                        .root
                        .commit_item_loop_seed_drop(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            CommandRef::new(command.game_session_id, command_id),
                            &NativeItemWeights(native).for_admission(&admission.0),
                            loop_request.clone(),
                            target,
                        )
                        .await
                }
                None => Ok(None),
            },
        },
    };
    let weights = NativeItemWeights(native).for_pickup(&admission.0, fence.game_session_id);
    if equipped_slot.is_some()
        && let Err(result) = checkpoint_drag_equipment(admission, actor, command, budget).await
    {
        ground_change.0 = None;
        return result;
    }
    let committed = match seed_result {
        Ok(Some(result)) => Ok(result),
        Ok(None) if let Some(from) = equipped_slot => {
            let proof = match (teleport_hops.as_deref(), request.target, &pins) {
                (Some(hops), LoopTarget::Ground(entry), Some((base, origin, frame, _))) => {
                    Some(ground_teleport::GroundDropProof {
                        actor,
                        fence,
                        origin: *origin,
                        entry,
                        hops: Some(hops),
                        script: None,
                        control_lost: None,
                        source: ground.as_deref().map(|scene| ground_teleport::DropSource {
                            from: *origin,
                            scene,
                            floor_only_corpse: false,
                        }),
                        bundle: base.digest(),
                        frame: *frame,
                    })
                }
                _ => None,
            };
            let current = proof.as_ref().map(|proof| move || proof.current(admission));
            let hops: Vec<_> = teleport_hops
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|at| ground_cell(at.x, at.y, at.floor))
                .collect();
            admission
                .root
                .commit_equipped_item_loop_move(
                    &permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    command_ref,
                    &weights,
                    loop_request,
                    (from, request.slot),
                    &hops,
                    current.as_ref().map(|check| {
                        check as &crate::durability::item_loop_move::GroundMoveCommitCheck<'_>
                    }),
                )
                .await
        }
        Ok(None) if assembly_target.is_some() => {
            let Some(target) = assembly_target else {
                return refused(LoopMoveRefusal::Rejected);
            };
            admission
                .root
                .commit_item_loop_floor_assembly(
                    &permit,
                    admission.character,
                    admission.holder,
                    fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(&admission.0),
                    native,
                    loop_request,
                    target,
                )
                .await
        }
        Ok(None)
            if let (Some(hops), LoopTarget::Ground(entry), Some((base, origin, frame, _))) =
                (teleport_hops.as_deref(), request.target, &pins) =>
        {
            let proof = ground_teleport::GroundDropProof {
                actor,
                fence,
                origin: *origin,
                entry,
                hops: Some(hops),
                script: None,
                control_lost: None,
                source: ground.as_deref().map(|scene| ground_teleport::DropSource {
                    from: pickup.unwrap_or(*origin),
                    scene,
                    floor_only_corpse,
                }),
                bundle: base.digest(),
                frame: *frame,
            };
            ground_teleport::commit(
                admission,
                &permit,
                &fence,
                command_ref,
                &weights,
                loop_request,
                request.slot,
                hops,
                &|| proof.current(admission),
            )
            .await
        }
        // Capability 510: the placed entry takes the requested slot in the same transaction.
        Ok(None) => match request.slot {
            Some(slot) => {
                admission
                    .root
                    .commit_item_loop_move_to_slot(
                        &permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        command_ref,
                        &weights,
                        loop_request,
                        slot,
                    )
                    .await
            }
            None => {
                admission
                    .root
                    .commit_item_loop_move(
                        &permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        command_ref,
                        &weights,
                        loop_request,
                    )
                    .await
            }
        },
        Err(error) => Err(error),
    };
    if matches!(committed, Ok(Ok(_))) {
        super::record_committed();
    }
    use super::session_ingress::WriteState;
    if matches!(committed, Ok(Ok(_))) {
        admission
            .states
            .command_ingress
            .record_write(command_ref, WriteState::Committed);
    } else if matches!(
        committed,
        Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
    ) {
        admission
            .states
            .command_ingress
            .record_write(command_ref, WriteState::IssuedUnknown);
    }
    #[cfg(any(test, feature = "test-support"))]
    if ring_opened
        && dreamer_ring::interrupted_after_commit(command.game_session_id, command.command_id)
    {
        return LoopMoveResult::Unknown;
    }
    if ring_opened
        && let Some(prepared) = ring_target.as_ref()
        && !admission
            .host
            .bundle_map()
            .is_some_and(|map| dreamer_ring::publish(map, prepared))
    {
        return LoopMoveResult::Unknown;
    }
    // Consequence metadata is returned only after the physical transaction commits.
    // Replay and ordinary drops carry none, so neither can repeat source presentation.
    if let Ok(Ok(receipt)) = &committed
        && !receipt.replayed
        && let Some(effect) = receipt.floor_effect
        && let LoopTarget::Ground(to) = request.target
        && let Some(map) = admission.host.bundle_map()
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        )
    {
        map.facts
            .emit_movement_effect(TilePos { x, y, floor }, effect);
    }
    if let Ok(Ok(receipt)) = &committed
        && !receipt.replayed
        && let Some((item, subtype)) = &receipt.ground_fluid
        && let LoopTarget::Ground(to) = request.target
        && let Some(map) = admission.host.bundle_map()
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        )
    {
        admission
            .host
            .publish_quest_ground_add(map, TilePos { x, y, floor }, Some(item), *subtype);
    }
    // Publish the tile-order event while the same Channel lane still excludes
    // observers. Even pickup + re-drop between two view polls must append the item.
    let ground_position = match (request.target, &committed) {
        (LoopTarget::Ground(to), Ok(Ok(receipt))) => Some(
            receipt
                .teleport_landing
                .map_or(to, |(x, y, floor)| WorldTilePosition { x, y, floor }),
        ),
        _ => None,
    };
    if touches_ground && matches!(&committed, Ok(Ok(receipt)) if !receipt.replayed) {
        admission
            .states
            .browse_fields
            .committed_move(request.item, ground_position);
    }
    let replayed_ground =
        touches_ground && matches!(&committed, Ok(Ok(receipt)) if receipt.replayed);
    let fresh_corpse_busy = if touches_ground
        && ordinary_move
        && matches!(&committed, Ok(Ok(receipt)) if !receipt.replayed)
        && admission.runtime.lock().await.has_corpse_item_binding(item)
    {
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = BEFORE_FRESH_CORPSE_PUBLICATION.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        match super::without_holder_wait(publish_current_corpse_custody(admission, fence, item))
            .await
        {
            Ok(Some(())) => None,
            Ok(None) => {
                super::operator_event("event=item_move_projection_failed stage=corpse");
                None
            }
            Err(busy) => Some(busy),
        }
    } else {
        None
    };
    if matches!(committed, Ok(Err(_))) {
        ground_change.0 = None;
    }
    drop(ground_change);
    let refresh_terrain = touches_ground && matches!(committed, Ok(Ok(_)));
    let parchment_removed = matches!(committed, Ok(Ok(_))) && pickup == Some(parchment::position());
    if touches_ground && !matches!(committed, Ok(Err(_))) {
        admission.states.loop_ground.invalidate();
    }
    if parchment_removed && !parchment::publish(admission, fence).await {
        return LoopMoveResult::Unknown;
    }
    let result = finish_drag_equipment(
        admission,
        actor,
        command,
        budget,
        equipped_slot,
        loop_move_commit_result(committed),
    )
    .await;
    drop(permit);
    // Only reconcile the projection after commit. If the holder budget expires,
    // keep the original command outstanding so replay reads the committed receipt.
    let publication = if replayed_ground {
        match read_loop_move_receipt(admission, budget, fence, command_ref).await {
            Ok(super::ReceiptOutcome::Committed((LoopMoveReplay::Moved, Some(item), ..))) => {
                retry_corpse_custody_publication(admission, budget, fence, item).await
            }
            Ok(super::ReceiptOutcome::Committed((LoopMoveReplay::Moved, None, ..))) => Ok(Some(())),
            Ok(
                super::ReceiptOutcome::NotIssued
                | super::ReceiptOutcome::ReceiptReadFailed(_)
                | super::ReceiptOutcome::IssuedUnknown(_)
                | super::ReceiptOutcome::Committed((
                    LoopMoveReplay::Absent | LoopMoveReplay::Conflicting,
                    ..,
                )),
            ) => Ok(None),
            Err(busy) => Err(busy),
        }
    } else if let Some(busy) = fresh_corpse_busy {
        if budget
            .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
            .await
        {
            retry_corpse_custody_publication(admission, budget, fence, item).await
        } else {
            Err(busy)
        }
    } else {
        Ok(Some(()))
    };
    match publication {
        Ok(Some(())) => {}
        Ok(None) => super::operator_event("event=item_move_projection_failed stage=corpse"),
        Err(busy) => {
            super::park_command(busy);
            return LoopMoveResult::Unknown;
        }
    }
    if refresh_terrain {
        admission.host.refresh_terrain_tools().await;
    }
    // ATTACK-2: a moved item may have been the swing weapon's container; the next swing reads
    // the equipment again.
    admission
        .states
        .attack
        .lock()
        .await
        .forget_weapon(actor, command.game_session_id);
    result
}

/// An inbox entry goes whole into the main backpack. A requested slot of the view does not refuse
/// the withdrawal: it puts the entry first.
fn withdraws_inbox_entry(request: &LoopMove) -> bool {
    request.target == LoopTarget::MainBackpack && request.count.is_none()
}

#[cfg(test)]
mod inbox_entry_tests {
    use super::{ItemKey, LoopMove, LoopTarget, withdraws_inbox_entry};

    #[test]
    fn a_backpack_slot_does_not_refuse_an_inbox_withdrawal() {
        let request = |target, count, slot| LoopMove {
            item: ItemKey::InboxEntry([7; 16]),
            count,
            target,
            slot,
        };
        assert!(withdraws_inbox_entry(&request(
            LoopTarget::MainBackpack,
            None,
            Some(2)
        )));
        assert!(!withdraws_inbox_entry(&request(
            LoopTarget::MainBackpack,
            Some(1),
            None
        )));
        assert!(!withdraws_inbox_entry(&request(
            LoopTarget::Container(ItemKey::Instance([8; 16])),
            None,
            None
        )));
    }
}
