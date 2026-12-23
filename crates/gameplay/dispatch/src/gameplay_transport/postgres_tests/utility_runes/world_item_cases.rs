// Reference parity: docs/reference/spells/utility-runes-2026-10-29.md:9 (200 s),
// :14 (movable items/PZ) and :17 (other players' houses). Global snapshots: docs/reference/spells/r22-audit/tibiopedia/mechanics-single-facts.json:864
// and :1124 explicitly leave duration/target exceptions unverified. Crystal 201189f8
// data/scripts/runes/chameleon.lua:4,19 supplies 200 s and movable-only targeting;
// desintegrate_rune.lua:13 supplies movable/tag/corpse exclusions. Global PZ evidence:
// https://tibia.fandom.com/wiki/Disintegrate_Rune (support rune; allowed in PZ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorldItemCase {
    Chameleon,
    Creature,
    Empty,
    Immovable,
    CreatureReceiptReadInterrupted,
    RopeHandle,
    Disintegrate,
    Pz,
    House,
}

#[test]
fn utility_runes_postgres_chameleon_item_outfit_lasts_200_seconds() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::Chameleon).await))
}
#[test]
fn utility_runes_postgres_chameleon_refuses_creature_on_movable_item_tile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::Creature).await))
}
#[test]
fn creature_target_command_keeps_session() -> TestResult {
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::CreatureReceiptReadInterrupted).await))
}

#[test]
fn rope_handle_use_keeps_session() -> TestResult {
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::RopeHandle).await))
}

#[test]
fn boss_lever_use_keeps_session() -> TestResult {
    use oteryn_protocol_oteryn::boss_encounter as boss;

    large_stack(|| run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "boss_lever_interrupted", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let dependencies = Dependencies::new()?;
        let owner = dependencies.owner(&harness, &authority);
        dependencies.initialize(&owner).await;
        owner.runtime.lock().await.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
        let mut admitted = dependencies.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(admitted.game_session_id).await?.0,
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES, &[boss::CAPABILITY_BOSS_ENCOUNTER_V1],
        ).ok_or("boss capability")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            wait_for_snapshot(&mut client).await?;
            send_command(&mut client, 1, boss::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
            assert_eq!(read_command(&mut client, 1).await?.0, CommandStatus::Accepted);

            let payload = boss::encode_boss_key("oteryn:boss.faceless_bane").map_err(debug)?;
            let blocker = lock_command_read(
                &harness, "LOCK TABLE game_boss_room_catalogue IN ACCESS EXCLUSIVE MODE",
            ).await?;
            send_command(&mut client, 2, boss::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
            cancel_command_read(&harness, blocker, "%game_boss_room_catalogue%", 2).await?;
            let (status, payload) = read_command(&mut client, 2).await?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                boss::decode_boss_activity_reply(&payload),
                Ok(boss::BossActivityReply::Refused(boss::BossActivityRefusal::ContentUnavailable)),
            );
            send_command(&mut client, 3, boss::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
            assert_eq!(read_command(&mut client, 3).await?.0, CommandStatus::Accepted);
            client.shutdown().await?;
            eprintln!("PG_EXECUTED Faceless Bane lever typed refusal and follow-up");
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(20), join_two(serving, driving),
        ).await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "{end:?}");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    }))
}

#[test]
fn addon_acquisition_keeps_session() -> TestResult {
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    const PIECES: [&str; 2] = ["oteryn:item.tibia.i16252", "oteryn:item.tibia.i16253"];

    large_stack(|| run(async |admin| {
        let harness = Harness::create_appearance(admin, "addon_receipt_interrupted").await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item definitions")?;
        let references = PIECES.map(|key| index.definition_ref("Item", key, "definition-r1"));
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        let premium = SpellPremiumCoordinator::new(
            consumer, Some(clock), Some(activation), Some(harness.root.clone()),
        );
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.premium_coordinator = Some(&premium);
        let mut admitted = dependencies.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(admitted.game_session_id).await?.0,
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 15],
        ).ok_or("USE capabilities")?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
            runtime.bind_attacker_lease(
                dependencies.actor, admitted.game_session_id,
                CharacterLease::new(crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?,
            ).map_err(debug)?;
        }
        dependencies.initialize(&owner).await;
        owner.admit_premium(id(40), admitted.game_session_id);
        assert!(owner.session_premium_gate(admitted.game_session_id).await.premium_current());
        seed_main_backpack(&harness, &[(PIECES[0], 1), (PIECES[1], 1)]).await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            let mut handles = [None; 2];
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
                if envelope.message_type() != MessageType::SnapshotChunk {
                    continue;
                }
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = decode_character_inventory(domain.payload).map_err(debug)?;
                        for (handle, reference) in handles.iter_mut().zip(references) {
                            *handle = inventory.entries.iter()
                                .find(|entry| Some(entry.item_definition_ref) == reference)
                                .map(|entry| entry.handle);
                        }
                    }
                }
            }
            let base = oteryn_protocol_oteryn::world_object::encode_use_item_intent(handles[0].ok_or("base piece handle")?);
            send_use(&mut client, 1, &base).await?;
            assert_eq!(read_use(&mut client, 1).await?, UseDisposition::Committed);

            let addon = oteryn_protocol_oteryn::world_object::encode_use_item_intent(handles[1].ok_or("addon piece handle")?);
            // The router's common receipt read also uses the receipt table, so hold the lock
            // that only this owner's receipt pass takes for command 2.
            let mut blocker = harness.pool.begin().await?;
            let blocker_pid = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker).await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':2',0))")
                .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&mut *blocker).await?;
            send_use(&mut client, 2, &addon).await?;
            cancel_command_read(&harness, (blocker, blocker_pid), "%oteryn:consume-transform:%", 2).await?;
            assert_eq!(read_use(&mut client, 2).await?, UseDisposition::Committed);

            send_use(&mut client, 3, &addon).await?;
            assert_eq!(read_use(&mut client, 3).await?, UseDisposition::StaleState);
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid",
            ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 2);
            let unlocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:item-grant.outfit.514-516.addon1')",
            ).fetch_one(&harness.pool).await?;
            assert!(unlocked, "the Soil Guardian addon was acquired");
            client.shutdown().await?;
            eprintln!("PG_EXECUTED Soil Guardian addon committed and follow-up kept session");
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(20), join_two(serving, driving),
        ).await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "{end:?}");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    }))
}

async fn wait_for_snapshot(client: &mut tokio::io::DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

#[test]
fn utility_runes_postgres_chameleon_refuses_empty_and_immovable_targets() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for case in [WorldItemCase::Empty, WorldItemCase::Immovable] {
                utility_case(admin.clone(), case).await?;
            }
            Ok(())
        })
    })
}
#[test]
fn utility_runes_postgres_disintegrate_removes_movable_items_and_allows_pz() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for case in [WorldItemCase::Disintegrate, WorldItemCase::Pz] {
                utility_case(admin.clone(), case).await?;
            }
            Ok(())
        })
    })
}
#[test]
fn utility_runes_postgres_disintegrate_refuses_house_target_without_payment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::House).await))
}

async fn utility_case(admin: String, case: WorldItemCase) -> TestResult {
    // Hang guard only, not a latency assertion. Each case compiles the full production
    // generation; #2802 grew the native item profiles from 2,372 to 3,517 records, and the
    // same 14 cases went from 540 s to 844 s on Molehill. Under PG partition 9 contention
    // three cases passed 120 s (job 125339719593) while every assertion still held.
    tokio::time::timeout(
        std::time::Duration::from_secs(240),
        utility_inner(admin, case),
    )
    .await?
}
async fn utility_inner(admin: String, case: WorldItemCase) -> TestResult {
    let rope_case = case == WorldItemCase::RopeHandle;
    let interrupted = case == WorldItemCase::CreatureReceiptReadInterrupted;
    let rune = if matches!(
        case,
        WorldItemCase::Disintegrate | WorldItemCase::Pz | WorldItemCase::House
    ) {
        3197
    } else {
        3178
    };
    let harness = Harness::create_with_admission_seed(admin, "utility_runes", true, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let source = include_bytes!(
        "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let (controller, pin) = if case == WorldItemCase::House || rope_case {
        production_generation_with_pin(world, "content-1")?
    } else {
        production_generation_with_source(world, "content-1", Some(source))?
    };
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let entry_room = pin.qualified_room();
    let map = if case == WorldItemCase::House || rope_case {
        Some(target_bundle_world(world, native, !rope_case)?)
    } else {
        None
    };
    let cells = if let Some(map) = &map {
        map.movement_cells(entry_room.movement_cells())
            .map_err(debug)?
    } else {
        entry_room.movement_cells().clone()
    };
    let (start, target) = match case {
        WorldItemCase::House | WorldItemCase::RopeHandle => ((2, 0, 7), (3, 0, 7)),
        WorldItemCase::Empty => ((2, 11, -7), (3, 11, -7)),
        WorldItemCase::Pz => ((2, 0, -7), (1, 0, -7)),
        WorldItemCase::Immovable => ((2, 11, -7), (1, 11, -7)),
        _ => ((13, 11, -7), (12, 11, -7)),
    };
    let start = MovementLocalPosition {
        x: start.0,
        y: start.1,
        floor: start.2,
    };
    let target = SpellTargetPosition {
        x: target.0,
        y: target.1,
        floor: target.2,
    };
    let room = if let Some(map) = &map {
        entry_room
            .bundle_view(
                cells.clone(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("bundle room")?
    } else {
        entry_room.clone()
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies = Dependencies::with_content(
        channel_pin.clone(),
        entry_room.clone(),
        native.spell_book().clone(),
    )?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let creature_target = {
        let mut runtime = dependencies.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        if matches!(case, WorldItemCase::Creature | WorldItemCase::CreatureReceiptReadInterrupted | WorldItemCase::RopeHandle) {
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            runtime
                .realize_native_qualification_spawn(
                    channel_pin,
                    "oteryn:creature.rat",
                    MovementLocalPosition {
                        x: target.x,
                        y: target.y,
                        floor: target.floor,
                    },
                )
                .map_err(debug)?;
            let rat = runtime.visible_entities().creatures[0];
            Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            })
        } else {
            None
        }
    };
    let mut owner = dependencies.owner(&harness, &authority);
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&room), Some(&room));
    owner.movement_cells = (&cells).into();
    let wire_target = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .and_then(|frame| {
                frame.project(MovementLocalPosition {
                    x: target.x,
                    y: target.y,
                    floor: target.floor,
                })
            })
            .ok_or("project utility-rune item target")?
    };

    if case == WorldItemCase::House {
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[11, 30],
            crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
            1,
            "policy-1",
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
        )
        .map_err(debug)?;
    }
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // Use the real build writer and reload its durable magic level before USE.
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;

    let rune_key = format!("oteryn:item.tibia.i{rune}");
    if rope_case {
        seed_main_backpack(&harness, &[(&rune_key, 3), ("oteryn:item.tibia.i3003", 1)]).await?;
    } else {
        seed_main_backpack(&harness, &[(&rune_key, 3)]).await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = if case == WorldItemCase::House {
        owner
            .required_capabilities
            .authenticate_support(&[4, 6, 11, 15, 18, 22, 30])
            .map_err(debug)?
            .selected()
    } else if rope_case {
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 11, 15, 18, 22])
            .ok_or("map handle and rune capabilities")?
    } else {
        SelectedCapabilities::select(RUNE_USE_OFFERED, &[4, 6, 15, 22])
            .ok_or("rune capabilities")?
    };
    if case != WorldItemCase::House && !rope_case {
        // A failed pass leaves readiness unset. Retry with the same placement identities
        // so a retired holder or an unacknowledged commit can be reconciled before USE.
        assert!(
            AdmissionRetryBudget::for_root(&session, &harness.root)
                .retry_until(async || owner.ensure_source_map_initialized().await)
                .await,
            "captured source map is ready before dispatch"
        );
    }
    let ground_target = {
        let runtime = dependencies.runtime.lock().await;
        crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
            &room,
            &runtime,
            MovementLocalPosition {
                x: target.x,
                y: target.y,
                floor: target.floor,
            },
        )
        .map_err(debug)?
    };
    if rope_case {
        let map = owner.bundle_map().ok_or("rope map")?;
        let position = crate::durability::map_item_mint_audit::map_item_spatial_position(
            target.x.try_into()?, target.y.try_into()?, (-target.floor).try_into()?,
        );
        let revision = crate::map::overlay::map_revision(map.overlay.base());
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
        sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,$3,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),$4,$5,$6,nextval('game_item_ground_stack_ordinal_seq') FROM moved")
            .bind(id(72).as_slice()).bind(id(43).as_slice()).bind(position).bind(revision)
            .bind(&ground_target.content_revision).bind(&ground_target.placement_context).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if case == WorldItemCase::Disintegrate {
        let quantity:i64=sqlx::query_scalar("SELECT i.quantity FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE g.spatial_position=$1 AND i.definition_production_key='oteryn:item.tibia.i3446' AND i.lifecycle=1 LIMIT 1").bind(&ground_target.spatial_position).fetch_one(&harness.pool).await?;
        assert_eq!(
            quantity, 100,
            "captured target starts with 100 real movable arrows"
        );
    }
    let accepted = matches!(
        case,
        WorldItemCase::Chameleon | WorldItemCase::Disintegrate | WorldItemCase::Pz
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(
            &mut server,
            admitted,
            &owner,
            crate::gameplay_transport::connection::IDLE_LIVENESS,
        )
        .await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let casting = async {
        use oteryn_protocol_oteryn::world_map::{
            MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
        };
        let mut handle = None;
        let mut rope_handle = None;
        loop {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        handle = decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .entries
                            .first()
                            .map(|e| e.handle);
                    } else if rope_case && domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        let reference = native.item_index().and_then(|index| {
                            index.definition_ref("Item", "oteryn:item.tibia.i3003", "definition-r1")
                        }).ok_or("rope definition")?;
                        rope_handle = map.tiles.iter().find(|tile| tile.position == wire_target)
                            .and_then(|tile| tile.items.iter().find_map(|item| match item.origin {
                                MapOrigin::Handle(handle) if item.definition == MapDefinition::Item(reference) => Some(handle),
                                _ => None,
                            }));
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let handle = handle.ok_or("rune handle")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle),
            use_with: if rope_case { None } else { creature_target },
            use_with_map_item: if rope_case {
                Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(rope_handle.ok_or("issued rope handle")?))
            } else {
                None
            },
            use_with_position: if creature_target.is_some() || rope_case {
                None
            } else {
                Some(SpellTargetPosition {
                    x: wire_target.x,
                    y: wire_target.y,
                    floor: wire_target.floor,
                })
            },
        })
        .map_err(debug)?;
        let mut command_id = admitted.continuity.next_command_id;
        if case == WorldItemCase::CreatureReceiptReadInterrupted {
            for _ in 1..5 {
                send_use(&mut client, command_id, &payload).await?;
                assert_eq!(read_use(&mut client, command_id).await?, UseDisposition::TargetIllegal);
                command_id += 1;
            }
        }
        if interrupted {
            send_use_with_cancelled_receipt(&harness, &mut client, command_id, &payload).await?;
        } else {
            send_use(&mut client, command_id, &payload).await?;
        }
        let reply = read_use(&mut client, command_id).await?;
        assert_eq!(
            reply,
            if rope_case {
                UseDisposition::NothingToUse
            } else if accepted {
                UseDisposition::Committed
            } else {
                UseDisposition::TargetIllegal
            },
            "{case:?}",
        );
        if interrupted || rope_case {
            let followup = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(handle),
                use_with: creature_target,
                use_with_map_item: None,
                use_with_position: None,
            }).map_err(debug)?;
            send_use(&mut client, command_id + 1, &followup).await?;
            assert_eq!(read_use(&mut client, command_id + 1).await?, UseDisposition::TargetIllegal);
            eprintln!("PG_EXECUTED {case:?} typed reply and follow-up");
        }
        let quantity:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            quantity,
            if accepted { 2 } else { 3 },
            "atomic rune debit {case:?}"
        );
        if case == WorldItemCase::Chameleon {
            use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
            let runtime = dependencies.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let conditions = states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .owned_conditions();
            let instance = conditions
                .instances()
                .iter()
                .find(|c| c.definition().source_item_appearance().is_some())
                .ok_or("real rune installs item outfit")?;
            let start = instance.started_at();
            assert_eq!(instance.remaining_duration_ms(start), Some(200_000));
            for at in [start, start + 199_999_999] {
                let Some(TemporaryDisplayedAppearance::Item(item)) =
                    conditions.displayed_temporary_appearance_at(at)
                else {
                    return Err("item outfit ended early".into());
                };
                assert_eq!(item.definition_key(), "oteryn:item.tibia.i3446");
                assert_eq!(item.revision_ref(), "definition-r1");
                assert_eq!(
                    item.artifact_digest(),
                    pin.identity().server_artifact_digest()
                );
            }
            assert_eq!(
                conditions.displayed_temporary_appearance_at(start + 200_000_000),
                None
            );
        }
        if case == WorldItemCase::Disintegrate {
            let left:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE g.spatial_position=$1 AND i.lifecycle=1").bind(&ground_target.spatial_position).fetch_one(&harness.pool).await?;
            assert_eq!(left, 0, "the movable stack removed durably");
            let removed:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3446' AND lifecycle<>1").fetch_one(&harness.pool).await?;
            assert_eq!(
                removed, 1,
                "the real dispatch retired all 100 arrows in the target stack"
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (served, cast) = join_two(serving, casting).await;
    served?;
    cast?;
    if case == WorldItemCase::Chameleon {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(201))
            .ok_or("owner clock")?;
        let runtime = dependencies.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("caster after duration")?
                .owned_conditions()
                .displayed_temporary_appearance_at(owner.owner_now().get()),
            None
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}
async fn send_use(client: &mut tokio::io::DuplexStream, id: u64, payload: &[u8]) -> TestResult {
    send_command(client, id, COMMAND_TYPE_USE_INTENT, payload).await
}

async fn send_command(
    client: &mut tokio::io::DuplexStream, id: u64, kind: u32, payload: &[u8],
) -> TestResult {
    let bytes = test_command(id, kind, payload);
    client.write_u32(u32::try_from(bytes.len())?).await?;
    client.write_all(&bytes).await?;
    Ok(())
}

async fn read_use(client: &mut tokio::io::DuplexStream, id: u64) -> TestResult<UseDisposition> {
    let (_, payload) = read_command(client, id).await?;
    decode_use_result(&payload).map_err(debug)
}

async fn read_command(
    client: &mut tokio::io::DuplexStream, id: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn send_use_with_cancelled_receipt(
    harness: &Harness,
    client: &mut tokio::io::DuplexStream,
    id: u64,
    payload: &[u8],
) -> TestResult {
    let blocker = lock_command_read(
        harness, "LOCK TABLE game_quest_world_tool_reads IN ACCESS EXCLUSIVE MODE",
    ).await?;
    send_use(client, id, payload).await?;
    // `pg_stat_activity` keeps the first 1024 bytes of a statement, so match its start.
    cancel_command_read(
        harness, blocker, "%SELECT proof,item_instance_id,ingress FROM (%", id,
    ).await
}

async fn lock_command_read(
    harness: &Harness, lock: &'static str,
) -> TestResult<(sqlx::Transaction<'static, sqlx::Postgres>, i32)> {
    let mut blocker = harness.pool.begin().await?;
    let blocker_pid = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker).await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    Ok((blocker, blocker_pid))
}

async fn cancel_command_read(
    harness: &Harness,
    (blocker, blocker_pid): (sqlx::Transaction<'static, sqlx::Postgres>, i32),
    query_pattern: &str,
    id: u64,
) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        let (pid, started) = loop {
            let statement: Option<(i32, String)> = sqlx::query_as(
                "SELECT pid, query_start::text FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)) AND query LIKE $2",
            ).bind(blocker_pid).bind(query_pattern).fetch_optional(&harness.pool).await?;
            if let Some(statement) = statement {
                break statement;
            }
        };
        let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
            .bind(pid).fetch_one(&harness.pool).await?;
        assert!(cancelled, "cancel the known blocked receipt read");
        while sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE pid=$2 AND query_start::text=$3 AND $1=ANY(pg_blocking_pids(pid)))",
        ).bind(blocker_pid).bind(pid).bind(&started).fetch_one(&harness.pool).await? {}
        Ok::<_, sqlx::Error>(())
    }).await??;
    blocker.rollback().await?;
    eprintln!("PG_EXECUTED PostgreSQL cancelled {query_pattern} read for command {id}");
    Ok(())
}

fn target_bundle_world(
    world: crate::foundation::WorldId,
    native: &crate::content::native_gameplay::NativeGameplayState,
    is_house: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    let reference = |key: &str| {
        native
            .item_index()?
            .definition_ref("Item", key, "definition-r1")
    };
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (
            "oteryn:item.tibia.i2854",
            reference("oteryn:item.tibia.i2854")
                .ok_or("backpack")?
                .get()
                - 1,
        ),
        (
            "oteryn:item.tibia.i3607",
            reference("oteryn:item.tibia.i3607").ok_or("food")?.get() - 1,
        ),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    // Combat reads require the same source-qualified ground as the field-rune fixtures.
    bundle.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    bundle.manifest.palette[0]
        .terrain
        .as_mut()
        .ok_or("ground")?
        .ground_speed = Some(150);
    if is_house {
        let mut house = bundle.sectors[0]
            .tiles
            .iter()
            .find(|t| t.x == 7)
            .ok_or("item tile")?
            .clone();
        let sign_palette = u32::try_from(bundle.manifest.palette.len())?;
        bundle
            .manifest
            .palette
            .push(oteryn_world_bundle::bundle::PaletteEntry {
                family: oteryn_world_bundle::bundle::Family::Item,
                key: "oteryn:item.tibia.i2012".into(),
                id: reference("oteryn:item.tibia.i2012").ok_or("sign")?.get() - 1,
                terrain: None,
            });
        house.items.truncate(1);
        house.items.push(oteryn_world_bundle::sector::Item {
            palette: sign_palette,
            depth: 0,
            attrs: Default::default(),
        });
        house.x = 3;
        house.house = 1;
        house.flags = 1;
        bundle.sectors[0].tiles.retain(|t| t.x != 3);
        bundle.sectors[0].tiles.push(house);
        bundle.sectors[0].tiles.sort_by_key(|t| (t.y, t.x));
    }
    let bytes = oteryn_world_bundle_compiler::bundle::write(
        &bundle.manifest,
        &bundle.sectors,
        &bundle.spawns,
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(&bytes,&crate::map::boot::BootPins {
        bundle:pins,map_revision:crate::map::overlay::map_revision(&base),start:crate::map::overlay::TilePos{x:2,y:0,floor:-7},
    },world,crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,|key| {
        let profile=native.item_policy(key,"definition-r1")?.record();
        Some(crate::map::facts::ItemDefinition{
            reference:reference(key)?,solid:profile.attributes.blocks_movement,
            blocks_projectile:profile.attributes.blocks_projectile.unwrap_or(true),
            pickupable:matches!(&profile.semantics.physical,crate::content::ReferenceItemField::Known(p) if p.pickupable==crate::content::ReferenceItemField::Known(true)),door:false,
        })
    }).map_err(debug)
}
