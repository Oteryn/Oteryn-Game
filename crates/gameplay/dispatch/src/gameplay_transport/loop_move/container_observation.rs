#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CONTAINER_USE_CHECKOUT_PROBE:
        std::cell::Cell<Option<std::sync::Arc<super::composed_admission::HolderCheckoutProbe>>>;
}

async fn observe_loop_container(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    container: [u8; 16],
) -> Option<ContainerObservation> {
    match admission.remembered_container(&fence, container).await {
        Remembered::Known(read) => {
            let index = {
                let runtime = admission.runtime.lock().await;
                if runtime
                    .player_control_facts(actor, fence.game_session_id)
                    .is_err()
                {
                    return Some(ContainerObservation::Gone);
                }
                pinned_index(&runtime, admission.active_generation)?
            };
            let native = admission.active_generation?.native_gameplay()?;
            return shown_container(native, index, &read, true, true, None);
        }
        Remembered::Behind => return None,
        Remembered::Stored => {}
    }
    // Retain the Channel lane across current position and durable custody reads.
    // The resulting view is historical data, never permission for a later write.
    let permit = crate::gameplay_transport::flag_lane_checkout(
        admission.try_spell_lane_permit().await.checkout_outcome(),
    )?;
    if admission
        .runtime
        .lock()
        .await
        .player_control_facts(actor, fence.game_session_id)
        .is_err()
    {
        return Some(ContainerObservation::Gone);
    }
    let index = pinned_index(
        &*admission.runtime.lock().await,
        admission.active_generation,
    )?;
    let native = admission.active_generation?.native_gameplay()?;
    #[cfg(test)]
    let probe = CONTAINER_USE_CHECKOUT_PROBE
        .try_with(std::cell::Cell::take)
        .ok()
        .flatten();
    #[cfg(test)]
    if let Some(probe) = &probe {
        probe.pause().await;
    }
    let carried = admission
        .root
        .read_item_loop_container(admission.character, fence.character_id, container)
        .await;
    #[cfg(test)]
    if matches!(&carried, Err(error) if error.is_holder_unavailable())
        && let Some(probe) = &probe
    {
        probe.blocked();
    }
    let carried = carried.map_err(super::flag_checkout).ok()?;
    let is_carried = carried.is_some();
    let mut browse_parent = None;
    let (read, reachable) = if let Some(read) = carried {
        (read, true)
    } else {
        // Carried views use the Character owner's custody read, including for
        // sessions admitted without a fresh-admission receipt. Only the new
        // Ground path needs the fresh-session proof for external reach.
        let current = super::FreshAdmissionStore::from_root(admission.root.clone())
            .current_session_at(fence.game_session_id)
            .await
            .map_err(super::flag_checkout)
            .ok()?
            .0;
        if current.session_state() != super::GameSessionState::Active
            || super::item_fence_of(current) != Some(fence)
        {
            return Some(ContainerObservation::Gone);
        }
        let (base, at, content_revision, placement_context) = {
            let mut runtime = admission.runtime.lock().await;
            let pin = runtime.content_pin();
            let content_revision = sha256_revision(pin.server_artifact_digest());
            let placement_context = pin.frame_binding_digest().to_vec();
            let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
            (
                at.map.overlay.base().clone(),
                (at.at.x, at.at.y, at.at.floor),
                content_revision,
                placement_context,
            )
        };
        let overlay = loop_ground_in_lane(admission, &permit, &base, index)
            .await
            .map_err(|error| {
                if let LaneGroundError::HolderBusy(busy) = error {
                    super::flag_busy(busy);
                }
            })
            .ok()?;
        let Some(root) = admission
            .root
            .read_item_loop_ground_container_root(admission.character, fence, container)
            .await
            .map_err(super::flag_checkout)
            .ok()?
        else {
            return Some(ContainerObservation::Gone);
        };
        let Some((cell, _)) = overlay.ground_entry(&root) else {
            return Some(ContainerObservation::Gone);
        };
        browse_parent = Some(ItemKey::BrowseField {
            x: i32::from(cell.x),
            y: i32::from(cell.y),
            floor: -i16::from(cell.floor),
        });
        let reachable = in_reach(
            at,
            (i32::from(cell.x), i32::from(cell.y), i16::from(cell.floor)),
        );
        let Some(read) = admission
            .root
            .read_item_loop_ground_container(
                admission.character,
                fence,
                container,
                root,
                LoopGround {
                    spatial_position: ground_cell(
                        i32::from(cell.x),
                        i32::from(cell.y),
                        i16::from(cell.floor),
                    ),
                    map_revision: map_revision(&base),
                    content_revision,
                    placement_context,
                },
            )
            .await
            .map_err(super::flag_checkout)
            .ok()?
        else {
            return Some(ContainerObservation::Gone);
        };
        (read, reachable)
    };
    // Ground custody reads can wait on physical item/location locks while
    // reconnect advances the durable session. Recheck before publishing.
    if !is_carried {
        let current = super::FreshAdmissionStore::from_root(admission.root.clone())
            .current_session_at(fence.game_session_id)
            .await
            .map_err(super::flag_checkout)
            .ok()?
            .0;
        if current.session_state() != super::GameSessionState::Active
            || super::item_fence_of(current) != Some(fence)
        {
            return Some(ContainerObservation::Gone);
        }
    }
    if admission
        .runtime
        .lock()
        .await
        .player_control_facts(actor, fence.game_session_id)
        .is_err()
    {
        return Some(ContainerObservation::Gone);
    }
    shown_container(native, index, &read, is_carried, reachable, browse_parent)
}

fn shown_container(
    native: &crate::content::native_gameplay::NativeGameplayState,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    read: &crate::durability::item_loop_move::LoopContainer,
    is_carried: bool,
    reachable: bool,
    browse_parent: Option<ItemKey>,
) -> Option<ContainerObservation> {
    let capacity = generation_item_facts(native, &read.container.definition)
        .ok()
        .and_then(|facts| facts.container_capacity)
        .and_then(|capacity| u8::try_from(capacity).ok())
        .filter(|capacity| (1..=MAX_CONTAINER_VIEW_ENTRIES).contains(&usize::from(*capacity)));
    let Some(capacity) = capacity else {
        // USE uses NotAContainer as evidence of carried custody for consumption.
        return Some(if is_carried {
            ContainerObservation::NotAContainer
        } else {
            ContainerObservation::Gone
        });
    };
    if !reachable {
        return Some(ContainerObservation::TooFar);
    }
    let entries = read
        .entries
        .iter()
        .take(usize::from(capacity))
        .map(|entry| {
            Some(ViewItem {
                appearance_id: super::item_view::appearance_of(&entry.item.definition),
                key: ItemKey::Instance(entry.item.item_instance_id),
                item_definition_ref: definition_ref(index, &entry.item.definition)?,
                count: NonZeroU32::new(entry.item.quantity)?,
                sub_type: read
                    .fluids
                    .get(&entry.item.item_instance_id)
                    .copied()
                    .map_or(0, u32::from),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ContainerObservation::Container {
        carried: is_carried,
        parent: read.parent.map(ItemKey::Instance).or(browse_parent),
        capacity,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forge_world_open_projection_handles_cold_held_and_parked_states()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::gameplay_transport::{
            actor_spell::tests::runtime_with_player, forge_world_open::stack_projection,
        };
        use oteryn_protocol_oteryn::forge_world_open::Status;

        let (runtime, _, session) = runtime_with_player(0x57);
        let scope = runtime.binding().runtime_scope();
        let lane = SpellLane::for_scope(scope);
        let (bytes, pins) = crate::map::boot::tests::bundle();
        let base = Arc::new(crate::map::load(&bytes, &pins)?);
        let cache = LoopGroundCache::default();
        let lookup = || stack_projection(&lane, &runtime, &cache, &base);
        assert_eq!(lookup().err(), Some(Status::Busy), "cold cache");
        assert!(lane.try_acquire_unparked().is_some());

        let pin = runtime.content_pin();
        let projection = Arc::new(LoopGroundOverlay {
            rows: Arc::default(),
            seal_reset_at: None,
            drops_lost: 0,
            overlay: ChannelOverlay::for_scope(base.clone(), scope),
            facts: HashMap::new(),
            ordinals: HashMap::new(),
            native_pickup_cells: HashMap::new(),
            ground_corpses: HashSet::new(),
            player_corpses: HashSet::new(),
            field_pin: (
                pin.server_artifact_digest(),
                pin.frame_binding_digest(),
                runtime.binding().scope_generation().get(),
            ),
            taken_sources: Default::default(),
            ground_push_definition: None,
        });
        cache.store(cache.epoch().ok_or("cache epoch")?, &projection);
        let (observation, current) =
            lookup().map_err(|status| format!("warm cache: {status:?}"))?;
        assert!(Arc::ptr_eq(&current, &projection));
        drop(observation);

        let mut permit = lane.try_acquire_unparked().ok_or("free writer lane")?;
        assert_eq!(lookup().err(), Some(Status::Busy), "held lane");
        let attempt = CommandRef::new(session, CommandId::new(1)?);
        permit
            .open_commit_window(attempt, |attempt| Box::new(attempt))
            .park();
        drop(permit);

        assert_eq!(lookup().err(), Some(Status::Busy), "parked lane");
        let Err(unresolved) =
            tokio::time::timeout(std::time::Duration::from_secs(1), lane.acquire()).await?
        else {
            return Err("Forge lookup consumed the parked attempt".into());
        };
        let (_, parked) = unresolved.into_resolution();
        assert_eq!(parked.downcast_ref(), Some(&attempt));
        Ok(())
    }

    #[test]
    fn sewer_ground_projection_retains_callback_identity_and_pinned_removal()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::tests as fixture;
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let facts = crate::map::facts::BundleFacts::palette(&bundle.manifest, |key| {
            fixture::items(if key == "oteryn:item.tibia.i435" {
                "item:coin"
            } else {
                key
            })
        })
        .map_err(|error| format!("{error:?}"))?;
        let pos = TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        let pinned = facts.pinned();
        let ground = HashMap::new();
        let projection = LoopGroundFacts {
            inner: &pinned,
            ground: &ground,
            ground_push_definition: None,
        };
        let entries = projection.movement_items(pos);
        assert_eq!(entries, facts.movement_items(pos));
        let [entry] = entries.as_slice() else {
            return Err("one sewer".into());
        };
        let view::EntrySource::Added(id) = entry.source else {
            return Err("added sewer".into());
        };
        assert_eq!(projection.movement_item(id.get()), Some((pos, id)));
        assert!(facts.remove_movement_item(pos, id.get(), 435));
        assert_eq!(
            projection.movement_items(pos),
            entries,
            "pinned map retains the issued handle"
        );
        let current = LoopGroundFacts {
            inner: &facts,
            ground: &ground,
            ground_push_definition: None,
        };
        assert!(current.movement_items(pos).is_empty());
        assert_eq!(
            current.movement_item(id.get()),
            None,
            "removed handle is stale"
        );
        Ok(())
    }

    #[test]
    fn committed_corpse_survives_owner_generation_but_not_foreign_frame_or_scope()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::item_loop_move::LoopGroundItem;
        use crate::durability::item_mint::{GroundItemInstance, GroundPlacement};
        use crate::foundation::WorldId;
        let id = |tag| [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world = WorldId::decode(&id(1))?;
        let scope = crate::foundation::RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(2),
        };
        let index = ItemDefinitionIndex::decode(br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"],["oteryn:item.tibia.i48416","definition-r1"]]}"#)?;
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            ("oteryn:item.tibia.i48416", 1),
            ("oteryn:item.tibia.i3031", 0),
        );
        let base = Arc::new(crate::map::load(&bytes, &pins)?);
        let pin = ([7; 32], [8; 32], 2);
        let item = LoopGroundItem {
            native_corpse: true,
            player_corpse: false,
            source_native_ground: false,
            source_plain_corpse: false,
            field_collision: None,
            stack_ordinal: 1,
            item: GroundItemInstance {
                item_instance_id: id(3),
                world_id: world,
                runtime_scope: scope,
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i48416".into(),
                    revision_ref: "definition-r1".into(),
                },
                quantity: 1,
                runtime_scope_ownership_generation: 1,
                ground: GroundPlacement {
                    spatial_position: ground_cell(1, 0, 7),
                    corpse_ref: vec![1],
                    map_revision: sha256_revision(
                        Sha256::digest(map_revision(&base).as_bytes()).into(),
                    ),
                    content_revision: sha256_revision(pin.0),
                    native_room_placement_context: pin.1.to_vec(),
                },
                minted_transaction_id: id(4),
            },
        };
        let tile = TilePos {
            x: 1,
            y: 0,
            floor: -7,
        };
        let project = |item| {
            LoopGroundOverlay::build_with_native(base.clone(), scope, &index, pin, vec![item], None)
        };
        assert!(
            project(item.clone()).overlay().has_added_item(tile),
            "accepted corpse history survives owner replacement"
        );
        assert_eq!(
            project(item.clone()).pickup_cell(&id(3)),
            Some(ground_cell(1, 0, 7))
        );
        let mut moved = item.clone();
        moved.item.ground.map_revision = map_revision(&base);
        moved.item.ground.spatial_position = ground_cell(1, 0, -7);
        assert!(
            project(moved.clone()).overlay().has_added_item(tile),
            "an ordinary ground move keeps the same corpse visible in map coordinates"
        );
        let moved_view = Arc::new(project(moved.clone()));
        assert_eq!(moved_view.pickup_cell(&id(3)), Some(ground_cell(1, 0, -7)));
        assert!(
            !moved_view
                .facts
                .get(&id(3))
                .ok_or("moved corpse facts")?
                .pickupable
        );
        let cache = LoopGroundCache::default();
        cache.store(cache.cached().0, &moved_view);
        cache.reconcile_ground_corpses(scope, &std::collections::BTreeSet::from([id(3)]));
        assert!(cache.cached().1.is_some());
        cache.reconcile_ground_corpses(scope, &std::collections::BTreeSet::new());
        assert!(
            cache.cached().1.is_none(),
            "the timer removes a stale relocated corpse"
        );
        moved.item.ground.native_room_placement_context = vec![9; 32];
        assert!(!project(moved).overlay().has_added_item(tile));
        let mut foreign = item.clone();
        foreign.item.ground.native_room_placement_context = vec![9; 32];
        assert!(!project(foreign).overlay().has_added_item(tile));
        let mut foreign = item.clone();
        foreign.item.runtime_scope = crate::foundation::RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(5),
        };
        assert!(!project(foreign).overlay().has_added_item(tile));
        let mut future = item.clone();
        future.item.runtime_scope_ownership_generation = pin.2 + 1;
        assert!(
            !project(future).overlay().has_added_item(tile),
            "future owner history is not visible under an older current fence"
        );
        let mut field = item;
        field.native_corpse = false;
        field.field_collision = Some((false, false));
        assert!(
            !project(field.clone()).overlay().has_added_item(tile),
            "fields still require the live owner generation"
        );
        field.item.runtime_scope_ownership_generation = pin.2;
        assert!(
            project(field).overlay().has_added_item(tile),
            "current native fields convert coordinates and revision exactly once"
        );
        Ok(())
    }

    #[test]
    fn projection_retries_only_temporary_holder_refusal() -> Result<(), Box<dyn std::error::Error>>
    {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let attempts = std::cell::Cell::new(0);
                let result = projection_read(
                    || {
                        let attempt = attempts.get() + 1;
                        attempts.set(attempt);
                        std::future::ready(if attempt < 3 { Err(true) } else { Ok(42) })
                    },
                    |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
                )
                .await;
                assert_eq!(result, Some(42));
                assert_eq!(attempts.get(), 3);
                let attempts = std::cell::Cell::new(0);
                let result = projection_read(
                    || {
                        attempts.set(attempts.get() + 1);
                        std::future::ready(Err::<u8, _>(false))
                    },
                    |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
                )
                .await;
                assert_eq!(result, None);
                assert_eq!(
                    attempts.get(),
                    1,
                    "an authority or stored-state refusal is never retried as resource contention"
                );
            });
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn holder_fifo_contract_tests_projection_does_not_wait_inside_lane_attempt() {
        let started = tokio::time::Instant::now();
        let attempts = std::cell::Cell::new(0);
        let outcome = crate::gameplay_transport::without_holder_wait(async {
            Ok(projection_read(
                || {
                    attempts.set(attempts.get() + 1);
                    std::future::ready(Err::<(), _>(true))
                },
                |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
            )
            .await)
        })
        .await;
        assert_eq!(
            outcome,
            Err(crate::gameplay_transport::HolderBusy::for_test())
        );
        assert_eq!(attempts.get(), 1);
        assert_eq!(tokio::time::Instant::now(), started);
    }

    #[test]
    fn the_ground_cell_codec_is_the_item_owners() {
        let cell = ground_cell(1000, 2000, -7);
        let decoded = crate::durability::spell_items_abi::decode_ground_cell(&cell).map_err(|_| ());
        assert_eq!(
            decoded.map(|cell| (cell.x, cell.y, cell.z)),
            Ok((1000, 2000, -7))
        );
    }

    #[test]
    fn reach_is_one_tile_on_the_actors_floor() {
        assert!(in_reach((10, 10, -7), (11, 9, -7)));
        assert!(in_reach((10, 10, -7), (10, 10, -7)));
        assert!(!in_reach((10, 10, -7), (12, 10, -7)));
        assert!(!in_reach((10, 10, -7), (10, 10, -6)));
    }

    #[test]
    fn the_content_revision_is_the_prefixed_digest() {
        let revision = sha256_revision([0xab; 32]);
        assert_eq!(revision.len(), 71);
        assert!(revision.starts_with("sha256:abab"));
    }
}
