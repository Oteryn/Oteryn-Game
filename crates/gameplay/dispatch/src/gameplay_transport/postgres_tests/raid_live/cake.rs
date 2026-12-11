//! Real Cake raid placement, physical machine step, durable extraction and replay.
use super::*;
use crate::foundation::MovementLocalPosition;

#[test]
fn w05d_cake_real_raid_step_extracts_without_kill_and_replays_postgres() -> TestResult {
    run_cake_case("cake_real_extraction", CakeCase::Extraction)
}

#[test]
fn w05d_cake_live_first_claim_samples_clock_under_firing_lock_postgres() -> TestResult {
    use oteryn_gameplay_encounter_rules::raid::CHECK_INTERVAL_MS;

    for (label, stored_deadline_ms, already_claimed) in [
        ("cake_live_retained_cutoff", 0, false),
        ("cake_live_extended_cutoff", CHECK_INTERVAL_MS, false),
        ("cake_live_claimed_drains", CHECK_INTERVAL_MS, true),
    ] {
        run_cake_case(label, CakeCase::LiveDeadline { stored_deadline_ms, already_claimed })?;
    }
    Ok(())
}

enum CakeCase {
    Extraction,
    LiveDeadline { stored_deadline_ms: i64, already_claimed: bool },
}

fn run_cake_case(label: &'static str, case: CakeCase) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        assert!(
            std::env::var_os("OTERYN_REQUIRE_PG").is_none(),
            "Cake raid case requires PostgreSQL"
        );
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                crate::bestiary_postgres_harness::runtime()?.block_on(async {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        label,
                        false,
                        false,
                    )
                    .await?;
                    let result = scenario(&h, case).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                })
            };
            run().map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Cake extraction thread")??;
    Ok(())
}
async fn scenario(h: &Harness, case: CakeCase) -> TestResult {
    let started = std::time::Instant::now();
    super::super::reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active native generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let digest = active.identity().server_artifact_digest();
    let at = |x, y| MovementLocalPosition { x, y, floor: 7 };
    let start = at(32345, 31822);
    let player_entry = at(32344, 31821);
    let machine = at(32346, 31822);
    let world = cake_bundle(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        player_entry,
    )?;
    deps.room = activated.qualified_room().clone();
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("Bundle index".into());
    };
    let bundle_digest = index.map().overlay.base().digest();
    let room = deps
        .room
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(deps.admitted.world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: player_entry.x,
                y: player_entry.y,
                floor: player_entry.floor,
            },
        )
        .ok_or("Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        digest,
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (player_entry.x, player_entry.y, player_entry.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        101,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = crate::gameplay_transport::activity_runtime::SharedOwner::Borrowed(&cells);
    owner.reset_epoch = 1;
    let key = ProductionKey::new("oteryn:raid.piece_of_cake").map_err(debug)?;
    let firing = id(91);
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let selected = catalogue
        .get(&key)
        .ok_or("actual Cake catalogue")?
        .select(bundle_digest, firing)
        .map_err(debug)?;
    let stored_deadline_ms = match case {
        CakeCase::Extraction => {
            i64::from(selected.definition.waves.iter().map(|wave| wave.delay_ms).max().ok_or("wave")?)
                + i64::from(selected.definition.despawn_after_ms.unwrap_or(0))
        }
        CakeCase::LiveDeadline { stored_deadline_ms, .. } => stored_deadline_ms,
    };
    seed_cake(h, &owner, &key, firing, bundle_digest, stored_deadline_ms).await?;
    if let CakeCase::LiveDeadline { already_claimed, .. } = case {
        return exercise_live_claim_deadline(h, &owner, &selected, firing, already_claimed).await;
    }
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let now = i64::from(selected.definition.waves[0].delay_ms);
    let wave = h
        .root
        .advance_raid_run(
            &h.node,
            firing,
            owner.channel_id,
            generation,
            selected.definition.clone(),
            now,
        )
        .await?
        .ok_or("real Cake wave")?;
    {
        let probe = at(32381, 31785);
        let permit = owner.optional_spell_lane_permit().await.ok_or("probe lane")?;
        let runtime = deps.runtime.lock().await;
        let objects = deps.door.lock().await;
        let mut tx = h.pool.begin().await?;
        let binding = runtime.binding();
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
                &mut tx,
                &permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(debug)?;
        let room = owner.rooms.gate_monster_ai().ok_or("probe physical room")?;
        let tile = room.movement_cells().spell_tiles().lookup(
            room.movement_cells().scope(),
            crate::content::LogicalCell {
                x: probe.x,
                y: probe.y,
                z: i32::from(probe.floor),
            },
        );
        eprintln!(
            "W05D_CAKE_PREFLIGHT static_tile={tile:?} room_frame={:?} runtime_frame={:?}",
            room.frame_binding().digest(),
            runtime.content_pin().frame_binding_digest()
        );
        let qualified =
            crate::durability::native_world_read::qualified_creature_source_tile_in_transaction(
                &mut tx, &authority, room, &runtime, &*objects, probe,
            )
            .await;
        match qualified {
            Ok(ref fact) => eprintln!("W05D_CAKE_PREFLIGHT qualified={:?}", fact.qualified_tile()),
            Err(ref error) => eprintln!("W05D_CAKE_PREFLIGHT qualified_error={error:?}"),
        }
        let mut map = crate::movement::monster_map::CurrentMonsterMap::new(
            &mut tx, &authority, &runtime, room, &objects, native,
        );
        let admitted = map.read(&runtime, probe).await;
        assert!(
            map.validate_transaction(&runtime).await,
            "preflight transaction must remain actual/current"
        );
        assert_eq!(
            admitted,
            Some(true),
            "actual qualified Carlin source spawn candidate"
        );
        drop(map);
        tx.rollback().await?;
    }
    let outcomes = owner
        .apply_raid_wave(&wave, &selected, bundle_digest)
        .await
        .map_err(|_| "real physical Cake wave")?
        .ok_or("physical Cake wave parked")?;
    assert_eq!(
        outcomes.len(),
        100,
        "all five cities retain twenty source entries"
    );
    assert_eq!(
        h.root
            .acknowledge_raid_effect(&h.node, wave.identity, outcomes, now)
            .await?,
        RaidWrite::Applied
    );
    let creature = {
        let mut runtime = deps.runtime.lock().await;
        let status = runtime
            .raid_creatures(firing)
            .map_err(debug)?
            .into_iter()
            .find(|s| s.alive)
            .ok_or("actual placed Carlin Cake Golem")?;
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            return Err("real actor".into());
        };
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        // Arrange adjacency only; the event is granted exclusively by the real next step.
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(actor, before, start)
            .map_err(debug)?;
        assert!(!runtime.actor_spell_reserved(actor));
        actor
    };
    {
        let permit = owner.optional_spell_lane_permit().await.ok_or("current lane")?;
        let mut runtime = deps.runtime.lock().await;
        let objects = deps.door.lock().await;
        let mut tx = h.pool.begin().await?;
        let binding = runtime.binding();
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
                &mut tx,
                &permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(debug)?;
        let room = owner
            .rooms
            .gate_monster_ai()
            .ok_or("monster physical room")?;
        let mut map = crate::movement::monster_map::CurrentMonsterMap::new(
            &mut tx, &authority, &runtime, room, &objects, native,
        );
        assert_eq!(map.read(&runtime, machine).await, Some(true));
        assert!(map.validate_transaction(&runtime).await);
        let before = runtime.read_actor_position(creature).map_err(debug)?;
        let moved = map
            .view()
            .step(
                &mut runtime,
                &cells,
                creature,
                before,
                crate::movement::CardinalStep::East,
            )
            .map_err(debug)?;
        assert_eq!(moved.position(), machine);
        assert!(runtime.actor_spell_reserved(creature));
        let health = runtime.companion_snapshot(creature).map_err(debug)?.health;
        assert!(health > 0);
        assert!(
            runtime
                .commit_monster_lab_damage(creature, b"cake-pending-lethal", health)
                .is_err()
        );
        assert!(
            runtime
                .borrow_movement_position()
                .commit_creature_relocation(creature, moved, start)
                .is_err()
        );
        drop(map);
        tx.rollback().await?;
    }
    owner.states.chat.admit(
        deps.admitted.game_session_id,
        "Cake witness",
        owner.owner_now(),
    );
    assert_eq!(
        owner
            .extract_cake_machine_subjects(firing)
            .await
            .map_err(|_| "actual extraction")?
            .len(),
        1
    );
    assert!(!deps.runtime.lock().await.contains_live_creature(creature));
    assert!(
        owner
            .extract_cake_machine_subjects(firing)
            .await
            .map_err(|_| "extraction replay")?
            .is_empty()
    );
    let Some(oteryn_protocol_oteryn::chat::ChatLine::Local {
        speaker,
        speaker_name,
        mode,
        text,
        ..
    }) = owner.states.chat.next(deps.admitted.game_session_id)
    else {
        return Err("actual monster speech never reached CHAT".into());
    };
    assert_eq!(speaker.identity, creature.placement_identity());
    assert_eq!(speaker_name, "Cake Golem");
    assert_eq!(
        mode,
        oteryn_protocol_oteryn::chat::ChatSpeechMode::MonsterSay
    );
    assert_eq!(text, "CRUNSH!");
    assert!(
        owner
            .states
            .chat
            .next(deps.admitted.game_session_id)
            .is_none(),
        "replay emits no second speech"
    );
    {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let (_, events) = states
            .sounds
            .observe(&runtime, deps.actor, deps.admitted.game_session_id, 0, true)
            .ok_or("current native presentation")?;
        assert_eq!(
            events.len(),
            1,
            "only observed extraction emits source effect"
        );
        assert!(matches!(
            events[0].kind,
            oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect {
                effect_id: 32,
                ..
            }
        ));
    }
    let counts: (i16, i16) =
        sqlx::query_as("SELECT substances,golems FROM game_cake_world_progress")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(counts, (0, 1));
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_cake_lure_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 1);
    let deaths: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_character_bestiary_kill_receipts)+(SELECT count(*) FROM game_party_kill_xp_receipts)+(SELECT count(*) FROM game_item_corpse_container_entries)")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        deaths, 0,
        "extraction is no death, XP, corpse or loot grant"
    );
    eprintln!(
        "W05D_CAKE_REAL_EXTRACTION_PG_COMPLETED elapsed={:?} golems=1 lure_receipts=1 deaths=0",
        started.elapsed()
    );
    Ok(())
}

async fn exercise_live_claim_deadline(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    selected: &SelectedRaid,
    firing: [u8; 16],
    already_claimed: bool,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use oteryn_foundation::CancellationToken;
    use oteryn_gameplay_encounter_rules::raid::CHECK_INTERVAL_MS;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::Duration;

    let cutoff = CHECK_INTERVAL_MS;
    let time = AtomicI64::new(cutoff - 1);
    let barrier = if already_claimed {
        let step = h
            .root
            .advance_raid_run(
                &h.node,
                firing,
                owner.channel_id,
                ScopeOwnershipGeneration::new(1).map_err(debug)?,
                selected.definition.clone(),
                cutoff - 1,
            )
            .await?
            .ok_or("pre-cutoff claim")?;
        assert!(matches!(step.action, CommittedRaidAction::Wave { .. }));
        time.store(cutoff, Ordering::SeqCst);
        None
    } else {
        let mut tx = h.pool.begin().await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("SELECT state FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid FOR UPDATE")
            .bind(firing.as_slice()).fetch_one(&mut *tx).await?;
        Some((tx, blocker))
    };
    let probe = async {
        let limit = tokio::time::Instant::now() + Duration::from_secs(10);
        if let Some((tx, blocker)) = barrier {
            // Only the live worker runs here. Seeing its lock wait proves its
            // poll sampled cutoff - 1 before the barrier advances the clock.
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))"
                ).bind(blocker).fetch_one(&h.pool).await?;
                if blocked {
                    break;
                }
                assert!(tokio::time::Instant::now() < limit, "Cake worker never waited for the firing lock");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            time.store(cutoff, Ordering::SeqCst);
            tx.commit().await?;
        }
        await_cake_terminal(h, firing, already_claimed, cutoff, limit).await
    };
    let shutdown = CancellationToken::new();
    let clock = || Some(time.load(Ordering::SeqCst));
    crate::gameplay_transport::first(probe, async {
        DurabilityRoot::with_background_holder(owner.run_raid_effects_with_clock(&shutdown, &clock)).await;
    })
    .await
    .ok_or("Cake worker stopped before settling the firing")?
}

async fn await_cake_terminal(
    h: &Harness,
    firing: [u8; 16],
    already_claimed: bool,
    cutoff: i64,
    limit: tokio::time::Instant,
) -> TestResult {
    loop {
        let terminal: Option<(i16, i64, i64)> = sqlx::query_as(
            "SELECT e.action_kind,r.committed_at_ms,e.settled_at_ms
             FROM game_world_raid_effects e JOIN game_world_raid_step_receipts r
               USING(firing_id,channel_id,step_ordinal)
             WHERE firing_id=encode($1,'hex')::uuid AND e.action_kind IN (3,4) AND e.state=2"
        ).bind(firing.as_slice()).fetch_optional(&h.pool).await?;
        if let Some((terminal, committed_at_ms, settled_at_ms)) = terminal {
            let wave_receipt: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_world_raid_step_receipts WHERE firing_id=encode($1,'hex')::uuid AND action_kind=2)"
            ).bind(firing.as_slice()).fetch_one(&h.pool).await?;
            let placement_count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_world_raid_creature_placements WHERE firing_id=encode($1,'hex')::uuid"
            ).bind(firing.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(terminal, if already_claimed { 3 } else { 4 });
            assert_eq!((committed_at_ms, settled_at_ms), (cutoff, cutoff));
            assert_eq!(wave_receipt, already_claimed);
            assert_eq!(placement_count > 0, already_claimed);
            if already_claimed {
                let placed: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_world_raid_creature_placements WHERE firing_id=encode($1,'hex')::uuid AND placed)"
                ).bind(firing.as_slice()).fetch_one(&h.pool).await?;
                assert!(placed, "the claimed Cake wave must have a physical placement");
            }
            return Ok(());
        }
        assert!(tokio::time::Instant::now() < limit, "Cake worker did not settle");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

async fn seed_cake(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    key: &ProductionKey,
    firing: [u8; 16],
    digest: [u8; 32],
    stored_deadline_ms: i64,
) -> TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2030-02-21 06:00 Europe/Berlin','2030-02')")
        .bind(owner.world_id.as_bytes().as_slice()).bind(digest.as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
        .bind(owner.world_id.as_bytes().as_slice()).bind(key.as_str()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,0,$4,$5,1)")
        .bind(owner.world_id.as_bytes().as_slice()).bind(key.as_str()).bind(firing.as_slice())
        .bind(stored_deadline_ms).bind(digest.as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(firing.as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys) VALUES(encode($1,'hex')::uuid,1,true,'Cake source window',1,ARRAY['piece_of_cake'])").bind(owner.world_id.as_bytes().as_slice()).execute(&harness.pool).await?;
    Ok(())
}

/// Test-only open geometry at real donor coordinates, with canonical Terrain
/// identities and facts. Fixture-local Terrain compact ids never mint Item identities.
fn cake_bundle(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    start: crate::foundation::MovementLocalPosition,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self as bundle, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector,
        Terrain, TerrainKind,
    };
    // Canonical Terrain records: terrain-00000-00499.json (walkable ground970),
    // terrain-02000-02499.json (iron floor8886), source appearance Ground/150.
    let palette = vec![
        PaletteEntry {
            key: "oteryn:terrain.tibia.i970".into(),
            family: Family::Terrain,
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        },
        PaletteEntry {
            key: "oteryn:terrain.tibia.i8886".into(),
            family: Family::Terrain,
            id: 1,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        },
    ];
    // Open test geometry covers both actual Carlin source raid boxes and machine.
    let (min_x, max_x, min_y, max_y) = (32305u16, 32386u16, 31780u16, 31825u16);
    let floors = std::collections::BTreeSet::from([-7i8]);
    let mut sectors = std::collections::BTreeMap::new();
    for floor in &floors {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let machine = x == 32346 && y == 31822;
                let items = vec![Item {
                    palette: u32::from(machine),
                    depth: 0,
                    attrs: Attrs::default(),
                }];
                sectors
                    .entry((*floor, y / 32, x / 32))
                    .or_insert_with(Vec::new)
                    .push(Tile {
                        x,
                        y,
                        flags: 0,
                        house: 0,
                        zones: vec![],
                        items,
                    });
            }
        }
    }
    let sectors = sectors
        .into_iter()
        .map(|((floor, sy, sx), tiles)| Sector {
            floor,
            sx,
            sy,
            tiles,
        })
        .collect::<Vec<_>>();
    let manifest = Manifest {
        subareas: Default::default(),
        format: bundle::FORMAT.to_owned(),
        min_reader_version: bundle::VERSION,
        projection_class: "server".to_owned(),
        compiler_version: "cake-scene-fixture".to_owned(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".to_owned(),
            world_schema_version: "world-schema-1".to_owned(),
            content_revision: "rev-1".to_owned(),
            ..Identity::default()
        },
        world: Extent {
            min_x,
            min_y,
            max_x: max_x.checked_add(1).ok_or("fixture extent")?,
            max_y: max_y.checked_add(1).ok_or("fixture extent")?,
            floors: floors.into_iter().collect(),
        },
        palette,
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let bytes = bundle::write(&manifest, &sectors, &Default::default()).map_err(debug)?;
    let digest = bundle::read(&bytes).map_err(debug)?.digest;
    let pins = crate::map::BundlePins {
        digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".to_owned(),
        world_schema_version: "world-schema-1".to_owned(),
        content_revision: "rev-1".to_owned(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: u16::try_from(start.x)?,
                y: u16::try_from(start.y)?,
                floor: i8::try_from(-start.floor)?,
            },
        },
        world,
        channel,
        |_key| None,
    )
    .map_err(debug)
}
