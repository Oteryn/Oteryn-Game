use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, PartyAction, WorldId,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, SessionContinuity},
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

use crate::gameplay_transport::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition as Disposition, SpellTarget};
use oteryn_protocol_oteryn::{self as protocol, CommandStatus, MessageType, actor_spell};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Range,
    OnlyCaster,
    StaleChannel,
    ReadFailure,
    Replay,
    ConcurrentMove,
    ReplayRefusal,
    StaleGeneration,
}

use std::time::Duration;

use tokio::sync::Mutex;

fn run(name: &'static str, case: Scenario) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, &format!("f_s13a_{}", case as u8), false)
                    .await
                    .map_err(debug)?;
                let result = super::fixture::run_harness_case(
                    h,
                    async |h| scenario(h, case).await,
                    Harness::cleanup,
                )
                .await
                .map_err(|error| error.to_string());
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok::<_, String>(())
            })
        })?
        .join()
        .map_err(|_| "S13a test thread panicked")??;
    Ok(())
}

#[test]
fn party_presence_includes_other_floor_at_36_and_excludes_37() -> TestResult {
    run(
        "party_presence_includes_other_floor_at_36_and_excludes_37",
        Scenario::Range,
    )
}

#[test]
fn party_with_only_caster_in_range_refuses_without_spending() -> TestResult {
    run(
        "party_with_only_caster_in_range_refuses_without_spending",
        Scenario::OnlyCaster,
    )
}

#[test]
fn party_with_stale_cross_channel_presence_rejects_without_spending() -> TestResult {
    run(
        "party_with_stale_cross_channel_presence_rejects_without_spending",
        Scenario::StaleChannel,
    )
}

#[test]
fn party_roster_read_failure_rejects_without_spending() -> TestResult {
    run(
        "party_roster_read_failure_rejects_without_spending",
        Scenario::ReadFailure,
    )
}

#[test]
fn party_cast_replay_after_lost_reply_keeps_original_charge_and_install() -> TestResult {
    run(
        "party_cast_replay_after_lost_reply_keeps_original_charge_and_install",
        Scenario::Replay,
    )
}

#[test]
fn party_roster_read_keeps_recipient_snapshot_while_member_moves_out_of_range() -> TestResult {
    run(
        "party_roster_read_keeps_recipient_snapshot_while_member_moves_out_of_range",
        Scenario::ConcurrentMove,
    )
}

#[test]
fn party_refusal_wire_frames_replay_without_client_vitals_delta() -> TestResult {
    run(
        "party_refusal_wire_frames_replay_without_client_vitals_delta",
        Scenario::ReplayRefusal,
    )
}

#[test]
fn party_cast_from_superseded_connection_generation_is_fenced() -> TestResult {
    run(
        "party_cast_from_superseded_connection_generation_is_fenced",
        Scenario::StaleGeneration,
    )
}

fn open_party_world(
    world: WorldId,
    channel: ChannelId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot;
    use oteryn_world_bundle::{bundle, writer};

    // The captured Thalom slice is only 32 tiles wide. Use a longer open row so
    // the distant member has real ground beyond the 36-tile party spell range.
    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes).map_err(debug)?;
    data.manifest.world.max_x = 64;
    data.manifest.world.floors = vec![-8, -7];
    data.manifest.palette.truncate(1);
    data.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    let sector = data.sectors.first().ok_or("party ground sector")?;
    let ground = sector.tiles.first().ok_or("party ground tile")?.clone();
    data.sectors = [-8, -7]
        .into_iter()
        .flat_map(|floor| (0..=1).map(move |sx| (floor, sx)))
        .map(|(floor, sx)| writer::Sector {
            floor,
            sx,
            sy: 0,
            tiles: (0..=2)
                .flat_map(|y| {
                    let ground = ground.clone();
                    (1..=40)
                        .filter(move |x| x / oteryn_world_bundle::sector::SECTOR_SIZE == sx)
                        .map(move |x| {
                            let mut tile = ground.clone();
                            tile.x = x;
                            tile.y = y;
                            tile
                        })
                })
                .collect(),
        })
        .collect();
    let bytes = writer::write(&data.manifest, &data.sectors, &data.spawns).map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    Ok(boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |_| None,
    )
    .map_err(debug)?)
}

async fn scenario(h: &Harness, case: Scenario) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let first =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 60, 62, 70, now)
            .await?;
    let second =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 61, 63, 71, now)
            .await?;
    let third =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 62, 64, 72, now)
            .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let bundle = open_party_world(world, channel)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let position = MovementLocalPosition {
        x: 1,
        y: 0,
        floor: 7,
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        )
        .ok_or("party ground room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        pin.clone(),
    )
    .map_err(debug)?;
    let mut players = Vec::new();
    let currents = [&first, &second, &third];
    for current in currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(current.current_character_lease().character_id().as_bytes().as_slice()).execute(&h.pool).await?;
        players.push((actor, session));
    }
    // Establish membership through the durable party command owner.
    let lane = crate::durability::spell_owner_commit::SpellLane::new(world, channel);
    let permit = lane.acquire().await.map_err(|_| "lane")?;
    let mut party = None;
    for (index, number, action) in [
        (
            0,
            1,
            PartyAction::Invite {
                target: *second.current_character_lease().character_id().as_bytes(),
            },
        ),
        (1, 1, PartyAction::Leave),
        (
            0,
            2,
            PartyAction::Invite {
                target: *third.current_character_lease().character_id().as_bytes(),
            },
        ),
        (2, 1, PartyAction::Leave),
    ] {
        let current = [&first, &second, &third][index];
        let item_fence = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *current.current_character_lease().character_id().as_bytes(),
            )
            .map_err(debug)?,
            game_session_id: current.current_game_session_id(),
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
        };
        let mut tx = h.pool.begin().await?;
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_authority_in_transaction(
                &mut tx,
                &permit,
                &h.root,
                &recovery,
                &h.node,
                &item_fence,
                CommandRef::new(
                    current.current_game_session_id(),
                    CommandId::new(number).map_err(debug)?,
                ),
                [1; 32],
            )
            .await
            .map_err(debug)?;
        let action = if index != 0 {
            PartyAction::Accept {
                party: party.ok_or("party")?,
            }
        } else {
            action
        };
        let visible = if matches!(action, PartyAction::Invite { .. }) {
            crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(&mut tx,&h.root,&authority,&runtime,
                players[0].0,players[if number == 1 { 1 } else { 2 }].0,players[if number == 1 { 1 } else { 2 }].1).await.map_err(debug)?
        } else {
            None
        };
        let receipt = crate::durability::world_party::apply_world_party_command_in_transaction(
            &mut tx,
            &authority,
            action,
            visible.as_ref(),
        )
        .await
        .map_err(debug)?;
        assert_eq!(receipt.disposition, "APPLIED");
        party = receipt.party_id;
        tx.commit().await?;
    }
    drop(permit);
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        first.current_runtime_scope(),
        first.current_scope_generation(),
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            first.current_runtime_scope(),
            first.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = native.spell_book();
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence: &evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities:
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                first.current_runtime_scope(),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .map_err(debug)?,
        runtime: &runtime,
        door: &door,
        spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = Some(active);
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(62));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    owner.premium_coordinator = Some(&premium);
    super::party_buffs_fixtures::initialize_party_source_map(&mut owner, &room, None).await;
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock")?;
    for (index, (actor, session)) in players.iter().copied().enumerate() {
        owner
            .admit_progression_session(&mut AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            })
            .await;
        let vocation = if index == 0 { "paladin" } else { "monk" };
        let (facts, build) = super::party_buffs_fixtures::initialize_build(
            &owner,
            session,
            vocation,
            90 + u8::try_from(index)?,
        )
        .await?;
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("party state")?
            .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
            .map_err(debug)?;
    }
    for (actor, session) in &players {
        assert!(owner.refresh_source_party_presence(*actor, *session).await);
    }

    // Crystal 201189f8 data/scripts/spells/party/heal_party.lua:37 and
    // src/lua/functions/map/position_functions.cpp:117 use max(|dx|, |dy|, |dz|) <= 36.
    if matches!(
        case,
        Scenario::Range | Scenario::OnlyCaster | Scenario::ConcurrentMove | Scenario::ReplayRefusal
    ) {
        let facts = bundle.facts();
        let doors = crate::map::floor::BundleDoors(facts);
        let mut runtime = owner.runtime.lock().await;
        for (index, (actor, session)) in players.iter().copied().enumerate().skip(1) {
            let to = if case == Scenario::Range && index == 1 {
                MovementLocalPosition {
                    x: position.x + 36,
                    floor: position.floor + 1,
                    ..position
                }
            } else {
                MovementLocalPosition {
                    x: position.x
                        + if case == Scenario::ReplayRefusal {
                            38
                        } else {
                            37
                        },
                    y: i32::try_from(index)? - 1,
                    ..position
                }
            };
            let to = if case == Scenario::ConcurrentMove && index == 1 {
                MovementLocalPosition {
                    x: position.x + 36,
                    ..position
                }
            } else {
                to
            };
            let expected = runtime.read_actor_position(actor).map_err(debug)?;
            let proof = crate::map::floor::prepare_quest_callback_teleport(
                &runtime, &cells, actor, session, expected, to, false, &doors,
            )
            .map_err(debug)?;
            runtime
                .commit_quest_relocation(vec![proof], || true)
                .map_err(debug)?;
        }
    }
    if case == Scenario::StaleChannel {
        let changed = sqlx::query(
            "UPDATE game_party_members SET presence_state=1, presence_channel_id=encode($2,'hex')::uuid, presence_revision=presence_revision+1 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(second.current_character_lease().character_id().as_bytes().as_slice())
        .bind(id(91).as_slice())
        .execute(&h.pool).await?;
        assert_eq!(changed.rows_affected(), 1);
    }
    let (actor, session) = players[0];
    let spell = (1..=u32::try_from(spells.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            spells
                .source_indexed(*index)
                .is_some_and(|(spell, _)| spell.key == "candidate:spell/protect_party")
        })
        .ok_or("Protect Party source spell")?;
    let intent = SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let access = owner.refresh_and_apply_spell_access(actor, session).await;
    let mut before = snapshot(&owner, &players).await?;
    if matches!(case, Scenario::ReplayRefusal | Scenario::StaleGeneration) {
        let mut continuity = SessionContinuity::FRESH;
        continuity.connection_generation = first.current_connection_generation().get();
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity,
            item_fence: crate::gameplay_transport::item_fence_of(first),
        };
        if case == Scenario::StaleGeneration {
            stale_generation(&owner, h, admitted, intent).await?;
        } else {
            replay_refusal(&owner, admitted, intent, before[0].vitals).await?;
        }
        assert_eq!(snapshot(&owner, &players).await?, before);
        return Ok(());
    }
    let command = if case == Scenario::ReadFailure {
        21
    } else {
        20
    };
    let cast = if case == Scenario::ConcurrentMove {
        use crate::gameplay_transport::actor_spell::NativeCastDispatch;
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_party_members IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let casting = owner.cast_native_combat(actor, session, 20, &intent, access.as_ref());
        let moving = async {
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND query LIKE '%game_party_members%' AND $1=ANY(pg_blocking_pids(pid)))",
                    ).bind(pid).fetch_one(&h.pool).await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            }).await??;
            // The roster is read without the Channel guards, so nobody waits for this read: the
            // runtime is free here. The recipients are chosen under the guards after it.
            drop(owner.runtime.try_lock().map_err(debug)?);
            blocker.rollback().await?;
            // The cast has chosen its recipients once the member is reserved for it, and the
            // member moves as soon as that reservation is gone.
            let end = tokio::time::Instant::now() + Duration::from_secs(2);
            let mut chosen = false;
            let mut runtime = owner.runtime.lock().await;
            loop {
                let reserved = matches!(
                    runtime.assert_actor_spell_unreserved(players[1].0),
                    Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
                );
                if chosen && !reserved {
                    break;
                }
                chosen |= reserved;
                drop(runtime);
                if tokio::time::Instant::now() >= end {
                    return Err(
                        format!("the member was chosen: {chosen}, and is still held").into(),
                    );
                }
                tokio::task::yield_now().await;
                runtime = owner.runtime.lock().await;
            }
            let from = runtime.read_actor_position(players[1].0).map_err(debug)?;
            let to = MovementLocalPosition {
                x: from.position().x + 1,
                ..from.position()
            };
            let moved = runtime
                .borrow_movement_position()
                .commit_cardinal(from, to)
                .map_err(debug)?;
            assert_eq!(moved.position().x, position.x + 37);
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (cast, moved) = tokio::join!(casting, moving);
        moved?;
        let NativeCastDispatch::Outcome(cast) = cast else {
            return Err("concurrent party cast never settled".into());
        };
        cast
    } else {
        if case == Scenario::ReadFailure {
            let clock = owner.freeze_owner_clock_for_test();
            assert_eq!(
                owner
                    .cast_spell_dispatch(actor, session, 19, intent)
                    .await
                    .ok_or("initial cast pending")?
                    .disposition,
                Disposition::Cast,
            );
            assert_eq!(
                owner
                    .cast_spell_dispatch(actor, session, 20, intent)
                    .await
                    .ok_or("cooldown cast pending")?
                    .disposition,
                Disposition::CoolingDown,
            );
            drop(clock);
            before = snapshot(&owner, &players).await?;
            // PostgreSQL NUMERIC(20,0) can store a revision the strong roster reader
            // cannot represent. It must refuse while the rest of the cast remains valid.
            let changed = sqlx::query(
                "UPDATE game_party_members SET presence_revision=18446744073709551616 WHERE character_id=encode($1,'hex')::uuid",
            ).bind(second.current_character_lease().character_id().as_bytes().as_slice())
                .execute(&h.pool).await?;
            assert_eq!(changed.rows_affected(), 1);
        }
        owner
            .cast_spell_dispatch(actor, session, command, intent)
            .await
            .ok_or("cast pending")?
    };
    let after = snapshot(&owner, &players).await?;
    let receipts = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        )
        .bind(session.as_bytes().as_slice())
        .bind(command.to_string())
        .fetch_one(&h.pool)
    };
    match case {
        Scenario::OnlyCaster
        | Scenario::StaleChannel
        | Scenario::ReadFailure
        | Scenario::ReplayRefusal
        | Scenario::StaleGeneration => {
            assert_eq!(cast.disposition, Disposition::Rejected);
            assert_eq!(after, before);
            assert_eq!(receipts().await?, 0);
        }
        Scenario::Range | Scenario::Replay | Scenario::ConcurrentMove => {
            assert_eq!(cast.disposition, Disposition::Cast);
            let count = if case == Scenario::Replay { 3 } else { 2 };
            let installed: Vec<_> = after
                .iter()
                .enumerate()
                .filter_map(|(index, state)| {
                    assert_eq!(state.buffs.len(), usize::from(index < count));
                    (!state.buffs.is_empty()).then_some(index)
                })
                .collect();
            assert_eq!(installed, (0..count).collect::<Vec<_>>());
            // Protect Party's current mana formula uses base 90 and rounds up after scaling.
            // tools/content-schema/spell-authoring/party-behaviours.json:3,26
            let spent = if count == 2 { 162 } else { 219 };
            assert_eq!(before[0].vitals.mana - after[0].vitals.mana, spent);
            assert_eq!(after[0].vitals.soul, before[0].vitals.soul);
            assert_eq!(receipts().await?, 1);
            if case == Scenario::Replay {
                let replay = owner
                    .cast_spell_dispatch(actor, session, 20, intent)
                    .await
                    .ok_or("replay pending")?;
                assert_eq!(replay.disposition, Disposition::Cast);
                assert_eq!(snapshot(&owner, &players).await?, after);
                assert_eq!(receipts().await?, 1);
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct SpellStateSnapshot {
    vitals: actor_spell::ActorVitals,
    cooldowns: Vec<(String, u64)>,
    buffs: Vec<(u64, u32)>,
}

async fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    )],
) -> TestResult<Vec<SpellStateSnapshot>> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    players
        .iter()
        .map(|&(actor, session)| {
            let state = states
                .get(&runtime, actor, session)
                .ok_or("player spell state")?;
            let buffs = state
                .owned_conditions()
                .instances()
                .iter()
                .filter(|instance| instance.definition().key().contains("protect_party"))
                .map(|instance| (instance.started_at(), instance.sequence()))
                .collect();
            Ok(SpellStateSnapshot {
                vitals: state.vitals(),
                cooldowns: state.source_cooldown_deadlines(),
                buffs,
            })
        })
        .collect()
}

async fn replay_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    intent: SpellCastIntent,
    vitals: actor_spell::ActorVitals,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_session::{Admission, Session, read_frame, write_frame};

    let continuity = admitted.continuity;
    let generation = continuity.connection_generation;
    let command_id = continuity.next_command_id;
    let (mut server, mut peer) = tokio::io::duplex(256 * 1024);
    let serving = async { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let capture = async move {
        let mut frames = Vec::new();
        loop {
            let frame =
                super::party_membership_fixtures::read_live_frame(&mut peer, generation).await?;
            let kind = protocol::decode_wire_envelope(&frame)?.message_type();
            frames.push(frame);
            if kind == MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = actor_spell::encode_spell_cast_intent(&intent);
        // `Session` binds every command to its GameSession (L2 activity barrier).
        let command = protocol::encode_client_command_for_session(
            generation,
            &protocol::ClientCommandValue {
                command_id,
                command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload: &payload,
            },
            admitted.game_session_id.as_bytes(),
        )?;
        write_frame(&mut peer, &command).await?;
        let mut refusal_received = false;
        loop {
            let frame =
                super::party_membership_fixtures::read_live_frame(&mut peer, generation).await?;
            let envelope = protocol::decode_wire_envelope(&frame)?;
            let kind = envelope.message_type();
            if kind == MessageType::StateDelta {
                assert_ne!(
                    protocol::decode_state_delta(envelope.payload())?.domain_id,
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    "a refused cast emitted a vitals delta"
                );
            }
            if kind == MessageType::CommandResult {
                let result = protocol::decode_command_result(envelope.payload())?;
                assert_eq!(
                    result.command_id,
                    if refusal_received {
                        command_id + 1
                    } else {
                        command_id
                    }
                );
                assert_eq!(result.status, CommandStatus::Rejected);
                assert_eq!(
                    actor_spell::decode_spell_cast_result(result.payload),
                    Ok(Disposition::Rejected)
                );
                if refusal_received {
                    return Ok::<_, Box<dyn std::error::Error>>((frames, command));
                }
                frames.push(frame);
                // The server writes cast effects before it can process the next command.
                let follow_up = protocol::encode_client_command(
                    generation,
                    &protocol::ClientCommandValue {
                        command_id: command_id + 1,
                        command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                        payload: &payload,
                    },
                )?;
                write_frame(&mut peer, &follow_up).await?;
                refusal_received = true;
            } else if !refusal_received {
                frames.push(frame);
            }
        }
    };
    let (end, recorded) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, capture)
    })
    .await?;
    let (recorded, command) = recorded?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    let accepted = protocol::encode_server_accepted(&protocol::ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: generation,
        current_server_sequence: continuity.server_sequence,
        next_command_id: command_id,
        schema_revision: 1,
        selected_capabilities: continuity.selected_capabilities.as_slice(),
    })?;
    let character = admitted
        .item_fence
        .ok_or("client replay character fence")?
        .character_id;
    let (mut replay, client) = tokio::io::duplex(256 * 1024);
    let playback = async move {
        let bootstrap = read_frame(&mut replay).await?;
        assert_eq!(
            protocol::decode_wire_envelope(&bootstrap)?.message_type(),
            MessageType::ClientBootstrap
        );
        write_frame(&mut replay, &accepted).await?;
        let mut frames = recorded.into_iter();
        for frame in frames.by_ref() {
            let kind = protocol::decode_wire_envelope(&frame)?.message_type();
            write_frame(&mut replay, &frame).await?;
            if kind == MessageType::SnapshotCommit {
                break;
            }
        }
        assert_eq!(read_frame(&mut replay).await?, command);
        for frame in frames {
            write_frame(&mut replay, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let feature = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: protocol::CharacterId::decode(character.as_bytes())?,
                admission_material: b"S13a recorded server response",
                client_build_id: "s13a-wire-replay",
                supported_capabilities: &[],
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(session.actor_vitals(), Some(&vitals));
        let result = session
            .cast_spell(intent.spell, intent.target, intent.aim_at_target)
            .await?;
        assert_eq!(result.command_id, command_id);
        assert_eq!(result.status, CommandStatus::Rejected);
        assert_eq!(result.disposition, Disposition::Rejected);
        assert_eq!(result.actor_vitals_delta, None);
        assert_eq!(session.actor_vitals(), Some(&vitals));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (playback, feature) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(playback, feature)
    })
    .await?;
    playback?;
    feature
}

async fn stale_generation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    intent: SpellCastIntent,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};

    let old = admitted.continuity.connection_generation;
    // Set up a superseded generation at the same durable boundary used by the
    // container-sort fence fixture. Keep the session, actor, and party intact.
    let next: i64 = sqlx::query_scalar(
        "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid RETURNING current_generation::bigint",
    ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    let next = u64::try_from(next)?;
    assert_eq!(next, old + 1);
    admitted.continuity.connection_generation = next;
    let session = admitted.game_session_id;
    admitted
        .item_fence
        .as_mut()
        .ok_or("successor fence")?
        .connection_generation =
        crate::foundation::ConnectionGeneration::new(next).map_err(debug)?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .replace_cooldown_transport(
            admitted.runtime_actor.ok_or("successor actor")?,
            session,
            next,
        );
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut peer) = tokio::io::duplex(256 * 1024);
    let serve = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let drive = async move {
        loop {
            let frame = super::party_membership_fixtures::read_live_frame(&mut peer, next).await?;
            if protocol::decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let payload = actor_spell::encode_spell_cast_intent(&intent);
        let frame = protocol::encode_client_command(
            old,
            &protocol::ClientCommandValue {
                command_id,
                command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload: &payload,
            },
        )?;
        oteryn_session::write_frame(&mut peer, &frame).await?;
        loop {
            let frame = super::party_membership_fixtures::read_live_frame(&mut peer, next).await?;
            let envelope = protocol::decode_wire_envelope(&frame)?;
            assert_ne!(envelope.message_type(), MessageType::CommandResult);
            if envelope.message_type() == MessageType::ProtocolError {
                assert_eq!(envelope.connection_generation(), next);
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    };
    let (end, drove) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serve, drive)
    })
    .await?;
    drove?;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(
                _,
                protocol::FoundationProtocolError::StaleConnectionGeneration
            )
        ),
        "{end:?}"
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid",
    ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(count, 0);
    Ok(())
}
