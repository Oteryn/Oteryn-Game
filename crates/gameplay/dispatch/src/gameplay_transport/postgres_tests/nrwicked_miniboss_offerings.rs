use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::{
    ComposedFreshAdmission, capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority,
};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, load};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, sync::atomic::Ordering, time::Duration};

#[test]
fn nrwicked_offerings_charge_exact_source_and_reopen_after_despawn_and_cooldown() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(scenario(admin))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "miniboss offering scenario thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "nrwicked_miniboss", true, false).await?;
    let request = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let callback = load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-callback/shared-offering/nrwicked/twisterror")
        .ok_or("Twisterror offering callback")?;
    let source = callback.selector.position.ok_or("offering location")?;
    let encounter = callback
        .effects
        .encounter
        .as_ref()
        .ok_or("miniboss encounter")?;
    let timing = encounter.timing.ok_or("encounter timing")?;
    let rule = timing.shared_offerings.ok_or("offering threshold")?;
    let input = callback.item_on_target.as_ref().ok_or("offering item")?;
    let spawn = encounter.monsters.first().ok_or("miniboss spawn")?.position;
    let start = TilePos {
        x: source.x - 1,
        y: source.y,
        floor: source.floor,
    };
    let initial = Dependencies::new()?;
    let world_id = initial.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed::production_generation_with_pin(world_id, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let room = activated.qualified_room();
    let world = super::source_world_crop::compile_regions(
        TilePos {
            y: spawn.y,
            ..start
        },
        TilePos {
            x: spawn.x,
            ..start
        },
        start,
        native,
        // The published bundle drops provisional scenery on the spawn tile.
        // The offering target and player approach must compile without omissions.
        |diagnostic| {
            diagnostic.floor == source.floor
                && diagnostic.y == source.y
                && (start.x..=source.x).contains(&diagnostic.x)
        },
    )?;
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        crate::spell::SpellBook::new(vec![]).map_err(debug)?,
        8,
    )?;
    let mut owner = deps.owner(&h, &authority);
    owner.movement_cells = (&cells).into();
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("offering USE capabilities")?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "initial offering fence")?
        .ok_or("current initial offering fence")?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    eprintln!("POSTGRES_DATABASE_READY nrwicked_miniboss");
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    let key = oteryn_world_bundle::bundle::placement_key(
        source.floor,
        source.x,
        source.y,
        callback
            .selector
            .ordinal
            .ok_or("offering ordinal")?
            .try_into()?,
    )
    .ok_or("offering placement key")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let item = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", &input.item, "definition-r1"))
        .ok_or("offering item reference")?;
    let offer = Offering {
        position: source,
        item: input.item.clone(),
        count: input.count,
    };
    let base_time: u64 = 1_000_000;
    for count in 0..=rule.threshold {
        let now = base_time + u64::from(count) * 1_000_000;
        owner
            .states
            .test_owner_time
            .store(now + 1, Ordering::Relaxed);
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "offering fence")?
            .ok_or("current offering fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &offer,
            70 + u64::from(count),
            true,
        )
        .await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("world-use clock")?;
        let threshold_payment = count + 1 == rule.threshold;
        if threshold_payment {
            owner
                .states
                .quest_callbacks
                .interrupt_after_commit
                .store(true, Ordering::Release);
        }
        let exchange = || {
            super::item_craft_fixtures::exchange(
                &owner,
                admitted,
                admitted.continuity.next_command_id,
                &payload,
                Some(item),
            )
        };
        let result = if count == 0 {
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            sqlx::query("LOCK TABLE game_character_quest_receipts IN SHARE MODE")
                .execute(&mut *blocker)
                .await?;
            let exchange = exchange();
            tokio::pin!(exchange);
            let waiting = tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                    ).bind(blocker_pid).fetch_one(&h.pool).await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            });
            tokio::select! {
                result = &mut exchange => {
                    return Err(format!("offering USE finished before its PostgreSQL lock wait: {result:?}").into());
                }
                ready = waiting => ready??,
            }
            let runtime_available = owner.runtime.try_lock().is_ok();
            let spells_available = owner.states.spell_states.try_lock().is_ok();
            blocker.rollback().await?;
            let result = exchange.await;
            assert!(
                runtime_available && spells_available,
                "offering USE held the Channel runtime or spell lock during PostgreSQL I/O"
            );
            result
        } else {
            exchange().await
        };
        if threshold_payment {
            assert!(
                result.is_err(),
                "threshold payment acknowledgement was lost"
            );
            assert!(owner.has_pending_quest_callback(admitted.game_session_id));
            assert!(
                owner
                    .reconcile_quest_callbacks(admitted.game_session_id)
                    .await
            );
            owner
                .states
                .command_ingress
                .recover_trade_continuity(&mut admitted)
                .ok_or("recovered offering command continuity")?;
        } else {
            let (next, disposition, _) = result?;
            admitted = next;
            assert_eq!(
                disposition,
                if count < rule.threshold {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Occupied
                }
            );
        }
        assert_eq!(live_creatures(&owner).await?, 0);
    }
    let last_paid = base_time + u64::from(rule.threshold - 1) * 1_000_000;
    let spawned = last_paid + u64::from(timing.spawn_after_ms) * 1_000;
    for (at, expected) in [
        (spawned - 1, 0),
        (spawned, 1),
        (spawned + u64::from(rule.despawn_after_ms) * 1_000, 0),
        (last_paid + u64::from(timing.reset_after_ms) * 1_000, 0),
    ] {
        owner
            .states
            .test_owner_time
            .store(at + 1, Ordering::Relaxed);
        owner.drain_quest_encounter_deadlines().await;
        assert_eq!(live_creatures(&owner).await?, expected);
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("world-use clock")?;
    let (_, retry, _) = super::item_craft_fixtures::exchange(
        &owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(item),
    )
    .await?;
    assert_eq!(
        retry,
        UseDisposition::Committed,
        "the refused offering was retained"
    );
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1 AND cardinality(track_keys)=0 AND NOT completes",
    )
    .bind(&callback.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, i64::from(rule.threshold) + 1);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn live_creatures(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<usize> {
    Ok(owner
        .runtime
        .lock()
        .await
        .current_live_creature_census()
        .map_err(debug)?
        .len())
}
